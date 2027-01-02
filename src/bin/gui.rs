//! Interface graphique de CrismiLauncher. Elle pilote le CLI en sous-processus.

use eframe::egui::{self, Color32, Pos2, RichText};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
#[path = "../i18n.rs"]
mod i18n;
use i18n::{t, tf, Lang};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type Log = Arc<Mutex<Vec<String>>>;
type Shared<T> = Arc<Mutex<T>>;
type SearchResult = Option<Result<Vec<ModHit>, String>>;
/// Loaders compatibles pour une version de Minecraft : (version, loaders + versions, erreurs par loader).
/// L'erreur « * » signale un échec du CLI lui-même.
type CrOpts = (String, Vec<(String, Vec<String>)>, Vec<(String, String)>);
/// Instances en cours d'exécution : nom → identifiant du groupe de processus.
type Running = Shared<HashMap<String, u32>>;

const GREEN: Color32 = Color32::from_rgb(110, 200, 130);
const RED: Color32 = Color32::from_rgb(230, 100, 100);
/// Couleur d'accent principale de l'interface (indigo moderne), utilisée pour la
/// sélection, les liens, le survol/actif des widgets et la navigation.
static ACCENT_RGB: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x007c_7aff);
/// Couleur d'accent de l'interface (réglable dans les paramètres).
fn accent() -> Color32 {
    let v = ACCENT_RGB.load(Ordering::SeqCst).to_be_bytes();
    Color32::from_rgb(v[1], v[2], v[3])
}
fn set_accent(c: Color32) {
    ACCENT_RGB.store(u32::from_be_bytes([0, c.r(), c.g(), c.b()]), Ordering::SeqCst);
}
/// Accent secondaire (survols, petites mises en avant).
const ACCENT_2: Color32 = Color32::from_rgb(94, 230, 235);

/// Charge les polices embarquées (Inter pour le texte, JetBrains Mono pour le journal)
/// et les familles nommées "heading" / "medium" pour les titres et boutons.
fn load_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "inter-regular".into(),
        egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-Regular.ttf")).into(),
    );
    fonts.font_data.insert(
        "inter-medium".into(),
        egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-Medium.ttf")).into(),
    );
    fonts.font_data.insert(
        "inter-semibold".into(),
        egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")).into(),
    );
    fonts.font_data.insert(
        "jetbrains-mono".into(),
        egui::FontData::from_static(include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf")).into(),
    );

    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "inter-regular".into());
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .insert(0, "jetbrains-mono".into());
    fonts
        .families
        .insert(egui::FontFamily::Name("heading".into()), vec!["inter-semibold".into()]);
    fonts
        .families
        .insert(egui::FontFamily::Name("medium".into()), vec!["inter-medium".into()]);

    ctx.set_fonts(fonts);
}

