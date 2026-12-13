//! Interface graphique de crismilauncher.
//! Elle pilote le binaire `crismilauncher` installé à côté d'elle et affiche sa sortie.

use eframe::egui;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type SharedLines = Arc<Mutex<Vec<String>>>;
const MAX_LOG_LINES: usize = 2000;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([820.0, 580.0])
            .with_title("crismilauncher"),
        ..Default::default()
    };
    eframe::run_native(
        "crismilauncher",
        options,
        Box::new(|_cc| Ok(Box::new(App::new()) as Box<dyn eframe::App>)),
    )
}

struct App {
    bin: PathBuf,
    data: PathBuf,
    versions: SharedLines,
    log: SharedLines,
    busy: Arc<AtomicBool>,
    selected_version: String,
    new_name: String,
    show_snapshots: bool,
    selected_instance: Option<String>,
    username: String,
    memory: String,
}

impl App {
    fn new() -> Self {
        let bin = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("crismilauncher")))
            .unwrap_or_else(|| PathBuf::from("crismilauncher"));
        let data = directories::ProjectDirs::from("", "", "crismilauncher")
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_default();
        let app = Self {
            bin,
            data,
            versions: Arc::new(Mutex::new(Vec::new())),
            log: Arc::new(Mutex::new(Vec::new())),
            busy: Arc::new(AtomicBool::new(false)),
            selected_version: String::new(),
            new_name: String::new(),
            show_snapshots: false,
            selected_instance: None,
            username: "Player".into(),
            memory: "2G".into(),
        };
        app.refresh_versions();
        app
    }

    fn refresh_versions(&self) {
        let mut args = vec!["list".to_string()];
        if self.show_snapshots {
            args.push("--all".into());
        }
        self.start(args, Some(self.versions.clone()), true);
    }

    /// Lance crismilauncher en arrière-plan. `track` bloque les autres tâches
    /// (installation, liste) ; le lancement du jeu ne bloque rien.
    fn start(&self, args: Vec<String>, collect: Option<SharedLines>, track: bool) {
        let busy = if track {
            if self.busy.swap(true, Ordering::SeqCst) {
                return;
            }
            Some(self.busy.clone())
        } else {
            None
        };
        if let Some(v) = &collect {
            if let Ok(mut v) = v.lock() {
                v.clear();
            }
        }
        let (bin, log) = (self.bin.clone(), self.log.clone());
        std::thread::spawn(move || run(bin, args, log, busy, collect));
    }

    fn selected_is_valid(&self) -> bool {
        !self.selected_version.is_empty()
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let busy = self.busy.load(Ordering::SeqCst);
        if busy {
            ctx.request_repaint_after(Duration::from_millis(200));
        }

        let versions: Vec<String> = self.versions.lock().map(|v| v.clone()).unwrap_or_default();
        let instances = scan_instances(&self.data.join("instances"));

        if self.selected_version.is_empty() {
            if let Some(first) = versions.first() {
                self.selected_version = first.clone();
            }
        }

        egui::SidePanel::left("instances")
            .resizable(false)
            .default_width(220.0)
            .show(ctx, |ui| {
                ui.heading("Instances");
                ui.separator();
                if instances.is_empty() {
                    ui.label("Aucune instance pour l'instant.");
                }
                for name in &instances {
                    let selected = self.selected_instance.as_deref() == Some(name.as_str());
                    if ui.selectable_label(selected, name).clicked() {
                        self.selected_instance = Some(name.clone());
                    }
                }
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Nouvelle instance");
            ui.horizontal(|ui| {
                egui::ComboBox::from_label("Version")
                    .selected_text(self.selected_version.clone())
                    .show_ui(ui, |ui| {
                        for v in &versions {
                            ui.selectable_value(&mut self.selected_version, v.clone(), v);
                        }
                    });
                ui.label("Nom :");
                ui.text_edit_singleline(&mut self.new_name);
            });
            ui.horizontal(|ui| {
                if ui.checkbox(&mut self.show_snapshots, "Snapshots").changed() {
                    self.refresh_versions();
                }
                if ui
                    .add_enabled(!busy, egui::Button::new("Actualiser"))
                    .clicked()
                {
                    self.refresh_versions();
                }
                let can_install = !busy && self.selected_is_valid();
                if ui
                    .add_enabled(can_install, egui::Button::new("Installer"))
                    .clicked()
                {
                    let name = match self.new_name.trim() {
                        "" => self.selected_version.clone(),
                        n => n.to_string(),
                    };
                    self.start(
                        vec!["install".into(), self.selected_version.clone(), "--name".into(), name],
                        None,
                        true,
                    );
                }
            });

            ui.separator();
            ui.heading("Lancer");
            ui.horizontal(|ui| {
                ui.label("Pseudo :");
                ui.add(egui::TextEdit::singleline(&mut self.username).desired_width(120.0));
                ui.label("RAM :");
                ui.add(egui::TextEdit::singleline(&mut self.memory).desired_width(60.0));
            });
            let can_launch = self.selected_instance.is_some();
            let label = match &self.selected_instance {
                Some(n) => format!("▶ Lancer « {n} »"),
                None => "▶ Lancer".to_string(),
            };
            if ui.add_enabled(can_launch, egui::Button::new(label)).clicked() {
                if let Some(name) = self.selected_instance.clone() {
                    self.start(
                        vec![
                            "launch".into(),
                            name,
                            "--user".into(),
                            self.username.clone(),
                            "--memory".into(),
                            self.memory.clone(),
                        ],
                        None,
                        false,
                    );
                }
            }

            ui.separator();
            ui.label("Journal");
            let lines: Vec<String> = self.log.lock().map(|l| l.clone()).unwrap_or_default();
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for line in &lines {
                        ui.label(egui::RichText::new(line).monospace());
                    }
                });
        });
    }
}

fn run(
    bin: PathBuf,
    args: Vec<String>,
    log: SharedLines,
    busy: Option<Arc<AtomicBool>>,
    collect: Option<SharedLines>,
) {
    push(&log, format!("$ crismilauncher {}", args.join(" ")));

    match Command::new(&bin)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Err(e) => push(&log, format!("Impossible de lancer {} : {e}", bin.display())),
        Ok(mut child) => {
            let stderr = child.stderr.take();
            let log_err = log.clone();
            let err_thread = std::thread::spawn(move || {
                if let Some(s) = stderr {
                    for line in BufReader::new(s).lines().map_while(Result::ok) {
                        push(&log_err, line);
                    }
                }
            });

            if let Some(stdout) = child.stdout.take() {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    match &collect {
                        Some(v) => {
                            if let Ok(mut v) = v.lock() {
                                v.push(line);
                            }
                        }
                        None => push(&log, line),
                    }
                }
            }
            let _ = err_thread.join();
            match child.wait() {
                Ok(status) => push(&log, format!("Terminé ({status})")),
                Err(e) => push(&log, format!("Erreur : {e}")),
            }
        }
    }

    if let Some(b) = busy {
        b.store(false, Ordering::SeqCst);
    }
}

fn push(log: &SharedLines, line: String) {
    if let Ok(mut l) = log.lock() {
        l.push(line);
        let len = l.len();
        if len > MAX_LOG_LINES {
            l.drain(..len - MAX_LOG_LINES);
        }
    }
}

fn scan_instances(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().join("instance.json").is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}
