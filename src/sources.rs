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

pub fn android_tools() -> Result<(String,String), Box<dyn std::error::Error + Send + Sync>> {
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(30)).build()?;
    let body = client.get("https://dl.google.com/android/repository/repository2-1.xml").send()?.error_for_status()?.text()?;
    let doc = roxmltree::Document::parse(&body)?;
    fn child<'a,'b>(n: roxmltree::Node<'a,'b>, name: &str) -> Option<roxmltree::Node<'a,'b>> {
        n.children().find(|c| c.is_element() && c.tag_name().name() == name)
    }
    let mut best: Option<(Vec<u32>,String,String)> = None;
    for p in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "remotePackage") {
        let path = p.attribute("path").unwrap_or("");
        if !path.starts_with("cmdline-tools;") { continue; }
        if child(p,"channelRef").and_then(|n| n.attribute("ref")).unwrap_or("channel-0") != "channel-0" { continue; }
        let Some(rev) = child(p,"revision") else { continue };
        let version: Vec<u32> = ["major","minor","micro"].iter().map(|k| child(rev,k).and_then(|n| n.text()).and_then(|s| s.parse().ok()).unwrap_or(0)).collect();
        for a in p.descendants().filter(|n| n.is_element() && n.tag_name().name() == "archive") {
            if child(a,"host-os").and_then(|n| n.text()) != Some("windows") { continue; }
            let Some(c) = child(a,"complete") else { continue };
            let Some(file) = child(c,"url").and_then(|n| n.text()) else { continue };
            let Some(hash) = child(c,"checksum").and_then(|n| n.text()) else { continue };
            if !file.starts_with("commandlinetools-win-") || !file.ends_with(".zip") || !file.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) { continue; }
            // Do not silently downgrade verification when metadata only offers SHA-1.
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) { continue; }
            if best.as_ref().map(|(v,_,_)| &version > v).unwrap_or(true) {
                best = Some((version.clone(),format!("https://dl.google.com/android/repository/{file}"),hash.to_owned()));
            }
        }
    }
    best.map(|(_,url,hash)| (url,hash)).ok_or_else(|| "Google metadata has no stable Windows command-line tools with SHA-256; use official verified ZIP installation.".into())
}
