//! Hash-matched custom HD texture pack loader and optional texture dumper.
//!
//! Replacement files are matched by the 64-bit FNV-1a hash of the decoded
//! native RGBA texture (`<16-hex-hash>.png` or `.webp`), scanned recursively
//! from the configured pack directory. When no pack directory is configured or
//! no files match, lookups are a single `Option::None` branch with zero I/O.

use std::fs;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

const MAX_DIMENSION: u32 = 2048;

/// Decoder callback provided by the host launcher (reusing its existing `image`
/// crate so `psp-hle` adds no extra dependencies). Returns `(width, height,
/// rgba_u32_pixels)` in `0xAABBGGRR` layout.
pub type ImageDecoder = fn(&[u8]) -> Option<(u32, u32, Vec<u32>)>;

/// Encoder callback for optional texture dumping (`MHP3RD_DUMP_TEXTURES`).
pub type ImageEncoder = fn(&Path, u32, u32, &[u32]) -> bool;

/// Fast, deterministic 64-bit FNV-1a hash of a decoded native RGBA texture.
/// Includes `(width, height)` so differently sized textures can never collide.
pub fn hash_rgba(width: u32, height: u32, pixels: &[u32]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in width.to_le_bytes().into_iter().chain(height.to_le_bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    for &b in bytemuck::cast_slice::<u32, u8>(pixels) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub struct TexturePack {
    entries: FxHashMap<u64, PathBuf>,
    decoder: ImageDecoder,
}

impl TexturePack {
    /// Recursively scan `dir` for `<16-hex-hash>.png` or `.webp` replacements.
    pub fn scan(dir: impl AsRef<Path>, decoder: ImageDecoder) -> Self {
        let mut entries = FxHashMap::default();
        collect_dir(dir.as_ref(), &mut entries);
        Self { entries, decoder }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn load(&self, hash: u64) -> Option<(u32, u32, Vec<u32>)> {
        let path = self.entries.get(&hash)?;
        let bytes = fs::read(path).ok()?;
        let (w, h, pixels) = (self.decoder)(&bytes)?;
        if w == 0 || h == 0 || w > MAX_DIMENSION || h > MAX_DIMENSION {
            return None;
        }
        if pixels.len() != (w as usize).checked_mul(h as usize)? {
            return None;
        }
        Some((w, h, pixels))
    }
}

pub struct TextureDumper {
    dir: PathBuf,
    encoder: ImageEncoder,
    seen: FxHashSet<u64>,
}

impl TextureDumper {
    pub fn new(dir: impl AsRef<Path>, encoder: ImageEncoder) -> Option<Self> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).ok()?;
        Some(Self {
            dir,
            encoder,
            seen: FxHashSet::default(),
        })
    }

    pub fn dump_once(&mut self, hash: u64, width: u32, height: u32, pixels: &[u32]) {
        if !self.seen.insert(hash) {
            return;
        }
        let path = self.dir.join(format!("{hash:016x}.png"));
        if path.exists() {
            return;
        }
        let _ = (self.encoder)(&path, width, height, pixels);
    }
}

fn collect_dir(dir: &Path, entries: &mut FxHashMap<u64, PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dir(&path, entries);
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("png") && !ext.eq_ignore_ascii_case("webp") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem.len() != 16 {
            continue;
        }
        if let Ok(hash) = u64::from_str_radix(stem, 16) {
            entries.insert(hash, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_decode(bytes: &[u8]) -> Option<(u32, u32, Vec<u32>)> {
        if bytes == b"ok" {
            Some((2, 2, vec![0xFF11_2233; 4]))
        } else {
            Some((4096, 4096, Vec::new()))
        }
    }

    #[test]
    fn hash_depends_on_dimensions_and_pixels() {
        let a = hash_rgba(2, 2, &[1, 2, 3, 4]);
        let b = hash_rgba(4, 1, &[1, 2, 3, 4]);
        let c = hash_rgba(2, 2, &[1, 2, 3, 5]);
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_eq!(a, hash_rgba(2, 2, &[1, 2, 3, 4]));
    }

    #[test]
    fn scans_nested_hashes_and_rejects_oversized_replacements() {
        let root = std::env::temp_dir().join(format!("mhp3rd-texpack-{}", std::process::id()));
        let sub = root.join("monsters");
        fs::create_dir_all(&sub).unwrap();
        let good = 0x0123_4567_89ab_cdefu64;
        let big = 0xfedc_ba98_7654_3210u64;
        fs::write(sub.join(format!("{good:016x}.png")), b"ok").unwrap();
        fs::write(root.join(format!("{big:016x}.webp")), b"big").unwrap();
        fs::write(root.join("readme.txt"), b"ignore").unwrap();
        fs::write(root.join("short.png"), b"ignore").unwrap();

        let pack = TexturePack::scan(&root, fake_decode);
        assert_eq!(pack.len(), 2);
        assert_eq!(pack.load(good), Some((2, 2, vec![0xFF11_2233; 4])));
        assert_eq!(pack.load(big), None);
        assert_eq!(pack.load(0), None);
        let _ = fs::remove_dir_all(&root);
    }
}
