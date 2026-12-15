//! Interface graphique de CrismiLauncher. Elle pilote le CLI en sous-processus.

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Shape, Stroke};
use std::f32::consts::TAU;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
#[path = "../i18n.rs"]
mod i18n;
use i18n::{t, Lang};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type Log = Arc<Mutex<Vec<String>>>;
type Shared<T> = Arc<Mutex<T>>;
type SearchResult = Option<Result<Vec<ModHit>, String>>;
/// Instances en cours d'exécution : nom → identifiant du groupe de processus.
type Running = Shared<HashMap<String, u32>>;

const GREEN: Color32 = Color32::from_rgb(110, 200, 130);
const RED: Color32 = Color32::from_rgb(230, 100, 100);
const LOADERS: [&str; 5] = ["vanilla", "fabric", "quilt", "forge", "neoforge"];
/// Catégories proposées dans le gestionnaire de mods (libellé, identifiant Modrinth).
const CATEGORIES: [(&str, Option<&str>); 8] = [
    ("Tous", None),
    ("Optimisation", Some("optimization")),
    ("Bibliothèques", Some("library")),
    ("Aventure", Some("adventure")),
    ("Technologie", Some("technology")),
    ("Magie", Some("magic")),
    ("Mobs", Some("mobs")),
    ("Utilitaires", Some("utility")),
];
const PAGE: u32 = 30;
/// Sources de mods : Modrinth (sans clé) et CurseForge (clé d'API requise).
const SOURCES: [&str; 2] = ["modrinth", "curseforge"];
const SOURCE_LABELS: [&str; 2] = ["Modrinth", "CurseForge"];
/// Fonds d'écran proposés (le n°0 désactive le fond).
const BG_NAMES: [&str; 9] = [
    "Aucun",
    "Aurore",
    "Nuit étoilée",
    "Violet",
    "Océan",
    "Synthwave",
    "Coucher de soleil",
    "Forêt",
    "Ciel clair",
];

fn background_bytes(i: usize) -> Option<&'static [u8]> {
    match i {
        1 => Some(&include_bytes!("../../assets/backgrounds/aurora.jpg")[..]),
        2 => Some(&include_bytes!("../../assets/backgrounds/nuit.png")[..]),
        3 => Some(&include_bytes!("../../assets/backgrounds/violet.png")[..]),
        4 => Some(&include_bytes!("../../assets/backgrounds/ocean.png")[..]),
        5 => Some(&include_bytes!("../../assets/backgrounds/synthwave.png")[..]),
        6 => Some(&include_bytes!("../../assets/backgrounds/coucher.png")[..]),
        7 => Some(&include_bytes!("../../assets/backgrounds/foret.png")[..]),
        8 => Some(&include_bytes!("../../assets/backgrounds/ciel.png")[..]),
        _ => None,
    }
}

fn decode_background(ctx: &egui::Context, index: usize, bytes: &[u8]) -> Option<(egui::TextureHandle, [f32; 2])> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let handle = ctx.load_texture(format!("background-{index}"), color, egui::TextureOptions::LINEAR);
    Some((handle, [size[0] as f32, size[1] as f32]))
}

/// Recadre l'image pour remplir l'écran sans la déformer.
fn cover_uv(img: [f32; 2], screen: egui::Rect) -> egui::Rect {
    let img_ratio = img[0] / img[1];
    let screen_ratio = screen.width() / screen.height();
    if screen_ratio > img_ratio {
        let visible = img_ratio / screen_ratio;
        let y0 = (1.0 - visible) / 2.0;
        egui::Rect::from_min_max(egui::pos2(0.0, y0), egui::pos2(1.0, y0 + visible))
    } else {
        let visible = screen_ratio / img_ratio;
        let x0 = (1.0 - visible) / 2.0;
        egui::Rect::from_min_max(egui::pos2(x0, 0.0), egui::pos2(x0 + visible, 1.0))
    }
}

/// Cadre des panneaux : translucide quand un fond est affiché, pour garder le texte lisible.
/// Couleur des messages d'état, lisible sur fond sombre comme clair.
fn tone(ui: &egui::Ui, ok: bool) -> Color32 {
    match (ui.visuals().dark_mode, ok) {
        (true, true) => GREEN,
        (true, false) => RED,
        (false, true) => Color32::from_rgb(20, 120, 50),
        (false, false) => Color32::from_rgb(180, 30, 30),
    }
}

fn frame_for(ctx: &egui::Context, with_bg: bool, dark: bool, central: bool) -> egui::Frame {
    let base = if central {
        egui::Frame::central_panel(&ctx.style())
    } else {
        egui::Frame::side_top_panel(&ctx.style())
    };
    if with_bg {
        if dark {
            base.fill(Color32::from_black_alpha(if central { 120 } else { 175 }))
        } else {
            base.fill(Color32::from_white_alpha(if central { 150 } else { 200 }))
        }
    } else {
        base
    }
}

/// Migre les données de l'ancien nom (rlauncher) vers le nouveau (crismilauncher).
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
        let _ = std::fs::rename(&old, &new);
    }
}

fn main() -> eframe::Result<()> {
    migrate_data_dir();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([860.0, 520.0])
            .with_title(if cfg!(feature = "dev-tools") { "CrismiLauncher DEV" } else { "CrismiLauncher" }),
        ..Default::default()
    };
    eframe::run_native("CrismiLauncher", options, Box::new(|_cc| Ok(Box::new(App::new()))))
}

#[derive(Deserialize, Clone)]
struct ModHit {
    project_id: String,
    #[serde(default)]
    slug: String,
    title: String,
    #[serde(default)]
    author: String,
    description: String,
    downloads: u64,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    gallery: Vec<String>,
}

#[derive(Clone)]
struct InstanceInfo {
    icon: String,
    group: String,
    name: String,
    version: String,
    loader: String,
    loader_version: String,
}

impl InstanceInfo {
    fn loader_label(&self) -> String {
        match self.loader.as_str() {
            "fabric" => format!("Fabric {}", self.loader_version),
            "quilt" => format!("Quilt {}", self.loader_version),
            "forge" => format!("Forge {}", self.loader_version),
            "neoforge" => format!("NeoForge {}", self.loader_version),
            _ => "Vanilla".to_string(),
        }
    }

    /// Les mods ne fonctionnent que sur Fabric et Quilt.
    fn accepts_mods(&self) -> bool {
        matches!(self.loader.as_str(), "fabric" | "quilt" | "forge" | "neoforge")
    }
}

/// Onglets d'une instance sélectionnée.
/// Aperçu d'un modpack renvoyé par le CLI.
#[derive(Deserialize, Clone, Default)]
struct MpInfo {
    #[serde(default)]
    body: String,
    #[serde(default)]
    mods: Vec<MpMod>,
}

#[derive(Deserialize, Clone)]
struct MpMod {
    #[allow(dead_code)]
    project_id: String,
    title: String,
    #[serde(default)]
    icon_url: Option<String>,
}

#[derive(Clone, Default)]
struct InstEdit {
    username: String,
    memory: String,
    java: String,
    extra: String,
    notes: String,
    icon: String,
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Play,
    Mods,
    Config,
}

/// Vues globales de l'application.
#[derive(PartialEq, Clone, Copy)]
enum View {
    Instance,
    #[allow(dead_code)]
    NewInstance,
    Modpacks,
    Account,
    Settings,
}

/// Actions demandées pendant le dessin, exécutées une fois l'interface terminée.
enum Action {
    /// Commande du CLI, exécutée en tâche (install, mods, logout, login, instances…)
    Cli(Vec<String>),
    /// Lancement du jeu : suivi de l'instance pour pouvoir l'arrêter
    Launch(String, Vec<String>),
    /// Arrêt de l'instance en cours
    Stop(String),
}

struct App {
    data: PathBuf,
    cli: PathBuf,
    versions: Shared<Vec<String>>,
    show_snapshots: bool,
    instances: Vec<InstanceInfo>,
    selected: Option<String>,
    installed_mods: Vec<String>,
    installed_ids: HashSet<String>,
    tab: Tab,
    view: View,
    install_version: String,
    install_name: String,
    install_loader: usize,
    username: String,
    memory: String,
    java: String,
    offline: bool,
    confirm_delete: bool,
    mods_query: String,
    category: usize,
    mods_view_installed: bool,
    mod_results: Shared<SearchResult>,
    mod_busy: Arc<AtomicBool>,
    mod_offset: u32,
    mods_loaded_for: Option<String>,
    sort_by_downloads: bool,
    detail: Option<ModHit>,
    checked: HashSet<String>,
    images: HashMap<String, egui::TextureHandle>,
    image_requested: HashSet<String>,
    image_queue: Shared<Vec<(String, Option<egui::ColorImage>)>>,
    image_pending: usize,
    bodies: Shared<HashMap<String, String>>,
    body_requested: HashSet<String>,
    md_cache: CommonMarkCache,
    client_id: String,
    background: usize,
    source: usize,
    cf_key: String,
    lang: Lang,
    create_open: bool,
    cr_search: String,
    cr_version: String,
    cr_loader: usize,
    cr_loader_version: String,
    cr_name: String,
    cr_name_auto: bool,
    cr_group: String,
    cf_id: String,
    install_user: String,
    edit: InstEdit,
    edit_for: Option<String>,
    icons: HashMap<String, egui::TextureHandle>,
    icon_checked: HashSet<String>,
    mp_query: String,
    mp_results: Shared<SearchResult>,
    mp_busy: Arc<AtomicBool>,
    mp_detail: Option<ModHit>,
    mp_info: Shared<HashMap<String, MpInfo>>,
    mp_info_requested: HashSet<String>,
    mp_loaded: bool,
    dark: bool,
    theme_applied: bool,
    mod_version: Arc<AtomicUsize>,
    mod_seen: usize,
    mod_cache: Arc<SearchResult>,
    bg_index: Option<usize>,
    last_size: Option<(i32, i32)>,
    bg_current: Option<(egui::TextureHandle, [f32; 2])>,
    account: Option<String>,
    login_active: bool,
    login_status: Option<(bool, String)>,
    log: Log,
    busy: Arc<AtomicBool>,
    was_busy: bool,
    running: Running,
}

