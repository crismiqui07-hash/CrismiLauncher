//! Interface graphique de CrismiLauncher. Elle pilote le CLI en sous-processus
//! et affiche sa sortie dans un journal.

use eframe::egui::{self, Color32, RichText};
use serde::Deserialize;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type Log = Arc<Mutex<Vec<String>>>;
type Shared<T> = Arc<Mutex<T>>;
type SearchResult = Option<Result<Vec<ModHit>, String>>;

const GREEN: Color32 = Color32::from_rgb(110, 200, 130);
const RED: Color32 = Color32::from_rgb(230, 100, 100);
const LOADERS: [&str; 2] = ["vanilla", "fabric"];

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
            .with_inner_size([1080.0, 740.0])
            .with_title("CrismiLauncher"),
        ..Default::default()
    };
    eframe::run_native("CrismiLauncher", options, Box::new(|_cc| Ok(Box::new(App::new()))))
}

#[derive(Deserialize, Clone)]
struct ModHit {
    project_id: String,
    title: String,
    description: String,
    downloads: u64,
}

#[derive(Clone)]
struct InstanceInfo {
    name: String,
    version: String,
    loader: String,
    loader_version: String,
}

impl InstanceInfo {
    fn loader_label(&self) -> String {
        if self.loader == "fabric" {
            format!("Fabric {}", self.loader_version)
        } else {
            "Vanilla".to_string()
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Play,
    Mods,
    Install,
    Account,
}

struct App {
    data: PathBuf,
    cli: PathBuf,
    versions: Shared<Vec<String>>,
    show_snapshots: bool,
    instances: Vec<InstanceInfo>,
    selected: Option<String>,
    installed_mods: Vec<String>,
    tab: Tab,
    install_version: String,
    install_name: String,
    install_loader: usize,
    username: String,
    memory: String,
    java: String,
    offline: bool,
    mods_query: String,
    mod_results: Shared<SearchResult>,
    mod_searching: bool,
    checked: HashSet<String>,
    detail: Option<ModHit>,
    installed_ids: HashSet<String>,
    sort_by_downloads: bool,
    client_id: String,
    account: Option<String>,
    login_active: bool,
    login_status: Option<(bool, String)>,
    log: Log,
    busy: Arc<AtomicBool>,
    was_busy: bool,
}

impl App {
    fn new() -> Self {
        let dirs = directories::ProjectDirs::from("", "", "crismilauncher")
            .expect("dossier utilisateur introuvable");
        let data = dirs.data_dir().to_path_buf();
        // Le CLI est installé à côté de l'interface ; sinon on compte sur le PATH.
        let cli = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("crismilauncher")))
            .filter(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from("crismilauncher"));

        let versions: Shared<Vec<String>> = Arc::new(Mutex::new(Vec::new()));
        fetch_versions(cli.clone(), versions.clone(), false);

        let mut app = App {
            client_id: read_client_id(&data).unwrap_or_default(),
            data,
            cli,
            versions,
            show_snapshots: false,
            instances: Vec::new(),
            selected: None,
            installed_mods: Vec::new(),
            tab: Tab::Play,
            install_version: String::new(),
            install_name: String::new(),
            install_loader: 1,
            username: "Player".into(),
            memory: "2G".into(),
            java: "java".into(),
            offline: false,
            mods_query: String::new(),
            mod_results: Arc::new(Mutex::new(None)),
            mod_searching: false,
            checked: HashSet::new(),
            detail: None,
            installed_ids: HashSet::new(),
            sort_by_downloads: false,
            account: None,
            login_active: false,
            login_status: None,
            log: Arc::new(Mutex::new(vec!["Bienvenue dans CrismiLauncher.".into()])),
            busy: Arc::new(AtomicBool::new(false)),
            was_busy: false,
        };
        app.refresh_instances();
        app.refresh_account();
        app
    }

    fn refresh_instances(&mut self) {
        self.instances = read_instances(&self.data);
        self.refresh_mods();
    }

