mod auth;
mod cache;
mod curseforge;
mod downloader;
mod forge;
mod loader;
mod mods_index;
mod modpack;
mod modrinth;
mod packs;
mod servers;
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
    /// Loaders compatibles avec une version de Minecraft, et leurs versions (JSON)
    Loaders {
        /// Version de Minecraft, par ex. 1.21.1
        version: String,
    },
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
        /// Loader : vanilla ou fabric
        #[arg(long, default_value = "vanilla")]
        loader: String,
        /// Version précise du loader (par défaut : dernière stable)
        #[arg(long)]
        loader_version: Option<String>,
        /// Pseudo de l'instance
        #[arg(long)]
        username: Option<String>,
        /// Groupe d'affichage
        #[arg(long)]
        group: Option<String>,
    },
    /// Modpacks Modrinth : recherche, contenu et installation
    Modpack {
        #[command(subcommand)]
        cmd: ModpackCmd,
    },
    /// Gère les instances
    Instances {
        #[command(subcommand)]
        cmd: InstCmd,
    },
    /// Gère les mods d'une instance Fabric ou Quilt (recherche et installation via Modrinth)
    Mods {
        #[command(subcommand)]
        cmd: ModsCmd,
    },
    /// Resource packs et shader packs
    Packs {
        #[command(subcommand)]
        cmd: PacksCmd,
    },
    /// Installation d'OptiFine à partir d'un jar téléchargé
    Optifine {
        #[command(subcommand)]
        cmd: OptifineCmd,
    },
    /// Connecte un compte Microsoft
    Login,
    /// Supprime le compte Microsoft enregistré
    Logout,
    /// Serveurs Minecraft locaux (Vanilla, Paper, Fabric)
    Server {
        #[command(subcommand)]
        cmd: ServerCmd,
    },
    /// Gestion de plusieurs comptes Microsoft (liste, activation, suppression)
    Accounts {
        #[command(subcommand)]
        cmd: AccountsCmd,
    },
    /// Lance une instance
    Launch {
        /// Nom de l'instance
        name: String,
        /// Pseudo hors ligne (sinon : réglage de l'instance, puis global, puis « Player »)
        #[arg(short, long)]
        user: Option<String>,
        /// Mémoire maximale (sinon : instance, puis global, puis 2G)
        #[arg(short, long)]
        memory: Option<String>,
        /// Exécutable Java (sinon : instance, puis global, puis « java »)
        #[arg(long)]
        java: Option<String>,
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

#[derive(Subcommand)]
enum ModpackCmd {
    /// Recherche de modpacks
    Search {
        /// modrinth ou curseforge
        #[arg(long, default_value = "modrinth")]
        source: String,
        #[arg(default_value = "")]
        query: String,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long)]
        json: bool,
    },
    /// Description et liste des mods d'un modpack
    Info {
        project: String,
        #[arg(long)]
        json: bool,
    },
    /// Crée une instance à partir d'un modpack
    Install {
        project: String,
        /// Nom de la nouvelle instance
        #[arg(long)]
        name: String,
        #[arg(short, long, default_value_t = 32)]
        jobs: usize,
    },
}

#[derive(Subcommand)]
enum InstCmd {
    /// Modifie les réglages d'une instance (une valeur vide remet la valeur globale)
    Set {
        name: String,
        #[arg(long)]
        username: Option<String>,
        #[arg(long)]
        memory: Option<String>,
        #[arg(long)]
        java: Option<String>,
        #[arg(long)]
        jvm_args: Option<String>,
        #[arg(long)]
        notes: Option<String>,
        /// Groupe d'affichage
        #[arg(long)]
        group: Option<String>,
        /// Image copiée comme icône de l'instance (png, jpg, webp)
        #[arg(long)]
        icon: Option<PathBuf>,
    },
    /// Copie une instance sous un nouveau nom (mods, mondes, réglages)
    Duplicate {
        name: String,
        new_name: String,
    },
    /// Exporte une instance dans un fichier .crismipack (mods, config, packs ; sans les mondes par défaut)
    Export {
        name: String,
        /// Fichier de sortie, par ex. ~/Téléchargements/Survie.crismipack
        file: PathBuf,
        /// Inclure aussi les mondes (saves/)
        #[arg(long)]
        with_saves: bool,
    },
    /// Importe un fichier .crismipack, .mrpack (Modrinth) ou un modpack CurseForge (.zip)
    Import {
        file: PathBuf,
        /// Nom de la nouvelle instance (par défaut : celui du modpack)
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value_t = 8)]
        jobs: usize,
    },
    /// Affiche le dossier d'une instance
    Path {
        name: String,
    },
    /// Supprime une instance (le cache partagé est conservé)
    Remove {
        name: String,
        /// Confirme la suppression
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum PacksCmd {
    /// Recherche de resource packs ou de shader packs (Modrinth)
    Search {
        /// modrinth ou curseforge
        #[arg(long, default_value = "modrinth")]
        source: String,
        /// resourcepack ou shader
        kind: String,
        #[arg(default_value = "")]
        query: String,
        /// Version de Minecraft pour filtrer les résultats
        #[arg(long, default_value = "")]
        mc: String,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long)]
        json: bool,
    },
    /// Installe un pack dans l'instance (version compatible avec sa version de Minecraft)
    Add {
        instance: String,
        kind: String,
        project: String,
    },
    /// Liste les packs installés dans l'instance
    List {
        instance: String,
        kind: String,
        #[arg(long)]
        json: bool,
    },
    /// Supprime un pack installé
    Remove {
        instance: String,
        kind: String,
        file: String,
    },
}

#[derive(Subcommand)]
enum ServerCmd {
    /// Crée un serveur : jar officiel ou Paper ou Fabric, pour une version de Minecraft
    Create {
        name: String,
        /// vanilla, paper ou fabric
        kind: String,
        /// Version de Minecraft, par ex. 1.21.1
        mc: String,
        /// Accepte l'EULA de Minecraft (obligatoire pour démarrer le serveur)
        #[arg(long)]
        accept_eula: bool,
    },
    /// Liste les serveurs
    List {
        #[arg(long)]
        json: bool,
    },
    /// Démarre un serveur au premier plan (Ctrl+C pour l'arrêter)
    Start {
        name: String,
        #[arg(long, default_value = "2G")]
        memory: String,
    },
    /// Supprime un serveur et ses mondes
    Remove { name: String },
}

