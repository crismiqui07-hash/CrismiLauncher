//! Recherche et installation de mods via l'API publique de Modrinth (sans clé).

use crate::cache::sha1_bytes;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashSet, VecDeque};
use std::path::Path;

const API: &str = "https://api.modrinth.com/v2";

#[derive(Deserialize, Serialize, Clone)]
pub struct Hit {
    pub project_id: String,
    #[serde(default)]
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    pub description: String,
    pub downloads: u64,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub gallery: Vec<String>,
}

#[derive(Deserialize)]
struct SearchResp {
    hits: Vec<Hit>,
}

#[derive(Deserialize, Clone)]
struct Version {
    project_id: String,
    files: Vec<VersionFile>,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize, Clone)]
struct VersionFile {
    url: String,
    filename: String,
    primary: bool,
    hashes: Hashes,
}

#[derive(Deserialize, Clone)]
struct Hashes {
    sha1: String,
}

#[derive(Deserialize, Clone)]
struct Dependency {
    project_id: Option<String>,
    dependency_type: String,
}

/// Recherche des mods compatibles. Sans texte, renvoie les mods les plus téléchargés.
pub async fn search(
    http: &reqwest::Client,
    query: &str,
    mc: &str,
    loader: &str,
    offset: u32,
    category: Option<&str>,
) -> Result<Vec<Hit>> {
    let mut facets = vec![
        json!(["project_type:mod"]),
        json!([format!("versions:{mc}")]),
        json!([format!("categories:{loader}")]),
    ];
    if let Some(c) = category {
        facets.push(json!([format!("categories:{c}")]));
    }
    let facets = serde_json::Value::Array(facets).to_string();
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

/// Fiche complète d'un projet : la description (markdown) n'est présente que ici.
#[derive(Deserialize, Serialize, Default)]
pub struct Project {
    #[serde(default)]
    pub body: String,
}

pub async fn project(http: &reqwest::Client, id: &str) -> Result<Project> {
    Ok(http
        .get(format!("{API}/project/{id}"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// Dernière version compatible d'un projet (identifiant ou slug).
async fn best_version(http: &reqwest::Client, project: &str, mc: &str, loader: &str) -> Result<Option<Version>> {
    let versions: Vec<Version> = http
        .get(format!("{API}/project/{project}/version"))
        .query(&[
            ("loaders", json!([loader]).to_string()),
            ("game_versions", json!([mc]).to_string()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(versions.into_iter().next())
}

/// Installe un mod et ses dépendances obligatoires. Retourne les fichiers ajoutés.
pub async fn install_with_deps(
    http: &reqwest::Client,
    root_project: &str,
    mc: &str,
    loader: &str,
    mods_dir: &Path,
) -> Result<Vec<String>> {
    std::fs::create_dir_all(mods_dir)?;
    let mut queue = VecDeque::from([root_project.to_string()]);
    let mut seen: HashSet<String> = HashSet::new();
    let mut installed = Vec::new();

    while let Some(project) = queue.pop_front() {
        if !seen.insert(project.clone()) {
            continue;
        }
        let version = best_version(http, &project, mc, loader)
            .await?
            .ok_or_else(|| anyhow!("aucune version de « {project} » pour Minecraft {mc} ({loader})"))?;
        let file = version
            .files
            .iter()
            .find(|f| f.primary)
            .or(version.files.first())
            .ok_or_else(|| anyhow!("aucun fichier pour « {project} »"))?;

        if file.filename.contains('/') || file.filename.contains("..") {
            bail!("nom de fichier refusé : {}", file.filename);
        }
        let dest = mods_dir.join(&file.filename);
        if !dest.exists() {
            let bytes = http.get(&file.url).send().await?.error_for_status()?.bytes().await?;
            if sha1_bytes(&bytes) != file.hashes.sha1 {
                bail!("hash invalide pour {} : téléchargement refusé", file.filename);
            }
            std::fs::write(&dest, &bytes)?;
            crate::mods_index::record(mods_dir, &file.filename, &version.project_id)?;
            installed.push(file.filename.clone());
        }

        for dep in version.dependencies.iter().filter(|d| d.dependency_type == "required") {
            if let Some(pid) = &dep.project_id {
                queue.push_back(pid.clone());
            }
        }
    }
    Ok(installed)
}
