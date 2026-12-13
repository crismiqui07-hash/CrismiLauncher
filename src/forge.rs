//! Forge et NeoForge : l'installeur officiel est exécuté en mode client,
//! comme le fait le launcher officiel. Le profil installé est ensuite lu et intégré à l'instance.

use crate::cache::Cache;
use crate::loader::maven_path;
use crate::mojang;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
const FORGE_META: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases/net/neoforged/neoforge";
const NEOFORGE_META: &str = "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml";

/// Résultat de l'installation : ce qu'il faut ajouter à l'instance.
pub struct Installed {
    pub main_class: String,
    pub jvm_args: Vec<String>,
    pub game_args: Vec<String>,
    /// Chemins relatifs à l'instance (libraries/…) à ajouter au classpath.
    pub classpath: Vec<String>,
    pub version: String,
}

fn xml_versions(xml: &str) -> Vec<String> {
    xml.split("<version>")
        .skip(1)
        .filter_map(|s| s.split("</version>").next())
        .map(|v| v.trim().to_string())
        .collect()
}

/// Préfixe des versions NeoForge pour une version de Minecraft : 1.21.1 → 21.1.
fn neoforge_prefix(mc: &str) -> String {
    let rest = mc.strip_prefix("1.").unwrap_or(mc);
    let mut parts = rest.split('.');
    let major = parts.next().unwrap_or("0");
    let minor = parts.next().unwrap_or("0");
    format!("{major}.{minor}.")
}

/// Version demandée, sinon la plus récente disponible pour cette version de Minecraft.
async fn resolve_version(http: &reqwest::Client, loader: &str, mc: &str, wanted: Option<&str>) -> Result<String> {
    if let Some(v) = wanted {
        return Ok(v.to_string());
    }
    match loader {
        "forge" => {
            let xml = http.get(FORGE_META).send().await?.error_for_status()?.text().await?;
            let prefix = format!("{mc}-");
            xml_versions(&xml)
                .into_iter()
                .filter(|v| v.starts_with(&prefix) && !v.contains("pre") && !v.contains("beta"))
                .last()
                .map(|v| v[prefix.len()..].to_string())
                .ok_or_else(|| anyhow!("aucune version de Forge pour Minecraft {mc}"))
        }
        "neoforge" => {
            let xml = http.get(NEOFORGE_META).send().await?.error_for_status()?.text().await?;
            let prefix = neoforge_prefix(mc);
            xml_versions(&xml)
                .into_iter()
                .filter(|v| v.starts_with(&prefix) && !v.contains("beta"))
                .last()
                .ok_or_else(|| anyhow!("aucune version de NeoForge pour Minecraft {mc}"))
        }
        other => bail!("« {other} » n'est pas un loader Forge"),
    }
}

/// Identifiant complet utilisé par les dépôts : Forge = « 1.21.1-52.0.1 », NeoForge = « 21.1.100 ».
fn full_version(loader: &str, mc: &str, v: &str) -> String {
    if loader == "forge" {
        format!("{mc}-{v}")
    } else {
        v.to_string()
    }
}

fn installer_url(loader: &str, full: &str) -> String {
    if loader == "forge" {
        format!("{FORGE_MAVEN}/{full}/forge-{full}-installer.jar")
    } else {
        format!("{NEOFORGE_MAVEN}/{full}/neoforge-{full}-installer.jar")
    }
}

