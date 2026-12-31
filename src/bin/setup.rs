//! Installeur graphique de CrismiLauncher (Linux et Windows).
//! Le lanceur et son interface sont embarqués dans l'installeur : rien d'autre à télécharger
//! pour installer le lanceur. Java est téléchargé selon le choix de l'utilisateur.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui::{self, Color32, FontFamily, RichText};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

// ---------- contenu embarqué -------------------------------------------------
#[cfg(windows)]
mod payload {
    pub const CLI: &[u8] = include_bytes!("../../installer/payload/windows/crismilauncher.exe");
    pub const GUI: &[u8] = include_bytes!("../../installer/payload/windows/crismilauncher-gui.exe");
}
#[cfg(not(windows))]
mod payload {
    pub const CLI: &[u8] = include_bytes!("../../installer/payload/linux/crismilauncher");
    pub const GUI: &[u8] = include_bytes!("../../installer/payload/linux/crismilauncher-gui");
}
const ICON: &[u8] = include_bytes!("../../assets/crismilauncher.png");
const FONT_REG: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const FONT_MED: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
const FONT_SEMI: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");

const VERSION: &str = match option_env!("CRISMILAUNCHER_VERSION") {
    Some(v) if !v.is_empty() => v,
    _ => env!("CARGO_PKG_VERSION"),
};
const ACCENT: Color32 = Color32::from_rgb(124, 122, 255);
const RED: Color32 = Color32::from_rgb(230, 100, 100);
const GREEN: Color32 = Color32::from_rgb(110, 200, 130);

#[cfg(windows)]
const OS: &str = "windows";
#[cfg(not(windows))]
const OS: &str = "linux";

/// Fournisseurs Java proposés selon la plateforme : (identifiant, libellé).
fn vendors() -> Vec<(&'static str, &'static str)> {
    let mut v = vec![
        ("temurin", "Temurin (Eclipse Adoptium) : recommandé, gratuit"),
        ("graalvm", "GraalVM Community"),
        ("oracle", "Oracle JDK : licence Oracle NFTC à accepter"),
    ];
    if cfg!(not(windows)) {
        v.push(("system", "Paquets de la distribution (demande le mot de passe administrateur)"));
    }
    v.push(("none", "Ne pas installer Java"));
    v
}

// ---------- chemins ----------------------------------------------------------
fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Dossier d'installation par défaut.
fn default_dir() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData\\Local"))
            .join("Programs\\CrismiLauncher")
    } else {
        home_dir().join(".local/opt/CrismiLauncher")
    }
}

/// Dossier de données du lanceur (instances, cache, configuration), inchangé par la désinstallation.
fn data_dir() -> PathBuf {
    if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData\\Roaming"))
            .join("crismilauncher\\data")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".local/share"))
            .join("crismilauncher")
    }
}

fn bin_link_dir() -> PathBuf {
    home_dir().join(".local/bin")
}

fn existing_install() -> Option<PathBuf> {
    let dir = default_dir();
    dir.join("install.json").exists().then_some(dir)
}

