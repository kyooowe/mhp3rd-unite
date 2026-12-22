use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use flate2::read::DeflateDecoder;
use thiserror::Error;

pub const SECTOR_SIZE: u64 = 2048;

#[derive(Debug, Error)]
pub enum IsoError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid ISO9660/CSO image: {0}")]
    InvalidFormat(String),
    #[error("File not found in ISO: {0}")]
    NotFound(String),
}

#[derive(Debug, Clone)]
pub struct IsoEntry {
    pub name: String,
    pub path: String,
    pub lba: u32,
    pub size: u32,
    pub is_dir: bool,
}

// Hint only after sequential reads, at most once per 256 KiB. Android
// populates its reclaimable page cache without a second userspace copy.
#[derive(Default)]
struct ReadAhead {
    #[cfg(any(test, target_os = "android"))]
    next: Option<u64>,
    #[cfg(any(test, target_os = "android"))]
    until: u64,
}

impl ReadAhead {
    #[cfg(any(test, target_os = "android"))]
    fn advance(&mut self, offset: u64, len: usize) -> Option<u64> {
        let end = offset.saturating_add(len as u64);
        if self.next.replace(end) != Some(offset) {
            self.until = 0;
            return None;
        }
        if len == 0 || end < self.until { return None; }
        self.until = end.saturating_add(256 * 1024);
        Some(end)
    }

    fn hint(&mut self, _file: &File, _offset: u64, _len: usize) {
        #[cfg(target_os = "android")]
        if let Some(start) = self.advance(_offset, _len) {
            use std::os::fd::AsRawFd;
            extern "C" {
                fn posix_fadvise64(fd: i32, offset: i64, len: i64, advice: i32) -> i32;
            }
            const POSIX_FADV_WILLNEED: i32 = 3;
            // SAFETY: borrowed descriptor remains open through this advisory call.
            unsafe { posix_fadvise64(_file.as_raw_fd(), start as i64, 256 * 1024, POSIX_FADV_WILLNEED); }
        }
    }
}

#[test]
fn prefetch_skips_random_and_overlapping_reads() {
    let mut p = ReadAhead::default();
    assert_eq!(p.advance(0, 2048), None);
    assert_eq!(p.advance(2048, 2048), Some(4096));
    assert_eq!(p.advance(4096, 2048), None);
    assert_eq!(p.advance(900000, 2048), None);
    assert_eq!(p.advance(902048, 2048), Some(904096));
}

struct CsoSource {
    ahead: ReadAhead,
    compressed: Vec<u8>,
    decoded: Vec<u8>,
    file: File,
    block_size: u32,
    total_bytes: u64,
    align: u8,
    indices: Vec<u32>,
}

impl CsoSource {
    fn open(mut file: File) -> Result<Self, IsoError> {
        file.seek(SeekFrom::Start(0))?;
        let mut hdr = [0u8; 24];
        file.read_exact(&mut hdr)?;
        if &hdr[0..4] != b"CISO" {
            return Err(IsoError::InvalidFormat("Missing CISO magic".into()));
        }

        let total_bytes = u64::from_le_bytes(hdr[8..16].try_into().unwrap());
        let block_size = u32::from_le_bytes(hdr[16..20].try_into().unwrap());
        let align = hdr[21];

        if block_size == 0 || (block_size as u64) < SECTOR_SIZE {
            return Err(IsoError::InvalidFormat(format!(
                "Unsupported CSO block size: {block_size}"
            )));
        }

        let num_blocks = (total_bytes / block_size as u64) as usize;
        let mut idx_bytes = vec![0u8; (num_blocks + 1) * 4];
        file.read_exact(&mut idx_bytes)?;

        let indices = idx_bytes
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();

        Ok(Self {
            file,
            ahead: ReadAhead::default(),
            compressed: Vec::new(),
            decoded: Vec::new(),
            block_size,
            total_bytes,
            align,
            indices,
        })
    }

