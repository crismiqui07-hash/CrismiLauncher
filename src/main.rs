mod auth;
mod cache;
mod downloader;
mod instance;
mod launch;
mod mojang;

use anyhow::{anyhow, bail, Context, Result};
use cache::{sha1_bytes, Cache};
use clap::{Parser, Subcommand};
use downloader::{DownloadJob, Downloader};
use instance::{extract_natives, Instance, InstanceMeta};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "crismilauncher", version, about = "Lanceur Minecraft rapide écrit en Rust")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Liste les versions Minecraft disponibles
    List {
        /// Inclure snapshots et anciennes versions
        #[arg(long)]
        all: bool,
    },
    /// Crée une instance et télécharge une version
    Install {
        /// Identifiant de version, par ex. 1.21.4
        version: String,
        /// Nom de l'instance (par défaut : la version)
        #[arg(short, long)]
        name: Option<String>,
        /// Nombre de téléchargements simultanés
        #[arg(short, long, default_value_t = 32)]
        jobs: usize,
    },
    /// Connecte un compte Microsoft
    Login,
    /// Supprime le compte Microsoft enregistré
    Logout,
    /// Lance une instance
    Launch {
        /// Nom de l'instance
        name: String,
        /// Pseudo hors ligne (ignoré si un compte Microsoft est connecté)
        #[arg(short, long, default_value = "Player")]
        user: String,
        /// Mémoire maximale allouée à la JVM
        #[arg(short, long, default_value = "2G")]
        memory: String,
        /// Exécutable Java (Java 21 requis pour les versions récentes)
        #[arg(long, default_value = "java")]
        java: String,
        /// Forcer le mode hors ligne même si un compte est connecté
        #[arg(long)]
        offline: bool,
    },
}