impl App {
    fn new() -> Self {
        let dirs = directories::ProjectDirs::from("", "", "crismilauncher")
            .expect("dossier utilisateur introuvable");
        let data = dirs.data_dir().to_path_buf();
        // Le CLI est installé à côté de l'interface ; sinon on compte sur le PATH.
        let cli = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(format!("crismilauncher{}", std::env::consts::EXE_SUFFIX))))
            .filter(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from(format!("crismilauncher{}", std::env::consts::EXE_SUFFIX)));

        let versions: Shared<Vec<String>> = Arc::new(Mutex::new(Vec::new()));
        fetch_versions(cli.clone(), versions.clone(), false);

        let g_data = data.clone();
        let mut app = App {
            client_id: read_client_id(&data).unwrap_or_default(),
            background: read_background(&data).unwrap_or(0),
            source: 0,
            cf_id: String::new(),
            install_user: read_global(&g_data, "username").unwrap_or_else(|| "Player".into()),
            edit: InstEdit::default(),
            edit_for: None,
            icons: HashMap::new(),
            icon_checked: HashSet::new(),
            mp_query: String::new(),
            mp_results: Arc::new(Mutex::new(None)),
            mp_busy: Arc::new(AtomicBool::new(false)),
            mp_detail: None,
            mp_info: Arc::new(Mutex::new(HashMap::new())),
            mp_info_requested: HashSet::new(),
            mp_loaded: false,
            cf_key: read_cf_key(&data).unwrap_or_default(),
            lang: read_lang(&data),
            create_open: false,
            cr_search: String::new(),
            cr_version: String::new(),
            cr_loader: 1,
            cr_loader_version: String::new(),
            cr_name: String::new(),
            cr_name_auto: true,
            cr_group: String::new(),
            dark: read_dark(&data),
            theme_applied: false,
            mod_version: Arc::new(AtomicUsize::new(0)),
            mod_seen: 0,
            mod_cache: Arc::new(None),
            bg_index: None,
            last_size: None,
            bg_current: None,
            data,
            cli,
            versions,
            show_snapshots: false,
            instances: Vec::new(),
            selected: None,
            installed_mods: Vec::new(),
            installed_ids: HashSet::new(),
            tab: Tab::Play,
            view: View::Instance,
            install_version: String::new(),
            install_name: String::new(),
            install_loader: 1,
            username: read_global(&g_data, "username").unwrap_or_else(|| "Player".into()),
            memory: read_global(&g_data, "memory").unwrap_or_else(|| "2G".into()),
            java: read_global(&g_data, "java").unwrap_or_else(|| "java".into()),
            offline: false,
            confirm_delete: false,
            mods_query: String::new(),
            category: 0,
            mods_view_installed: false,
            mod_results: Arc::new(Mutex::new(None)),
            mod_busy: Arc::new(AtomicBool::new(false)),
            mod_offset: 0,
            mods_loaded_for: None,
            sort_by_downloads: false,
            detail: None,
            checked: HashSet::new(),
            images: HashMap::new(),
            image_requested: HashSet::new(),
            image_queue: Arc::new(Mutex::new(Vec::new())),
            image_pending: 0,
            bodies: Arc::new(Mutex::new(HashMap::new())),
            body_requested: HashSet::new(),
            md_cache: CommonMarkCache::default(),
            account: None,
            login_active: false,
            login_status: None,
            log: Arc::new(Mutex::new(vec!["Bienvenue dans CrismiLauncher.".into()])),
            busy: Arc::new(AtomicBool::new(false)),
            was_busy: false,
            running: Arc::new(Mutex::new(HashMap::new())),
        };
        app.refresh_instances();
        app.refresh_account();
        app
    }

    fn refresh_instances(&mut self) {
        self.instances = read_instances(&self.data);
        if let Some(name) = &self.selected {
            if !self.instances.iter().any(|i| &i.name == name) {
                self.selected = None;
            }
        }
        self.refresh_mods();
    }

    /// Charge les réglages de l'instance sélectionnée dans le formulaire.
    fn load_edit(&mut self) {
        let Some(inst) = self.selected_info() else {
            self.edit_for = None;
            return;
        };
        let path = self.data.join("instances").join(&inst.name).join("instance.json");
        let v: serde_json::Value = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or(serde_json::Value::Null);
        let get = |k: &str| v[k].as_str().unwrap_or("").to_string();
        self.edit = InstEdit {
            username: get("username"),
            memory: get("memory"),
            java: get("java"),
            extra: get("extra_jvm_args"),
            notes: get("notes"),
            icon: String::new(),
        };
        self.edit_for = Some(inst.name.clone());
    }

    /// Icône de l'instance, chargée une seule fois depuis son dossier.
    fn instance_icon(&mut self, ctx: &egui::Context, inst: &InstanceInfo) -> Option<egui::TextureHandle> {
        if let Some(t) = self.icons.get(&inst.name) {
            return Some(t.clone());
        }
        if inst.icon.is_empty() || !self.icon_checked.insert(inst.name.clone()) {
            return None;
        }
        let bytes = std::fs::read(self.data.join("instances").join(&inst.name).join(&inst.icon)).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.thumbnail(64, 64).to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        let tex = ctx.load_texture(format!("icon-{}", inst.name), color, egui::TextureOptions::LINEAR);
        self.icons.insert(inst.name.clone(), tex.clone());
        Some(tex)
    }

    fn selected_info(&self) -> Option<InstanceInfo> {
        let name = self.selected.as_ref()?;
        self.instances.iter().find(|i| &i.name == name).cloned()
    }

    /// Mods installés de l'instance sélectionnée et leurs projets Modrinth.
    fn refresh_mods(&mut self) {
        self.installed_ids.clear();
        self.installed_mods.clear();
        let Some(inst) = self.selected_info() else { return };
        let dir = self.data.join("instances").join(&inst.name).join(".minecraft").join("mods");
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut names: Vec<String> = rd
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".jar") || n.ends_with(".jar.disabled"))
                .collect();
            names.sort();
            self.installed_mods = names;
        }
        if let Ok(raw) = std::fs::read(dir.join("crismi-mods.json")) {
            if let Ok(map) = serde_json::from_slice::<serde_json::Value>(&raw) {
                if let Some(obj) = map.as_object() {
                    self.installed_ids = obj.values().filter_map(|v| v.as_str().map(String::from)).collect();
                }
            }
        }
    }

    fn refresh_account(&mut self) {
        self.account = std::fs::read(self.data.join("account.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
            .and_then(|v| v["name"].as_str().map(String::from));
    }

    /// Enregistre l'identifiant Azure avancé (vide = identifiant officiel).
    fn save_client_id(&mut self) {
        let id = self.client_id.trim().to_string();
        self.client_id = id.clone();
        let content = serde_json::json!({
            "azure_client_id": id,
            "background": self.background,
            "dark": self.dark,
            "lang": self.lang.code(),
            "curseforge_key": self.cf_key.trim(),
            "username": self.username.trim(),
            "memory": self.memory.trim(),
            "java": self.java.trim(),
        })
        .to_string();
        match std::fs::create_dir_all(&self.data)
            .and_then(|_| std::fs::write(self.data.join("config.json"), content))
        {
            Ok(()) => push(&self.log, "✓ Paramètres enregistrés".into()),
            Err(e) => push(&self.log, format!("✗ enregistrement impossible : {e}")),
        }
    }

    /// Image d'icône (petite). Demandée une seule fois, reçue plus tard.
    fn texture(&mut self, url: Option<&str>) -> Option<egui::TextureHandle> {
        self.texture_max(url?, 256)
    }

    /// Image à la taille voulue : 256 px pour les icônes, 800 px pour la galerie.
    fn texture_max(&mut self, url: &str, max: u32) -> Option<egui::TextureHandle> {
        // Cache borné : au-delà, on vide tout et les images se rechargent à la demande
        if self.images.len() > 160 {
            self.images.clear();
            self.image_requested.clear();
        }
        if let Some(t) = self.images.get(url) {
            return Some(t.clone());
        }
        if self.image_requested.insert(url.to_string()) {
            self.image_pending += 1;
            fetch_image(url.to_string(), max, self.image_queue.clone());
        }
        None
    }

    fn start(&mut self, action: Action) {
        match action {
            Action::Cli(args) => {
                let kind = args.first().map(String::as_str).unwrap_or("").to_string();
                if kind == "login" {
                    self.login_active = true;
                    self.login_status = None;
                }
                self.busy.store(true, Ordering::SeqCst);
                run_job(self.cli.clone(), args, self.log.clone(), self.busy.clone());
            }
            Action::Launch(name, args) => run_launch(self.cli.clone(), args, name, self.log.clone(), self.running.clone()),
            Action::Stop(name) => stop_instance(&self.running, &name, &self.log),
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.edit_for != self.selected {
            self.load_edit();
        }
        // Diagnostic : note dans le journal chaque changement de taille de la fenêtre
        let size = ctx.screen_rect().size();
        let key = (size.x as i32, size.y as i32);
        if self.last_size != Some(key) {
            if self.last_size.is_some() {
                push(&self.log, format!("[diag] taille de la fenêtre : {}x{}", key.0, key.1));
            }
            self.last_size = Some(key);
        }
        // Thème appliqué uniquement quand il change
        if self.theme_applied != self.dark {
            ctx.set_visuals(if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() });
            self.theme_applied = self.dark;
        }
        let dark = self.dark;
        // Fond d'écran : seul le fond choisi est décodé et gardé en mémoire
        if self.bg_index != Some(self.background) {
            self.bg_index = Some(self.background);
            self.bg_current = background_bytes(self.background)
                .and_then(|b| decode_background(ctx, self.background, b));
        }
        let bg = self.bg_current.is_some();
        if let Some((tex, size)) = &self.bg_current {
            let screen = ctx.screen_rect();
            ctx.layer_painter(egui::LayerId::background()).image(
                tex.id(),
                screen,
                cover_uv(*size, screen),
                Color32::from_gray(150),
            );
        }
        let busy = self.busy.load(Ordering::SeqCst);
        if self.was_busy && !busy {
            self.refresh_instances();
            self.refresh_account();
            if self.login_active {
                self.login_active = false;
                let log = self.log.lock().unwrap().clone();
                self.login_status = Some(match &self.account {
                    Some(name) => (true, format!("Connecté en tant que {name}")),
                    None => (false, last_error(&log).unwrap_or_else(|| "Connexion interrompue".into())),
                });
            }
        }
        self.was_busy = busy;
        if busy {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        let running_now: HashMap<String, u32> = self.running.lock().unwrap().clone();
        if !running_now.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }

        if self.install_version.is_empty() {
            if let Some(first) = self.versions.lock().unwrap().first() {
                self.install_version = first.clone();
            }
        }

        // Images et fiches reçues en arrière-plan
        let ready: Vec<(String, Option<egui::ColorImage>)> =
            std::mem::take(&mut *self.image_queue.lock().unwrap());
        for (url, color) in ready {
            self.image_pending = self.image_pending.saturating_sub(1);
            if let Some(color) = color {
                let handle = ctx.load_texture(url.clone(), color, egui::TextureOptions::LINEAR);
                self.images.insert(url, handle);
            }
        }
        if self.image_pending > 0 {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        let snapshot: Vec<String> = {
            let log = self.log.lock().unwrap();
            log[log.len().saturating_sub(400)..].to_vec()
        };
        // Résultats de recherche copiés seulement quand une recherche est terminée
        let version = self.mod_version.load(Ordering::SeqCst);
        if version != self.mod_seen {
            self.mod_seen = version;
            self.mod_cache = Arc::new(self.mod_results.lock().unwrap().clone());
        }
        let mod_results = self.mod_cache.clone();

        let mut actions: Vec<Action> = Vec::new();
        let mut save_id = false;
        let mut refetch = false;
        let mut search_in: Option<(String, bool)> = None;
        let mut mp_search = false;
        if self.view == View::Modpacks && !self.mp_loaded {
            self.mp_loaded = true;
            mp_search = true;
        }

        // ---------- Barre supérieure ----------
        egui::TopBottomPanel::top("top").frame(frame_for(ctx, bg, dark, false)).show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("CrismiLauncher");
                #[cfg(feature = "dev-tools")]
                {
                    ui.colored_label(RED, "DEV : hors ligne autorisé, ne pas distribuer");
                }
                ui.separator();
                match &self.account {
                    Some(name) => {
                        ui.colored_label(tone(ui, true), format!("● {name}"));
                    }
                    None => {
                        ui.weak("○ hors ligne");
                    }
                }
                if !running_now.is_empty() {
                    ui.separator();
                    ui.colored_label(tone(ui, true), format!("{} partie(s) en cours", running_now.len()));
                }
                if busy {
                    ui.separator();
                    ui.spinner();
                    ui.label(if self.login_active { "Connexion en cours…" } else { "Tâche en cours…" });
                }
            });
            ui.add_space(4.0);
        });

        // ---------- Navigation : nouvelle instance, instances, paramètres et compte ----------
        egui::SidePanel::left("nav")
            .frame(frame_for(ctx, bg, dark, false))
            .resizable(false)
            .exact_width(240.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                let width = ui.available_width();
                if icon_button(ui, Ico::Plus, t(self.lang, "nav_new"), egui::vec2(width - 24.0, 32.0), true).clicked()
                {
                    self.create_open = true;
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.strong(t(self.lang, "nav_instances"));
                    if refresh_button(ui).on_hover_text("Actualiser").clicked() {
                        self.refresh_instances();
                    }
                });
                ui.separator();
                let list_height = (ui.available_height() - 90.0).max(120.0);
                egui::ScrollArea::vertical()
                    .id_salt("inst_list")
                    .max_height(list_height)
                    .show(ui, |ui| {
                        let mut last_group = String::new();
                        for inst in self.instances.clone() {
                            if inst.group != last_group {
                                if !inst.group.is_empty() {
                                    ui.add_space(4.0);
                                    ui.weak(inst.group.clone());
                                }
                                last_group = inst.group.clone();
                            }
                            let icon = self.instance_icon(ctx, &inst);
                            let selected = self.view == View::Instance
                                && self.selected.as_deref() == Some(inst.name.as_str());
                            let running = running_now.contains_key(&inst.name);
                            let dot = if running { "● " } else { "" };
                            let label = format!("{dot}{}\n{} · {}", inst.name, inst.version, inst.loader_label());
                            let text = if running { RichText::new(label).color(tone(ui, true)) } else { RichText::new(label) };
                            if list_item(ui, &inst.loader, icon.as_ref(), selected, text).clicked() {
                                self.selected = Some(inst.name.clone());
                                self.view = View::Instance;
                                self.tab = Tab::Play;
                                self.confirm_delete = false;
                                self.refresh_mods();
                            }
                        }
                    });
                if self.instances.is_empty() {
                    ui.add_space(8.0);
                    ui.weak("Aucune instance pour le moment.");
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(6.0);
                    if icon_select(ui, Ico::Gear, t(self.lang, "nav_settings"), self.view == View::Settings).clicked() {
                        self.view = View::Settings;
                    }
                    if icon_select(ui, Ico::User, t(self.lang, "nav_account"), self.view == View::Account).clicked() {
                        self.view = View::Account;
                    }
                    ui.weak(t(self.lang, "sec_account"));
                    ui.separator();
                    if icon_select(ui, Ico::Folder, t(self.lang, "nav_modpacks"), self.view == View::Modpacks).clicked() {
                        self.view = View::Modpacks;
                    }
                    ui.weak(t(self.lang, "sec_discover"));
                });
            });

        let selected_info = self.selected_info();
        if self.view == View::Instance && self.tab == Tab::Mods {
            if let Some(inst) = selected_info.clone() {
                egui::SidePanel::right("mod_detail")
                    .frame(frame_for(ctx, bg, dark, false))
                    .show_separator_line(true)
                    .resizable(false)
                    .exact_width(400.0)
                    .show(ctx, |ui| {
                        self.mod_detail_view(ui, busy, &mut actions, &inst);
                    });
                // Barre d'actions fixe en bas
                egui::TopBottomPanel::bottom("mods_bar").frame(frame_for(ctx, bg, dark, false)).show(ctx, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.weak(format!("{} mod(s) sélectionné(s)", self.checked.len()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(t(self.lang, "btn_cancel")).clicked() {
                                self.checked.clear();
                                self.detail = None;
                            }
                            let can_confirm = !busy && !self.checked.is_empty();
                            if ui
                                .add_enabled(can_confirm, egui::Button::new("Vérifier et confirmer"))
                                .clicked()
                            {
                                let mut args = vec!["mods".into(), "add".into(), inst.name.clone()];
                                args.extend(self.checked.iter().cloned());
                                actions.push(Action::Cli(args));
                                self.checked.clear();
                            }
                        });
                    });
                    ui.add_space(4.0);
                });
            }
        }

        // ---------- Détail d'un modpack ----------
        if self.view == View::Modpacks && self.mp_detail.is_some() {
            egui::SidePanel::right("mp_detail")
                .frame(frame_for(ctx, bg, dark, false))
                .resizable(false)
                .exact_width(400.0)
                .show(ctx, |ui| {
                    self.modpack_detail_view(ui, busy, &mut actions);
                });
        }

        // ---------- Fenêtre de création d'instance ----------
        self.create_dialog(ctx, busy, &mut actions);

        // ---------- Journal ----------
        egui::TopBottomPanel::bottom("log")
            .frame(frame_for(ctx, bg, dark, false))
            .resizable(false)
            .exact_height(150.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Journal");
                    if ui.button("Effacer").clicked() {
                        self.log.lock().unwrap().clear();
                    }
                });
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in &snapshot {
                            ui.label(RichText::new(line).monospace().color(log_color(ui, line)));
                        }
                    });
            });

        // ---------- Contenu principal ----------
        egui::CentralPanel::default().frame(frame_for(ctx, bg, dark, true)).show(ctx, |ui| {
            ui.add_space(4.0);
            match self.view {
                View::Instance => match selected_info.clone() {
                    None => {
                        ui.add_space(40.0);
                        ui.heading(t(self.lang, "no_instance"));
                        ui.label("Choisis une instance à gauche, ou crée-en une avec « Nouvelle instance ».");
                    }
                    Some(inst) => {
                        ui.heading(&inst.name);
                        ui.weak(format!("Minecraft {} · {}", inst.version, inst.loader_label()));
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.tab, Tab::Play, RichText::new(t(self.lang, "tab_play")).size(15.0));
                            ui.selectable_value(&mut self.tab, Tab::Mods, RichText::new(t(self.lang, "tab_mods")).size(15.0));
                            ui.selectable_value(&mut self.tab, Tab::Config, RichText::new(t(self.lang, "tab_config")).size(15.0));
                        });
                        ui.separator();
                        ui.add_space(6.0);
                        let is_running = running_now.contains_key(&inst.name);
                        match self.tab {
                            Tab::Play => {
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    self.play_view(ui, busy, is_running, &mut actions, &inst);
                                });
                            }
                            Tab::Mods => {
                                if inst.accepts_mods() {
                                    self.mods_list_view(ui, busy, &mod_results, &mut actions, &mut search_in, &inst);
                                } else {
                                    ui.label("Cette instance n'a pas de loader de mods (Vanilla).");
                                    ui.weak("Crée une instance Fabric, Quilt, Forge ou NeoForge pour ajouter des mods.");
                                }
                            }
                            Tab::Config => {
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    self.config_view(ui, busy, is_running, &mut actions, &inst);
                                });
                            }
                        }
                    }
                },
                View::NewInstance => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.install_view(ui, busy, &mut actions, &mut refetch);
                    });
                }
                View::Account => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.account_view(ui, busy, &mut actions, &mut save_id, &snapshot);
                    });
                }
                View::Modpacks => {
                    let results = self.mp_results.lock().unwrap().clone();
                    self.modpacks_view(ui, busy, &results, &mut actions, &mut mp_search);
                }
                View::Settings => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.settings_view(ui, &mut save_id);
                    });
                }
            }
        });

        if save_id {
            self.save_client_id();
        }
        if refetch {
            fetch_versions(self.cli.clone(), self.versions.clone(), self.show_snapshots);
        }
        if let Some((instance, append)) = search_in {
            if append {
                self.mod_offset += PAGE;
            } else {
                self.mod_offset = 0;
                *self.mod_results.lock().unwrap() = None;
            }
            self.mod_busy.store(true, Ordering::SeqCst);
            search_mods(
                self.cli.clone(),
                instance,
                self.mods_query.trim().to_string(),
                self.mod_offset,
                append,
                CATEGORIES[self.category].1.map(String::from),
                SOURCES[self.source],
                self.mod_results.clone(),
                self.mod_busy.clone(),
                self.mod_version.clone(),
            );
        }
        if mp_search {
            self.mp_busy.store(true, Ordering::SeqCst);
            search_modpacks(
                self.cli.clone(),
                self.mp_query.trim().to_string(),
                self.mp_results.clone(),
                self.mp_busy.clone(),
            );
        }
        for action in actions {
            self.start(action);
        }
    }
}

