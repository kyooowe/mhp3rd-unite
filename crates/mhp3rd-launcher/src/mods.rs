use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, Default)]
struct ModManifest {
    name: Option<String>,
    author: Option<String>,
    version: Option<String>,
    description: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ModEntry {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub path: PathBuf,
    pub file_count: usize,
}

pub fn mods_dir() -> PathBuf {
    PathBuf::from("mods")
}

pub fn scan_mods() -> Vec<ModEntry> {
    let dir = mods_dir();
    if !dir.exists() {
        let _ = fs::create_dir_all(&dir);
        return Vec::new();
    }

    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(&dir) else {
        return out;
    };

    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        let manifest_path = path.join("mod.toml");
        let manifest: ModManifest = fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default();

        let file_count = count_files(&path);
        out.push(ModEntry {
            name: manifest.name.unwrap_or_else(|| id.clone()),
            author: manifest.author.unwrap_or_else(|| "Unknown".into()),
            version: manifest.version.unwrap_or_else(|| "1.0".into()),
            description: manifest.description.unwrap_or_default(),
            id,
            path,
            file_count,
        });
    }

    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn count_files(dir: &Path) -> usize {
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            total += count_files(&p);
        } else if p.file_name().and_then(|n| n.to_str()) != Some("mod.toml") {
            total += 1;
        }
    }
    total
}
