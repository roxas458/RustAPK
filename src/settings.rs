use std::{path::PathBuf, io};
#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub project: Option<PathBuf>,
    pub release: bool,
    pub russian: bool,
    pub light: bool,
}
fn path() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|p| p.join("RustAPK/settings.json")).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound,"LOCALAPPDATA missing"))
}
pub fn load() -> Settings {
    path().ok().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
pub fn save(s: &Settings) -> Result<(), Box<dyn std::error::Error>> {
    let p = path()?;
    let parent = p.parent().ok_or("Missing settings directory")?;
    std::fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(tmp.as_file_mut(), s)?;
    tmp.as_file().sync_all()?;
    tmp.persist(p)?;
    Ok(())
}
