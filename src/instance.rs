//! Instances isolées : chaque instance a son dossier, ses fichiers liés depuis le cache.

use crate::cache::Cache;
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
pub struct InstanceMeta {
    pub name: String,
    /// Dernier lancement (secondes depuis l'époque Unix), 0 = jamais lancée
    #[serde(default)]
    pub last_played: u64,
    pub minecraft_version: String,
    pub main_class: String,
    pub asset_index: String,
    /// Racine des assets (le cache, qui contient objects/)
    pub assets_dir: String,
    /// Chemins relatifs à l'instance
    pub classpath: Vec<String>,
    /// Arguments JVM et de jeu avec placeholders ${...}, substitués au lancement
    pub jvm_args: Vec<String>,
    pub game_args: Vec<String>,
    /// « vanilla » (vide accepté) ou « fabric »
    #[serde(default)]
    pub loader: String,
    #[serde(default)]
    pub loader_version: String,
    /// Réglages personnalisés de l'instance (vides = valeurs globales)
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub memory: String,
    #[serde(default)]
    pub java: String,
    #[serde(default)]
    pub extra_jvm_args: String,
    #[serde(default)]
    pub notes: String,
    /// Icône copiée dans le dossier de l'instance
    #[serde(default)]
    pub icon: String,
    /// Groupe d'affichage (ex. « Survie », « Créatif »)
    #[serde(default)]
    pub group: String,
}

pub struct Instance {
    pub root: PathBuf,
}

impl Instance {
    pub fn create(instances_dir: &Path, name: &str) -> Result<Self> {
        let root = instances_dir.join(name);
        std::fs::create_dir_all(root.join("libraries"))?;
        std::fs::create_dir_all(root.join(".minecraft"))?;
        std::fs::create_dir_all(root.join("natives"))?;
        Ok(Self { root })
    }

    /// Lie un fichier du cache dans l'instance (hardlink si possible, copie sinon).
    pub fn link(&self, cache: &Cache, sha1: &str, rel: &Path) -> Result<PathBuf> {
        let src = cache.object_path(sha1);
        let dst = self.root.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if dst.exists() {
            std::fs::remove_file(&dst)?;
        }
        if std::fs::hard_link(&src, &dst).is_err() {
            std::fs::copy(&src, &dst)
                .with_context(|| format!("copie de {}", src.display()))?;
        }
        Ok(dst)
    }

    pub fn write_meta(&self, meta: &InstanceMeta) -> Result<()> {
        std::fs::write(self.root.join("instance.json"), serde_json::to_vec_pretty(meta)?)?;
        Ok(())
    }
}

/// Extrait les .so d'un jar natif (LWJGL, etc.) dans le dossier natives.
pub fn extract_natives(jar: &Path, dest: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(jar)?)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if name.starts_with("META-INF") || !(name.ends_with(".so") || name.ends_with(".dll")) {
            continue;
        }
        let file_name = Path::new(&name)
            .file_name()
            .ok_or_else(|| anyhow!("entrée invalide dans {}", jar.display()))?;
        let mut out = std::fs::File::create(dest.join(file_name))?;
        std::io::copy(&mut entry, &mut out)?;
    }
    Ok(())
}