/// Applique un style visuel moderne : coins arrondis, accent indigo, ombres douces,
/// espacements plus généreux et typographies dédiées pour les titres et boutons.
fn apply_modern_style(ctx: &egui::Context, dark: bool) {
    let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };

    let rounding = egui::Rounding::same(8.0);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(10.0);
    visuals.widgets.inactive.rounding = rounding;
    visuals.widgets.hovered.rounding = rounding;
    visuals.widgets.active.rounding = rounding;
    visuals.widgets.open.rounding = rounding;
    visuals.window_rounding = egui::Rounding::same(14.0);
    visuals.menu_rounding = egui::Rounding::same(10.0);

    visuals.selection.bg_fill = accent().gamma_multiply(if dark { 0.55 } else { 0.35 });
    visuals.selection.stroke = egui::Stroke::new(1.2_f32, accent());
    visuals.hyperlink_color = accent();

    visuals.widgets.hovered.weak_bg_fill = accent().gamma_multiply(if dark { 0.14 } else { 0.10 });
    visuals.widgets.hovered.bg_fill = accent().gamma_multiply(if dark { 0.20 } else { 0.15 });
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, accent().gamma_multiply(0.6));
    visuals.widgets.active.bg_fill = accent().gamma_multiply(if dark { 0.32 } else { 0.24 });
    visuals.widgets.active.weak_bg_fill = accent().gamma_multiply(if dark { 0.26 } else { 0.20 });
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.2_f32, accent());

    if dark {
        visuals.panel_fill = Color32::from_rgb(19, 21, 30);
        visuals.window_fill = Color32::from_rgb(11, 13, 19);
        visuals.extreme_bg_color = Color32::from_rgb(9, 10, 15);
        visuals.faint_bg_color = Color32::from_rgb(25, 28, 40);
        visuals.code_bg_color = Color32::from_rgb(22, 25, 36);
        visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(36, 41, 58));
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(30, 34, 48);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(30, 34, 48);
    } else {
        visuals.panel_fill = Color32::from_rgb(244, 245, 250);
        visuals.window_fill = Color32::from_rgb(234, 236, 244);
        visuals.extreme_bg_color = Color32::from_rgb(255, 255, 255);
        visuals.faint_bg_color = Color32::from_rgb(238, 240, 248);
        visuals.code_bg_color = Color32::from_rgb(236, 238, 246);
        visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(216, 220, 234));
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(255, 255, 255);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(255, 255, 255);
    }

    visuals.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 10.0),
        blur: 28.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if dark { 110 } else { 40 }),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 6.0),
        blur: 18.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if dark { 100 } else { 35 }),
    };

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 9.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.window_margin = egui::Margin::same(14.0);
    style.spacing.menu_margin = egui::Margin::same(8.0);
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.interact_size.y = 28.0;

    let heading = egui::FontFamily::Name("heading".into());
    let medium = egui::FontFamily::Name("medium".into());
    style.text_styles = [
        (egui::TextStyle::Heading, egui::FontId::new(23.0, heading)),
        (egui::TextStyle::Body, egui::FontId::new(14.5, egui::FontFamily::Proportional)),
        (egui::TextStyle::Monospace, egui::FontId::new(13.0, egui::FontFamily::Monospace)),
        (egui::TextStyle::Button, egui::FontId::new(14.5, medium)),
        (egui::TextStyle::Small, egui::FontId::new(12.0, egui::FontFamily::Proportional)),
    ]
    .into();

    ctx.set_style(style);
}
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
    // Image réduite puis floutée : moins de mémoire, fond doux derrière les menus
    let small = image::load_from_memory(bytes).ok()?.thumbnail(1280, 800).to_rgba8();
    let img = image::imageops::blur(&small, 9.0);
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
    // Coins légèrement arrondis et liseré discret : look "carte" plutôt que panneaux à vif.
    let stroke_col = if dark { Color32::from_white_alpha(14) } else { Color32::from_black_alpha(14) };
    let base = base
        .rounding(egui::Rounding::same(10.0))
        .stroke(egui::Stroke::new(1.0_f32, stroke_col))
        .outer_margin(egui::Margin::same(4.0));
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
    eframe::run_native(
        "CrismiLauncher",
        options,
        Box::new(|cc| {
            load_fonts(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    )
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
    last_played: u64,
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
    Packs,
    Journal,
    Config,
}

/// Vues globales de l'application.
#[derive(PartialEq, Clone, Copy)]
enum View {
    Home,
    Instance,
    #[allow(dead_code)]
    NewInstance,
    Modpacks,
    Servers,
    Journal,
    Account,
    Settings,
}

/// Version plus récente du lanceur trouvée sur GitHub.
#[derive(Clone)]
struct UpdateInfo {
    tag: String,
    url: String,
    name: String,
    /// Empreinte SHA-256 attendue, si GitHub la fournit
    digest: Option<String>,
}

/// Avancement d'une mise à jour.
#[derive(Clone)]
enum UpdateState {
    Idle,
    Downloading,
    Ready(PathBuf),
    Failed(String),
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
    /// Onglet Packs : 0 = resource packs, 1 = shader packs
    pack_kind: usize,
    /// Source des packs : 0 Modrinth, 1 CurseForge
    pack_source: usize,
    /// Source des modpacks : 0 Modrinth, 1 CurseForge
    mp_source: usize,
    /// Chemin du fichier à importer (modpack ou pack d'instance)
    import_path: String,
    /// Dernière source (et type) effectivement chargés : déclenche le rechargement
    pack_loaded: String,
    mp_loaded_src: usize,
    pack_query: String,
    pack_results: Shared<SearchResult>,
    pack_busy: Arc<AtomicBool>,
    /// (clé « instance|type », packs installés), et la clé demandée en dernier
    pack_installed: Shared<(String, Vec<String>)>,
    pack_requested: String,
    /// Dernier couple « type|version » pour lequel les suggestions ont été chargées
    pack_suggested: String,
    optifine_path: String,
    /// Jars OptiFine trouvés dans le dossier Téléchargements
    optifine_found: Vec<PathBuf>,
    /// Création de serveur : nom, type (0 vanilla, 1 paper, 2 fabric), version, EULA
    srv_name: String,
    /// Recherche dans les mods installés de l'instance
    installed_filter: String,
    srv_kind: usize,
    srv_mc: String,
    srv_eula: bool,
    /// Mise à jour du lanceur : version trouvée, avancement, dernière vérification
    update_info: Arc<Mutex<Option<UpdateInfo>>>,
    update_state: Arc<Mutex<UpdateState>>,
    update_checked_at: f64,
    /// Dernière version signalée par pop-up (une seule pop-up par version)
    update_notified: String,
    /// Pop-up de mise à jour ouverte
    update_popup: Arc<AtomicBool>,
    /// Chargeurs d'images des descriptions installés une seule fois
    loaders_ready: bool,
    /// Barre latérale à droite (sinon à gauche)
    sidebar_right: bool,
    /// Filtre de la liste d'instances (barre latérale)
    inst_filter: String,
    /// Instance en attente de confirmation de suppression
    delete_target: Option<String>,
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
    /// Apparence personnalisable : couleur d'accent, taille de l'interface, image de fond
    ui_accent: Color32,
    ui_zoom: f32,
    bg_custom: String,
    /// Comptes enregistrés (dossier accounts/), le compte actif est dans account
    accounts_list: Vec<String>,
    source: usize,
    cf_key: String,
    /// Affiche la clé fournie par le projet dans les Paramètres
    show_cf_key: bool,
    lang: Lang,
    create_open: bool,
    /// Loaders compatibles (et leurs versions) pour la version de Minecraft choisie dans la modale.
    cr_opts: Shared<Option<CrOpts>>,
    /// Version de Minecraft dont les loaders ont été demandés (évite de relancer la requête à chaque frame)
    cr_requested: String,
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
    /// Décalage de la prochaine page de modpacks (défilement infini).
    mp_offset: u32,
    /// Plus aucun résultat à charger (mods / modpacks).
    mods_exhausted: Arc<AtomicBool>,
    mp_exhausted: Arc<AtomicBool>,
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
    /// Notifications : (message, succès, instant d'affichage)
    toasts: Vec<(String, bool, f64)>,
    logo_tex: Option<egui::TextureHandle>,
    view_seen: View,
    view_since: f64,
    focus_filter: bool,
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
            ui_accent: read_accent(&data).unwrap_or(Color32::from_rgb(124, 122, 255)),
            ui_zoom: read_cfg_value(&data, "zoom").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
            bg_custom: read_cfg_value(&data, "bg_custom").and_then(|v| v.as_str().map(String::from)).unwrap_or_default(),
            accounts_list: Vec::new(),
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
            mp_offset: 0,
            mods_exhausted: Arc::new(AtomicBool::new(false)),
            mp_exhausted: Arc::new(AtomicBool::new(false)),
            mp_detail: None,
            mp_info: Arc::new(Mutex::new(HashMap::new())),
            mp_info_requested: HashSet::new(),
            mp_loaded: false,
            cf_key: read_cf_key(&data).unwrap_or_default(),
            show_cf_key: false,
            lang: read_lang(&data),
            create_open: false,
            cr_opts: Arc::new(Mutex::new(None)),
            cr_requested: String::new(),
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
            pack_kind: 0,
            pack_source: 0,
            mp_source: 0,
            import_path: String::new(),
            pack_loaded: String::new(),
            mp_loaded_src: 0,
            pack_query: String::new(),
            pack_results: Arc::new(Mutex::new(None)),
            pack_busy: Arc::new(AtomicBool::new(false)),
            pack_installed: Arc::new(Mutex::new((String::new(), Vec::new()))),
            pack_requested: String::new(),
            pack_suggested: String::new(),
            optifine_path: String::new(),
            optifine_found: Vec::new(),
            update_info: Arc::new(Mutex::new(None)),
            update_state: Arc::new(Mutex::new(UpdateState::Idle)),
            update_checked_at: -1.0,
            update_notified: read_cfg_value(dirs.data_dir(), "update_notified").and_then(|v| v.as_str().map(String::from)).unwrap_or_default(),
            update_popup: Arc::new(AtomicBool::new(false)),
            loaders_ready: false,
            srv_name: String::new(),
            installed_filter: String::new(),
            srv_kind: 0,
            srv_mc: "1.21.1".to_string(),
            srv_eula: false,
            sidebar_right: read_cfg_value(dirs.data_dir(), "sidebar_side").and_then(|v| v.as_str().map(|s| s == "right")).unwrap_or(false),
            inst_filter: String::new(),
            delete_target: None,
            view: View::Home,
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
            toasts: Vec::new(),
            logo_tex: None,
            view_seen: View::Home,
            view_since: 0.0,
            focus_filter: false,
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
        let mut names: Vec<String> = std::fs::read_dir(self.data.join("accounts"))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        self.accounts_list = names;
    }

    /// Enregistre l'identifiant Azure avancé (vide = identifiant officiel).
    fn save_client_id(&mut self) {
        let id = self.client_id.trim().to_string();
        self.client_id = id.clone();
        // La clé enregistrée n'est jamais effacée par une sauvegarde : une valeur vide en mémoire
        // (version publique, clé fournie à la compilation) garde celle déjà présente dans config.json.
        let stored_cf_key = read_cfg_value(&self.data, "curseforge_key")
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        let cf_key = if cfg!(feature = "dev-tools") && !self.cf_key.trim().is_empty() {
            self.cf_key.trim().to_string()
        } else {
            stored_cf_key
        };
        let content = serde_json::json!({
            "azure_client_id": id,
            "background": self.background,
            "dark": self.dark,
            "lang": self.lang.code(),
            "curseforge_key": cf_key,
            "username": self.username.trim(),
            "memory": self.memory.trim(),
            "java": self.java.trim(),
            "accent": format!("#{:02x}{:02x}{:02x}", self.ui_accent.r(), self.ui_accent.g(), self.ui_accent.b()),
            "zoom": self.ui_zoom,
            "bg_custom": self.bg_custom,
            "sidebar_side": if self.sidebar_right { "right" } else { "left" },
            "update_notified": self.update_notified,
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
    /// Arguments de lancement d'une instance (pseudo hors ligne en mode développement).
    fn launch_args(&self, name: &str) -> Vec<String> {
        #[allow(unused_mut)]
        let mut args = vec!["launch".into(), name.to_string()];
        #[cfg(feature = "dev-tools")]
        if self.offline {
            args.push("--offline".into());
        }
        args
    }

    /// Serveurs : création (Vanilla, Paper, Fabric), liste, dossier et suppression.
    fn servers_view(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>) {
        let card_fill = if ui.visuals().dark_mode { Color32::from_rgb(26, 30, 42) } else { Color32::WHITE };
        let card_stroke = ui.visuals().widgets.noninteractive.bg_stroke.color;
        ui.heading(t(self.lang, "srv_title"));
        ui.weak(t(self.lang, "srv_sub"));
        ui.add_space(12.0);

        egui::Frame::none()
            .fill(card_fill)
            .stroke(egui::Stroke::new(1.0_f32, card_stroke))
            .rounding(egui::Rounding::same(14.0))
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
                ui.strong(t(self.lang, "srv_create"));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(t(self.lang, "lbl_name"));
                    ui.add(egui::TextEdit::singleline(&mut self.srv_name).desired_width(170.0));
                    ui.label(t(self.lang, "lbl_type"));
                    let labels = [t(self.lang, "srv_vanilla"), "Paper", "Fabric"];
                    egui::ComboBox::from_id_salt("srv_kind")
                        .selected_text(labels[self.srv_kind])
                        .width(160.0)
                        .show_ui(ui, |ui| {
                            for (i, l) in labels.iter().enumerate() {
                                ui.selectable_value(&mut self.srv_kind, i, *l);
                            }
                        });
                    ui.label(t(self.lang, "lbl_version"));
                    ui.add(egui::TextEdit::singleline(&mut self.srv_mc).desired_width(90.0));
                });
                ui.add_space(6.0);
                ui.checkbox(&mut self.srv_eula, t(self.lang, "srv_eula"));
                ui.add_space(6.0);
                let kind = ["vanilla", "paper", "fabric"][self.srv_kind];
                let ready = !busy && !self.srv_name.trim().is_empty() && !self.srv_mc.trim().is_empty();
                if ui.add_enabled(ready, egui::Button::new(t(self.lang, "srv_create_btn")).min_size(egui::vec2(180.0, 32.0))).clicked() {
                    let mut args = vec![
                        "server".to_string(),
                        "create".to_string(),
                        self.srv_name.trim().to_string(),
                        kind.to_string(),
                        self.srv_mc.trim().to_string(),
                    ];
                    if self.srv_eula {
                        args.push("--accept-eula".to_string());
                    }
                    actions.push(Action::Cli(args));
                }
                ui.weak(t(self.lang, "srv_note"));
            });

        ui.add_space(18.0);
        section_label(ui, t(self.lang, "srv_mine"));
        let running_now: HashMap<String, u32> = self.running.lock().unwrap().clone();
        let servers = read_servers(&self.data);
        if servers.is_empty() {
            ui.weak(t(self.lang, "srv_none"));
        }
        for (name, kind, mc) in servers {
            egui::Frame::none()
                .fill(card_fill)
                .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                .rounding(egui::Rounding::same(12.0))
                .inner_margin(egui::Margin::same(12.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&name).strong());
                            ui.weak(format!("{kind} · Minecraft {mc}"));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let key = format!("srv:{name}");
                            if running_now.contains_key(&key) {
                                if ui.small_button(t(self.lang, "btn_stop")).clicked() {
                                    stop_instance(&self.running, &key, &self.log);
                                }
                                ui.colored_label(accent(), format!("● {}", t(self.lang, "srv_running")));
                            } else if ui.small_button(t(self.lang, "srv_start")).clicked() {
                                run_launch(
                                    self.cli.clone(),
                                    vec!["server".into(), "start".into(), name.clone()],
                                    key.clone(),
                                    self.log.clone(),
                                    self.running.clone(),
                                    self.data.join("servers").join(&name).join("logs").join("latest.log"),
                                );
                            }
                            if ui.small_button(t(self.lang, "btn_delete")).clicked() {
                                actions.push(Action::Cli(vec!["server".into(), "remove".into(), name.clone()]));
                            }
                            if ui.small_button(t(self.lang, "open_folder")).clicked() {
                                open_folder(&self.data.join("servers").join(&name));
                            }
                        });
                    });
                });
            server_journal(ui, self.lang, &self.data, &name);
            ui.add_space(6.0);
        }
        ui.add_space(10.0);
    }

    /// Journal d'une instance : sorties du dernier lancement (fichier logs/latest.log).
    fn instance_journal(&mut self, ui: &mut egui::Ui, name: &str) {
        let file = self.data.join("instances").join(name).join("logs").join("latest.log");
        ui.horizontal(|ui| {
            ui.strong(t(self.lang, "inst_log"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(t(self.lang, "btn_empty")).clicked() {
                    let _ = std::fs::remove_file(&file);
                }
                if ui.small_button(t(self.lang, "btn_copy")).clicked() {
                    let text = std::fs::read_to_string(&file).unwrap_or_default();
                    ui.ctx().copy_text(text);
                }
            });
        });
        ui.separator();
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            ui.weak(t(self.lang, "inst_log_empty"));
            return;
        }
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for line in lines.iter().rev().take(600).collect::<Vec<_>>().into_iter().rev() {
                    ui.label(RichText::new(*line).monospace().color(log_color(ui, line)));
                }
            });
    }

    /// Onglet Packs : resource packs et shader packs (recherche Modrinth, installés), OptiFine.
    fn packs_view(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, inst: &InstanceInfo) {
        // Le contenu reste dans la zone visible (les cartes ne débordent pas)
        ui.set_max_width(ui.available_width());
        let dark = ui.visuals().dark_mode;
        let card_fill = if dark { Color32::from_rgb(26, 30, 42) } else { Color32::WHITE };
        let card_stroke = ui.visuals().widgets.noninteractive.bg_stroke.color;

        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.pack_kind, 0, "Resource packs");
            ui.selectable_value(&mut self.pack_kind, 1, "Shader packs");
            ui.add_space(16.0);
            ui.selectable_value(&mut self.pack_source, 0, "Modrinth");
            ui.selectable_value(&mut self.pack_source, 1, "CurseForge");
        });
        let kind = if self.pack_kind == 1 { "shader" } else { "resourcepack" };
        let mc = inst.version.clone();
        ui.add_space(8.0);

        // Recherche
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.pack_query)
                    .hint_text(if self.pack_source == 1 { "Rechercher sur CurseForge…" } else { "Rechercher sur Modrinth…" })
                    .desired_width(ui.available_width() - 130.0),
            );
            let submit = ui.add(egui::Button::new("Rechercher").min_size(egui::vec2(120.0, 28.0))).clicked();
            if submit || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                search_packs(
                    self.cli.clone(),
                    kind,
                    self.pack_query.trim().to_string(),
                    mc.clone(),
                    self.pack_source == 1,
                    self.pack_results.clone(),
                    self.pack_busy.clone(),
                );
            }
        });
        let searching = self.pack_busy.load(Ordering::SeqCst);
        if searching {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Recherche…");
            });
        }

        // Suggestions : sans recherche, on affiche les packs les plus téléchargés pour cette version
        let src_key = format!("{kind}|{mc}|{}", self.pack_source);
        if self.pack_loaded != src_key {
            self.pack_loaded = src_key.clone();
            *self.pack_results.lock().unwrap() = None;
            self.pack_suggested = src_key.clone();
            search_packs(
                self.cli.clone(),
                kind,
                self.pack_query.trim().to_string(),
                mc.clone(),
                self.pack_source == 1,
                self.pack_results.clone(),
                self.pack_busy.clone(),
            );
        }
        let suggest_key = format!("{kind}|{mc}|{}", self.pack_source);
        if self.pack_suggested != suggest_key && self.pack_query.trim().is_empty() {
            self.pack_suggested = suggest_key;
            search_packs(
                self.cli.clone(),
                kind,
                String::new(),
                mc.clone(),
                self.pack_source == 1,
                self.pack_results.clone(),
                self.pack_busy.clone(),
            );
        }

        // Résultats (dernière recherche)
        let results = self.pack_results.lock().unwrap().clone();
        match results {
            Some(Ok(hits)) if !hits.is_empty() => {
                ui.add_space(6.0);
                if self.pack_query.trim().is_empty() {
                    ui.weak(format!("Suggestions : les plus téléchargés pour Minecraft {mc}"));
                    ui.add_space(4.0);
                }
                for hit in hits.iter().take(30) {
                    let tex = self.texture(hit.icon_url.as_deref());
                    egui::Frame::none()
                        .fill(card_fill)
                        .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                        .rounding(egui::Rounding::same(12.0))
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                picture(ui, tex.as_ref(), &hit.title, 44.0);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&hit.title).strong());
                                    ui.weak(truncate(&hit.description, 110));
                                    ui.weak(format!("{} téléchargements", hit.downloads));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.add(egui::Button::new("Installer").min_size(egui::vec2(96.0, 30.0))).clicked() {
                                        actions.push(Action::Cli(vec![
                                            "packs".into(),
                                            "add".into(),
                                            inst.name.clone(),
                                            kind.into(),
                                            hit.project_id.clone(),
                                        ]));
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            }
            Some(Ok(_)) => {
                ui.weak("Aucun résultat pour cette recherche.");
            }
            Some(Err(e)) => {
                ui.colored_label(RED, format!("Recherche impossible : {}", truncate(&e, 160)));
            }
            None => {
                ui.weak("Tape un nom et appuie sur Entrée pour chercher des packs compatibles avec Minecraft.");
            }
        }

        // Packs installés (rechargés à chaque changement d'instance ou de type)
        ui.add_space(14.0);
        section_label(ui, "Installés");
        let key = format!("{}|{}", inst.name, kind);
        if self.pack_requested != key {
            self.pack_requested = key.clone();
            fetch_installed(self.cli.clone(), inst.name.clone(), kind.into(), self.pack_installed.clone());
        }
        let (installed_key, installed) = self.pack_installed.lock().unwrap().clone();
        if installed_key != key {
            ui.weak("Chargement…");
        } else if installed.is_empty() {
            ui.weak("Aucun pack installé.");
        }
        for name in installed.iter().filter(|_| installed_key == key) {
            ui.horizontal(|ui| {
                ui.label(name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Supprimer").clicked() {
                        actions.push(Action::Cli(vec![
                            "packs".into(),
                            "remove".into(),
                            inst.name.clone(),
                            kind.into(),
                            name.clone(),
                        ]));
                    }
                });
            });
        }

        // OptiFine (instances Forge uniquement)
        if inst.loader == "forge" && self.pack_kind == 0 {
            ui.add_space(14.0);
            section_label(ui, "OptiFine");
            let dropped: Vec<PathBuf> = ui.ctx().input(|i| {
                i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect()
            });
            egui::Frame::none()
                .fill(card_fill)
                .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                .rounding(egui::Rounding::same(12.0))
                .inner_margin(egui::Margin::same(12.0))
                .show(ui, |ui| {
                    ui.label(format!("OptiFine pour Minecraft {mc}"));
                    ui.weak("Le téléchargement se fait sur le site officiel (optifine.net). Choisis la ligne HD_U pour ta version exacte.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new("Ouvrir optifine.net").min_size(egui::vec2(180.0, 30.0))).clicked() {
                            open_url("https://optifine.net/downloads");
                        }
                        if ui.add(egui::Button::new("Chercher dans Téléchargements").min_size(egui::vec2(220.0, 30.0))).clicked() {
                            self.optifine_found = find_optifine_jars();
                        }
                    });
                    if !self.optifine_found.is_empty() {
                        ui.add_space(8.0);
                        for jar in self.optifine_found.clone() {
                            ui.horizontal(|ui| {
                                let name = jar.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                ui.label(&name);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Importer").clicked() {
                                        actions.push(Action::Cli(vec![
                                            "optifine".into(),
                                            "import".into(),
                                            inst.name.clone(),
                                            jar.to_string_lossy().into_owned(),
                                        ]));
                                    }
                                });
                            });
                        }
                    } else {
                        ui.weak("Aucun jar OptiFine trouvé dans Téléchargements. Télécharge-le, puis relance la recherche.");
                    }
                    ui.add_space(8.0);
                    ui.weak("Ou indique le chemin du jar, ou glisse-le dans la fenêtre :");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.optifine_path)
                                .hint_text("/chemin/vers/OptiFine_1.8.9_HD_U_M5.jar")
                                .desired_width(ui.available_width() - 140.0),
                        );
                        if ui.add(egui::Button::new("Importer").min_size(egui::vec2(96.0, 28.0))).clicked() {
                            actions.push(Action::Cli(vec![
                                "optifine".into(),
                                "import".into(),
                                inst.name.clone(),
                                self.optifine_path.trim().to_string(),
                            ]));
                        }
                    });
                });
            for path in dropped.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jar"))) {
                actions.push(Action::Cli(vec![
                    "optifine".into(),
                    "import".into(),
                    inst.name.clone(),
                    path.to_string_lossy().into_owned(),
                ]));
            }
        }
    }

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
                // Une tâche très rapide peut finir avant la frame suivante : on mémorise son
                // démarrage pour que la fin soit détectée (notification, rafraîchissement).
                self.was_busy = true;
                run_job(self.cli.clone(), args, self.log.clone(), self.busy.clone());
            }
            Action::Launch(name, args) => {
                let file = self.data.join("instances").join(&name).join("logs").join("latest.log");
                run_launch(self.cli.clone(), args, name, self.log.clone(), self.running.clone(), file);
            }
            Action::Stop(name) => stop_instance(&self.running, &name, &self.log),
        }
    }
}

