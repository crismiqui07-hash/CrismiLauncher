//! CurseForge : recherche et installation via l'API officielle. Une clé d'API gratuite est nécessaire.

use crate::cache::sha1_bytes;
use crate::modrinth::Hit;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

const API: &str = "https://api.curseforge.com/v1";
const GAME_MINECRAFT: u32 = 432;
const CLASS_MODS: u32 = 6;

/// Identifiant de loader utilisé par CurseForge.
fn loader_type(loader: &str) -> Result<u32> {
    match loader {
        "forge" => Ok(1),
        "fabric" => Ok(4),
        "quilt" => Ok(5),
        "neoforge" => Ok(6),
        other => bail!("loader « {other} » non supporté par CurseForge"),
    }
}

/// Envoie la requête et lit le JSON. Un 403 signifie en pratique une clé absente ou refusée.
async fn json(req: reqwest::RequestBuilder) -> Result<Value> {
    let resp = req.send().await?;
    if resp.status() == reqwest::StatusCode::FORBIDDEN {
        bail!(
            "CurseForge refuse cette requête (403). La recherche exige une clé « Third-Party API Key » \
             (formulaire sur docs.curseforge.com, approbation Overwolf) : une clé Studios ne donne pas accès à la recherche. \
             En attendant, installe un mod directement par son identifiant CurseForge."
        );
    }
    Ok(resp.error_for_status()?.json().await?)
}

fn get(http: &reqwest::Client, key: &str, url: &str, query: &[(&str, String)]) -> reqwest::RequestBuilder {
    http.get(url).header("x-api-key", key).query(query)
}

/// Recherche de mods compatibles. Les identifiants sont préfixés « cf: » pour les distinguer de Modrinth.
pub async fn search(
    http: &reqwest::Client,
    key: &str,
    query: &str,
    mc: &str,
    loader: &str,
    offset: u32,
) -> Result<Vec<Hit>> {
    let params = [
        ("gameId", GAME_MINECRAFT.to_string()),
        ("classId", CLASS_MODS.to_string()),
        ("gameVersion", mc.to_string()),
        ("modLoaderType", loader_type(loader)?.to_string()),
        ("searchFilter", query.trim().to_string()),
        ("sortField", "2".to_string()),
        ("sortOrder", "desc".to_string()),
        ("pageSize", "30".to_string()),
        ("index", offset.to_string()),
    ];
    let resp: Value = json(get(http, key, &format!("{API}/mods/search"), &params)).await?;

    let data = resp["data"].as_array().cloned().unwrap_or_default();
    Ok(data
        .iter()
        .map(|m| Hit {
            project_id: format!("cf:{}", m["id"]),
            slug: m["slug"].as_str().unwrap_or("").to_string(),
            title: m["name"].as_str().unwrap_or("?").to_string(),
            author: m["authors"][0]["name"].as_str().unwrap_or("").to_string(),
            description: m["summary"].as_str().unwrap_or("").to_string(),
            downloads: m["downloadCount"].as_u64().unwrap_or(0),
            icon_url: m["logo"]["thumbnailUrl"].as_str().map(String::from),
            categories: m["categories"]
                .as_array()
                .map(|c| c.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect())
                .unwrap_or_default(),
            gallery: m["screenshots"]
                .as_array()
                .map(|s| s.iter().filter_map(|x| x["url"].as_str().map(String::from)).collect())
                .unwrap_or_default(),
        })
        .collect())
}