impl App {
    /// Onglet Jouer d'une instance : état, lancement et arrêt.
    fn play_view(&mut self, ui: &mut egui::Ui, busy: bool, is_running: bool, actions: &mut Vec<Action>, inst: &InstanceInfo) {
        if is_running {
            ui.colored_label(tone(ui, true), "● En cours d'exécution");
        } else {
            ui.weak("○ Arrêtée");
        }
        let mode = if self.offline {
            "hors ligne"
        } else if self.account.is_some() {
            "compte Microsoft"
        } else {
            "hors ligne (aucun compte connecté)"
        };
        ui.weak(format!("Mode de lancement : {mode}  ·  modifiable dans Paramètres"));
        ui.add_space(16.0);

        if is_running {
            if icon_button(ui, Ico::Stop, t(self.lang, "btn_stop"), egui::vec2(200.0, 42.0), true).clicked() {
                actions.push(Action::Stop(inst.name.clone()));
            }
        } else if icon_button(ui, Ico::Play, t(self.lang, "btn_play"), egui::vec2(200.0, 42.0), true).clicked() {
            #[allow(unused_mut)]
            let mut args = vec!["launch".into(), inst.name.clone()];
            #[cfg(feature = "dev-tools")]
            if self.offline {
                args.push("--offline".into());
            }
            actions.push(Action::Launch(inst.name.clone(), args));
        }
        let _ = busy;
    }

