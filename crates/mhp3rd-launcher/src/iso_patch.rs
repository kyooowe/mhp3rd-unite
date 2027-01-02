//! In-place NPJB40001 Hall patch. The factory EBOOT stays at LBA 544.
//! Only the volume size and the EBOOT directory extent change in existing sectors.
use sha1::{Digest, Sha1};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const ORIGINAL: u64 = 1_323_565_056;
const SECTOR: u64 = 2048;
const RECORD: u64 = 0xc098;
const VOLUME: u64 = 0x8050;
const LEGACY_PATCH_ID: &str = "e993f49fe5074817c8350c5df33ce02d3df9d1c5";
const PATCH_ID: &str = "a554832d3e0d87c1ca8ae938972a9c792e283592";
const ATTACK_PATCH_ID: &str = "6612dd4b24ec8675b055ac436fec26728cf4ce0a";
const HP_ONLY_PATCH_ID: &str = "0f61b566c36919b5ec634115374a843ec7357b7c";
const MODULE: &[u8] = include_bytes!("../../../tools/grank/hall.dat");
const SPACE: usize = 0x3000;
pub const ELF_LEN: usize = 2_273_880 + SPACE;
const EXTRA: u64 = (ELF_LEN as u64).div_ceil(SECTOR) * SECTOR;

fn require(ok: bool, msg: &str) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, msg))
    }
}

// Revision fingerprints, not authentication.
fn fingerprint(data: &[u8]) -> String {
    format!("{:x}", Sha1::digest(data))
}

pub(crate) fn executable(mut elf: Vec<u8>) -> io::Result<Vec<u8>> {
    require(
        fingerprint(&elf) == "570ce5bc9b5afc0e09b294f070606eb90c98831f",
        "Wrong system files. Extract System from the original NPJB40001 ISO first.",
    )?;
    let word = |b: &[u8], i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let off = word(&elf, 56) as usize;
    let sh = word(&elf, 32) as usize;
    let sections = u16::from_le_bytes(elf[48..50].try_into().unwrap()) as usize;
    // Extend the first LOAD segment backwards without moving any game addresses.
    for i in (0..sections)
        .map(|i| sh + 40 * i + 16)
        .chain((1..356).map(|i| 56 + 32 * i))
        .chain([32, 64, 68, 72])
    {
        let value = word(&elf, i);
        if value >= off as u32 {
            elf[i..i + 4].copy_from_slice(&(value + SPACE as u32).to_le_bytes());
        }
    }
    elf[60..64].copy_from_slice(&0x08801000u32.to_le_bytes());
    for va in [0x0882211c, 0x088221e4, 0x088226d4, 0x08876784] {
        let pos = off + va - 0x08804000;
        let op = word(&elf, pos);
        require(
            op & 0x03ffffff == 0x089659c8 >> 2,
            "Unexpected display call",
        )?;
        elf[pos..pos + 4].copy_from_slice(&((op & 0xfc000000) | (0x08801010 >> 2)).to_le_bytes());
    }
    // Route the game's single positive pad read through the ISO skip control.
    let pad = off + 0x088a49a0 - 0x08804000;
    require(word(&elf,pad)==0x0e259676,"Unexpected controller call")?;
    elf[pad..pad+4].copy_from_slice(&0x0e200f80u32.to_le_bytes());
    require(
        MODULE.len() <= SPACE && MODULE.starts_with(b"URG1"),
        "Invalid Hall module",
    )?;
    elf.splice(
        off..off,
        MODULE
            .iter()
            .copied()
            .chain(std::iter::repeat(0).take(SPACE - MODULE.len())),
    );
    Ok(elf)
}

fn both(n: u64) -> [u8; 8] {
    let n = n as u32;
    [n.to_le_bytes(), n.to_be_bytes()]
        .concat()
        .try_into()
        .unwrap()
}
fn extent(patched: bool) -> Vec<u8> {
    let (sector, size) = if patched {
        (ORIGINAL / SECTOR, ELF_LEN as u64)
    } else {
        (544, 2_274_224)
    };
    [both(sector), both(size)].concat()
}
fn read(f: &mut File, offset: u64, n: usize) -> io::Result<Vec<u8>> {
    f.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0; n];
    f.read_exact(&mut bytes)?;
    Ok(bytes)
}
fn write(f: &mut File, offset: u64, data: &[u8]) -> io::Result<()> {
    f.seek(SeekFrom::Start(offset))?;
    f.write_all(data)?;
    f.sync_all()?;
    require(
        read(f, offset, data.len())? == data,
        "ISO write verification failed",
    )
}
fn point(f: &mut File, patched: bool) -> io::Result<()> {
    let volume = both((ORIGINAL + if patched { EXTRA } else { 0 }) / SECTOR);
    if patched {
        write(f, VOLUME, &volume)?;
    }
    write(f, RECORD + 2, &extent(patched))?;
    if !patched {
        write(f, VOLUME, &volume)?;
    }
    Ok(())
}