#[derive(Subcommand)]
enum AccountsCmd {
    /// Liste les comptes enregistrés (* = compte actif)
    List,
    /// Rend un compte enregistré actif
    Use { name: String },
    /// Supprime un compte enregistré
    Remove { name: String },
}

#[derive(Subcommand)]
enum OptifineCmd {
    /// Installe un jar OptiFine (téléchargé depuis optifine.net) dans les mods d'une instance Forge
    Import {
        instance: String,
        jar: PathBuf,
    },
}

#[derive(Subcommand)]
enum ModsCmd {
    /// Met à jour les mods d'une instance vers la dernière version compatible
    Update { instance: String },
    /// Recherche des mods compatibles avec l'instance
    Search {
        instance: String,
        /// Texte recherché ; vide = mods les plus téléchargés
        #[arg(default_value = "")]
        query: String,
        /// Décalage pour charger la page suivante
        #[arg(long, default_value_t = 0)]
        offset: u32,
        /// Catégorie Modrinth (ex. optimization, library, adventure)
        #[arg(long)]
        category: Option<String>,
        /// Source : modrinth ou curseforge
        #[arg(long, default_value = "modrinth")]
        source: String,
        /// Sortie au format JSON (pour l'interface)
        #[arg(long)]
        json: bool,
    },
    /// Installe un mod et ses dépendances obligatoires
    Add {
        instance: String,
        /// Identifiants ou slugs des projets Modrinth (un ou plusieurs)
        #[arg(required = true, num_args = 1..)]
        projects: Vec<String>,
    },
    /// Liste les mods installés
    List {
        instance: String,
        #[arg(long)]
        json: bool,
    },
    /// Affiche la fiche complète d'un mod (JSON)
    Info {
        /// Identifiant ou slug du projet Modrinth
        project: String,
    },
    /// Active un mod désactivé
    Enable {
        instance: String,
        file: String,
    },
    /// Désactive un mod sans le supprimer
    Disable {
        instance: String,
        file: String,
    },
    /// Supprime un mod installé
    Remove {
        instance: String,
        /// Nom exact du fichier .jar
        file: String,
    },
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
        Cmd::Loaders { version } => {
            // Une erreur réseau est signalée (champ "error") et ne se confond pas avec « non supporté »
            let mc = version.split_whitespace().next().unwrap_or_default().to_string();
            let http = auth::http_client()?;
            let mut out = Vec::new();
            for kind in ["vanilla", "fabric", "quilt", "forge", "neoforge"] {
                let result: Result<Vec<String>> = match kind {
                    "vanilla" => Ok(Vec::new()),
                    "fabric" | "quilt" => match loader::meta_base(kind) {
                        Ok(base) => loader::loader_versions(&http, base, &mc).await,
                        Err(e) => Err(e),
                    },
                    _ => forge::loader_versions(&http, kind, &mc).await,
                };
                match result {
                    Ok(versions) => out.push(serde_json::json!({ "loader": kind, "versions": versions })),
                    Err(e) => out.push(serde_json::json!({
                        "loader": kind,
                        "versions": [],
                        "error": format!("{e:#}"),
                    })),
                }
            }
            println!("{}", serde_json::to_string(&out)?);
            Ok(())
        }
        Cmd::Install { version, name, jobs, loader, loader_version, username, group } => {
            let name = name.unwrap_or_else(|| version.clone());
            install(&data, &cache, &version, &name, jobs, &loader, loader_version.as_deref()).await?;
            let mut v: serde_json::Value =
                serde_json::from_slice(&std::fs::read(data.join("instances").join(&name).join("instance.json"))?)?;
            if let Some(u) = username.and_then(|u| non_empty(&u)) {
                v["username"] = u.into();
            }
            if let Some(g) = group.and_then(|g| non_empty(&g)) {
                v["group"] = g.into();
            }
            std::fs::write(
                data.join("instances").join(&name).join("instance.json"),
                serde_json::to_vec_pretty(&v)?,
            )?;
            Ok(())
        }
        Cmd::Mods { cmd } => mods_cmd(&data, cmd).await,
        Cmd::Accounts { cmd } => {
            let active = auth::load_account(&account_path)?.map(|a| a.name);
            let dir = data.join("accounts");
            match cmd {
                AccountsCmd::List => {
                    let mut names: Vec<String> = std::fs::read_dir(&dir)
                        .map(|rd| {
                            rd.filter_map(|e| e.ok())
                                .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(String::from))
                                .collect()
                        })
                        .unwrap_or_default();
                    names.sort();
                    if names.is_empty() {
                        println!("Aucun compte enregistré.");
                    }
                    for n in names {
                        let mark = if active.as_deref() == Some(n.as_str()) { "*" } else { " " };
                        println!("{mark} {n}");
                    }
                }
                AccountsCmd::Use { name } => {
                    let Some(acc) = auth::load_account(&store_path(&data, &name))? else {
                        bail!("compte « {name} » introuvable");
                    };
                    auth::save_account(&account_path, &acc)?;
                    println!("✓ compte actif : {}", acc.name);
                }
                AccountsCmd::Remove { name } => {
                    let _ = std::fs::remove_file(store_path(&data, &name));
                    if active.as_deref() == Some(name.as_str()) {
                        auth::delete_account(&account_path)?;
                    }
                    println!("✓ {name} supprimé");
                }
            }
            Ok(())
        }
        Cmd::Packs { cmd } => packs_cmd(&data, cmd).await,
        Cmd::Server { cmd } => match cmd {
            ServerCmd::Create { name, kind, mc, accept_eula } => {
                let http = auth::http_client()?;
                let meta = servers::create(&http, &data, &name, &kind, &mc, accept_eula).await?;
                println!("✓ serveur « {} » ({} {}) créé dans {}", meta.name, meta.kind, meta.mc, servers::server_dir(&data, &name).display());
                if !accept_eula {
                    println!("  Avant de démarrer : accepte l'EULA de Minecraft (aka.ms/MinecraftEULA)");
                    println!("  en relançant avec --accept-eula, ou en passant eula=true dans eula.txt.");
                }
                Ok(())
            }
            ServerCmd::List { json } => {
                let list = servers::list(&data);
                if json {
                    println!("{}", serde_json::to_string(&list)?);
                } else if list.is_empty() {
                    println!("Aucun serveur.");
                } else {
                    for m in list {
                        println!("{}  {} {}", m.name, m.kind, m.mc);
                    }
                }
                Ok(())
            }
            ServerCmd::Start { name, memory } => {
                let dir = servers::server_dir(&data, &name);
                let meta = servers::list(&data).into_iter().find(|m| m.name == name)
                    .with_context(|| format!("serveur « {name} » introuvable"))?;
                let java = std::env::var("CRISMILAUNCHER_JAVA").unwrap_or_else(|_| "java".to_string());
                println!("→ démarrage de « {name} » ({} {}) avec {java}", meta.kind, meta.mc);
                let status = std::process::Command::new(&java)
                    .arg(format!("-Xmx{memory}"))
                    .arg("-jar")
                    .arg(&meta.jar)
                    .arg("nogui")
                    .current_dir(&dir)
                    .status()
                    .with_context(|| format!("impossible de lancer Java ({java})"))?;
                if !status.success() {
                    bail!("le serveur s'est arrêté ({status})");
                }
                Ok(())
            }
            ServerCmd::Remove { name } => {
                servers::remove(&data, &name)?;
                println!("✓ serveur « {name} » supprimé");
                Ok(())
            }
        },
        Cmd::Optifine { cmd } => match cmd {
            OptifineCmd::Import { instance, jar } => {
                let meta = read_meta(&data, &instance)?;
                let name = packs::import_optifine(&jar, &mods_dir(&data, &instance), &meta.loader)?;
                println!("✓ {name} installé dans les mods de « {instance} »");
                println!("  Lance l'instance : OptiFine est chargé avec Forge.");
                Ok(())
            }
        },
        Cmd::Modpack { cmd } => modpack_cmd(&data, &cache, cmd).await,
        Cmd::Instances { cmd } => match cmd {
            InstCmd::Set { name, username, memory, java, jvm_args, notes, group, icon } => {
                let dir = data.join("instances").join(read_meta(&data, &name)?.name);
                let path = dir.join("instance.json");
                let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                if let Some(u) = username {
                    v["username"] = u.trim().into();
                }
                if let Some(m) = memory {
                    v["memory"] = m.trim().into();
                }
                if let Some(j) = java {
                    v["java"] = j.trim().into();
                }
                if let Some(a) = jvm_args {
                    v["extra_jvm_args"] = a.trim().into();
                }
                if let Some(n) = notes {
                    v["notes"] = n.into();
                }
                if let Some(g) = group {
                    v["group"] = g.trim().into();
                }
                if let Some(icon) = icon {
                    let ext = icon.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                    if !["png", "jpg", "jpeg", "webp"].contains(&ext.as_str()) {
                        bail!("l'icône doit être une image png, jpg ou webp");
                    }
                    let file = format!("icon.{ext}");
                    std::fs::copy(&icon, dir.join(&file))?;
                    v["icon"] = file.into();
                }
                std::fs::write(&path, serde_json::to_vec_pretty(&v)?)?;
                println!("✓ instance « {name} » mise à jour");
                Ok(())
            }
            InstCmd::Export { name, file, with_saves } => {
                let count = export_instance(&data, &name, &file, with_saves)?;
                println!("✓ instance « {name} » exportée ({count} fichiers) : {}", file.display());
                Ok(())
            }
            InstCmd::Import { file, name, jobs } => {
                let http = auth::http_client()?;
                let created = import_pack(&http, &data, &cache, &file, name, jobs).await?;
                println!("✓ instance « {created} » importée depuis {}", file.display());
                Ok(())
            }
            InstCmd::Duplicate { name, new_name } => {
                let src = data.join("instances").join(read_meta(&data, &name)?.name);
                let new_name = new_name.trim().to_string();
                if new_name.is_empty() || new_name.contains('/') || new_name.contains("..") {
                    bail!("nom d'instance invalide");
                }
                let dst = data.join("instances").join(&new_name);
                if dst.exists() {
                    bail!("une instance « {new_name} » existe déjà");
                }
                copy_dir_all(&src, &dst)?;
                let path = dst.join("instance.json");
                let mut meta: InstanceMeta = serde_json::from_slice(&std::fs::read(&path)?)?;
                meta.name = new_name.clone();
                std::fs::write(&path, serde_json::to_vec_pretty(&meta)?)?;
                println!("✓ instance « {new_name} » créée à partir de « {name} »");
                Ok(())
            }
            InstCmd::Path { name } => {
                let root = data.join("instances").join(read_meta(&data, &name)?.name);
                println!("{}", root.display());
                Ok(())
            }
            InstCmd::Remove { name, yes } => {
                if !yes {
                    bail!("ajoute --yes pour confirmer la suppression");
                }
                let root = data.join("instances").join(read_meta(&data, &name)?.name);
                std::fs::remove_dir_all(&root)?;
                println!("✓ instance « {name} » supprimée");
                Ok(())
            }
        },
        Cmd::Login => {
            let http = auth::http_client()?;
            let cid = client_id(&data)?;
            let account = auth::login(&http, &cid).await?;
            auth::save_account(&account_path, &account)?;
            auth::save_account(&store_path(&data, &account.name), &account)?;
            println!("✓ Connecté en tant que {}", account.name);
            Ok(())
        }
        Cmd::Logout => {
            auth::delete_account(&account_path)?;
            println!("✓ Compte Microsoft supprimé");
            Ok(())
        }
        Cmd::Launch { name, user, memory, java, offline } => {
            #[cfg(not(feature = "dev-tools"))]
            if offline {
                bail!("le mode hors ligne n'est pas disponible : connecte un compte Microsoft");
            }
            let root = data.join("instances").join(&name);
            let raw = std::fs::read(root.join("instance.json"))
                .with_context(|| format!("instance « {name} » introuvable"))?;
            let mut meta: InstanceMeta = serde_json::from_slice(&raw)?;
            // Mémorise le lancement : l'accueil classe « Reprendre » par dernier lancement
            meta.last_played = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            std::fs::write(root.join("instance.json"), serde_json::to_vec_pretty(&meta)?)?;
            let pick = |cli: Option<String>, inst: &str, key: &str, default: &str| {
                cli.or_else(|| non_empty(inst))
                    .or_else(|| global_setting(&data, key))
                    .unwrap_or_else(|| default.to_string())
            };
            let user = pick(user, &meta.username, "username", "Player");
            let memory = pick(memory, &meta.memory, "memory", "2G");
            let java = pick(java, &meta.java, "java", "java");
            // Minecraft 1.8 à 1.12 exige Java 8 : on bascule vers un Java 8 installé si besoin
            let java = if launch::needs_java8(&meta.minecraft_version) && launch::java_major(&java) != Some(8) {
                match launch::find_java8(&data) {
                    Some(j8) => {
                        println!("→ Minecraft {} exige Java 8 : utilisation de {j8}", meta.minecraft_version);
                        j8
                    }
                    None => bail!(
                        "Minecraft {} exige Java 8, introuvable sur ce système. Installe-le (Arch : sudo pacman -S jre8-openjdk) ou indique son chemin avec --java.",
                        meta.minecraft_version
                    ),
                }
            } else {
                java
            };
            let identity = resolve_auth(&data, &account_path, &user, offline).await?;
            launch::launch(&root, &meta, &java, &memory, &identity)
        }
    }
}

