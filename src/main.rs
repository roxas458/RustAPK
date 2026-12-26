#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui;
mod toolchain;
mod provision;
mod requirements;
mod download;
mod sources;
mod build;
mod settings;
use std::{path::PathBuf, process::{Command, Stdio}, io::{BufRead, BufReader}, sync::mpsc, thread};

enum Event { Log(String), Done(bool), Progress(u64, Option<u64>), Artifacts(Vec<PathBuf>) }
#[derive(Default)]
struct App {
    project: Option<PathBuf>,
    release: bool,
    russian: bool,
    light: bool,
    log: String,
    rx: Option<mpsc::Receiver<Event>>,
    running: bool,
    download_url: String,
    download_sha: String,
    download_java: bool,
    cancel_download: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    progress: Option<(u64, Option<u64>)>,
    artifacts: Vec<PathBuf>,
    saved: Option<settings::Settings>,
}
impl App {
    fn load() -> Self {
        let saved = settings::load();
        Self { project: saved.project.clone().filter(|p| p.is_dir()), release: saved.release, russian: saved.russian, light: saved.light, saved: Some(saved), ..Self::default() }
    }
    fn prepare_java(&mut self) {
        let Some(dir) = self.project.as_ref() else { return };
        let tools = toolchain::detect(dir);
        if tools.java.is_some() { self.log.push_str("Existing JDK detected. Compatibility still needs verification.\n"); return; }
        let req = requirements::detect(dir);
        let Some(major) = req.java_hint else { self.log.push_str("Cannot infer JDK version for this Gradle project.\n"); return; };
        let root = match download::root() { Ok(p) => p, Err(e) => { self.log.push_str(&e.to_string()); return; } };
        let dest = root.join("jdk/managed");
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.cancel_download = Some(cancel.clone());
        self.progress = None;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.running = true;
        thread::spawn(move || {
            let result = sources::temurin(major).and_then(|(url, sha)| download::install_zip(&url, &sha, &dest, &cancel, |n, total| { let _ = tx.send(Event::Progress(n, total)); }));
            match result {
                Ok(()) => { let _ = tx.send(Event::Log(format!("Temurin installed at {}", dest.display()))); let _ = tx.send(Event::Done(true)); }
                Err(e) => { let _ = tx.send(Event::Log(e.to_string())); let _ = tx.send(Event::Done(false)); }
            }
        });
    }
    fn bootstrap(&mut self) {
        let root = match download::root() { Ok(p) => p, Err(e) => { self.log.push_str(&e.to_string()); return; } };
        let dest = root.join(if self.download_java { "jdk" } else { "android-sdk/cmdline-tools" }).join(if self.download_java { "managed" } else { "managed" });
        let url = self.download_url.trim().to_owned();
        let sha = self.download_sha.trim().to_owned();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.cancel_download = Some(cancel.clone());
        self.progress = None;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.running = true;
        thread::spawn(move || {
            let result = download::install_zip(&url, &sha, &dest, &cancel, |n, total| { let _ = tx.send(Event::Progress(n, total)); });
            match result {
                Ok(()) => { let _ = tx.send(Event::Log(format!("Installed at {}", dest.display()))); let _ = tx.send(Event::Done(true)); }
                Err(e) => { let _ = tx.send(Event::Log(e.to_string())); let _ = tx.send(Event::Done(false)); }
            }
        });
    }
    fn review_licenses(&mut self) {
        let Some(dir) = self.project.as_ref() else { return };
        let tools = toolchain::detect(dir);
        let (Some(sdk), Some(manager)) = (&tools.sdk, &tools.sdkmanager) else {
            self.log.push_str("SDK Manager not detected. Prepare Android tools first.\n"); return;
        };
        let mut cmd = Command::new("cmd.exe");
        // A separate visible console lets the user read and answer each license prompt.
        cmd.args(["/D", "/K"]).arg(manager).arg(format!("--sdk_root={}", sdk.display())).arg("--licenses");
        tools.apply(&mut cmd);
        #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x00000010); }
        match cmd.spawn() {
            Ok(_) => self.log.push_str("Review licenses in the console, close it, then retry the build.\n"),
            Err(e) => self.log.push_str(&format!("{e}\n")),
        }
    }
    fn install_sdk(&mut self) {
        let Some(dir) = self.project.as_ref() else { return };
        let tools = toolchain::detect(dir);
        let (Some(sdk), Some(manager)) = (&tools.sdk, &tools.sdkmanager) else {
            self.log.push_str("Android SDK command-line tools not detected. Bootstrap installation is not available yet.\n");
            return;
        };
        let req = requirements::detect(dir);
        self.log.push_str(&format!("Project requirements: {:?}\n", req));
        if req.compile_sdk.is_none() { self.log.push_str("compileSdk is unresolved; configure the project or install its platform manually.\n"); return; }
        let packages = provision::missing(sdk, &req);
        if packages.is_empty() { self.log.push_str("Detected SDK packages already installed.\n"); return; }
        let mut cmd = provision::install_command(manager, &packages);
        tools.apply(&mut cmd);
        self.run_command(cmd);
    }
    fn start(&mut self) {
        let Some(dir) = self.project.clone() else { return };
        let release = self.release;
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.cancel_download = Some(cancel.clone());
        self.progress = None;
        self.artifacts.clear();
        self.log.clear();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.running = true;
        thread::spawn(move || {
            let result = build::execute(&dir, release, &cancel, &tx);
            if let Err(e) = &result { let _ = tx.send(Event::Log(e.to_string())); }
            let _ = tx.send(Event::Done(result.is_ok()));
        });
    }
    fn run_command(&mut self, mut cmd: Command) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.running = true;
        thread::spawn(move || {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            match cmd.spawn() {
                Ok(mut child) => {
                    let a = child.stdout.take().unwrap();
                    let b = child.stderr.take().unwrap();
                    let t = tx.clone();
                    let reader = thread::spawn(move || {
                        for line in BufReader::new(a).lines().map_while(Result::ok) { let _ = t.send(Event::Log(line)); }
                    });
                    for line in BufReader::new(b).lines().map_while(Result::ok) { let _ = tx.send(Event::Log(line)); }
                    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
                    let _ = reader.join();
                    let _ = tx.send(Event::Done(ok));
                }
                Err(e) => { let _ = tx.send(Event::Log(e.to_string())); let _ = tx.send(Event::Done(false)); }
            }
        });
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Some(rx) = &self.rx {
            for event in rx.try_iter() {
                match event {
                    Event::Log(line) => { self.log.push_str(&line); self.log.push('\n'); }
                    Event::Artifacts(paths) => { self.artifacts = paths; }
                    Event::Progress(n, total) => { self.progress = Some((n, total)); }
                    Event::Done(ok) => { self.running = false; self.cancel_download = None; self.log.push_str(if ok { "\nTASK SUCCESS\n" } else { "\nTASK FAILED\n" }); }
                }
            }
        }
        ctx.set_visuals(if self.light { egui::Visuals::light() } else { egui::Visuals::dark() });
        let ru = self.russian;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("RustAPK 0.1.0");
            ui.label(if ru { "Сборщик Android-приложений" } else { "Android application builder" });
            ui.separator();
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.russian, "Русский");
                ui.checkbox(&mut self.light, if ru { "Светлая тема" } else { "Light theme" });
            });
            if ui.add_enabled(!self.running, egui::Button::new(if ru { "Открыть проект" } else { "Open project" })).clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() { self.log = toolchain::detect(&p).report(); self.project = Some(p); }
            }
            if let Some(p) = &self.project { ui.label(p.display().to_string()); }
            ui.add_enabled_ui(!self.running, |ui| {
                ui.radio_value(&mut self.release, false, "Debug");
                ui.radio_value(&mut self.release, true, "Release");
            });
            if ui.add_enabled(!self.running && self.project.is_some(), egui::Button::new(if ru { "Собрать APK" } else { "Build APK" })).clicked() { self.start(); }
            if ui.add_enabled(!self.running && self.project.is_some(), egui::Button::new(if ru { "Установить зависимости SDK" } else { "Install SDK dependencies" })).clicked() { self.install_sdk(); }
            if ui.add_enabled(!self.running && self.project.is_some(), egui::Button::new(if ru { "Просмотреть лицензии SDK" } else { "Review SDK licenses" })).clicked() { self.review_licenses(); }
            if ui.add_enabled(!self.running && self.project.is_some(), egui::Button::new(if ru { "Подготовить Java" } else { "Prepare Java" })).clicked() { self.prepare_java(); }
            ui.collapsing(if ru { "Установка инструментов (проверенный ZIP)" } else { "Install tools (verified ZIP)" }, |ui| {
                ui.add_enabled_ui(!self.running, |ui| {
                    ui.radio_value(&mut self.download_java, true, "JDK");
                    ui.radio_value(&mut self.download_java, false, "Android Command-line Tools");
                    ui.label(if ru { "Официальная HTTPS-ссылка" } else { "Official HTTPS URL" });
                    ui.text_edit_singleline(&mut self.download_url);
                    ui.label(if ru { "Доверенная SHA-256" } else { "Trusted SHA-256" });
                    ui.text_edit_singleline(&mut self.download_sha);
                    if ui.button(if ru { "Загрузить и установить" } else { "Download and install" }).clicked() { self.bootstrap(); }
                });
                if let Some((n, total)) = self.progress {
                    ui.label(format!("{:.1} MiB", n as f64 / 1048576.0));
                    if let Some(total) = total { if total > 0 { ui.add(egui::ProgressBar::new((n as f64 / total as f64) as f32)); } }
                }
                if let Some(cancel) = &self.cancel_download {
                    if ui.button(if ru { "Отменить загрузку" } else { "Cancel download" }).clicked() { cancel.store(true, std::sync::atomic::Ordering::Relaxed); }
                }
            });
            if self.running { ui.spinner(); }
            if let Some(cancel) = &self.cancel_download {
                if ui.button(if ru { "Отменить операцию" } else { "Cancel operation" }).clicked() { cancel.store(true, std::sync::atomic::Ordering::Relaxed); }
            }
            for apk in &self.artifacts {
                ui.horizontal(|ui| {
                    ui.label(apk.display().to_string());
                    if ui.button(if ru { "Открыть папку" } else { "Open folder" }).clicked() {
                        if let Some(parent) = apk.parent() {
                            if let Err(e) = Command::new("explorer.exe").arg(parent).spawn() { self.log.push_str(&e.to_string()); }
                        }
                    }
                });
            }
            ui.separator();
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| { ui.monospace(&self.log); });
        });
        if self.log.len() > 512 * 1024 {
            let mut cut = self.log.len() - 384 * 1024;
            while !self.log.is_char_boundary(cut) { cut += 1; }
            self.log.drain(..cut);
        }
        let current = settings::Settings { project: self.project.clone(), release: self.release, russian: self.russian, light: self.light };
        if self.saved.as_ref() != Some(&current) {
            if let Err(e) = settings::save(&current) { self.log.push_str(&format!("Settings: {e}\n")); }
            self.saved = Some(current);
        }
        if self.running { ctx.request_repaint_after(std::time::Duration::from_millis(100)); }
    }
}
fn main() -> eframe::Result<()> {
    eframe::run_native("RustAPK", eframe::NativeOptions::default(), Box::new(|_| Ok(Box::new(App::load()))))
}
