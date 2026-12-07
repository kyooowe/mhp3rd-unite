//! Host-backed PSP utility dialogs. Guest addresses stay on the emulation thread.
use crate::memory::PspMemory;

#[derive(Clone, Debug)]
pub struct TextField {
    pub description: String,
    pub initial: String,
    pub max_units: usize,
}

#[derive(Clone, Debug)]
pub struct TextRequest {
    pub id: u64,
    pub fields: Vec<TextField>,
}

#[derive(Default)]
pub struct OskState {
    pub request: Option<TextRequest>,
    status: u32,
    params: u32,
    fields: Vec<(u32, u32)>,
    next_id: u64,
    pending: Option<(u64, Option<Vec<String>>)>,
}

fn read_utf16(mem: &PspMemory, address: u32, max: usize) -> String {
    if address == 0 {
        return String::new();
    }
    let units: Vec<_> = (0..max)
        .map(|i| mem.read_u16(address.wrapping_add(i as u32 * 2)))
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

impl OskState {
    pub fn init(&mut self, mem: &mut PspMemory, params: u32) -> u32 {
        if self.status != 0 {
            return 0x8011_0001;
        }
        if !mem.is_valid_range(params, 64) {
            return 0x8002_00D3;
        }
        let count = mem.read_u32(params + 48) as usize;
        let fields = mem.read_u32(params + 52);
        if !(1..=16).contains(&count) || !mem.is_valid_range(fields, count * 52) {
            return 0x8002_00D2;
        }
        let mut descriptions = Vec::new();
        let mut addresses = Vec::new();
        for i in 0..count {
            let field = fields + i as u32 * 52;
            let capacity = mem.read_u32(field + 36) as usize;
            let output = mem.read_u32(field + 40);
            if capacity == 0 || capacity > 1024 || !mem.is_valid_range(output, capacity * 2) {
                return 0x8002_00D3;
            }
            let limit = mem.read_u32(field + 48) as usize;
            descriptions.push(TextField {
                description: read_utf16(mem, mem.read_u32(field + 28), 128),
                initial: read_utf16(mem, mem.read_u32(field + 32), 1024),
                max_units: (capacity - 1).min(if limit == 0 { capacity - 1 } else { limit }),
            });
            addresses.push((field, output));
        }
        self.next_id += 1;
        self.params = params;
        self.fields = addresses;
        self.status = 1;
        self.pending = None;
        self.request = Some(TextRequest {
            id: self.next_id,
            fields: descriptions,
        });
        mem.write_u32(params + 56, 1);
        0
    }

    pub fn complete(
        &mut self,
        mem: &mut PspMemory,
        id: u64,
        response: Option<Vec<String>>,
    ) -> bool {
        let Some(request) = self.request.as_ref() else {
            return false;
        };
        if request.id != id {
            return false;
        }
        if self.status == 1 {
            self.pending = Some((id, response));
            return true;
        }
        let cancelled = response.is_none();
        for (i, field) in request.fields.iter().enumerate() {
            let text = response
                .as_ref()
                .and_then(|r| r.get(i))
                .unwrap_or(&field.initial);
            let mut units = Vec::new();
            for ch in text.chars().take_while(|&c| c != '\0') {
                if units.len() + ch.len_utf16() > field.max_units {
                    break;
                }
                units.extend(ch.encode_utf16(&mut [0; 2]).iter().copied());
            }
            let (guest_field, output) = self.fields[i];
            for (n, value) in units.into_iter().chain(std::iter::once(0)).enumerate() {
                mem.write_u16(output + n as u32 * 2, value);
            }
            mem.write_u32(
                guest_field + 44,
                if cancelled {
                    1
                } else if *text == field.initial {
                    0
                } else {
                    2
                },
            );
        }
        mem.write_u32(self.params + 28, 0);
        mem.write_u32(self.params + 56, 4);
        self.request = None;
        self.status = 3;
        true
    }

    pub fn status(&mut self, mem: &mut PspMemory) -> u32 {
        let status = self.status;
        if status == 1 {
            self.status = 2;
            mem.write_u32(self.params + 56, 3);
        }
        if status == 2 {
            if let Some((id, response)) = self.pending.take() {
                self.complete(mem, id, response);
            }
        }
        if status == 4 {
            self.status = 0;
            mem.write_u32(self.params + 56, 0);
        }
        status
    }

    pub fn shutdown(&mut self, mem: &mut PspMemory) -> u32 {
        self.status = 4;
        self.request = None;
        self.pending = None;
        mem.write_u32(self.params + 56, 5);
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn name_entry_completes_utility_lifecycle_without_splitting_utf16() {
        let mut mem = PspMemory::new();
        let params = 0x0880_0000;
        let field = params + 128;
        let output = params + 256;
        mem.write_u32(params + 48, 1);
        mem.write_u32(params + 52, field);
        mem.write_u32(field + 36, 5);
        mem.write_u32(field + 40, output);
        mem.write_u32(field + 48, 4);
        mem.write_u16(output + 10, 0xbeef);
        let mut osk = OskState::default();
        assert_eq!(osk.init(&mut mem, params), 0);
        assert_eq!(osk.status(&mut mem), 1);
        assert_eq!(osk.status(&mut mem), 2);
        let id = osk.request.as_ref().unwrap().id;
        assert!(!osk.complete(&mut mem, id + 1, None));
        assert!(osk.complete(&mut mem, id, Some(vec!["Ab😀X".into()])));
        assert_eq!(read_utf16(&mem, output, 8), "Ab😀");
        assert_eq!(mem.read_u32(field + 44), 2);
        assert_eq!(mem.read_u16(output + 10), 0xbeef);
        assert_eq!(osk.status(&mut mem), 3);
        assert_eq!(osk.shutdown(&mut mem), 0);
        assert_eq!(osk.status(&mut mem), 4);
        assert_eq!(osk.status(&mut mem), 0);
    }
    #[test]
    fn early_cancel_waits_for_init_and_keeps_the_initial_name() {
        let mut mem = PspMemory::new();
        let params = 0x0880_0000;
        let field = params + 128;
        let text = params + 256;
        let output = params + 384;
        mem.write_u32(params + 48, 1);
        mem.write_u32(params + 52, field);
        mem.write_u32(field + 32, text);
        mem.write_u32(field + 36, 8);
        mem.write_u32(field + 40, output);
        for (i, value) in "Hunter".encode_utf16().enumerate() {
            mem.write_u16(text + i as u32 * 2, value);
        }
        let mut osk = OskState::default();
        assert_eq!(osk.init(&mut mem, params), 0);
        let id = osk.request.as_ref().unwrap().id;
        assert!(osk.complete(&mut mem, id, None));
        assert_eq!(osk.status(&mut mem), 1);
        assert_eq!(osk.status(&mut mem), 2);
        assert_eq!(osk.status(&mut mem), 3);
        assert_eq!(mem.read_u32(field + 44), 1);
        assert_eq!(read_utf16(&mem, output, 8), "Hunter");
    }
}
