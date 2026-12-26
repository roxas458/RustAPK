#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui;
mod toolchain;
mod provision;
mod requirements;
use std::{path::PathBuf, process::{Command, Stdio}, io::{BufRead, BufReader}, sync::mpsc, thread};

enum Event { Log(String), Done(bool) }
#[derive(Default)]
struct App {
    project: Option<PathBuf>,
    release: bool,
    russian: bool,
    light: bool,
    log: String,
    rx: Option<mpsc::Receiver<Event>>,
    running: bool,
}
impl App {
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
        let task = if self.release { "assembleRelease" } else { "assembleDebug" };
        if !dir.join("gradlew.bat").is_file() {
            self.log.push_str("Gradle Wrapper (gradlew.bat) not found.\n");
            return;
        }
        let tools = toolchain::detect(&dir);
        self.log = tools.report();
        let mut cmd = Command::new("cmd.exe");
        tools.apply(&mut cmd);
        cmd.args(["/D", "/C", "gradlew.bat", task, "--console=plain", "--build-cache"])
            .current_dir(dir).stdout(Stdio::piped()).stderr(Stdio::piped());
        self.run_command(cmd);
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
                    Event::Done(ok) => { self.running = false; self.log.push_str(if ok { "\nTASK SUCCESS\n" } else { "\nTASK FAILED\n" }); }
                }
            }
        }
        ctx.set_visuals(if self.light { egui::Visuals::light() } else { egui::Visuals::dark() });
        let ru = self.russian;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("RustAPK 0.1.0");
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
            if self.running { ui.spinner(); }
            ui.separator();
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| { ui.monospace(&self.log); });
        });
        if self.running { ctx.request_repaint_after(std::time::Duration::from_millis(100)); }
    }
}
fn main() -> eframe::Result<()> {
    eframe::run_native("RustAPK", eframe::NativeOptions::default(), Box::new(|_| Ok(Box::new(App::default()))))
}
