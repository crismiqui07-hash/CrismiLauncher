//! Modpacks Modrinth (fichiers .mrpack) : recherche, contenu, installation.
//! Un .mrpack est une archive contenant modrinth.index.json (liste des fichiers, versions,
//! loader) et des dossiers overrides/ à copier tels quels.

use crate::cache::sha1_bytes;
use crate::modrinth::{Hit, Project};
use crate::mods_index;
use anyhow::{anyhow, bail, Context, Result};
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

const API: &str = "https://api.modrinth.com/v2";
const MAX_PARALLEL: usize = 8;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ModEntry {
    pub project_id: String,
    pub title: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub icon_url: Option<String>,
}

/// Aperçu d'un modpack : description complète et liste des mods.
#[derive(Serialize, Deserialize, Default)]
pub struct Info {
    pub body: String,
    pub mods: Vec<ModEntry>,
}

#[derive(Deserialize)]
struct SearchResp {
    hits: Vec<Hit>,
}

/// Recherche de modpacks.
pub async fn search(http: &reqwest::Client, query: &str, offset: u32) -> Result<Vec<Hit>> {
    let facets = json!([["project_type:modpack"]]).to_string();
    let offset = offset.to_string();
    let index = if query.trim().is_empty() { "downloads" } else { "relevance" };
    let mut params = vec![
        ("facets", facets.as_str()),
        ("limit", "30"),
        ("offset", offset.as_str()),
        ("index", index),
    ];
    if !query.trim().is_empty() {
        params.push(("query", query.trim()));
    }
    let resp: SearchResp = http
        .get(format!("{API}/search"))
        .query(&params)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp.hits)
}

/// Dernière version du modpack qui fournit un fichier .mrpack, avec son contenu lu.
pub async fn latest_mrpack(http: &reqwest::Client, project: &str) -> Result<(Vec<u8>, Value)> {
    let versions: Vec<Value> = http
        .get(format!("{API}/project/{project}/version"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let url = versions
        .iter()
        .flat_map(|v| v["files"].as_array().cloned().unwrap_or_default())
        .find(|f| f["filename"].as_str().map_or(false, |n| n.ends_with(".mrpack")))
        .and_then(|f| f["url"].as_str().map(String::from))
        .ok_or_else(|| anyhow!("aucun fichier .mrpack pour ce modpack"))?;
    let bytes = http.get(&url).send().await?.error_for_status()?.bytes().await?.to_vec();
    let index = read_index(&bytes)?;
    Ok((bytes, index))
}

pub fn read_index(bytes: &[u8]) -> Result<Value> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).context("archive .mrpack invalide")?;
    let mut entry = zip.by_name("modrinth.index.json").context("modrinth.index.json absent")?;
    let mut text = String::new();
    entry.read_to_string(&mut text)?;
    Ok(serde_json::from_str(&text)?)
}

/// Loader et version demandés par le modpack.
pub fn loader_of(index: &Value) -> Result<(&'static str, String)> {
    let deps = &index["dependencies"];
    for (key, name) in [
        ("fabric-loader", "fabric"),
        ("quilt-loader", "quilt"),
        ("neoforge", "neoforge"),
        ("forge", "forge"),
    ] {
        if let Some(v) = deps[key].as_str() {
            return Ok((name, v.to_string()));
        }
    }
    bail!("loader non reconnu dans ce modpack")
}

