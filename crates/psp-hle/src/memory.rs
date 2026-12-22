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
    track_guest_writes: bool,
    write_generation: u64,
    vram_page_generation: Vec<u64>,
    ram_page_generation: Vec<u64>,
    ram_code_pages: Vec<u8>,
    code_epoch: u64,
}

impl Default for PspMemory {
    fn default() -> Self {
        Self {
            scratchpad: vec![0; SCRATCHPAD_SIZE],
            vram: vec![0; VRAM_SIZE],
            ram: vec![0; RAM_SIZE],
            track_guest_writes: false,
            write_generation: 0,
            vram_page_generation: vec![0; VRAM_SIZE / 4096],
            ram_page_generation: vec![0; RAM_SIZE / 4096],
            ram_code_pages: vec![0; RAM_SIZE / 4096],
            code_epoch: 1,
        }
    }
}

impl PspMemory {
    pub fn is_valid_range(&self, address: u32, len: usize) -> bool {
        self.translate(address).is_some_and(|(slice, offset)| len <= slice.len() - offset)
    }

    pub(crate) fn read_slice(&self, address: u32, len: usize) -> Option<&[u8]> {
        let (slice, offset) = self.translate(address)?;
        slice.get(offset..offset.checked_add(len)?)
    }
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

    pub fn set_scaled_tracking(&mut self, enabled: bool) {
        self.track_guest_writes = enabled;
    }

    pub fn tracks_guest_writes(&self) -> bool {
        self.track_guest_writes
    }

    /// Returns the last guest write affecting the page containing this address.
    pub fn page_generation(&self, vaddr: u32) -> u64 {
        let addr = vaddr & 0x1fff_ffff;
        if let Some(offset) = addr.checked_sub(VRAM_BASE) {
            if let Some(generation) = self.vram_page_generation.get(offset as usize / 4096) {
                return *generation;
            }
        }
        if let Some(offset) = addr.checked_sub(RAM_BASE) {
            if let Some(generation) = self.ram_page_generation.get(offset as usize / 4096) {
                return *generation;
            }
        }
        0
    }

    fn mark_guest_write(&mut self, vaddr: u32, len: u32) {
        if !self.track_guest_writes {
            return;
        }
        self.write_generation = self.write_generation.wrapping_add(1).max(1);
        let generation = self.write_generation;
        for addr in [vaddr, vaddr.wrapping_add(len.saturating_sub(1))] {
            let addr = addr & 0x1fff_ffff;
            if let Some(offset) = addr.checked_sub(VRAM_BASE) {
                if let Some(slot) = self.vram_page_generation.get_mut(offset as usize / 4096) {
                    *slot = generation;
                    continue;
                }
            }
            if let Some(offset) = addr.checked_sub(RAM_BASE) {
                if let Some(slot) = self.ram_page_generation.get_mut(offset as usize / 4096) {
                    *slot = generation;
                }
            }
        }
    }

