//! Fabric et Quilt : le profil publié par le loader est fusionné avec la version Mojang.

use crate::cache::sha1_bytes;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

pub const FABRIC: &str = "https://meta.fabricmc.net/v2/versions/loader";
pub const QUILT: &str = "https://meta.quiltmc.org/v3/versions/loader";

/// Adresse du service de métadonnées du loader demandé.
pub fn meta_base(loader: &str) -> Result<&'static str> {
    match loader {
        "fabric" => Ok(FABRIC),
        "quilt" => Ok(QUILT),
        other => bail!("loader « {other} » non supporté (vanilla, fabric ou quilt)"),
    }
}

pub struct FabricLib {
    pub path: String,
    pub url: String,
    pub sha1: String,
}

/// Dernière version stable du loader pour une version de Minecraft.
pub async fn latest_stable(http: &reqwest::Client, base: &str, mc: &str) -> Result<String> {
    let list: Vec<Value> = http
        .get(format!("{base}/{mc}"))
        .send()
        .await?
        .error_for_status()
        .context("ce loader ne supporte pas cette version de Minecraft")?
        .json()
        .await?;
    list.iter()
        .find(|e| e.get("loader").unwrap_or(e)["stable"].as_bool().unwrap_or(true))
        .and_then(|e| e.get("loader").unwrap_or(e)["version"].as_str().map(String::from))
        .ok_or_else(|| anyhow!("aucune version stable du loader pour {mc}"))
}

pub async fn profile(http: &reqwest::Client, base: &str, mc: &str, loader_version: &str) -> Result<Value> {
    Ok(http
        .get(format!("{base}/{mc}/{loader_version}/profile/json"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// « groupe:artefact:version[:classifieur] » → « groupe/artefact/version/artefact-version.jar »
pub fn maven_path(name: &str) -> Result<String> {
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() < 3 {
        bail!("nom de bibliothèque invalide : {name}");
    }
    let (group, artifact, version) = (parts[0], parts[1], parts[2]);
    let classifier = parts.get(3).map(|c| format!("-{c}")).unwrap_or_default();
    Ok(format!(
        "{}/{artifact}/{version}/{artifact}-{version}{classifier}.jar",
        group.replace('.', "/")
    ))
}

/// Bibliothèques du profil. Le SHA-1 officiel est lu à côté de chaque jar sur le dépôt Maven.
pub async fn libraries(http: &reqwest::Client, profile: &Value) -> Result<Vec<FabricLib>> {
    let entries = profile["libraries"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::with_capacity(entries.len());
    for lib in entries {
        let name = lib["name"].as_str().context("bibliothèque sans nom")?;
        let base = lib["url"]
            .as_str()
            .unwrap_or("https://libraries.minecraft.net/")
            .trim_end_matches('/');
        let path = maven_path(name)?;
        let url = format!("{base}/{path}");
        // SHA-1 publié à côté du jar ; sinon on le calcule à partir du fichier téléchargé
        let published = match http.get(format!("{url}.sha1")).send().await {
            Ok(r) => match r.error_for_status() {
                Ok(r) => r.text().await.ok().and_then(|t| t.split_whitespace().next().map(String::from)),
                Err(_) => None,
            },
            Err(_) => None,
        };
        let sha1 = match published {
            Some(h) => h,
            None => {
                let bytes = http.get(&url).send().await?.error_for_status()?.bytes().await?;
                sha1_bytes(&bytes)
            }
        };
        out.push(FabricLib { path, url, sha1 });
    }
    Ok(out)
}

/// Versions Fabric ou Quilt compatibles avec une version de Minecraft, stables d'abord.
/// Liste vide si le loader ne supporte pas cette version.
pub async fn loader_versions(http: &reqwest::Client, base: &str, mc: &str) -> Result<Vec<String>> {
    let resp = http.get(format!("{base}/{mc}")).send().await?;
    if !resp.status().is_success() {
        return Ok(Vec::new());
    }
    let list: Vec<Value> = resp.json().await?;
    let (mut stable, mut other) = (Vec::new(), Vec::new());
    for e in &list {
        let l = e.get("loader").unwrap_or(e);
        let Some(v) = l["version"].as_str() else { continue };
        if l["stable"].as_bool().unwrap_or(true) {
            stable.push(v.to_string());
        } else {
            other.push(v.to_string());
        }
    }
    stable.extend(other);
    Ok(stable)
}