/// Installe Forge ou NeoForge dans l'instance et renvoie le profil à lancer.
#[allow(clippy::too_many_arguments)]
pub async fn install(
    http: &reqwest::Client,
    cache: &Cache,
    root: &Path,
    mc: &str,
    loader: &str,
    wanted: Option<&str>,
    vanilla_json: &[u8],
    vanilla_sha1: &str,
) -> Result<Installed> {
    let version = resolve_version(http, loader, mc, wanted).await?;
    let full = full_version(loader, mc, &version);
    let url = installer_url(loader, &full);
    let mc_dir = root.join(".minecraft");
    std::fs::create_dir_all(&mc_dir)?;

    // 1. Téléchargement de l'installeur (gardé pour les réinstallations)
    let installer = root.join(".installer").join(format!("{loader}-{full}-installer.jar"));
    if !installer.exists() {
        std::fs::create_dir_all(root.join(".installer"))?;
        let bytes = http
            .get(&url)
            .send()
            .await?
            .error_for_status()
            .with_context(|| format!("installeur introuvable : {url}"))?
            .bytes()
            .await?;
        std::fs::write(&installer, &bytes)?;
    }

    // 2. Ce que l'installeur attend trouver : la version Minecraft d'origine et un profil de lanceur
    let vdir = mc_dir.join("versions").join(mc);
    std::fs::create_dir_all(&vdir)?;
    let jar_dst = vdir.join(format!("{mc}.jar"));
    if !jar_dst.exists() {
        std::fs::copy(cache.object_path(vanilla_sha1), &jar_dst)?;
    }
    std::fs::write(vdir.join(format!("{mc}.json")), vanilla_json)?;
    let profiles = mc_dir.join("launcher_profiles.json");
    if !profiles.exists() {
        std::fs::write(&profiles, r#"{"profiles":{}}"#)?;
    }

    // 3. Exécution de l'installeur en mode client
    let java = std::env::var("CRISMILAUNCHER_JAVA").unwrap_or_else(|_| "java".to_string());
    println!("→ Installation de {loader} {version} avec l'installeur officiel (plusieurs minutes)");
    let status = Command::new(&java)
        .arg("-jar")
        .arg(&installer)
        .arg("--installClient")
        .arg(&mc_dir)
        .current_dir(&mc_dir)
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .with_context(|| format!("impossible de lancer Java ({java}) pour l'installeur"))?;
    if !status.success() {
        bail!("l'installeur {loader} a échoué : regarde le journal ci-dessus");
    }

    // 4. Lecture du profil installé et intégration à l'instance
    let (profile, _) = find_profile(&mc_dir, mc, loader)?;
    copy_tree(&mc_dir.join("libraries"), &root.join("libraries"))?;

    let mut classpath: Vec<String> = Vec::new();
    for lib in profile["libraries"].as_array().cloned().unwrap_or_default() {
        let Some(name) = lib["name"].as_str() else { continue };
        let Ok(rel) = maven_path(name) else { continue };
        if root.join("libraries").join(&rel).exists() {
            let entry = format!("libraries/{rel}");
            if !classpath.contains(&entry) {
                classpath.push(entry);
            }
        }
    }

    Ok(Installed {
        main_class: profile["mainClass"]
            .as_str()
            .ok_or_else(|| anyhow!("profil {loader} sans mainClass"))?
            .to_string(),
        jvm_args: json_args(&profile, "jvm"),
        game_args: json_args(&profile, "game"),
        classpath,
        version,
    })
}

fn json_args(profile: &Value, key: &str) -> Vec<String> {
    let values: &[Value] = profile["arguments"][key].as_array().map(Vec::as_slice).unwrap_or(&[]);
    mojang::flatten_args(values)
}

/// Repère le profil écrit par l'installeur : il hérite de la version Minecraft d'origine.
fn find_profile(mc_dir: &Path, mc: &str, loader: &str) -> Result<(Value, PathBuf)> {
    let mut best: Option<(i32, Value, PathBuf)> = None;
    for entry in std::fs::read_dir(mc_dir.join("versions"))? {
        let dir = entry?.path();
        if !dir.is_dir() {
            continue;
        }
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name == mc {
            continue;
        }
        let json_path = dir.join(format!("{name}.json"));
        let Ok(raw) = std::fs::read(&json_path) else { continue };
        let Ok(value) = serde_json::from_slice::<Value>(&raw) else { continue };
        if value["inheritsFrom"].as_str() != Some(mc) {
            continue;
        }
        let score = if name.contains(loader) { 2 } else { 1 };
        if best.as_ref().map_or(true, |b| score > b.0) {
            best = Some((score, value, json_path));
        }
    }
    best.map(|(_, v, p)| (v, p))
        .ok_or_else(|| anyhow!("profil {loader} introuvable après l'installation"))
}

/// Copie récursive (liens durs quand c'est possible) sans écraser ce qui existe déjà.
fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    if !src.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to)?;
        } else if !to.exists() && std::fs::hard_link(&from, &to).is_err() {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}