/// Identifiant Azure : variable d'environnement (dev), puis config.json (avancé), sinon l'officiel.
fn client_id(data: &Path) -> Result<String> {
    #[cfg(feature = "dev-tools")]
    {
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
    }
    let _ = data;
    Ok(auth::BUILTIN_CLIENT_ID.to_string())
}

/// Lit instance.json d'une instance, en refusant les noms de dossier dangereux.
fn read_meta(data: &Path, name: &str) -> Result<InstanceMeta> {
    if name.is_empty() || name.contains('/') || name.contains("..") {
        bail!("nom d'instance invalide");
    }
    let raw = std::fs::read(data.join("instances").join(name).join("instance.json"))
        .with_context(|| format!("instance « {name} » introuvable"))?;
    Ok(serde_json::from_slice(&raw)?)
}

async fn modpack_cmd(data: &Path, cache: &Cache, cmd: ModpackCmd) -> Result<()> {
    let http = auth::http_client()?;
    match cmd {
        ModpackCmd::Search { source, query, offset, json } => {
            let hits = if source == "curseforge" {
                curseforge::search_class(&http, &cf_key(data)?, curseforge::CLASS_MODPACKS, &query, "", offset).await?
            } else {
                modpack::search(&http, &query, offset).await?
            };
            if json {
                println!("{}", serde_json::to_string(&hits)?);
            } else {
                for h in &hits {
                    println!("{:<28} {:>10} téléch.  {}", h.title, h.downloads, h.project_id);
                }
            }
        }
        ModpackCmd::Info { project, json } => {
            let info = modpack::info(&http, &project).await?;
            if json {
                println!("{}", serde_json::to_string(&info)?);
            } else {
                println!("{}", info.body);
                for m in &info.mods {
                    println!("- {}", m.title);
                }
            }
        }
        ModpackCmd::Install { project, name, jobs } if project.starts_with("cf:") => {
            let id = project.trim_start_matches("cf:").to_string();
            let key = cf_key(data)?;
            let (zip, manifest) = match curseforge::latest_modpack(&http, &key, &id).await {
                Ok(v) => v,
                Err(e) => {
                    log_download(data, "modpack", &name, &format!("CurseForge {id} : {e}"), false);
                    return Err(e);
                }
            };
            let (loader, loader_version) = curseforge::cf_loader(&manifest)?;
            let mc = manifest["minecraft"]["version"].as_str().context("modpack sans version de Minecraft")?.to_string();
            install(data, cache, &mc, &name, jobs, loader, Some(&loader_version)).await?;
            let mc_dir = data.join("instances").join(&name).join(".minecraft");
            match curseforge::apply_modpack(&http, &key, &mc_dir, &manifest, &zip).await {
                Ok(count) => {
                    log_download(data, "modpack", &name, &format!("CurseForge {id} ({count} fichiers)"), true);
                    println!("✓ modpack CurseForge installé dans « {name} » ({count} fichiers)");
                }
                Err(e) => {
                    log_download(data, "modpack", &name, &format!("CurseForge {id} : {e}"), false);
                    return Err(e);
                }
            }
        }
        ModpackCmd::Install { project, name, jobs } => {
            let (bytes, index) = match modpack::latest_mrpack(&http, &project).await {
                Ok(v) => v,
                Err(e) => {
                    log_download(data, "modpack", &name, &format!("{project} : {e}"), false);
                    return Err(e);
                }
            };
            let (loader, loader_version) = modpack::loader_of(&index)?;
            let mc = index["dependencies"]["minecraft"]
                .as_str()
                .context("modpack sans version de Minecraft")?
                .to_string();
            install(data, cache, &mc, &name, jobs, loader, Some(&loader_version)).await?;
            let mc_dir = data.join("instances").join(&name).join(".minecraft");
            let count = match modpack::apply(&http, &mc_dir, &index, &bytes).await {
                Ok(c) => c,
                Err(e) => {
                    log_download(data, "modpack", &name, &format!("{project} : {e}"), false);
                    return Err(e);
                }
            };
            log_download(data, "modpack", &name, &format!("{project} ({count} fichiers)"), true);
            println!("✓ modpack installé dans « {name} » ({count} fichiers)");
        }
    }
    Ok(())
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Réglage global enregistré par l'interface dans config.json.
fn global_setting(data: &Path, key: &str) -> Option<String> {
    let raw = std::fs::read(data.join("config.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    v[key].as_str().and_then(non_empty)
}

/// Clé d'API CurseForge : variable d'environnement, sinon config.json (rempli dans Paramètres).
fn cf_key(data: &Path) -> Result<String> {
    // Version publique : seule la clé intégrée à la compilation (secret CRISMILAUNCHER_CF_KEY) est utilisée.
    // Ni variable d'environnement ni fichier de configuration ne peuvent la remplacer.
    if cfg!(not(feature = "dev-tools")) {
        return match option_env!("CRISMILAUNCHER_CF_KEY").map(str::trim).filter(|k| !k.is_empty()) {
            Some(k) => Ok(k.to_string()),
            None => bail!("CurseForge n'est pas disponible dans cette version"),
        };
    }
    // Version DEV : variable d'environnement, clé intégrée, puis configuration locale.
    if let Ok(v) = std::env::var("CRISMILAUNCHER_CURSEFORGE_KEY") {
        if !v.trim().is_empty() {
            return Ok(v.trim().to_string());
        }
    }
    if let Some(k) = option_env!("CRISMILAUNCHER_CF_KEY").map(str::trim).filter(|k| !k.is_empty()) {
        return Ok(k.to_string());
    }
    if let Ok(raw) = std::fs::read(data.join("config.json")) {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) {
            if let Some(k) = v["curseforge_key"].as_str().filter(|s| !s.trim().is_empty()) {
                return Ok(k.trim().to_string());
            }
        }
    }
    bail!("clé CurseForge manquante : ajoute-la dans Paramètres (ou la variable CRISMILAUNCHER_CURSEFORGE_KEY)")
}

/// Format d'échange CrismiLauncher : zip avec crismi-pack.json, instance.json et .minecraft/.
const PACK_META: &str = "crismi-pack.json";

/// Ajoute récursivement les fichiers de `dir` à l'archive, sous le préfixe `.minecraft/`.
fn add_pack_dir(
    zip: &mut zip::ZipWriter<std::fs::File>,
    opts: zip::write::SimpleFileOptions,
    base: &Path,
    dir: &Path,
    skip: &[&str],
    count: &mut usize,
) -> Result<()> {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let rel = path.strip_prefix(base)?.to_string_lossy().replace('\\', "/");
        if skip.iter().any(|s| rel == *s || rel.starts_with(&format!("{s}/"))) {
            continue;
        }
        if path.is_dir() {
            add_pack_dir(zip, opts, base, &path, skip, count)?;
        } else {
            zip.start_file(format!(".minecraft/{rel}"), opts)?;
            std::io::copy(&mut std::fs::File::open(&path)?, zip)?;
            *count += 1;
        }
    }
    Ok(())
}

/// Exporte une instance dans un .crismipack.
fn export_instance(data: &Path, name: &str, file: &Path, with_saves: bool) -> Result<usize> {
    use std::io::Write;
    let root = data.join("instances").join(name);
    let meta_raw = std::fs::read(root.join("instance.json")).with_context(|| format!("instance « {name} » introuvable"))?;
    let meta: InstanceMeta = serde_json::from_slice(&meta_raw)?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut zip = zip::ZipWriter::new(std::fs::File::create(file)?);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let manifest = serde_json::json!({
        "format": "crismilauncher",
        "version": 1,
        "name": meta.name,
        "minecraft_version": meta.minecraft_version,
        "loader": meta.loader,
        "loader_version": meta.loader_version,
    });
    zip.start_file(PACK_META, opts)?;
    zip.write_all(manifest.to_string().as_bytes())?;
    zip.start_file("instance.json", opts)?;
    zip.write_all(&meta_raw)?;
    let mut skip = vec!["logs", "crash-reports", "cache"];
    if !with_saves {
        skip.push("saves");
    }
    let mut count = 0usize;
    let mc_dir = root.join(".minecraft");
    if mc_dir.exists() {
        add_pack_dir(&mut zip, opts, &mc_dir, &mc_dir, &skip, &mut count)?;
    }
    zip.finish()?;
    Ok(count)
}

/// Nom d'instance libre : « Nom », puis « Nom (2) », « Nom (3) »…
fn free_instance_name(data: &Path, base: &str) -> String {
    let dir = data.join("instances");
    if !dir.join(base).exists() {
        return base.to_string();
    }
    (2..).map(|n| format!("{base} ({n})")).find(|n| !dir.join(n).exists()).unwrap_or_else(|| base.to_string())
}

/// Importe un .crismipack, un .mrpack ou un modpack CurseForge. Renvoie le nom de l'instance créée.
async fn import_pack(
    http: &reqwest::Client,
    data: &Path,
    cache: &Cache,
    file: &Path,
    name: Option<String>,
    jobs: usize,
) -> Result<String> {
    use std::io::Read;
    let bytes = std::fs::read(file).with_context(|| format!("fichier introuvable : {}", file.display()))?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes))?;
    let names: Vec<String> = zip.file_names().map(String::from).collect();

    if names.iter().any(|n| n == PACK_META) {
        // Format CrismiLauncher : on restaure les fichiers, puis on installe le loader
        let mut manifest_text = String::new();
        zip.by_name(PACK_META)?.read_to_string(&mut manifest_text)?;
        let manifest: serde_json::Value = serde_json::from_str(&manifest_text)?;
        let base = name.clone().or_else(|| manifest["name"].as_str().map(String::from)).unwrap_or_else(|| "Import".to_string());
        let created = free_instance_name(data, &base);
        let root = data.join("instances").join(&created);
        let mc_dir = root.join(".minecraft");
        std::fs::create_dir_all(&mc_dir)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let Some(rel) = entry.name().strip_prefix(".minecraft/").map(String::from) else { continue };
            if rel.is_empty() || entry.is_dir() || rel.contains("..") || rel.starts_with('/') {
                continue;
            }
            let dest = mc_dir.join(&rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            std::fs::write(dest, buf)?;
        }
        let mut meta: serde_json::Value = {
            let mut text = String::new();
            zip.by_name("instance.json")?.read_to_string(&mut text)?;
            serde_json::from_str(&text)?
        };
        meta["name"] = serde_json::json!(created);
        meta["last_played"] = serde_json::json!(0);
        std::fs::write(root.join("instance.json"), serde_json::to_vec_pretty(&meta)?)?;
        let mc = manifest["minecraft_version"].as_str().context("pack sans version de Minecraft")?;
        let loader = manifest["loader"].as_str().unwrap_or("vanilla");
        let loader_version = manifest["loader_version"].as_str().filter(|v| !v.is_empty());
        install(data, cache, mc, &created, jobs, loader, loader_version).await?;
        return Ok(created);
    }

    if names.iter().any(|n| n == "modrinth.index.json") {
        // Modpack Modrinth (.mrpack)
        let index = modpack::read_index(&bytes)?;
        let base = name.clone().or_else(|| index["name"].as_str().map(String::from)).unwrap_or_else(|| "Modpack".to_string());
        let created = free_instance_name(data, &base);
        let mc = index["dependencies"]["minecraft"].as_str().context("modpack sans version de Minecraft")?.to_string();
        let (loader, loader_version) = modpack::loader_of(&index)?;
        install(data, cache, &mc, &created, jobs, loader, Some(&loader_version)).await?;
        let mc_dir = data.join("instances").join(&created).join(".minecraft");
        modpack::apply(http, &mc_dir, &index, &bytes).await?;
        return Ok(created);
    }

    if names.iter().any(|n| n == "manifest.json") {
        // Modpack CurseForge
        let manifest = curseforge::read_manifest_from(&bytes)?;
        let base = name.clone().or_else(|| manifest["name"].as_str().map(String::from)).unwrap_or_else(|| "Modpack".to_string());
        let created = free_instance_name(data, &base);
        let mc = manifest["minecraft"]["version"].as_str().context("modpack sans version de Minecraft")?.to_string();
        let (loader, loader_version) = curseforge::cf_loader(&manifest)?;
        install(data, cache, &mc, &created, jobs, loader, Some(&loader_version)).await?;
        let key = cf_key(data)?;
        let mc_dir = data.join("instances").join(&created).join(".minecraft");
        curseforge::apply_modpack(http, &key, &mc_dir, &manifest, &bytes).await?;
        return Ok(created);
    }

    bail!("format non reconnu : attendu un .crismipack, un .mrpack (Modrinth) ou un modpack CurseForge (.zip)")
}

