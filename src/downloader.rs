//! Téléchargements parallèles avec vérification SHA-1 et réessais.

use crate::cache::{sha1_file, Cache};
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use sha1::{Digest, Sha1};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone)]
pub struct DownloadJob {
    pub url: String,
    pub sha1: String,
    pub name: String,
}

impl DownloadJob {
    pub fn new(url: impl Into<String>, sha1: impl Into<String>, name: impl Into<String>) -> Self {
        Self { url: url.into(), sha1: sha1.into(), name: name.into() }
    }
}

pub struct Downloader {
    pub client: reqwest::Client,
    cache: Cache,
    concurrency: usize,
}

impl Downloader {
    pub fn new(cache: Cache, concurrency: usize) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent("crismilauncher/0.1")
            .timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(concurrency)
            .build()?;
        Ok(Self { client, cache, concurrency })
    }

    /// Télécharge tous les jobs en parallèle. Retourne le nombre de fichiers réellement téléchargés.
    pub async fn fetch_all(self: Arc<Self>, jobs: Vec<DownloadJob>) -> Result<usize> {
        let total = jobs.len();
        let concurrency = self.concurrency;

        let results: Vec<Result<bool>> = stream::iter(jobs)
            .map(|job| {
                let this = self.clone();
                async move { this.fetch_one(&job).await }
            })
            .buffer_unordered(concurrency)
            .collect()
            .await;

        let mut downloaded = 0;
        for r in results {
            if r? {
                downloaded += 1;
            }
        }
        tracing::info!("{total} fichiers vérifiés, {downloaded} téléchargés");
        Ok(downloaded)
    }

    async fn fetch_one(&self, job: &DownloadJob) -> Result<bool> {
        let target = self.cache.object_path(&job.sha1);

        // Déjà présent et intact : rien à faire.
        if target.is_file() && sha1_file(&target)? == job.sha1 {
            return Ok(false);
        }
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let mut last_err = None;
        for attempt in 1..=3u64 {
            match self.download_to(job, &target).await {
                Ok(()) => {
                    tracing::debug!("OK {}", job.name);
                    return Ok(true);
                }
                Err(e) => {
                    tracing::warn!("{} : tentative {attempt} échouée ({e:#})", job.name);
                    last_err = Some(e);
                    tokio::time::sleep(Duration::from_millis(400 * attempt)).await;
                }
            }
        }
        Err(last_err.unwrap().context(format!("échec définitif de {}", job.name)))
    }

    async fn download_to(&self, job: &DownloadJob, target: &Path) -> Result<()> {
        // Écriture dans un .part puis renommage atomique : pas de fichier corrompu visible.
        let tmp = target.with_extension("part");
        let mut resp = self.client.get(&job.url).send().await?.error_for_status()?;
        let mut file = tokio::fs::File::create(&tmp).await?;
        let mut hasher = Sha1::new();

        while let Some(chunk) = resp.chunk().await? {
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        drop(file);

        let got = hex::encode(hasher.finalize());
        if got != job.sha1 {
            let _ = tokio::fs::remove_file(&tmp).await;
            bail!("hash invalide pour {} (attendu {}, obtenu {got})", job.name, job.sha1);
        }
        tokio::fs::rename(&tmp, target).await?;
        Ok(())
    }
}
