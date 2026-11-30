use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SfoError {
    #[error("Invalid PARAM.SFO: {0}")]
    InvalidFormat(String),
}

#[derive(Debug, Clone)]
pub enum SfoValue {
    Text(String),
    Int(u32),
    Bytes(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct ParamSfo {
    pub entries: BTreeMap<String, SfoValue>,
}

impl ParamSfo {
    pub fn parse(data: &[u8]) -> Result<Self, SfoError> {
        if data.len() < 20 || &data[0..4] != b"\x00PSF" {
            return Err(SfoError::InvalidFormat("Missing \\x00PSF magic".into()));
        }

        let key_table_start = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        let data_table_start = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
        let count = u32::from_le_bytes(data[16..20].try_into().unwrap()) as usize;

        if 20 + count * 16 > data.len() {
            return Err(SfoError::InvalidFormat("Truncated SFO index table".into()));
        }

        let mut entries = BTreeMap::new();
        for i in 0..count {
            let off = 20 + i * 16;
            let key_off = u16::from_le_bytes(data[off..off + 2].try_into().unwrap()) as usize;
            let fmt = u16::from_le_bytes(data[off + 2..off + 4].try_into().unwrap());
            let data_len = u32::from_le_bytes(data[off + 4..off + 8].try_into().unwrap()) as usize;
            let data_off = u32::from_le_bytes(data[off + 12..off + 16].try_into().unwrap()) as usize;

            let abs_key = key_table_start + key_off;
            if abs_key >= data.len() {
                continue;
            }
            let key_end = data[abs_key..]
                .iter()
                .position(|&b| b == 0)
                .map(|p| abs_key + p)
                .unwrap_or(data.len());
            let key = String::from_utf8_lossy(&data[abs_key..key_end]).to_string();

            let abs_data = data_table_start + data_off;
            if abs_data + data_len > data.len() {
                continue;
            }
            let raw = &data[abs_data..abs_data + data_len];

            let val = match fmt {
                0x0004 | 0x0204 => {
                    let s = String::from_utf8_lossy(raw)
                        .trim_end_matches('\0')
                        .to_string();
                    SfoValue::Text(s)
                }
                0x0404 if raw.len() >= 4 => {
                    SfoValue::Int(u32::from_le_bytes(raw[0..4].try_into().unwrap()))
                }
                _ => SfoValue::Bytes(raw.to_vec()),
            };

            entries.insert(key, val);
        }

        Ok(Self { entries })
    }

    pub fn get_text(&self, key: &str) -> Option<&str> {
        match self.entries.get(key) {
            Some(SfoValue::Text(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn disc_id(&self) -> Option<&str> {
        self.get_text("DISC_ID")
    }

    pub fn title(&self) -> Option<&str> {
        self.get_text("TITLE")
    }

    pub fn disc_version(&self) -> Option<&str> {
        self.get_text("DISC_VERSION")
    }

    pub fn psp_system_ver(&self) -> Option<&str> {
        self.get_text("PSP_SYSTEM_VER")
    }
}
