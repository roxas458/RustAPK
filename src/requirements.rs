use std::{fs, path::Path};

#[derive(Default, Debug, PartialEq)]
pub struct Requirements {
    pub compile_sdk: Option<u32>,
    pub ndk: Option<String>,
    pub gradle: Option<String>,
    pub java_hint: Option<u32>,
}
fn literal(line: &str, key: &str) -> Option<String> {
    let line = line.trim();
    let rest = line.strip_prefix(key)?;
    if !rest.starts_with(|c: char| c.is_whitespace() || c == '=') { return None; }
    let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '=');
    let value = if let Some(rest) = rest.strip_prefix('"') { rest.split('"').next()? }
        else if let Some(rest) = rest.strip_prefix('\'') { rest.split('\'').next()? }
        else { rest.split_whitespace().next()? };
    let value = value.trim_end_matches(';');
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_digit() || c == '.') { return None; }
    Some(value.to_owned())
}
pub fn detect(root: &Path) -> Requirements {
    let mut result = Requirements::default();
    let mut dirs = vec![root.to_path_buf()];
    for _ in 0..4 {
        let mut next = Vec::new();
        for dir in dirs {
            for name in ["build.gradle", "build.gradle.kts"] {
                if let Ok(source) = fs::read_to_string(dir.join(name)) {
                    for line in source.lines() {
                        if let Some(n) = literal(line, "compileSdk").or_else(|| literal(line, "compileSdkVersion")).and_then(|v| v.parse::<u32>().ok()) {
                            result.compile_sdk = Some(result.compile_sdk.unwrap_or(0).max(n));
                        }
                        if let Some(v) = literal(line, "ndkVersion") { result.ndk = Some(v); }
                    }
                }
            }
            if let Ok(entries) = fs::read_dir(dir) {
                for e in entries.flatten() {
                    let name = e.file_name();
                    if ["build", ".git", ".gradle", "node_modules", ".idea"].iter().any(|n| name == std::ffi::OsStr::new(n)) { continue; }
                    if e.file_type().map(|t| t.is_dir()).unwrap_or(false) { next.push(e.path()); }
                }
            }
        }
        dirs = next;
    }
    if let Ok(s) = fs::read_to_string(root.join("gradle/wrapper/gradle-wrapper.properties")) {
        for line in s.lines() {
            if let Some(url) = line.strip_prefix("distributionUrl=") {
                if let Some(name) = url.rsplit('/').next().and_then(|n| n.strip_prefix("gradle-")) {
                    result.gradle = name.strip_suffix("-bin.zip").or_else(|| name.strip_suffix("-all.zip")).map(str::to_owned);
                }
            }
        }
    }
    result.java_hint = result.gradle.as_ref().and_then(|v| v.split('.').next()?.parse::<u32>().ok()).and_then(|major| match major { 8 => Some(17), 9 => Some(17), _ => None });
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn literals() {
        assert_eq!(literal("compileSdk = 35", "compileSdk").as_deref(), Some("35"));
        assert_eq!(literal("ndkVersion '27.0.12077973'", "ndkVersion").as_deref(), Some("27.0.12077973"));
        assert_eq!(literal("compileSdk = libs.versions.sdk", "compileSdk"), None);
    }
}