/// Journal des téléchargements (mods, modpacks, packs) : data/downloads.log
/// Une ligne par opération : date (Unix), résultat, type, cible, détail.
fn log_download(data: &Path, kind: &str, target: &str, what: &str, ok: bool) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(data);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let status = if ok { "OK" } else { "ERREUR" };
    let what = what.replace(['\n', '\t'], " ");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data.join("downloads.log")) {
        let _ = writeln!(f, "{ts}\t{status}\t{kind}\t{target}\t{what}");
    }
}

/// Fichier d'un compte enregistré (nom réduit aux caractères sûrs pour un nom de fichier).
fn store_path(data: &Path, name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    data.join("accounts").join(format!("{safe}.json"))
}

/// Copie récursive d'un dossier (duplication d'instance).
fn copy_dir_all(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Dossier .minecraft d'une instance (contient mods, resourcepacks, shaderpacks…).
fn minecraft_dir(data: &Path, name: &str) -> PathBuf {
    data.join("instances").join(name).join(".minecraft")
}

async fn packs_cmd(data: &Path, cmd: PacksCmd) -> Result<()> {
    let http = auth::http_client()?;
    match cmd {
        PacksCmd::Search { source, kind, query, mc, offset, json } => {
            let hits = if source == "curseforge" {
                packs::check_kind(&kind)?;
                let class = if kind == "shader" { curseforge::CLASS_SHADERS } else { curseforge::CLASS_RESOURCEPACKS };
                curseforge::search_class(&http, &cf_key(data)?, class, &query, &mc, offset).await?
            } else {
                packs::search(&http, &kind, &query, &mc, offset).await?
            };
            if json {
                println!("{}", serde_json::to_string(&hits)?);
            } else {
                for h in hits {
                    println!("{}  {} — {}", h.project_id, h.title, h.description);
                }
            }
        }
        PacksCmd::Add { instance, kind, project } => {
            let meta = read_meta(data, &instance)?;
            let dir = packs::pack_dir(&minecraft_dir(data, &meta.name), &kind);
            let installed = match project.strip_prefix("cf:") {
                Some(id) => {
                    let key = cf_key(data)?;
                    curseforge::install_pack(&http, &key, id, &meta.minecraft_version, &dir).await
                }
                None => packs::install(&http, &dir, &kind, &project, &meta.minecraft_version).await,
            };
            match installed {
                Ok(file) => {
                    log_download(data, &kind, &instance, &file, true);
                    println!("✓ {file} installé dans « {instance} »");
                }
                Err(e) => {
                    log_download(data, &kind, &instance, &format!("{project} : {e}"), false);
                    return Err(e);
                }
            }
        }
        PacksCmd::List { instance, kind, json } => {
            let meta = read_meta(data, &instance)?;
            packs::check_kind(&kind)?;
            let names = packs::list(&packs::pack_dir(&minecraft_dir(data, &meta.name), &kind));
            if json {
                println!("{}", serde_json::to_string(&names)?);
            } else {
                for n in names {
                    println!("{n}");
                }
            }
        }
        PacksCmd::Remove { instance, kind, file } => {
            let meta = read_meta(data, &instance)?;
            packs::check_kind(&kind)?;
            packs::remove(&packs::pack_dir(&minecraft_dir(data, &meta.name), &kind), &file)?;
            println!("✓ {file} supprimé");
        }
    }
    Ok(())
}

fn mods_dir(data: &Path, name: &str) -> PathBuf {
    data.join("instances").join(name).join(".minecraft").join("mods")
}

fn require_fabric(meta: &InstanceMeta) -> Result<()> {
    if !matches!(meta.loader.as_str(), "fabric" | "quilt" | "forge" | "neoforge") {
        bail!("cette instance n'a pas de loader de mods : crée-la avec --loader fabric, quilt, forge ou neoforge");
    }
    Ok(())
}

/// Active ou désactive un mod : un mod désactivé est renommé en « .disabled », que le jeu ignore.
fn toggle_mod(data: &Path, instance: &str, file: &str, enable: bool) -> Result<()> {
    if file.contains('/') || file.contains("..") {
        bail!("nom de fichier invalide");
    }
    let dir = mods_dir(data, instance);
    let to = if enable {
        file.strip_suffix(".disabled").context("ce mod est déjà activé")?.to_string()
    } else {
        if file.ends_with(".disabled") {
            bail!("ce mod est déjà désactivé");
        }
        format!("{file}.disabled")
    };
    std::fs::rename(dir.join(file), dir.join(&to)).with_context(|| format!("« {file} » introuvable"))?;
    mods_index::rename(&dir, file, &to)?;
    println!("✓ {to}");
    Ok(())
}

fn list_mod_files(dir: &Path) -> Result<Vec<String>> {
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".jar") || n.ends_with(".jar.disabled"))
        .collect();
    names.sort();
    Ok(names)
}

