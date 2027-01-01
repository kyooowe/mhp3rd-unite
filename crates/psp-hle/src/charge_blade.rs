//! True 13th weapon class: MH4U Charge Blade.
//!
//! Uses MHP3rd's unused equipment storage slot `kind = 10` (between `9 = HBG`
//! and `11 = LBG`, already inside the game's `(kind - 5) < 13` range check).
//! Gameplay visuals reuse existing MHP3rd placeholder meshes/animations until
//! original or user-supplied Charge Blade assets are attached.
use crate::memory::PspMemory;

pub const WEAPON_KIND: u8 = 10;
pub const PROTO_IMPACT_RECORD: u32 = 0x0001_0a01;
pub const PROTO_ELEMENT_RECORD: u32 = 0x0002_0a01;
/// Verified NPJB40001 `character` struct offsets (`*0x08ab_3640`).
const CHARACTER_PTR: u32 = 0x08ab_3640;
const EQUIP_WEAPON_OFFSET: u32 = 0x894;
const EQUIP_BOX_OFFSET: u32 = 0x9c4;
const EQUIP_BOX_SLOTS: u32 = 1000;
const EQUIP_BOX_STRIDE: u32 = 12;

/// MHP3rd runtime actor animation class (`actor + 0x62`) used as placeholder
/// for Charge Blade: `1` = Sword & Shield (sword + shield mesh + guard moves).
pub const PLACEHOLDER_ACTOR_CLASS: u8 = 1;

// Low kernel page shared with the offline Hall extension. The volatile
// 0x08400000..0x08800000 partition is reused for monster motion data.
const PATCH_BASE: u32 = crate::memory::RAM_BASE;
const PATCH_HI: u32 = PATCH_BASE >> 16;
pub const TABLE_ADDR: u32 = PATCH_BASE + 0x0400;
pub const MODEL_GETTER_ADDR: u32 = PATCH_BASE + 0x0500;
pub const ENTRY_GETTER_ADDR: u32 = PATCH_BASE + 0x0540;
pub const KIND_TO_CLASS_TRAMPOLINE: u32 = PATCH_BASE + 0x0580;
pub const ENTRY_SLOT_GETTER_ADDR: u32 = PATCH_BASE + 0x05c0;
pub const PRICE_GETTER_ADDR: u32 = PATCH_BASE + 0x0600;
pub const NAME_TRAMPOLINE: u32 = PATCH_BASE + 0x0640;
pub const NAME_IMPACT_ADDR: u32 = PATCH_BASE + 0x06a0;
pub const NAME_ELEMENT_ADDR: u32 = PATCH_BASE + 0x06c0;
pub const CB_UV_16_ADDR: u32 = PATCH_BASE + 0x06e0;
pub const CB_UV_24_ADDR: u32 = PATCH_BASE + 0x06e8;
pub const ICON_16_TRAMPOLINE: u32 = PATCH_BASE + 0x0700;
pub const ICON_24_TRAMPOLINE: u32 = PATCH_BASE + 0x0740;
/// Number of table slots written (`[0]` sentinel + `[1]` Proto Impact + `[2]` Proto Element).
/// MHP3rd's save sanitizer (`0x08872158`, `0x088720b8`) compares `sltu id, count[kind]`,
/// so `count[10]` must be `3` to keep both `id = 1` and `id = 2` alive on save/reload.
pub const ENTRY_COUNT: u16 = 3;
const ENTRY_STRIDE: u32 = 28;

// Verified NPJB40001 EBOOT addresses (checked against original instruction words before patching).
const COUNT_TABLE_ADDR: u32 = 0x089c_d250;
const MODEL_JTABLE_ENTRY: u32 = 0x0896_ad94 + (WEAPON_KIND as u32) * 4;
const ENTRY_SLOT_JTABLE_ENTRY: u32 = 0x0896_addc + (WEAPON_KIND as u32) * 4;
const ENTRY_JTABLE_ENTRY: u32 = 0x0896_ae24 + (WEAPON_KIND as u32) * 4;
const PRICE_JTABLE_ENTRY: u32 = 0x0896_ae6c + (WEAPON_KIND as u32) * 4;
/// Verified NPJB40001 weapon icon sprite ID table (read by `0x088fd150`).
/// Index 10 originally shares LBG's icon (`63`); give Charge Blade its own
/// dedicated unused ID (`86`) routed through `ICON_16_HOOK` / `ICON_24_HOOK`
/// to our original pixel Charge Blade glyph stamped into empty atlas cells:
/// - 24x24 sheet (`sub[0]`, 256x256 CLUT4 swizzled): `(72, 192, 24, 24)`
/// - 16x16 sheet (`sub[4]`, 160x160 CLUT4 swizzled): `(48, 128, 16, 16)`
const ICON_TABLE_ENTRY: u32 = 0x089f_e5f4 + (WEAPON_KIND as u32) * 4;
const ORIG_ICON_ID: u32 = 63;
const LEGACY_SNS_ICON_ID: u32 = 57;
pub const CB_ICON_ID: u32 = 86;
const ICON_16_HOOK: u32 = 0x0890_0fe0;
const ICON_16_RET: u32 = 0x0890_0ff4;
const ICON_16_TABLE_LO: u16 = 0xec8c;
const ORIG_ICON_16: [u32; 5] = [
    0x0007_10c0,
    0x8508_0000,
    0x3c07_08a0,
    0x24e7_ec8c,
    0x0047_3821,
];
const ICON_16_JUMP: u32 = 0x0800_0000 | (ICON_16_TRAMPOLINE >> 2);
const ICON_24_HOOK: u32 = 0x0890_1038;
const ICON_24_RET: u32 = 0x0890_104c;
const ICON_24_TABLE_LO: u16 = 0xef24;
const ORIG_ICON_24: [u32; 5] = [
    0x0007_10c0,
    0x8508_0000,
    0x3c07_08a0,
    0x24e7_ef24,
    0x0047_3821,
];
const ICON_24_JUMP: u32 = 0x0800_0000 | (ICON_24_TRAMPOLINE >> 2);
// Keep the native weapon object alive for the quest actor. Only the
// renderer suppresses its mesh. The guest still needs the model for combat.
#[cfg(test)]
const MODEL_BUILDER: u32 = 0x088b_9b68;
#[cfg(test)]
const MODEL_PROLOGUE: [u32; 3] = [0x3c13_08a4, 0x8e64_9c1c, 0x9245_0076];
const ICON_TMH_HINT: u32 = 0x0939_e680;
const ICON_TMH_COUNT: u32 = 6;
const ICON_24_SUB_SIZE: u32 = 0x87f0;
const ICON_16_SUB_SIZE: u32 = 0x39f0;
const CB_UV_16: [u16; 4] = [48, 128, 16, 16];
const CB_UV_24: [u16; 4] = [72, 192, 24, 24];

/// Original Charge Blade 15x15 split shield and diagonal blade (matches `mhp3rd-launcher/src/touch/icons.rs`).
/// Shades map to MHP3rd's native CLUT4 icon palette (`0`=clear, `2`=outline,
/// `6/8/b/e/f`=grayscale ramp), so the game's rarity/phial tint multiplies cleanly.
pub const ORIGINAL_CB_GLYPH: [&str; 15] = [
    ".............55",
    ".....5......554",
    "...55443...5542",
    ".55432342.5542.",
    "5432151235542..",
    "542155215542...",
    "54255455421....",
    "43245154231....",
    ".432545321.....",
    "..4542331......",
    ".1554211.......",
    "..32443........",
    ".431.23........",
    "531............",
    "32.............",
];
const ORIG_MODEL_FN: u32 = 0x0885_cce8;
const ORIG_ENTRY_SLOT_FN: u32 = 0x0885_d284;
const ORIG_ENTRY_FN: u32 = 0x0885_d534;
const ORIG_PRICE_FN: u32 = 0x0885_d804;
const KIND_TO_CLASS_FN: u32 = 0x0885_ce2c;
const ORIG_KIND_TO_CLASS: [u32; 4] = [0x24a2_fffb, 0x3042_00ff, 0x03e0_0008, 0x0000_0000];
const KIND_TO_CLASS_JUMP: u32 = 0x0800_0000 | (KIND_TO_CLASS_TRAMPOLINE >> 2);
const NAME_FN: u32 = 0x0885_ce3c;
const ORIG_NAME_FN: [u32; 2] = [0x30a5_00ff, 0x27bd_fff0];
const NAME_JUMP: u32 = 0x0800_0000 | (NAME_TRAMPOLINE >> 2);

pub const fn weapon_class_for_kind(kind: u8) -> u8 {
    if kind == WEAPON_KIND {
        PLACEHOLDER_ACTOR_CLASS
    } else {
        kind.wrapping_sub(5)
    }
}

const BLADEMASTER_MASK_PATCHES: [(u32, u32, u32); 5] = [
    (0x0885_d948, 0x3463_71e0, 0x3463_75e0),
    (0x0885_e19c, 0x3463_71e0, 0x3463_75e0),
    (0x0885_e268, 0x3463_71e0, 0x3463_75e0),
    (0x0886_0a84, 0x3442_f1e0, 0x3442_f5e0),
    (0x0886_0b8c, 0x3463_71e0, 0x3463_75e0),
];

const GUNNER_MASK_PATCHES: [(u32, u32, u32); 3] = [
    (0x0885_d974, 0x3102_8e00, 0x3102_8a00),
    (0x0886_0b1c, 0x3062_0e00, 0x3062_0a00),
    (0x0886_0bbc, 0x3102_8e00, 0x3102_8a00),
];

