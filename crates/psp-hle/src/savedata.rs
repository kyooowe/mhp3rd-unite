use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::memory::PspMemory;

pub(crate) const LOAD_NO_DATA: u32 = 0x8011_0307;
const LOAD_ACCESS_ERROR: u32 = 0x8011_0305;
const LOAD_BAD_PARAMS: u32 = 0x8011_0308;
const SAVE_ACCESS_ERROR: u32 = 0x8011_0385;
const SAVE_BAD_PARAMS: u32 = 0x8011_0388;
const SIZES_NO_DATA: u32 = 0x8011_03c7;
const SIZES_BAD_PARAMS: u32 = 0x8011_03c8;
const CLUSTER_SIZE: u32 = 32 * 1024;

pub(crate) fn run(mem: &mut PspMemory, params: u32, root: Option<&Path>, create_only: bool) -> u32 {
    let mode = mem.read_u32(params + 0x30);
    if mode == 8 {
        return query_sizes(mem, params, root);
    }
    let saving = matches!(mode, 1 | 3);
    if !saving && !matches!(mode, 0 | 2) {
        return if matches!(mode, 4 | 6 | 10 | 12) {
            LOAD_NO_DATA
        } else {
            0x8011_0328 // Unsupported savedata operation.
        };
    }
    let bad_params = if saving {
        SAVE_BAD_PARAMS
    } else {
        LOAD_BAD_PARAMS
    };
    let access_error = if saving {
        SAVE_ACCESS_ERROR
    } else {
        LOAD_ACCESS_ERROR
    };
    let Some(root) = root else {
        return if saving {
            SAVE_ACCESS_ERROR
        } else {
            LOAD_NO_DATA
        };
    };
    let Some((folder, file)) = save_name(mem, params) else {
        return bad_params;
    };
    let buffer = mem.read_u32(params + 0x74);
    let capacity = mem.read_u32(params + 0x78) as usize;
    if !mem.is_valid_range(buffer, capacity) || capacity == 0 {
        return bad_params;
    }
    let path = match save_path(root, &folder, &file, saving) {
        Ok(path) => path,
        Err(err) if !saving && err.kind() == io::ErrorKind::NotFound => return LOAD_NO_DATA,
        Err(_) => return access_error,
    };
    if saving {
        let size = mem.read_u32(params + 0x7c) as usize;
        if size > capacity {
            return bad_params;
        }
        let Some(bytes) = mem.read_slice(buffer, size) else {
            return bad_params;
        };
        return match write_save(&path, bytes, create_only) {
            Ok(()) => 0,
            Err(_) => SAVE_ACCESS_ERROR,
        };
    }

    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return LOAD_NO_DATA,
        Err(_) => return LOAD_ACCESS_ERROR,
    };
    let mut bytes = Vec::new();
    if file
        .take(capacity as u64 + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return LOAD_ACCESS_ERROR;
    }
    if bytes.len() > capacity {
        return LOAD_BAD_PARAMS;
    }
    mem.write_bytes(buffer, &bytes);
    mem.write_u32(params + 0x7c, bytes.len() as u32);
    0
}

fn save_name(mem: &PspMemory, params: u32) -> Option<(String, String)> {
    let game = name_field(mem, params + 0x3c, 13)?;
    let slot = name_field(mem, params + 0x4c, 20)?;
    let file = name_field(mem, params + 0x64, 13)?;
    Some((save_folder(game, slot)?, path_component(file)?))
}

fn name_field(mem: &PspMemory, addr: u32, len: usize) -> Option<&str> {
    let bytes = mem.read_slice(addr, len)?;
    std::str::from_utf8(bytes.split(|&byte| byte == 0).next()?).ok()
}

pub(crate) fn is_portable_3rd_character_save(mem: &PspMemory, params: u32) -> bool {
    name_field(mem, params + 0x3c, 13) == Some("ULJM05800")
        && name_field(mem, params + 0x64, 13) == Some("MHP3RD.BIN")
}

fn path_component(name: &str) -> Option<String> {
    if name.is_empty()
        || name.starts_with('.')
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return None;
    }
    Some(name.to_ascii_uppercase())
}

fn save_folder(game: &str, slot: &str) -> Option<String> {
    let mut folder = path_component(game)?;
    if !matches!(slot, "" | "<>") {
        folder.push_str(&path_component(slot)?);
    }
    Some(folder)
}

fn save_path(root: &Path, folder: &str, file: &str, create: bool) -> io::Result<PathBuf> {
    if create {
        fs::create_dir_all(root)?;
    }
    let root = root.canonicalize()?;
    let directory = root.join(folder);
    if create {
        if let Err(err) = fs::create_dir(&directory) {
            if err.kind() != io::ErrorKind::AlreadyExists {
                return Err(err);
            }
        }
    }
    let directory = directory.canonicalize()?;
    if !directory.is_dir() || directory.parent() != Some(root.as_path()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // Runtime saves are raw guest buffers. Keep them separate from imported PSP files.
    let path = directory.join(format!("{file}.runtime"));
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => Ok(path),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(path),
        Ok(_) => Err(io::ErrorKind::PermissionDenied.into()),
        Err(err) => Err(err),
    }
}

