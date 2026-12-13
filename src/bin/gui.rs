//! Interface graphique de crismilauncher. Elle pilote le binaire `crismilauncher` (CLI)
//! en sous-processus et affiche sa sortie dans un journal.

use eframe::egui::{self, Color32, RichText};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type Log = Arc<Mutex<Vec<String>>>;
type Shared<T> = Arc<Mutex<T>>;

const GREEN: Color32 = Color32::from_rgb(110, 200, 130);
const RED: Color32 = Color32::from_rgb(230, 100, 100);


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

fn main() -> eframe::Result<()> {
    migrate_data_dir();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 720.0])
            .with_title("CrismiLauncher"),
        ..Default::default()
    };
    eframe::run_native("CrismiLauncher", options, Box::new(|_cc| Ok(Box::new(App::new()))))
}

struct App {
    data: PathBuf,
    cli: PathBuf,
    versions: Shared<Vec<String>>,
    show_snapshots: bool,
    instances: Vec<String>,
    selected: Option<String>,
    install_version: String,
    install_name: String,
    username: String,
    memory: String,
    java: String,
    offline: bool,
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
            install_version: String::new(),
            install_name: String::new(),
            username: "Player".into(),
            memory: "2G".into(),
            java: "java".into(),
            offline: false,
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
        let mut names: Vec<String> = std::fs::read_dir(self.data.join("instances"))
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        self.instances = names;
    }

    /// Lit le nom du compte Microsoft enregistré par le CLI (account.json).
    fn refresh_account(&mut self) {
        self.account = std::fs::read(self.data.join("account.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
            .and_then(|v| v["name"].as_str().map(String::from));
    }

    /// Enregistre l'identifiant Azure dans config.json, lu ensuite par le CLI.
    fn save_client_id(&mut self) {
        let id = self.client_id.trim().to_string();
        self.client_id = id.clone();
        let content = serde_json::json!({ "azure_client_id": id }).to_string();
        match std::fs::create_dir_all(&self.data)
            .and_then(|_| std::fs::write(self.data.join("config.json"), content))
        {
            Ok(()) => push(&self.log, "✓ Identifiant Azure enregistré".into()),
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

        // Actions demandées pendant le dessin, exécutées une fois l'UI terminée
        let mut actions: Vec<Vec<String>> = Vec::new();
        let mut save_id = false;
        let mut refetch = false;

        egui::SidePanel::left("instances")
            .resizable(true)
            .default_width(240.0)
            .show(ctx, |ui| {
                ui.heading("Instances");
                if ui.button("⟳ Actualiser").clicked() {
                    self.refresh_instances();
                }
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for name in &self.instances {
                        let selected = self.selected.as_deref() == Some(name.as_str());
                        if ui.selectable_label(selected, name).clicked() {
                            self.selected = Some(name.clone());
                        }
                    }
                });
                if self.instances.is_empty() {
                    ui.label("Aucune instance. Installe une version à droite.");
                }
            });

        egui::TopBottomPanel::bottom("log")
            .resizable(true)
            .default_height(180.0)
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

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                // ---------- Compte Microsoft ----------
                ui.heading("Compte Microsoft");
                ui.horizontal(|ui| {
                    ui.label("Identifiant Azure :");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.client_id)
                            .desired_width(340.0)
                            .hint_text("ID d'application (client)"),
                    );
                    if ui.button("Enregistrer").clicked() {
                        save_id = true;
                    }
                });
                ui.weak("Mojang doit approuver cet identifiant. Voir le README pour la procédure.");
                ui.add_space(6.0);

                match self.account.clone() {
                    Some(name) => {
                        ui.colored_label(GREEN, format!("● Connecté : {name}"));
                        if ui.add_enabled(!busy, egui::Button::new("Se déconnecter")).clicked() {
                            actions.push(vec!["logout".into()]);
                        }
                    }
                    None => {
                        ui.label("○ Non connecté : les parties se lancent en hors ligne.");
                        let can_login = !busy && !self.client_id.trim().is_empty();
                        let button = ui
                            .add_enabled(can_login, egui::Button::new("Se connecter avec Microsoft"))
                            .on_disabled_hover_text(if busy {
                                "Une tâche est déjà en cours"
                            } else {
                                "Renseigne d'abord l'identifiant Azure"
                            });
                        if button.clicked() {
                            save_id = true;
                            actions.push(vec!["login".into()]);
                        }
                    }
                }

                if self.login_active {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Connexion en cours : ouvre la page et saisis le code.");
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
                    ui.add_space(6.0);
                    ui.colored_label(if *ok { GREEN } else { RED }, msg);
                }

                ui.separator();

                // ---------- Nouvelle instance ----------
                ui.heading("Nouvelle instance");
                ui.horizontal(|ui| {
                    ui.label("Version :");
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
                    ui.label("Nom :");
                    ui.text_edit_singleline(&mut self.install_name);
                    if ui.add_enabled(!busy, egui::Button::new("Installer")).clicked() {
                        let name = if self.install_name.trim().is_empty() {
                            self.install_version.clone()
                        } else {
                            self.install_name.trim().to_string()
                        };
                        actions.push(vec![
                            "install".into(),
                            self.install_version
                                .split_whitespace()
                                .next()
                                .unwrap_or_default()
                                .to_string(),
                            "--name".into(),
                            name,
                        ]);
                    }
                });
                if busy && !self.login_active {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Installation en cours...");
                    });
                }

                ui.separator();

                // ---------- Lancer ----------
                ui.heading("Lancer");
                match self.selected.clone() {
                    None => {
                        ui.label("Sélectionne une instance à gauche.");
                    }
                    Some(name) => {
                        ui.label(format!("Instance : {name}"));
                        egui::Grid::new("launch_opts").num_columns(2).show(ui, |ui| {
                            ui.label("Pseudo (hors ligne) :");
                            ui.text_edit_singleline(&mut self.username);
                            ui.end_row();
                            ui.label("Mémoire :");
                            ui.text_edit_singleline(&mut self.memory);
                            ui.end_row();
                            ui.label("Java :");
                            ui.text_edit_singleline(&mut self.java);
                            ui.end_row();
                        });
                        ui.checkbox(&mut self.offline, "Lancer hors ligne (ignore le compte Microsoft)");
                        if ui.button("▶ Lancer Minecraft").clicked() {
                            let mut args = vec![
                                "launch".into(),
                                name,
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
                }
            });
        });

        if save_id {
            self.save_client_id();
        }
        if refetch {
            fetch_versions(self.cli.clone(), self.versions.clone(), self.show_snapshots);
        }
        for args in actions {
            self.start(args);
        }
    }
}

/// Lit l'identifiant Azure dans config.json.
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
        .find(|l| l.starts_with("Error:") || l.contains("✗"))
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
            Err(e) => push(&log, format!("✗ impossible de lancer crismilauncher : {e}")),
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