// ---------- commandes --------------------------------------------------------
/// Commande sans fenêtre de console sous Windows.
fn cmd(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Lance une commande avec droits administrateur (fenêtre d'authentification graphique via pkexec).
fn run_privileged(args: &[&str]) -> Result<String, String> {
    let is_root = cmd("id").arg("-u").output().map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0").unwrap_or(false);
    let mut c = if is_root {
        cmd(args[0])
    } else {
        if cmd("pkexec").arg("--version").output().is_err() {
            return Err("pkexec est absent : installe les paquets à la main".into());
        }
        let mut c = cmd("pkexec");
        c.args(args);
        c
    };
    if is_root {
        c.args(&args[1..]);
    }
    let out = c.output().map_err(|e| e.to_string())?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(text)
    } else {
        Err(text.lines().rev().take(3).collect::<Vec<_>>().join(" · "))
    }
}

/// Paquets système nécessaires à l'interface (Linux uniquement).
fn system_packages() -> Option<(Vec<&'static str>, &'static str)> {
    if cfg!(windows) {
        return None;
    }
    let pm = ["pacman", "apt-get", "dnf", "zypper"].into_iter().find(|p| cmd("which").arg(p).output().map(|o| o.status.success()).unwrap_or(false))?;
    let pkgs = match pm {
        "pacman" => vec!["mesa", "libxkbcommon", "wayland", "libx11", "libxcursor", "libxrandr", "libxi", "fontconfig", "openssl", "ca-certificates"],
        "apt-get" => vec!["libgl1", "libegl1", "libxkbcommon0", "libwayland-client0", "libx11-6", "libxcursor1", "libxrandr2", "libxi6", "libfontconfig1", "libssl3", "ca-certificates"],
        "dnf" => vec!["mesa-libGL", "mesa-libEGL", "libxkbcommon", "wayland-libs", "libX11", "libXcursor", "libXrandr", "libXi", "fontconfig", "openssl", "ca-certificates"],
        _ => vec!["Mesa-libGL1", "Mesa-libEGL1", "libxkbcommon0", "libwayland-client0", "libX11-6", "libXcursor1", "libXrandr2", "libXi6", "fontconfig", "libopenssl3", "ca-certificates"],
    };
    Some((pkgs, pm))
}

fn install_system_packages() -> Result<String, String> {
    let (pkgs, pm) = system_packages().ok_or("gestionnaire de paquets non reconnu")?;
    let mut args: Vec<&str> = match pm {
        "pacman" => vec!["pacman", "-S", "--needed", "--noconfirm"],
        "apt-get" => vec!["apt-get", "install", "-y", "-qq"],
        "dnf" => vec!["dnf", "install", "-y", "-q"],
        _ => vec!["zypper", "--non-interactive", "install"],
    };
    args.extend(pkgs);
    if pm == "apt-get" {
        run_privileged(&["apt-get", "update", "-qq"])?;
    }
    run_privileged(&args)
}

fn install_java_package(v: u32) -> Result<String, String> {
    let (_, pm) = system_packages().ok_or("gestionnaire de paquets non reconnu")?;
    let pkg = match pm {
        "pacman" => if v == 8 { "jdk8-openjdk".to_string() } else { format!("jdk{v}-openjdk") },
        "apt-get" => format!("openjdk-{v}-jdk-headless"),
        _ => format!("java-{v}-openjdk-devel"),
    };
    let args: Vec<&str> = match pm {
        "pacman" => vec!["pacman", "-S", "--needed", "--noconfirm", &pkg],
        "apt-get" => vec!["apt-get", "install", "-y", "-qq", &pkg],
        "dnf" => vec!["dnf", "install", "-y", "-q", &pkg],
        _ => vec!["zypper", "--non-interactive", "install", &pkg],
    };
    run_privileged(&args)
}

/// Version majeure d'un Java à partir de la sortie de « java -version ».
fn java_major(java: &Path) -> Option<u32> {
    let out = cmd(java).arg("-version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    let start = text.find("version \"")? + "version \"".len();
    let rest = &text[start..];
    let version = &rest[..rest.find('"')?];
    let mut parts = version.split(|c: char| c == '.' || c == '_' || c == '-');
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

// ---------- téléchargement de Java ------------------------------------------
enum Msg {
    Step(String),
    Log(String),
    Progress(f32),
    Done(Result<(), String>),
}

fn http() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent("crismilauncher-setup/0.1")
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| e.to_string())
}

/// Adresse de téléchargement d'un JDK, et son format d'archive.
fn jdk_url(client: &reqwest::blocking::Client, vendor: &str, v: u32) -> Result<(String, &'static str), String> {
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    match vendor {
        "temurin" => Ok((format!("https://api.adoptium.net/v3/binary/latest/{v}/ga/{OS}/x64/jdk/hotspot/normal/eclipse"), ext)),
        "oracle" => Ok((format!("https://download.oracle.com/java/{v}/latest/jdk-{v}_{OS}-x64_bin.{ext}"), ext)),
        "graalvm" => {
            let releases: Vec<serde_json::Value> = client
                .get("https://api.github.com/repos/graalvm/graalvm-ce-builds/releases?per_page=30")
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json())
                .map_err(|e| format!("liste GraalVM indisponible : {e}"))?;
            let wanted_prefix = format!("graalvm-community-jdk-{v}");
            let wanted_suffix = format!("{OS}-x64_bin.{ext}");
            releases
                .iter()
                .filter_map(|r| r["assets"].as_array())
                .flatten()
                .find(|a| {
                    let n = a["name"].as_str().unwrap_or_default();
                    n.starts_with(&wanted_prefix) && n.ends_with(&wanted_suffix)
                })
                .and_then(|a| a["browser_download_url"].as_str())
                .map(|u| (u.to_string(), ext))
                .ok_or_else(|| format!("GraalVM {v} introuvable pour {OS}"))
        }
        other => Err(format!("fournisseur inconnu : {other}")),
    }
}

/// Télécharge un fichier en signalant l'avancement.
fn download(client: &reqwest::blocking::Client, url: &str, dest: &Path, tx: &Sender<Msg>) -> Result<(), String> {
    let mut resp = client
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("téléchargement impossible : {e}"))?;
    let total = resp.content_length().unwrap_or(0);
    let mut file = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut done: u64 = 0;
    loop {
        let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if total > 0 {
            let _ = tx.send(Msg::Progress(done as f32 / total as f32));
        }
    }
    Ok(())
}