    fn selected_info(&self) -> Option<InstanceInfo> {
        let name = self.selected.as_ref()?;
        self.instances.iter().find(|i| &i.name == name).cloned()
    }

    /// Liste les mods .jar de l'instance sélectionnée et leurs projets Modrinth.
    fn refresh_mods(&mut self) {
        self.installed_ids.clear();
        self.installed_mods = match self.selected_info() {
            Some(inst) => {
                let dir = self.data.join("instances").join(&inst.name).join(".minecraft").join("mods");
                if let Ok(raw) = std::fs::read(dir.join("crismi-mods.json")) {
                    if let Ok(map) = serde_json::from_slice::<serde_json::Value>(&raw) {
                        if let Some(obj) = map.as_object() {
                            self.installed_ids = obj
                                .values()
                                .filter_map(|v| v.as_str().map(String::from))
                                .collect();
                        }
                    }
                }
                let mut names: Vec<String> = std::fs::read_dir(dir)
                    .map(|rd| {
                        rd.filter_map(|e| e.ok())
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .filter(|n| n.ends_with(".jar"))
                            .collect()
                    })
                    .unwrap_or_default();
                names.sort();
                names
            }
            None => Vec::new(),
        };
    }

    fn refresh_account(&mut self) {
        self.account = std::fs::read(self.data.join("account.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
            .and_then(|v| v["name"].as_str().map(String::from));
    }

    /// Enregistre l'identifiant Azure avancé dans config.json (vide = identifiant officiel).
    fn save_client_id(&mut self) {
        let id = self.client_id.trim().to_string();
        self.client_id = id.clone();
        let content = serde_json::json!({ "azure_client_id": id }).to_string();
        match std::fs::create_dir_all(&self.data)
            .and_then(|_| std::fs::write(self.data.join("config.json"), content))
        {
            Ok(()) => push(&self.log, "✓ Paramètres enregistrés".into()),
            Err(e) => push(&self.log, format!("✗ enregistrement impossible : {e}")),
        }
    }

    fn start(&mut self, args: Vec<String>) {
        let kind = args.first().map(String::as_str).unwrap_or("").to_string();
        // Tout sauf le lancement du jeu bloque les autres actions le temps de la tâche
        let busy = if kind == "launch" {
            None
        } else {
            self.busy.store(true, Ordering::SeqCst);
            Some(self.busy.clone())
        };
        if kind == "login" {
            self.login_active = true;
            self.login_status = None;
        }
        run_job(self.cli.clone(), args, self.log.clone(), busy);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let busy = self.busy.load(Ordering::SeqCst);
        if self.was_busy && !busy {
            self.refresh_instances();
            self.refresh_account();
            if self.login_active {
                self.login_active = false;
                let log = self.log.lock().unwrap().clone();
                self.login_status = Some(match &self.account {
                    Some(name) => (true, format!("Connecté en tant que {name}")),
                    None => (
                        false,
                        last_error(&log).unwrap_or_else(|| "Connexion interrompue".into()),
                    ),
                });
            }
        }
        self.was_busy = busy;
        if busy {
            ctx.request_repaint_after(Duration::from_millis(200));
        }

        if self.install_version.is_empty() {
            if let Some(first) = self.versions.lock().unwrap().first() {
                self.install_version = first.clone();
            }
        }

        let snapshot: Vec<String> = self.log.lock().unwrap().clone();
        let mod_results: SearchResult = self.mod_results.lock().unwrap().clone();
        if self.mod_searching && mod_results.is_some() {
            self.mod_searching = false;
        }

        // Actions demandées pendant le dessin, exécutées une fois l'UI terminée
        let mut actions: Vec<Vec<String>> = Vec::new();
        let mut save_id = false;
        let mut refetch = false;
        let mut search_in: Option<String> = None;

        // ---------- Barre supérieure ----------
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("CrismiLauncher");
                ui.separator();
                match &self.account {
                    Some(name) => {
                        ui.colored_label(GREEN, format!("● {name}"));
                    }
                    None => {
                        ui.weak("○ hors ligne");
                    }
                }
                if busy {
                    ui.separator();
                    ui.spinner();
                    ui.label(if self.login_active { "Connexion en cours…" } else { "Tâche en cours…" });
                }
            });
        });

        // ---------- Liste des instances ----------
        egui::SidePanel::left("instances")
            .resizable(true)
            .default_width(250.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Instances");
                    if ui.button("⟳").on_hover_text("Actualiser").clicked() {
                        self.refresh_instances();
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for inst in self.instances.clone() {
                        let selected = self.selected.as_deref() == Some(inst.name.as_str());
                        let label = format!("{}\n{} · {}", inst.name, inst.version, inst.loader_label());
                        if ui.selectable_label(selected, label).clicked() {
                            self.selected = Some(inst.name.clone());
                            self.refresh_mods();
                        }
                    }
                });
                if self.instances.is_empty() {
                    ui.add_space(8.0);
                    ui.weak("Aucune instance. Crée-en une dans l'onglet Installer.");
                }
            });

        // ---------- Journal repliable ----------
        egui::TopBottomPanel::bottom("log")
            .resizable(true)
            .default_height(160.0)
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
                            ui.monospace(line);
                        }
                    });
            });

        // ---------- Contenu principal ----------
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Play, "Jouer");
                ui.selectable_value(&mut self.tab, Tab::Mods, "Mods");
                ui.selectable_value(&mut self.tab, Tab::Install, "Installer");
                ui.selectable_value(&mut self.tab, Tab::Account, "Compte");
            });
            ui.separator();

            if self.tab == Tab::Mods {
                self.mods_view(ui, busy, &mod_results, &mut actions, &mut search_in);
            } else {
            egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                // ----- Jouer -----
                Tab::Play => match self.selected_info() {
                    None => {
                        ui.label("Sélectionne une instance à gauche, ou crées-en une dans l'onglet Installer.");
                    }
                    Some(inst) => {
                        ui.heading(&inst.name);
                        ui.label(format!("Minecraft {} · {}", inst.version, inst.loader_label()));
                        ui.add_space(10.0);
                        egui::Grid::new("play_opts")
                            .num_columns(2)
                            .spacing([14.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("Pseudo (hors ligne)");
                                ui.text_edit_singleline(&mut self.username);
                                ui.end_row();
                                ui.label("Mémoire");
                                ui.text_edit_singleline(&mut self.memory);
                                ui.end_row();
                                ui.label("Java");
                                ui.text_edit_singleline(&mut self.java);
                                ui.end_row();
                            });
                        ui.checkbox(&mut self.offline, "Jouer hors ligne (sans compte Microsoft)");
                        let mode = if self.offline {
                            "hors ligne"
                        } else if self.account.is_some() {
                            "compte Microsoft"
                        } else {
                            "hors ligne (aucun compte connecté)"
                        };
                        ui.weak(format!("Mode : {mode}"));
                        ui.add_space(12.0);
                        let play = egui::Button::new(RichText::new("▶  Jouer").size(18.0));
                        if ui.add_sized([180.0, 42.0], play).clicked() {
                            let mut args = vec![
                                "launch".into(),
                                inst.name.clone(),
                                "--user".into(),
                                self.username.clone(),
                                "--memory".into(),
                                self.memory.clone(),
                                "--java".into(),
                                self.java.clone(),
                            ];
                            if self.offline {
                                args.push("--offline".into());
                            }
                            actions.push(args);
                        }
                    }
                },

                // Mods : vue dédiée, affichée hors de la zone défilante
                Tab::Mods => {}

                // ----- Installer -----
                Tab::Install => {
                    ui.heading("Nouvelle instance");
                    ui.horizontal(|ui| {
                        ui.label("Version");
                        egui::ComboBox::from_id_salt("version")
                            .selected_text(self.install_version.as_str())
                            .show_ui(ui, |ui| {
                                for v in self.versions.lock().unwrap().iter() {
                                    ui.selectable_value(&mut self.install_version, v.clone(), v);
                                }
                            });
                        if ui.checkbox(&mut self.show_snapshots, "Snapshots").changed() {
                            refetch = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Loader");
                        egui::ComboBox::from_id_salt("loader")
                            .selected_text(LOADERS[self.install_loader])
                            .show_ui(ui, |ui| {
                                for (i, l) in LOADERS.iter().enumerate() {
                                    ui.selectable_value(&mut self.install_loader, i, *l);
                                }
                            });
                        ui.weak(if self.install_loader == 1 {
                            "Permet d'ajouter des mods"
                        } else {
                            "Minecraft sans mods"
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Nom");
                        ui.text_edit_singleline(&mut self.install_name);
                    });
                    ui.add_space(8.0);
                    if ui.add_enabled(!busy, egui::Button::new("Installer")).clicked() {
                        let name = if self.install_name.trim().is_empty() {
                            self.install_version.clone()
                        } else {
                            self.install_name.trim().to_string()
                        };
                        let version = self
                            .install_version
                            .split_whitespace()
                            .next()
                            .unwrap_or_default()
                            .to_string();
                        actions.push(vec![
                            "install".into(),
                            version,
                            "--name".into(),
                            name,
                            "--loader".into(),
                            LOADERS[self.install_loader].into(),
                        ]);
                    }
                }

                // ----- Compte -----
                Tab::Account => {
                    ui.heading("Compte Microsoft");
                    match self.account.clone() {
                        Some(name) => {
                            ui.colored_label(GREEN, format!("● Connecté : {name}"));
                            if ui.add_enabled(!busy, egui::Button::new("Se déconnecter")).clicked() {
                                actions.push(vec!["logout".into()]);
                            }
                        }
                        None => {
                            ui.label("○ Non connecté : les parties se lancent en hors ligne.");
                            let button = ui
                                .add_enabled(!busy, egui::Button::new("Se connecter avec Microsoft"))
                                .on_disabled_hover_text("Une tâche est déjà en cours");
                            if button.clicked() {
                                save_id = true;
                                actions.push(vec!["login".into()]);
                            }
                        }
                    }

                    if self.login_active {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Ouvre la page ci-dessous et saisis le code.");
                        });
                        if let Some((url, code)) = login_prompt(&snapshot) {
                            ui.horizontal(|ui| {
                                ui.label("Page :");
                                ui.hyperlink_to(url.clone(), url.clone());
                            });
                            ui.horizontal(|ui| {
                                ui.label("Code :");
                                ui.label(RichText::new(&code).monospace().size(22.0).strong());
                                if ui.button("Copier").clicked() {
                                    ui.ctx().copy_text(code.clone());
                                }
                            });
                        }
                    }
                    if let Some((ok, msg)) = &self.login_status {
                        ui.add_space(8.0);
                        ui.colored_label(if *ok { GREEN } else { RED }, msg.clone());
                    }

                    ui.add_space(14.0);
                    ui.collapsing("Avancé : identifiant Azure personnalisé", |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Identifiant :");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.client_id)
                                    .desired_width(340.0)
                                    .hint_text("vide = identifiant officiel"),
                            );
                            if ui.button("Enregistrer").clicked() {
                                save_id = true;
                            }
                        });
                        ui.weak("Réservé aux développeurs qui compilent leur propre version. Laisse vide sinon.");
                    });
                }
            });
            }
        });

        if save_id {
            self.save_client_id();
        }
        if refetch {
            fetch_versions(self.cli.clone(), self.versions.clone(), self.show_snapshots);
        }
        if let Some(instance) = search_in {
            *self.mod_results.lock().unwrap() = None;
            self.mod_searching = true;
            search_mods(
                self.cli.clone(),
                instance,
                self.mods_query.trim().to_string(),
                self.mod_results.clone(),
            );
        }
        for args in actions {
            self.start(args);
        }
    }
}