impl eframe::App for App {
    /// Couleur visible dans les interstices entre panneaux (coins arrondis) : on reprend
    /// le fond de fenêtre de notre thème plutôt que le gris quasi noir par défaut d'eframe,
    /// pour un rendu homogène avec les cartes arrondies.
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.window_fill().to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = ctx.input(|i| i.time);
        // Images des descriptions (badges SVG, galeries) : sans ces chargeurs, elles s'affichent en rouge
        if !self.loaders_ready {
            egui_extras::install_image_loaders(ctx);
            self.loaders_ready = true;
        }
        // Apparence : couleur d'accent (thème recalculé) et taille de l'interface
        if accent() != self.ui_accent {
            set_accent(self.ui_accent);
            self.theme_applied = !self.dark;
        }
        ctx.set_zoom_factor(self.ui_zoom);
        // Glisser une image dans la fenêtre : elle devient le fond d'écran
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        for path in dropped {
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                match import_background(&self.data, &path) {
                    Ok(dest) => self.bg_custom = dest.to_string_lossy().into_owned(),
                    Err(e) => push(&self.log, format!("✗ fond d'écran : {e}")),
                }
                self.background = 9;
                self.bg_index = None;
                self.save_client_id();
            }
        }
        // Raccourcis : Ctrl+N nouvelle instance, F5 actualiser, Ctrl+F chercher, Échap fermer
        if ctx.input(|i| i.key_pressed(egui::Key::N) && i.modifiers.command) {
            self.create_open = true;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            self.refresh_instances();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F) && i.modifiers.command) {
            self.focus_filter = true;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.delete_target.is_some() {
                self.delete_target = None;
            } else if self.create_open {
                self.create_open = false;
            }
        }
        // F11 : bascule plein écran / fenêtré
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        }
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
            apply_modern_style(ctx, self.dark);
            self.theme_applied = self.dark;
        }
        let dark = self.dark;
        // Fond d'écran : seul le fond choisi est décodé et gardé en mémoire
        if self.bg_index != Some(self.background) {
            self.bg_index = Some(self.background);
            self.bg_current = if self.background == 9 {
                std::fs::read(&self.bg_custom).ok().and_then(|b| decode_background(ctx, 9, &b))
            } else {
                background_bytes(self.background).and_then(|b| decode_background(ctx, self.background, b))
            };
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
            if !self.login_active {
                let log = self.log.lock().unwrap().clone();
                match last_error(&log) {
                    Some(e) => self.toasts.push((truncate(&e, 110), false, now)),
                    None => self.toasts.push(("Tâche terminée".to_string(), true, now)),
                }
            }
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
        let mut mp_more = false;
        if self.view == View::Modpacks && !self.mp_loaded {
            self.mp_loaded = true;
            mp_search = true;
        }

        // ---------- Barre supérieure ----------
        if self.logo_tex.is_none() {
            self.logo_tex = load_logo(ctx);
        }
        egui::TopBottomPanel::top("top").frame(frame_for(ctx, bg, dark, false)).show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                // Logo : disque dégradé indigo / cyan
                if let Some(logo) = &self.logo_tex {
                    ui.image((logo.id(), egui::vec2(30.0, 30.0)));
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("CrismiLauncher")
                        .size(17.0)
                        .family(egui::FontFamily::Name("heading".into()))
                        .color(ui.visuals().strong_text_color()),
                );
                #[cfg(feature = "dev-tools")]
                {
                    chip(ui, "DEV · hors ligne autorisé, ne pas distribuer", RED);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(4.0);
                    if busy {
                        let label = if self.login_active { "Connexion en cours…" } else { "Tâche en cours…" };
                        chip(ui, label, accent());
                        ui.spinner();
                    }
                    if !running_now.is_empty() {
                        chip(ui, format!("{} en cours", running_now.len()), tone(ui, true));
                    }
                    match &self.account {
                        Some(name) => chip(ui, format!("● {name}"), tone(ui, true)),
                        None => chip(ui, "hors ligne", ui.visuals().weak_text_color()),
                    }
                });
            });
            ui.add_space(6.0);
        });

        // ---------- Navigation : nouvelle instance, instances, paramètres et compte ----------
        let sidebar = if self.sidebar_right { egui::SidePanel::right("nav") } else { egui::SidePanel::left("nav") };
        sidebar
            .frame(frame_for(ctx, bg, dark, false))
            .resizable(true)
            .default_width(240.0)
            .width_range(190.0..=380.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                let width = ui.available_width();
                if nav_item(ui, Ico::Home, t(self.lang, "nav_home"), self.view == View::Home).clicked() {
                    self.view = View::Home;
                }
                ui.add_space(8.0);
                if primary_button(ui, &format!("+  {}", t(self.lang, "nav_new")), egui::vec2(width, 38.0), true).clicked()
                {
                    self.create_open = true;
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    section_label(ui, t(self.lang, "nav_instances"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if refresh_button(ui).on_hover_text("Actualiser").clicked() {
                            self.refresh_instances();
                        }
                    });
                });
                let filter_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.inst_filter)
                        .hint_text("Filtrer les instances… (Ctrl+F)")
                        .desired_width(width),
                );
                if self.focus_filter {
                    filter_resp.request_focus();
                    self.focus_filter = false;
                }
                ui.add_space(4.0);
                egui::TopBottomPanel::bottom("sidebar_footer")
                    .frame(egui::Frame::none())
                    .show_separator_line(false)
                    .show_inside(ui, |ui| {
                        section_label(ui, t(self.lang, "sec_discover"));
                        if nav_item(ui, Ico::Package, t(self.lang, "nav_modpacks"), self.view == View::Modpacks).clicked() {
                            self.view = View::Modpacks;
                        }
                        if nav_item(ui, Ico::Cube, t(self.lang, "nav_servers"), self.view == View::Servers).clicked() {
                            self.view = View::Servers;
                        }
                        ui.add_space(10.0);
                        section_label(ui, t(self.lang, "sec_account"));
                        if nav_item(ui, Ico::Journal, t(self.lang, "nav_journal"), self.view == View::Journal).clicked() {
                            self.view = View::Journal;
                        }
                        if nav_item(ui, Ico::User, t(self.lang, "nav_account"), self.view == View::Account).clicked() {
                            self.view = View::Account;
                        }
                        if nav_item(ui, Ico::Gear, t(self.lang, "nav_settings"), self.view == View::Settings).clicked() {
                            self.view = View::Settings;
                        }
                        ui.add_space(6.0);
                    });
                egui::CentralPanel::default()
                    .frame(egui::Frame::none())
                    .show_inside(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("inst_list")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut last_group = String::new();
                        let filter = self.inst_filter.trim().to_lowercase();
                        for inst in self.instances.clone() {
                            if !filter.is_empty() && !inst.name.to_lowercase().contains(&filter) {
                                continue;
                            }
                            if inst.group != last_group {
                                if !inst.group.is_empty() {
                                    section_label(ui, &inst.group);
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
                            let resp = list_item(ui, &inst.loader, icon.as_ref(), selected, text);
                            // Menu contextuel : lancer, ouvrir le dossier, dupliquer, supprimer
                            resp.context_menu(|ui| {
                                if ui.button("Lancer").clicked() {
                                    actions.push(Action::Launch(inst.name.clone(), self.launch_args(&inst.name)));
                                    ui.close_menu();
                                }
                                if ui.button("Ouvrir le dossier").clicked() {
                                    open_folder(&self.data.join("instances").join(&inst.name));
                                    ui.close_menu();
                                }
                                if ui.button("Dupliquer").clicked() {
                                    actions.push(Action::Cli(vec![
                                        "instances".into(),
                                        "duplicate".into(),
                                        inst.name.clone(),
                                        format!("{} (copie)", inst.name),
                                    ]));
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button(RichText::new("Supprimer…").color(RED)).clicked() {
                                    self.delete_target = Some(inst.name.clone());
                                    ui.close_menu();
                                }
                            });
                            if resp.clicked() {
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

                    });
            });

        let selected_info = self.selected_info();
        if self.view == View::Instance && self.tab == Tab::Mods {
            if let Some(inst) = selected_info.clone() {
                egui::SidePanel::right("mod_detail")
                    .frame(frame_for(ctx, bg, dark, false))
                    .show_separator_line(true)
                    .resizable(true)
                    .default_width(520.0)
                    .width_range(360.0..=900.0)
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
                .resizable(true)
                .default_width(520.0)
                .width_range(360.0..=900.0)
                .show(ctx, |ui| {
                    self.modpack_detail_view(ui, busy, &mut actions);
                });
        }

        // ---------- Fenêtre de création d'instance ----------
        self.create_dialog(ctx, busy, &mut actions);

        // ---------- Journal ----------
        // ---------- Contenu principal ----------
        if self.view != self.view_seen {
            self.view_seen = self.view.clone();
            self.view_since = now;
        }
        let vt = ((now - self.view_since) / 0.22).clamp(0.0, 1.0) as f32;
        let ve = 1.0 - (1.0 - vt).powi(3);
        if vt < 1.0 {
            ctx.request_repaint();
        }
        egui::CentralPanel::default().frame(frame_for(ctx, bg, dark, true)).show(ctx, |ui| {
            ui.multiply_opacity(ve);
            ui.add_space(4.0 + (1.0 - ve) * 10.0);
            match self.view {
                View::Instance => match selected_info.clone() {
                    None => {
                        ui.vertical_centered(|ui| {
                            ui.add_space((ui.available_height() * 0.28).max(40.0));
                            let (logo, _) = ui.allocate_exact_size(egui::vec2(72.0, 72.0), egui::Sense::hover());
                            ui.painter().circle_filled(logo.center(), 34.0, accent().gamma_multiply(0.25));
                            ui.painter().circle_filled(logo.center(), 22.0, accent());
                            ui.painter().circle_filled(logo.center() + egui::vec2(5.0, -5.0), 9.0, ACCENT_2);
                            ui.add_space(14.0);
                            ui.heading(t(self.lang, "no_instance"));
                            ui.label("Choisis une instance à gauche, ou crée-en une avec « Nouvelle instance ».");
                            ui.add_space(16.0);
                            if primary_button(ui, &format!("+  {}", t(self.lang, "nav_new")), egui::vec2(220.0, 40.0), true).clicked() {
                                self.create_open = true;
                            }
                        });
                    }
                    Some(inst) => {
                        ui.heading(&inst.name);
                        ui.weak(format!("Minecraft {} · {}", inst.version, inst.loader_label()));
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.tab, Tab::Play, RichText::new(t(self.lang, "tab_play")).size(15.0));
                            ui.selectable_value(&mut self.tab, Tab::Mods, RichText::new(t(self.lang, "tab_mods")).size(15.0));
                            ui.selectable_value(&mut self.tab, Tab::Packs, RichText::new("Packs").size(15.0));
                            ui.selectable_value(&mut self.tab, Tab::Journal, RichText::new("Journal").size(15.0));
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
                            Tab::Packs => {
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    self.packs_view(ui, &mut actions, &inst);
                                });
                            }
                            Tab::Journal => {
                                self.instance_journal(ui, &inst.name);
                            }
                            Tab::Config => {
                                egui::ScrollArea::vertical().show(ui, |ui| {
                                    self.config_view(ui, busy, is_running, &mut actions, &inst);
                                });
                            }
                        }
                    }
                },
                View::Home => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.home_view(ui, busy, &running_now, &mut actions);
                    });
                }
                View::Servers => {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.servers_view(ui, busy, &mut actions);
                    });
                }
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
                    self.modpacks_view(ui, busy, &results, &mut actions, &mut mp_search, &mut mp_more);
                }
                View::Journal => {
                    self.journal_view(ui);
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
                self.mods_exhausted.store(false, Ordering::SeqCst);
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
                self.mods_exhausted.clone(),
            );
        }
        if mp_search || mp_more {
            if mp_search {
                self.mp_offset = 0;
                self.mp_exhausted.store(false, Ordering::SeqCst);
                *self.mp_results.lock().unwrap() = None;
            } else {
                self.mp_offset += PAGE;
            }
            self.mp_busy.store(true, Ordering::SeqCst);
            search_modpacks(
                self.cli.clone(),
                self.mp_query.trim().to_string(),
                self.mp_source == 1,
                self.mp_offset,
                !mp_search,
                self.mp_results.clone(),
                self.mp_busy.clone(),
                self.mp_exhausted.clone(),
            );
        }
        // Mise à jour du lanceur : vérification au démarrage puis toutes les 6 heures
        if self.update_checked_at < 0.0 || now - self.update_checked_at > 6.0 * 3600.0 {
            self.update_checked_at = now;
            check_for_update(self.update_info.clone());
        }
        let update = self.update_info.lock().unwrap().clone();
        if let Some(info) = update {
            let mut state = self.update_state.lock().unwrap().clone();
            // Installeur déjà téléchargé (session précédente) : rien à afficher, il est prêt
            let candidate = update_path(&self.data, &info);
            if matches!(state, UpdateState::Idle) && candidate.exists() {
                state = UpdateState::Ready(candidate);
                *self.update_state.lock().unwrap() = state.clone();
            }
            // Échec : message dans le journal, sans pop-up
            if let UpdateState::Failed(msg) = &state {
                push(&self.log, format!("✗ mise à jour : {msg}"));
                *self.update_state.lock().unwrap() = UpdateState::Idle;
                state = UpdateState::Idle;
            }
            let popup = self.update_popup.clone();
            if matches!(state, UpdateState::Idle) && self.update_notified != info.tag {
                self.update_notified = info.tag.clone();
                popup.store(true, Ordering::SeqCst);
                self.save_client_id();
            }
            if popup.load(Ordering::SeqCst) && matches!(state, UpdateState::Idle | UpdateState::Downloading) {
            egui::Area::new(egui::Id::new("update-banner"))
                .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(18.0, -18.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(Color32::from_rgb(26, 30, 42))
                        .stroke(egui::Stroke::new(1.0_f32, accent()))
                        .rounding(egui::Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| match state {
                                UpdateState::Idle => {
                                    ui.label(tf(self.lang, "upd_available", &info.tag));
                                    if ui.small_button("Fermer").clicked() {
                                        popup.store(false, Ordering::SeqCst);
                                    }
                                    if ui.add(egui::Button::new(RichText::new(t(self.lang, "btn_download")).color(Color32::from_rgb(11, 13, 20))).fill(accent())).clicked() {
                                        *self.update_state.lock().unwrap() = UpdateState::Downloading;
                                        download_update(info.clone(), self.data.clone(), self.update_state.clone());
                                    }
                                }
                                UpdateState::Downloading => {
                                    ui.spinner();
                                    ui.label(t(self.lang, "upd_downloading"));
                                }
                                UpdateState::Ready(path) => {
                                    ui.label(tf(self.lang, "upd_ready", &info.tag));
                                    if ui.add(egui::Button::new(t(self.lang, "upd_install")).fill(accent())).clicked() {
                                        match std::process::Command::new(&path).spawn() {
                                            Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                                            Err(e) => {
                                                *self.update_state.lock().unwrap() =
                                                    UpdateState::Failed(format!("lancement impossible : {e}"));
                                            }
                                        }
                                    }
                                }
                                UpdateState::Failed(msg) => {
                                    ui.colored_label(RED, format!("Mise à jour : {msg}"));
                                    if ui.small_button("Réessayer").clicked() {
                                        *self.update_state.lock().unwrap() = UpdateState::Idle;
                                    }
                                }
                            });
                        });
                });
            }
        }

        // Notifications : glissement et fondu, disparition après 4,5 s
        self.toasts.retain(|(_, _, t0)| now - *t0 < 4.5);
        for (i, (text, ok, t0)) in self.toasts.iter().enumerate() {
            let age = (now - *t0) as f32;
            let enter = 1.0 - (1.0 - (age / 0.3).clamp(0.0, 1.0)).powi(3);
            let leave = ((4.5 - age as f64) / 0.5).clamp(0.0, 1.0) as f32;
            let color = if *ok { GREEN } else { RED };
            egui::Area::new(egui::Id::new(("toast", i)))
                .anchor(
                    egui::Align2::RIGHT_BOTTOM,
                    egui::vec2(-22.0, -22.0 - i as f32 * 58.0 + (1.0 - enter) * 24.0),
                )
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.multiply_opacity(enter.min(leave));
                    egui::Frame::none()
                        .fill(Color32::from_rgb(26, 30, 42))
                        .stroke(egui::Stroke::new(1.0_f32, color))
                        .rounding(egui::Rounding::same(12.0))
                        .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                        .show(ui, |ui| {
                            ui.colored_label(color, text.as_str());
                        });
                });
        }
        if !self.toasts.is_empty() {
            ctx.request_repaint();
        }

        // Confirmation de suppression d'instance
        if let Some(name) = self.delete_target.clone() {
            let mut open = true;
            egui::Window::new("Supprimer l'instance ?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(format!("« {name} » et tous ses mondes seront supprimés."));
                    ui.weak("Le cache partagé (bibliothèques, assets) est conservé.");
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Annuler").clicked() {
                            self.delete_target = None;
                        }
                        if ui.button(RichText::new("Supprimer").color(RED)).clicked() {
                            actions.push(Action::Cli(vec!["instances".into(), "remove".into(), name.clone(), "--yes".into()]));
                            if self.selected.as_deref() == Some(name.as_str()) {
                                self.selected = None;
                            }
                            self.delete_target = None;
                        }
                    });
                });
            if !open {
                self.delete_target = None;
            }
        }
        let has_actions = !actions.is_empty();
        for action in actions {
            self.start(action);
        }
        if has_actions {
            ctx.request_repaint();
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
            draw_icon(ui.painter(), Ico::Folder, r.center(), 10.5, col);
            ui.strong("Emplacement");
        });
        ui.weak(self.data.join("instances").join(&inst.name).display().to_string());
        ui.add_space(6.0);
        if ui.add(egui::Button::new("Ouvrir le dossier de l'instance")).clicked() {
            open_folder(&self.data.join("instances").join(&inst.name));
        }
        ui.add_space(20.0);
        ui.separator();
        ui.strong("Partager");
        ui.weak("Exporte l'instance dans un fichier .crismipack (mods, configuration, packs). Les mondes sont exclus.");
        if ui.add_enabled(!busy && !is_running, egui::Button::new("Exporter l'instance")).clicked() {
            actions.push(Action::Cli(vec![
                "instances".into(),
                "export".into(),
                inst.name.clone(),
                default_export_path(&inst.name).to_string_lossy().into_owned(),
            ]));
        }
        ui.add_space(14.0);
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

        if let (Some(info), UpdateState::Ready(path)) = (
            self.update_info.lock().unwrap().clone(),
            self.update_state.lock().unwrap().clone(),
        ) {
            ui.add_space(18.0);
            ui.strong(t(self.lang, "upd_section"));
            ui.label(tf(self.lang, "upd_ready_text", &info.tag));
            let install = egui::Button::new(RichText::new(t(self.lang, "upd_install")).color(Color32::from_rgb(11, 13, 20))).fill(accent());
            if ui.add(install).clicked() {
                match std::process::Command::new(&path).spawn() {
                    Ok(_) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(e) => push(&self.log, format!("✗ mise à jour : {e}")),
                }
            }
        }

        if let (Some(info), UpdateState::Idle) = (
            self.update_info.lock().unwrap().clone(),
            self.update_state.lock().unwrap().clone(),
        ) {
            ui.add_space(18.0);
            ui.strong(t(self.lang, "upd_section"));
            ui.label(tf(self.lang, "upd_available", &info.tag));
            if ui.add(egui::Button::new(RichText::new(t(self.lang, "btn_download")).color(Color32::from_rgb(11, 13, 20))).fill(accent())).clicked() {
                *self.update_state.lock().unwrap() = UpdateState::Downloading;
                download_update(info.clone(), self.data.clone(), self.update_state.clone());
            }
        }

        ui.add_space(18.0);
        ui.strong(t(self.lang, "custom_title"));
        ui.add_space(4.0);
        egui::Grid::new("custom_settings").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            ui.label(t(self.lang, "lbl_accent"));
            ui.horizontal(|ui| {
                let before = self.ui_accent;
                ui.color_edit_button_srgba(&mut self.ui_accent);
                if ui.small_button(t(self.lang, "btn_reset")).clicked() {
                    self.ui_accent = Color32::from_rgb(124, 122, 255);
                }
                if self.ui_accent != before {
                    self.save_client_id();
                }
            });
            ui.end_row();
            ui.label(t(self.lang, "lbl_zoom"));
            let zoom = ui.add(egui::Slider::new(&mut self.ui_zoom, 0.8..=1.5).step_by(0.05));
            if zoom.drag_stopped() || (zoom.changed() && !zoom.dragged()) {
                self.save_client_id();
            }
            ui.end_row();
            ui.label(t(self.lang, "lbl_sidebar"));
            ui.horizontal(|ui| {
                let before = self.sidebar_right;
                ui.radio_value(&mut self.sidebar_right, false, t(self.lang, "side_left"));
                ui.radio_value(&mut self.sidebar_right, true, t(self.lang, "side_right"));
                if self.sidebar_right != before {
                    self.save_client_id();
                }
            });
            ui.end_row();
            ui.label(t(self.lang, "lbl_bg"));
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.bg_custom)
                        .hint_text("/chemin/vers/image.png")
                        .desired_width(260.0),
                );
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button("Appliquer").clicked() || enter) && !self.bg_custom.trim().is_empty() {
                    self.bg_custom = self.bg_custom.trim().to_string();
                    match import_background(&self.data, Path::new(&self.bg_custom)) {
                        Ok(dest) => self.bg_custom = dest.to_string_lossy().into_owned(),
                        Err(e) => push(&self.log, format!("✗ fond d'écran : {e}")),
                    }
                    self.background = 9;
                    self.bg_index = None;
                    self.save_client_id();
                }
            });
            ui.end_row();
        });
        ui.weak(t(self.lang, "bg_drop_hint"));
        ui.add_space(8.0);
        ui.strong(t(self.lang, "bg_library"));
        let library = list_backgrounds(&self.data);
        if library.is_empty() {
            ui.weak(t(self.lang, "bg_empty"));
        }
        ui.horizontal_wrapped(|ui| {
            for path in &library {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let full = path.to_string_lossy().into_owned();
                let selected = self.background == 9 && self.bg_custom == full;
                if ui.selectable_label(selected, name).clicked() {
                    self.bg_custom = full;
                    self.background = 9;
                    self.bg_index = None;
                    self.save_client_id();
                }
            }
        });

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
                .selected_text(if self.background == 9 { "Image personnalisée" } else { BG_NAMES[self.background] })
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
        if cfg!(feature = "dev-tools") {
            ui.weak("Clé d'API gratuite à demander sur console.curseforge.com.");
            ui.horizontal(|ui| {
                ui.label("Clé :");
                ui.add(egui::TextEdit::singleline(&mut self.cf_key).password(true).desired_width(340.0));
                if icon_button(ui, Ico::Check, t(self.lang, "btn_save"), egui::Vec2::ZERO, true).clicked() {
                    *save_id = true;
                }
            });
        } else if self.cf_key.trim().is_empty() {
            ui.weak("CurseForge n'est pas disponible dans cette version.");
        } else {
            // Version publique : clé fournie par le projet, en lecture seule
            ui.weak("Clé fournie par le projet (lecture seule).");
            ui.horizontal(|ui| {
                ui.label("Clé :");
                ui.add_enabled(
                    false,
                    egui::TextEdit::singleline(&mut self.cf_key.clone()).password(!self.show_cf_key).desired_width(340.0),
                );
                ui.checkbox(&mut self.show_cf_key, "Afficher");
            });
        }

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
    /// Accueil : reprise des instances, raccourcis, et message de bienvenue si rien n'existe.
    fn home_view(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        running: &HashMap<String, u32>,
        actions: &mut Vec<Action>,
    ) {
        let lang = self.lang;
        let dark = ui.visuals().dark_mode;
        let card_fill = if dark { Color32::from_rgb(26, 30, 42) } else { Color32::WHITE };
        let card_stroke = ui.visuals().widgets.noninteractive.bg_stroke.color;

        ui.add_space(6.0);
        ui.heading(t(lang, "nav_home"));
        match &self.account {
            Some(name) => ui.weak(format!("Connecté en tant que {name}")),
            None => ui.weak("Hors ligne : connecte un compte Microsoft pour jouer en ligne."),
        };
        ui.add_space(18.0);

        if self.instances.is_empty() {
            egui::Frame::none()
                .fill(card_fill)
                .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                .rounding(egui::Rounding::same(14.0))
                .inner_margin(egui::Margin::same(22.0))
                .show(ui, |ui| {
                    ui.heading(t(lang, "home_welcome"));
                    ui.add_space(4.0);
                    ui.label(t(lang, "home_welcome_text"));
                    ui.add_space(14.0);
                    if primary_button(ui, &format!("+  {}", t(lang, "home_new")), egui::vec2(220.0, 38.0), !busy).clicked() {
                        self.create_open = true;
                    }
                });
            return;
        }

        section_label(ui, t(lang, "home_resume"));
        ui.add_space(4.0);
        // Les instances lancées récemment d'abord
        let mut instances = self.instances.clone();
        instances.sort_by(|a, b| b.last_played.cmp(&a.last_played).then_with(|| a.name.cmp(&b.name)));
        ui.horizontal_wrapped(|ui| {
            for inst in instances.iter().take(9) {
                let is_running = running.contains_key(&inst.name);
                // Carte de taille fixe (même dimension que les autres cartes de l'accueil)
                ui.allocate_ui_with_layout(
                    egui::vec2(262.0, 150.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| egui::Frame::none()
                    .fill(card_fill)
                    .stroke(egui::Stroke::new(1.0_f32, if is_running { accent() } else { card_stroke }))
                    .rounding(egui::Rounding::same(14.0))
                    .inner_margin(egui::Margin::same(14.0))
                    .show(ui, |ui| {
                        ui.set_width(230.0);
                        ui.set_min_height(122.0);
                        ui.horizontal(|ui| {
                            let loader_c = loader_color(&inst.loader);
                            let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot.center(), 5.0, loader_c);
                            ui.add(egui::Label::new(RichText::new(truncate(&inst.name, 22)).strong()).truncate());
                        });
                        ui.add(egui::Label::new(
                            RichText::new(truncate(&format!("{} · {}", inst.version, inst.loader_label()), 30)).weak(),
                        ).truncate());
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if is_running {
                                chip(ui, t(lang, "home_running"), tone(ui, true));
                                if icon_button(ui, Ico::Stop, t(lang, "btn_stop"), egui::vec2(104.0, 30.0), true).clicked() {
                                    actions.push(Action::Stop(inst.name.clone()));
                                }
                            } else if icon_button(ui, Ico::Play, t(lang, "btn_play"), egui::vec2(104.0, 30.0), !busy).clicked() {
                                #[allow(unused_mut)]
                                let mut args = vec!["launch".into(), inst.name.clone()];
                                #[cfg(feature = "dev-tools")]
                                if self.offline {
                                    args.push("--offline".into());
                                }
                                actions.push(Action::Launch(inst.name.clone(), args));
                            }
                            if ui.small_button("Ouvrir").clicked() {
                                self.selected = Some(inst.name.clone());
                                self.view = View::Instance;
                                self.tab = Tab::Play;
                                self.confirm_delete = false;
                                self.refresh_mods();
                            }
                        });
                    }),
                );
                ui.add_space(4.0);
            }
        });

        ui.add_space(22.0);
        section_label(ui, t(lang, "home_shortcuts"));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if icon_button(ui, Ico::Package, t(lang, "home_discover"), egui::vec2(230.0, 36.0), true).clicked() {
                self.view = View::Modpacks;
            }
            if icon_button(ui, Ico::Plus, t(lang, "home_new"), egui::vec2(200.0, 36.0), true).clicked() {
                self.create_open = true;
            }
            if icon_button(ui, Ico::Journal, t(lang, "home_journal"), egui::vec2(200.0, 36.0), true).clicked() {
                self.view = View::Journal;
            }
        });
    }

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

        ui.add_space(14.0);
        ui.strong("Comptes enregistrés");
        if self.accounts_list.is_empty() {
            ui.weak("Aucun compte enregistré.");
        }
        for name in self.accounts_list.clone() {
            let active = self.account.as_deref() == Some(name.as_str());
            ui.horizontal(|ui| {
                if active {
                    ui.colored_label(tone(ui, true), format!("● {name}  (actif)"));
                } else {
                    ui.label(format!("○ {name}"));
                }
                if !active && ui.add_enabled(!busy, egui::Button::new("Utiliser")).clicked() {
                    actions.push(Action::Cli(vec!["accounts".into(), "use".into(), name.clone()]));
                }
                if ui.add_enabled(!busy, egui::Button::new("Supprimer")).clicked() {
                    actions.push(Action::Cli(vec!["accounts".into(), "remove".into(), name.clone()]));
                }
            });
        }
        ui.add_space(6.0);
        if ui.add_enabled(!busy && !self.login_active, egui::Button::new("Ajouter un compte")).clicked() {
            *save_id = true;
            actions.push(Action::Cli(vec!["login".into()]));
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

        let mut wants_more = false;
        let scroll = egui::ScrollArea::vertical()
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
                if !hits.is_empty() {
                    let done = self.mods_exhausted.load(Ordering::SeqCst);
                    if done {
                        ui.vertical_centered(|ui| ui.weak("Fin des résultats"));
                    } else if loading {
                        ui.vertical_centered(|ui| ui.spinner());
                    } else {
                        ui.vertical_centered(|ui| {
                            if ui.button("Charger plus de mods").clicked() {
                                wants_more = true;
                            }
                        });
                    }
                }
            });
        // Chargement suivant : sur demande, ou quand l'utilisateur atteint le bas d'une liste
        // qui dépasse l'écran (une première page courte ne se complète pas toute seule)
        let loading_now = self.mod_busy.load(Ordering::SeqCst);
        let done_now = self.mods_exhausted.load(Ordering::SeqCst);
        let overflow = scroll.content_size.y > scroll.inner_rect.height() + 1.0;
        let near_bottom = scroll.state.offset.y + scroll.inner_rect.height() >= scroll.content_size.y - 200.0;
        if (wants_more || (overflow && near_bottom)) && !loading_now && !done_now && !hits.is_empty() {
            *search_in = Some((inst.name.clone(), true));
        }
    }

    /// Une carte de mod : icône, titre, auteur, téléchargements, actions.
    fn mod_card(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>, inst: &InstanceInfo, hit: &ModHit) {
        let installed = self.installed_ids.contains(&hit.project_id);
        let tex = self.texture(hit.icon_url.as_deref());
        card_frame(ui, |ui| {
            // Colonne explicite : le contenu de la carte ne suit pas la disposition horizontale de la grille
            ui.vertical(|ui| {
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
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.installed_filter)
                    .hint_text("Rechercher un mod installé…")
                    .desired_width(300.0),
            );
            if ui.add_enabled(!busy, egui::Button::new("Mettre à jour les mods")).clicked() {
                actions.push(Action::Cli(vec!["mods".into(), "update".into(), inst.name.clone()]));
            }
        });
        ui.add_space(6.0);
        let q = self.installed_filter.trim().to_lowercase();
        let shown: Vec<String> = self
            .installed_mods
            .iter()
            .filter(|f| q.is_empty() || f.to_lowercase().contains(&q))
            .cloned()
            .collect();
        if shown.is_empty() {
            ui.weak("Aucun mod ne correspond à la recherche.");
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("installed")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for file in shown {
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
                    if hit.project_id.starts_with("cf:") {
                        ui.hyperlink_to("Voir sur CurseForge", format!("https://www.curseforge.com/minecraft/mc-mods/{}", hit.slug));
                    } else {
                        ui.hyperlink_to("Voir sur Modrinth", format!("https://modrinth.com/mod/{}", hit.slug));
                    }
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
                            ui.add(egui::Image::new(&t).max_width(ui.available_width()).rounding(9.0));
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
            ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(size, size)).rounding(9.0));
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
                        last_played: v["last_played"].as_u64().unwrap_or(0),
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
    // Version publique : la clé intégrée seulement, jamais affichée ni modifiable.
    if cfg!(not(feature = "dev-tools")) {
        return option_env!("CRISMILAUNCHER_CF_KEY").map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    }
    if let Some(k) = option_env!("CRISMILAUNCHER_CF_KEY").map(str::trim).filter(|k| !k.is_empty()) {
        return Some(k.to_string());
    }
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

/// Valeur d'une clé de config.json.
fn read_cfg_value(data: &Path, key: &str) -> Option<serde_json::Value> {
    let raw = std::fs::read(data.join("config.json")).ok()?;
    serde_json::from_slice::<serde_json::Value>(&raw).ok()?.get(key).cloned()
}

/// Couleur d'accent enregistrée au format #rrggbb.
fn read_accent(data: &Path) -> Option<Color32> {
    let hex = read_cfg_value(data, "accent")?.as_str()?.trim_start_matches('#').to_string();
    if hex.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(&hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn read_background(data: &Path) -> Option<usize> {
    std::fs::read(data.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .and_then(|v| v["background"].as_u64().map(|n| n as usize))
        // Les fonds intégrés (0 à 8) et l'image personnalisée (9)
        .filter(|n| *n < BG_NAMES.len() || *n == 9)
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
/// Recherche de resource packs ou shader packs (en arrière-plan).
fn search_packs(cli: PathBuf, kind: &'static str, query: String, mc: String, cf: bool, store: Shared<SearchResult>, busy: Arc<AtomicBool>) {
    busy.store(true, Ordering::SeqCst);
    thread::spawn(move || {
        let mut args = vec!["packs".to_string(), "search".into(), kind.into(), query.clone(), "--mc".into(), mc.clone(), "--json".into()];
        if cf {
            args.extend(["--source".to_string(), "curseforge".to_string()]);
        }
        let out = Command::new(&cli).args(&args).output();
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

/// Liste les packs installés d'une instance (en arrière-plan).
fn fetch_installed(cli: PathBuf, instance: String, kind: String, store: Shared<(String, Vec<String>)>) {
    thread::spawn(move || {
        let key = format!("{instance}|{kind}");
        let names: Vec<String> = Command::new(&cli)
            .args(["packs", "list", instance.as_str(), kind.as_str(), "--json"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| serde_json::from_slice(&o.stdout).ok())
            .unwrap_or_default();
        *store.lock().unwrap() = (key, names);
    });
}

const LOGO_PNG: &[u8] = include_bytes!("../../assets/crismilauncher.png");

/// Charge la mascotte en texture pour l'afficher dans la barre supérieure.
fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(LOGO_PNG).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("logo", color, egui::TextureOptions::LINEAR))
}

/// Parties numériques d'une version : « v0.10.1-rc1 » -> [0, 10, 1].
fn version_parts(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u64>().unwrap_or(0))
        .collect()
}

/// `tag` est-elle plus récente que `current` ?
fn is_newer(tag: &str, current: &str) -> bool {
    let (a, b) = (version_parts(tag), version_parts(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// Nom exact de l'installeur de ce système (exclut .sha256, .zip, sources...).
fn installer_matches(name: &str) -> bool {
    if cfg!(windows) {
        name.starts_with("CrismiLauncher-Setup-windows") && name.ends_with(".exe")
    } else {
        name.starts_with("CrismiLauncher-Setup-linux") && !name.contains('.')
    }
}

/// Dossier de téléchargement d'une version : data/updates/<tag>/ (une version ne peut pas en remplacer une autre).
fn update_dir(data: &Path, tag: &str) -> PathBuf {
    let safe: String = tag.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    data.join("updates").join(safe)
}

/// Chemin final de l'installeur téléchargé (existe seulement après vérification).
fn update_path(data: &Path, info: &UpdateInfo) -> PathBuf {
    update_dir(data, &info.tag).join(&info.name)
}

/// Interroge la dernière release en arrière-plan. Silencieux en cas d'échec (hors ligne, limite de l'API).
fn check_for_update(slot: Arc<Mutex<Option<UpdateInfo>>>) {
    thread::spawn(move || {
        let api = std::env::var("CRISMILAUNCHER_UPDATE_API").unwrap_or_else(|_| {
            "https://api.github.com/repos/crismiqui07-hash/CrismiLauncher/releases/latest".to_string()
        });
        let Ok(client) = reqwest::blocking::Client::builder()
            .user_agent("crismilauncher")
            .timeout(Duration::from_secs(15))
            .build()
        else {
            return;
        };
        let Ok(resp) = client.get(&api).send() else { return };
        let Ok(json) = resp.json::<serde_json::Value>() else { return };
        let Some(tag) = json["tag_name"].as_str() else { return };
        if !is_newer(tag, app_version()) {
            *slot.lock().unwrap() = None;
            return;
        }
        let Some(asset) = json["assets"]
            .as_array()
            .and_then(|a| a.iter().find(|x| installer_matches(x["name"].as_str().unwrap_or(""))))
        else {
            return;
        };
        let (Some(name), Some(url)) = (asset["name"].as_str(), asset["browser_download_url"].as_str()) else {
            return;
        };
        // Empreinte SHA-256 publiée par GitHub (« sha256:… »), si elle existe
        let digest = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(|h| h.to_lowercase());
        *slot.lock().unwrap() = Some(UpdateInfo {
            tag: tag.to_string(),
            url: url.to_string(),
            name: name.to_string(),
            digest,
        });
    });
}

/// Télécharge l'installeur dans son dossier de version. Le fichier final n'apparaît qu'après vérification.
fn download_update(info: UpdateInfo, data: PathBuf, state: Arc<Mutex<UpdateState>>) {
    thread::spawn(move || {
        let result: Result<PathBuf, String> = (|| {
            use sha2::{Digest, Sha256};
            let client = reqwest::blocking::Client::builder()
                .user_agent("crismilauncher")
                .timeout(Duration::from_secs(900))
                .build()
                .map_err(|e| e.to_string())?;
            let bytes = client
                .get(&info.url)
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.bytes())
                .map_err(|e| format!("téléchargement impossible : {e}"))?;
            if let Some(expected) = &info.digest {
                let actual = format!("{:x}", Sha256::digest(&bytes));
                if &actual != expected {
                    return Err("empreinte SHA-256 incorrecte : téléchargement rejeté".to_string());
                }
            }
            let dir = update_dir(&data, &info.tag);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let part = dir.join(format!("{}.part", info.name));
            let path = dir.join(&info.name);
            std::fs::write(&part, &bytes).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
            std::fs::rename(&part, &path).map_err(|e| e.to_string())?;
            // Une seule version téléchargée à la fois : on supprime les autres
            if let Ok(entries) = std::fs::read_dir(data.join("updates")) {
                for e in entries.flatten() {
                    if e.path() != dir && e.path().is_dir() {
                        let _ = std::fs::remove_dir_all(e.path());
                    }
                }
            }
            Ok(path)
        })();
        *state.lock().unwrap() = match result {
            Ok(path) => UpdateState::Ready(path),
            Err(e) => UpdateState::Failed(e),
        };
    });
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn comparaison_des_versions() {
        assert!(is_newer("v0.2.8", "0.2.7"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("v0.2.7", "0.2.7"));
        assert!(!is_newer("0.2.6", "0.2.7"));
        assert!(is_newer("v0.3.0-rc1", "0.2.9"));
    }

    #[test]
    fn installeur_exact() {
        if cfg!(windows) {
            assert!(installer_matches("CrismiLauncher-Setup-windows-x86_64.exe"));
            assert!(!installer_matches("CrismiLauncher-Setup-windows-x86_64.exe.sha256"));
        } else {
            assert!(installer_matches("CrismiLauncher-Setup-linux-x86_64"));
            assert!(!installer_matches("CrismiLauncher-Setup-linux-x86_64.sha256"));
            assert!(!installer_matches("CrismiLauncher-installateurs.zip"));
        }
    }
}

/// Ouvre une adresse dans le navigateur par défaut.
fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(not(target_os = "windows"))]
    let _ = Command::new("xdg-open").arg(url).spawn();
}

/// Fichier d'export par défaut : ~/Téléchargements/<nom>.crismipack.
fn default_export_path(name: &str) -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    let fr = home.join("Téléchargements");
    let dir = if fr.exists() { fr } else { home.join("Downloads") };
    dir.join(format!("{name}.crismipack"))
}

/// Horodatage (secondes Unix, UTC) lisible : « 29/12/2026 14:05 ».
fn fmt_time(ts: &str) -> String {
    let secs: i64 = ts.parse().unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Conversion jour → date civile (algorithme de Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{:02}/{:02}/{} {:02}:{:02}", d, m, y, rem / 3600, (rem % 3600) / 60)
}

/// Journal d'un serveur : sorties de son dernier démarrage.
fn server_journal(ui: &mut egui::Ui, lang: Lang, data: &Path, name: &str) {
    egui::CollapsingHeader::new(t(lang, "srv_journal"))
        .id_salt(format!("srv-journal-{name}"))
        .show(ui, |ui| {
            let text = std::fs::read_to_string(data.join("servers").join(name).join("logs").join("latest.log")).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            if lines.is_empty() {
                ui.weak(t(lang, "srv_log_empty"));
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt(format!("srv-log-{name}"))
                .max_height(220.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in lines.iter().rev().take(400).collect::<Vec<_>>().into_iter().rev() {
                        ui.label(RichText::new(*line).monospace().color(log_color(ui, line)));
                    }
                });
        });
}

/// Fonds d'écran de la bibliothèque (data/backgrounds/).
fn list_backgrounds(data: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(data.join("backgrounds"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .map(|x| matches!(x.to_string_lossy().to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp"))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// Copie une image dans la bibliothèque des fonds et renvoie le chemin de la copie.
fn import_background(data: &Path, src: &Path) -> Result<PathBuf, String> {
    let ext = src.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        return Err("format non pris en charge (PNG, JPG ou WebP)".to_string());
    }
    let name = src.file_name().ok_or("nom de fichier invalide")?;
    let dir = data.join("backgrounds");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(name);
    if dest != src {
        std::fs::copy(src, &dest).map_err(|e| format!("copie impossible : {e}"))?;
    }
    Ok(dest)
}

/// Serveurs lus depuis servers/*/server.json : (nom, type, version).
fn read_servers(data: &Path) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = std::fs::read_dir(data.join("servers"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| std::fs::read(e.path().join("server.json")).ok())
                .filter_map(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
                .map(|v| {
                    (
                        v["name"].as_str().unwrap_or_default().to_string(),
                        v["kind"].as_str().unwrap_or_default().to_string(),
                        v["mc"].as_str().unwrap_or_default().to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

/// Jars OptiFine présents dans le dossier Téléchargements, les plus récents d'abord.
fn find_optifine_jars() -> Vec<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default();
    let Ok(entries) = std::fs::read_dir(home.join("Downloads")) else {
        return Vec::new();
    };
    let mut jars: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            name.contains("optifine") && name.ends_with(".jar")
        })
        .filter_map(|p| p.metadata().ok().and_then(|m| m.modified().ok()).map(|t| (t, p)))
        .collect();
    jars.sort_by(|a, b| b.0.cmp(&a.0));
    jars.into_iter().take(10).map(|(_, p)| p).collect()
}

/// Ouvre un dossier dans le gestionnaire de fichiers du système.
fn open_folder(path: &Path) {
    #[cfg(target_os = "windows")]
    let _ = Command::new("explorer").arg(path).spawn();
    #[cfg(not(target_os = "windows"))]
    let _ = Command::new("xdg-open").arg(path).spawn();
}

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
    exhausted: Arc<AtomicBool>,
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
        if let Ok(hits) = &result {
            exhausted.store(hits.len() < PAGE as usize, Ordering::SeqCst);
        }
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
            // Même User-Agent que le CLI, délai borné, et refus explicite des réponses d'erreur
            // (sinon une page HTML d'erreur serait décodée comme image et l'icône resterait vide).
            let client = reqwest::blocking::Client::builder()
                .user_agent("crismilauncher/0.1")
                .timeout(Duration::from_secs(15))
                .build()
                .ok()?;
            let bytes = client.get(&url).send().ok()?.error_for_status().ok()?.bytes().ok()?;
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
/// Demande au CLI les loaders compatibles avec une version de Minecraft (en arrière-plan).
fn fetch_loader_options(cli: PathBuf, mc: String, store: Shared<Option<CrOpts>>) {
    thread::spawn(move || {
        let mut loaders: Vec<(String, Vec<String>)> = Vec::new();
        let mut errors: Vec<(String, String)> = Vec::new();
        match Command::new(&cli).args(["loaders", mc.as_str()]).output() {
            Ok(o) if o.status.success() => match serde_json::from_slice::<Vec<serde_json::Value>>(&o.stdout) {
                Ok(list) => {
                    for e in &list {
                        let Some(name) = e["loader"].as_str() else { continue };
                        let versions: Vec<String> = e["versions"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                            .unwrap_or_default();
                        if let Some(err) = e["error"].as_str() {
                            errors.push((name.to_string(), err.to_string()));
                        }
                        loaders.push((name.to_string(), versions));
                    }
                }
                Err(e) => errors.push(("*".into(), format!("réponse illisible : {e}"))),
            },
            Ok(o) => errors.push(("*".into(), String::from_utf8_lossy(&o.stderr).trim().to_string())),
            Err(e) => errors.push(("*".into(), format!("impossible de lancer le CLI : {e}"))),
        }
        *store.lock().unwrap() = Some((mc, loaders, errors));
    });
}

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
/// Ajoute une ligne au journal de l'instance (fichier logs/latest.log).
fn append_instance_log(file: &Path, line: &str) {
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "{line}");
    }
}

fn run_launch(cli: PathBuf, args: Vec<String>, name: String, log: Log, running: Running, file: PathBuf) {
    thread::spawn(move || {
        let say = |msg: String| {
            append_instance_log(&file, &msg);
            push(&log, msg);
        };
        say(format!("$ crismilauncher {}", args.join(" ")));
        let mut cmd = Command::new(&cli);
        cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Sous Unix, le CLI a son propre groupe : l'arrêt atteint aussi Java
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        match cmd.spawn() {
            Ok(mut child) => {
                running.lock().unwrap().insert(name.clone(), child.id());
                let out = child.stdout.take().expect("stdout piped");
                let err = child.stderr.take().expect("stderr piped");
                let (l1, l2) = (log.clone(), log.clone());
                let (f1, f2) = (file.clone(), file.clone());
                let h1 = thread::spawn(move || read_lines_to(out, l1, f1));
                let h2 = thread::spawn(move || read_lines_to(err, l2, f2));
                let status = child.wait();
                let _ = h1.join();
                let _ = h2.join();
                running.lock().unwrap().remove(&name);
                say(match status {
                    Ok(s) if s.success() => "✓ partie terminée".to_string(),
                    Ok(s) => format!("■ partie arrêtée ({s})"),
                    Err(e) => format!("✗ {e}"),
                });
            }
            Err(e) => say(format!("✗ impossible de lancer le CLI : {e}")),
        }
    });
}

/// Lit la sortie d'un processus : chaque ligne va au journal global et au journal de l'instance.
fn read_lines_to<R: Read>(reader: R, log: Log, file: PathBuf) {
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
        append_instance_log(&file, &line);
        push(&log, line);
    }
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
    Home,
    Puzzle,
    Cube,
    Package,
    Journal,
}

/// Fichier d'icône embarqué pour chaque action. Icônes Material Design Icons
/// (Apache 2.0, voir assets/icons/NOTICE.txt), rendues en blanc puis teintées au dessin.
fn icon_bytes(kind: Ico) -> (&'static str, &'static [u8]) {
    match kind {
        Ico::Play => ("play", include_bytes!("../../assets/icons/play.png")),
        Ico::Stop => ("stop", include_bytes!("../../assets/icons/stop.png")),
        Ico::Gear => ("gear", include_bytes!("../../assets/icons/gear.png")),
        Ico::User => ("user", include_bytes!("../../assets/icons/user.png")),
        Ico::Plus => ("plus", include_bytes!("../../assets/icons/plus.png")),
        Ico::Download => ("download", include_bytes!("../../assets/icons/download.png")),
        Ico::Trash => ("trash", include_bytes!("../../assets/icons/trash.png")),
        Ico::Refresh => ("refresh", include_bytes!("../../assets/icons/refresh.png")),
        Ico::Folder => ("folder", include_bytes!("../../assets/icons/folder.png")),
        Ico::Search => ("search", include_bytes!("../../assets/icons/search.png")),
        Ico::Edit => ("edit", include_bytes!("../../assets/icons/edit.png")),
        Ico::Check => ("check", include_bytes!("../../assets/icons/check.png")),
        Ico::Info => ("info", include_bytes!("../../assets/icons/info.png")),
        Ico::Image => ("image", include_bytes!("../../assets/icons/image.png")),
        Ico::Copy => ("copy", include_bytes!("../../assets/icons/copy.png")),
        Ico::Home => ("home", include_bytes!("../../assets/icons/home.png")),
        Ico::Puzzle => ("puzzle", include_bytes!("../../assets/icons/puzzle.png")),
        Ico::Cube => ("cube", include_bytes!("../../assets/icons/cube.png")),
        Ico::Package => ("package", include_bytes!("../../assets/icons/package.png")),
        Ico::Journal => ("journal", include_bytes!("../../assets/icons/journal.png")),
    }
}

/// Texture d'une icône, décodée une seule fois et conservée dans le contexte egui.
fn icon_texture(ctx: &egui::Context, kind: Ico) -> egui::TextureHandle {
    let (name, bytes) = icon_bytes(kind);
    let id = egui::Id::new("crisml_icon_cache");
    let cached: Option<HashMap<&'static str, egui::TextureHandle>> = ctx.data(|d| d.get_temp(id));
    if let Some(tex) = cached.as_ref().and_then(|m| m.get(name)) {
        return tex.clone();
    }
    let img = image::load_from_memory(bytes).expect("icône embarquée valide").to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let tex = ctx.load_texture(format!("icon-{name}"), color, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| {
        let mut map: HashMap<&'static str, egui::TextureHandle> = d.get_temp(id).unwrap_or_default();
        map.insert(name, tex.clone());
        d.insert_temp(id, map);
    });
    tex
}

/// Dessine une icône centrée sur `c`, de demi-taille `s`, teintée avec `col`.
fn draw_icon(p: &egui::Painter, kind: Ico, c: Pos2, s: f32, col: Color32) {
    let tex = icon_texture(p.ctx(), kind);
    let rect = egui::Rect::from_center_size(c, egui::vec2(s * 2.0, s * 2.0));
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    p.image(tex.id(), rect, uv, col);
}

/// Bouton avec icône à l'intérieur : l'icône est peinte à gauche du bouton, dans un espace réservé.
fn icon_button(ui: &mut egui::Ui, kind: Ico, text: &str, size: egui::Vec2, enabled: bool) -> egui::Response {
    let padded = format!("      {text}");
    let resp = ui.add_enabled(enabled, egui::Button::new(padded).min_size(size));
    let col = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
    draw_icon(ui.painter(), kind, egui::pos2(resp.rect.left() + 17.0, resp.rect.center().y), 8.0, col);
    resp
}

/// Entrée de navigation avec icône dans une zone dédiée.
#[allow(dead_code)]
fn icon_select(ui: &mut egui::Ui, kind: Ico, text: &str, selected: bool) -> egui::Response {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        let col = ui.visuals().text_color();
        draw_icon(ui.painter(), kind, rect.center(), 10.5, col);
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

/// Instance dans la liste : carte arrondie avec icône, nom, et version + loader.
fn list_item(
    ui: &mut egui::Ui,
    loader: &str,
    icon: Option<&egui::TextureHandle>,
    selected: bool,
    text: RichText,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 54.0), egui::Sense::click());
    let id = ui.id().with(("inst", loader, resp.rect.min.y as i32));
    let hov = ui.ctx().animate_bool_with_time(id.with("hov"), resp.hovered(), 0.12);
    let sel = if selected { 1.0 } else { 0.0 };
    let dark = ui.visuals().dark_mode;
    let (base_fill, _) = if dark {
        (Color32::from_rgb(26, 30, 42), Color32::from_rgb(36, 41, 58))
    } else {
        (Color32::from_rgb(255, 255, 255), Color32::from_rgb(216, 220, 234))
    };
    let mut fill = base_fill;
    if hov > 0.0 {
        fill = lerp_color(fill, base_fill.gamma_multiply(1.25), hov);
    }
    if sel > 0.0 {
        fill = lerp_color(fill, accent().gamma_multiply(if dark { 0.30 } else { 0.22 }), sel);
    }
    ui.painter().rect(
        rect.shrink(1.0),
        12.0,
        fill,
        egui::Stroke::new(1.0_f32, if selected { accent() } else { ui.visuals().widgets.noninteractive.bg_stroke.color }),
    );
    let loader_c = loader_color(loader);
    let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + 30.0, rect.center().y), egui::vec2(34.0, 34.0));
    match icon {
        Some(t) => {
            egui::Image::new(t).rounding(9.0).paint_at(ui, icon_rect);
        }
        None => {
            ui.painter().rect_filled(icon_rect, 9.0, loader_c.gamma_multiply(0.25));
            ui.painter().circle_filled(icon_rect.center(), 6.0, loader_c);
        }
    }
    let text_left = icon_rect.right() + 10.0;
    let text_col = ui.visuals().strong_text_color();
    let title = text.text().split('\n').next().unwrap_or_default().trim_start_matches("● ").to_string();
    let subtitle = text.text().split('\n').nth(1).unwrap_or_default().to_string();
    ui.painter().text(
        egui::pos2(text_left, rect.top() + 17.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::new(14.5, egui::FontFamily::Name("medium".into())),
        text_col,
    );
    ui.painter().text(
        egui::pos2(text_left, rect.top() + 37.0),
        egui::Align2::LEFT_CENTER,
        subtitle,
        egui::FontId::new(12.0, egui::FontFamily::Proportional),
        ui.visuals().weak_text_color(),
    );
    resp
}

/// Dimensions communes à toutes les cartes de mods et de modpacks.
const CARD_W: f32 = 280.0;
const CARD_H: f32 = 200.0;

/// Carte à taille fixe : chaque carte occupe exactement CARD_W × CARD_H, quel que soit son contenu.
fn card_frame(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(CARD_W, CARD_H),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                // La marge interne du cadre et son liseré prennent environ 14 px
                ui.set_min_size(egui::vec2(CARD_W - 14.0, CARD_H - 14.0));
                ui.set_max_size(egui::vec2(CARD_W - 14.0, CARD_H - 14.0));
                add(ui);
            });
        },
    );
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), 255)
}

/// Bouton « actualiser » dessiné.
fn refresh_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 22.0), egui::Sense::click());
    let col = ui.visuals().text_color();
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    draw_icon(ui.painter(), Ico::Refresh, rect.center(), 10.5, col);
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
        draw_icon(ui.painter(), kind, rect.center(), 10.5, col);
        ui.label(text);
    });
}