async fn mods_cmd(data: &Path, cmd: ModsCmd) -> Result<()> {
    let http = auth::http_client()?;
    match cmd {
        ModsCmd::Enable { instance, file } => toggle_mod(data, &instance, &file, true)?,
        ModsCmd::Disable { instance, file } => toggle_mod(data, &instance, &file, false)?,
        ModsCmd::Search { instance, query, offset, json, category, source } => {
            let meta = read_meta(data, &instance)?;
            require_fabric(&meta)?;
            let hits = if source == "curseforge" {
                curseforge::search(&http, &cf_key(data)?, &query, &meta.minecraft_version, &meta.loader, offset).await?
            } else {
                modrinth::search(&http, &query, &meta.minecraft_version, &meta.loader, offset, category.as_deref()).await?
            };
            if json {
                println!("{}", serde_json::to_string(&hits)?);
            } else {
                for h in &hits {
                    println!("{:<24} {:>10} téléch.  {}", h.title, h.downloads, h.project_id);
                }
            }
        }
        ModsCmd::Add { instance, projects } => {
            let meta = read_meta(data, &instance)?;
            require_fabric(&meta)?;
            let dir = mods_dir(data, &instance);
            let (cf, mr): (Vec<String>, Vec<String>) = projects.into_iter().partition(|p| p.starts_with("cf:"));
            let mut done = Vec::new();
            if !mr.is_empty() {
                match modrinth::install_many(&http, &mr, &meta.minecraft_version, &meta.loader, &dir).await {
                    Ok(v) => done.extend(v),
                    Err(e) => {
                        log_download(data, "mod", &instance, &format!("Modrinth {} : {e}", mr.join(", ")), false);
                        return Err(e);
                    }
                }
            }
            if !cf.is_empty() {
                match curseforge::install(&http, &cf_key(data)?, &meta.minecraft_version, &meta.loader, &cf, &dir).await {
                    Ok(v) => done.extend(v),
                    Err(e) => {
                        log_download(data, "mod", &instance, &format!("CurseForge {} : {e}", cf.join(", ")), false);
                        return Err(e);
                    }
                }
            }
            for f in &done {
                log_download(data, "mod", &instance, f, true);
            }
            if done.is_empty() {
                println!("Déjà installé");
            }
            for f in done {
                println!("✓ {f}");
            }
        }
        ModsCmd::List { instance, json } => {
            let names = list_mod_files(&mods_dir(data, &instance))?;
            if json {
                println!("{}", serde_json::to_string(&names)?);
            } else {
                for n in names {
                    println!("{n}");
                }
            }
        }
        ModsCmd::Info { project } => {
            let body = match project.strip_prefix("cf:") {
                Some(id) => curseforge::description(&http, &cf_key(data)?, id).await?,
                None => modrinth::project(&http, &project).await?.body,
            };
            println!("{}", serde_json::json!({ "body": body }));
        }
        ModsCmd::Update { instance } => {
            let meta = read_meta(data, &instance)?;
            let dir = mods_dir(data, &instance);
            let index = mods_index::load(&dir);
            let mut updated = 0usize;
            for (file, project) in index.iter() {
                if file.ends_with(".disabled") || !dir.join(file).exists() {
                    continue;
                }
                if project.starts_with("cf:") {
                    println!("· {file} : mise à jour CurseForge pas encore prise en charge");
                    continue;
                }
                let newest = match modrinth::latest_filename(&http, project, &meta.minecraft_version, &meta.loader).await {
                    Ok(Some(n)) => n,
                    Ok(None) => continue,
                    Err(e) => {
                        println!("✗ {file} : {e}");
                        continue;
                    }
                };
                if newest == *file {
                    continue;
                }
                println!("↑ {file} → {newest}");
                match modrinth::install_many(&http, &[project.clone()], &meta.minecraft_version, &meta.loader, &dir).await {
                    Ok(done) => {
                        std::fs::remove_file(dir.join(file))?;
                        mods_index::forget(&dir, file)?;
                        for d in &done {
                            log_download(data, "mod", &instance, d, true);
                        }
                        updated += 1;
                    }
                    Err(e) => {
                        log_download(data, "mod", &instance, &format!("mise à jour {file} : {e}"), false);
                        println!("✗ {file} : {e}");
                    }
                }
            }
            println!("✓ {updated} mod(s) mis à jour dans « {instance} »");
        }
        ModsCmd::Remove { instance, file } => {
            if file.contains('/') || file.contains("..") {
                bail!("nom de fichier invalide");
            }
            let dir = mods_dir(data, &instance);
            std::fs::remove_file(dir.join(&file))
                .with_context(|| format!("« {file} » introuvable"))?;
            mods_index::forget(&dir, &file)?;
            println!("✓ {file} supprimé");
        }
    }
    Ok(())
}

