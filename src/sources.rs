use std::time::Duration;
pub fn temurin(major: u32) -> Result<(String,String), Box<dyn std::error::Error + Send + Sync>> {
    if ![8, 11, 17, 21].contains(&major) { return Err("Unsupported JDK version".into()); }
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(30)).build()?;
    let url = format!("https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture=x64&image_type=jdk&os=windows&vendor=eclipse");
    let body = client.get(url).send()?.error_for_status()?.text()?;
    let data: serde_json::Value = serde_json::from_str(&body)?;
    let package = &data[0]["binary"]["package"];
    let link = package["link"].as_str().ok_or("Missing JDK download URL")?;
    let checksum = package["checksum"].as_str().ok_or("Missing JDK checksum")?;
    if !link.starts_with("https://github.com/adoptium/") || !link.ends_with(".zip") || checksum.len() != 64 || !checksum.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("Unexpected Temurin metadata".into()); }
    Ok((link.into(),checksum.into()))
}