    /// Onglet Réglages d'une instance : emplacement et suppression.
    fn config_view(&mut self, ui: &mut egui::Ui, busy: bool, is_running: bool, actions: &mut Vec<Action>, inst: &InstanceInfo) {
        ui.strong("Réglages de l'instance");
        icon_label(ui, Ico::Info, "Un champ vide utilise le réglage global. Les réglages sont appliqués au prochain lancement.");
        ui.add_space(6.0);
        egui::Grid::new("inst_edit").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            #[cfg(feature = "dev-tools")]
            icon_label(ui, Ico::Edit, "Pseudo");
#[cfg(feature = "dev-tools")]
            ui.text_edit_singleline(&mut self.edit.username);
#[cfg(feature = "dev-tools")]
            ui.end_row();
            ui.label("Mémoire (ex. 4G)");
            ui.text_edit_singleline(&mut self.edit.memory);
            ui.end_row();
            ui.label("Java");
            ui.text_edit_singleline(&mut self.edit.java);
            ui.end_row();
            ui.label("Arguments JVM en plus");
            ui.text_edit_singleline(&mut self.edit.extra);
            ui.end_row();
            icon_label(ui, Ico::Image, "Icône (chemin d'image)");
            ui.text_edit_singleline(&mut self.edit.icon);
            ui.end_row();
        });
        ui.label("Notes");
        ui.add(egui::TextEdit::multiline(&mut self.edit.notes).desired_rows(3).desired_width(480.0));
        ui.add_space(6.0);
        if icon_button(ui, Ico::Check, "Enregistrer les réglages", egui::Vec2::ZERO, !busy).clicked() {
            let mut args: Vec<String> = vec![
                "instances".into(),
                "set".into(),
                inst.name.clone(),
                "--username".into(),
                self.edit.username.clone(),
                "--memory".into(),
                self.edit.memory.clone(),
                "--java".into(),
                self.edit.java.clone(),
                "--jvm-args".into(),
                self.edit.extra.clone(),
                "--notes".into(),
                self.edit.notes.clone(),
            ];
            if !self.edit.icon.trim().is_empty() {
                args.push("--icon".into());
                args.push(self.edit.icon.trim().into());
            }
            actions.push(Action::Cli(args));
            self.icons.remove(&inst.name);
            self.icon_checked.remove(&inst.name);
            self.edit.icon.clear();
        }
        ui.add_space(16.0);
        ui.separator();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 16.0), egui::Sense::hover());
            let col = ui.visuals().text_color();
            draw_icon(ui.painter(), Ico::Folder, r.center(), 14.0, col);
            ui.strong("Emplacement");
        });
        ui.weak(self.data.join("instances").join(&inst.name).display().to_string());
        ui.add_space(20.0);
        ui.separator();
        ui.strong("Zone dangereuse");
        if !self.confirm_delete {
            if ui
                .add_enabled(!busy && !is_running, egui::Button::new("Supprimer l'instance…"))
                .on_disabled_hover_text("Arrête la partie avant de supprimer l'instance")
                .clicked()
            {
                self.confirm_delete = true;
            }
        } else {
            ui.colored_label(
                tone(ui, false),
                format!("Supprimer « {} » avec tous ses mods et sauvegardes ? Le cache partagé est conservé.", inst.name),
            );
            ui.horizontal(|ui| {
                if ui.button(t(self.lang, "btn_cancel")).clicked() {
                    self.confirm_delete = false;
                }
                if ui
                    .add(egui::Button::new(RichText::new("Confirmer la suppression").color(tone(ui, false))))
                    .clicked()
                {
                    actions.push(Action::Cli(vec![
                        "instances".into(),
                        "remove".into(),
                        inst.name.clone(),
                        "--yes".into(),
                    ]));
                    self.confirm_delete = false;
                    self.selected = None;
                    self.view = View::Instance;
                }
            });
        }
    }

    /// Paramètres généraux : lancement, données, identifiant Azure avancé.
    fn settings_view(&mut self, ui: &mut egui::Ui, save_id: &mut bool) {
        ui.heading(t(self.lang, "nav_settings"));
        ui.add_space(10.0);

        ui.strong(t(self.lang, "section_launch"));
        ui.weak("Appliqués à chaque partie lancée depuis CrismiLauncher.");
        ui.add_space(4.0);
        egui::Grid::new("launch_settings").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
            #[cfg(feature = "dev-tools")]
            ui.label("Pseudo (hors ligne)");
#[cfg(feature = "dev-tools")]
            ui.text_edit_singleline(&mut self.username);
#[cfg(feature = "dev-tools")]
            ui.end_row();
            ui.label("Mémoire");
            ui.text_edit_singleline(&mut self.memory);
            ui.end_row();
            ui.label("Java");
            ui.text_edit_singleline(&mut self.java);
            ui.end_row();
        });
        #[cfg(feature = "dev-tools")]
        ui.checkbox(&mut self.offline, "[dev] Jouer hors ligne (sans compte Microsoft)");

        ui.add_space(18.0);
        ui.strong(t(self.lang, "section_language"));
        egui::ComboBox::from_id_salt("lang")
            .selected_text(self.lang.name())
            .show_ui(ui, |ui| {
                for l in Lang::ALL {
                    if ui.selectable_value(&mut self.lang, l, l.name()).changed() {
                        *save_id = true;
                    }
                }
            });
        ui.add_space(18.0);
        ui.strong(t(self.lang, "section_theme"));
        ui.horizontal(|ui| {
            if ui.selectable_label(self.dark, t(self.lang, "theme_dark")).clicked() && !self.dark {
                self.dark = true;
                *save_id = true;
            }
            if ui.selectable_label(!self.dark, t(self.lang, "theme_light")).clicked() && self.dark {
                self.dark = false;
                *save_id = true;
            }
        });

        ui.add_space(18.0);
        ui.strong(t(self.lang, "section_bg"));
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("background")
                .selected_text(BG_NAMES[self.background])
                .show_ui(ui, |ui| {
                    for (i, name) in BG_NAMES.iter().enumerate() {
                        if ui.selectable_value(&mut self.background, i, *name).changed() {
                            *save_id = true;
                        }
                    }
                });
            ui.weak("Le fond est appliqué à tout le launcher.");
        });

        ui.add_space(18.0);
        ui.strong("CurseForge");
        ui.weak("Clé d'API gratuite à demander sur console.curseforge.com.");
        ui.horizontal(|ui| {
            ui.label("Clé :");
            ui.add(egui::TextEdit::singleline(&mut self.cf_key).password(true).desired_width(340.0));
            if icon_button(ui, Ico::Check, t(self.lang, "btn_save"), egui::Vec2::ZERO, true).clicked() {
                *save_id = true;
            }
        });

        ui.add_space(18.0);
        ui.strong(t(self.lang, "section_data"));
        ui.weak(format!("Dossier : {}", self.data.display()));

        ui.add_space(18.0);
        #[cfg(feature = "dev-tools")]
        ui.collapsing("Avancé : identifiant Azure personnalisé", |ui| {
            ui.horizontal(|ui| {
                ui.label("Identifiant :");
                ui.add(
                    egui::TextEdit::singleline(&mut self.client_id)
                        .desired_width(340.0)
                        .hint_text("vide = identifiant officiel"),
                );
                if icon_button(ui, Ico::Check, t(self.lang, "btn_save"), egui::Vec2::ZERO, true).clicked() {
                    *save_id = true;
                }
            });
            ui.weak("Réservé aux développeurs qui compilent leur propre version.");
        });
    }

    /// Onglet Installer : version, loader et nom de la nouvelle instance.
    fn install_view(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>, refetch: &mut bool) {
        ui.heading(t(self.lang, "nav_new"));
        ui.add_space(6.0);
        egui::Grid::new("install_opts").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            ui.label("Version de Minecraft");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("version")
                    .selected_text(self.install_version.as_str())
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for v in self.versions.lock().unwrap().iter() {
                            ui.selectable_value(&mut self.install_version, v.clone(), v);
                        }
                    });
                if ui.checkbox(&mut self.show_snapshots, "Snapshots").changed() {
                    *refetch = true;
                }
            });
            ui.end_row();

            ui.label("Loader");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("loader")
                    .selected_text(LOADERS[self.install_loader])
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for (i, l) in LOADERS.iter().enumerate() {
                            ui.selectable_value(&mut self.install_loader, i, *l);
                        }
                    });
                ui.weak(match self.install_loader {
                    0 => "Minecraft sans mods",
                    1 => "Mods Fabric (le plus répandu)",
                    2 => "Mods Quilt, compatibles avec la plupart des mods Fabric",
                    3 => "Mods Forge (installeur officiel, plusieurs minutes)",
                    _ => "Mods NeoForge (installeur officiel, plusieurs minutes)",
                });
            });
            ui.end_row();

            ui.label("Nom de l'instance");
            ui.text_edit_singleline(&mut self.install_name);
            ui.end_row();

            #[cfg(feature = "dev-tools")]
            ui.label("Pseudo");