/// Installe des mods CurseForge et leurs dépendances obligatoires.
/// Certains auteurs interdisent le téléchargement par l'API : dans ce cas on l'indique clairement.
pub async fn install(
    http: &reqwest::Client,
    key: &str,
    mc: &str,
    loader: &str,
    roots: &[String],
    mods_dir: &Path,
) -> Result<Vec<String>> {
    std::fs::create_dir_all(mods_dir)?;
    let ty = loader_type(loader)?.to_string();
    let mut queue: Vec<String> = roots.iter().map(|r| r.trim_start_matches("cf:").to_string()).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut installed = Vec::new();

    while let Some(id) = queue.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let query = [
            ("gameVersion", mc.to_string()),
            ("modLoaderType", ty.clone()),
            ("pageSize", "50".to_string()),
        ];
        let resp: Value = json(get(http, key, &format!("{API}/mods/{id}/files"), &query)).await?;
        let files = resp["data"].as_array().cloned().unwrap_or_default();
        let file = files
            .iter()
            .find(|f| f["downloadUrl"].is_string())
            .ok_or_else(|| {
                anyhow!("l'auteur du mod {id} n'autorise pas le téléchargement par l'API : télécharge-le sur CurseForge")
            })?;

        let name = file["fileName"].as_str().context("fichier sans nom")?.to_string();
        if name.contains('/') || name.contains("..") {
            bail!("nom de fichier refusé : {name}");
        }
        let dest = mods_dir.join(&name);
        if !dest.exists() {
            let url = file["downloadUrl"].as_str().unwrap_or_default();
            let bytes = http.get(url).send().await?.error_for_status()?.bytes().await?;
            let expected = file["hashes"]
                .as_array()
                .and_then(|h| h.iter().find(|x| x["algo"] == 1))
                .and_then(|x| x["value"].as_str().map(String::from));
            if let Some(exp) = expected {
                if sha1_bytes(&bytes) != exp {
                    bail!("hash invalide pour {name} : téléchargement refusé");
                }
            }
            std::fs::write(&dest, &bytes)?;
            crate::mods_index::record(mods_dir, &name, &format!("cf:{id}"))?;
            installed.push(name);
        }

        // Dépendances obligatoires (relationType 3 = required)
        for dep in file["dependencies"].as_array().cloned().unwrap_or_default() {
            if dep["relationType"] == 3 {
                queue.push(dep["modId"].to_string());
            }
        }
    }
    Ok(installed)
}

/// Description complète d'un mod, convertie du HTML en texte.
pub async fn description(http: &reqwest::Client, key: &str, id: &str) -> Result<String> {
    let resp: Value = json(get(http, key, &format!("{API}/mods/{id}/description"), &[])).await?;
    Ok(strip_html(resp["data"].as_str().unwrap_or("")))
}

fn strip_html(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Classes CurseForge : resource packs, shader packs, modpacks.
pub const CLASS_RESOURCEPACKS: u32 = 12;
pub const CLASS_SHADERS: u32 = 6552;
pub const CLASS_MODPACKS: u32 = 4471;

fn hit_from(m: &Value) -> Hit {
    Hit {
        project_id: format!("cf:{}", m["id"]),
        slug: m["slug"].as_str().unwrap_or("").to_string(),
        title: m["name"].as_str().unwrap_or("?").to_string(),
        author: m["authors"][0]["name"].as_str().unwrap_or("").to_string(),
        description: m["summary"].as_str().unwrap_or("").to_string(),
        downloads: m["downloadCount"].as_u64().unwrap_or(0),
        icon_url: m["logo"]["thumbnailUrl"].as_str().map(String::from),
        categories: m["categories"]
            .as_array()
            .map(|c| c.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect())
            .unwrap_or_default(),
        gallery: m["screenshots"]
            .as_array()
            .map(|s| s.iter().filter_map(|x| x["url"].as_str().map(String::from)).collect())
            .unwrap_or_default(),
    }
}

/// Recherche CurseForge pour une classe donnée (packs, shaders, modpacks), sans filtre de loader.
pub async fn search_class(
    http: &reqwest::Client,
    key: &str,
    class: u32,
    query: &str,
    mc: &str,
    offset: u32,
) -> Result<Vec<Hit>> {
    let mut params = vec![
        ("gameId", GAME_MINECRAFT.to_string()),
        ("classId", class.to_string()),
        ("searchFilter", query.trim().to_string()),
        ("sortField", "2".to_string()),
        ("sortOrder", "desc".to_string()),
        ("pageSize", "30".to_string()),
        ("index", offset.to_string()),
    ];
    if !mc.trim().is_empty() {
        params.push(("gameVersion", mc.trim().to_string()));
    }
    let resp: Value = json(get(http, key, &format!("{API}/mods/search"), &params)).await?;
    Ok(resp["data"].as_array().cloned().unwrap_or_default().iter().map(hit_from).collect())
}

/// Installe un resource pack ou un shader pack CurseForge dans `dir`. Renvoie le nom du fichier.
pub async fn install_pack(http: &reqwest::Client, key: &str, id: &str, mc: &str, dir: &Path) -> Result<String> {
    std::fs::create_dir_all(dir)?;
    let mut query = vec![("pageSize", "50".to_string())];
    if !mc.trim().is_empty() {
        query.push(("gameVersion", mc.trim().to_string()));
    }
    let resp: Value = json(get(http, key, &format!("{API}/mods/{id}/files"), &query)).await?;
    let file = resp["data"]
        .as_array()
        .and_then(|a| a.iter().find(|f| f["downloadUrl"].is_string()))
        .ok_or_else(|| anyhow!("l'auteur n'autorise pas le téléchargement par l'API : télécharge le pack sur CurseForge"))?;
    let name = file["fileName"].as_str().context("fichier sans nom")?.to_string();
    if name.contains('/') || name.contains("..") {
        bail!("nom de fichier refusé : {name}");
    }
    let url = file["downloadUrl"].as_str().unwrap_or_default();
    let bytes = http.get(url).send().await?.error_for_status()?.bytes().await?;
    std::fs::write(dir.join(&name), &bytes)?;
    Ok(name)
}

/// Dernier fichier téléchargeable d'un modpack CurseForge : (archive, manifest.json lu dans l'archive).
pub async fn latest_modpack(http: &reqwest::Client, key: &str, id: &str) -> Result<(Vec<u8>, Value)> {
    let resp: Value = json(get(http, key, &format!("{API}/mods/{id}/files"), &[("pageSize", "1".to_string())])).await?;
    let file = resp["data"]
        .as_array()
        .and_then(|a| a.iter().find(|f| f["downloadUrl"].is_string()))
        .ok_or_else(|| anyhow!("aucun fichier de modpack téléchargeable pour ce projet"))?;
    let url = file["downloadUrl"].as_str().unwrap_or_default();
    let bytes = http.get(url).send().await?.error_for_status()?.bytes().await?.to_vec();
    let manifest = read_manifest(&bytes)?;
    Ok((bytes, manifest))
}

fn read_manifest(bytes: &[u8]) -> Result<Value> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let mut entry = zip.by_name("manifest.json").context("manifest.json absent du modpack")?;
    let mut text = String::new();
    entry.read_to_string(&mut text)?;
    Ok(serde_json::from_str(&text)?)
}