impl App {
    /// Sélecteur de mods : recherche, liste avec cases à cocher, détails et confirmation.
    fn mods_view(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        results: &SearchResult,
        actions: &mut Vec<Vec<String>>,
        search_in: &mut Option<String>,
    ) {
        let Some(inst) = self.selected_info() else {
            ui.label("Sélectionne une instance à gauche.");
            return;
        };
        if inst.loader != "fabric" {
            ui.label("Les mods nécessitent une instance Fabric.");
            ui.weak("Crée-en une dans l'onglet Installer, avec le loader Fabric.");
            return;
        }

        // Mods déjà installés, repliés par défaut
        ui.collapsing(format!("Mods installés ({})", self.installed_mods.len()), |ui| {
            if self.installed_mods.is_empty() {
                ui.weak("Aucun mod installé.");
            }
            for file in self.installed_mods.clone() {
                ui.horizontal(|ui| {
                    ui.label(file.clone());
                    if ui.add_enabled(!busy, egui::Button::new("Supprimer")).clicked() {
                        actions.push(vec!["mods".into(), "remove".into(), inst.name.clone(), file.clone()]);
                    }
                });
            }
        });

        // Barre de recherche et tri
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.mods_query)
                    .desired_width(420.0)
                    .hint_text("Rechercher des mods…"),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Rechercher").clicked() || enter {
                *search_in = Some(inst.name.clone());
            }
            ui.separator();
            ui.label("Trier par");
            egui::ComboBox::from_id_salt("sort")
                .selected_text(if self.sort_by_downloads { "Téléchargements" } else { "Pertinence" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.sort_by_downloads, false, "Pertinence");
                    ui.selectable_value(&mut self.sort_by_downloads, true, "Téléchargements");
                });
        });

        if self.mod_searching {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Recherche en cours…");
            });
        }
        if let Some(Err(e)) = results {
            ui.colored_label(RED, e.clone());
        }

        let mut hits: Vec<ModHit> = match results {
            Some(Ok(h)) => h.clone(),
            _ => Vec::new(),
        };
        if self.sort_by_downloads {
            hits.sort_by(|a, b| b.downloads.cmp(&a.downloads));
        }

        ui.add_space(4.0);
        ui.separator();

        // Liste à gauche, détails à droite
        let height = (ui.available_height() - 52.0).max(200.0);
        ui.columns(2, |cols| {
            cols[0].set_min_height(height);
            egui::ScrollArea::vertical()
                .id_salt("mods_list")
                .max_height(height)
                .auto_shrink([false, false])
                .show(&mut cols[0], |ui| {
                    if results.is_none() {
                        ui.weak("Tape un nom de mod, par exemple « sodium », puis Rechercher.");
                    } else if hits.is_empty() && !self.mod_searching {
                        ui.weak("Aucun résultat.");
                    }
                    for hit in &hits {
                        let installed = self.installed_ids.contains(&hit.project_id);
                        let selected = self
                            .detail
                            .as_ref()
                            .map_or(false, |d| d.project_id == hit.project_id);
                        ui.horizontal(|ui| {
                            let mut on = self.checked.contains(&hit.project_id);
                            if ui.add_enabled(!installed, egui::Checkbox::without_text(&mut on)).changed() {
                                if on {
                                    self.checked.insert(hit.project_id.clone());
                                } else {
                                    self.checked.remove(&hit.project_id);
                                }
                            }
                            icon(ui, &hit.title);
                            ui.vertical(|ui| {
                                let title = if installed {
                                    format!("{} [installé]", hit.title)
                                } else {
                                    hit.title.clone()
                                };
                                let text = if installed {
                                    RichText::new(title).weak()
                                } else {
                                    RichText::new(title).strong()
                                };
                                if ui.selectable_label(selected, text).clicked() {
                                    self.detail = Some(hit.clone());
                                }
                                ui.weak(truncate(&hit.description, 110));
                            });
                        });
                        ui.add_space(2.0);
                        ui.separator();
                    }
                });

            // Détails du mod sélectionné
            match self.detail.clone() {
                None => {
                    cols[1].weak("Sélectionne un mod pour voir ses détails.");
                }
                Some(hit) => {
                    let installed = self.installed_ids.contains(&hit.project_id);
                    let ui = &mut cols[1];
                    ui.heading(hit.title.clone());
                    ui.weak(format!("{} téléchargements", hit.downloads));
                    ui.add_space(6.0);
                    ui.label(hit.description.clone());
                    ui.add_space(10.0);
                    if installed {
                        ui.colored_label(GREEN, "Déjà installé dans cette instance");
                    } else {
                        let on = self.checked.contains(&hit.project_id);
                        let label = if on { "Retirer de la sélection" } else { "Ajouter à la sélection" };
                        if ui.button(label).clicked() {
                            if on {
                                self.checked.remove(&hit.project_id);
                            } else {
                                self.checked.insert(hit.project_id.clone());
                            }
                        }
                    }
                }
            }
        });

        // Barre du bas
        ui.separator();
        ui.horizontal(|ui| {
            ui.weak(format!("{} mod(s) sélectionné(s)", self.checked.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Annuler").clicked() {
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
                    actions.push(args);
                    self.checked.clear();
                }
            });
        });
    }
}

