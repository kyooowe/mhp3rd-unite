use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct SaveSlot {
    pub folder_name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub has_sfo: bool,
}

pub fn savedata_dir() -> PathBuf {
    PathBuf::from("savedata")
}

pub fn backups_dir() -> PathBuf {
    PathBuf::from("savedata_backups")
}

pub fn scan_saves() -> Vec<SaveSlot> {
    let dir = savedata_dir();
    if !dir.exists() {
        let _ = fs::create_dir_all(&dir);
        return Vec::new();
    }

    let mut slots = Vec::new();
    let Ok(rd) = fs::read_dir(&dir) else {
        return slots;
    };

    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let folder_name = entry.file_name().to_string_lossy().to_string();
        let has_sfo = path.join("PARAM.SFO").exists();
        let size_bytes = dir_size(&path);
        slots.push(SaveSlot {
            folder_name,
            path,
            size_bytes,
            has_sfo,
        });
    }

    slots.sort_by(|a, b| a.folder_name.cmp(&b.folder_name));
    slots
}

pub fn import_save_folder(src: &Path) -> io::Result<PathBuf> {
    let name = src
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid folder name"))?;
    let dest = savedata_dir().join(name);
    copy_dir_all(src, &dest)?;
    Ok(dest)
}

pub fn export_save_folder(slot: &SaveSlot, dest_parent: &Path) -> io::Result<PathBuf> {
    let dest = dest_parent.join(&slot.folder_name);
    copy_dir_all(&slot.path, &dest)?;
    Ok(dest)
}

pub fn backup_all_saves() -> io::Result<PathBuf> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dest = backups_dir().join(format!("backup_{ts}"));
    copy_dir_all(&savedata_dir(), &dest)?;
    Ok(dest)
}

fn copy_dir_all(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dst_path)?;
        } else {
            fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            total += dir_size(&p);
        } else if let Ok(meta) = entry.metadata() {
            total += meta.len();
        }
    }
    total
}