fn write_save(path: &Path, bytes: &[u8], create_only: bool) -> io::Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let temp = path.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed),
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| {
        if create_only {
            // Publish the complete file without replacing a save that appeared
            // after the game confirmed this was an empty slot.
            fs::hard_link(&temp, path)
        } else {
            fs::rename(&temp, path)
        }
    });
    if create_only || result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn query_sizes(mem: &mut PspMemory, params: u32, root: Option<&Path>) -> u32 {
    if mem.read_u32(params) < 0x5dc || !mem.is_valid_range(params, 0x5dc) {
        return SIZES_BAD_PARAMS;
    }
    let free = mem.read_u32(params + 0x5d0);
    let existing = mem.read_u32(params + 0x5d4);
    let needed = mem.read_u32(params + 0x5d8);
    for (addr, size) in [(free, 20), (existing, 64), (needed, 28)] {
        if addr != 0 && !mem.is_valid_range(addr, size) {
            return SIZES_BAD_PARAMS;
        }
    }
    if free != 0 {
        // Emulate a 1 GiB Memory Stick. Actual writes still report host I/O errors.
        const STICK_SIZE: u32 = 1024 * 1024 * 1024;
        mem.write_u32(free, CLUSTER_SIZE);
        mem.write_u32(free + 4, STICK_SIZE / CLUSTER_SIZE);
        mem.write_u32(free + 8, STICK_SIZE / 1024);
        mem.write_bytes(free + 12, b"1 GB\0\0\0\0");
    }
    if needed != 0 {
        let data_size = mem.read_u32(params + 0x7c);
        let clusters = data_size.div_ceil(CLUSTER_SIZE) + 2; // File, directory, and metadata.
        write_used_space(mem, needed, clusters);
    }
    if existing == 0 {
        return 0;
    }
    let size = (|| {
        let folder = save_folder(
            name_field(mem, existing, 13)?,
            name_field(mem, existing + 16, 20)?,
        )?;
        let file = path_component(name_field(mem, params + 0x64, 13)?)?;
        let path = save_path(root?, &folder, &file, false).ok()?;
        Some(fs::metadata(path).ok()?.len().min(u32::MAX as u64) as u32)
    })();
    write_used_space(mem, existing + 36, size.unwrap_or(0).div_ceil(CLUSTER_SIZE));
    if size.is_some() {
        0
    } else {
        SIZES_NO_DATA
    }
}

fn write_used_space(mem: &mut PspMemory, addr: u32, clusters: u32) {
    let kilobytes = clusters * (CLUSTER_SIZE / 1024);
    let text = if kilobytes >= 1024 {
        format!("{} MB", kilobytes.div_ceil(1024))
    } else {
        format!("{kilobytes} KB")
    };
    let mut label = [0; 8];
    let len = text.len().min(label.len() - 1);
    label[..len].copy_from_slice(&text.as_bytes()[..len]);
    mem.write_u32(addr, clusters);
    mem.write_u32(addr + 4, kilobytes);
    mem.write_bytes(addr + 8, &label);
    mem.write_u32(addr + 16, kilobytes);
    mem.write_bytes(addr + 20, &label);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::RAM_BASE;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn memory_stick_check_and_character_save_use_the_same_slot() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("mhp3rd-savedata-{}-{stamp}", std::process::id()));
        let mut mem = PspMemory::new();
        let params = RAM_BASE;
        let free = RAM_BASE + 0x1000;
        let existing = RAM_BASE + 0x1100;
        let needed = RAM_BASE + 0x1200;
        let buffer = RAM_BASE + 0x1300;
        mem.write_u32(params, 0x600);
        mem.write_bytes(params + 0x3c, b"ULJM05800\0");
        mem.write_bytes(params + 0x64, b"MHP3RD.BIN\0");
        mem.write_u32(params + 0x74, buffer);
        mem.write_u32(params + 0x78, 1024);
        mem.write_u32(params + 0x7c, 4);
        mem.write_u32(params + 0x5d0, free);
        mem.write_u32(params + 0x5d4, existing);
        mem.write_u32(params + 0x5d8, needed);
        mem.write_bytes(existing, b"ULJM05800\0");

        mem.write_u32(params + 0x30, 8);
        assert_eq!(run(&mut mem, params, Some(&root), false), SIZES_NO_DATA);
        assert_eq!(mem.read_u32(free), CLUSTER_SIZE);
        assert_eq!(mem.read_u32(needed), 3);
        mem.write_u32(params + 0x30, 1);
        mem.write_bytes(buffer, b"save");
        assert_eq!(run(&mut mem, params, Some(&root), true), 0);
        fs::write(root.join("ULJM05800").join("MHP3RD.BIN"), b"imported").unwrap();
        mem.write_bytes(buffer, b"next");
        assert_eq!(run(&mut mem, params, Some(&root), true), SAVE_ACCESS_ERROR);
        assert_eq!(
            fs::read(root.join("ULJM05800").join("MHP3RD.BIN.runtime")).unwrap(),
            b"save"
        );
        assert_eq!(run(&mut mem, params, Some(&root), false), 0);
        mem.write_u32(params + 0x30, 8);
        assert_eq!(run(&mut mem, params, Some(&root), false), 0);
        assert_eq!(mem.read_u32(existing + 36), 1);

        mem.write_u32(params + 0x30, 0);
        mem.fill_bytes(buffer, 0, 1024);
        assert_eq!(run(&mut mem, params, Some(&root), false), 0);
        assert_eq!(mem.read_slice(buffer, 4), Some(b"next".as_slice()));
        assert_eq!(mem.read_u32(params + 0x7c), 4);
        assert_eq!(
            fs::read(root.join("ULJM05800").join("MHP3RD.BIN")).unwrap(),
            b"imported"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