/// Pastille colorée avec la première lettre du titre, en attendant les icônes.
fn icon(ui: &mut egui::Ui, title: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
    let hash = title.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let color = Color32::from_rgb(
        (hash >> 16) as u8 | 0x40,
        (hash >> 8) as u8 | 0x40,
        hash as u8 | 0x40,
    );
    ui.painter().rect_filled(rect, 6.0, color);
    let letter = title.chars().next().unwrap_or('?').to_uppercase().to_string();
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        letter,
        egui::FontId::proportional(18.0),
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
                        name,
                        version: v["minecraft_version"].as_str().unwrap_or("?").to_string(),
                        loader: v["loader"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("vanilla")
                            .to_string(),
                        loader_version: v["loader_version"].as_str().unwrap_or("").to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Lit l'identifiant Azure avancé dans config.json.
fn read_client_id(data: &Path) -> Option<String> {
    std::fs::read(data.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .and_then(|v| v["azure_client_id"].as_str().map(String::from))
}

/// Extrait l'adresse et le code de la ligne « Ouvre … et entre le code : … ».
fn login_prompt(log: &[String]) -> Option<(String, String)> {
    log.iter().rev().find_map(|l| {
        let rest = l.strip_prefix("Ouvre ")?;
        let (url, code) = rest.split_once(" et entre le code : ")?;
        Some((url.trim().to_string(), code.trim().to_string()))
    })
}

/// Dernière erreur affichée par le CLI, pour expliquer un échec de connexion.
fn last_error(log: &[String]) -> Option<String> {
    log.iter()
        .rev()
        .find(|l| l.starts_with("Error:") || l.contains('✗'))
        .map(|l| l.trim_start_matches("Error: ").to_string())
}

/// Récupère la liste des versions dans un thread, sans bloquer l'interface.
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

/// Recherche de mods : le CLI renvoie du JSON, lu ici sans bloquer l'interface.
fn search_mods(cli: PathBuf, instance: String, query: String, store: Shared<SearchResult>) {
    thread::spawn(move || {
        let out = Command::new(&cli)
            .args(["mods", "search", instance.as_str(), query.as_str(), "--json"])
            .output();
        let result = match out {
            Ok(o) if o.status.success() => serde_json::from_slice::<Vec<ModHit>>(&o.stdout)
                .map_err(|e| format!("réponse illisible : {e}")),
            Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
            Err(e) => Err(format!("impossible de lancer le CLI : {e}")),
        };
        *store.lock().unwrap() = Some(result);
    });
}

/// Lance le CLI avec les arguments donnés et envoie sa sortie dans le journal.
fn run_job(cli: PathBuf, args: Vec<String>, log: Log, busy: Option<Arc<AtomicBool>>) {
    thread::spawn(move || {
        push(&log, format!("$ crismilauncher {}", args.join(" ")));

        let spawned = Command::new(&cli)
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();

        match spawned {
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

        if let Some(flag) = busy {
            flag.store(false, Ordering::SeqCst);
        }
    });
}

fn read_lines<R: Read>(reader: R, log: Log) {
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
        push(&log, line);
    }
}

fn push(log: &Log, line: String) {
    log.lock().unwrap().push(line);
}