/// Extrait une archive JDK dans `dest`, en retirant le dossier racine de l'archive.
fn extract(archive: &Path, dest: &Path) -> Result<(), String> {
    let tmp = dest.with_extension("extract-tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    if archive.extension().is_some_and(|e| e == "zip") {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(archive).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let Some(rel) = entry.enclosed_name() else { continue };
            let out = tmp.join(rel);
            if entry.is_dir() {
                std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            } else {
                if let Some(p) = out.parent() {
                    std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut f).map_err(|e| e.to_string())?;
            }
        }
    } else {
        let status = cmd("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(&tmp)
            .status()
            .map_err(|e| format!("tar introuvable : {e}"))?;
        if !status.success() {
            return Err("extraction de l'archive impossible".into());
        }
    }
    let root = std::fs::read_dir(&tmp)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .ok_or("archive vide")?;
    let _ = std::fs::remove_dir_all(dest);
    std::fs::rename(&root, dest).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

// ---------- réglages ---------------------------------------------------------
#[derive(Clone)]
struct Settings {
    dir: String,
    vendor: usize,
    v8: bool,
    v17: bool,
    v21: bool,
    oracle_ok: bool,
    shortcuts: bool,
    system_deps: bool,
}

impl Settings {
    fn vendor_id(&self) -> &'static str {
        vendors().get(self.vendor).map(|v| v.0).unwrap_or("none")
    }
    fn versions(&self) -> Vec<u32> {
        let mut v = Vec::new();
        if self.v8 {
            v.push(8);
        }
        if self.v17 {
            v.push(17);
        }
        if self.v21 {
            v.push(21);
        }
        v
    }
}

