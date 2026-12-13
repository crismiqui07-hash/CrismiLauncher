//! Cache adressé par contenu (SHA-1) partagé entre toutes les instances.

use anyhow::Result;
use sha1::{Digest, Sha1};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Chemin de l'objet : objects/ab/abcdef...
    pub fn object_path(&self, sha1: &str) -> PathBuf {
        self.root.join("objects").join(&sha1[..2]).join(sha1)
    }
}

/// Calcule le SHA-1 d'un fichier en streaming (pas de chargement complet en RAM).
pub fn sha1_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn sha1_bytes(data: &[u8]) -> String {
    hex::encode(Sha1::digest(data))
}