    /// Graphics writes update native memory without marking it as a guest edit.
    pub(crate) fn fill_graphics_row(&mut self, vaddr: u32, count: usize, pixel: &[u8]) -> bool {
        let Some(bytes) = count.checked_mul(pixel.len()) else {
            return false;
        };
        if let Some((buf, off)) = self.translate_mut(vaddr) {
            if let Some(end) = off.checked_add(bytes) {
                if let Some(row) = buf.get_mut(off..end) {
                    for dst in row.chunks_exact_mut(pixel.len()) {
                        dst.copy_from_slice(pixel);
                    }
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn write_graphics_u16(&mut self, vaddr: u32, val: u16) {
        if let Some((buf, off)) = self.translate_mut(vaddr) {
            if let Some(slice) = buf.get_mut(off..off + 2) {
                slice.copy_from_slice(&val.to_le_bytes());
            }
        }
    }

    pub(crate) fn write_graphics_u32(&mut self, vaddr: u32, val: u32) {
        if let Some((buf, off)) = self.translate_mut(vaddr) {
            if let Some(slice) = buf.get_mut(off..off + 4) {
                slice.copy_from_slice(&val.to_le_bytes());
            }
        }
    }

    #[inline(always)]
    pub fn code_epoch(&self) -> u64 {
        self.code_epoch
    }

    #[cfg(all(target_arch = "aarch64", any(target_os = "android", target_os = "linux")))]
    pub(crate) fn clear_code_pages(&mut self) {
        // The JIT retains a raw pointer to this allocation.
        self.ram_code_pages.fill(0);
    }

    pub(crate) fn mark_code_page(&mut self, ram_off: usize) {
        if let Some(slot) = self.ram_code_pages.get_mut(ram_off >> 12) {
            *slot = 1;
        }
    }

    #[inline(always)]
    pub(crate) fn jit_pointers(&mut self) -> (*mut u8, *mut u64, *const u8, *mut u64, *mut u64, u8) {
        (
            self.ram.as_mut_ptr(),
            self.ram_page_generation.as_mut_ptr(),
            self.ram_code_pages.as_ptr(),
            &mut self.write_generation as *mut u64,
            &mut self.code_epoch as *mut u64,
            u8::from(self.track_guest_writes),
        )
    }

    #[inline(always)]
    fn bump_code_if_written(&mut self, ram_off: usize, len: usize) {
        let first_page = ram_off >> 12;
        if self.ram_code_pages[first_page] != 0 {
            self.code_epoch = self.code_epoch.wrapping_add(1);
            return;
        }
        let last_page = (ram_off + len - 1) >> 12;
        if last_page != first_page && self.ram_code_pages[last_page] != 0 {
            self.code_epoch = self.code_epoch.wrapping_add(1);
        }
    }

    #[inline(always)]
    fn mark_ram_write(&mut self, ram_off: usize, len: usize) {
        self.bump_code_if_written(ram_off, len);
        if !self.track_guest_writes {
            return;
        }
        self.write_generation = self.write_generation.wrapping_add(1).max(1);
        let generation = self.write_generation;
        let first_page = ram_off >> 12;
        self.ram_page_generation[first_page] = generation;
        let last_page = (ram_off + len - 1) >> 12;
        if last_page != first_page {
            self.ram_page_generation[last_page] = generation;
        }
    }

    #[inline(always)]
    pub fn read_u8(&self, vaddr: u32) -> u8 {
        let paddr = vaddr & 0x1FFF_FFFF;
        let ram_off = paddr.wrapping_sub(RAM_BASE) as usize;
        if ram_off < RAM_SIZE {
            return self.ram[ram_off];
        }
        self.translate(vaddr)
            .and_then(|(buf, off)| buf.get(off).copied())
            .unwrap_or(0)
    }

    #[inline(always)]
    pub fn read_u16(&self, vaddr: u32) -> u16 {
        let paddr = vaddr & 0x1FFF_FFFF;
        let ram_off = paddr.wrapping_sub(RAM_BASE) as usize;
        if ram_off <= RAM_SIZE - 2 {
            return u16::from_le_bytes(self.ram[ram_off..ram_off + 2].try_into().unwrap());
        }
        self.translate(vaddr)
            .and_then(|(buf, off)| buf.get(off..off + 2))
            .map(|b| u16::from_le_bytes(b.try_into().unwrap()))
            .unwrap_or(0)
    }

    #[inline(always)]
    pub fn read_u32(&self, vaddr: u32) -> u32 {
        let paddr = vaddr & 0x1FFF_FFFF;
        let ram_off = paddr.wrapping_sub(RAM_BASE) as usize;
        if ram_off <= RAM_SIZE - 4 {
            return u32::from_le_bytes(self.ram[ram_off..ram_off + 4].try_into().unwrap());
        }
        self.translate(vaddr)
            .and_then(|(buf, off)| buf.get(off..off + 4))
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .unwrap_or(0)
    }

    #[inline(always)]
    pub fn write_u8(&mut self, vaddr: u32, val: u8) {
        let paddr = vaddr & 0x1FFF_FFFF;
        let ram_off = paddr.wrapping_sub(RAM_BASE) as usize;
        if ram_off < RAM_SIZE {
            self.mark_ram_write(ram_off, 1);
            self.ram[ram_off] = val;
            return;
        }
        self.mark_guest_write(vaddr, 1);
        if let Some((buf, off)) = self.translate_mut(vaddr) {
            if let Some(slot) = buf.get_mut(off) {
                *slot = val;
            }
        }
    }

    #[inline(always)]
    pub fn write_u16(&mut self, vaddr: u32, val: u16) {
        let paddr = vaddr & 0x1FFF_FFFF;
        let ram_off = paddr.wrapping_sub(RAM_BASE) as usize;
        if ram_off <= RAM_SIZE - 2 {
            self.mark_ram_write(ram_off, 2);
            self.ram[ram_off..ram_off + 2].copy_from_slice(&val.to_le_bytes());
            return;
        }
        self.mark_guest_write(vaddr, 2);
        if let Some((buf, off)) = self.translate_mut(vaddr) {
            if let Some(slice) = buf.get_mut(off..off + 2) {
                slice.copy_from_slice(&val.to_le_bytes());
            }
        }
    }

    #[inline(always)]
    pub fn write_u32(&mut self, vaddr: u32, val: u32) {
        let paddr = vaddr & 0x1FFF_FFFF;
        let ram_off = paddr.wrapping_sub(RAM_BASE) as usize;
        if ram_off <= RAM_SIZE - 4 {
            self.mark_ram_write(ram_off, 4);
            self.ram[ram_off..ram_off + 4].copy_from_slice(&val.to_le_bytes());
            return;
        }
        self.mark_guest_write(vaddr, 4);
        if let Some((buf, off)) = self.translate_mut(vaddr) {
            if let Some(slice) = buf.get_mut(off..off + 4) {
                slice.copy_from_slice(&val.to_le_bytes());
            }
        }
    }

    pub fn write_bytes(&mut self, vaddr: u32, src: &[u8]) {
        if src.is_empty() {
            return;
        }
        let copied = if let Some((buf, off)) = self.translate_mut(vaddr) {
            off.checked_add(src.len())
                .and_then(|end| buf.get_mut(off..end))
                .map(|dst| dst.copy_from_slice(src))
                .is_some()
        } else {
            false
        };
        if copied {
            self.mark_guest_range(vaddr, src.len());
        } else {
            for (i, &b) in src.iter().enumerate() {
                self.write_u8(vaddr.wrapping_add(i as u32), b);
            }
        }
    }

    pub(crate) fn copy_guest_bytes(&mut self, dst: u32, src: u32, len: usize) -> bool {
        if !self.is_valid_range(dst, len) || !self.is_valid_range(src, len) {
            return false;
        }
        let ram_offset = |addr: u32| {
            (addr & 0x1fff_ffff).checked_sub(RAM_BASE).map(|offset| offset as usize)
                .filter(|&offset| offset < self.ram.len())
        };
        if let (Some(to), Some(from)) = (ram_offset(dst), ram_offset(src)) {
            self.ram.copy_within(from..from + len, to);
            self.mark_guest_range(dst, len);
        } else {
            let bytes = self.read_slice(src, len).expect("validated source").to_vec();
            self.write_bytes(dst, &bytes);
        }
        true
    }

    pub fn fill_bytes(&mut self, vaddr: u32, val: u8, len: usize) {
        if len == 0 {
            return;
        }
        let filled = if let Some((buf, off)) = self.translate_mut(vaddr) {
            off.checked_add(len)
                .and_then(|end| buf.get_mut(off..end))
                .map(|dst| dst.fill(val))
                .is_some()
        } else {
            false
        };
        if filled {
            self.mark_guest_range(vaddr, len);
        } else {
            for i in 0..len {
                self.write_u8(vaddr.wrapping_add(i as u32), val);
            }
        }
    }

    fn mark_guest_range(&mut self, vaddr: u32, len: usize) {
        if len == 0 {
            return;
        }
        let paddr = vaddr & 0x1fff_ffff;
        if let Some(off) = paddr.checked_sub(RAM_BASE).map(|o| o as usize) {
            if off < self.ram.len() {
                let end_page = (off + len.min(self.ram.len() - off) - 1) >> 12;
                for page in (off >> 12)..=end_page {
                    if self.ram_code_pages[page] != 0 {
                        self.code_epoch = self.code_epoch.wrapping_add(1);
                        break;
                    }
                }
            }
        }
        if !self.track_guest_writes {
            return;
        }
        let mut offset = 0usize;
        while offset < len {
            let addr = vaddr.wrapping_add(offset as u32);
            self.mark_guest_write(addr, 1);
            let to_next_page = 4096 - (addr as usize & 4095);
            offset = offset.saturating_add(to_next_page);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulk_writes_track_every_touched_page() {
        let mut mem = PspMemory::new();
        mem.set_scaled_tracking(true);
        let start = VRAM_BASE + 4090;
        mem.write_bytes(start | 0x4000_0000, &[1; 8200]);
        for page in [VRAM_BASE, VRAM_BASE + 4096, VRAM_BASE + 8192, VRAM_BASE + 12288] {
            assert_ne!(mem.page_generation(page), 0);
        }
        assert_eq!(mem.read_u8(start), 1);
        assert_eq!(mem.read_u8(start + 8199), 1);
        mem.fill_bytes(start, 0x7f, 8200);
        assert_eq!(mem.read_u8(start), 0x7f);
        assert_eq!(mem.read_u8(start + 8199), 0x7f);
    }

    #[test]
    fn bulk_writes_preserve_partial_out_of_range_behavior() {
        let mut mem = PspMemory::new();
        let start = VRAM_BASE + VRAM_SIZE as u32 - 2;
        mem.write_bytes(start, &[1, 2, 3, 4]);
        assert_eq!(mem.read_u8(start), 1);
        assert_eq!(mem.read_u8(start + 1), 2);
        mem.fill_bytes(start, 9, 4);
        assert_eq!(mem.read_u8(start), 9);
        assert_eq!(mem.read_u8(start + 1), 9);
    }
}
    #[test]
    fn dma_copy_updates_aliased_overlapping_ram_and_marks_the_destination() {
        let mut mem = PspMemory::new();
        mem.set_scaled_tracking(true);
        mem.write_bytes(RAM_BASE + 4093, &[1, 2, 3, 4]);
        let before = mem.page_generation(RAM_BASE + 4096);
        assert!(mem.copy_guest_bytes((RAM_BASE + 4095) | 0x4000_0000, RAM_BASE + 4093, 4));
        assert_eq!(mem.read_slice(RAM_BASE + 4095, 4), Some(&[1, 2, 3, 4][..]));
        assert!(mem.page_generation(RAM_BASE + 4096) > before);
    }