#[cfg(feature = "dev-tools")]
            ui.text_edit_singleline(&mut self.install_user);
#[cfg(feature = "dev-tools")]
            ui.end_row();
        });
        ui.add_space(12.0);
        if ui.add_enabled(!busy, egui::Button::new(RichText::new("Créer l'instance").size(16.0))).clicked() {
            let name = if self.install_name.trim().is_empty() {
                self.install_version.clone()
            } else {
                self.install_name.trim().to_string()
            };
            let version = self.install_version.split_whitespace().next().unwrap_or_default().to_string();
            let args: Vec<String> = vec![
                "install".into(),
                version,
                "--name".into(),
                name,
                "--loader".into(),
                LOADERS[self.install_loader].into(),
                "--username".into(),
                self.install_user.clone(),
            ];
            actions.push(Action::Cli(args));
        }
        ui.add_space(8.0);
        ui.weak("La première installation de Forge ou NeoForge télécharge beaucoup de fichiers.");
    }

    /// Compte Microsoft : connexion et déconnexion.
    fn account_view(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>, save_id: &mut bool, snapshot: &[String]) {
        ui.heading(t(self.lang, "nav_account"));
        ui.add_space(8.0);
        match self.account.clone() {
            Some(name) => {
                ui.colored_label(tone(ui, true), format!("● Connecté : {name}"));
                ui.add_space(6.0);
                if ui.add_enabled(!busy, egui::Button::new(t(self.lang, "btn_logout"))).clicked() {
                    actions.push(Action::Cli(vec!["logout".into()]));
                }
            }
            None => {
                ui.label("○ Non connecté : les parties se lancent en hors ligne.");
                ui.add_space(6.0);
                let button = ui
                    .add_enabled(!busy, egui::Button::new(t(self.lang, "btn_login")))
                    .on_disabled_hover_text("Une tâche est déjà en cours");
                if button.clicked() {
                    *save_id = true;
                    actions.push(Action::Cli(vec!["login".into()]));
                }
            }
        }

        if self.login_active {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Ouvre la page ci-dessous et saisis le code.");
            });
            if let Some((url, code)) = login_prompt(snapshot) {
                ui.horizontal(|ui| {
                    ui.label("Page :");
                    ui.hyperlink_to(url.clone(), url.clone());
                });
                ui.horizontal(|ui| {
                    ui.label("Code :");
                    ui.label(RichText::new(&code).monospace().size(22.0).strong());
                    if icon_button(ui, Ico::Copy, "Copier", egui::Vec2::ZERO, true).clicked() {
                        ui.ctx().copy_text(code.clone());
                    }
                });
            }
        }
        if let Some((ok, msg)) = &self.login_status {
            ui.add_space(8.0);
            ui.colored_label(if *ok { tone(ui, true) } else { tone(ui, false) }, msg.clone());
        }
    }

    /// Gestionnaire de mods : parcourir par catégorie (cartes) ou gérer les mods installés.
    fn mods_list_view(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        results: &SearchResult,
        actions: &mut Vec<Action>,
        search_in: &mut Option<(String, bool)>,
        inst: &InstanceInfo,
    ) {
        if self.mods_loaded_for.as_deref() != Some(inst.name.as_str()) {
            self.mods_loaded_for = Some(inst.name.clone());
            *search_in = Some((inst.name.clone(), false));
        }

        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.mods_view_installed, false, RichText::new("Parcourir").size(15.0));
            let count = self.installed_mods.len();
            ui.selectable_value(&mut self.mods_view_installed, true, RichText::new(format!("Installés ({count})")).size(15.0));
        });
        ui.separator();

        if self.mods_view_installed {
            self.installed_mods_view(ui, busy, actions, inst);
            return;
        }

        ui.horizontal(|ui| {
            for (i, label) in SOURCE_LABELS.iter().enumerate() {
                if ui.selectable_label(self.source == i, *label).clicked() && self.source != i {
                    self.source = i;
                    *search_in = Some((inst.name.clone(), false));
                }
            }
            if self.source == 1 && self.cf_key.trim().is_empty() {
                ui.colored_label(tone(ui, false), "Clé CurseForge manquante : voir Paramètres");
            }
            if self.source == 1 {
                ui.separator();
                ui.label("Installer par ID :");
                ui.add(egui::TextEdit::singleline(&mut self.cf_id).desired_width(90.0).hint_text("ex. 238222"));
                let id_ok = !self.cf_id.trim().is_empty() && self.cf_id.trim().chars().all(|c| c.is_ascii_digit());
                if icon_button(ui, Ico::Download, t(self.lang, "btn_install"), egui::Vec2::ZERO, !busy && id_ok).clicked() {
                    actions.push(Action::Cli(vec![
                        "mods".into(),
                        "add".into(),
                        inst.name.clone(),
                        format!("cf:{}", self.cf_id.trim()),
                    ]));
                    self.cf_id.clear();
                }
            }
        });
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.mods_query)
                    .desired_width(380.0)
                    .hint_text("Rechercher un mod…"),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if icon_button(ui, Ico::Search, t(self.lang, "btn_search"), egui::Vec2::ZERO, true).clicked() || enter {
                *search_in = Some((inst.name.clone(), false));
            }
            ui.separator();
            egui::ComboBox::from_id_salt("sort")
                .selected_text(if self.sort_by_downloads { "Plus téléchargés" } else { "Pertinence" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.sort_by_downloads, false, "Pertinence");
                    ui.selectable_value(&mut self.sort_by_downloads, true, "Plus téléchargés");
                });
        });
        ui.horizontal_wrapped(|ui| {
            for (i, (label, _)) in CATEGORIES.iter().enumerate() {
                if ui.selectable_label(self.category == i, *label).clicked() && self.category != i {
                    self.category = i;
                    *search_in = Some((inst.name.clone(), false));
                }
            }
        });
        ui.add_space(6.0);

        let loading = self.mod_busy.load(Ordering::SeqCst);
        if loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Chargement…");
            });
        }
        if let Some(Err(e)) = results {
            ui.colored_label(tone(ui, false), e.clone());
        }

        let mut hits: Vec<&ModHit> = match results {
            Some(Ok(h)) => h.iter().collect(),
            _ => Vec::new(),
        };
        if self.sort_by_downloads {
            hits.sort_by(|a, b| b.downloads.cmp(&a.downloads));
        }
        if hits.is_empty() && !loading {
            ui.weak(if results.is_none() { "Aucun résultat pour le moment." } else { "Aucun résultat." });
        }

        egui::ScrollArea::vertical()
            .id_salt("mods_cards")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Nombre de colonnes calculé d'après la largeur réelle : les rangées se forment
                // et la liste peut défiler verticalement
                let columns = ((ui.available_width() / 292.0).floor() as usize).max(1);
                for row in hits.chunks(columns) {
                    ui.horizontal_top(|ui| {
                        for hit in row {
                            self.mod_card(ui, busy, actions, inst, hit);
                        }
                    });
                }
                if !hits.is_empty() && !loading {
                    ui.add_space(8.0);
                    if ui.button("Charger plus de mods").clicked() {
                        *search_in = Some((inst.name.clone(), true));
                    }
                }
            });
    }

    /// Une carte de mod : icône, titre, auteur, téléchargements, actions.
    fn mod_card(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>, inst: &InstanceInfo, hit: &ModHit) {
        let installed = self.installed_ids.contains(&hit.project_id);
        let tex = self.texture(hit.icon_url.as_deref());
        egui::Frame::group(ui.style()).show(ui, |ui| {
            // Colonne explicite : le contenu de la carte ne suit pas la disposition horizontale de la grille
            ui.vertical(|ui| {
            ui.set_width(270.0);
            ui.horizontal_top(|ui| {
                picture(ui, tex.as_ref(), &hit.title, 56.0);
                ui.vertical(|ui| {
                    if ui.link(RichText::new(truncate(&hit.title, 26)).strong()).clicked() {
                        self.detail = Some(hit.clone());
                    }
                    ui.weak(format!("par {}", truncate(&hit.author, 22)));
                    ui.weak(format!("{} téléchargements", fmt_count(hit.downloads)));
                });
            });
            ui.label(truncate(&hit.description, 120));
            ui.horizontal(|ui| {
                if installed {
                    ui.colored_label(tone(ui, true), "✓ Installé");
                } else {
                    if icon_button(ui, Ico::Download, t(self.lang, "btn_install"), egui::Vec2::ZERO, !busy).clicked() {
                        actions.push(Action::Cli(vec![
                            "mods".into(),
                            "add".into(),
                            inst.name.clone(),
                            hit.project_id.clone(),
                        ]));
                    }
                    let on = self.checked.contains(&hit.project_id);
                    if ui.selectable_label(on, if on { "✓ Panier" } else { "+ Panier" }).clicked() {
                        if on {
                            self.checked.remove(&hit.project_id);
                        } else {
                            self.checked.insert(hit.project_id.clone());
                        }
                    }
                }
                if ui.small_button("Détails").clicked() {
                    self.detail = Some(hit.clone());
                }
            });
            });
        });
        ui.add_space(6.0);
    }

    /// Mods installés : activer / désactiver, supprimer.
    fn installed_mods_view(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>, inst: &InstanceInfo) {
        if self.installed_mods.is_empty() {
            ui.add_space(8.0);
            ui.weak("Aucun mod dans cette instance. Parcours la liste pour en ajouter.");
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("installed")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for file in self.installed_mods.clone() {
                    let enabled = !file.ends_with(".disabled");
                    ui.horizontal(|ui| {
                        let mut on = enabled;
                        if ui.add_enabled(!busy, egui::Checkbox::without_text(&mut on)).changed() {
                            let verb = if on { "enable" } else { "disable" };
                            actions.push(Action::Cli(vec![
                                "mods".into(),
                                verb.into(),
                                inst.name.clone(),
                                file.clone(),
                            ]));
                        }
                        let text = RichText::new(file.clone());
                        ui.label(if enabled { text } else { text.weak() });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, Ico::Trash, t(self.lang, "btn_delete"), egui::Vec2::ZERO, !busy).clicked() {
                                actions.push(Action::Cli(vec![
                                    "mods".into(),
                                    "remove".into(),
                                    inst.name.clone(),
                                    file.clone(),
                                ]));
                            }
                            if !enabled {
                                ui.weak("désactivé");
                            }
                        });
                    });
                    ui.separator();
                }
            });
    }

    /// Panneau droit : fiche complète du mod sélectionné.
    fn mod_detail_view(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>, inst: &InstanceInfo) {
        let Some(hit) = self.detail.clone() else {
            ui.add_space(20.0);
            ui.weak("Sélectionne un mod pour voir sa fiche.");
            return;
        };
        let installed = self.installed_ids.contains(&hit.project_id);
        let tex = self.texture(hit.icon_url.as_deref());
        let pid = hit.project_id.clone();
        if self.body_requested.insert(pid.clone()) {
            fetch_body(self.cli.clone(), pid.clone(), self.bodies.clone());
        }
        let body = self.bodies.lock().unwrap().get(&pid).cloned();

        ui.horizontal(|ui| {
            picture(ui, tex.as_ref(), &hit.title, 72.0);
            ui.vertical(|ui| {
                ui.heading(hit.title.clone());
                ui.weak(format!("par {}", hit.author));
                if !hit.slug.is_empty() {
                    ui.hyperlink_to("Voir sur Modrinth", format!("https://modrinth.com/mod/{}", hit.slug));
                }
            });
        });
        ui.weak(format!("{} téléchargements", fmt_count(hit.downloads)));
        if !hit.categories.is_empty() {
            ui.weak(hit.categories.join(" · "));
        }
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            if installed {
                ui.colored_label(tone(ui, true), "Déjà installé dans cette instance");
            } else {
                if ui.add_enabled(!busy, egui::Button::new("Télécharger")).clicked() {
                    actions.push(Action::Cli(vec!["mods".into(), "add".into(), inst.name.clone(), pid.clone()]));
                }
                let on = self.checked.contains(&pid);
                let label = if on { "Retirer de la sélection" } else { "Ajouter à la sélection" };
                if ui.button(label).clicked() {
                    if on {
                        self.checked.remove(&pid);
                    } else {
                        self.checked.insert(pid.clone());
                    }
                }
            }
        });
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("detail_desc")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for url in hit.gallery.iter().take(8) {
                    match self.texture_max(url, 512) {
                        Some(t) => {
                            ui.add(egui::Image::new(&t).max_width(ui.available_width()).rounding(6.0));
                        }
                        None => {
                            ui.weak("Chargement de l'image…");
                        }
                    }
                    ui.add_space(8.0);
                }
                match &body {
                    Some(md) if !md.trim().is_empty() => {
                        CommonMarkViewer::new().show(ui, &mut self.md_cache, md);
                    }
                    _ => {
                        ui.label(hit.description.clone());
                        if body.is_none() {
                            ui.add_space(4.0);
                            ui.weak("Chargement de la description complète…");
                        }
                    }
                }
            });
    }
}