/// Returns `true` when the Charge Blade `kind = 10` table and EBOOT patches are
/// installed (or verifies and installs them cleanly on NPJB40001).
pub fn install_kind10(m: &mut PspMemory) -> bool {
    let already = m.read_u32(MODEL_JTABLE_ENTRY) == MODEL_GETTER_ADDR
        && m.read_u32(ENTRY_SLOT_JTABLE_ENTRY) == ENTRY_SLOT_GETTER_ADDR
        && m.read_u32(ENTRY_JTABLE_ENTRY) == ENTRY_GETTER_ADDR
        && m.read_u32(PRICE_JTABLE_ENTRY) == PRICE_GETTER_ADDR
        && m.read_u16(COUNT_TABLE_ADDR + WEAPON_KIND as u32 * 2) == ENTRY_COUNT
        && m.read_u32(KIND_TO_CLASS_FN) == KIND_TO_CLASS_JUMP
        && m.read_u32(NAME_FN) == NAME_JUMP
        && m.read_u32(ICON_TABLE_ENTRY) == CB_ICON_ID
        && m.read_u32(ICON_16_HOOK) == ICON_16_JUMP
        && m.read_u32(ICON_24_HOOK) == ICON_24_JUMP;
    if already {
        return true;
    }

    // Refuse to patch anything that doesn't match the verified NPJB40001 layout.
    let icon_ok = matches!(
        m.read_u32(ICON_TABLE_ENTRY),
        ORIG_ICON_ID | LEGACY_SNS_ICON_ID | CB_ICON_ID
    );
    let icon16_ok = m.read_u32(ICON_16_HOOK) == ICON_16_JUMP
        || ORIG_ICON_16
            .iter()
            .enumerate()
            .all(|(i, &orig)| m.read_u32(ICON_16_HOOK + i as u32 * 4) == orig);
    let icon24_ok = m.read_u32(ICON_24_HOOK) == ICON_24_JUMP
        || ORIG_ICON_24
            .iter()
            .enumerate()
            .all(|(i, &orig)| m.read_u32(ICON_24_HOOK + i as u32 * 4) == orig);
    if m.read_u32(MODEL_JTABLE_ENTRY) != ORIG_MODEL_FN
        || (m.read_u32(ENTRY_SLOT_JTABLE_ENTRY) != ORIG_ENTRY_SLOT_FN
            && m.read_u32(ENTRY_SLOT_JTABLE_ENTRY) != ENTRY_SLOT_GETTER_ADDR)
        || m.read_u32(ENTRY_JTABLE_ENTRY) != ORIG_ENTRY_FN
        || (m.read_u32(PRICE_JTABLE_ENTRY) != ORIG_PRICE_FN
            && m.read_u32(PRICE_JTABLE_ENTRY) != PRICE_GETTER_ADDR)
        || !icon_ok
        || !icon16_ok
        || !icon24_ok
        || m.read_u16(COUNT_TABLE_ADDR + WEAPON_KIND as u32 * 2) != 0
        || ORIG_KIND_TO_CLASS
            .iter()
            .enumerate()
            .any(|(i, &orig)| m.read_u32(KIND_TO_CLASS_FN + i as u32 * 4) != orig)
        || (m.read_u32(NAME_FN) != ORIG_NAME_FN[0] || m.read_u32(NAME_FN + 4) != ORIG_NAME_FN[1])
        || BLADEMASTER_MASK_PATCHES
            .iter()
            .any(|&(addr, orig, _)| m.read_u32(addr) != orig)
        || GUNNER_MASK_PATCHES
            .iter()
            .any(|&(addr, orig, _)| m.read_u32(addr) != orig)
    {
        return false;
    }

    // Populate 3 x 28-byte weapon entries: [0] sentinel, [1] Proto Impact, [2] Proto Element.
    // Layout mirrors MHP3rd blademaster entries (see SnS at 0x089953b0).
    let sentinel: [u8; 28] = [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x03, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let proto_impact: [u8; 28] = [
        0x1f, 0x00, 0x01, 0x00, 0xb4, 0x00, 0x00, 0x00, 0x09, 0x00, 0x32, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x03, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00,
    ];
    let proto_element: [u8; 28] = [
        0x1f, 0x00, 0x02, 0x00, 0xc8, 0x00, 0x00, 0x00, 0x09, 0x00, 0x32, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x03, 0x01, 0x01, 0x02, 0x00, 0x00, 0x00,
    ];
    m.write_bytes(TABLE_ADDR, &sentinel);
    m.write_bytes(TABLE_ADDR + ENTRY_STRIDE, &proto_impact);
    m.write_bytes(TABLE_ADDR + ENTRY_STRIDE * 2, &proto_element);

    // MIPS getter: entry_ptr(a2 = r6) -> v0 = &TABLE[min(id, ENTRY_COUNT)? -> 0 if out of range]
    let entry_fn: [u32; 11] = [
        0x2cc3_0003,            // sltiu r3, r6, 3
        0x1460_0002,            // bne   r3, r0, +2 (skip zeroing)
        0x0000_0000,            // nop
        0x0000_3021,            // addu  r6, r0, r0
        0x0006_1880,            // sll   r3, r6, 2
        0x0006_2140,            // sll   r4, r6, 5
        0x0083_2023,            // subu  r4, r4, r3       ; r4 = r6 * 28
        0x3c02_0000 | PATCH_HI, // lui   r2, patch base high
        0x3442_0400,            // ori   r2, r2, 0x0400
        0x03e0_0008,            // jr    r31
        0x0082_1021,            // addu  r2, r4, r2       ; delay slot
    ];
    for (i, w) in entry_fn.into_iter().enumerate() {
        m.write_u32(ENTRY_GETTER_ADDR + i as u32 * 4, w);
    }

    // MIPS getter: model_byte(a2 = r6) -> v0 = TABLE[id * 28 + 2]
    let model_fn: [u32; 13] = [
        0x2cc3_0003,            // sltiu r3, r6, 3
        0x1460_0002,            // bne   r3, r0, +2
        0x0000_0000,            // nop
        0x0000_3021,            // addu  r6, r0, r0
        0x0006_1880,            // sll   r3, r6, 2
        0x0006_2140,            // sll   r4, r6, 5
        0x0083_2023,            // subu  r4, r4, r3       ; r4 = r6 * 28
        0x3c02_0000 | PATCH_HI, // lui   r2, patch base high
        0x3442_0400,            // ori   r2, r2, 0x0400
        0x0082_1021,            // addu  r2, r4, r2
        0x9042_0002,            // lbu   r2, 2(r2)
        0x03e0_0008,            // jr    r31
        0x0000_0000,            // nop
    ];
    for (i, w) in model_fn.into_iter().enumerate() {
        m.write_u32(MODEL_GETTER_ADDR + i as u32 * 4, w);
    }

    // MIPS trampoline for 0x0885_ce2c(mgr, kind): maps kind == 10 (Charge Blade)
    // to placeholder actor class 1 (SnS) while keeping all other kinds as (kind - 5) & 0xff.
    let kind_to_class_fn: [u32; 9] = [
        0x30a3_00ff, // andi  r3, r5, 0xff
        0x2402_000a, // addiu r2, r0, 10
        0x1062_0004, // beq   r3, r2, cb_class (+4 from delay slot -> [7])
        0x0000_0000, // nop
        0x24a2_fffb, // addiu r2, r5, -5
        0x03e0_0008, // jr    r31
        0x3042_00ff, // andi  r2, r2, 0xff  ; delay slot
        0x03e0_0008, // cb_class: jr r31
        0x2402_0001, // addiu r2, r0, 1     ; delay slot
    ];
    for (i, w) in kind_to_class_fn.into_iter().enumerate() {
        m.write_u32(KIND_TO_CLASS_TRAMPOLINE + i as u32 * 4, w);
    }

    // MIPS getter for 0x0896_addc[10] (0x0885_d09c): reads id = lhu 2(a1), returns &TABLE[id * 28].
    let entry_slot_fn: [u32; 12] = [
        0x94a6_0002,            // lhu   r6, 2(r5)
        0x2cc3_0003,            // sltiu r3, r6, 3
        0x1460_0002,            // bne   r3, r0, +2
        0x0000_0000,            // nop
        0x0000_3021,            // addu  r6, r0, r0
        0x0006_1880,            // sll   r3, r6, 2
        0x0006_2140,            // sll   r4, r6, 5
        0x0083_2023,            // subu  r4, r4, r3       ; r4 = r6 * 28
        0x3c02_0000 | PATCH_HI, // lui   r2, patch base high
        0x3442_0400,            // ori   r2, r2, 0x0400
        0x03e0_0008,            // jr    r31
        0x0082_1021,            // addu  r2, r4, r2       ; delay slot
    ];
    for (i, w) in entry_slot_fn.into_iter().enumerate() {
        m.write_u32(ENTRY_SLOT_GETTER_ADDR + i as u32 * 4, w);
    }

    // MIPS getter for 0x0896_ae6c[10] (0x0885_d640): sell price lw TABLE[id * 28 + 4].
    let price_fn: [u32; 13] = [
        0x2cc3_0003,            // sltiu r3, r6, 3
        0x1460_0002,            // bne   r3, r0, +2
        0x0000_0000,            // nop
        0x0000_3021,            // addu  r6, r0, r0
        0x0006_1880,            // sll   r3, r6, 2
        0x0006_2140,            // sll   r4, r6, 5
        0x0083_2023,            // subu  r4, r4, r3
        0x3c02_0000 | PATCH_HI, // lui   r2, patch base high
        0x3442_0400,            // ori   r2, r2, 0x0400
        0x0082_1021,            // addu  r2, r4, r2
        0x8c42_0004,            // lw    r2, 4(r2)
        0x03e0_0008,            // jr    r31
        0x0000_0000,            // nop
    ];
    for (i, w) in price_fn.into_iter().enumerate() {
        m.write_u32(PRICE_GETTER_ADDR + i as u32 * 4, w);
    }

    // Equipment names & trampoline for 0x0885_ce3c(mgr, kind, id).
    m.write_bytes(NAME_IMPACT_ADDR, b"Proto Impact CB\0");
    m.write_bytes(NAME_ELEMENT_ADDR, b"Proto Element CB\0");
    let name_trampoline: [u32; 17] = [
        0x30a3_00ff,                        // andi  r3, r5, 0xff
        0x2402_000a,                        // addiu r2, r0, 10
        0x1462_000b,                        // bne   r3, r2, orig (+11 from delay slot -> [14])
        0x0000_0000,                        // nop
        0x30c3_ffff,                        // andi  r3, r6, 0xffff
        0x2402_0002,                        // addiu r2, r0, 2
        0x1062_0004,                        // beq   r3, r2, ret_elem (+4 from delay slot -> [11])
        0x0000_0000,                        // nop
        0x3c02_0000 | PATCH_HI,             // lui   r2, patch base high
        0x03e0_0008,                        // jr    r31
        0x3442_06a0,                        // ori   r2, r2, 0x06a0 (Proto Impact CB)
        0x3c02_0000 | PATCH_HI,             // ret_elem: lui r2, patch base high
        0x03e0_0008,                        // jr    r31
        0x3442_06c0,                        // ori   r2, r2, 0x06c0 (Proto Element CB)
        0x30a5_00ff,                        // orig: andi r5, r5, 0xff
        0x0800_0000 | ((NAME_FN + 8) >> 2), // j 0x0885_ce44
        0x27bd_fff0,                        // addiu r29, r29, -16 (delay slot)
    ];
    for (i, w) in name_trampoline.into_iter().enumerate() {
        m.write_u32(NAME_TRAMPOLINE + i as u32 * 4, w);
    }

    // Dedicated Charge Blade UV rects + icon lookup trampolines (16x16 & 24x24).
    for (i, val) in CB_UV_16.into_iter().enumerate() {
        m.write_u16(CB_UV_16_ADDR + i as u32 * 2, val);
    }
    for (i, val) in CB_UV_24.into_iter().enumerate() {
        m.write_u16(CB_UV_24_ADDR + i as u32 * 2, val);
    }
    let write_icon_trampoline =
        |m: &mut PspMemory, addr: u32, orig_lo: u16, ret_addr: u32, cb_uv_addr: u32| {
            let code: [u32; 12] = [
                0x8508_0000,                         // lh    r8, 0(r8)
                0x2402_0000 | CB_ICON_ID,            // addiu r2, r0, 86
                0x10e2_0006, // beq   r7, r2, cb_uv (+6 from delay slot -> [9])
                0x0000_0000, // nop
                0x0007_10c0, // sll   r2, r7, 3
                0x3c07_08a0, // lui   r7, 0x08a0
                0x24e7_0000 | orig_lo as u32, // addiu r7, r7, orig_lo
                0x0800_0000 | (ret_addr >> 2), // j ret_addr
                0x0047_3821, // addu  r7, r2, r7 (delay slot)
                0x3c07_0000 | PATCH_HI, // cb_uv: lui r7, patch base high
                0x0800_0000 | (ret_addr >> 2), // j ret_addr
                0x34e7_0000 | (cb_uv_addr & 0xffff), // ori r7, r7, cb_uv_lo (delay slot)
            ];
            for (i, w) in code.into_iter().enumerate() {
                m.write_u32(addr + i as u32 * 4, w);
            }
        };
    write_icon_trampoline(
        m,
        ICON_16_TRAMPOLINE,
        ICON_16_TABLE_LO,
        ICON_16_RET,
        CB_UV_16_ADDR,
    );
    write_icon_trampoline(
        m,
        ICON_24_TRAMPOLINE,
        ICON_24_TABLE_LO,
        ICON_24_RET,
        CB_UV_24_ADDR,
    );

    for (addr, _, patched) in BLADEMASTER_MASK_PATCHES {
        m.write_u32(addr, patched);
    }
    for (addr, _, patched) in GUNNER_MASK_PATCHES {
        m.write_u32(addr, patched);
    }
    m.write_u16(COUNT_TABLE_ADDR + WEAPON_KIND as u32 * 2, ENTRY_COUNT);
    m.write_u32(MODEL_JTABLE_ENTRY, MODEL_GETTER_ADDR);
    m.write_u32(ENTRY_SLOT_JTABLE_ENTRY, ENTRY_SLOT_GETTER_ADDR);
    m.write_u32(ENTRY_JTABLE_ENTRY, ENTRY_GETTER_ADDR);
    m.write_u32(PRICE_JTABLE_ENTRY, PRICE_GETTER_ADDR);
    m.write_u32(ICON_TABLE_ENTRY, CB_ICON_ID);
    m.write_u32(ICON_16_HOOK, ICON_16_JUMP);
    m.write_u32(ICON_16_HOOK + 4, 0x0000_0000); // nop delay slot
    m.write_u32(ICON_24_HOOK, ICON_24_JUMP);
    m.write_u32(ICON_24_HOOK + 4, 0x0000_0000); // nop delay slot
    m.write_u32(KIND_TO_CLASS_FN, KIND_TO_CLASS_JUMP);
    m.write_u32(KIND_TO_CLASS_FN + 4, 0x0000_0000); // nop delay slot
    m.write_u32(NAME_FN, NAME_JUMP);
    m.write_u32(NAME_FN + 4, 0x0000_0000); // nop delay slot
    true
}

fn build_cb_icon_grid(size: usize) -> Vec<u8> {
    let inner = size - 2;
    let sh = ORIGINAL_CB_GLYPH.len();
    let sw = ORIGINAL_CB_GLYPH[0].len();
    let mut base = vec![0u8; size * size];
    for y in 0..inner {
        let sy = (y * sh / inner).min(sh - 1);
        let row = ORIGINAL_CB_GLYPH[sy].as_bytes();
        for x in 0..inner {
            let sx = (x * sw / inner).min(sw - 1);
            let nib = match row[sx] {
                b'5' => 0xf,
                b'4' => 0xe,
                b'3' => 0xb,
                b'2' => 0x8,
                b'1' => 0x6,
                _ => 0x0,
            };
            base[(y + 1) * size + (x + 1)] = nib;
        }
    }
    let mut out = base.clone();
    for y in 0..size {
        for x in 0..size {
            if base[y * size + x] != 0 {
                continue;
            }
            let touches = [(-1i32, 0), (1, 0), (0, -1), (0, 1)]
                .into_iter()
                .any(|(dy, dx)| {
                    let ny = y as i32 + dy;
                    let nx = x as i32 + dx;
                    ny >= 0
                        && ny < size as i32
                        && nx >= 0
                        && nx < size as i32
                        && base[ny as usize * size + nx as usize] != 0
                });
            if touches {
                out[y * size + x] = 0x2; // crisp black outline
            }
        }
    }
    out
}

fn swizzled_clut4_offset(width: u32, x: u32, y: u32) -> u32 {
    let bpr = (width / 2) / 16;
    ((y / 8) * bpr + (x / 32)) * 128 + (y % 8) * 16 + ((x / 2) % 16)
}

fn match_icon_tmh(m: &PspMemory, addr: u32) -> Option<(u32, u32)> {
    if m.read_slice(addr, 8)? != b".TMH0.14" || m.read_u32(addr + 8) != ICON_TMH_COUNT {
        return None;
    }
    let mut cur = addr + 0x10;
    let mut sub0 = None;
    let mut sub4 = None;
    for i in 0..ICON_TMH_COUNT {
        let sz = m.read_u32(cur);
        if sz < 0x30 || cur.checked_add(sz)? > 0x0c00_0000 {
            return None;
        }
        let fmt = m.read_u32(cur + 0x18);
        let w = m.read_u16(cur + 0x1c);
        let h = m.read_u16(cur + 0x1e);
        if i == 0 && sz == ICON_24_SUB_SIZE && fmt == 4 && w == 256 && h == 256 {
            sub0 = Some(cur + 0x20);
        }
        if i == 4 && sz == ICON_16_SUB_SIZE && fmt == 4 && w == 160 && h == 160 {
            sub4 = Some(cur + 0x20);
        }
        cur += sz;
    }
    Some((sub0?, sub4?))
}

fn stamp_clut4_cell(
    m: &mut PspMemory,
    pix_base: u32,
    tex_width: u32,
    u: u32,
    v: u32,
    size: usize,
    pixels: &[u8],
) -> bool {
    let mut any_nonzero = false;
    let mut matches_existing = true;
    for y in 0..size as u32 {
        for x in 0..size as u32 {
            let addr = pix_base + swizzled_clut4_offset(tex_width, u + x, v + y);
            let b = m.read_u8(addr);
            let cur = if (u + x) & 1 != 0 { b >> 4 } else { b & 0xf };
            if cur != 0 {
                any_nonzero = true;
            }
            if cur != pixels[y as usize * size + x as usize] {
                matches_existing = false;
            }
        }
    }
    if any_nonzero && !matches_existing {
        return false; // never overwrite populated game icons
    }
    for y in 0..size as u32 {
        for x in 0..size as u32 {
            let val = pixels[y as usize * size + x as usize] & 0xf;
            let addr = pix_base + swizzled_clut4_offset(tex_width, u + x, v + y);
            let b = m.read_u8(addr);
            let updated = if (u + x) & 1 != 0 {
                (b & 0x0f) | (val << 4)
            } else {
                (b & 0xf0) | val
            };
            m.write_u8(addr, updated);
        }
    }
    true
}

/// Stamps our original pixel Charge Blade icon into the unused cells of MHP3rd's
/// `.TMH0.14` UI icon atlas bundle (both 24x24 and 16x16 CLUT4 swizzled sheets).
/// Returns `true` when the atlas is present and both cells are stamped.
pub fn stamp_icon_atlas(m: &mut PspMemory) -> bool {
    let found = match_icon_tmh(m, ICON_TMH_HINT).or_else(|| {
        let mut addr = 0x0900_0000u32;
        while addr < 0x0b00_0000 {
            if m.read_u32(addr) == u32::from_le_bytes(*b".TMH") {
                if let Some(pair) = match_icon_tmh(m, addr) {
                    return Some(pair);
                }
            }
            addr += 16;
        }
        None
    });
    let Some((pix24, pix16)) = found else {
        return false;
    };
    let g24 = build_cb_icon_grid(24);
    let g16 = build_cb_icon_grid(16);
    let ok24 = stamp_clut4_cell(
        m,
        pix24,
        256,
        CB_UV_24[0] as u32,
        CB_UV_24[1] as u32,
        24,
        &g24,
    );
    let ok16 = stamp_clut4_cell(
        m,
        pix16,
        160,
        CB_UV_16[0] as u32,
        CB_UV_16[1] as u32,
        16,
        &g16,
    );
    ok24 && ok16
}

fn active_character(m: &PspMemory) -> Option<u32> {
    let in_lobby = m.read_slice(0x0a05_e620, 15) == Some(b"lobby_task.ovl\0");
    let in_game = m.read_slice(0x0a05_e620, 14) == Some(b"game_task.ovl\0");
    if !in_lobby && !in_game {
        return None;
    }
    let ch = m.read_u32(CHARACTER_PTR);
    if ch & 3 != 0
        || !(0x0880_0000..=0x0c00_0000 - (EQUIP_BOX_OFFSET + EQUIP_BOX_SLOTS * EQUIP_BOX_STRIDE))
            .contains(&ch)
    {
        return None;
    }
    Some(ch)
}

/// Safely adds `Proto Impact CB` (`kind = 10, id = 1`) and `Proto Element CB`
/// (`kind = 10, id = 2`) into the first completely empty Equipment Box slots.
/// Never overwrites existing gear and is idempotent (skips already-owned entries).
pub fn grant_proto_charge_blades(m: &mut PspMemory) -> Result<usize, &'static str> {
    let ch = active_character(m).ok_or("Load a hunter into Village or a quest first.")?;
    if !install_kind10(m) {
        return Err("Charge Blade requires NPJB40001.");
    }
    let box_base = ch + EQUIP_BOX_OFFSET;
    let mut added = 0usize;
    for target in [PROTO_IMPACT_RECORD, PROTO_ELEMENT_RECORD] {
        let already_owned =
            (0..EQUIP_BOX_SLOTS).any(|s| m.read_u32(box_base + s * EQUIP_BOX_STRIDE) == target);
        if already_owned {
            continue;
        }
        let Some(empty) = (0..EQUIP_BOX_SLOTS).find(|&s| {
            let slot = box_base + s * EQUIP_BOX_STRIDE;
            m.read_u32(slot) == 0 && m.read_u32(slot + 4) == 0 && m.read_u32(slot + 8) == 0
        }) else {
            return Err("Equipment Box is full.");
        };
        let slot = box_base + empty * EQUIP_BOX_STRIDE;
        m.write_u32(slot, target);
        m.write_u32(slot + 4, 0);
        m.write_u32(slot + 8, 0);
        added += 1;
    }
    Ok(added)
}

