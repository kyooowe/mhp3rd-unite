use thiserror::Error;

#[derive(Debug, Error)]
pub enum ElfError {
    #[error("Not a valid 32-bit little-endian MIPS ELF: {0}")]
    InvalidElf(String),
    #[error("Encrypted ~PSP executable; decrypt with pspdecrypt/PPSSPP before static lifting")]
    EncryptedPsp,
    #[error("Out-of-bounds offset in ELF")]
    OutOfBounds,
}

#[derive(Debug, Clone)]
pub struct ElfSection {
    pub name: String,
    pub sh_type: u32,
    pub flags: u32,
    pub addr: u32,
    pub offset: u32,
    pub size: u32,
}

#[derive(Debug, Clone)]
pub struct ElfSegment {
    pub p_type: u32,
    pub offset: u32,
    pub vaddr: u32,
    pub paddr: u32,
    pub filesz: u32,
    pub memsz: u32,
    pub flags: u32,
}

#[derive(Debug, Clone)]
pub struct PspImportStub {
    pub library: String,
    pub version: u16,
    pub flags: u16,
    pub nids: Vec<u32>,
    pub stub_addr: u32,
}

#[derive(Debug, Clone)]
pub struct PspModuleInfo {
    pub attr: u16,
    pub version: u16,
    pub name: String,
    pub gp: u32,
    pub lib_ent_top: u32,
    pub lib_ent_btm: u32,
    pub lib_stub_top: u32,
    pub lib_stub_btm: u32,
}

#[derive(Debug, Clone)]
pub struct PspElf {
    pub e_type: u16,
    pub e_entry: u32,
    pub segments: Vec<ElfSegment>,
    pub sections: Vec<ElfSection>,
    pub module_info: Option<PspModuleInfo>,
    pub imports: Vec<PspImportStub>,
    raw: Vec<u8>,
}

impl PspElf {
    pub fn parse(data: &[u8]) -> Result<Self, ElfError> {
        if data.len() >= 4 && &data[0..4] == b"~PSP" {
            return Err(ElfError::EncryptedPsp);
        }
        if data.len() < 52 || &data[0..4] != b"\x7FELF" {
            return Err(ElfError::InvalidElf("Missing \\x7FELF magic".into()));
        }
        // EI_CLASS == 1 (32-bit), EI_DATA == 1 (little-endian)
        if data[4] != 1 || data[5] != 1 {
            return Err(ElfError::InvalidElf("Expected 32-bit little-endian ELF".into()));
        }
        let e_type = u16_le(data, 16)?;
        let e_machine = u16_le(data, 18)?;
        if e_machine != 8 {
            return Err(ElfError::InvalidElf(format!(
                "Expected MIPS e_machine=8, got {e_machine}"
            )));
        }

        let e_entry = u32_le(data, 24)?;
        let e_phoff = u32_le(data, 28)? as usize;
        let e_shoff = u32_le(data, 32)? as usize;
        let e_phentsize = u16_le(data, 42)? as usize;
        let e_phnum = u16_le(data, 44)? as usize;
        let e_shentsize = u16_le(data, 46)? as usize;
        let e_shnum = u16_le(data, 48)? as usize;
        let e_shstrndx = u16_le(data, 50)? as usize;

        let mut segments = Vec::with_capacity(e_phnum);
        for i in 0..e_phnum {
            let off = e_phoff + i * e_phentsize;
            if off + 32 > data.len() {
                break;
            }
            segments.push(ElfSegment {
                p_type: u32_le(data, off)?,
                offset: u32_le(data, off + 4)?,
                vaddr: u32_le(data, off + 8)?,
                paddr: u32_le(data, off + 12)?,
                filesz: u32_le(data, off + 16)?,
                memsz: u32_le(data, off + 20)?,
                flags: u32_le(data, off + 24)?,
            });
        }

        // Read section string table
        let shstr_slice = if e_shstrndx < e_shnum && e_shoff + (e_shstrndx + 1) * e_shentsize <= data.len() {
            let off = e_shoff + e_shstrndx * e_shentsize;
            let str_off = u32_le(data, off + 16)? as usize;
            let str_sz = u32_le(data, off + 20)? as usize;
            data.get(str_off..str_off.saturating_add(str_sz)).unwrap_or(&[])
        } else {
            &[]
        };

        let mut sections = Vec::with_capacity(e_shnum);
        for i in 0..e_shnum {
            let off = e_shoff + i * e_shentsize;
            if off + 40 > data.len() {
                break;
            }
            let name_off = u32_le(data, off)? as usize;
            let name = read_cstr(shstr_slice, name_off);
            sections.push(ElfSection {
                name,
                sh_type: u32_le(data, off + 4)?,
                flags: u32_le(data, off + 8)?,
                addr: u32_le(data, off + 12)?,
                offset: u32_le(data, off + 16)?,
                size: u32_le(data, off + 20)?,
            });
        }

        let mut elf = Self {
            e_type,
            e_entry,
            segments,
            sections,
            module_info: None,
            imports: Vec::new(),
            raw: data.to_vec(),
        };

        elf.parse_psp_metadata();
        Ok(elf)
    }

    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    pub fn section_bytes(&self, name: &str) -> Option<&[u8]> {
        let sec = self.sections.iter().find(|s| s.name == name)?;
        let start = sec.offset as usize;
        let end = start.checked_add(sec.size as usize)?;
        self.raw.get(start..end)
    }

