//! Fabric : le profil publié sur meta.fabricmc.net est fusionné avec la version Mojang.

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;

const META: &str = "https://meta.fabricmc.net/v2/versions/loader";

#[derive(Deserialize)]
struct LoaderEntry {
    loader: LoaderVersion,
}

#[derive(Deserialize)]
struct LoaderVersion {
    version: String,
    stable: bool,
}

/// Bibliothèque Fabric : chemin dans l'instance, URL de téléchargement et SHA-1 officiel.
pub struct FabricLib {
    pub path: String,
    pub url: String,
    pub sha1: String,
}

/// Dernière version stable de Fabric pour une version de Minecraft.
pub async fn latest_stable(http: &reqwest::Client, mc: &str) -> Result<String> {
    let list: Vec<LoaderEntry> = http
        .get(format!("{META}/{mc}"))
        .send()
        .await?
        .error_for_status()
        .context("Fabric ne supporte pas cette version de Minecraft")?
        .json()
        .await?;
    list.into_iter()
        .find(|e| e.loader.stable)
        .map(|e| e.loader.version)
        .ok_or_else(|| anyhow!("aucune version stable de Fabric pour {mc}"))
}

/// Profil de lancement Fabric (mainClass, arguments, bibliothèques).
pub async fn profile(http: &reqwest::Client, mc: &str, loader_version: &str) -> Result<Value> {
    Ok(http
        .get(format!("{META}/{mc}/{loader_version}/profile/json"))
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

/// Lit les bibliothèques du profil. Le SHA-1 officiel est lu à côté de chaque jar sur le dépôt Maven.
pub async fn libraries(http: &reqwest::Client, profile: &Value) -> Result<Vec<FabricLib>> {
    let entries = profile["libraries"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::with_capacity(entries.len());
    for lib in entries {
        let name = lib["name"].as_str().context("bibliothèque Fabric sans nom")?;
        let base = lib["url"]
            .as_str()
            .unwrap_or("https://libraries.minecraft.net/")
            .trim_end_matches('/');
        let path = maven_path(name)?;
        let url = format!("{base}/{path}");
        let sha1 = http
            .get(format!("{url}.sha1"))
            .send()
            .await?
            .error_for_status()
            .with_context(|| format!("SHA-1 introuvable pour {name}"))?
            .text()
            .await?;
        let sha1 = sha1
            .split_whitespace()
            .next()
            .context("SHA-1 vide")?
            .to_string();
        out.push(FabricLib { path, url, sha1 });
    }
    Ok(out)
}
