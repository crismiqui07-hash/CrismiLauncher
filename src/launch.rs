//! Construction et exécution de la commande Java.

use crate::auth::Auth;
use crate::instance::{extract_natives, InstanceMeta};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Réglages du ramasse-miettes G1 (préréglage répandu pour Minecraft) :
/// pauses plus courtes et collectes complètes évitées.
const TUNING: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:+ParallelRefProcEnabled",
    "-XX:MaxGCPauseMillis=200",
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:+DisableExplicitGC",
    "-XX:G1NewSizePercent=30",
    "-XX:G1MaxNewSizePercent=40",
    "-XX:G1HeapRegionSize=8M",
    "-XX:G1ReservePercent=20",
    "-XX:G1HeapWastePercent=5",
    "-XX:G1MixedGCCountTarget=4",
    "-XX:InitiatingHeapOccupancyPercent=15",
    "-XX:G1MixedGCLiveThresholdPercent=90",
    "-XX:G1RSetUpdatingPauseTimePercent=5",
    "-XX:SurvivorRatio=32",
    "-XX:+PerfDisableSharedMem",
    "-XX:MaxTenuringThreshold=1",
];

pub fn launch(root: &Path, meta: &InstanceMeta, java: &str, memory: &str, auth: &Auth) -> Result<()> {
    let game_dir = root.join(".minecraft");
    let natives = root.join("natives");
    let lib_dir = root.join("libraries");
    ensure_natives(&lib_dir, &natives)?;
    let natives_str = natives.display().to_string();

    let sep = if cfg!(windows) { ";" } else { ":" };
    let classpath = meta
        .classpath
        .iter()
        .map(|p| root.join(p).display().to_string())
        .collect::<Vec<_>>()
        .join(sep);

    let vars: HashMap<&str, String> = HashMap::from([
        ("natives_directory", natives_str.clone()),
        ("launcher_name", "CrismiLauncher".to_string()),
        ("launcher_version", app_version().to_string()),
        ("classpath", classpath),
        ("classpath_separator", sep.to_string()),
        ("library_directory", lib_dir.display().to_string()),
        ("version_name", meta.minecraft_version.clone()),
        ("version_type", "release".to_string()),
        ("auth_player_name", auth.name.clone()),
        ("auth_uuid", auth.uuid.clone()),
        ("auth_access_token", auth.token.clone()),
        ("auth_xuid", String::new()),
        ("clientid", String::new()),
        ("user_type", auth.user_type.to_string()),
        ("user_properties", "{}".to_string()),
        ("game_directory", game_dir.display().to_string()),
        ("assets_root", meta.assets_dir.clone()),
        ("assets_index_name", meta.asset_index.clone()),
    ]);

    // Le chemin des natives est toujours fixé ici, indépendamment du JSON Mojang.
    // C'est ce qui manquait quand liblwjgl.so n'était pas trouvé.
    let mut cmd = Command::new(java);
    cmd.current_dir(&game_dir)
        .arg(format!("-Xms{memory}"))
        .arg(format!("-Xmx{memory}"))
        .args(TUNING)
        .args(meta.extra_jvm_args.split_whitespace())
        .arg(format!("-Djava.library.path={natives_str}"))
        .arg(format!("-Dorg.lwjgl.librarypath={natives_str}"))
        .args(
            meta.jvm_args
                .iter()
                .map(|a| substitute(a, &vars))
                .filter(|a| !a.starts_with("-Djava.library.path=")),
        )
        .arg(&meta.main_class)
        .args(meta.game_args.iter().map(|a| substitute(a, &vars)));

    tracing::info!("lancement de « {} » avec {java}", meta.name);
    let status = cmd
        .status()
        .with_context(|| format!("impossible de lancer Java ({java})"))?;
    if !status.success() {
        bail!("Minecraft s'est arrêté avec {status}");
    }
    Ok(())
}

/// Si le dossier natives est vide (instance créée avec une ancienne version), on extrait
/// les jars natifs Linux depuis les bibliothèques.
fn ensure_natives(lib_dir: &Path, natives: &Path) -> Result<()> {
    std::fs::create_dir_all(natives)?;
    let has_so = std::fs::read_dir(natives)?
        .filter_map(Result::ok)
        .any(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.ends_with(".so") || n.ends_with(".dll")
        });
    if has_so {
        return Ok(());
    }

    let mut jars = Vec::new();
    collect_natives_jars(lib_dir, &mut jars)?;
    if jars.is_empty() {
        bail!("aucune bibliothèque native trouvée : relance « crismilauncher install » pour cette instance");
    }
    for jar in &jars {
        extract_natives(jar, natives)?;
    }
    tracing::info!("{} jar(s) natif(s) extrait(s)", jars.len());
    Ok(())
}

fn collect_natives_jars(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_natives_jars(&path, out)?;
        } else {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .ok_or_else(|| anyhow!("nom de fichier invalide"))?;
            if name.ends_with(&format!("-natives-{}.jar", crate::mojang::os_name())) {
                out.push(path);
            }
        }
    }
    Ok(())
}

fn substitute(arg: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = arg.to_string();
    for (key, value) in vars {
        out = out.replace(&format!("${{{key}}}"), value);
    }
    out
}

/// Minecraft 1.8 à 1.12 (LaunchWrapper de Forge, et le jeu lui-même) ne fonctionnent que sous
/// Java 8 : Java 9 et plus refuse le cast du chargeur de classes utilisé par LaunchWrapper.
pub fn needs_java8(mc: &str) -> bool {
    mc.split('.').nth(1).and_then(|m| m.parse::<u32>().ok()).map_or(false, |minor| (8..=12).contains(&minor))
}

/// Version majeure d'un exécutable Java (8 pour « 1.8.0_402 », 21 pour « 21.0.5 »).
pub fn java_major(java: &str) -> Option<u32> {
    let out = Command::new(java).arg("-version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    let start = text.find("version \"")? + "version \"".len();
    let version = &text[start..];
    let version = &version[..version.find('"')?];
    let mut parts = version.split(|c: char| c == '.' || c == '_' || c == '-');
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

/// Cherche un Java 8 installé : variable CRISMILAUNCHER_JAVA8, puis `java8.txt` dans le dossier
/// de données (écrit par l'installeur), puis les JDK de /usr/lib/jvm.
pub fn find_java8(data: &Path) -> Option<String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("CRISMILAUNCHER_JAVA8") {
        candidates.push(PathBuf::from(p.trim()));
    }
    if let Ok(saved) = std::fs::read_to_string(data.join("java8.txt")) {
        if let Some(line) = saved.lines().next() {
            candidates.push(PathBuf::from(line.trim()));
        }
    }
    if let Ok(entries) = std::fs::read_dir("/usr/lib/jvm") {
        let mut dirs: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        dirs.sort();
        for dir in dirs {
            candidates.push(dir.join("bin/java"));
            candidates.push(dir.join("jre/bin/java"));
        }
    }
    candidates
        .into_iter()
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .find(|p| java_major(p) == Some(8))
}

/// Version du lanceur : celle du tag de release (CRISMILAUNCHER_VERSION, ex. « v0.2.7 »), sinon Cargo.toml.
pub fn app_version() -> &'static str {
    match option_env!("CRISMILAUNCHER_VERSION").map(|v| v.trim().trim_start_matches('v')) {
        Some(v) if !v.is_empty() => v,
        _ => env!("CARGO_PKG_VERSION"),
    }
}
