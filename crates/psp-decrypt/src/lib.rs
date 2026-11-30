use std::io::Read;

use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, KeyIvInit};
use flate2::read::GzDecoder;
use sha1::{Digest, Sha1};
use thiserror::Error;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

#[derive(Debug, Error)]
pub enum DecryptError {
    #[error("Input too small ({0} bytes) to be a ~PSP executable")]
    TooSmall(usize),
    #[error("Unsupported ~PSP tag: 0x{0:08X}")]
    UnsupportedTag(u32),
    #[error("Header SHA-1 verification failed")]
    Sha1Mismatch,
    #[error("Invalid KIRK payload bounds")]
    InvalidBounds,
    #[error("Gzip decompression failed: {0}")]
    Decompress(#[from] std::io::Error),
}

const KIRK1_KEY: [u8; 16] = [
    0x98, 0xC9, 0x40, 0x97, 0x5C, 0x1D, 0x10, 0xE8, 0x7F, 0xE6, 0x0E, 0xA3, 0xFD, 0x03, 0xA8, 0xBA,
];

struct TagInfo {
    tag: u32,
    key: [u8; 16],
    code: u8,
}

const TAG_TABLE: &[TagInfo] = &[
    // 0xD9160BF0 (5.55+ / MHP3rd HD Ver.)
    TagInfo {
        tag: 0xD916_0BF0,
        key: [
            0x83, 0x83, 0xF1, 0x37, 0x53, 0xD0, 0xBE, 0xFC, 0x8D, 0xA7, 0x32, 0x52, 0x46, 0x0A,
            0xC2, 0xC2,
        ],
        code: 0x5D,
    },
    // 0xD91611F0 (6.20)
    TagInfo {
        tag: 0xD916_11F0,
        key: [
            0x5E, 0x4E, 0x0D, 0x92, 0xC3, 0x0A, 0x22, 0xF5, 0x62, 0xB8, 0x5B, 0x28, 0x06, 0x8A,
            0x4A, 0xBB,
        ],
        code: 0x5D,
    },
    // 0xD91612F0 (6.20)
    TagInfo {
        tag: 0xD916_12F0,
        key: [
            0xB2, 0x3E, 0xDF, 0xDF, 0xA5, 0xCE, 0xBF, 0x9E, 0x48, 0x8B, 0x67, 0x26, 0x19, 0xB6,
            0xD8, 0xFA,
        ],
        code: 0x5D,
    },
    // 0xD91613F0 (6.30)
    TagInfo {
        tag: 0xD916_13F0,
        key: [
            0x91, 0xAC, 0xEA, 0xD7, 0x99, 0x7A, 0xE1, 0x5E, 0x2C, 0x12, 0x71, 0x0D, 0xDF, 0x24,
            0x3E, 0x35,
        ],
        code: 0x5D,
    },
    // 0xD91614F0 (6.35)
    TagInfo {
        tag: 0xD916_14F0,
        key: [
            0x71, 0x29, 0x64, 0x43, 0x5F, 0xF1, 0xC6, 0xCE, 0xDA, 0x47, 0xF7, 0x56, 0xCA, 0x05,
            0x38, 0xEB,
        ],
        code: 0x5D,
    },
    // 0xD91615F0 (6.36 - MHP3rd PSP)
    TagInfo {
        tag: 0xD916_15F0,
        key: [
            0xB4, 0xAD, 0x3D, 0xB4, 0x94, 0xCD, 0xDE, 0x88, 0xAB, 0x1E, 0xAA, 0x39, 0x8B, 0x32,
            0xFA, 0x6A,
        ],
        code: 0x5D,
    },
];

fn keyvault_key(code: u8) -> Result<[u8; 16], DecryptError> {
    match code {
        0x5D => Ok([
            0x11, 0x5A, 0x5D, 0x20, 0xD5, 0x3A, 0x8D, 0xD3, 0x9C, 0xC5, 0xAF, 0x41, 0x0F, 0x0F,
            0x18, 0x6F,
        ]),
        _ => Err(DecryptError::UnsupportedTag(code as u32)),
    }
}

fn kirk7_inplace(buf: &mut [u8], key: &[u8; 16]) {
    let iv = [0u8; 16];
    let _ = Aes128CbcDec::new(key.into(), &iv.into()).decrypt_padded_mut::<NoPadding>(buf);
}

fn expand_seed(seed: &[u8; 16], code: u8) -> Result<[u8; 0x90], DecryptError> {
    let k = keyvault_key(code)?;
    let mut out = [0u8; 0x90];
    for (i, chunk) in out.chunks_exact_mut(16).enumerate() {
        chunk.copy_from_slice(seed);
        chunk[0] = i as u8;
    }
    kirk7_inplace(&mut out, &k);
    Ok(out)
}

/// Decrypts a `~PSP` executable (and decompresses gzip if compressed) into a raw ELF.
pub fn decrypt_psp(inbuf: &[u8]) -> Result<Vec<u8>, DecryptError> {
    if inbuf.len() >= 4 && &inbuf[0..4] == b"\x7FELF" {
        return Ok(inbuf.to_vec());
    }
    if inbuf.len() < 0x150 || &inbuf[0..4] != b"~PSP" {
        return Err(DecryptError::TooSmall(inbuf.len()));
    }

    let tag = u32::from_le_bytes(inbuf[0xD0..0xD4].try_into().unwrap());
    let info = TAG_TABLE
        .iter()
        .find(|t| t.tag == tag)
        .ok_or(DecryptError::UnsupportedTag(tag))?;

    let decrypt_size = i32::from_le_bytes(inbuf[0xB0..0xB4].try_into().unwrap());
    if decrypt_size <= 0 || (decrypt_size as usize) > inbuf.len() {
        return Err(DecryptError::InvalidBounds);
    }

    let k = keyvault_key(info.code)?;
    let xorbuf = expand_seed(&info.key, info.code)?;

    // PRXType2 layout
    let tag_bytes = &inbuf[0xD0..0xD4];
    let empty = [0u8; 0x58];
    let mut id_and_rest = [0u8; 0x60];
    id_and_rest[0..0x10].copy_from_slice(&inbuf[0x140..0x150]); // id
    // Wait: PRXType2::decrypt runs kirk7(id, id, 0x60) where id..prxHeader?
    // Let's match PRXType2 struct layout: id(0x10) + sha1(0x14) + kirkHeader(0x40) -> 0x64? No, 0x60!
    // In PRXType2: id(0x10) is at 0x140..0x150, sha1(0x14) at 0x12C..0x140, kirkHeader(0x40) at 0x80..0xB0 + 0xC0..0xD0
    // In struct order: id(0x10) | sha1(0x14) | kirkHeader(0x40) | kirkMetadata(0x10) | prxHeader(0x80)
    // kirk7(id, id, 0x60) decrypts id(0x10) + sha1(0x14) + first 0x3C of kirkHeader!
    let mut type2_block = [0u8; 0x60];
    type2_block[0x00..0x10].copy_from_slice(&inbuf[0x140..0x150]); // id
    type2_block[0x10..0x24].copy_from_slice(&inbuf[0x12C..0x140]); // sha1
    type2_block[0x24..0x54].copy_from_slice(&inbuf[0x80..0xB0]); // kirkHeader[0..0x30]
    type2_block[0x54..0x60].copy_from_slice(&inbuf[0xC0..0xCC]); // kirkHeader[0x30..0x3C]
    kirk7_inplace(&mut type2_block, &k);

    let id = &type2_block[0x00..0x10];
    let sha1_expected = &type2_block[0x10..0x24];
    let mut kirk_header_enc = [0u8; 0x40];
    kirk_header_enc[0x00..0x3C].copy_from_slice(&type2_block[0x24..0x60]);
    kirk_header_enc[0x3C..0x40].copy_from_slice(&inbuf[0xCC..0xD0]);

    let kirk_metadata = &inbuf[0xB0..0xC0];
    let prx_header = &inbuf[0x00..0x80];

    let mut hasher = Sha1::new();
    hasher.update(tag_bytes);
    hasher.update(&xorbuf[0..0x10]);
    hasher.update(empty);
    hasher.update(id);
    hasher.update(kirk_header_enc);
    hasher.update(kirk_metadata);
    hasher.update(prx_header);
    let sha1_actual = hasher.finalize();

    if sha1_actual.as_slice() != sha1_expected {
        return Err(DecryptError::Sha1Mismatch);
    }

    // decryptKirkHeader
    let mut hdr = [0u8; 0x40];
    for i in 0..0x40 {
        hdr[i] = kirk_header_enc[i] ^ xorbuf[0x10 + i];
    }
    kirk7_inplace(&mut hdr, &k);
    for i in 0..0x40 {
        hdr[i] ^= xorbuf[0x50 + i];
    }

    // Reconstruct KIRK_CMD1_HEADER (0x90 bytes):
    // 0x00..0x40: decrypted AES/CMAC keys & ECDSA header
    // 0x40..0x70: zeros (except mode=1 at 0x60)
    // 0x70..0x80: kirkMetadata (data_size at 0x70, data_offset at 0x74)
    let data_size = u32::from_le_bytes(kirk_metadata[0..4].try_into().unwrap()) as usize;
    let data_offset = u32::from_le_bytes(kirk_metadata[4..8].try_into().unwrap()) as usize;

    // Payload in ~PSP starts at 0xD0 + data_offset (0x150 when data_offset == 0x80)
    let payload_start = 0xD0usize.saturating_add(data_offset);
    let aligned_size = (data_size + 15) & !15;
    let payload_end = payload_start
        .checked_add(aligned_size)
        .ok_or(DecryptError::InvalidBounds)?;
    if payload_end > inbuf.len() {
        return Err(DecryptError::InvalidBounds);
    }

    // KIRK CMD1: decrypt AES key (first 16 bytes of hdr) with KIRK1_KEY
    let mut keys_buf = [0u8; 32];
    keys_buf.copy_from_slice(&hdr[0..32]);
    let iv0 = [0u8; 16];
    let _ = Aes128CbcDec::new(&KIRK1_KEY.into(), &iv0.into())
        .decrypt_padded_mut::<NoPadding>(&mut keys_buf);
    let aes_key: [u8; 16] = keys_buf[0..16].try_into().unwrap();

    // Decrypt payload with aes_key
    let mut decrypted = inbuf[payload_start..payload_end].to_vec();
    let _ = Aes128CbcDec::new(&aes_key.into(), &iv0.into())
        .decrypt_padded_mut::<NoPadding>(&mut decrypted);
    decrypted.truncate(decrypt_size as usize);

    // If gzip-compressed (1F 8B), decompress to ELF
    if decrypted.len() >= 2 && decrypted[0] == 0x1F && decrypted[1] == 0x8B {
        let mut gz = GzDecoder::new(&decrypted[..]);
        let mut elf = Vec::new();
        gz.read_to_end(&mut elf)?;
        return Ok(elf);
    }

    Ok(decrypted)
}

#[cfg(test)]
mod tests {
    use super::decrypt_psp;
    use std::path::Path;

    #[test]
    fn decrypts_extracted_eboot_if_present() {
        let p = Path::new("../../extracted/NPJB40001/PSP_GAME/SYSDIR/EBOOT.BIN");
        if !p.exists() {
            return;
        }
        let raw = std::fs::read(p).unwrap();
        let elf = decrypt_psp(&raw).expect("decrypt_psp should succeed on NPJB40001 EBOOT.BIN");
        assert!(elf.starts_with(b"\x7FELF"), "output must be a valid ELF");
        println!("Decrypted ELF size: {} bytes", elf.len());
    }
}
