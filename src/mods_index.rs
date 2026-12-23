//! Index des mods installés par CrismiLauncher : nom du fichier → identifiant du projet Modrinth.
//! Permet de savoir quels mods de la recherche sont déjà installés.

use anyhow::Result;
use std::collections::BTreeMap;
use std::path::Path;

const INDEX: &str = "crismi-mods.json";

pub fn load(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read(dir.join(INDEX))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

fn save(dir: &Path, map: &BTreeMap<String, String>) -> Result<()> {
    std::fs::write(dir.join(INDEX), serde_json::to_vec_pretty(map)?)?;
    Ok(())
}

pub fn record(dir: &Path, file: &str, project: &str) -> Result<()> {
    let mut map = load(dir);
    map.insert(file.to_string(), project.to_string());
    save(dir, &map)
}

pub fn forget(dir: &Path, file: &str) -> Result<()> {
    let mut map = load(dir);
    map.remove(file);
    save(dir, &map)
}

pub fn rename(dir: &Path, from: &str, to: &str) -> Result<()> {
    let mut map = load(dir);
    if let Some(project) = map.remove(from) {
        map.insert(to.to_string(), project);
        save(dir, &map)?;
    }
    Ok(())
}