/// Image de mod si elle est chargée, sinon une pastille avec la première lettre.
fn picture(ui: &mut egui::Ui, tex: Option<&egui::TextureHandle>, title: &str, size: f32) {
    match tex {
        Some(t) => {
            ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(size, size)).rounding(6.0));
        }
        None => icon(ui, title, size),
    }
}

fn icon(ui: &mut egui::Ui, title: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let hash = title.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let color = Color32::from_rgb((hash >> 16) as u8 | 0x40, (hash >> 8) as u8 | 0x40, hash as u8 | 0x40);
    ui.painter().rect_filled(rect, 6.0, color);
    let letter = title.chars().next().unwrap_or('?').to_uppercase().to_string();
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        letter,
        egui::FontId::proportional(size * 0.4),
        Color32::WHITE,
    );
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max).collect();
        format!("{cut}…")
    }
}

fn fmt_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1} M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1} k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Lit les instances et leur version depuis instance.json.
fn read_instances(data: &Path) -> Vec<InstanceInfo> {
    let mut out: Vec<InstanceInfo> = std::fs::read_dir(data.join("instances"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let raw = std::fs::read(e.path().join("instance.json")).ok()?;
                    let v: serde_json::Value = serde_json::from_slice(&raw).ok()?;
                    Some(InstanceInfo {
                        icon: v["icon"].as_str().unwrap_or("").to_string(),
                        group: v["group"].as_str().unwrap_or("").to_string(),
                        name,
                        version: v["minecraft_version"].as_str().unwrap_or("?").to_string(),
                        loader: v["loader"].as_str().filter(|s| !s.is_empty()).unwrap_or("vanilla").to_string(),
                        loader_version: v["loader_version"].as_str().unwrap_or("").to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| (a.group.as_str(), a.name.as_str()).cmp(&(b.group.as_str(), b.name.as_str())));
    out
}

fn read_global(data: &Path, key: &str) -> Option<String> {
    std::fs::read(data.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .and_then(|v| v[key].as_str().map(String::from))
        .filter(|s| !s.trim().is_empty())
}

fn read_cf_key(data: &Path) -> Option<String> {
    std::fs::read(data.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .and_then(|v| v["curseforge_key"].as_str().map(String::from))
}

fn read_dark(data: &Path) -> bool {
    std::fs::read(data.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .and_then(|v| v["dark"].as_bool())
        .unwrap_or(true)
}

fn read_background(data: &Path) -> Option<usize> {
    std::fs::read(data.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .and_then(|v| v["background"].as_u64().map(|n| n as usize))
        .filter(|n| *n < BG_NAMES.len())
}

fn read_client_id(data: &Path) -> Option<String> {
    std::fs::read(data.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .and_then(|v| v["azure_client_id"].as_str().map(String::from))
}

fn login_prompt(log: &[String]) -> Option<(String, String)> {
    log.iter().rev().find_map(|l| {
        let rest = l.strip_prefix("Ouvre ")?;
        let (url, code) = rest.split_once(" et entre le code : ")?;
        Some((url.trim().to_string(), code.trim().to_string()))
    })
}

fn last_error(log: &[String]) -> Option<String> {
    log.iter()
        .rev()
        .find(|l| l.starts_with("Error:") || l.contains('✗'))
        .map(|l| l.trim_start_matches("Error: ").to_string())
}

fn fetch_versions(cli: PathBuf, store: Shared<Vec<String>>, all: bool) {
    thread::spawn(move || {
        let mut args = vec!["list"];
        if all {
            args.push("--all");
        }
        if let Ok(out) = Command::new(&cli).args(&args).output() {
            let list: Vec<String> = String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|l| l.split_whitespace().next().map(String::from))
                .collect();
            *store.lock().unwrap() = list;
        }
    });
}

/// Recherche de mods via le CLI (JSON). `append` ajoute la page suivante à la liste.
fn search_mods(
    cli: PathBuf,
    instance: String,
    query: String,
    offset: u32,
    append: bool,
    category: Option<String>,
    source: &'static str,
    store: Shared<SearchResult>,
    busy: Arc<AtomicBool>,
    version: Arc<AtomicUsize>,
) {
    thread::spawn(move || {
        let mut args: Vec<String> = vec![
            "mods".into(),
            "search".into(),
            instance,
            query,
            "--json".into(),
            "--offset".into(),
            offset.to_string(),
        ];
        args.push("--source".into());
        args.push(source.into());
        if let Some(c) = category {
            args.push("--category".into());
            args.push(c);
        }
        let out = Command::new(&cli).args(&args).output();
        let result = match out {
            Ok(o) if o.status.success() => {
                serde_json::from_slice::<Vec<ModHit>>(&o.stdout).map_err(|e| format!("réponse illisible : {e}"))
            }
            Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
            Err(e) => Err(format!("impossible de lancer le CLI : {e}")),
        };
        let mut guard = store.lock().unwrap();
        let next: SearchResult = match result {
            Ok(mut hits) if append => match guard.take() {
                Some(Ok(mut existing)) => {
                    existing.append(&mut hits);
                    Some(Ok(existing))
                }
                _ => Some(Ok(hits)),
            },
            other => Some(other),
        };
        *guard = next;
        drop(guard);
        version.fetch_add(1, Ordering::SeqCst);
        busy.store(false, Ordering::SeqCst);
    });
}

/// Télécharge une image, la réduit et la transmet à l'interface (None en cas d'échec).
fn fetch_image(url: String, max: u32, queue: Shared<Vec<(String, Option<egui::ColorImage>)>>) {
    thread::spawn(move || {
        let decoded = (|| -> Option<egui::ColorImage> {
            let bytes = reqwest::blocking::get(&url).ok()?.bytes().ok()?;
            let img = image::load_from_memory(&bytes).ok()?.thumbnail(max, max).to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
        })();
        queue.lock().unwrap().push((url, decoded));
    });
}

/// Demande la description complète d'un mod au CLI.
fn fetch_body(cli: PathBuf, project: String, store: Shared<HashMap<String, String>>) {
    thread::spawn(move || {
        let body = Command::new(&cli)
            .args(["mods", "info", project.as_str()])
            .output()
            .ok()
            .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
            .and_then(|v| v["body"].as_str().map(String::from))
            .unwrap_or_default();
        store.lock().unwrap().insert(project, body);
    });
}

/// Tâche du CLI (installation, mods, comptes, suppression) avec sortie dans le journal.
fn run_job(cli: PathBuf, args: Vec<String>, log: Log, busy: Arc<AtomicBool>) {
    thread::spawn(move || {
        push(&log, format!("$ crismilauncher {}", args.join(" ")));
        match Command::new(&cli).args(&args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
            Ok(mut child) => {
                let out = child.stdout.take().expect("stdout piped");
                let err = child.stderr.take().expect("stderr piped");
                let (l1, l2) = (log.clone(), log.clone());
                let h1 = thread::spawn(move || read_lines(out, l1));
                let h2 = thread::spawn(move || read_lines(err, l2));
                let status = child.wait();
                let _ = h1.join();
                let _ = h2.join();
                push(
                    &log,
                    match status {
                        Ok(s) if s.success() => "✓ terminé".to_string(),
                        Ok(s) => format!("✗ échec ({s})"),
                        Err(e) => format!("✗ {e}"),
                    },
                );
            }
            Err(e) => push(&log, format!("✗ impossible de lancer le CLI : {e}")),
        }
        busy.store(false, Ordering::SeqCst);
    });
}

/// Lancement du jeu. Le CLI est placé dans son propre groupe de processus : l'arrêt
/// envoie le signal au groupe, donc aussi à Java.
fn run_launch(cli: PathBuf, args: Vec<String>, name: String, log: Log, running: Running) {
    thread::spawn(move || {
        push(&log, format!("$ crismilauncher {}", args.join(" ")));
        let mut cmd = Command::new(&cli);
        cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Sous Unix, le CLI a son propre groupe : l'arrêt atteint aussi Java
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let spawned = cmd.spawn();
        match spawned {
            Ok(mut child) => {
                running.lock().unwrap().insert(name.clone(), child.id());
                let out = child.stdout.take().expect("stdout piped");
                let err = child.stderr.take().expect("stderr piped");
                let (l1, l2) = (log.clone(), log.clone());
                let h1 = thread::spawn(move || read_lines(out, l1));
                let h2 = thread::spawn(move || read_lines(err, l2));
                let status = child.wait();
                let _ = h1.join();
                let _ = h2.join();
                running.lock().unwrap().remove(&name);
                push(
                    &log,
                    match status {
                        Ok(s) if s.success() => "✓ partie terminée".to_string(),
                        Ok(s) => format!("■ partie arrêtée ({s})"),
                        Err(e) => format!("✗ {e}"),
                    },
                );
            }
            Err(e) => push(&log, format!("✗ impossible de lancer le CLI : {e}")),
        }
    });
}

/// Arrête une instance : signal TERM envoyé au groupe de processus (CLI + Java).
fn stop_instance(running: &Running, name: &str, log: &Log) {
    let pid = running.lock().unwrap().get(name).copied();
    match pid {
        Some(pid) => {
            #[cfg(unix)]
            let status = Command::new("kill").args(["-TERM", "--", &format!("-{pid}")]).status();
            #[cfg(windows)]
            let status = Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).status();
            match status {
                Ok(s) if s.success() => push(log, format!("■ arrêt demandé pour « {name} »")),
                _ => push(log, format!("✗ impossible d'arrêter « {name} »")),
            }
        }
        None => push(log, format!("« {name} » n'est pas en cours d'exécution")),
    }
}

fn read_lines<R: Read>(reader: R, log: Log) {
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
        push(&log, line);
    }
}

fn push(log: &Log, line: String) {
    let mut lines = log.lock().unwrap();
    lines.push(line);
    if lines.len() > 3000 {
        lines.drain(0..1000);
    }
}

// ---------- Icônes dessinées (aucun fichier externe) ----------

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum Ico {
    Play,
    Stop,
    Gear,
    User,
    Plus,
    Download,
    Trash,
    Refresh,
    Folder,
    Search,
    Edit,
    Check,
    Info,
    Image,
    Copy,
}

fn draw_icon(p: &egui::Painter, kind: Ico, c: Pos2, s: f32, col: Color32) {
    let r = s / 2.0;
    let st = Stroke::new(1.8_f32, col);
    let at = |dx: f32, dy: f32| Pos2::new(c.x + dx * r, c.y + dy * r);
    match kind {
        Ico::Play => {
            p.add(Shape::convex_polygon(vec![at(-0.6, -1.0), at(-0.6, 1.0), at(1.0, 0.0)], col, Stroke::NONE));
        }
        Ico::Stop => {
            p.rect_filled(Rect::from_center_size(c, egui::vec2(s * 0.85, s * 0.85)), 2.0, col);
        }
        Ico::Gear => {
            p.circle_stroke(c, r * 0.7, st);
            p.circle_filled(c, r * 0.28, col);
            for i in 0..8 {
                let a = i as f32 * TAU / 8.0;
                let dir = egui::vec2(a.cos(), a.sin());
                p.line_segment([c + dir * r * 0.7, c + dir * r], st);
            }
        }
        Ico::User => {
            p.circle_stroke(at(0.0, -0.45), r * 0.42, st);
            let arc: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let t = std::f32::consts::PI * i as f32 / 12.0;
                    Pos2::new(c.x - t.cos() * r * 0.85, c.y + 0.75 * r - t.sin() * r * 0.55)
                })
                .collect();
            p.add(Shape::line(arc, st));
        }
        Ico::Plus => {
            p.line_segment([at(-0.9, 0.0), at(0.9, 0.0)], st);
            p.line_segment([at(0.0, -0.9), at(0.0, 0.9)], st);
        }
        Ico::Download => {
            p.line_segment([at(0.0, -1.0), at(0.0, 0.5)], st);
            p.line_segment([at(-0.5, 0.0), at(0.0, 0.5)], st);
            p.line_segment([at(0.5, 0.0), at(0.0, 0.5)], st);
            p.line_segment([at(-0.9, 1.0), at(0.9, 1.0)], st);
        }
        Ico::Trash => {
            p.rect_stroke(Rect::from_min_max(at(-0.6, -0.4), at(0.6, 1.0)), 1.0, st);
            p.line_segment([at(-0.9, -0.5), at(0.9, -0.5)], st);
        }
        Ico::Refresh => {
            let arc: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let t = 0.4 + (TAU - 0.8) * i as f32 / 24.0;
                    Pos2::new(c.x + t.cos() * r * 0.85, c.y + t.sin() * r * 0.85)
                })
                .collect();
            p.add(Shape::line(arc, st));
            p.line_segment([at(0.55, -0.9), at(0.9, -0.45)], st);
        }
        Ico::Folder => {
            p.rect_stroke(Rect::from_min_max(at(-1.0, -0.5), at(1.0, 0.8)), 2.0, st);
        }
        Ico::Search => {
            p.circle_stroke(at(-0.2, -0.2), r * 0.6, st);
            p.line_segment([at(0.3, 0.3), at(0.9, 0.9)], st);
        }
        Ico::Edit => {
            p.line_segment([at(-0.8, 0.8), at(0.6, -0.6)], st);
            p.line_segment([at(0.6, -0.6), at(0.9, -0.9)], st);
            p.line_segment([at(-0.8, 0.8), at(-0.9, 1.0)], st);
        }
        Ico::Check => {
            p.add(Shape::line(vec![at(-0.9, 0.0), at(-0.2, 0.7), at(1.0, -0.7)], st));
        }
        Ico::Info => {
            p.circle_stroke(c, r * 0.9, st);
            p.circle_filled(at(0.0, -0.5), 1.5, col);
            p.line_segment([at(0.0, -0.1), at(0.0, 0.6)], st);
        }
        Ico::Image => {
            p.rect_stroke(Rect::from_min_max(at(-0.9, -0.8), at(0.9, 0.8)), 2.0, st);
            p.add(Shape::line(vec![at(-0.8, 0.7), at(-0.2, -0.1), at(0.3, 0.4), at(0.8, -0.2)], st));
        }
        Ico::Copy => {
            p.rect_stroke(Rect::from_min_max(at(-0.9, -0.9), at(0.4, 0.4)), 1.0, st);
            p.rect_stroke(Rect::from_min_max(at(-0.4, -0.4), at(0.9, 0.9)), 1.0, st);
        }
    }
}

/// Bouton avec icône dans une zone dédiée à gauche du texte.
fn icon_button(ui: &mut egui::Ui, kind: Ico, text: &str, size: egui::Vec2, enabled: bool) -> egui::Response {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        let col = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
        draw_icon(ui.painter(), kind, rect.center(), 14.0, col);
        ui.add_enabled(enabled, egui::Button::new(text).min_size(size))
    })
    .inner
}

