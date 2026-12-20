//! Host fonts used by the guest sceFont rasterizer. Launcher text uses egui.
use ab_glyph::{Font, FontArc};
use std::{path::Path, sync::OnceLock};

fn first_font(dir: &Path, names: &[&str]) -> Option<FontArc> {
    names.iter().find_map(|name| {
        let bytes = std::fs::read(dir.join(name)).ok()?;
        let font = FontArc::try_from_vec(bytes).ok()?;
        #[cfg(target_os = "android")]
        eprintln!("sceFont loaded {name}");
        Some(font)
    })
}

#[cfg(target_os = "android")]
fn system_font(japanese: bool) -> Option<FontArc> {
    let names: &[&str] = if japanese {
        &[
            "NotoSansCJK-Regular.ttc",
            "NotoSansJP-Regular.otf",
            "NotoSansJP-Regular.ttf",
            "DroidSansJapanese.ttf",
            "DroidSansFallback.ttf",
            "NotoSerifCJK-Regular.ttc",
        ]
    } else {
        &[
            "Roboto-Medium.ttf",
            "RobotoStatic-Regular.ttf",
            "Roboto-Regular.ttf",
            "DroidSans.ttf",
        ]
    };
    first_font(Path::new("/system/fonts"), names)
}

#[cfg(not(target_os = "android"))]
fn system_font(japanese: bool) -> Option<FontArc> {
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
    if japanese {
        first_font(&dir, &["msgothic.ttc"])
    } else {
        first_font(&dir, &["seguisb.ttf", "segoeui.ttf"])
    }
}

fn bundled_font() -> &'static FontArc {
    static BUNDLED: OnceLock<FontArc> = OnceLock::new();
    BUNDLED.get_or_init(|| {
        FontArc::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).expect("embedded launcher font")
    })
}

pub(crate) fn resolve(code: u32) -> Option<(&'static FontArc, char, f32)> {
    static LATIN: OnceLock<Option<FontArc>> = OnceLock::new();
    static JAPANESE: OnceLock<Option<FontArc>> = OnceLock::new();
    let original = char::from_u32(code)?;
    let ch = if (0xff01..=0xff5e).contains(&code) {
        char::from_u32(code - 0xfee0)?
    } else {
        original
    };
    let latin = LATIN
        .get_or_init(|| system_font(false))
        .as_ref()
        .unwrap_or_else(|| bundled_font());
    if latin.glyph_id(ch).0 != 0 {
        return Some((latin, ch, 15.5));
    }
    // The CJK collection can be tens of MB. Only load it on a missing glyph.
    if let Some(font) = JAPANESE.get_or_init(|| system_font(true)).as_ref() {
        if font.glyph_id(original).0 != 0 {
            return Some((font, original, 14.0));
        }
    }
    Some((bundled_font(), ch, 15.5))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cpu::CpuState, memory::PspMemory, nid};
    #[test]
    fn fallback_has_outlines_for_menu_text() {
        let font = bundled_font();
        for c in "Quest0123!?".chars() {
            let id = font.glyph_id(c);
            assert_ne!(id.0, 0);
            assert!(font.outline_glyph(id.with_scale(15.5)).is_some());
        }
        assert_eq!(resolve(0xff21).unwrap().1, 'A');
        assert!(resolve(0x110000).is_none());
    }

    #[test]
    fn guest_font_writes_visible_text_in_all_bitmap_formats() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        let info = 0x0900_0000;
        let dst = info + 64;
        cpu.gpr[6] = info;
        mem.write_u16(info + 12, 16);
        mem.write_u16(info + 14, 16);
        mem.write_u32(info + 20, dst);
        for ch in "Aｂ7!?あア狩猟".chars() {
            let (font, c, _) = resolve(ch as u32).unwrap();
            assert_ne!(font.glyph_id(c).0, 0, "missing {ch}");
            cpu.gpr[5] = ch as u32;
            for (fmt, stride) in [8, 8, 16, 48, 64].into_iter().enumerate() {
                mem.write_u32(info, fmt as u32);
                mem.write_u16(info + 16, stride);
                let len = u32::from(stride) * 16;
                mem.fill_bytes(dst, 0, len as usize);
                mem.write_u8(dst + len, 0x5a);
                nid::dispatch(nid::NID_SCE_FONT_GET_CHAR_GLYPH_IMAGE, &mut cpu, &mut mem);
                assert!(
                    (0..len).any(|i| mem.read_u8(dst + i) != 0),
                    "blank {ch} in format {fmt}"
                );
                assert_eq!(mem.read_u8(dst + len), 0x5a);
            }
        }
    }
}
