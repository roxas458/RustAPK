use std::{fs, io::{self, Read, Write}, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering}, time::Duration};
use sha2::{Digest, Sha256};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) { Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled")) } else { Ok(()) }
}
pub fn root() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|p| p.join("RustAPK/toolchains"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA missing"))
}
pub fn install_zip(url: &str, expected: &str, destination: &Path, cancel: &AtomicBool, mut progress: impl FnMut(u64, Option<u64>)) -> Result<()> {
    if !url.starts_with("https://") || expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("HTTPS and trusted SHA-256 required".into()); }
    if destination.exists() { return Err("Destination already exists".into()); }
    let parent = destination.parent().ok_or("Missing destination parent")?;
    fs::create_dir_all(parent)?;
    let stage = tempfile::tempdir_in(parent)?;
    let mut archive = tempfile::tempfile_in(parent)?;
    let client = reqwest::blocking::Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(1800)).redirect(reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 || attempt.url().scheme() != "https" { return attempt.error("Unsafe redirect"); }
        match attempt.url().host_str() {
            Some("github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com" | "download.java.net" | "dl.google.com") => attempt.follow(),
            _ => attempt.error("Unexpected redirect host"),
        }
    })).build()?;
    let mut response = client.get(url).send()?.error_for_status()?;
    if !response.status().is_success() { return Err("Unexpected download status".into()); }
    let total = response.content_length();
    let mut count = 0u64;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        check(cancel)?;
        let n = response.read(&mut buf)?;
        if n == 0 { break; }
        count += n as u64;
        if count > 4 * 1024 * 1024 * 1024u64 { return Err("Archive exceeds size limit".into()); }
        hash.update(&buf[..n]); archive.write_all(&buf[..n])?; progress(count, total);
    }
    if !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(expected) { return Err("SHA-256 mismatch".into()); }
    use std::io::{Seek, SeekFrom};
    archive.seek(SeekFrom::Start(0))?;
    let mut zip = zip::ZipArchive::new(archive)?;
    let mut expanded = 0u64;
    for i in 0..zip.len() {
        check(cancel)?;
        let mut entry = zip.by_index(i)?;
        let path = entry.enclosed_name().ok_or("Unsafe archive path")?;
        if path.components().any(|c| match c { std::path::Component::Normal(n) => n.to_string_lossy().contains(':'), _ => true }) { return Err("Unsafe path component".into()); }
        if entry.unix_mode().map(|m| m & 0o170000 == 0o120000).unwrap_or(false) { return Err("Symbolic links not supported".into()); }
        let target = stage.path().join(path);
        if entry.is_dir() { fs::create_dir_all(target)?; continue; }
        if let Some(p) = target.parent() { fs::create_dir_all(p)?; }
        let mut out = fs::OpenOptions::new().write(true).create_new(true).open(target)?;
        loop {
            check(cancel)?;
            let n = entry.read(&mut buf)?;
            if n == 0 { break; }
            expanded += n as u64;
            if expanded > 12 * 1024 * 1024 * 1024u64 { return Err("Expanded archive exceeds size limit".into()); }
            out.write_all(&buf[..n])?;
        }
    }
    check(cancel)?;
    fs::rename(stage.path(), destination)?;
    Ok(())
}