/// Loader et version du modpack, d'après manifest.json (ex. « fabric-0.15.11 »).
pub fn cf_loader(manifest: &Value) -> Result<(&'static str, String)> {
    let loaders = manifest["minecraft"]["modLoaders"].as_array().context("modpack sans loader")?;
    let primary = loaders
        .iter()
        .find(|l| l["primary"].as_bool() == Some(true))
        .or(loaders.first())
        .and_then(|l| l["id"].as_str())
        .context("identifiant de loader absent")?;
    let (name, version) = primary.split_once('-').context("identifiant de loader inattendu")?;
    let loader = match name {
        "fabric" => "fabric",
        "forge" => "forge",
        "neoforge" => "neoforge",
        "quilt" => "quilt",
        other => bail!("loader non pris en charge : {other}"),
    };
    Ok((loader, version.to_string()))
}

/// Installe les mods d'un modpack CurseForge (manifest.json) et copie son dossier overrides/.
pub async fn apply_modpack(http: &reqwest::Client, key: &str, mc_dir: &Path, manifest: &Value, zip_bytes: &[u8]) -> Result<usize> {
    use std::io::Read;
    let mods_dir = mc_dir.join("mods");
    std::fs::create_dir_all(&mods_dir)?;
    let mut count = 0usize;
    let mut blocked: Vec<String> = Vec::new();
    for f in manifest["files"].as_array().cloned().unwrap_or_default() {
        let pid = f["projectID"].as_u64().context("projectID manquant")?;
        let fid = f["fileID"].as_u64().context("fileID manquant")?;
        let info: Value = json(get(http, key, &format!("{API}/mods/{pid}/files/{fid}"), &[])).await?;
        let data = &info["data"];
        let name = data["fileName"].as_str().context("fichier sans nom")?.to_string();
        if name.contains('/') || name.contains("..") {
            bail!("nom de fichier refusé : {name}");
        }
        let Some(url) = data["downloadUrl"].as_str() else {
            blocked.push(name);
            continue;
        };
        let bytes = http.get(url).send().await?.error_for_status()?.bytes().await?;
        std::fs::write(mods_dir.join(&name), &bytes)?;
        crate::mods_index::record(&mods_dir, &name, &format!("cf:{pid}"))?;
        count += 1;
    }
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(rel) = entry.name().strip_prefix("overrides/").map(String::from) else { continue };
        if rel.is_empty() || entry.is_dir() || rel.contains("..") || rel.starts_with('/') {
            continue;
        }
        let dest = mc_dir.join(&rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        std::fs::write(dest, buf)?;
    }
    if !blocked.is_empty() {
        bail!(
            "{count} mod(s) installé(s), mais {} ne peut(vent) pas être téléchargé(s) par l'API (auteur) : {}",
            blocked.len(),
            blocked.join(", ")
        );
    }
    Ok(count)
}

/// Lit manifest.json d'une archive de modpack CurseForge déjà en mémoire.
pub fn read_manifest_from(bytes: &[u8]) -> Result<Value> {
    read_manifest(bytes)
}