/// Télécharge le profil Fabric et ses bibliothèques. Ne fait rien pour vanilla.
async fn fetch_loader(
    dl: &Arc<Downloader>,
    version: &str,
    loader: &str,
    wanted: Option<&str>,
) -> Result<(Vec<loader::FabricLib>, Option<serde_json::Value>, String)> {
    match loader {
        "vanilla" => Ok((vec![], None, String::new())),
        "forge" | "neoforge" => Ok((vec![], None, String::new())),
        "fabric" | "quilt" => {
            let base = loader::meta_base(loader)?;
            let lv = match wanted {
                Some(v) => v.to_string(),
                None => loader::latest_stable(&dl.client, base, version).await?,
            };
            let prof = loader::profile(&dl.client, base, version, &lv).await?;
            let libs = loader::libraries(&dl.client, &prof).await?;
            println!("→ Fabric {lv} : {} bibliothèques", libs.len());
            let jobs: Vec<DownloadJob> = libs
                .iter()
                .map(|l| DownloadJob::new(&l.url, &l.sha1, &l.path))
                .collect();
            dl.clone().fetch_all(jobs).await?;
            Ok((libs, Some(prof), lv))
        }
        other => bail!("loader inconnu « {other} » (vanilla, fabric ou quilt)"),
    }
}