impl App {
    /// Liste des modpacks : recherche et cartes.
    fn modpacks_view(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        results: &SearchResult,
        actions: &mut Vec<Action>,
        search: &mut bool,
        more: &mut bool,
    ) {
        if self.mp_loaded_src != self.mp_source {
            self.mp_loaded_src = self.mp_source;
            self.mp_offset = 0;
            self.mp_exhausted.store(false, Ordering::SeqCst);
            *self.mp_results.lock().unwrap() = None;
            self.mp_busy.store(true, Ordering::SeqCst);
            search_modpacks(
                self.cli.clone(),
                self.mp_query.trim().to_string(),
                self.mp_source == 1,
                0,
                false,
                self.mp_results.clone(),
                self.mp_busy.clone(),
                self.mp_exhausted.clone(),
            );
        }
        ui.heading(t(self.lang, "nav_modpacks"));
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.import_path)
                    .hint_text("Fichier .crismipack, .mrpack ou modpack CurseForge (.zip)")
                    .desired_width(420.0),
            );
            let ready = !busy && !self.import_path.trim().is_empty();
            if ui.add_enabled(ready, egui::Button::new("Importer un fichier")).clicked() {
                actions.push(Action::Cli(vec!["instances".into(), "import".into(), self.import_path.trim().to_string()]));
            }
        });
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.mp_source, 0, "Modrinth");
            ui.selectable_value(&mut self.mp_source, 1, "CurseForge");
        });
        icon_label(
            ui,
            Ico::Info,
            if self.mp_source == 1 {
                "Modpacks CurseForge prêts à jouer. Chaque modpack crée sa propre instance."
            } else {
                "Ensembles de mods prêts à jouer, depuis Modrinth. Chaque modpack crée sa propre instance."
            },
        );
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
        let mut wants_more = false;
        let scroll = egui::ScrollArea::vertical()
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
                if !hits.is_empty() {
                    let loading = self.mp_busy.load(Ordering::SeqCst);
                    let done = self.mp_exhausted.load(Ordering::SeqCst);
                    if done {
                        ui.vertical_centered(|ui| ui.weak("Fin des résultats"));
                    } else if loading {
                        ui.vertical_centered(|ui| ui.spinner());
                    } else {
                        ui.vertical_centered(|ui| {
                            if ui.button("Charger plus de modpacks").clicked() {
                                wants_more = true;
                            }
                        });
                    }
                }
            });
        let loading_now = self.mp_busy.load(Ordering::SeqCst);
        let done_now = self.mp_exhausted.load(Ordering::SeqCst);
        let overflow = scroll.content_size.y > scroll.inner_rect.height() + 1.0;
        let near_bottom = scroll.state.offset.y + scroll.inner_rect.height() >= scroll.content_size.y - 200.0;
        if (wants_more || (overflow && near_bottom)) && !loading_now && !done_now && !hits.is_empty() {
            *more = true;
        }
    }

    /// Une carte de modpack : icône, titre, téléchargements, actions.
    fn modpack_card(&mut self, ui: &mut egui::Ui, busy: bool, actions: &mut Vec<Action>, hit: &ModHit) {
        let tex = self.texture(hit.icon_url.as_deref());
        card_frame(ui, |ui| {
            ui.vertical(|ui| {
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
                    if hit.project_id.starts_with("cf:") {
                        ui.hyperlink_to("Voir sur CurseForge", format!("https://www.curseforge.com/minecraft/modpacks/{}", hit.slug));
                    } else {
                        ui.hyperlink_to("Voir sur Modrinth", format!("https://modrinth.com/modpack/{}", hit.slug));
                    }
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
fn search_modpacks(
    cli: PathBuf,
    query: String,
    cf: bool,
    offset: u32,
    append: bool,
    store: Shared<SearchResult>,
    busy: Arc<AtomicBool>,
    exhausted: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        let mut args = vec!["modpack".to_string(), "search".into(), query.clone(), "--json".into(), "--offset".into(), offset.to_string()];
        if cf {
            args.extend(["--source".to_string(), "curseforge".to_string()]);
        }
        let out = Command::new(&cli).args(&args).output();
        let result = match out {
            Ok(o) if o.status.success() => {
                serde_json::from_slice::<Vec<ModHit>>(&o.stdout).map_err(|e| format!("réponse illisible : {e}"))
            }
            Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
            Err(e) => Err(format!("impossible de lancer le CLI : {e}")),
        };
        if let Ok(hits) = &result {
            exhausted.store(hits.len() < PAGE as usize, Ordering::SeqCst);
        }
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
        let mc = self.cr_version.trim().to_string();
        let already = self.cr_opts.lock().unwrap().as_ref().is_some_and(|(m, ..)| *m == mc);
        // Une seule requête par version : sans cette garde, une process CLI serait lancée à chaque
        // frame tant que la réponse n'arrive pas, jusqu'à épuiser les descripteurs de fichiers.
        if !mc.is_empty() && !already && self.cr_requested != mc {
            self.cr_requested = mc.clone();
            fetch_loader_options(self.cli.clone(), mc, self.cr_opts.clone());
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
                        // Options chargées pour la version choisie (ignorées si elles sont périmées)
                        let snapshot = self
                            .cr_opts
                            .lock()
                            .unwrap()
                            .clone()
                            .filter(|(m, ..)| *m == self.cr_version.trim());
                        let errors: Vec<(String, String)> = snapshot.as_ref().map(|(_, _, e)| e.clone()).unwrap_or_default();
                        let loaded: Option<Vec<(String, Vec<String>)>> = snapshot.map(|(_, o, _)| o);
                        if !errors.is_empty() {
                            // Erreur de connexion ou de service : on le dit, et on propose de réessayer
                            let message = errors
                                .iter()
                                .find(|(n, _)| n == "*")
                                .or(errors.first())
                                .map(|(_, m)| truncate(m, 90))
                                .unwrap_or_default();
                            ui.colored_label(RED, format!("Impossible de charger les loaders : {message}"));
                            if ui.button("Réessayer").clicked() {
                                *self.cr_opts.lock().unwrap() = None;
                                self.cr_requested.clear();
                            }
                            ui.add_space(4.0);
                        }
                        let versions_of = |name: &str| -> Vec<String> {
                            loaded
                                .as_ref()
                                .and_then(|o| o.iter().find(|(n, _)| n == name))
                                .map(|(_, v)| v.clone())
                                .unwrap_or_default()
                        };
                        if loaded.is_none() && !self.cr_version.trim().is_empty() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.weak("Recherche des loaders compatibles…");
                            });
                        }
                        // Un loader indisponible pour cette version revient à Vanilla
                        if loaded.is_some() && LOADERS[self.cr_loader] != "vanilla" && versions_of(LOADERS[self.cr_loader]).is_empty() {
                            self.cr_loader = 0;
                            self.cr_loader_version.clear();
                        }
                        for (i, l) in LOADERS.iter().enumerate() {
                            let available = loaded.is_some() && (*l == "vanilla" || !versions_of(l).is_empty());
                            let count = versions_of(l).len();
                            ui.horizontal(|ui| {
                                if ui.add_enabled(available, egui::RadioButton::new(self.cr_loader == i, *l)).clicked() {
                                    self.cr_loader = i;
                                    self.cr_loader_version.clear();
                                }
                                if loaded.is_some() {
                                    if let Some((_, msg)) = errors.iter().find(|(n, _)| n == l) {
                                        ui.colored_label(RED, format!("erreur : {}", truncate(msg, 60)));
                                    } else if !available {
                                        ui.weak("indisponible pour cette version");
                                    } else if *l != "vanilla" {
                                        ui.weak(format!("{count} versions"));
                                    }
                                }
                            });
                        }
                        ui.add_space(8.0);
                        let current = LOADERS[self.cr_loader];
                        if current != "vanilla" {
                            let versions = versions_of(current);
                            // Version la plus récente par défaut, ou si la précédente n'existe plus
                            if !versions.contains(&self.cr_loader_version) {
                                self.cr_loader_version = versions.first().cloned().unwrap_or_default();
                            }
                            ui.label(t(self.lang, "create_loader_version"));
                            egui::ComboBox::from_id_salt("cr_loader_version")
                                .selected_text(self.cr_loader_version.clone())
                                .width(240.0)
                                .show_ui(ui, |ui| {
                                    for v in &versions {
                                        ui.selectable_value(&mut self.cr_loader_version, v.clone(), v);
                                    }
                                });
                            ui.add_space(8.0);
                        }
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
                        let loader_ready = LOADERS[self.cr_loader] == "vanilla" || !self.cr_loader_version.trim().is_empty();
                        let ready = !busy
                            && !self.cr_version.trim().is_empty()
                            && !self.cr_name.trim().is_empty()
                            && loader_ready
                            && self.cr_opts.lock().unwrap().is_some();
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

/// Entrée de la barre latérale : icône, libellé, survol et sélection animés.
fn nav_item(ui: &mut egui::Ui, kind: Ico, text: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
    let id = ui.id().with(text);
    let sel = ui.ctx().animate_bool_with_time(id.with("sel"), selected, 0.2);
    let hov = ui.ctx().animate_bool_with_time(id.with("hov"), resp.hovered(), 0.12);
    let dark = ui.visuals().dark_mode;
    let bg_alpha = (sel * (if dark { 46.0 } else { 40.0 }) + hov * (if dark { 18.0 } else { 14.0 })).min(255.0) as u8;
    if bg_alpha > 0 {
        ui.painter().rect_filled(
            rect.shrink2(egui::vec2(0.0, 1.0)),
            10.0,
            Color32::from_rgba_unmultiplied(accent().r(), accent().g(), accent().b(), bg_alpha),
        );
    }
    if sel > 0.01 {
        let bar = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 2.0, rect.center().y),
            egui::vec2(3.0, 18.0 * sel),
        );
        ui.painter().rect_filled(bar, 2.0, accent());
    }
    let icon_col = if sel > 0.5 { accent() } else { ui.visuals().weak_text_color() };
    draw_icon(ui.painter(), kind, egui::pos2(rect.left() + 20.0, rect.center().y), 10.0, icon_col);
    let text_col = if sel > 0.5 { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
    ui.painter().text(
        egui::pos2(rect.left() + 38.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::new(14.5, egui::FontFamily::Name("medium".into())),
        text_col,
    );
    resp
}

/// Petite étiquette de section (Instances, Découvrir, Compte…), discrète et espacée.
fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0)
            .color(ui.visuals().weak_text_color())
            .family(egui::FontFamily::Name("medium".into())),
    );
    ui.add_space(2.0);
}

/// Pastille colorée (statut, loader…).
fn chip(ui: &mut egui::Ui, text: impl Into<String>, color: Color32) {
    let text = text.into();
    let font = egui::FontId::new(11.5, egui::FontFamily::Name("medium".into()));
    let galley = ui.painter().layout_no_wrap(text, font, color);
    let size = galley.size() + egui::vec2(16.0, 6.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        egui::Rounding::same(rect.height() / 2.0),
        color.gamma_multiply(0.16),
    );
    ui.painter().galley(rect.left_top() + egui::vec2(8.0, 3.0), galley, color);
}

/// Bouton principal : remplissage accent, texte clair, coins bien arrondis.
fn primary_button(ui: &mut egui::Ui, text: &str, size: egui::Vec2, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let hov = if enabled { ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), 0.12) } else { 0.0 };
    let base = if enabled { accent() } else { accent().gamma_multiply(0.35) };
    let fill = base.gamma_multiply(1.0 + 0.12 * hov);
    ui.painter().rect_filled(rect, 10.0, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::new(14.5, egui::FontFamily::Name("medium".into())),
        Color32::WHITE,
    );
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