// ---------- installation -----------------------------------------------------
fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(path);
    std::fs::write(path, bytes).map_err(|e| format!("{} : {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn exe(name: &str) -> String {
    format!("{name}{}", if cfg!(windows) { ".exe" } else { "" })
}

fn run_install(s: Settings, tx: Sender<Msg>) -> Result<(), String> {
    let say = |m: &str| {
        let _ = tx.send(Msg::Log(m.to_string()));
    };
    let step = |m: &str| {
        let _ = tx.send(Msg::Step(m.to_string()));
    };
    let dir = PathBuf::from(&s.dir);

    // 1. Fichiers du lanceur
    step("Copie des fichiers du lanceur");
    let (cli_path, gui_path) = if cfg!(windows) {
        (dir.join(exe("crismilauncher")), dir.join(exe("crismilauncher-gui")))
    } else {
        (dir.join("bin/crismilauncher"), dir.join("bin/crismilauncher-gui"))
    };
    write_file(&cli_path, payload::CLI)?;
    write_file(&gui_path, payload::GUI)?;
    write_file(&dir.join("crismilauncher.png"), ICON)?;
    let uninstaller = dir.join(if cfg!(windows) { "desinstaller.exe" } else { "desinstaller" });
    if let Ok(me) = std::env::current_exe() {
        let _ = std::fs::copy(&me, &uninstaller);
    }
    std::fs::write(
        dir.join("install.json"),
        serde_json::json!({ "version": VERSION.trim_start_matches('v'), "dir": s.dir }).to_string(),
    )
    .map_err(|e| e.to_string())?;
    say(&format!("lanceur installé dans {}", dir.display()));

    if cfg!(not(windows)) {
        let links = bin_link_dir();
        std::fs::create_dir_all(&links).map_err(|e| e.to_string())?;
        for (name, target) in [("crismilauncher", &cli_path), ("crismilauncher-gui", &gui_path)] {
            let link = links.join(name);
            let _ = std::fs::remove_file(&link);
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, &link).map_err(|e| e.to_string())?;
            say(&format!("commande {name} disponible dans {}", links.display()));
        }
        if !std::env::var("PATH").unwrap_or_default().split(':').any(|p| Path::new(p) == links) {
            say(&format!("! {} n'est pas dans ton PATH : ajoute-le à ton shell", links.display()));
        }
    }

    // 2. Raccourcis et désinstallation
    step("Raccourcis et menu");
    if cfg!(windows) {
        register_windows(&dir, &cli_path, &gui_path, &uninstaller, s.shortcuts, &say);
    } else if s.shortcuts {
        let apps = home_dir().join(".local/share/applications");
        let icons = home_dir().join(".local/share/icons/hicolor/256x256/apps");
        std::fs::create_dir_all(&apps).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&icons).map_err(|e| e.to_string())?;
        std::fs::copy(dir.join("crismilauncher.png"), icons.join("crismilauncher.png")).map_err(|e| e.to_string())?;
        std::fs::write(
            apps.join("crismilauncher.desktop"),
            format!(
                "[Desktop Entry]\nType=Application\nName=CrismiLauncher\nComment=Lanceur Minecraft rapide\nExec={}\nIcon=crismilauncher\nTerminal=false\nCategories=Game;\n",
                gui_path.display()
            ),
        )
        .map_err(|e| e.to_string())?;
        say("entrée de menu créée");
    }

    // 3. Bibliothèques système (Linux)
    if s.system_deps && cfg!(not(windows)) {
        step("Bibliothèques graphiques");
        match install_system_packages() {
            Ok(_) => say("bibliothèques graphiques installées"),
            Err(e) => say(&format!("! bibliothèques non installées : {e}")),
        }
    }

    // 4. Java
    let vendor = s.vendor_id();
    if vendor == "system" {
        for v in s.versions() {
            step(&format!("Java {v} (paquets de la distribution)"));
            match install_java_package(v) {
                Ok(_) => say(&format!("Java {v} installé")),
                Err(e) => say(&format!("! Java {v} non installé : {e}")),
            }
        }
    } else if vendor != "none" {
        let client = http()?;
        let java_root = dir.join("java");
        std::fs::create_dir_all(&java_root).map_err(|e| e.to_string())?;
        let mut java8: Option<PathBuf> = None;
        let mut best: Option<(u32, PathBuf)> = None;
        for v in s.versions() {
            step(&format!("Java {v} ({vendor})"));
            let result = (|| -> Result<PathBuf, String> {
                let (url, ext) = jdk_url(&client, vendor, v)?;
                let archive = java_root.join(format!("jdk-{vendor}-{v}.{ext}"));
                download(&client, &url, &archive, &tx)?;
                let dest = java_root.join(format!("{vendor}-{v}"));
                extract(&archive, &dest)?;
                let _ = std::fs::remove_file(&archive);
                let java = dest.join("bin").join(exe("java"));
                match java_major(&java) {
                    Some(m) if m == v => Ok(java),
                    Some(m) => Err(format!("version inattendue : Java {m} au lieu de {v}")),
                    None => Err("binaire java introuvable dans l'archive".into()),
                }
            })();
            match result {
                Ok(java) => {
                    say(&format!("Java {v} prêt : {}", java.display()));
                    if v == 8 {
                        java8 = Some(java.clone());
                    }
                    if best.as_ref().map_or(true, |(b, _)| v > *b) {
                        best = Some((v, java));
                    }
                }
                Err(e) => say(&format!("! Java {v} non installé : {e}")),
            }
        }

        // 5. Configuration du lanceur
        step("Configuration du lanceur");
        let data = data_dir();
        std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        if let Some(j8) = &java8 {
            std::fs::write(data.join("java8.txt"), format!("{}\n", j8.display())).map_err(|e| e.to_string())?;
            say("Java 8 enregistré pour Minecraft 1.8 à 1.12");
        }
        if let Some((_, java)) = &best {
            let cfg_path = data.join("config.json");
            let mut cfg: serde_json::Map<String, serde_json::Value> = std::fs::read(&cfg_path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            cfg.entry("java").or_insert(serde_json::Value::String(java.display().to_string()));
            std::fs::write(&cfg_path, serde_json::to_vec_pretty(&cfg).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            say(&format!("Java par défaut : {}", java.display()));
        }
    }

    step("Terminé");
    say("Installation terminée");
    Ok(())
}

/// Windows : raccourcis (menu Démarrer, bureau) et entrée dans « Applications et fonctionnalités ».
fn register_windows(dir: &Path, cli: &Path, gui: &Path, uninstaller: &Path, shortcuts: bool, say: &dyn Fn(&str)) {
    let ps_quote = |p: &Path| p.display().to_string().replace('\'', "''");
    if shortcuts {
        let appdata = std::env::var("APPDATA").unwrap_or_default();
        let menu = PathBuf::from(&appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\CrismiLauncher.lnk");
        let desktop = home_dir().join("Desktop\\CrismiLauncher.lnk");
        for lnk in [menu, desktop] {
            let script = format!(
                "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.IconLocation='{},0';$s.Save()",
                ps_quote(&lnk),
                ps_quote(gui),
                ps_quote(dir),
                ps_quote(gui)
            );
            let ok = cmd("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                say(&format!("raccourci créé : {}", lnk.display()));
            } else {
                say(&format!("! raccourci non créé : {}", lnk.display()));
            }
        }
    }
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\CrismiLauncher";
    let values = [
        ("DisplayName", "CrismiLauncher".to_string()),
        ("DisplayVersion", VERSION.to_string()),
        ("Publisher", "CrismiLauncher".to_string()),
        ("InstallLocation", dir.display().to_string()),
        ("DisplayIcon", gui.display().to_string()),
        ("UninstallString", format!("\"{}\" --uninstall", uninstaller.display())),
    ];
    for (name, value) in values {
        let _ = cmd("reg").args(["add", key, "/v", name, "/t", "REG_SZ", "/d", &value, "/f"]).status();
    }
    say("entrée ajoutée à « Applications et fonctionnalités »");
    let _ = cli;
}

fn run_uninstall(dir: PathBuf, tx: Sender<Msg>) -> Result<(), String> {
    let say = |m: &str| {
        let _ = tx.send(Msg::Log(m.to_string()));
    };
    let _ = tx.send(Msg::Step("Suppression du lanceur".into()));
    if cfg!(windows) {
        let _ = std::fs::remove_file(home_dir().join("Desktop\\CrismiLauncher.lnk"));
        let _ = std::fs::remove_file(
            PathBuf::from(std::env::var("APPDATA").unwrap_or_default())
                .join("Microsoft\\Windows\\Start Menu\\Programs\\CrismiLauncher.lnk"),
        );
        let _ = cmd("reg")
            .args(["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\CrismiLauncher", "/f"])
            .status();
        say("raccourcis et entrée système supprimés");
    } else {
        for name in ["crismilauncher", "crismilauncher-gui"] {
            let _ = std::fs::remove_file(bin_link_dir().join(name));
        }
        let _ = std::fs::remove_file(home_dir().join(".local/share/applications/crismilauncher.desktop"));
        let _ = std::fs::remove_file(home_dir().join(".local/share/icons/hicolor/256x256/apps/crismilauncher.png"));
        say("commandes, menu et icône supprimés");
    }
    if cfg!(windows) {
        // L'installeur désinstallé est lui-même dans le dossier : on le supprime après sa fin
        for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
            let p = entry.path();
            if p.file_name().is_some_and(|n| n != "desinstaller.exe") {
                if p.is_dir() {
                    let _ = std::fs::remove_dir_all(&p);
                } else {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        let _ = cmd("cmd")
            .args(["/C", "ping", "-n", "3", "127.0.0.1", ">nul", "&", "rmdir", "/s", "/q"])
            .arg(&dir)
            .spawn();
    } else {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    say("programme supprimé");
    say("tes instances, ton cache et ton Java de données sont conservés");
    let _ = tx.send(Msg::Step("Terminé".into()));
    Ok(())
}

// ---------- interface --------------------------------------------------------
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Setup,
    Progress,
    Done,
    Uninstall,
}

struct App {
    page: Page,
    s: Settings,
    uninstall_mode: bool,
    existing: bool,
    rx: Option<Receiver<Msg>>,
    log: Vec<String>,
    step: String,
    progress: f32,
    result: Option<Result<(), String>>,
    launch_after: bool,
    logo: Option<egui::TextureHandle>,
    /// Page affichée précédemment et instant d'entrée, pour animer les transitions
    last_page: Page,
    page_since: f64,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_style(&cc.egui_ctx);
        let logo = image::load_from_memory(ICON).ok().map(|img| {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            cc.egui_ctx.load_texture("logo", color, egui::TextureOptions::LINEAR)
        });
        let uninstall_mode = std::env::args().any(|a| a == "--uninstall");
        let existing = existing_install().is_some();
        let dir = existing_install().unwrap_or_else(default_dir).display().to_string();
        let java_default = if cfg!(windows) { 0 } else { 0 };
        App {
            page: if uninstall_mode { Page::Uninstall } else { Page::Setup },
            s: Settings {
                dir,
                vendor: java_default,
                v8: false,
                v17: false,
                v21: true,
                oracle_ok: false,
                shortcuts: true,
                system_deps: cfg!(not(windows)),
            },
            uninstall_mode,
            existing,
            rx: None,
            log: Vec::new(),
            step: String::new(),
            progress: 0.0,
            result: None,
            launch_after: true,
            logo,
            last_page: if uninstall_mode { Page::Uninstall } else { Page::Setup },
            page_since: 0.0,
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.log.clear();
        self.progress = 0.0;
        self.result = None;
        self.page = Page::Progress;
        let s = self.s.clone();
        let dir = PathBuf::from(&s.dir);
        let ctx = ctx.clone();
        let uninstall = self.uninstall_mode;
        thread::spawn(move || {
            let outcome = if uninstall { run_uninstall(dir, tx.clone()) } else { run_install(s, tx.clone()) };
            let _ = tx.send(Msg::Done(outcome));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        let Some(rx) = self.rx.take() else { return };
        let mut finished = None;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                Msg::Step(s) => self.step = s,
                Msg::Log(l) => self.log.push(l),
                Msg::Progress(p) => self.progress = p,
                Msg::Done(r) => finished = Some(r),
            }
        }
        match finished {
            Some(r) => {
                self.result = Some(r);
                self.page = Page::Done;
            }
            None => self.rx = Some(rx),
        }
    }

    fn valid(&self) -> bool {
        if self.page != Page::Setup {
            return true;
        }
        if self.s.dir.trim().is_empty() {
            return false;
        }
        let vendor = self.s.vendor_id();
        if vendor == "none" {
            return true;
        }
        if vendor == "oracle" && !self.s.oracle_ok {
            return false;
        }
        self.s.v8 || self.s.v17 || self.s.v21
    }
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), egui::FontData::from_static(FONT_REG));
    fonts.font_data.insert("inter-medium".into(), egui::FontData::from_static(FONT_MED));
    fonts.font_data.insert("inter-semibold".into(), egui::FontData::from_static(FONT_SEMI));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
    fonts.families.insert(FontFamily::Name("medium".into()), vec!["inter-medium".into()]);
    fonts.families.insert(FontFamily::Name("heading".into()), vec!["inter-semibold".into()]);
    ctx.set_fonts(fonts);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(19, 21, 30);
    visuals.window_fill = Color32::from_rgb(11, 13, 19);
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.55);
    visuals.hyperlink_color = ACCENT;
    let round = egui::Rounding::same(8.0);
    visuals.widgets.inactive.rounding = round;
    visuals.widgets.hovered.rounding = round;
    visuals.widgets.active.rounding = round;
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(30, 34, 48);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(30, 34, 48);
    visuals.widgets.hovered.bg_fill = ACCENT.gamma_multiply(0.25);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(16.0, 8.0);
    style.text_styles = [
        (egui::TextStyle::Heading, egui::FontId::new(22.0, FontFamily::Name("heading".into()))),
        (egui::TextStyle::Body, egui::FontId::new(14.5, FontFamily::Proportional)),
        (egui::TextStyle::Button, egui::FontId::new(14.5, FontFamily::Name("medium".into()))),
        (egui::TextStyle::Small, egui::FontId::new(12.0, FontFamily::Proportional)),
        (egui::TextStyle::Monospace, egui::FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();
    ctx.set_style(style);
}

/// Mélange de deux couleurs (t = 0 : a, t = 1 : b).
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Courbe d'accélération douce : rapide au début, se pose en douceur.
fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Bouton principal : survol (éclaircissement, léger halo), pression (rétrécissement).
fn accent_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    let size = egui::vec2(170.0, 38.0);
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let ctx = ui.ctx().clone();
    let hover = ctx.animate_bool_with_time(resp.id.with("hover"), enabled && resp.hovered(), 0.18);
    let press = ctx.animate_bool_with_time(resp.id.with("press"), enabled && resp.is_pointer_button_down_on(), 0.08);
    let base = if enabled { ACCENT } else { ACCENT.gamma_multiply(0.35) };
    let fill = mix(base, Color32::from_rgb(160, 158, 255), hover);
    let shrink = 1.0 - 0.04 * press;
    let body = egui::Rect::from_center_size(rect.center(), size * shrink);
    if hover > 0.01 {
        let halo = ACCENT.gamma_multiply(0.35 * hover);
        ui.painter().rect_stroke(body.expand(3.0), egui::Rounding::same(13.0), egui::Stroke::new(2.0_f32, halo));
    }
    ui.painter().rect_filled(body, egui::Rounding::same(10.0), fill);
    ui.painter().text(
        body.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::new(14.5, FontFamily::Name("medium".into())),
        Color32::WHITE,
    );
    if enabled && resp.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Coche animée : le cercle apparaît, puis la coche se dessine. `t` va de 0 à 1.
fn draw_check(ui: &mut egui::Ui, t: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(72.0, 72.0), egui::Sense::hover());
    let c = rect.center();
    let circle = ease_out((t / 0.5).clamp(0.0, 1.0));
    let r = 30.0 * circle;
    ui.painter().circle_filled(c, r, GREEN.gamma_multiply(0.18));
    ui.painter().circle_stroke(c, r, egui::Stroke::new(2.5_f32, GREEN));
    let draw = ease_out(((t - 0.35) / 0.5).clamp(0.0, 1.0));
    let (a, b, d) = (c + egui::vec2(-13.0, 1.0), c + egui::vec2(-4.0, 10.0), c + egui::vec2(14.0, -9.0));
    let points = if draw < 0.5 {
        let k = draw / 0.5;
        vec![a, a + (b - a) * k]
    } else {
        let k = (draw - 0.5) / 0.5;
        vec![a, b, b + (d - b) * k]
    };
    if points.len() >= 2 {
        ui.painter().add(egui::Shape::line(points, egui::Stroke::new(4.0_f32, GREEN)));
    }
}

fn plain_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(text).min_size(egui::vec2(120.0, 36.0)))
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(Color32::from_rgb(26, 30, 42))
        .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(36, 41, 58)))
        .rounding(egui::Rounding::same(14.0))
        .inner_margin(egui::Margin::same(18.0))
        .show(ui, add);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        // Animations fluides : on redessine en continu (l'installeur ne reste ouvert que quelques minutes)
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
        let now = ctx.input(|i| i.time);
        if self.page != self.last_page {
            self.last_page = self.page;
            self.page_since = now;
        }

        // En-tête : logo, titre et indicateur d'étapes animé
        egui::TopBottomPanel::top("header")
            .frame(egui::Frame::none().fill(Color32::from_rgb(14, 16, 23)).inner_margin(egui::Margin::symmetric(24.0, 16.0)))
            .show(ctx, |ui| {
                // Halos discrets qui flottent derrière l'en-tête
                let band = ui.max_rect();
                for i in 0..4 {
                    let k = i as f32;
                    let x = band.right() - 60.0 - k * 70.0 + (now as f32 * 0.4 + k).sin() * 14.0;
                    let y = band.center().y + (now as f32 * 0.7 + k * 1.3).cos() * 8.0;
                    ui.painter().circle_filled(egui::pos2(x, y), 22.0 + k * 3.0, ACCENT.gamma_multiply(0.05));
                }
                ui.horizontal(|ui| {
                    if let Some(logo) = &self.logo {
                        let pulse = 1.0 + 0.02 * (now as f32 * 2.2).sin();
                        ui.image((logo.id(), egui::vec2(38.0, 38.0) * pulse));
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new("CrismiLauncher").font(egui::FontId::new(19.0, FontFamily::Name("heading".into()))).color(Color32::WHITE));
                        let sub = if self.uninstall_mode { "Désinstallation" } else { "Installation" };
                        ui.label(RichText::new(format!("{sub} · version {VERSION}")).small().color(Color32::GRAY));
                    });
                    if !self.uninstall_mode {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let current = match self.page {
                                Page::Setup => 0,
                                Page::Progress => 1,
                                _ => 2,
                            };
                            for i in (0..3).rev() {
                                let on = ctx.animate_bool_with_time(egui::Id::new(("dot", i)), i == current, 0.25);
                                let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                                let color = mix(Color32::DARK_GRAY, ACCENT, on);
                                ui.painter().circle_filled(rect.center(), 3.0 + 2.5 * on, color);
                            }
                        });
                    }
                });
            });

        // Pied : navigation
        egui::TopBottomPanel::bottom("footer")
            .frame(egui::Frame::none().fill(Color32::from_rgb(14, 16, 23)).inner_margin(egui::Margin::symmetric(24.0, 14.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    match self.page {
                        Page::Progress => {
                            ui.add_enabled(false, egui::Button::new("Installation en cours…").min_size(egui::vec2(180.0, 36.0)));
                        }
                        Page::Done => {}
                        _ => {
                            if plain_button(ui, "Annuler").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match self.page {
                            Page::Setup => {
                                let label = if self.existing { "Mettre à jour" } else { "Installer" };
                                if accent_button(ui, label, self.valid()).clicked() {
                                    self.start(ctx);
                                }
                            }
                            Page::Uninstall => {
                                if accent_button(ui, "Désinstaller", self.existing).clicked() {
                                    self.start(ctx);
                                }
                            }
                            Page::Done => {
                                if accent_button(ui, "Terminer", true).clicked() {
                                    if self.launch_after && self.result.as_ref().is_some_and(|r| r.is_ok()) && !self.uninstall_mode {
                                        let gui = if cfg!(windows) {
                                            PathBuf::from(&self.s.dir).join("crismilauncher-gui.exe")
                                        } else {
                                            PathBuf::from(&self.s.dir).join("bin/crismilauncher-gui")
                                        };
                                        let _ = cmd(&gui).spawn();
                                    }
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                            Page::Progress => {}
                        }
                    });
                });
            });

        // Contenu de la page, avec fondu et glissement à chaque changement d'écran
        let t = ((now - self.page_since) / 0.32).clamp(0.0, 1.0) as f32;
        let e = ease_out(t);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(28.0, 18.0)))
            .show(ctx, |ui| {
                ui.multiply_opacity(e);
                ui.add_space((1.0 - e) * 14.0);
                match self.page {
                    Page::Setup => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.page_setup(ui));
                    }
                    Page::Progress => self.page_progress(ui),
                    Page::Done => self.page_done(ui),
                    Page::Uninstall => self.page_uninstall(ui),
                }
            });
    }
}

