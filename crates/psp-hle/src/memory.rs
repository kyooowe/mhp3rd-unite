use psp_elf::PspElf;

pub const SCRATCHPAD_BASE: u32 = 0x0001_0000;
pub const SCRATCHPAD_SIZE: usize = 16 * 1024;

pub const VRAM_BASE: u32 = 0x0400_0000;
pub const VRAM_SIZE: usize = 2 * 1024 * 1024;

pub const RAM_BASE: u32 = 0x0800_0000;
pub const RAM_SIZE: usize = 64 * 1024 * 1024;

pub struct PspMemory {
    pub scratchpad: Vec<u8>,
    pub vram: Vec<u8>,
    pub ram: Vec<u8>,
}

impl Default for PspMemory {
    fn default() -> Self {
        Self {
            scratchpad: vec![0; SCRATCHPAD_SIZE],
            vram: vec![0; VRAM_SIZE],
            ram: vec![0; RAM_SIZE],
        }
    }
}

impl PspMemory {
    pub fn new() -> Self {
        Self::default()
    }

    fn translate(&self, vaddr: u32) -> Option<(&[u8], usize)> {
        let paddr = vaddr & 0x1FFF_FFFF;
        if paddr >= RAM_BASE && ((paddr - RAM_BASE) as usize) < self.ram.len() {
            Some((&self.ram, (paddr - RAM_BASE) as usize))
        } else if paddr >= VRAM_BASE && ((paddr - VRAM_BASE) as usize) < self.vram.len() {
            Some((&self.vram, (paddr - VRAM_BASE) as usize))
        } else if paddr >= SCRATCHPAD_BASE
            && ((paddr - SCRATCHPAD_BASE) as usize) < self.scratchpad.len()
        {
            Some((&self.scratchpad, (paddr - SCRATCHPAD_BASE) as usize))
        } else {
            None
        }
    }

    fn translate_mut(&mut self, vaddr: u32) -> Option<(&mut [u8], usize)> {
        let paddr = vaddr & 0x1FFF_FFFF;
        if paddr >= RAM_BASE && ((paddr - RAM_BASE) as usize) < self.ram.len() {
            Some((&mut self.ram, (paddr - RAM_BASE) as usize))
        } else if paddr >= VRAM_BASE && ((paddr - VRAM_BASE) as usize) < self.vram.len() {
            Some((&mut self.vram, (paddr - VRAM_BASE) as usize))
        } else if paddr >= SCRATCHPAD_BASE
            && ((paddr - SCRATCHPAD_BASE) as usize) < self.scratchpad.len()
        {
            Some((&mut self.scratchpad, (paddr - SCRATCHPAD_BASE) as usize))
        } else {
            None
        }
    }

    pub fn read_u8(&self, vaddr: u32) -> u8 {
        self.translate(vaddr)
            .and_then(|(buf, off)| buf.get(off).copied())
            .unwrap_or(0)
    }

    pub fn read_u16(&self, vaddr: u32) -> u16 {
        self.translate(vaddr)
            .and_then(|(buf, off)| buf.get(off..off + 2))
            .map(|b| u16::from_le_bytes(b.try_into().unwrap()))
            .unwrap_or(0)
    }

    pub fn read_u32(&self, vaddr: u32) -> u32 {
        self.translate(vaddr)
            .and_then(|(buf, off)| buf.get(off..off + 4))
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .unwrap_or(0)
    }

    pub fn write_u8(&mut self, vaddr: u32, val: u8) {
        if let Some((buf, off)) = self.translate_mut(vaddr) {
            if let Some(slot) = buf.get_mut(off) {
                *slot = val;
            }
        }
    }

    pub fn write_u16(&mut self, vaddr: u32, val: u16) {
        if let Some((buf, off)) = self.translate_mut(vaddr) {
            if let Some(slice) = buf.get_mut(off..off + 2) {
                slice.copy_from_slice(&val.to_le_bytes());
            }
        }
    }

    pub fn write_u32(&mut self, vaddr: u32, val: u32) {
        if let Some((buf, off)) = self.translate_mut(vaddr) {
            if let Some(slice) = buf.get_mut(off..off + 4) {
                slice.copy_from_slice(&val.to_le_bytes());
            }
        }
    }

    pub fn write_bytes(&mut self, vaddr: u32, src: &[u8]) {
        for (i, &b) in src.iter().enumerate() {
            self.write_u8(vaddr.wrapping_add(i as u32), b);
        }
    }

    pub fn load_elf(&mut self, elf: &PspElf) {
        let raw = elf.raw();
        for seg in &elf.segments {
            if seg.p_type != 1 {
                continue;
            }
            let start = seg.offset as usize;
            let end = start.saturating_add(seg.filesz as usize).min(raw.len());
            if start < end {
                self.write_bytes(seg.vaddr, &raw[start..end]);
            }
        }
    }
}