/// Entrée de navigation avec icône dans une zone dédiée.
fn icon_select(ui: &mut egui::Ui, kind: Ico, text: &str, selected: bool) -> egui::Response {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        let col = ui.visuals().text_color();
        draw_icon(ui.painter(), kind, rect.center(), 14.0, col);
        ui.selectable_label(selected, text)
    })
    .inner
}

fn loader_color(loader: &str) -> Color32 {
    match loader {
        "fabric" => Color32::from_rgb(220, 200, 150),
        "quilt" => Color32::from_rgb(170, 90, 230),
        "forge" => Color32::from_rgb(200, 120, 60),
        "neoforge" => Color32::from_rgb(230, 130, 40),
        _ => Color32::from_rgb(110, 200, 130),
    }
}

/// Instance dans la liste : pastille de couleur selon le loader, puis le nom.
fn list_item(
    ui: &mut egui::Ui,
    loader: &str,
    icon: Option<&egui::TextureHandle>,
    selected: bool,
    text: RichText,
) -> egui::Response {
    ui.horizontal(|ui| {
        match icon {
            Some(t) => {
                ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(22.0, 22.0)).rounding(4.0));
            }
            None => {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.5, loader_color(loader));
            }
        }
        ui.selectable_label(selected, text)
    })
    .inner
}

/// Bouton « actualiser » dessiné.
fn refresh_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 22.0), egui::Sense::click());
    let col = ui.visuals().text_color();
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    draw_icon(ui.painter(), Ico::Refresh, rect.center(), 14.0, col);
    resp
}

/// Couleur d'une ligne du journal : erreurs en rouge, réussites en vert, commandes en bleu,
/// avertissements et étapes en orange. Les couleurs s'adaptent au thème.
fn log_color(ui: &egui::Ui, line: &str) -> Color32 {
    let dark = ui.visuals().dark_mode;
    let pick = |d: Color32, l: Color32| if dark { d } else { l };
    if line.starts_with("$ ") {
        pick(Color32::from_rgb(120, 170, 255), Color32::from_rgb(30, 90, 200))
    } else if line.contains('✗') || line.starts_with("Error") || line.contains("ERROR") {
        tone(ui, false)
    } else if line.contains('✓') {
        tone(ui, true)
    } else if line.contains("WARN") || line.contains('⚠') || line.starts_with('■') || line.starts_with('→') {
        pick(Color32::from_rgb(235, 185, 70), Color32::from_rgb(160, 100, 0))
    } else {
        ui.visuals().text_color()
    }
}