impl App {
    /// Écran unique : dossier, Java et options. Tout se règle ici, puis on installe.
    fn page_setup(&mut self, ui: &mut egui::Ui) {
        ui.heading("Installer CrismiLauncher");
        if self.existing {
            ui.colored_label(GREEN, "Une installation existe déjà : elle sera mise à jour.");
        }
        ui.add_space(8.0);

        ui.label(RichText::new("Dossier d'installation").strong());
        ui.add(egui::TextEdit::singleline(&mut self.s.dir).desired_width(f32::INFINITY));
        ui.add_space(10.0);

        card(ui, |ui| {
            ui.label(RichText::new("Java pour Minecraft").strong());
            ui.add_space(4.0);
            for (i, (_, label)) in vendors().iter().enumerate() {
                ui.radio_value(&mut self.s.vendor, i, *label);
            }
            if self.s.vendor_id() == "oracle" {
                ui.add_space(4.0);
                ui.checkbox(&mut self.s.oracle_ok, "J'accepte la licence Oracle NFTC");
            }
            if self.s.vendor_id() != "none" {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.s.v8, "Java 8 (Minecraft 1.8 à 1.12)");
                    ui.checkbox(&mut self.s.v17, "Java 17 (1.17 à 1.20.4)");
                    ui.checkbox(&mut self.s.v21, "Java 21 (récent)");
                });
                if !self.valid() && self.s.vendor_id() != "oracle" {
                    ui.colored_label(RED, "Coche au moins une version de Java.");
                }
            }
        });
        ui.add_space(10.0);

        card(ui, |ui| {
            ui.checkbox(&mut self.s.shortcuts, "Créer les raccourcis (menu et bureau)");
            if cfg!(not(windows)) {
                ui.checkbox(&mut self.s.system_deps, "Installer les bibliothèques graphiques (mot de passe demandé)");
            }
        });
        if !self.valid() && self.s.dir.trim().is_empty() {
            ui.add_space(6.0);
            ui.colored_label(RED, "Indique un dossier d'installation.");
        }
    }

    fn page_progress(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.heading(if self.uninstall_mode { "Désinstallation en cours" } else { "Installation en cours" });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if self.rx.is_some() {
                ui.spinner();
            }
            ui.label(RichText::new(&self.step).strong());
        });
        ui.add_space(6.0);
        let shown = ui.ctx().animate_value_with_time(egui::Id::new("install-progress"), self.progress, 0.3);
        ui.add(
            egui::ProgressBar::new(shown)
                .show_percentage()
                .fill(ACCENT)
                .desired_width(f32::INFINITY)
                .animate(true),
        );
        ui.add_space(10.0);
        card(ui, |ui| {
            egui::ScrollArea::vertical().stick_to_bottom(true).max_height(230.0).auto_shrink([false, false]).show(ui, |ui| {
                for line in &self.log {
                    let color = if line.starts_with('!') { RED } else { Color32::LIGHT_GRAY };
                    ui.label(RichText::new(line).monospace().color(color));
                }
            });
        });
    }

    fn page_done(&mut self, ui: &mut egui::Ui) {
        let t = ui.ctx().input(|i| i.time) as f32 - self.page_since as f32;
        if matches!(self.result, Some(Ok(()))) {
            ui.horizontal(|ui| {
                draw_check(ui, (t / 0.9).clamp(0.0, 1.0));
                ui.vertical(|ui| {
                    ui.add_space(14.0);
                });
            });
        }
        ui.add_space(4.0);
        match &self.result {
            Some(Ok(())) => {
                ui.heading(if self.uninstall_mode { "Désinstallation terminée" } else { "CrismiLauncher est installé" });
                ui.add_space(8.0);
                let warnings = self.log.iter().filter(|l| l.starts_with('!')).count();
                if warnings == 0 {
                    ui.colored_label(GREEN, "Tout s'est bien passé.");
                } else {
                    ui.colored_label(RED, format!("Installé, avec {warnings} avertissement(s) : voir le détail ci-dessous."));
                }
                if !self.uninstall_mode {
                    ui.add_space(8.0);
                    ui.checkbox(&mut self.launch_after, "Lancer CrismiLauncher maintenant");
                }
            }
            Some(Err(e)) => {
                ui.heading("Échec de l'installation");
                ui.add_space(8.0);
                ui.colored_label(RED, e.as_str());
            }
            None => {}
        }
        ui.add_space(10.0);
        card(ui, |ui| {
            egui::ScrollArea::vertical().max_height(200.0).auto_shrink([false, false]).show(ui, |ui| {
                for line in &self.log {
                    let color = if line.starts_with('!') { RED } else { Color32::LIGHT_GRAY };
                    ui.label(RichText::new(line).monospace().color(color));
                }
            });
        });
    }

    fn page_uninstall(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.heading("Désinstaller CrismiLauncher");
        ui.add_space(10.0);
        if self.existing {
            card(ui, |ui| {
                ui.label(format!("Le lanceur installé dans {} va être supprimé.", default_dir().display()));
                ui.add_space(4.0);
                ui.weak("Tes instances, mondes, mods et ton cache sont conservés dans le dossier de données :");
                ui.label(data_dir().display().to_string());
            });
        } else {
            ui.colored_label(RED, "Aucune installation de CrismiLauncher n'a été trouvée.");
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([760.0, 600.0])
            .with_min_inner_size([760.0, 600.0])
            .with_title("Installation de CrismiLauncher"),
        ..Default::default()
    };
    eframe::run_native("CrismiLauncher · installation", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