    fn read_at(&mut self, offset: u64, out: &mut [u8]) -> Result<(), IsoError> {
        if offset + out.len() as u64 > self.total_bytes {
            return Err(IsoError::InvalidFormat("Read past end of CSO image".into()));
        }

        let bsize = self.block_size as u64;
        let mut written = 0usize;
        let mut cur = offset;

        while written < out.len() {
            let block_idx = (cur / bsize) as usize;
            let in_block_off = (cur % bsize) as usize;
            let to_copy = (out.len() - written).min(self.block_size as usize - in_block_off);

            let block_data = self.read_block(block_idx)?;
            out[written..written + to_copy]
                .copy_from_slice(&block_data[in_block_off..in_block_off + to_copy]);

            written += to_copy;
            cur += to_copy as u64;
        }

        Ok(())
    }

    fn read_block(&mut self, idx: usize) -> Result<&[u8], IsoError> {
        if idx + 1 >= self.indices.len() {
            return Err(IsoError::InvalidFormat("CSO block index out of range".into()));
        }

        let raw_cur = self.indices[idx];
        let raw_next = self.indices[idx + 1];
        let uncompressed = (raw_cur & 0x8000_0000) != 0;

        let start = ((raw_cur & 0x7FFF_FFFF) as u64) << self.align;
        let end = ((raw_next & 0x7FFF_FFFF) as u64) << self.align;
        let read_len = end.saturating_sub(start) as usize;

        self.file.seek(SeekFrom::Start(start))?;
        let buf = &mut self.compressed;
        buf.resize(read_len.max(self.block_size as usize), 0);
        self.file.read_exact(&mut buf[..read_len])?;
        self.ahead.hint(&self.file, start, read_len);

        if uncompressed {
            buf.truncate(self.block_size as usize);
            Ok(buf)
        } else {
            let mut dec = DeflateDecoder::new(&buf[..read_len]);
            let out = &mut self.decoded;
            out.resize(self.block_size as usize, 0);
            dec.read_exact(out)?;
            Ok(out)
        }
    }
}

enum DiscSource {
    Iso(File, ReadAhead),
    Cso(CsoSource),
}

impl DiscSource {
    fn read_at(&mut self, offset: u64, out: &mut [u8]) -> Result<(), IsoError> {
        match self {
            DiscSource::Iso(f, ahead) => {
                f.seek(SeekFrom::Start(offset))?;
                f.read_exact(out)?;
                ahead.hint(f, offset, out.len());
                Ok(())
            }
            DiscSource::Cso(cso) => cso.read_at(offset, out),
        }
    }
}

pub struct IsoReader {
    source: DiscSource,
    volume_id: String,
    is_cso: bool,
    entries: HashMap<String, IsoEntry>,
}

impl IsoReader {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, IsoError> {
        let mut file = File::open(path)?;

        let mut magic = [0u8; 4];
        file.read_exact(&mut magic)?;
        let is_cso = &magic == b"CISO";

        let mut source = if is_cso {
            DiscSource::Cso(CsoSource::open(file)?)
        } else {
            DiscSource::Iso(file, ReadAhead::default())
        };

        // Primary Volume Descriptor at sector 16
        let mut pvd = [0u8; SECTOR_SIZE as usize];
        source.read_at(16 * SECTOR_SIZE, &mut pvd)?;

        if pvd[0] != 0x01 || &pvd[1..6] != b"CD001" {
            return Err(IsoError::InvalidFormat(
                "Missing ISO9660 Primary Volume Descriptor (CD001)".into(),
            ));
        }

        let volume_id = String::from_utf8_lossy(&pvd[40..72]).trim().to_string();

        // Root directory record at offset 156
        let root_lba = u32::from_le_bytes(pvd[156 + 2..156 + 6].try_into().unwrap());
        let root_size = u32::from_le_bytes(pvd[156 + 10..156 + 14].try_into().unwrap());

        let mut reader = Self {
            source,
            volume_id,
            is_cso,
            entries: HashMap::new(),
        };

        reader.read_directory("", root_lba, root_size)?;
        Ok(reader)
    }

    pub fn volume_id(&self) -> &str {
        &self.volume_id
    }

    pub fn is_cso(&self) -> bool {
        self.is_cso
    }

