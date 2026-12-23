//! Resource packs et shader packs (Modrinth), et import de jars OptiFine dans une instance.

use crate::cache::sha1_bytes;
use crate::modrinth::{Hit, API};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};

/// Types de packs gérés par le lanceur.
pub const KINDS: [&str; 2] = ["resourcepack", "shader"];

/// Dossier des packs d'une instance (à l'intérieur de .minecraft).
pub fn pack_dir(minecraft_dir: &Path, kind: &str) -> PathBuf {
    match kind {
        "shader" => minecraft_dir.join("shaderpacks"),
        _ => minecraft_dir.join("resourcepacks"),
    }
}

/// Loaders acceptés par chaque type de pack. Un resource pack ne dépend d'aucun loader ;
/// un shader pack demande Iris (Fabric/Quilt/Forge) ou OptiFine.
fn loaders_for(kind: &str) -> &'static [&'static str] {
    match kind {
        "shader" => &["iris", "optifine"],
        _ => &["minecraft"],
    }
}

pub fn check_kind(kind: &str) -> Result<()> {
    if KINDS.contains(&kind) {
        Ok(())
    } else {
        bail!("type de pack inconnu « {kind} » (resourcepack ou shader)")
    }
}

/// Recherche de packs sur Modrinth, filtrée par version de Minecraft si elle est connue.
pub async fn search(
    http: &reqwest::Client,
    kind: &str,
    query: &str,
    mc: &str,
    offset: u32,
) -> Result<Vec<Hit>> {
    check_kind(kind)?;
    let mut facets = vec![json!([format!("project_type:{kind}")])];
    if !mc.trim().is_empty() {
        facets.push(json!([format!("versions:{}", mc.trim())]));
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
    #[derive(Deserialize)]
    struct Resp {
        hits: Vec<Hit>,
    }
    let resp: Resp = http
        .get(format!("{API}/search"))
        .query(&params)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp.hits)
}

#[derive(Deserialize)]
struct Version {
    files: Vec<VersionFile>,
}

#[derive(Deserialize)]
struct VersionFile {
    url: String,
    filename: String,
    primary: bool,
    hashes: Hashes,
}

#[derive(Deserialize)]
struct Hashes {
    sha1: String,
}

/// Installe la version compatible d'un pack dans le dossier donné, après vérification SHA-1.
/// Renvoie le nom du fichier installé.
pub async fn install(
    http: &reqwest::Client,
    dir: &Path,
    kind: &str,
    project: &str,
    mc: &str,
) -> Result<String> {
    check_kind(kind)?;
    let mut last_error = None;
    for loader in loaders_for(kind) {
        let mut params = vec![("loaders", json!([loader]).to_string())];
        if !mc.trim().is_empty() {
            params.push(("game_versions", json!([mc.trim()]).to_string()));
        }
        let versions: Vec<Version> = http
            .get(format!("{API}/project/{project}/version"))
            .query(&params)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let Some(version) = versions.into_iter().next() else {
            last_error = Some(format!("aucune version « {loader} » pour Minecraft {mc}"));
            continue;
        };
        let file = version
            .files
            .iter()
            .find(|f| f.primary)
            .or(version.files.first())
            .context("aucun fichier pour ce pack")?;
        if file.filename.contains('/') || file.filename.contains("..") {
            bail!("nom de fichier refusé : {}", file.filename);
        }
        let bytes = http.get(&file.url).send().await?.error_for_status()?.bytes().await?;
        if sha1_bytes(&bytes) != file.hashes.sha1 {
            bail!("hash invalide pour {} : installation refusée", file.filename);
        }
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(&file.filename), &bytes)?;
        return Ok(file.filename.clone());
    }
    bail!(last_error.unwrap_or_else(|| "aucune version compatible".into()))
}

/// Noms des packs installés (fichiers .zip ou dossiers), triés.
pub fn list(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// Supprime un pack installé (fichier ou dossier).
pub fn remove(dir: &Path, file: &str) -> Result<()> {
    if file.is_empty() || file.contains('/') || file.contains('\\') || file.contains("..") {
        bail!("nom de pack invalide");
    }
    let path = dir.join(file);
    if path.is_dir() {
        std::fs::remove_dir_all(&path)?;
    } else {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

/// Copie un jar OptiFine dans les mods d'une instance Forge.
/// OptiFine n'est pas téléchargé par le lanceur : le jar doit venir de optifine.net.
pub fn import_optifine(jar: &Path, mods_dir: &Path, loader: &str) -> Result<String> {
    if loader != "forge" {
        bail!("OptiFine s'installe sur une instance Forge (les instances Fabric et Quilt utilisent Sodium et Iris)");
    }
    let name = jar
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .context("chemin de fichier invalide")?;
    let lower = name.to_lowercase();
    if !lower.ends_with(".jar") || !lower.contains("optifine") {
        bail!("« {name} » n'est pas un jar OptiFine (le nom doit contenir « OptiFine » et finir par .jar)");
    }
    std::fs::create_dir_all(mods_dir)?;
    std::fs::copy(jar, mods_dir.join(&name))?;
    Ok(name)
}