impl App {
    /// Menu Journal : toutes les lignes, couleurs, copie et effacement.
    fn journal_view(&mut self, ui: &mut egui::Ui) {
        ui.heading(t(self.lang, "nav_journal"));
        ui.horizontal(|ui| {
            if icon_button(ui, Ico::Copy, t(self.lang, "journal_copy"), egui::Vec2::ZERO, true).clicked() {
                let text = self.log.lock().unwrap().join("\n");
                ui.ctx().copy_text(text);
            }
            if icon_button(ui, Ico::Trash, t(self.lang, "btn_clear"), egui::Vec2::ZERO, true).clicked() {
                self.log.lock().unwrap().clear();
            }
        });
        ui.separator();
        ui.strong(t(self.lang, "dl_title"));
        let dl = std::fs::read_to_string(self.data.join("downloads.log")).unwrap_or_default();
        let dl_lines: Vec<&str> = dl.lines().collect();
        if dl_lines.is_empty() {
            ui.weak(t(self.lang, "dl_none"));
        }
        egui::ScrollArea::vertical()
            .id_salt("dl-journal")
            .max_height(200.0)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for line in dl_lines.iter().rev().take(300).collect::<Vec<_>>().into_iter().rev() {
                    let cols: Vec<&str> = line.splitn(5, '\t').collect();
                    if cols.len() == 5 {
                        let ok = cols[1] == "OK";
                        let color = if ok { ui.visuals().text_color() } else { RED };
                        let mark = if ok { "✓" } else { "✗" };
                        let text = format!("{}  {}  {}  {} — {}", fmt_time(cols[0]), mark, cols[2], cols[3], cols[4]);
                        ui.label(RichText::new(text).monospace().color(color));
                    }
                }
            });
        ui.separator();
        ui.strong(t(self.lang, "activity"));
        let lines: Vec<String> = self.log.lock().unwrap().clone();
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for line in &lines {
                    ui.label(RichText::new(line).monospace().color(log_color(ui, line)));
                }
            });
    }
}

/// Version du lanceur : celle du tag de release (CRISMILAUNCHER_VERSION, ex. « v0.2.7 »), sinon Cargo.toml.
pub fn app_version() -> &'static str {
    match option_env!("CRISMILAUNCHER_VERSION").map(|v| v.trim().trim_start_matches('v')) {
        Some(v) if !v.is_empty() => v,
        _ => env!("CARGO_PKG_VERSION"),
    }
}