    pub fn entries(&self) -> &HashMap<String, IsoEntry> {
        &self.entries
    }

    pub fn get(&self, path: &str) -> Option<&IsoEntry> {
        let norm = path.trim_start_matches('/').to_ascii_uppercase();
        self.entries.get(&norm)
    }

    pub fn read_file(&mut self, path: &str) -> Result<Vec<u8>, IsoError> {
        let entry = self
            .get(path)
            .cloned()
            .ok_or_else(|| IsoError::NotFound(path.to_string()))?;

        if entry.is_dir {
            return Err(IsoError::InvalidFormat(format!(
                "{path} is a directory, not a file"
            )));
        }

        let mut buf = vec![0u8; entry.size as usize];
        self.source
            .read_at(entry.lba as u64 * SECTOR_SIZE, &mut buf)?;
        Ok(buf)
    }

    pub fn read_range(&mut self, path: &str, offset: u64, len: usize) -> Result<Vec<u8>, IsoError> {
        let entry = self
            .get(path)
            .cloned()
            .ok_or_else(|| IsoError::NotFound(path.to_string()))?;

        if entry.is_dir {
            return Err(IsoError::InvalidFormat(format!(
                "{path} is a directory, not a file"
            )));
        }

        let avail = (entry.size as u64).saturating_sub(offset).min(len as u64) as usize;
        let mut buf = vec![0u8; avail];
        if avail > 0 {
            self.source
                .read_at(entry.lba as u64 * SECTOR_SIZE + offset, &mut buf)?;
        }
        Ok(buf)
    }

    pub fn read_lba_range(&mut self, lba: u32, offset: u64, len: usize) -> Result<Vec<u8>, IsoError> {
        let mut buf = vec![0u8; len];
        if len > 0 {
            self.source
                .read_at(lba as u64 * SECTOR_SIZE + offset, &mut buf)?;
        }
        Ok(buf)
    }

    fn read_directory(&mut self, prefix: &str, lba: u32, size: u32) -> Result<(), IsoError> {
        let mut buf = vec![0u8; size as usize];
        self.source.read_at(lba as u64 * SECTOR_SIZE, &mut buf)?;

        let mut subdirs = Vec::new();
        let mut offset = 0usize;

        while offset < buf.len() {
            let rec_len = buf[offset] as usize;
            if rec_len == 0 {
                let next_sector = ((offset / SECTOR_SIZE as usize) + 1) * SECTOR_SIZE as usize;
                if next_sector >= buf.len() {
                    break;
                }
                offset = next_sector;
                continue;
            }
            if offset + rec_len > buf.len() || rec_len < 34 {
                break;
            }

            let rec = &buf[offset..offset + rec_len];
            let entry_lba = u32::from_le_bytes(rec[2..6].try_into().unwrap());
            let entry_size = u32::from_le_bytes(rec[10..14].try_into().unwrap());
            let flags = rec[25];
            let id_len = rec[32] as usize;

            if 33 + id_len <= rec_len && id_len > 0 {
                let raw_id = &rec[33..33 + id_len];
                if raw_id != [0x00] && raw_id != [0x01] {
                    let name_full = String::from_utf8_lossy(raw_id);
                    let name = name_full
                        .split(';')
                        .next()
                        .unwrap_or(&name_full)
                        .to_string();

                    let full_path = if prefix.is_empty() {
                        name.clone()
                    } else {
                        format!("{prefix}/{name}")
                    };
                    let key = full_path.to_ascii_uppercase();
                    let is_dir = (flags & 0x02) != 0;

                    self.entries.insert(
                        key,
                        IsoEntry {
                            name,
                            path: full_path.clone(),
                            lba: entry_lba,
                            size: entry_size,
                            is_dir,
                        },
                    );

                    if is_dir {
                        subdirs.push((full_path, entry_lba, entry_size));
                    }
                }
            }

            offset += rec_len;
        }

        for (sub_path, sub_lba, sub_size) in subdirs {
            self.read_directory(&sub_path, sub_lba, sub_size)?;
        }

        Ok(())
    }
}
