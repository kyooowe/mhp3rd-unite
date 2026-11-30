#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EbootFormat {
    /// Encrypted PSP executable (`~PSP` header)
    EncryptedPsp,
    /// Decrypted ELF executable (`\x7FELF` header)
    DecryptedElf {
        e_type: u16,
        e_machine: u16,
        e_entry: u32,
        phnum: u16,
        shnum: u16,
    },
    Unknown([u8; 4]),
}

#[derive(Debug, Clone)]
pub struct EbootInfo {
    pub size_bytes: usize,
    pub format: EbootFormat,
}

impl EbootInfo {
    pub fn inspect(data: &[u8]) -> Self {
        let size_bytes = data.len();
        if data.len() >= 4 && &data[0..4] == b"~PSP" {
            return Self {
                size_bytes,
                format: EbootFormat::EncryptedPsp,
            };
        }

        if data.len() >= 52 && &data[0..4] == b"\x7FELF" {
            let e_type = u16::from_le_bytes(data[16..18].try_into().unwrap());
            let e_machine = u16::from_le_bytes(data[18..20].try_into().unwrap());
            let e_entry = u32::from_le_bytes(data[24..28].try_into().unwrap());
            let phnum = u16::from_le_bytes(data[44..46].try_into().unwrap());
            let shnum = u16::from_le_bytes(data[48..50].try_into().unwrap());
            return Self {
                size_bytes,
                format: EbootFormat::DecryptedElf {
                    e_type,
                    e_machine,
                    e_entry,
                    phnum,
                    shnum,
                },
            };
        }

        let mut magic = [0u8; 4];
        let copy_len = data.len().min(4);
        magic[..copy_len].copy_from_slice(&data[..copy_len]);
        Self {
            size_bytes,
            format: EbootFormat::Unknown(magic),
        }
    }
}
