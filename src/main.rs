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
    environment: Option<(bool,bool,bool)>,
    applied_theme: Option<bool>,
}
impl App {
    fn refresh_environment(&mut self) {
        self.environment = self.project.as_ref().map(|p| { let t = toolchain::detect(p); (t.java.is_some(), t.sdkmanager.is_some(), p.join("gradlew.bat").is_file()) });
    }
    fn load() -> Self {
        let saved = settings::load();
        let mut app = Self { project: saved.project.clone().filter(|p| p.is_dir()), release: saved.release, russian: saved.russian, light: saved.light, saved: Some(saved), ..Self::default() }; app.refresh_environment(); app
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
        let mut finished = false;
        if let Some(rx) = &self.rx {
            for event in rx.try_iter().take(256) {
                match event {
                    Event::Log(line) => { self.log.push_str(&line); self.log.push('\n'); }
                    Event::Artifacts(paths) => { self.artifacts = paths; }
                    Event::Progress(n, total) => { self.progress = Some((n, total)); }
                    Event::Done(ok) => { finished = true; self.running = false; self.cancel_download = None; self.log.push_str(if ok { "\nTASK SUCCESS\n" } else { "\nTASK FAILED\n" }); }
                }
            }
        }
        if finished { self.rx = None; self.refresh_environment(); }
        let ru = self.russian;
        let tr = |a: &'static str,b: &'static str| if ru { a } else { b };
        if self.applied_theme != Some(self.light) {
        let mut visuals = if self.light { egui::Visuals::light() } else { egui::Visuals::dark() };
        visuals.selection.bg_fill = egui::Color32::from_rgb(39,112,185);
        visuals.panel_fill = if self.light { egui::Color32::from_rgb(244,246,250) } else { egui::Color32::from_rgb(18,23,32) };
        visuals.widgets.noninteractive.bg_fill = if self.light { egui::Color32::WHITE } else { egui::Color32::from_rgb(27,34,46) };
        visuals.widgets.inactive.bg_fill = if self.light { egui::Color32::from_rgb(226,232,240) } else { egui::Color32::from_rgb(39,49,65) };
        ctx.set_visuals(visuals);
        self.applied_theme = Some(self.light);
        }
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("RustAPK").size(27.0).strong());
                ui.label(egui::RichText::new("v0.1.0").small().color(egui::Color32::from_rgb(100,155,220)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.checkbox(&mut self.light, tr("Светлая тема","Light theme"));
                    ui.checkbox(&mut self.russian, "Русский");
                });
            });
            ui.label(tr("Сборка Android-приложений","Android application builder"));
            ui.add_space(10.0);
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
            ui.spacing_mut().button_padding = egui::vec2(12.0, 7.0);
            ui.heading(tr("Проект","Project"));
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.running, egui::Button::new(tr("Выбрать папку","Choose folder"))).clicked() {
                        if let Some(p) = rfd::FileDialog::new().pick_folder() {
                            self.log = toolchain::detect(&p).report();
                            self.project = Some(p);
                            self.artifacts.clear();
                            self.refresh_environment();
                        }
                    }
                    ui.label(self.project.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| tr("Проект не выбран","No project selected").into()));
                });
                ui.add_enabled_ui(!self.running, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(tr("Режим сборки","Build mode"));
                        ui.radio_value(&mut self.release,false,"Debug");
                        ui.radio_value(&mut self.release,true,"Release");
                    });
                });
            });
            ui.heading(tr("Окружение","Environment"));
            ui.group(|ui| {
                // Use cached detection output instead of scanning the disk every frame.
                if self.project.is_none() { ui.weak(tr("Выберите проект для проверки JDK, SDK и Gradle","Select a project to inspect JDK, SDK and Gradle")); }
                else if self.running { ui.weak(tr("Выполняется операция","Operation in progress")); }
                else if let Some((java,sdk,gradle)) = self.environment {
                    ui.columns(3, |cols| {
                        for (i,(name,ready)) in [("JDK",java),("Android SDK",sdk),("Gradle Wrapper",gradle)].into_iter().enumerate() {
                            cols[i].group(|ui| { ui.label(egui::RichText::new(name).strong()); ui.label(egui::RichText::new(if ready { tr("● Готово","● Detected") } else { tr("○ Не найдено","○ Missing") }).color(if ready { egui::Color32::from_rgb(55,170,115) } else { egui::Color32::from_rgb(205,145,65) })); });
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    let enabled = !self.running && self.project.is_some();
                    if ui.add_enabled(enabled,egui::Button::new(tr("Проверить окружение","Inspect environment"))).clicked() {
                        self.refresh_environment(); if let Some(p) = &self.project { self.log = format!("{}\\nGradle: {:?}",toolchain::detect(p).report(),requirements::detect(p).gradle); }
                    }
                    if ui.add_enabled(enabled,egui::Button::new(tr("Подготовить Java","Prepare Java"))).clicked() { self.prepare_java(); }
                    if ui.add_enabled(enabled,egui::Button::new(tr("Пакеты SDK","SDK packages"))).clicked() { self.install_sdk(); }
                    if ui.add_enabled(enabled,egui::Button::new(tr("Лицензии SDK","SDK licenses"))).clicked() { self.review_licenses(); }
                });
            });
            ui.horizontal(|ui| {
                let enabled = !self.running && self.project.is_some();
                if ui.add_enabled(enabled, egui::Button::new(egui::RichText::new(tr("Собрать APK","Build APK")).size(19.0).color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(35,105,185)).min_size(egui::vec2(240.0,48.0))).clicked() { self.start(); }
                if self.running { ui.spinner(); ui.label(tr("Выполняется…","Working…")); }
                if let Some(cancel) = &self.cancel_download {
                    if ui.button(tr("Отменить","Cancel")).clicked() { cancel.store(true,std::sync::atomic::Ordering::Relaxed); }
                }
            });
            if self.running {
                if let Some((n,Some(total))) = self.progress {
                    if total > 0 { ui.add(egui::ProgressBar::new((n as f64 / total as f64).clamp(0.0,1.0) as f32).show_percentage()); }
                } else { ui.weak(tr("Подготовка или сборка: точный процент неизвестен","Preparing or building: exact progress unavailable")); }
            }
            ui.collapsing(tr("Дополнительные инструменты","Advanced tools"), |ui| {
                ui.add_enabled_ui(!self.running, |ui| {
                    ui.horizontal(|ui| { ui.radio_value(&mut self.download_java,true,"JDK"); ui.radio_value(&mut self.download_java,false,"Android SDK"); });
                    ui.label(tr("Официальная HTTPS-ссылка","Official HTTPS URL"));
                    ui.text_edit_singleline(&mut self.download_url);
                    ui.label("SHA-256");
                    ui.text_edit_singleline(&mut self.download_sha);
                    if ui.button(tr("Загрузить ZIP","Download ZIP")).clicked() { self.bootstrap(); }
                });
            });
            for apk in &self.artifacts {
                ui.horizontal_wrapped(|ui| {
                    ui.label(apk.display().to_string());
                    if ui.button(tr("Открыть папку","Open folder")).clicked() {
                        if let Some(parent) = apk.parent() { let _ = Command::new("explorer.exe").arg(parent).spawn(); }
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.heading(tr("Журнал","Build log"));
                if ui.button(tr("Копировать","Copy")).clicked() { ctx.copy_text(self.log.clone()); }
                if ui.button(tr("Очистить","Clear")).clicked() { self.log.clear(); }
            });
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                if self.log.is_empty() { ui.weak(tr("Здесь появятся сообщения сборки","Build messages will appear here")); }
                else { ui.add(egui::Label::new(egui::RichText::new(&self.log).monospace().size(12.0)).selectable(true)); }
            });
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
        if self.running { ctx.request_repaint_after(std::time::Duration::from_millis(150)); }
    }
}
fn main() -> eframe::Result<()> {
    eframe::run_native("RustAPK", eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([900.0,650.0]).with_min_inner_size([700.0,500.0]), ..Default::default() }, Box::new(|cc| { let mut style = (*cc.egui_ctx.style()).clone(); for font in style.text_styles.values_mut() { font.size += 2.0; } cc.egui_ctx.set_style(style); Ok(Box::new(App::load())) }))
}
