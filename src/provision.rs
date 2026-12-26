use std::{path::Path, process::{Command, Stdio}};

#[derive(Clone, Copy)]
pub enum Package { PlatformTools, Platform35, BuildTools35 }
impl Package {
    pub fn id(self) -> &'static str {
        match self {
            Self::PlatformTools => "platform-tools",
            Self::Platform35 => "platforms;android-35",
            Self::BuildTools35 => "build-tools;35.0.0",
        }
    }
}
pub fn install_command(manager: &Path, packages: &[Package]) -> Command {
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/D", "/C"]).arg(manager).arg("--install");
    for package in packages { cmd.arg(package.id()); }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}
pub fn missing(sdk: &Path) -> Vec<Package> {
    let mut packages = Vec::new();
    if !sdk.join("platform-tools/adb.exe").is_file() { packages.push(Package::PlatformTools); }
    if !sdk.join("platforms/android-35/android.jar").is_file() { packages.push(Package::Platform35); }
    if !sdk.join("build-tools/35.0.0/aapt2.exe").is_file() { packages.push(Package::BuildTools35); }
    packages
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_names() {
        assert_eq!(Package::Platform35.id(), "platforms;android-35");
        assert_eq!(Package::BuildTools35.id(), "build-tools;35.0.0");
    }
}