/// Déplace les données de l'ancien nom (rlauncher) vers le nouveau (crismilauncher).
fn migrate_data_dir() {
    let (Some(new), Some(old)) = (
        directories::ProjectDirs::from("", "", "crismilauncher"),
        directories::ProjectDirs::from("", "", "rlauncher"),
    ) else {
        return;
    };
    let (new, old) = (new.data_dir().to_path_buf(), old.data_dir().to_path_buf());
    if old.exists() && !new.exists() {
        if let Some(parent) = new.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::rename(&old, &new) {
            eprintln!("migration des données impossible : {e}");
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    migrate_data_dir();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let dirs = directories::ProjectDirs::from("", "", "crismilauncher")
        .ok_or_else(|| anyhow!("impossible de trouver le dossier utilisateur"))?;
    let data: PathBuf = dirs.data_dir().to_path_buf();
    let cache = Cache::new(data.join("cache"));
    let account_path = data.join("account.json");

    match cli.cmd {
        Cmd::List { all } => list(&cache, all).await,
        Cmd::Install { version, name, jobs } => {
            let name = name.unwrap_or_else(|| version.clone());
            install(&data, &cache, &version, &name, jobs).await
        }
        Cmd::Login => {
            let http = auth::http_client()?;
            let cid = client_id(&data)?;
            let account = auth::login(&http, &cid).await?;
            auth::save_account(&account_path, &account)?;
            println!("✓ Connecté en tant que {}", account.name);
            Ok(())
        }
        Cmd::Logout => {
            auth::delete_account(&account_path)?;
            println!("✓ Compte Microsoft supprimé");
            Ok(())
        }
        Cmd::Launch { name, user, memory, java, offline } => {
            let root = data.join("instances").join(&name);
            let raw = std::fs::read(root.join("instance.json"))
                .with_context(|| format!("instance « {name} » introuvable"))?;
            let meta: InstanceMeta = serde_json::from_slice(&raw)?;
            let identity = resolve_auth(&data, &account_path, &user, offline).await?;
            launch::launch(&root, &meta, &java, &memory, &identity)
        }
    }
}

/// Identifiant Azure : variable d'environnement, sinon config.json (rempli par l'interface).
fn client_id(data: &Path) -> Result<String> {
    if let Ok(v) = std::env::var("CRISMILAUNCHER_AZURE_CLIENT_ID") {
        if !v.trim().is_empty() {
            return Ok(v.trim().to_string());
        }
    }
    if let Ok(raw) = std::fs::read(data.join("config.json")) {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) {
            if let Some(id) = v["azure_client_id"].as_str().filter(|s| !s.trim().is_empty()) {
                return Ok(id.trim().to_string());
            }
        }
    }
    bail!("identifiant Azure manquant : renseigne-le dans l'interface ou avec CRISMILAUNCHER_AZURE_CLIENT_ID")
}

/// Choisit l'identité : compte Microsoft si connecté, sinon pseudo hors ligne.
async fn resolve_auth(data: &Path, account_path: &Path, user: &str, offline: bool) -> Result<auth::Auth> {
    if offline {
        println!("Mode hors ligne (forcé)");
        return Ok(auth::Auth::offline(user));
    }
    match auth::load_account(account_path)? {
        None => {
            println!("Mode hors ligne (aucun compte Microsoft connecté)");
            Ok(auth::Auth::offline(user))
        }
        Some(acc) => {
            let http = auth::http_client()?;
            let cid = client_id(data)?;
            let session = auth::refresh_session(&http, &acc, account_path, &cid).await?;
            println!("Connecté en tant que {}", session.name);
            Ok(auth::Auth::from_session(session))
        }
    }
}

async fn list(cache: &Cache, all: bool) -> Result<()> {
    let dl = Downloader::new(cache.clone(), 1)?;
    let manifest = mojang::fetch_manifest(&dl.client).await?;
    for v in manifest.versions.iter().filter(|v| all || v.kind == "release") {
        println!("{:<14} {}", v.id, v.kind);
    }
    Ok(())
}

async fn install(data: &Path, cache: &Cache, version: &str, name: &str, jobs: usize) -> Result<()> {
    // Accepte « 26.3 » comme « 26.3   release » (copie d'une ligne de `list`)
    let version = version
        .split_whitespace()
        .next()
        .ok_or_else(|| anyhow!("identifiant de version vide"))?;

    let dl = Arc::new(Downloader::new(cache.clone(), jobs)?);

    // 1. Métadonnées de la version, vérifiées par SHA-1
    let manifest = mojang::fetch_manifest(&dl.client).await?;
    let entry = manifest
        .versions
        .iter()
        .find(|v| v.id == version)
        .ok_or_else(|| anyhow!("version {version} introuvable"))?;

    let raw = dl.client.get(&entry.url).send().await?.error_for_status()?.bytes().await?;
    if sha1_bytes(&raw) != entry.sha1 {
        bail!("métadonnées de {version} corrompues");
    }
    let vjson: mojang::VersionJson = serde_json::from_slice(&raw)?;

    // 2. Client, bibliothèques (filtrées pour Linux) et index d'assets, en parallèle
    let libs: Vec<(String, mojang::Artifact)> = vjson
        .libraries
        .iter()
        .filter(|l| mojang::rules_allow_linux(&l.rules))
        .filter_map(|l| {
            let artifact = l.downloads.as_ref()?.artifact.clone()?;
            Some((l.name.clone(), artifact))
        })
        .collect();

    let mut phase1 = vec![DownloadJob::new(
        &vjson.downloads.client.url,
        &vjson.downloads.client.sha1,
        "client.jar",
    )];
    phase1.extend(libs.iter().map(|(_, a)| {
        DownloadJob::new(&a.url, &a.sha1, a.path.clone().unwrap_or_default())
    }));
    phase1.push(DownloadJob::new(
        &vjson.asset_index.url,
        &vjson.asset_index.sha1,
        format!("assets/{}.json", vjson.asset_index.id),
    ));
    println!("→ {} fichiers de base", phase1.len());
    dl.clone().fetch_all(phase1).await?;

    // L'index doit être à assets/indexes/<id>.json pour que le jeu le trouve
    let indexes_dir = cache.root().join("indexes");
    std::fs::create_dir_all(&indexes_dir)?;
    std::fs::copy(
        cache.object_path(&vjson.asset_index.sha1),
        indexes_dir.join(format!("{}.json", vjson.asset_index.id)),
    )?;

    // 3. Tous les assets, en parallèle
    let index_bytes = std::fs::read(cache.object_path(&vjson.asset_index.sha1))?;
    let index: mojang::AssetIndex = serde_json::from_slice(&index_bytes)?;
    let assets: Vec<DownloadJob> = index
        .objects
        .into_values()
        .map(|o| {
            let url = format!("https://resources.download.minecraft.net/{}/{}", &o.hash[..2], o.hash);
            DownloadJob::new(url, o.hash.clone(), o.hash)
        })
        .collect();
    println!("→ {} assets", assets.len());
    dl.clone().fetch_all(assets).await?;

    // 4. Instance : liens depuis le cache, extraction des natives
    let inst = Instance::create(&data.join("instances"), name)?;
    inst.link(cache, &vjson.downloads.client.sha1, Path::new("client.jar"))?;

    let mut classpath = vec!["client.jar".to_string()];
    let mut natives_count = 0;
    for (lib_name, lib) in &libs {
        let path = lib.path.as_deref().ok_or_else(|| anyhow!("bibliothèque sans chemin"))?;
        let rel = Path::new("libraries").join(path);
        let dst = inst.link(cache, &lib.sha1, &rel)?;
        if lib_name.ends_with(":natives-linux") {
            extract_natives(&dst, &inst.root.join("natives"))?;
            natives_count += 1;
        } else {
            classpath.push(rel.to_string_lossy().into_owned());
        }
    }
    println!("→ {natives_count} jar(s) natif(s) Linux");

    // Arguments : format moderne, ou ancien format avec une chaîne unique
    let (jvm_args, game_args) = match &vjson.arguments {
        Some(a) => (mojang::flatten_args(&a.jvm), mojang::flatten_args(&a.game)),
        None => (
            vec![
                "-Djava.library.path=${natives_directory}".to_string(),
                "-cp".to_string(),
                "${classpath}".to_string(),
            ],
            vjson
                .minecraft_arguments
                .clone()
                .unwrap_or_default()
                .split_whitespace()
                .map(String::from)
                .collect(),
        ),
    };

    inst.write_meta(&InstanceMeta {
        name: name.to_string(),
        minecraft_version: version.to_string(),
        main_class: vjson.main_class,
        asset_index: vjson.asset_index.id,
        assets_dir: cache.root().display().to_string(),
        classpath,
        jvm_args,
        game_args,
    })?;

    println!("✓ Instance « {name} » prête : {}", inst.root.display());
    println!("  Lancer : crismilauncher launch {name}");
    Ok(())
}
