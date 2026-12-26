use std::{env, path::{Path, PathBuf}, process::Command};

#[derive(Default, Debug)]
pub struct Toolchain {
    pub java: Option<PathBuf>,
    pub sdk: Option<PathBuf>,
    pub ndk: Option<PathBuf>,
    pub sdkmanager: Option<PathBuf>,
}
fn env_path(key: &str) -> Option<PathBuf> { env::var_os(key).map(PathBuf::from) }
fn children(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(p).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    v.sort(); v.reverse(); v
}
pub fn detect(project: &Path) -> Toolchain {
    let mut javas: Vec<_> = env_path("JAVA_HOME").into_iter().collect();
    if let Some(p) = env_path("ProgramFiles") {
        javas.push(p.join("Android/Android Studio/jbr"));
        for vendor in ["Java", "Eclipse Adoptium", "Microsoft"] { javas.extend(children(&p.join(vendor))); }
    }
    if let Ok(root) = crate::download::root() {
        let managed = root.join("jdk/managed");
        javas.push(managed.clone());
        javas.extend(children(&managed));
    }
    let hint = crate::requirements::detect(project).java_hint;
    let java = javas.into_iter().find(|p| {
        if !p.join("bin/java.exe").is_file() || !p.join("bin/javac.exe").is_file() { return false; }
        let major = std::fs::read_to_string(p.join("release")).ok().and_then(|s| {
            let v = s.lines().find_map(|l| l.strip_prefix("JAVA_VERSION="))?.trim_matches('"');
            let v = v.strip_prefix("1.").unwrap_or(v);
            v.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok()
        });
        hint.map(|h| major == Some(h)).unwrap_or(true)
    });
    let mut sdks = Vec::new();
    if let Ok(s) = std::fs::read_to_string(project.join("local.properties")) {
        for line in s.lines() {
            if let Some(v) = line.strip_prefix("sdk.dir=") { sdks.push(PathBuf::from(v.trim().replace("\\:", ":").replace("\\\\", "\\"))); }
        }
    }
    sdks.extend(env_path("ANDROID_HOME"));
    sdks.extend(env_path("ANDROID_SDK_ROOT"));
    if let Some(p) = env_path("LOCALAPPDATA") { sdks.push(p.join("Android/Sdk")); }
    if let Ok(root) = crate::download::root() { sdks.push(root.join("android-sdk")); }
    let sdk = sdks.into_iter().find(|p| p.is_dir());
    let ndk = sdk.as_ref().and_then(|p| children(&p.join("ndk")).into_iter().find(|p| p.join("source.properties").is_file()));
    let sdkmanager = sdk.as_ref().and_then(|p| {
        let root = p.join("cmdline-tools");
        let mut candidates = vec![root.join("latest")];
        candidates.extend(children(&root));
        candidates.push(root.join("managed/cmdline-tools"));
        candidates.into_iter().map(|p| p.join("bin/sdkmanager.bat")).find(|p| p.is_file())
    });
    Toolchain { java, sdk, ndk, sdkmanager }
}
impl Toolchain {
    pub fn apply(&self, cmd: &mut Command) {
        if let Some(p) = &self.java { cmd.env("JAVA_HOME", p); }
        if let Some(p) = &self.sdk { cmd.env("ANDROID_HOME", p).env("ANDROID_SDK_ROOT", p); }
    }
    pub fn report(&self) -> String {
        fn show(p: &Option<PathBuf>) -> String { p.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not detected".into()) }
        format!("JDK: {}\nSDK: {}\nNDK: {}\nSDK Manager: {}\n", show(&self.java), show(&self.sdk), show(&self.ndk), show(&self.sdkmanager))
    }
}