/// Texte précédé d'une icône dans une zone dédiée.
fn icon_label(ui: &mut egui::Ui, kind: Ico, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        let col = ui.visuals().text_color();
        draw_icon(ui.painter(), kind, rect.center(), 14.0, col);
        ui.label(text);
    });
}

impl App {
    /// Liste des modpacks : recherche et cartes.
    fn modpacks_view(&mut self, ui: &mut egui::Ui, busy: bool, results: &SearchResult, actions: &mut Vec<Action>, search: &mut bool) {
        ui.heading(t(self.lang, "nav_modpacks"));
        icon_label(ui, Ico::Info, "Ensembles de mods prêts à jouer, depuis Modrinth. Chaque modpack crée sa propre instance.");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.mp_query)
                    .desired_width(380.0)
                    .hint_text("Rechercher un modpack…"),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if icon_button(ui, Ico::Search, t(self.lang, "btn_search"), egui::Vec2::ZERO, true).clicked() || enter {
                *search = true;
            }
            if self.mp_busy.load(Ordering::SeqCst) {
                ui.spinner();
            }
        });
        if let Some(Err(e)) = results {
            ui.colored_label(tone(ui, false), e.clone());
        }
        let hits: Vec<ModHit> = match results {
            Some(Ok(h)) => h.clone(),
            _ => Vec::new(),
        };
        ui.add_space(6.0);
        ui.separator();
        if hits.is_empty() && !self.mp_busy.load(Ordering::SeqCst) {
            ui.weak("Aucun modpack pour le moment.");
        }
        egui::ScrollArea::vertical()
            .id_salt("mp_cards")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let columns = ((ui.available_width() / 292.0).floor() as usize).max(1);
                for row in hits.chunks(columns) {
                    ui.horizontal_top(|ui| {
                        for hit in row {
                            self.modpack_card(ui, busy, actions, hit);
                        }
                    });
                }
            });
    }

    /// Une carte de modpack : icône, titre, téléchargements, actions.
    fn modpack_card(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>, hit: &ModHit) {
        let tex = self.texture(hit.icon_url.as_deref());
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(270.0);
                ui.horizontal_top(|ui| {
                    picture(ui, tex.as_ref(), &hit.title, 56.0);
                    ui.vertical(|ui| {
                        if ui.link(RichText::new(truncate(&hit.title, 26)).strong()).clicked() {
                            self.mp_detail = Some(hit.clone());
                        }
                        ui.weak(format!("{} téléchargements", fmt_count(hit.downloads)));
                    });
                });
                ui.label(truncate(&hit.description, 120));
                ui.horizontal(|ui| {
                    if icon_button(ui, Ico::Download, t(self.lang, "btn_install"), egui::Vec2::ZERO, !busy).clicked() {
                        actions.push(Action::Cli(vec![
                            "modpack".into(),
                            "install".into(),
                            hit.project_id.clone(),
                            "--name".into(),
                            hit.title.clone(),
                        ]));
                    }
                    if ui.small_button("Détails").clicked() {
                        self.mp_detail = Some(hit.clone());
                    }
                });
            });
        });
        ui.add_space(6.0);
    }

    /// Panneau droit : description, contenu (mods et icônes) et installation.
    fn modpack_detail_view(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>) {
        let Some(hit) = self.mp_detail.clone() else { return };
        let pid = hit.project_id.clone();
        if self.mp_info_requested.insert(pid.clone()) {
            fetch_modpack_info(self.cli.clone(), pid.clone(), self.mp_info.clone());
        }
        let info = self.mp_info.lock().unwrap().get(&pid).cloned();
        let tex = self.texture(hit.icon_url.as_deref());

        ui.horizontal(|ui| {
            picture(ui, tex.as_ref(), &hit.title, 72.0);
            ui.vertical(|ui| {
                ui.heading(hit.title.clone());
                ui.weak(format!("{} téléchargements", fmt_count(hit.downloads)));
                if !hit.slug.is_empty() {
                    ui.hyperlink_to("Voir sur Modrinth", format!("https://modrinth.com/modpack/{}", hit.slug));
                }
            });
        });
        ui.add_space(6.0);
        if icon_button(ui, Ico::Download, "Installer ce modpack", egui::Vec2::ZERO, !busy).clicked() {
            actions.push(Action::Cli(vec![
                "modpack".into(),
                "install".into(),
                pid.clone(),
                "--name".into(),
                hit.title.clone(),
            ]));
        }
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("mp_detail_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| match &info {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Chargement du contenu…");
                    });
                    ui.label(hit.description.clone());
                }
                Some(i) => {
                    if i.body.trim().is_empty() {
                        ui.label(hit.description.clone());
                    } else {
                        CommonMarkViewer::new().show(ui, &mut self.md_cache, &i.body);
                    }
                    ui.add_space(10.0);
                    ui.strong(format!("Mods inclus ({})", i.mods.len()));
                    for m in &i.mods {
                        ui.horizontal(|ui| {
                            let t = self.texture(m.icon_url.as_deref());
                            picture(ui, t.as_ref(), &m.title, 28.0);
                            ui.label(m.title.clone());
                        });
                    }
                }
            });
    }
}

/// Recherche de modpacks via le CLI.
fn search_modpacks(cli: PathBuf, query: String, store: Shared<SearchResult>, busy: Arc<AtomicBool>) {
    thread::spawn(move || {
        let out = Command::new(&cli)
            .args(["modpack", "search", query.as_str(), "--json"])
            .output();
        let result = match out {
            Ok(o) if o.status.success() => {
                serde_json::from_slice::<Vec<ModHit>>(&o.stdout).map_err(|e| format!("réponse illisible : {e}"))
            }
            Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
            Err(e) => Err(format!("impossible de lancer le CLI : {e}")),
        };
        *store.lock().unwrap() = Some(result);
        busy.store(false, Ordering::SeqCst);
    });
}

/// Description et liste des mods d'un modpack, via le CLI.
fn fetch_modpack_info(cli: PathBuf, project: String, store: Shared<HashMap<String, MpInfo>>) {
    thread::spawn(move || {
        let info = Command::new(&cli)
            .args(["modpack", "info", project.as_str(), "--json"])
            .output()
            .ok()
            .and_then(|o| serde_json::from_slice::<MpInfo>(&o.stdout).ok())
            .unwrap_or_default();
        store.lock().unwrap().insert(project, info);
    });
}

fn read_lang(data: &Path) -> Lang {
    std::fs::read(data.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .and_then(|v| v["lang"].as_str().map(Lang::from_code))
        .unwrap_or(Lang::Fr)
}

impl App {
    /// Création d'instance, sur le modèle de Prism : version, loader, nom et groupe.
    fn create_dialog(&mut self, ctx: &egui::Context, busy: bool, actions: &mut Vec<Action>) {
        if !self.create_open {
            return;
        }
        let mut open = self.create_open;
        let mut create = false;
        egui::Window::new(t(self.lang, "create_title"))
            .open(&mut open)
            .collapsible(false)
            .default_width(720.0)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(300.0);
                        ui.strong(t(self.lang, "create_version"));
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.cr_search).hint_text(t(self.lang, "btn_search")).desired_width(170.0));
                            if ui.checkbox(&mut self.show_snapshots, "Snapshots").changed() {
                                fetch_versions(self.cli.clone(), self.versions.clone(), self.show_snapshots);
                            }
                        });
                        let query = self.cr_search.trim().to_lowercase();
                        let versions = self.versions.lock().unwrap().clone();
                        egui::ScrollArea::vertical()
                            .id_salt("cr_versions")
                            .max_height(340.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for v in versions.iter().filter(|v| query.is_empty() || v.to_lowercase().contains(&query)) {
                                    if ui.selectable_label(self.cr_version == *v, v.as_str()).clicked() {
                                        self.cr_version = v.clone();
                                    }
                                }
                            });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(340.0);
                        ui.strong(t(self.lang, "create_loader"));
                        for (i, l) in LOADERS.iter().enumerate() {
                            if ui.radio_value(&mut self.cr_loader, i, *l).changed() {
                                self.cr_loader_version.clear();
                            }
                        }
                        ui.add_space(8.0);
                        ui.label(t(self.lang, "create_loader_version"));
                        ui.add(egui::TextEdit::singleline(&mut self.cr_loader_version).desired_width(200.0));
                        ui.add_space(8.0);
                        // Nom proposé automatiquement tant que l'utilisateur ne l'a pas modifié
                        if self.cr_name_auto {
                            self.cr_name = if self.cr_version.is_empty() {
                                String::new()
                            } else {
                                format!("{} {}", self.cr_version, LOADERS[self.cr_loader])
                            };
                        }
                        ui.label(t(self.lang, "create_name"));
                        if ui.add(egui::TextEdit::singleline(&mut self.cr_name).desired_width(240.0)).changed() {
                            self.cr_name_auto = false;
                        }
                        ui.label(t(self.lang, "create_group"));
                        ui.add(egui::TextEdit::singleline(&mut self.cr_group).desired_width(240.0));
                        ui.add_space(12.0);
                        let ready = !busy && !self.cr_version.trim().is_empty() && !self.cr_name.trim().is_empty();
                        if icon_button(ui, Ico::Plus, t(self.lang, "create_button"), egui::vec2(220.0, 36.0), ready).clicked() {
                            create = true;
                        }
                    });
                });
            });
        self.create_open = open;
        if create {
            let name = self.cr_name.trim().to_string();
            let mut args: Vec<String> = vec![
                "install".into(),
                self.cr_version.trim().to_string(),
                "--name".into(),
                name,
                "--loader".into(),
                LOADERS[self.cr_loader].into(),
            ];
            if !self.cr_loader_version.trim().is_empty() {
                args.push("--loader-version".into());
                args.push(self.cr_loader_version.trim().into());
            }
            if !self.cr_group.trim().is_empty() {
                args.push("--group".into());
                args.push(self.cr_group.trim().into());
            }
            actions.push(Action::Cli(args));
            self.create_open = false;
            self.cr_name_auto = true;
        }
    }
}