/// Ensures both prototype Charge Blades are in the Equipment Box, then equips
/// `id = 1` (Proto Impact CB) or `id = 2` (Proto Element CB).
pub fn equip_proto_charge_blade(m: &mut PspMemory, id: u16) -> Result<(), &'static str> {
    let record = match id {
        1 => PROTO_IMPACT_RECORD,
        2 => PROTO_ELEMENT_RECORD,
        _ => return Err("Unknown Charge Blade ID."),
    };
    grant_proto_charge_blades(m)?;
    let ch = active_character(m).ok_or("Load a hunter into Village or a quest first.")?;
    m.write_u32(ch + EQUIP_WEAPON_OFFSET, record);
    m.write_u32(ch + EQUIP_WEAPON_OFFSET + 4, 0);
    m.write_u32(ch + EQUIP_WEAPON_OFFSET + 8, 0);
    Ok(())
}

pub const MAX_PHIALS: u8 = 5;
pub const MAX_SHIELD_SECS: f32 = 300.0;
pub const SHIELD_SECS_PER_PHIAL: f32 = 30.0;
pub const RED_SHIELD_AXE_MULTIPLIER: f32 = 1.20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Sword,
    Axe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhialType {
    Impact,
    Element,
}

impl PhialType {
    pub fn from_entry_id(id: u16) -> Self {
        if id == 2 {
            Self::Element
        } else {
            Self::Impact
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnergyLevel {
    None,
    Yellow,
    Red,
    Overheat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Idle,
    // Sheathed draws
    DrawSword,
    DrawAxe,
    // Sword mode
    WeakSlash,
    ReturnStroke,
    SpinningSlash,
    AdvancingSlash,
    ChargedDoubleSlash,
    ShieldThrust,
    ChargePhials,
    Guard,
    MorphToAxe,
    // Axe mode
    RisingSlash,
    OverheadSlash,
    ElementDischarge1,
    ElementDischarge2,
    AmpedElementDischarge,
    SuperAmpedElementDischarge,
    ElementalRoundslash,
    MorphToSword,
    // Common
    Evade,
}

#[derive(Clone, Copy, Debug)]
struct MoveSpec {
    duration: f32,
    hit_at: f32,
    cancel_start: f32,
    guard_point: Option<(f32, f32)>,
    motion_value: u16,
    energy_gain: u8,
    phial_bursts: u8,
    uses_axe_bonus: bool,
    bounce_if_overheated: bool,
}

fn spec(m: Move) -> MoveSpec {
    match m {
        Move::Idle => MoveSpec {
            duration: 0.0,
            hit_at: 99.0,
            cancel_start: 0.0,
            guard_point: None,
            motion_value: 0,
            energy_gain: 0,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: false,
        },
        // Sword mode (MH4U values)
        Move::DrawSword | Move::WeakSlash => MoveSpec {
            duration: 0.62,
            hit_at: 0.22,
            cancel_start: 0.38,
            guard_point: None,
            motion_value: 14,
            energy_gain: 8,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: true,
        },
        Move::ReturnStroke => MoveSpec {
            duration: 0.68,
            hit_at: 0.26,
            cancel_start: 0.44,
            guard_point: None,
            motion_value: 17,
            energy_gain: 10,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: true,
        },
        Move::SpinningSlash => MoveSpec {
            duration: 0.90,
            hit_at: 0.32,
            cancel_start: 0.56,
            guard_point: Some((0.50, 0.78)),
            motion_value: 30,
            energy_gain: 14,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: true,
        },
        Move::AdvancingSlash => MoveSpec {
            duration: 0.85,
            hit_at: 0.30,
            cancel_start: 0.50,
            guard_point: None,
            motion_value: 22,
            energy_gain: 12,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: true,
        },
        Move::ChargedDoubleSlash => MoveSpec {
            duration: 1.10,
            hit_at: 0.48,
            cancel_start: 0.74,
            guard_point: None,
            motion_value: 30, // Follow-through at 0.68 s adds 20 MV and 18 energy.
            energy_gain: 20,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: true,
        },
        Move::ShieldThrust => MoveSpec {
            duration: 0.72,
            hit_at: 0.24,
            cancel_start: 0.40,
            guard_point: None,
            motion_value: 20, // 8 + 12 combined
            energy_gain: 8,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: false,
        },
        Move::ChargePhials => MoveSpec {
            duration: 0.80,
            hit_at: 0.38,
            cancel_start: 0.62,
            guard_point: None,
            motion_value: 0,
            energy_gain: 0,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: false,
        },
        Move::Guard => MoveSpec {
            duration: 0.30,
            hit_at: 99.0,
            cancel_start: 0.0,
            guard_point: None,
            motion_value: 0,
            energy_gain: 0,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: false,
        },
        Move::DrawAxe | Move::MorphToAxe => MoveSpec {
            duration: 0.96,
            hit_at: 0.42,
            cancel_start: 0.64,
            guard_point: Some((0.06, 0.28)),
            motion_value: 47,
            energy_gain: 0,
            phial_bursts: 0,
            uses_axe_bonus: true,
            bounce_if_overheated: false,
        },
        // Axe mode (MH4U values)
        Move::RisingSlash => MoveSpec {
            duration: 0.86,
            hit_at: 0.34,
            cancel_start: 0.56,
            guard_point: None,
            motion_value: 33,
            energy_gain: 0,
            phial_bursts: 0,
            uses_axe_bonus: true,
            bounce_if_overheated: false,
        },
        Move::OverheadSlash => MoveSpec {
            duration: 0.96,
            hit_at: 0.38,
            cancel_start: 0.62,
            guard_point: None,
            motion_value: 40,
            energy_gain: 0,
            phial_bursts: 0,
            uses_axe_bonus: true,
            bounce_if_overheated: false,
        },
        Move::ElementDischarge1 => MoveSpec {
            duration: 0.88,
            hit_at: 0.34,
            cancel_start: 0.56,
            guard_point: None,
            motion_value: 26,
            energy_gain: 0,
            phial_bursts: 1,
            uses_axe_bonus: true,
            bounce_if_overheated: false,
        },
        Move::ElementDischarge2 => MoveSpec {
            duration: 1.12,
            hit_at: 0.44,
            cancel_start: 0.78,
            guard_point: None,
            motion_value: 18, // The reverse swing adds 40.
            energy_gain: 0,
            phial_bursts: 2,
            uses_axe_bonus: true,
            bounce_if_overheated: false,
        },
        Move::AmpedElementDischarge => MoveSpec {
            duration: 1.85,
            hit_at: 0.90,
            cancel_start: 1.40,
            guard_point: None,
            motion_value: 90,
            energy_gain: 0,
            phial_bursts: 3,
            uses_axe_bonus: true,
            bounce_if_overheated: false,
        },
        Move::SuperAmpedElementDischarge => MoveSpec {
            duration: 2.25,
            hit_at: 1.10,
            cancel_start: 1.75,
            guard_point: None,
            motion_value: 190, // 25 + 90 + 75 MH4U SAED physical total
            energy_gain: 0,
            phial_bursts: 5, // scaled to loaded phials on execution
            uses_axe_bonus: true,
            bounce_if_overheated: false,
        },
        Move::ElementalRoundslash => MoveSpec {
            duration: 0.92,
            hit_at: 0.36,
            cancel_start: 0.64,
            guard_point: Some((0.40, 0.72)),
            motion_value: 30,
            energy_gain: 0,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: false,
        },
        Move::MorphToSword => MoveSpec {
            duration: 0.88,
            hit_at: 0.34,
            cancel_start: 0.58,
            guard_point: Some((0.36, 0.66)),
            motion_value: 30,
            energy_gain: 0,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: false,
        },
        Move::Evade => MoveSpec {
            duration: 0.60,
            hit_at: 99.0,
            cancel_start: 0.48,
            guard_point: None,
            motion_value: 0,
            energy_gain: 0,
            phial_bursts: 0,
            uses_axe_bonus: false,
            bounce_if_overheated: false,
        },
    }
}

/// Edge + held button inputs mapped to PSP masks (`T=0x1000`, `O=0x2000`, `X=0x4000`, `R=0x200`).
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Input {
    pub triangle: bool,
    pub circle: bool,
    pub cross: bool,
    pub r_held: bool,
    pub back_held: bool,
    pub charge_o_held: bool,
}

impl Input {
    pub fn from_buttons(pressed_edges: u32, held: u32, moving_back: bool) -> Self {
        Self {
            triangle: pressed_edges & 0x1000 != 0,
            circle: pressed_edges & 0x2000 != 0,
            cross: pressed_edges & 0x4000 != 0,
            r_held: held & 0x0200 != 0,
            back_held: moving_back,
            charge_o_held: held & 0x2000 != 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitEvent {
    pub current_move: Move,
    pub effective_motion_value: u16,
    pub phial_type: PhialType,
    pub phial_bursts: u8,
    pub ko_value: u16,
    pub element_multiplier: f32,
    pub bounced_overheat: bool,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct StepEvents {
    pub hit: Option<HitEvent>,
    pub phials_loaded: u8,
    pub shield_charged_secs: f32,
    pub morphed_to: Option<Mode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuardOutcome {
    pub blocked: bool,
    pub guard_point: bool,
    pub guard_tier: u8, // 1 = Sword shield, 2 = Red Shield / Lance tier
    pub phial_retaliation: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChargeBlade {
    pub mode: Mode,
    pub phial_type: PhialType,
    pub phial_energy: u8,
    pub phials: u8,
    pub shield_timer: f32,
    pub current_move: Move,
    move_time: f32,
    hit_emitted: bool,
    drawn: bool,
    saed_canceled_to_aed: bool,
    last_sword_attack: bool,
    buffered: Option<Input>,
    second_cut: bool,
    powered_followup: bool,
}

impl Default for ChargeBlade {
    fn default() -> Self {
        Self::new(PhialType::Impact)
    }
}

impl ChargeBlade {
    pub fn new(phial_type: PhialType) -> Self {
        Self {
            mode: Mode::Sword,
            phial_type,
            phial_energy: 0,
            phials: 0,
            shield_timer: 0.0,
            current_move: Move::Idle,
            move_time: 0.0,
            hit_emitted: false,
            drawn: false,
            saed_canceled_to_aed: false,
            last_sword_attack: false,
            buffered: None,
            second_cut: false,
            powered_followup: false,
        }
    }

    pub fn drawn(&self) -> bool {
        self.drawn
    }

    pub fn set_drawn(&mut self, drawn: bool) {
        if self.drawn != drawn {
            self.drawn = drawn;
            if !drawn {
                self.mode = Mode::Sword;
                self.current_move = Move::Idle;
                self.move_time = 0.0;
                self.hit_emitted = false;
                self.last_sword_attack = false;
                self.buffered = None;
            }
        }
    }

    pub fn energy_level(&self) -> EnergyLevel {
        match self.phial_energy {
            0..=24 => EnergyLevel::None,
            25..=49 => EnergyLevel::Yellow,
            50..=99 => EnergyLevel::Red,
            _ => EnergyLevel::Overheat,
        }
    }

    pub fn shield_charged(&self) -> bool {
        self.shield_timer > 0.0
    }

    pub fn is_guard_point_active(&self) -> bool {
        match spec(self.current_move).guard_point {
            Some((start, end)) => (start..=end).contains(&self.move_time),
            None => false,
        }
    }

    pub fn is_guarding(&self) -> bool {
        self.current_move == Move::Guard || self.is_guard_point_active()
    }

    pub fn try_guard_hit(&mut self) -> GuardOutcome {
        let gp = self.is_guard_point_active();
        if !self.is_guarding() {
            return GuardOutcome {
                blocked: false,
                guard_point: false,
                guard_tier: 0,
                phial_retaliation: false,
            };
        }
        let tier = if self.shield_charged() || gp { 2 } else { 1 };
        let phial_retaliation = gp && self.shield_charged();
        GuardOutcome {
            blocked: true,
            guard_point: gp,
            guard_tier: tier,
            phial_retaliation,
        }
    }

    fn start(&mut self, m: Move, events: &mut StepEvents) {
        let prev_mode = self.mode;
        self.buffered = None;
        self.second_cut = false;
        self.powered_followup = false;
        self.current_move = m;
        self.move_time = 0.0;
        self.hit_emitted = false;
        self.saed_canceled_to_aed = false;
        self.last_sword_attack = matches!(
            m,
            Move::DrawSword
                | Move::WeakSlash
                | Move::ReturnStroke
                | Move::SpinningSlash
                | Move::AdvancingSlash
                | Move::ChargedDoubleSlash
        );
        match m {
            Move::DrawSword | Move::ElementalRoundslash | Move::MorphToSword => {
                self.mode = Mode::Sword;
            }
            Move::DrawAxe
            | Move::MorphToAxe
            | Move::RisingSlash
            | Move::OverheadSlash
            | Move::ElementDischarge1
            | Move::ElementDischarge2
            | Move::AmpedElementDischarge
            | Move::SuperAmpedElementDischarge => {
                self.mode = Mode::Axe;
            }
            _ => {}
        }
        if self.mode != prev_mode {
            events.morphed_to = Some(self.mode);
        }
        if matches!(m, Move::DrawSword | Move::DrawAxe) {
            self.drawn = true;
        }
    }

    pub fn advance(&mut self, input: Input, dt: f32) -> StepEvents {
        let mut events = StepEvents::default();
        if dt > 0.0 && self.shield_timer > 0.0 {
            self.shield_timer = (self.shield_timer - dt).max(0.0);
        }

        // Keep one deliberate input in the final 150 ms of recovery. Holding
        // guard alone must never overwrite a queued attack or evade.
        let mut input = input;
        let elapsed = self.move_time + dt.max(0.0);
        let cancel = spec(self.current_move).cancel_start;
        if self.current_move != Move::Idle && elapsed + 0.15 >= cancel {
            if input.triangle || input.circle || input.cross {
                self.buffered = Some(input);
            }
            if elapsed >= cancel {
                if let Some(queued) = self.buffered.take() {
                    input = queued;
                }
            }
        }
        // A quick Circle release gives the short stroke. Holding through the
        // wind-up commits both cuts, even if Circle is released mid-swing.
        if self.current_move == Move::ChargedDoubleSlash
            && self.move_time < 0.28
            && !input.charge_o_held
        {
            self.current_move = Move::ReturnStroke;
            self.move_time = self.move_time.min(0.20);
        }
        if self.current_move == Move::Guard && !input.r_held && !(input.triangle && input.circle) {
            self.current_move = Move::Idle;
            self.move_time = 0.0;
        }

        // MH4U signature cancels during AED / SAED wind-up:
        //  1) R during AED or SAED -> Elemental Roundslash (Red Shield charge + GP + Sword morph)
        //  2) Back + T during SAED -> down-cancel into AED (preserves Red Shield!)
        if matches!(
            self.current_move,
            Move::AmpedElementDischarge | Move::SuperAmpedElementDischarge
        ) && !self.hit_emitted
            && self.move_time >= 0.25
        {
            if input.r_held {
                let loaded = self.phials;
                if loaded > 0 {
                    let added = loaded as f32 * SHIELD_SECS_PER_PHIAL;
                    self.shield_timer = (self.shield_timer + added).min(MAX_SHIELD_SECS);
                    self.phials = 0;
                    events.shield_charged_secs = added;
                }
                self.start(Move::ElementalRoundslash, &mut events);
                return events;
            }
            if self.current_move == Move::SuperAmpedElementDischarge
                && input.back_held
                && input.triangle
            {
                self.current_move = Move::AmpedElementDischarge;
                self.saed_canceled_to_aed = true;
            }
        }

        if self.current_move != Move::Idle {
            self.move_time += dt.max(0.0);
            let s = spec(self.current_move);

            // Emit Charge Phials conversion at the load frame.
            if self.current_move == Move::ChargePhials
                && !self.hit_emitted
                && self.move_time >= s.hit_at
            {
                self.hit_emitted = true;
                let load = match self.energy_level() {
                    EnergyLevel::None => 0,
                    EnergyLevel::Yellow => 3,
                    EnergyLevel::Red | EnergyLevel::Overheat => MAX_PHIALS,
                };
                if load > 0 {
                    let before = self.phials;
                    self.phials = (self.phials + load).min(MAX_PHIALS);
                    self.phial_energy = 0;
                    events.phials_loaded = self.phials - before;
                }
            } else if self.current_move == Move::ElementDischarge2
                && self.hit_emitted
                && !self.second_cut
                && self.move_time >= 0.68
            {
                self.second_cut = true;
                let bursts = u8::from(self.powered_followup);
                events.hit = Some(HitEvent {
                    current_move: self.current_move,
                    effective_motion_value: if self.shield_charged() { 48 } else { 40 },
                    phial_type: self.phial_type,
                    phial_bursts: bursts,
                    ko_value: if self.phial_type == PhialType::Impact {
                        30 * bursts as u16
                    } else {
                        0
                    },
                    element_multiplier: if self.phial_type == PhialType::Element && bursts > 0 {
                        1.55
                    } else {
                        1.
                    },
                    bounced_overheat: false,
                });
            } else if self.current_move == Move::ChargedDoubleSlash
                && self.hit_emitted
                && !self.second_cut
                && self.move_time >= 0.68
            {
                self.second_cut = true;
                let bounced = self.energy_level() == EnergyLevel::Overheat;
                self.phial_energy = self.phial_energy.saturating_add(18).min(100);
                events.hit = Some(HitEvent {
                    current_move: self.current_move,
                    effective_motion_value: 20,
                    phial_type: self.phial_type,
                    phial_bursts: 0,
                    ko_value: 0,
                    element_multiplier: 1.0,
                    bounced_overheat: bounced,
                });
            } else if !self.hit_emitted && self.move_time >= s.hit_at && s.motion_value > 0 {
                self.hit_emitted = true;
                let bounced =
                    s.bounce_if_overheated && self.energy_level() == EnergyLevel::Overheat;
                let mut mv = s.motion_value;
                if s.uses_axe_bonus && self.shield_charged() {
                    mv = (mv as f32 * RED_SHIELD_AXE_MULTIPLIER).round() as u16;
                }
                let bursts = match self.current_move {
                    Move::SuperAmpedElementDischarge => {
                        let spent = self.phials;
                        self.phials = 0;
                        self.shield_timer = 0.0;
                        spent
                    }
                    Move::AmpedElementDischarge => {
                        if self.phials > 0 {
                            self.phials -= 1;
                            3
                        } else {
                            0
                        }
                    }
                    Move::ElementDischarge1 | Move::ElementDischarge2 => {
                        if self.phials > 0 {
                            self.phials -= 1;
                            self.powered_followup = s.phial_bursts == 2;
                            1
                        } else {
                            0
                        }
                    }
                    _ => 0,
                };
                if s.energy_gain > 0 {
                    self.phial_energy = self.phial_energy.saturating_add(s.energy_gain).min(100);
                }
                let (ko_value, element_multiplier) = match self.phial_type {
                    PhialType::Impact => (bursts as u16 * 30, 1.0),
                    PhialType::Element => (
                        0,
                        if bursts > 0 {
                            1.35 + bursts as f32 * 0.2
                        } else {
                            1.0
                        },
                    ),
                };
                events.hit = Some(HitEvent {
                    current_move: self.current_move,
                    effective_motion_value: mv,
                    phial_type: self.phial_type,
                    phial_bursts: bursts,
                    ko_value,
                    element_multiplier,
                    bounced_overheat: bounced,
                });
            }

            if matches!(
                self.current_move,
                Move::AmpedElementDischarge | Move::SuperAmpedElementDischarge
            ) && self.move_time >= s.cancel_start
                && self.mode == Mode::Axe
            {
                self.mode = Mode::Sword;
                events.morphed_to = Some(Mode::Sword);
            }
            // Allow canceling into the next move once the cancel window opens.
            if self.move_time >= s.cancel_start {
                if let Some(next) = self.pick_next_move(input) {
                    self.start(next, &mut events);
                    return events;
                }
            }
            if self.move_time >= s.duration {
                self.current_move = Move::Idle;
                self.last_sword_attack = false;
                self.move_time = 0.0;
                self.hit_emitted = false;
                if self.mode == Mode::Sword && input.r_held && self.drawn {
                    self.start(Move::Guard, &mut events);
                }
            }
            return events;
        }

        if let Some(next) = self.pick_next_move(input) {
            self.start(next, &mut events);
        }
        events
    }

    fn pick_next_move(&self, input: Input) -> Option<Move> {
        if input.cross {
            return Some(Move::Evade);
        }
        if !self.drawn {
            if input.r_held && input.triangle {
                return Some(Move::DrawAxe);
            }
            if input.triangle {
                return Some(Move::DrawSword);
            }
            return None;
        }
        match self.mode {
            Mode::Sword => {
                if self.current_move == Move::ChargePhials && input.circle && !input.r_held {
                    return Some(Move::ElementDischarge1);
                }
                if self.current_move == Move::Guard && input.triangle && input.circle {
                    return Some(if self.shield_charged() && self.phials > 0 {
                        Move::SuperAmpedElementDischarge
                    } else {
                        Move::AmpedElementDischarge
                    });
                }
                if input.r_held && input.circle {
                    return Some(Move::ChargePhials);
                }
                if input.r_held && input.triangle {
                    return Some(Move::MorphToAxe);
                }
                // Shield Thrust chains directly into AED / SAED on T + O.
                if self.current_move == Move::ShieldThrust && input.triangle && input.circle {
                    return Some(if self.shield_charged() && self.phials > 0 {
                        Move::SuperAmpedElementDischarge
                    } else {
                        Move::AmpedElementDischarge
                    });
                }
                if input.triangle && input.circle {
                    return Some(if self.last_sword_attack {
                        Move::ShieldThrust
                    } else {
                        Move::AdvancingSlash
                    });
                }
                if input.circle && input.charge_o_held {
                    return Some(Move::ChargedDoubleSlash);
                }
                if input.triangle {
                    return Some(match self.current_move {
                        Move::WeakSlash | Move::DrawSword | Move::AdvancingSlash => {
                            Move::ReturnStroke
                        }
                        Move::ReturnStroke | Move::ChargedDoubleSlash | Move::ShieldThrust => {
                            Move::SpinningSlash
                        }
                        _ => Move::WeakSlash,
                    });
                }
                if input.r_held && self.current_move == Move::Idle {
                    return Some(Move::Guard);
                }
                None
            }
            Mode::Axe => {
                if input.r_held {
                    return Some(Move::MorphToSword);
                }
                if input.triangle && input.circle {
                    return Some(if self.shield_charged() && self.phials > 0 {
                        Move::SuperAmpedElementDischarge
                    } else {
                        Move::AmpedElementDischarge
                    });
                }
                if input.circle {
                    return Some(match self.current_move {
                        Move::ElementDischarge1 => Move::ElementDischarge2,
                        Move::ElementDischarge2 => {
                            if self.shield_charged() && self.phials > 0 {
                                Move::SuperAmpedElementDischarge
                            } else {
                                Move::AmpedElementDischarge
                            }
                        }
                        _ => Move::ElementDischarge1,
                    });
                }
                if input.triangle {
                    return Some(match self.current_move {
                        Move::RisingSlash => Move::OverheadSlash,
                        _ => Move::RisingSlash,
                    });
                }
                None
            }
        }
    }
}

// The guest owns movement and the equipment transition. Once drawn,
// route attacks exclusively through the local Charge Blade move timeline.
fn controls_drawn_cb(m: &PspMemory) -> bool {
    let record = m.read_u32(0x09f4_fce4);
    if record as u8 == 0
        || (record >> 8) as u8 != WEAPON_KIND
        || record >> 16 == 0
        || m.read_slice(0x0a05_e620, 14) != Some(b"game_task.ovl\0")
        || !crate::mouse_camera::gameplay(m)
        || !crate::weapon::hunter(m).is_some_and(|a| m.read_u32(a + 0x27c) & 8 != 0)
    {
        return false;
    }
    true
}

// Approximate a swept strike against the large monster's body in hunter-local
// coordinates. No delayed credit for unrelated damage by companions or traps.
fn strike(m: &mut PspMemory, actor: u32, action: Move, damage: u16) -> bool {
    let position = |m: &PspMemory, base: u32| {
        [0x80, 0x84, 0x88].map(|off| f32::from_bits(m.read_u32(base + off)))
    };
    let [x, y, z] = position(m, actor);
    let (sin, cos) = (m.read_u16(actor + 0x74) as f32 * (std::f32::consts::TAU / 65536.)).sin_cos();
    let (reach, width) = match action {
        Move::SuperAmpedElementDischarge => (460., 95.),
        Move::AmpedElementDischarge | Move::OverheadSlash | Move::RisingSlash => (260., 85.),
        Move::ElementDischarge1 | Move::ElementDischarge2 | Move::MorphToAxe => (225., 185.),
        Move::SpinningSlash | Move::ElementalRoundslash | Move::MorphToSword => (155., 155.),
        Move::ShieldThrust | Move::Guard => (105., 65.),
        Move::AdvancingSlash => (195., 75.),
        _ => (145., 85.),
    };
    let mut seen = [0u32; 20];
    let mut connected = false;
    for slot in 0..20 {
        let target = m.read_u32(0x0a1b_0ae0 + slot * 4);
        if !(0x0880_0000..=0x0bff_fd74).contains(&target)
            || target & 3 != 0
            || target == actor
            || seen.contains(&target)
            || m.read_u32(target + 4) & 4 != 0
            || !matches!(m.read_u8(target + 0x62), 1..=9 | 12 | 14..=16 | 18..=20 | 23..=25 | 32 | 40..=47 | 51..=62)
        {
            continue;
        }
        seen[slot as usize] = target;
        let hp = m.read_u16(target + 0x246);
        let max = m.read_u16(target + 0x288);
        if hp == 0 || hp > max || max > i16::MAX as u16 {
            continue;
        }
        let [tx, ty, tz] = position(m, target);
        let forward = (tx - x) * sin + (tz - z) * cos;
        let side = (tx - x) * cos - (tz - z) * sin;
        let end = forward.clamp(0., reach);
        if forward >= -35.
            && (ty - y).abs() <= 170.
            && (forward - end).powi(2) + side * side <= (width + 75.) * (width + 75.)
        {
            m.write_u16(target + 0x246, hp.saturating_sub(damage));
            connected = true;
        }
    }
    connected
}

impl Default for PhialType {
    fn default() -> Self {
        Self::Impact
    }
}

/// Renderable snapshot of the live Charge Blade state and hunter world transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualSnapshot {
    pub phial_type: PhialType,
    pub mode: Mode,
    pub current_move: Move,
    pub move_progress: f32,
    pub drawn: bool,
    pub phial_energy: u8,
    pub phials: u8,
    pub shield_timer: f32,
    pub guard_point: bool,
    pub burst_pulse: f32,
    pub burst_count: u8,
    pub hunter_pos: [f32; 3],
    pub walking: bool,
    pub stance_phase: f32,
    pub hunter_yaw: Option<f32>,
}

/// Live `game_task.ovl` runtime adapter bridging PSP inputs & quest memory
/// into the deterministic MH4U `ChargeBlade` state machine.
#[derive(Clone, Debug, Default)]
pub struct Runtime {
    pub cb: ChargeBlade,
    prev_buttons: u32,
    last_actor: u32,
    last_weapon_id: u16,
    previous_pos: Option<[f32; 2]>,
    walking: bool,
    stance_phase: f32,
    last_hunter_hp: Option<u16>,
    burst_pulse: f32,
    burst_count: u8,
}

impl Runtime {
    pub fn guest_input(&self, m: &PspMemory, buttons: u32, lx: u8, ly: u8) -> (u32, u8, u8) {
        if !controls_drawn_cb(m) {
            return (buttons, lx, ly);
        }
        let swinging = !matches!(self.cb.current_move, Move::Idle | Move::Evade | Move::Guard);
        let guard = !swinging && self.cb.mode == Mode::Sword && buttons & 0x3000 == 0;
        let guest = buttons & !0x3000 & if guard { u32::MAX } else { !0x200 };
        if swinging && buttons & 0x4000 == 0 {
            (guest, 128, 128)
        } else {
            (guest, lx, ly)
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn weapon_state(&self) -> crate::weapon::WeaponState {
        crate::weapon::WeaponState::ChargeBlade {
            axe: self.cb.mode == Mode::Axe,
            phials: self.cb.phials,
            energy: self.cb.phial_energy,
            shield_secs: self.cb.shield_timer.ceil() as u16,
            guard_point: self.cb.is_guard_point_active(),
        }
    }

    pub fn visual_snapshot(&self, m: &PspMemory) -> Option<VisualSnapshot> {
        if self.last_actor == 0 || crate::weapon::hunter(m) != Some(self.last_actor) {
            return None;
        }
        let pos = [0x80u32, 0x84, 0x88].map(|o| f32::from_bits(m.read_u32(self.last_actor + o)));
        if !pos.iter().all(|v| v.is_finite() && v.abs() < 1_000_000.0) {
            return None;
        }
        let dur = spec(self.cb.current_move).duration;
        let move_progress = if dur > 0.0 {
            (self.cb.move_time / dur).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some(VisualSnapshot {
            phial_type: self.cb.phial_type,
            mode: self.cb.mode,
            current_move: self.cb.current_move,
            move_progress,
            drawn: self.cb.drawn(),
            phial_energy: self.cb.phial_energy,
            phials: self.cb.phials,
            shield_timer: self.cb.shield_timer,
            guard_point: self.cb.is_guard_point_active(),
            burst_pulse: self.burst_pulse,
            burst_count: self.burst_count,
            hunter_pos: pos,
            walking: self.walking,
            stance_phase: self.stance_phase,
            // NPJB40001 actor rotation is one full turn per 65536 units.
            // Read orientation even when standing still, strafing or rolling.
            hunter_yaw: Some(
                m.read_u16(self.last_actor + 0x74) as f32 * (std::f32::consts::TAU / 65536.),
            ),
        })
    }

    /// Advances the Charge Blade runtime once per emulator frame during active gameplay.
    /// Returns the live `WeaponState::ChargeBlade` snapshot when `kind = 10` is equipped.
    pub fn frame(
        &mut self,
        m: &mut PspMemory,
        buttons: u32,
        ly: u8,
        dt: f32,
    ) -> Option<crate::weapon::WeaponState> {
        let in_game = m.read_slice(0x0a05_e620, 14) == Some(b"game_task.ovl\0");
        let in_lobby = m.read_slice(0x0a05_e620, 15) == Some(b"lobby_task.ovl\0");
        if !in_game && !in_lobby {
            if self.last_actor != 0 {
                self.reset();
            }
            return None;
        }
        let record = m.read_u32(0x09f4_fce4);
        let kind = (record >> 8) as u8;
        let id = (record >> 16) as u16;
        if record & 0xff == 0 || id == 0 || kind != WEAPON_KIND {
            if self.last_actor != 0 {
                self.reset();
            }
            return None;
        }
        let Some(actor) = crate::weapon::hunter(m) else {
            return None;
        };
        if self.last_actor != actor || self.last_weapon_id != id {
            self.cb = ChargeBlade::new(PhialType::from_entry_id(id));
            self.last_actor = actor;
            self.last_weapon_id = id;
            self.prev_buttons = buttons;
            self.previous_pos = None;
            self.last_hunter_hp = Some(m.read_u16(actor + 0x246));
            self.burst_pulse = 0.0;
            self.burst_count = 0;
        }

        // Freeze the current stance while a quest menu owns the controls.
        if in_game && !crate::mouse_camera::gameplay(m) {
            self.prev_buttons = buttons;
            self.cb.buffered = None;
            self.last_hunter_hp = Some(m.read_u16(actor + 0x246));
            self.previous_pos = None;
            return None;
        }
        // In Village / House / Gathering Hall,
        // keep the Charge Blade cleanly sheathed on the back without processing attacks.
        if !in_game {
            self.cb.set_drawn(false);
            self.cb.mode = Mode::Sword;
            self.cb.current_move = Move::Idle;
            self.cb.move_time = 0.0;
            self.burst_pulse = 0.0;
            self.burst_count = 0;
            self.prev_buttons = buttons;
            return None;
        }

        let drawn = m.read_u32(actor + 0x27c) & 8 != 0;
        // The guest sets the drawn flag a few frames after the draw input.
        // Preserve the wind-up until that flag catches up.
        if drawn
            || !matches!(self.cb.current_move, Move::DrawSword | Move::DrawAxe)
            || self.cb.move_time >= 0.30
        {
            self.cb.set_drawn(drawn);
        }

        let dt = dt.clamp(0.0, 0.1);
        self.burst_pulse = (self.burst_pulse - dt * 2.2).max(0.0);
        if self.burst_pulse == 0.0 {
            self.burst_count = 0;
        }
        let pos = [0x80, 0x88].map(|off| f32::from_bits(m.read_u32(actor + off)));
        if let Some(old) = self.previous_pos.replace(pos) {
            let distance = (pos[0] - old[0]).hypot(pos[1] - old[1]);
            if distance.is_finite() && distance < 100. {
                self.walking = distance > 0.05 || (self.walking && ly.abs_diff(128) > 20);
                let step = if self.walking {
                    distance / 155.
                } else {
                    dt / 6.7
                };
                self.stance_phase = (self.stance_phase + step).fract();
            }
        }
        let energy_before = self.cb.phial_energy;
        let pressed_edges = buttons & !self.prev_buttons;
        self.prev_buttons = buttons;
        let moving_back = ly >= 180;
        let events = self
            .cb
            .advance(Input::from_buttons(pressed_edges, buttons, moving_back), dt);

        if events.shield_charged_secs > 0.0 {
            self.burst_pulse = 1.0;
            self.burst_count = self.burst_count.max(3);
        }
        if let Some(hit) = events.hit {
            // Guest draw attacks already have a hit check. Never damage twice.
            if drawn && !matches!(hit.current_move, Move::DrawSword | Move::DrawAxe) {
                let raw = if id == 2 { 200u32 } else { 180 };
                let physical = raw * hit.effective_motion_value as u32 / 100;
                let burst = if hit.phial_type == PhialType::Impact {
                    18
                } else {
                    15
                };
                let damage = if hit.bounced_overheat {
                    physical / 4
                } else {
                    physical
                } + burst * hit.phial_bursts as u32;
                if !strike(m, actor, hit.current_move, damage as u16) {
                    self.cb.phial_energy = energy_before;
                } else if hit.phial_bursts > 0 {
                    self.burst_pulse = 1.;
                    self.burst_count = hit.phial_bursts;
                }
            }
        }

        // Guard Point mitigation & Red Shield retaliation trigger on real incoming damage.
        let hunter_hp = m.read_u16(actor + 0x246);
        if let Some(prev_hp) = self.last_hunter_hp {
            if hunter_hp < prev_hp && hunter_hp > 0 && drawn {
                let outcome = self.cb.try_guard_hit();
                if outcome.blocked && outcome.guard_point {
                    let dmg = prev_hp - hunter_hp;
                    let refund = if outcome.guard_tier >= 2 {
                        (dmg * 3) / 4
                    } else {
                        dmg / 2
                    };
                    m.write_u16(actor + 0x246, hunter_hp.saturating_add(refund));
                    if outcome.phial_retaliation {
                        self.burst_pulse = 1.0;
                        self.burst_count = 1;
                        let damage = if self.cb.phial_type == PhialType::Impact {
                            12
                        } else {
                            10
                        };
                        strike(m, actor, Move::Guard, damage);
                    }
                }
            }
        }
        self.last_hunter_hp = Some(m.read_u16(actor + 0x246));

        Some(self.weapon_state())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::CpuState;

    fn run_to_hit(cb: &mut ChargeBlade, input: Input) -> StepEvents {
        let mut out = StepEvents::default();
        for _ in 0..100 {
            let e = cb.advance(input, 0.05);
            if e.hit.is_some()
                || e.phials_loaded > 0
                || e.shield_charged_secs > 0.0
                || e.morphed_to.is_some()
            {
                if e.hit.is_some() {
                    out.hit = e.hit;
                    return out;
                }
                out.phials_loaded += e.phials_loaded;
                out.shield_charged_secs += e.shield_charged_secs;
                if out.morphed_to.is_none() {
                    out.morphed_to = e.morphed_to;
                }
            }
            if cb.current_move == Move::Idle {
                break;
            }
        }
        out
    }

    #[test]
    fn reverse_swing_spends_only_one_phial() {
        let mut cb = ChargeBlade::default();
        cb.set_drawn(true);
        cb.phials = 1;
        cb.start(Move::ElementDischarge2, &mut StepEvents::default());
        let mut cuts = Vec::new();
        for _ in 0..72 {
            if let Some(hit) = cb.advance(Input::default(), 1. / 60.).hit {
                cuts.push((hit.effective_motion_value, hit.phial_bursts));
            }
        }
        assert_eq!(cuts, [(18, 1), (40, 1)]);
        assert_eq!(cb.phials, 0);
    }

    #[test]
    fn combo_buffer_expires_and_never_repeats() {
        let mut cb = ChargeBlade::default();
        cb.set_drawn(true);
        let t = Input {
            triangle: true,
            ..Input::default()
        };
        cb.advance(t, 0.);
        cb.advance(t, 0.1);
        cb.advance(Input::default(), 0.29);
        assert_eq!(cb.current_move, Move::WeakSlash);
        cb.advance(t, 0.01);
        cb.advance(t, 0.33);
        cb.advance(Input::default(), 0.12);
        assert_eq!(cb.current_move, Move::SpinningSlash);
        cb.advance(Input::default(), 0.91);
        assert_eq!(cb.current_move, Move::Idle);
    }

    #[test]
    fn circle_has_distinct_tap_and_double_cut_at_multiple_rates() {
        for fps in [30, 60, 120] {
            for held in [false, true] {
                let mut cb = ChargeBlade::default();
                cb.set_drawn(true);
                cb.advance(
                    Input {
                        circle: true,
                        charge_o_held: true,
                        ..Default::default()
                    },
                    0.,
                );
                let mut hits = Vec::new();
                for _ in 0..fps * 2 {
                    let step = cb.advance(
                        Input {
                            charge_o_held: held,
                            ..Default::default()
                        },
                        1. / fps as f32,
                    );
                    if let Some(hit) = step.hit {
                        hits.push(hit.effective_motion_value);
                    }
                }
                if held {
                    assert_eq!(hits, [30, 20]);
                    assert_eq!(cb.phial_energy, 38);
                } else {
                    assert_eq!(hits, [spec(Move::ReturnStroke).motion_value]);
                }
            }
        }
    }

    #[test]
    fn builds_energy_overheats_and_loads_phials_mh4u_style() {
        let mut cb = ChargeBlade::new(PhialType::Impact);
        // Draw into Sword mode.
        let draw = run_to_hit(
            &mut cb,
            Input {
                triangle: true,
                ..Default::default()
            },
        );
        assert!(cb.drawn());
        assert_eq!(cb.mode, Mode::Sword);
        assert_eq!(draw.hit.unwrap().effective_motion_value, 14);

        // Charge to Yellow (>= 25) and load 3 phials.
        cb.current_move = Move::Idle;
        cb.phial_energy = 30;
        assert_eq!(cb.energy_level(), EnergyLevel::Yellow);
        let load = run_to_hit(
            &mut cb,
            Input {
                r_held: true,
                circle: true,
                ..Default::default()
            },
        );
        assert_eq!(load.phials_loaded, 3);
        assert_eq!(cb.phials, 3);
        assert_eq!(cb.phial_energy, 0);

        // Overheat bounces Sword attacks until charged; Red loads up to cap of 5.
        cb.current_move = Move::Idle;
        cb.phial_energy = 100;
        assert_eq!(cb.energy_level(), EnergyLevel::Overheat);
        let bounced = run_to_hit(
            &mut cb,
            Input {
                triangle: true,
                ..Default::default()
            },
        );
        assert!(bounced.hit.unwrap().bounced_overheat);
        cb.current_move = Move::Idle;
        let load_red = run_to_hit(
            &mut cb,
            Input {
                r_held: true,
                circle: true,
                ..Default::default()
            },
        );
        assert_eq!(load_red.phials_loaded, 2);
        assert_eq!(cb.phials, MAX_PHIALS);
    }

    #[test]
    fn shield_charge_roundslash_boosts_axe_and_enables_saed_and_back_cancel() {
        let mut cb = ChargeBlade::new(PhialType::Impact);
        cb.set_drawn(true);
        cb.phials = 5;
        cb.mode = Mode::Axe;

        // Start AED, cancel with R at 0.30s -> Elemental Roundslash -> Red Shield (150s!).
        cb.advance(
            Input {
                triangle: true,
                circle: true,
                ..Default::default()
            },
            0.05,
        );
        assert_eq!(cb.current_move, Move::AmpedElementDischarge);
        cb.advance(Input::default(), 0.25);
        let cancel = cb.advance(
            Input {
                r_held: true,
                ..Default::default()
            },
            0.05,
        );
        assert_eq!(cb.current_move, Move::ElementalRoundslash);
        assert_eq!(cb.mode, Mode::Sword);
        assert_eq!(cancel.shield_charged_secs, 150.0);
        assert_eq!(cb.shield_timer, 150.0);
        assert_eq!(cb.phials, 0);

        // With Red Shield active, Axe Rising Slash gains +20% raw (33 -> 40).
        cb.phials = 5;
        cb.mode = Mode::Axe;
        cb.current_move = Move::Idle;
        let rise = run_to_hit(
            &mut cb,
            Input {
                triangle: true,
                ..Default::default()
            },
        );
        assert_eq!(rise.hit.unwrap().effective_motion_value, 40);

        // Red Shield + T+O starts SAED; Back+T cancels down to AED, keeping Red Shield!
        cb.current_move = Move::Idle;
        cb.advance(
            Input {
                triangle: true,
                circle: true,
                ..Default::default()
            },
            0.05,
        );
        assert_eq!(cb.current_move, Move::SuperAmpedElementDischarge);
        cb.advance(Input::default(), 0.25);
        cb.advance(
            Input {
                back_held: true,
                triangle: true,
                ..Default::default()
            },
            0.05,
        );
        assert_eq!(cb.current_move, Move::AmpedElementDischarge);
        let aed_hit = run_to_hit(&mut cb, Input::default()).hit.unwrap();
        assert_eq!(aed_hit.phial_bursts, 3);
        assert_eq!(aed_hit.ko_value, 90);
        assert_eq!(cb.phials, 4);
        assert!(cb.shield_charged());

        // Full SAED consumes all remaining phials and drains Red Shield.
        cb.current_move = Move::Idle;
        let saed_hit = run_to_hit(
            &mut cb,
            Input {
                triangle: true,
                circle: true,
                ..Default::default()
            },
        )
        .hit
        .unwrap();
        assert_eq!(saed_hit.phial_bursts, 4);
        assert_eq!(cb.phials, 0);
        assert!(!cb.shield_charged());
    }

    #[test]
    fn guard_points_retaliate_with_red_shield_and_element_phials_deal_no_ko() {
        let mut cb = ChargeBlade::new(PhialType::Element);
        cb.set_drawn(true);
        cb.shield_timer = 60.0;
        cb.advance(
            Input {
                r_held: true,
                triangle: true,
                ..Default::default()
            },
            0.05,
        );
        assert_eq!(cb.current_move, Move::MorphToAxe);
        cb.advance(Input::default(), 0.10);
        assert!(cb.is_guard_point_active());
        let outcome = cb.try_guard_hit();
        assert!(outcome.blocked && outcome.guard_point && outcome.phial_retaliation);
        assert_eq!(outcome.guard_tier, 2);

        cb.mode = Mode::Axe;
        cb.current_move = Move::Idle;
        cb.phials = 3;
        let hit = run_to_hit(
            &mut cb,
            Input {
                circle: true,
                ..Default::default()
            },
        )
        .hit
        .unwrap();
        assert_eq!(hit.ko_value, 0);
        assert!(hit.element_multiplier > 1.3);
    }

    #[test]
    fn install_kind10_validates_opcodes_and_executes_mips_getters() {
        let mut m = PspMemory::new();
        // Wrong binary bytes must refuse to patch.
        assert!(!install_kind10(&mut m));

        // Seed the exact original NPJB40001 bytes.
        m.write_u32(MODEL_JTABLE_ENTRY, ORIG_MODEL_FN);
        m.write_u32(ENTRY_SLOT_JTABLE_ENTRY, ORIG_ENTRY_SLOT_FN);
        m.write_u32(ENTRY_JTABLE_ENTRY, ORIG_ENTRY_FN);
        m.write_u32(PRICE_JTABLE_ENTRY, ORIG_PRICE_FN);
        m.write_u32(ICON_TABLE_ENTRY, ORIG_ICON_ID);
        m.write_u16(COUNT_TABLE_ADDR + WEAPON_KIND as u32 * 2, 0);
        for (i, orig) in ORIG_KIND_TO_CLASS.into_iter().enumerate() {
            m.write_u32(KIND_TO_CLASS_FN + i as u32 * 4, orig);
        }
        for (i, orig) in ORIG_NAME_FN.into_iter().enumerate() {
            m.write_u32(NAME_FN + i as u32 * 4, orig);
        }
        for (i, orig) in ORIG_ICON_16.into_iter().enumerate() {
            m.write_u32(ICON_16_HOOK + i as u32 * 4, orig);
        }
        for (i, orig) in ORIG_ICON_24.into_iter().enumerate() {
            m.write_u32(ICON_24_HOOK + i as u32 * 4, orig);
        }
        for (i, orig) in MODEL_PROLOGUE.into_iter().enumerate() {
            m.write_u32(MODEL_BUILDER + i as u32 * 4, orig);
        }
        for (addr, orig, _) in BLADEMASTER_MASK_PATCHES
            .into_iter()
            .chain(GUNNER_MASK_PATCHES)
        {
            m.write_u32(addr, orig);
        }
        assert!(install_kind10(&mut m));
        assert!(install_kind10(&mut m)); // idempotent
        assert_eq!(
            m.read_u16(COUNT_TABLE_ADDR + WEAPON_KIND as u32 * 2),
            ENTRY_COUNT
        );
        assert_eq!(m.read_u32(ICON_TABLE_ENTRY), CB_ICON_ID);
        assert_eq!(m.read_u32(ICON_16_HOOK), ICON_16_JUMP);
        assert_eq!(m.read_u32(ICON_24_HOOK), ICON_24_JUMP);
        for (addr, _, patched) in BLADEMASTER_MASK_PATCHES
            .into_iter()
            .chain(GUNNER_MASK_PATCHES)
        {
            assert_eq!(m.read_u32(addr), patched);
        }

        // Reproduce a Zinogre load replacing the entire volatile partition.
        // The jump tables must still point to working routines afterward.
        m.ram[0x0040_0000..0x0080_0000].fill(0xff);
        assert_eq!(m.read_u32(ENTRY_SLOT_JTABLE_ENTRY), ENTRY_SLOT_GETTER_ADDR);
        assert!(ENTRY_SLOT_GETTER_ADDR < 0x0840_0000);
        // Execute both MIPS getters and the kind->class trampoline in the PSP interpreter!
        let mut cpu = CpuState::new();
        cpu.running = true;
        let entry1 =
            crate::interp::call_guest_fn3_ret(&mut cpu, &mut m, ENTRY_GETTER_ADDR, 0, 0, 1);
        assert_eq!(entry1, TABLE_ADDR + ENTRY_STRIDE);

        let model2 =
            crate::interp::call_guest_fn3_ret(&mut cpu, &mut m, MODEL_GETTER_ADDR, 0, 0, 2);
        assert_eq!(model2, 2);

        // Execute entry-from-slot getter (0x0896_addc[10]) and sell-price getter (0x0896_ae6c[10]).
        let slot_addr = 0x0900_0000;
        m.write_u32(slot_addr, PROTO_ELEMENT_RECORD);
        let slot_entry2 = crate::interp::call_guest_fn3_ret(
            &mut cpu,
            &mut m,
            ENTRY_SLOT_GETTER_ADDR,
            0,
            slot_addr,
            0,
        );
        assert_eq!(slot_entry2, TABLE_ADDR + ENTRY_STRIDE * 2);
        let price1 =
            crate::interp::call_guest_fn3_ret(&mut cpu, &mut m, PRICE_GETTER_ADDR, 0, 0, 1);
        assert_eq!(price1, 0xb4);
        let price2 =
            crate::interp::call_guest_fn3_ret(&mut cpu, &mut m, PRICE_GETTER_ADDR, 0, 0, 2);
        assert_eq!(price2, 0xc8);

        // Execute name trampoline directly for kind=10 id=1 and id=2.
        assert_eq!(
            crate::interp::call_guest_fn3_ret(&mut cpu, &mut m, NAME_FN, 0, 10, 1),
            NAME_IMPACT_ADDR
        );
        assert_eq!(
            crate::interp::call_guest_fn3_ret(&mut cpu, &mut m, NAME_FN, 0, 10, 2),
            NAME_ELEMENT_ADDR
        );
        assert_eq!(
            m.read_slice(NAME_IMPACT_ADDR, 16),
            Some(b"Proto Impact CB\0".as_slice())
        );
        assert_eq!(
            m.read_slice(NAME_ELEMENT_ADDR, 17),
            Some(b"Proto Element CB\0".as_slice())
        );

        // Save sanitizer (0x08872158) checks strict `id < count[10]` — both id=1 and id=2 must pass.
        let count10 = m.read_u16(COUNT_TABLE_ADDR + WEAPON_KIND as u32 * 2);
        assert!(1 < count10 && 2 < count10 && !(3 < count10));

        // Out-of-range ID clamps safely to sentinel [0].
        let clamped =
            crate::interp::call_guest_fn3_ret(&mut cpu, &mut m, ENTRY_GETTER_ADDR, 0, 0, 99);
        assert_eq!(clamped, TABLE_ADDR);

        // Kind-to-class trampoline maps kind 10 -> 1 (SnS placeholder) and leaves all others as kind - 5.
        for kind in 5u32..=17 {
            let cls =
                crate::interp::call_guest_fn3_ret(&mut cpu, &mut m, KIND_TO_CLASS_FN, 0, kind, 0);
            let expected = if kind == 10 { 1 } else { kind - 5 };
            assert_eq!(cls, expected, "kind {kind}");
        }

        // Verify icon UV trampolines return CB_UV_16/24 for icon 86 and leave SnS (57) & LBG (63) untouched.
        for (hook, ret_addr, orig_table, cb_uv) in [
            (ICON_16_HOOK, ICON_16_RET, 0x089f_ec8c, CB_UV_16_ADDR),
            (ICON_24_HOOK, ICON_24_RET, 0x089f_ef24, CB_UV_24_ADDR),
        ] {
            let pal_ptr = 0x0900_0100;
            m.write_u16(pal_ptr, 0x0042);
            m.write_u32(ret_addr, 0x03e0_0008); // jr ra
            m.write_u32(ret_addr + 4, 0x0000_0000);
            for (icon_id, expected_r7) in [
                (CB_ICON_ID, cb_uv),
                (57, orig_table + 57 * 8),
                (63, orig_table + 63 * 8),
            ] {
                let mut icpu = CpuState::new();
                icpu.running = true;
                icpu.gpr[7] = icon_id;
                icpu.gpr[8] = pal_ptr;
                icpu.gpr[31] = 0x0800_0000;
                icpu.pc = hook;
                for _ in 0..40 {
                    if icpu.pc == 0x0800_0000 {
                        break;
                    }
                    crate::interp::step(&mut icpu, &mut m);
                }
                assert_eq!(icpu.pc, 0x0800_0000);
                assert_eq!(icpu.gpr[7], expected_r7, "hook {hook:#x} icon {icon_id}");
                assert_eq!(icpu.gpr[8], 0x0042, "palette entry preserved");
            }
        }

        // Both initial installation and the per-frame fast path must leave
        // the model builder untouched, including its kind load.
        assert!(install_kind10(&mut m));
        for (i, original) in MODEL_PROLOGUE.into_iter().enumerate() {
            assert_eq!(m.read_u32(MODEL_BUILDER + i as u32 * 4), original);
        }
    }

    #[test]
    fn stamp_icon_atlas_writes_swizzled_cb_glyphs_without_touching_neighbors() {
        let mut m = PspMemory::new();
        assert!(!stamp_icon_atlas(&mut m));

        let base = ICON_TMH_HINT;
        m.write_bytes(base, b".TMH0.14");
        m.write_u32(base + 8, ICON_TMH_COUNT);
        let mut cur = base + 0x10;
        let specs = [
            (ICON_24_SUB_SIZE, 4u32, 256u16, 256u16),
            (0x40, 4, 64, 64),
            (0x40, 4, 64, 64),
            (0x40, 4, 64, 64),
            (ICON_16_SUB_SIZE, 4, 160, 160),
            (0x40, 5, 64, 64),
        ];
        let mut sub0_pix = 0u32;
        let mut sub4_pix = 0u32;
        for (i, (sz, fmt, w, h)) in specs.into_iter().enumerate() {
            m.write_u32(cur, sz);
            m.write_u32(cur + 0x18, fmt);
            m.write_u16(cur + 0x1c, w);
            m.write_u16(cur + 0x1e, h);
            if i == 0 {
                sub0_pix = cur + 0x20;
            } else if i == 4 {
                sub4_pix = cur + 0x20;
            }
            cur += sz;
        }
        // Seed a marker pixel inside SnS [57] cell (168,120) to verify neighbors stay untouched.
        let sns_off = sub0_pix + swizzled_clut4_offset(256, 168, 120);
        m.write_u8(sns_off, 0x0f);

        assert!(stamp_icon_atlas(&mut m));
        assert!(stamp_icon_atlas(&mut m)); // idempotent
        assert_eq!(m.read_u8(sns_off), 0x0f);

        for (pix_base, tex_w, uv, size) in [
            (sub0_pix, 256u32, CB_UV_24, 24usize),
            (sub4_pix, 160u32, CB_UV_16, 16usize),
        ] {
            let mut has_outline = false;
            let mut has_highlight = false;
            for y in 0..size as u32 {
                for x in 0..size as u32 {
                    let b = m.read_u8(
                        pix_base + swizzled_clut4_offset(tex_w, uv[0] as u32 + x, uv[1] as u32 + y),
                    );
                    let nib = if (uv[0] as u32 + x) & 1 != 0 {
                        b >> 4
                    } else {
                        b & 0xf
                    };
                    if nib == 0x2 {
                        has_outline = true;
                    }
                    if nib == 0xf {
                        has_highlight = true;
                    }
                }
            }
            assert!(
                has_outline && has_highlight,
                "size {size} missing outline/highlight"
            );
        }
    }

    #[test]
    fn runtime_drives_state_guard_point_mitigation_and_phial_bonus_damage() {
        let mut m = PspMemory::new();
        let actor = 0x0964_98d0;
        let monster = 0x0970_0000;
        m.write_bytes(0x0a05_e620, b"game_task.ovl\0");
        m.write_u32(0x09ff_53b0, 0x09ff_53b4);
        m.write_u32(0x09fb_e794, 0x09fb_e798);
        m.write_u32(0x09fb_e7a0, actor);
        m.write_u32(actor, 0x0a1a_5cc8);
        m.write_u32(0x0a1a_5cc8 + 0xa8, 0x088a_58dc);
        m.write_u32(0x088b_6b68, 0x8c42_0008);
        m.write_u32(0x088e_49c8, 0x3042_0008);
        m.write_u32(0x09f4_fce4, 0x0001_0a01); // Proto Impact CB (kind 10, id 1)
        m.write_u32(actor + 0x27c, 8); // drawn
        m.write_u16(actor + 0x246, 100);
        m.write_u32(0x0a1b_0ae0, monster);
        m.write_u16(monster + 0x246, 500);
        m.write_u16(monster + 0x288, 500);
        m.write_u8(monster + 0x62, 1);
        let mut input = Runtime::default();
        assert_eq!(input.guest_input(&m, 0x7200, 0, 255), (0x4000, 0, 255));
        m.write_u8(0x09ff_53b4 + 4, 1);
        assert_eq!(input.guest_input(&m, 0x3200, 0, 255), (0x3200, 0, 255));
        m.write_u8(0x09ff_53b4 + 4, 0);
        input.frame(&mut m, 0, 128, 0.016);
        input.frame(&mut m, 0x1000, 128, 0.016);
        assert_eq!(input.cb.current_move, Move::WeakSlash);
        assert_eq!(input.guest_input(&m, 0x3200, 0, 255), (0, 128, 128));
        for _ in 0..30 {
            input.frame(&mut m, 0, 128, 0.016);
        }
        assert_eq!(m.read_u16(monster + 0x246), 475);
        m.write_u16(monster + 0x246, 500);
        assert!(strike(&mut m, actor, Move::WeakSlash, 25));
        assert_eq!(m.read_u16(monster + 0x246), 475);
        m.write_u32(monster + 0x88, (-300f32).to_bits());
        assert!(!strike(&mut m, actor, Move::WeakSlash, 25));
        m.write_u32(monster + 0x88, 0);
        m.write_u16(monster + 0x246, 500);

        let mut rt = Runtime::default();
        let state0 = rt.frame(&mut m, 0, 128, 1.0 / 30.0).unwrap();
        assert_eq!(
            state0,
            crate::weapon::WeaponState::ChargeBlade {
                axe: false,
                phials: 0,
                energy: 0,
                shield_secs: 0,
                guard_point: false,
            }
        );

        m.write_u16(actor + 0x74, 0x4000);
        assert_eq!(
            rt.visual_snapshot(&m).unwrap().hunter_yaw,
            Some(std::f32::consts::FRAC_PI_2)
        );

        // Give Red Shield + phials, start MorphToAxe (GP window 0.06..0.28s).
        rt.cb.shield_timer = 60.0;
        rt.cb.phials = 3;
        rt.frame(&mut m, 0x0200 | 0x1000, 128, 0.05).unwrap();
        let gp_state = rt.frame(&mut m, 0, 128, 0.10).unwrap();
        assert!(matches!(
            gp_state,
            crate::weapon::WeaponState::ChargeBlade {
                axe: true,
                guard_point: true,
                ..
            }
        ));

        // Incoming 40 HP hit during Red Shield GP refunds 75% (30 HP) -> 90 HP remaining!
        m.write_u16(actor + 0x246, 60);
        rt.frame(&mut m, 0, 128, 0.02).unwrap();
        assert_eq!(m.read_u16(actor + 0x246), 90);

        assert_eq!(m.read_u16(monster + 0x246), 488); // Immediate guard point counter.
        m.write_u16(monster + 0x246, 480); // base hit of 20
        rt.frame(&mut m, 0, 128, 0.02).unwrap();
        assert_eq!(m.read_u16(monster + 0x246), 480); // No bonus on unrelated damage
    }

    #[test]
    fn grant_and_equip_proto_charge_blades_is_safe_and_idempotent() {
        let mut m = PspMemory::new();
        assert!(grant_proto_charge_blades(&mut m).is_err());

        let ch = 0x09f4_f450;
        m.write_bytes(0x0a05_e620, b"lobby_task.ovl\0");
        m.write_u32(CHARACTER_PTR, ch);
        // Seed NPJB40001 patch guards.
        m.write_u32(MODEL_JTABLE_ENTRY, ORIG_MODEL_FN);
        m.write_u32(ENTRY_SLOT_JTABLE_ENTRY, ORIG_ENTRY_SLOT_FN);
        m.write_u32(ENTRY_JTABLE_ENTRY, ORIG_ENTRY_FN);
        m.write_u32(PRICE_JTABLE_ENTRY, ORIG_PRICE_FN);
        m.write_u32(ICON_TABLE_ENTRY, ORIG_ICON_ID);
        m.write_u16(COUNT_TABLE_ADDR + WEAPON_KIND as u32 * 2, 0);
        for (i, orig) in ORIG_KIND_TO_CLASS.into_iter().enumerate() {
            m.write_u32(KIND_TO_CLASS_FN + i as u32 * 4, orig);
        }
        for (i, orig) in ORIG_NAME_FN.into_iter().enumerate() {
            m.write_u32(NAME_FN + i as u32 * 4, orig);
        }
        for (i, orig) in ORIG_ICON_16.into_iter().enumerate() {
            m.write_u32(ICON_16_HOOK + i as u32 * 4, orig);
        }
        for (i, orig) in ORIG_ICON_24.into_iter().enumerate() {
            m.write_u32(ICON_24_HOOK + i as u32 * 4, orig);
        }
        for (i, orig) in MODEL_PROLOGUE.into_iter().enumerate() {
            m.write_u32(MODEL_BUILDER + i as u32 * 4, orig);
        }
        for (addr, orig, _) in BLADEMASTER_MASK_PATCHES
            .into_iter()
            .chain(GUNNER_MASK_PATCHES)
        {
            m.write_u32(addr, orig);
        }
        // Existing starter weapon in slot 0 must stay untouched.
        let starter = 0x0001_0601;
        m.write_u32(ch + EQUIP_BOX_OFFSET, starter);

        assert_eq!(grant_proto_charge_blades(&mut m), Ok(2));
        assert_eq!(m.read_u32(ch + EQUIP_BOX_OFFSET), starter);
        assert_eq!(
            m.read_u32(ch + EQUIP_BOX_OFFSET + EQUIP_BOX_STRIDE),
            PROTO_IMPACT_RECORD
        );
        assert_eq!(
            m.read_u32(ch + EQUIP_BOX_OFFSET + EQUIP_BOX_STRIDE * 2),
            PROTO_ELEMENT_RECORD
        );

        // Idempotent second call adds nothing.
        assert_eq!(grant_proto_charge_blades(&mut m), Ok(0));

        // Equip both variants safely.
        assert_eq!(equip_proto_charge_blade(&mut m, 2), Ok(()));
        assert_eq!(m.read_u32(ch + EQUIP_WEAPON_OFFSET), PROTO_ELEMENT_RECORD);
        assert_eq!(equip_proto_charge_blade(&mut m, 1), Ok(()));
        assert_eq!(m.read_u32(ch + EQUIP_WEAPON_OFFSET), PROTO_IMPACT_RECORD);
        assert!(equip_proto_charge_blade(&mut m, 3).is_err());
    }
}
