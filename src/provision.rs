use std::{path::Path, process::{Command, Stdio}};
use crate::requirements::Requirements;

pub fn install_command(manager: &Path, packages: &[String]) -> Command {
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/D", "/C"]).arg(manager).arg("--install");
    for package in packages { cmd.arg(package); }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}
pub fn missing(sdk: &Path, req: &Requirements) -> Vec<String> {
    let mut packages = Vec::new();
    if !sdk.join("platform-tools/adb.exe").is_file() { packages.push("platform-tools".into()); }
    if let Some(api) = req.compile_sdk {
        if !sdk.join(format!("platforms/android-{api}/android.jar")).is_file() {
            packages.push(format!("platforms;android-{api}"));
        }
    }
    if let Some(ndk) = &req.ndk {
        if !sdk.join("ndk").join(ndk).join("source.properties").is_file() {
            packages.push(format!("ndk;{ndk}"));
        }
    }
    packages
}