/// Associe les empreintes SHA-1 à l'identifiant de projet Modrinth.
async fn projects_of_hashes(http: &reqwest::Client, sha1s: &[String]) -> Result<HashMap<String, String>> {
    if sha1s.is_empty() {
        return Ok(HashMap::new());
    }
    let map: HashMap<String, Value> = http
        .post(format!("{API}/version_files"))
        .json(&json!({ "hashes": sha1s, "algorithm": "sha1" }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(map
        .into_iter()
        .filter_map(|(hash, v)| v["project_id"].as_str().map(|p| (hash, p.to_string())))
        .collect())
}

/// Fichiers mods/*.jar du modpack : (nom, sha1).
fn mod_files(index: &Value) -> Vec<(String, String)> {
    index["files"]
        .as_array()
        .map(|files| {
            files
                .iter()
                .filter_map(|f| {
                    let path = f["path"].as_str()?;
                    let name = path.strip_prefix("mods/")?;
                    let sha1 = f["hashes"]["sha1"].as_str()?;
                    Some((name.to_string(), sha1.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Description et liste des mods d'un modpack.
pub async fn info(http: &reqwest::Client, project: &str) -> Result<Info> {
    let body = http
        .get(format!("{API}/project/{project}"))
        .send()
        .await?
        .error_for_status()?
        .json::<Project>()
        .await?
        .body;
    let (_, index) = latest_mrpack(http, project).await?;
    let mods = mod_files(&index);
    let hashes: Vec<String> = mods.iter().map(|(_, h)| h.clone()).collect();
    let by_hash = projects_of_hashes(http, &hashes).await?;

    let ids: HashSet<String> = by_hash.values().cloned().collect();
    let mut entries = Vec::new();
    if !ids.is_empty() {
        let ids: Vec<String> = ids.into_iter().collect();
        let projects: Vec<Value> = http
            .get(format!("{API}/projects"))
            .query(&[("ids", json!(ids).to_string())])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        for p in projects {
            entries.push(ModEntry {
                project_id: p["id"].as_str().unwrap_or("").to_string(),
                title: p["title"].as_str().unwrap_or("?").to_string(),
                slug: p["slug"].as_str().unwrap_or("").to_string(),
                icon_url: p["icon_url"].as_str().map(String::from),
            });
        }
    }
    entries.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(Info { body, mods: entries })
}

/// Chemin relatif sûr : refuse les chemins absolus et les « .. ».
fn safe_rel(path: &str) -> Result<PathBuf> {
    let p = PathBuf::from(path);
    if p.components().any(|c| !matches!(c, Component::Normal(_))) {
        bail!("chemin refusé dans le modpack : {path}");
    }
    Ok(p)
}

/// Copie les fichiers du modpack dans le dossier .minecraft de l'instance.
pub async fn apply(http: &reqwest::Client, mc_dir: &Path, index: &Value, bytes: &[u8]) -> Result<usize> {
    // 1. Fichiers listés dans l'index, sauf ceux réservés au serveur
    let mut jobs: Vec<(PathBuf, String, String)> = Vec::new();
    for f in index["files"].as_array().cloned().unwrap_or_default() {
        if f["env"]["client"].as_str() == Some("unsupported") {
            continue;
        }
        let rel = safe_rel(f["path"].as_str().unwrap_or(""))?;
        let sha1 = f["hashes"]["sha1"].as_str().unwrap_or("").to_string();
        let url = f["downloads"][0].as_str().unwrap_or("").to_string();
        if url.is_empty() {
            bail!("fichier sans adresse de téléchargement : {}", rel.display());
        }
        jobs.push((rel, sha1, url));
    }
    let count = jobs.len();
    let fetched: Vec<Result<(PathBuf, Vec<u8>)>> = stream::iter(jobs.clone())
        .map(|(rel, sha1, url)| async move {
            let data = http.get(&url).send().await?.error_for_status()?.bytes().await?.to_vec();
            if !sha1.is_empty() && sha1_bytes(&data) != sha1 {
                bail!("hash invalide pour {} : téléchargement refusé", rel.display());
            }
            Ok((rel, data))
        })
        .buffer_unordered(MAX_PARALLEL)
        .collect()
        .await;
    for item in fetched {
        let (rel, data) = item?;
        let dest = mc_dir.join(&rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&dest, &data)?;
    }

    // 2. Dossiers overrides/ et client-overrides/ (le second l'emporte)
    let mut overrides: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes.to_vec()))?;
        for prefix in ["overrides/", "client-overrides/"] {
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i)?;
                let name = entry.name().to_string();
                let Some(rel) = name.strip_prefix(prefix) else { continue };
                if entry.is_dir() || rel.is_empty() {
                    continue;
                }
                let mut data = Vec::new();
                entry.read_to_end(&mut data)?;
                overrides.push((safe_rel(rel)?, data));
            }
        }
    }
    for (rel, data) in overrides {
        let dest = mc_dir.join(&rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&dest, &data)?;
    }

    // 3. Mods reconnus : enregistrés pour l'interface (installés, description, etc.)
    let mods_dir = mc_dir.join("mods");
    let mods = mod_files(index);
    let hashes: Vec<String> = mods.iter().map(|(_, h)| h.clone()).collect();
    let by_hash = projects_of_hashes(http, &hashes).await?;
    for (name, sha1) in mods {
        if let Some(project) = by_hash.get(&sha1) {
            mods_index::record(&mods_dir, &name, project)?;
        }
    }
    Ok(count)
}
