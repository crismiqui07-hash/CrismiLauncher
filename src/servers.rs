//! Serveurs Minecraft locaux : création (Vanilla, Paper, Fabric), liste et suppression.
//! Chaque serveur vit dans `servers/<nom>/` (server.jar, server.properties, eula.txt, server.json).

use crate::cache::sha1_bytes;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Types de serveur pris en charge.
pub const KINDS: [&str; 3] = ["vanilla", "paper", "fabric"];

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ServerMeta {
    pub name: String,
    pub kind: String,
    pub mc: String,
    pub jar: String,
}

/// Nom de dossier sûr (lettres, chiffres, tirets, soulignés).
pub fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect()
}

pub fn server_dir(data: &Path, name: &str) -> PathBuf {
    data.join("servers").join(safe_name(name))
}

pub fn check_kind(kind: &str) -> Result<()> {
    if KINDS.contains(&kind) {
        Ok(())
    } else {
        bail!("type de serveur inconnu « {kind} » (vanilla, paper ou fabric)")
    }
}

/// Télécharge le jar serveur demandé. Renvoie (nom du fichier, contenu).
pub async fn download_jar(http: &reqwest::Client, kind: &str, mc: &str) -> Result<(String, Vec<u8>)> {
    match kind {
        "vanilla" => {
            let manifest: Value = http
                .get("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json")
                .send().await?.error_for_status()?.json().await?;
            let url = manifest["versions"]
                .as_array()
                .and_then(|vs| vs.iter().find(|v| v["id"].as_str() == Some(mc)))
                .and_then(|v| v["url"].as_str())
                .with_context(|| format!("version Minecraft « {mc} » introuvable"))?;
            let version: Value = http.get(url).send().await?.error_for_status()?.json().await?;
            let server = &version["downloads"]["server"];
            let jar_url = server["url"].as_str().context("pas de serveur officiel pour cette version")?;
            let bytes = http.get(jar_url).send().await?.error_for_status()?.bytes().await?.to_vec();
            if let Some(expected) = server["sha1"].as_str() {
                if sha1_bytes(&bytes) != expected {
                    bail!("somme de contrôle incorrecte pour le serveur officiel");
                }
            }
            Ok(("server.jar".into(), bytes))
        }
        "paper" => {
            let base = format!("https://api.papermc.io/v2/projects/paper/versions/{mc}");
            let info: Value = http.get(&base).send().await?.error_for_status()?.json().await
                .with_context(|| format!("Paper ne propose pas Minecraft « {mc} »"))?;
            let build = info["builds"].as_array().and_then(|b| b.last()).and_then(|b| b.as_u64())
                .context("aucun build Paper pour cette version")?;
            let detail: Value = http.get(format!("{base}/builds/{build}")).send().await?.error_for_status()?.json().await?;
            let file = detail["downloads"]["application"]["name"].as_str().context("nom du jar Paper introuvable")?;
            let bytes = http
                .get(format!("{base}/builds/{build}/downloads/{file}"))
                .send().await?.error_for_status()?.bytes().await?.to_vec();
            Ok(("server.jar".into(), bytes))
        }
        "fabric" => {
            let loaders: Value = http.get("https://meta.fabricmc.net/v2/versions/loader").send().await?.error_for_status()?.json().await?;
            let loader = loaders[0]["version"].as_str().context("version du loader Fabric introuvable")?;
            let installers: Value = http.get("https://meta.fabricmc.net/v2/versions/installer").send().await?.error_for_status()?.json().await?;
            let installer = installers[0]["version"].as_str().context("version de l'installeur Fabric introuvable")?;
            let url = format!("https://meta.fabricmc.net/v2/versions/loader/{mc}/{loader}/{installer}/server/jar");
            let bytes = http.get(url).send().await?.error_for_status()?.bytes().await?.to_vec();
            Ok(("server.jar".into(), bytes))
        }
        other => bail!("type de serveur inconnu « {other} »"),
    }
}

/// Crée le serveur : jar, server.properties, eula.txt et server.json.
/// Le téléchargement a lieu avant la création du dossier : un échec ne laisse rien derrière.
pub async fn create(http: &reqwest::Client, data: &Path, name: &str, kind: &str, mc: &str, accept_eula: bool) -> Result<ServerMeta> {
    check_kind(kind)?;
    let mc = mc.trim();
    if mc.is_empty() {
        bail!("indique la version de Minecraft (ex. 1.21.1)");
    }
    let dir = server_dir(data, name);
    if dir.exists() {
        bail!("un serveur « {name} » existe déjà");
    }
    let (jar, bytes) = download_jar(http, kind, mc).await?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(&jar), &bytes)?;
    std::fs::write(
        dir.join("eula.txt"),
        format!("# Acceptation de l'EULA de Minecraft : https://aka.ms/MinecraftEULA\neula={accept_eula}\n"),
    )?;
    std::fs::write(
        dir.join("server.properties"),
        "# Créé par CrismiLauncher\nserver-port=25565\nmotd=Serveur CrismiLauncher\nmax-players=20\nonline-mode=true\n",
    )?;
    let meta = ServerMeta { name: name.to_string(), kind: kind.to_string(), mc: mc.to_string(), jar };
    std::fs::write(dir.join("server.json"), serde_json::to_vec_pretty(&meta)?)?;
    Ok(meta)
}

/// Serveurs présents dans le dossier de données, triés par nom.
pub fn list(data: &Path) -> Vec<ServerMeta> {
    let mut out: Vec<ServerMeta> = std::fs::read_dir(data.join("servers"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| std::fs::read(e.path().join("server.json")).ok())
                .filter_map(|raw| serde_json::from_slice::<ServerMeta>(&raw).ok())
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn remove(data: &Path, name: &str) -> Result<()> {
    let dir = server_dir(data, name);
    if !dir.join("server.json").exists() {
        bail!("serveur « {name} » introuvable");
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