    pub fn vaddr_to_offset(&self, vaddr: u32) -> Option<usize> {
        for seg in &self.segments {
            if seg.p_type == 1 && vaddr >= seg.vaddr && vaddr < seg.vaddr.saturating_add(seg.filesz) {
                return Some((seg.offset + (vaddr - seg.vaddr)) as usize);
            }
        }
        None
    }

    fn parse_psp_metadata(&mut self) {
        let Some(mod_bytes) = self.section_bytes(".rodata.sceModuleInfo").map(|b| b.to_vec()) else {
            return;
        };
        if mod_bytes.len() < 52 {
            return;
        }
        let attr = u16::from_le_bytes([mod_bytes[0], mod_bytes[1]]);
        let version = u16::from_le_bytes([mod_bytes[2], mod_bytes[3]]);
        let name = read_cstr(&mod_bytes[4..32], 0);
        let gp = u32::from_le_bytes(mod_bytes[32..36].try_into().unwrap());
        let lib_ent_top = u32::from_le_bytes(mod_bytes[36..40].try_into().unwrap());
        let lib_ent_btm = u32::from_le_bytes(mod_bytes[40..44].try_into().unwrap());
        let lib_stub_top = u32::from_le_bytes(mod_bytes[44..48].try_into().unwrap());
        let lib_stub_btm = u32::from_le_bytes(mod_bytes[48..52].try_into().unwrap());

        self.module_info = Some(PspModuleInfo {
            attr,
            version,
            name,
            gp,
            lib_ent_top,
            lib_ent_btm,
            lib_stub_top,
            lib_stub_btm,
        });

        // Parse .lib.stub entries (each stub header is 20 bytes)
        let Some(stub_start) = self.vaddr_to_offset(lib_stub_top) else {
            return;
        };
        let Some(stub_end) = self.vaddr_to_offset(lib_stub_btm) else {
            return;
        };
        if stub_end <= stub_start || stub_end > self.raw.len() {
            return;
        }

        let mut pos = stub_start;
        while pos + 20 <= stub_end {
            let name_ptr = u32::from_le_bytes(self.raw[pos..pos + 4].try_into().unwrap());
            let ver = u16::from_le_bytes([self.raw[pos + 4], self.raw[pos + 5]]);
            let flags = u16::from_le_bytes([self.raw[pos + 6], self.raw[pos + 7]]);
            let count = u16::from_le_bytes([self.raw[pos + 10], self.raw[pos + 11]]) as usize;
            let nid_ptr = u32::from_le_bytes(self.raw[pos + 12..pos + 16].try_into().unwrap());
            let stub_ptr = u32::from_le_bytes(self.raw[pos + 16..pos + 20].try_into().unwrap());

            let library = self
                .vaddr_to_offset(name_ptr)
                .map(|off| read_cstr(&self.raw, off))
                .unwrap_or_else(|| format!("0x{name_ptr:08X}"));

            let mut nids = Vec::with_capacity(count);
            if let Some(nid_off) = self.vaddr_to_offset(nid_ptr) {
                for i in 0..count {
                    let o = nid_off + i * 4;
                    if o + 4 <= self.raw.len() {
                        nids.push(u32::from_le_bytes(self.raw[o..o + 4].try_into().unwrap()));
                    }
                }
            }

            self.imports.push(PspImportStub {
                library,
                version: ver,
                flags,
                nids,
                stub_addr: stub_ptr,
            });

            pos += 20;
        }
    }
}

fn u16_le(d: &[u8], off: usize) -> Result<u16, ElfError> {
    let b = d.get(off..off + 2).ok_or(ElfError::OutOfBounds)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

fn u32_le(d: &[u8], off: usize) -> Result<u32, ElfError> {
    let b = d.get(off..off + 4).ok_or(ElfError::OutOfBounds)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_cstr(d: &[u8], off: usize) -> String {
    if off >= d.len() {
        return String::new();
    }
    let end = d[off..]
        .iter()
        .position(|&b| b == 0)
        .map(|p| off + p)
        .unwrap_or(d.len());
    String::from_utf8_lossy(&d[off..end]).to_string()
}
