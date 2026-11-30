pub mod eboot;
pub mod iso9660;
pub mod sfo;

use std::path::Path;

use eboot::EbootInfo;
use iso9660::{IsoEntry, IsoError, IsoReader};
use sfo::{ParamSfo, SfoError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PspInspectError {
    #[error(transparent)]
    Iso(#[from] IsoError),
    #[error(transparent)]
    Sfo(#[from] SfoError),
}

#[derive(Debug, Clone)]
pub struct PspDiscSummary {
    pub volume_id: String,
    pub is_cso: bool,
    pub disc_id: String,
    pub title: String,
    pub disc_version: String,
    pub system_ver: String,
    pub is_mhp3rd: bool,
    pub icon0_png: Option<Vec<u8>>,
    pub pic1_png: Option<Vec<u8>>,
    pub eboot: Option<EbootInfo>,
    pub has_boot_bin: bool,
    pub prx_files: Vec<String>,
    pub data_bin_size: Option<u32>,
    pub total_files: usize,
}

/// Known Monster Hunter Portable 3rd Disc IDs (JP, HD Ver, Asian/etc.)
pub const MHP3RD_DISC_IDS: &[&str] = &["ULJM05800", "NPJH50398", "NPJB40001", "BLJM85003"];

pub fn inspect_psp_iso<P: AsRef<Path>>(path: P) -> Result<PspDiscSummary, PspInspectError> {
    let mut iso = IsoReader::open(path)?;

    let sfo_bytes = iso.read_file("PSP_GAME/PARAM.SFO")?;
    let sfo = ParamSfo::parse(&sfo_bytes)?;

    let disc_id = sfo.disc_id().unwrap_or("UNKNOWN").to_string();
    let title = sfo.title().unwrap_or("Unknown Title").to_string();
    let disc_version = sfo.disc_version().unwrap_or("?").to_string();
    let system_ver = sfo.psp_system_ver().unwrap_or("?").to_string();

    let is_mhp3rd = MHP3RD_DISC_IDS
        .iter()
        .any(|id| disc_id.eq_ignore_ascii_case(id))
        || title.to_ascii_uppercase().contains("MONSTER HUNTER PORTABLE 3");

    let icon0_png = iso.read_file("PSP_GAME/ICON0.PNG").ok();
    let pic1_png = iso.read_file("PSP_GAME/PIC1.PNG").ok();

    let eboot = iso
        .read_file("PSP_GAME/SYSDIR/EBOOT.BIN")
        .ok()
        .map(|bytes| EbootInfo::inspect(&bytes));

    let has_boot_bin = iso.get("PSP_GAME/SYSDIR/BOOT.BIN").is_some();

    let data_bin_size = iso
        .get("PSP_GAME/USRDIR/DATA.BIN")
        .map(|e| e.size);

    let mut prx_files: Vec<String> = iso
        .entries()
        .values()
        .filter(|e| !e.is_dir && e.path.to_ascii_uppercase().ends_with(".PRX"))
        .map(|e| e.path.clone())
        .collect();
    prx_files.sort();

    let total_files = iso.entries().values().filter(|e| !e.is_dir).count();
    let is_cso = iso.is_cso();

    Ok(PspDiscSummary {
        volume_id: iso.volume_id().to_string(),
        is_cso,
        disc_id,
        title,
        disc_version,
        system_ver,
        is_mhp3rd,
        icon0_png,
        pic1_png,
        eboot,
        has_boot_bin,
        prx_files,
        data_bin_size,
        total_files,
    })
}

pub fn list_iso_entries<P: AsRef<Path>>(path: P) -> Result<Vec<IsoEntry>, IsoError> {
    let iso = IsoReader::open(path)?;
    let mut entries: Vec<IsoEntry> = iso.entries().values().cloned().collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}