/// Arguments JVM ou de jeu d'un profil moderne (JSON avec règles).
fn json_args(p: &serde_json::Value, key: &str) -> Vec<String> {
    let values: &[serde_json::Value] = p["arguments"][key].as_array().map(Vec::as_slice).unwrap_or(&[]);
    mojang::flatten_args(values)
}

/// Choisit l'identité : compte Microsoft si connecté, sinon pseudo hors ligne.
async fn resolve_auth(data: &Path, account_path: &Path, user: &str, offline: bool) -> Result<auth::Auth> {
    #[cfg(feature = "dev-tools")]
    {
        if offline {
            println!("[dev-tools] identité hors ligne (outil de développement)");
            return Ok(auth::Auth::offline(user));
        }
    }
    let _ = (user, offline);
    // Pas de repli hors ligne : sans compte Microsoft vérifié, le jeu ne se lance pas.
    match auth::load_account(account_path)? {
        None => bail!("aucun compte Microsoft connecté : lance « crismilauncher login »"),
        Some(acc) => {
            if let Some(s) = auth::cached_session(&acc) {
                println!("Connecté en tant que {} (session en cache)", s.name);
                return Ok(auth::Auth::from_session(s));
            }
            let http = auth::http_client()?;
            let cid = client_id(data)?;
            let session = auth::refresh_session(&http, &acc, account_path, &cid).await?;
            if let Ok(Some(updated)) = auth::load_account(account_path) {
                let _ = auth::save_account(&store_path(data, &updated.name), &updated);
            }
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

async fn install(
    data: &Path,
    cache: &Cache,
    version: &str,
    name: &str,
    jobs: usize,
    loader: &str,
    loader_version: Option<&str>,
) -> Result<()> {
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
    let libs: Vec<(String, mojang::Artifact, bool)> = vjson
        .libraries
        .iter()
        .filter(|l| mojang::rules_allow_linux(&l.rules))
        .filter_map(|l| {
            let (artifact, native) = l.linux_artifact()?;
            Some((l.name.clone(), artifact, native))
        })
        .collect();

    let mut phase1 = vec![DownloadJob::new(
        &vjson.downloads.client.url,
        &vjson.downloads.client.sha1,
        "client.jar",
    )];
    phase1.extend(libs.iter().map(|(_, a, _)| {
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

    // 3b. Loader Fabric : profil et bibliothèques supplémentaires
    let (fabric_libs, fabric_profile, mut loader_version_used) =
        fetch_loader(&dl, version, loader, loader_version).await?;

    // 4. Instance : liens depuis le cache, extraction des natives
    let inst = Instance::create(&data.join("instances"), name)?;
    inst.link(cache, &vjson.downloads.client.sha1, Path::new("client.jar"))?;

    let mut classpath = vec!["client.jar".to_string()];
    let mut natives_count = 0;
    for (lib_name, lib, native) in &libs {
        let path = lib.path.as_deref().ok_or_else(|| anyhow!("bibliothèque sans chemin"))?;
        let rel = Path::new("libraries").join(path);
        let dst = inst.link(cache, &lib.sha1, &rel)?;
        if *native || lib_name.ends_with(&format!(":natives-{}", mojang::os_name())) {
            extract_natives(&dst, &inst.root.join("natives"))?;
            natives_count += 1;
        } else {
            classpath.push(rel.to_string_lossy().into_owned());
        }
    }
    println!("→ {natives_count} jar(s) natif(s) Linux");

    for lib in &fabric_libs {
        let rel = Path::new("libraries").join(&lib.path);
        inst.link(cache, &lib.sha1, &rel)?;
        classpath.push(rel.to_string_lossy().into_owned());
    }
    std::fs::create_dir_all(inst.root.join(".minecraft").join("mods"))?;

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

    // Fabric remplace la classe de démarrage et ajoute ses propres arguments
    let mut main_class = vjson.main_class.clone();
    let (mut jvm_args, mut game_args) = (jvm_args, game_args);

    // Forge / NeoForge : installeur officiel, puis profil intégré à l'instance
    if matches!(loader, "forge" | "neoforge") {
        let fi = forge::install(
            &dl.client,
            cache,
            &inst.root,
            version,
            loader,
            loader_version,
            &raw,
            &vjson.downloads.client.sha1,
        )
        .await?;
        for c in &fi.classpath {
            if !classpath.contains(c) {
                classpath.push(c.clone());
            }
        }
        jvm_args.extend(fi.jvm_args);
        if fi.legacy_args {
            // Forge ancien : sa chaîne d'arguments remplace celle de Minecraft
            game_args = fi.game_args;
        } else {
            game_args.extend(fi.game_args);
        }
        main_class = fi.main_class;
        loader_version_used = fi.version;
    }
    if let Some(p) = &fabric_profile {
        main_class = p["mainClass"]
            .as_str()
            .context("profil Fabric sans mainClass")?
            .to_string();
        jvm_args.extend(json_args(p, "jvm"));
        game_args.extend(json_args(p, "game"));
    }

    inst.write_meta(&InstanceMeta {
        last_played: 0,
        name: name.to_string(),
        minecraft_version: version.to_string(),
        main_class,
        asset_index: vjson.asset_index.id,
        assets_dir: cache.root().display().to_string(),
        classpath,
        jvm_args,
        game_args,
        loader: loader.to_string(),
        loader_version: loader_version_used,
        username: String::new(),
        memory: String::new(),
        java: String::new(),
        extra_jvm_args: String::new(),
        notes: String::new(),
        icon: String::new(),
        group: String::new(),
    })?;

    println!("✓ Instance « {name} » prête ({loader}) : {}", inst.root.display());
    println!("  Lancer : crismilauncher launch {name}");
    Ok(())
}
