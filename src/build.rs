use std::{path::{Path, PathBuf}, process::{Command, Stdio}, sync::atomic::{AtomicBool, Ordering}, io::{BufRead, BufReader}, thread, time::Duration};
use crate::{toolchain, requirements, provision, download, sources, Event};
use std::sync::mpsc::Sender;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn log(tx: &Sender<Event>, s: impl Into<String>) { let _ = tx.send(Event::Log(s.into())); }
fn run(mut cmd: Command, cancel: &AtomicBool, tx: &Sender<Event>) -> Result<()> {
    #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000); }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let mut readers = Vec::new();
    if let Some(out) = child.stdout.take() {
        let tx = tx.clone(); readers.push(thread::spawn(move || { for line in BufReader::new(out).lines().map_while(std::result::Result::ok) { log(&tx,line); } }));
    }
    if let Some(out) = child.stderr.take() {
        let tx = tx.clone(); readers.push(thread::spawn(move || { for line in BufReader::new(out).lines().map_while(std::result::Result::ok) { log(&tx,line); } }));
    }
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            #[cfg(windows)] { let _ = Command::new("taskkill.exe").args(["/PID", &child.id().to_string(), "/T", "/F"]).status(); }
            let _ = child.kill(); let _ = child.wait();
            return Err("Cancelled".into());
        }
        if let Some(s) = child.try_wait()? { break s; }
        thread::sleep(Duration::from_millis(100));
    };
    for reader in readers { let _ = reader.join(); }
    if !status.success() { return Err(format!("Process failed: {status}").into()); }
    Ok(())
}
pub fn artifacts(root: &Path) -> Vec<PathBuf> {
    fn walk(p: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth == 0 { return; }
        if let Ok(entries) = std::fs::read_dir(p) {
            for e in entries.flatten() {
                let path = e.path();
                let Ok(t) = e.file_type() else { continue };
                if t.is_dir() {
                    if [".git", ".gradle", "node_modules", ".idea"].iter().any(|n| e.file_name() == std::ffi::OsStr::new(n)) { continue; }
                    walk(&path, depth-1, out);
                } else if t.is_file() && path.extension().and_then(|s| s.to_str()) == Some("apk") && path.components().any(|c| c.as_os_str() == "outputs") { out.push(path); }
            }
        }
    }
    let mut out = Vec::new(); walk(root, 12, &mut out); out.sort(); out
}
pub fn execute(dir: &Path, release: bool, cancel: &AtomicBool, tx: &Sender<Event>) -> Result<()> {
    if !dir.join("gradlew.bat").is_file() { return Err("Gradle Wrapper not found".into()); }
    let req = requirements::detect(dir);
    log(tx, format!("Project requirements: {req:?}"));
    let mut tools = toolchain::detect(dir);
    if tools.java.is_none() {
        let major = req.java_hint.ok_or("Cannot infer compatible JDK")?;
        let (url, sha) = sources::temurin(major)?;
        download::install_zip(&url, &sha, &download::root()?.join("jdk/managed"), cancel, |n,total| { let _ = tx.send(Event::Progress(n,total)); })?;
        tools = toolchain::detect(dir);
    }
    if tools.java.is_none() { return Err("JDK unavailable after setup".into()); }
    if tools.sdkmanager.is_none() {
        log(tx, "Resolving official Android command-line tools");
        let (url, sha) = sources::android_tools()?;
        let sdk_root = match &tools.sdk { Some(p) => p.clone(), None => download::root()?.join("android-sdk") };
        let dest = sdk_root.join("cmdline-tools/managed");
        download::install_zip(&url, &sha, &dest, cancel, |n,total| { let _ = tx.send(Event::Progress(n,total)); })?;
        tools = toolchain::detect(dir);
    }
    let sdk = tools.sdk.as_ref().ok_or("Android SDK unavailable after setup")?;
    let packages = provision::missing(sdk, &req);
    if !packages.is_empty() {
        let manager = tools.sdkmanager.as_ref().ok_or("SDK Manager missing")?;
        let mut cmd = provision::install_command(manager, &packages);
        cmd.arg(format!("--sdk_root={}", sdk.display()));
        tools.apply(&mut cmd);
        log(tx, "Installing SDK dependencies; licenses must already be accepted.");
        run(cmd, cancel, tx)?;
    }
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/D", "/C", "gradlew.bat", if release {"assembleRelease"} else {"assembleDebug"}, "--console=plain", "--build-cache", "--no-daemon"]).current_dir(dir);
    tools.apply(&mut cmd);
    run(cmd, cancel, tx)?;
    let found: Vec<_> = artifacts(dir).into_iter().filter(|p| {
        let variant = if release { "release" } else { "debug" };
        p.components().any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case(variant)) || p.file_stem().map(|n| n.to_string_lossy().to_ascii_lowercase().ends_with(&format!("-{variant}"))).unwrap_or(false)
    }).collect();
    log(tx, format!("Found {} APK output(s), matching selected build mode (including cached outputs).", found.len()));
    let _ = tx.send(Event::Artifacts(found));
    Ok(())
}