pub fn apply(path: &Path, undo: bool) -> io::Result<()> {
    apply_with_cache(
        path,
        undo,
        Path::new("extracted/NPJB40001/PSP_GAME/SYSDIR/EBOOT_DEC.BIN"),
    )
}

fn apply_with_cache(path: &Path, undo: bool, cache: &Path) -> io::Result<()> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    f.try_lock()
        .map_err(|_| io::Error::other("Close other programs using this ISO first."))?;
    let len = f.metadata()?.len();
    let record = read(&mut f, RECORD, 56)?;
    let volume = read(&mut f, VOLUME, 8)?;
    require(
        &record[33..42] == b"EBOOT.BIN"
            && record[2..18] == extent(undo)
            && fingerprint(&read(&mut f, 544 * SECTOR, 2_274_224)?)
                == "803192a82e7b185c30aca7be8bee466aec17077f",
        "Expected the supported NPJB40001 HD ISO. The disc or patch state differs.",
    )?;
    // A stopped append can be retried only if every trailing byte is ours.
    require(
        (ORIGINAL..=ORIGINAL + EXTRA).contains(&len)
            && (volume == both(ORIGINAL / SECTOR) || volume == both((ORIGINAL + EXTRA) / SECTOR))
            && (!undo || len == ORIGINAL + EXTRA),
        "Unexpected ISO size or appended data. No changes made.",
    )?;
    let tail = read(&mut f, ORIGINAL, (len - ORIGINAL) as usize)?;
    if undo {
        // Undo still works if the user moved the ISO or cleared the extraction cache.
        require(
            matches!(
                fingerprint(&tail).as_str(),
                PATCH_ID | LEGACY_PATCH_ID | ATTACK_PATCH_ID | HP_ONLY_PATCH_ID
            ),
            "Unrecognized patch data. Refusing to truncate this ISO.",
        )?;
        point(&mut f, false)?;
        f.set_len(ORIGINAL)?;
    } else {
        let mut payload = executable(std::fs::read(cache).map_err(|_| {
            io::Error::other("Use Extract System on the original ISO before patching.")
        })?)?;
        payload.resize(EXTRA as usize, 0);
        require(
            tail == payload[..tail.len()],
            "Unexpected trailing data. No changes made.",
        )?;
        require(
            fingerprint(&payload) == PATCH_ID,
            "Patch verification failed before writing.",
        )?;
        if let Err(e) = write(&mut f, ORIGINAL, &payload).and_then(|_| point(&mut f, true)) {
            // Restore the original extent before removing any appended bytes.
            point(&mut f, false).map_err(|rollback| {
                io::Error::other(format!("{e}. Recovery failed: {rollback}"))
            })?;
            f.set_len(ORIGINAL)?;
            return Err(e);
        }
    }
    f.sync_all()
}

#[test]
fn rejects_unknown_elf_and_checks_iso_extent_encoding() {
    assert!(executable(vec![0; 64]).is_err());
    assert_eq!(extent(false)[..8], [0x20, 2, 0, 0, 0, 0, 2, 0x20]);
    assert_eq!(extent(true)[..8], both(ORIGINAL / SECTOR));
    assert_eq!(extent(true)[8..], both(ELF_LEN as u64));
}

#[test]
#[ignore = "requires local NPJB40001 system files"]
fn bundled_module_matches_undo_fingerprint() {
    let cache = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extracted/NPJB40001/PSP_GAME/SYSDIR/EBOOT_DEC.BIN");
    let mut bytes = executable(std::fs::read(cache).unwrap()).unwrap();
    bytes.resize(EXTRA as usize, 0);
    assert_eq!(fingerprint(&bytes), PATCH_ID);
}
