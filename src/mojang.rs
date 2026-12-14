//! Structures des métadonnées officielles Mojang (piston-meta).

use anyhow::Result;
use serde::Deserialize;
use std::collections::HashMap;

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Deserialize)]
pub struct Manifest {
    pub versions: Vec<VersionEntry>,
}

#[derive(Deserialize, Clone)]
pub struct VersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub sha1: String,
}

#[derive(Deserialize)]
pub struct VersionJson {
    #[serde(rename = "mainClass")]
    pub main_class: String,
    pub downloads: Downloads,
    pub libraries: Vec<Library>,
    #[serde(rename = "assetIndex")]
    pub asset_index: AssetIndexRef,
    /// Format moderne (1.13+) : arguments JVM et jeu avec règles
    pub arguments: Option<Arguments>,
    /// Format ancien (< 1.13) : une seule chaîne d'arguments de jeu
    #[serde(rename = "minecraftArguments")]
    pub minecraft_arguments: Option<String>,
}

#[derive(Deserialize)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<serde_json::Value>,
    #[serde(default)]
    pub jvm: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
pub struct Downloads {
    pub client: Artifact,
}

#[derive(Deserialize, Clone)]
pub struct Artifact {
    pub sha1: String,
    pub url: String,
    pub path: Option<String>,
}

#[derive(Deserialize)]
pub struct Library {
    pub name: String,
    #[serde(default)]
    pub rules: Vec<Rule>,
    pub downloads: Option<LibDownloads>,
}

#[derive(Deserialize)]
pub struct LibDownloads {
    pub artifact: Option<Artifact>,
}

#[derive(Deserialize)]
pub struct Rule {
    pub action: String,
    pub os: Option<OsRule>,
    pub features: Option<serde_json::Value>,
}

#[derive(Deserialize)]
pub struct OsRule {
    pub name: Option<String>,
    pub arch: Option<String>,
}

#[derive(Deserialize)]
pub struct AssetIndexRef {
    pub id: String,
    pub sha1: String,
    pub url: String,
}

#[derive(Deserialize)]
pub struct AssetIndex {
    pub objects: HashMap<String, AssetObject>,
}

#[derive(Deserialize)]
pub struct AssetObject {
    pub hash: String,
}

pub async fn fetch_manifest(client: &reqwest::Client) -> Result<Manifest> {
    Ok(client.get(MANIFEST_URL).send().await?.error_for_status()?.json().await?)
}

/// Nom du système pour les règles et les natives Mojang.
pub fn os_name() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

/// Évalue les règles pour le système courant. Les règles liées à une fonctionnalité
/// (démo, résolution personnalisée...) ne sont jamais activées.
pub fn rules_allow_linux(rules: &[Rule]) -> bool {
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        let applies = rule.features.is_none()
            && match &rule.os {
                None => true,
                Some(os) => {
                    os.arch.is_none() && os.name.as_deref().map_or(true, |n| n == os_name())
                }
            };
        if applies {
            allowed = rule.action == "allow";
        }
    }
    allowed
}

/// Transforme la liste d'arguments Mojang (chaînes ou objets avec règles) en simple liste.
pub fn flatten_args(values: &[serde_json::Value]) -> Vec<String> {
    let mut out = Vec::new();
    for v in values {
        match v {
            serde_json::Value::String(s) => out.push(s.clone()),
            serde_json::Value::Object(_) => {
                let rules: Vec<Rule> = v
                    .get("rules")
                    .and_then(|r| serde_json::from_value(r.clone()).ok())
                    .unwrap_or_default();
                if !rules_allow_linux(&rules) {
                    continue;
                }
                match v.get("value") {
                    Some(serde_json::Value::String(s)) => out.push(s.clone()),
                    Some(serde_json::Value::Array(a)) => {
                        out.extend(a.iter().filter_map(|x| x.as_str().map(str::to_string)))
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}
