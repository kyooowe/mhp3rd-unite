<p align="center">
  <img src="assets/banner.webp" alt="MHP3rd Unite Banner" width="560" />
</p>

# MHP3rd Unite

A native Rust **Monster Hunter Portable 3rd** launcher, PSP disc/ELF inspector, `~PSP` decrypter, MIPS Allegrex static recompiler, and HLE runtime.

> **Note:** No copyrighted game files are included. You must provide your own legally dumped `.iso` or `.cso` image of *Monster Hunter Portable 3rd* (e.g. `ULJM05800`, `NPJH50398`, `NPJB40001`).

## Workspace Structure

| Crate | Purpose |
| :--- | :--- |
| `crates/psp-iso` | ISO9660 & compressed CISO (`.cso`) disc reader, `PARAM.SFO` parser, `EBOOT.BIN` inspector |
| `crates/psp-decrypt` | Pure-Rust `~PSP` KIRK CMD1/CMD7 + PRX Type 2 decrypter & gzip decompressor |
| `crates/psp-elf` | 32-bit little-endian MIPS ELF parser, `.rodata.sceModuleInfo`, and `.lib.stub` NID import tables |
| `crates/allegrex` | MIPS32r2 + PSP Allegrex + COP2 VFPU decoder and static Rust lifter |
| `crates/psp-hle` | PSP user-mode memory map (`0x08000000` RAM, `0x04000000` VRAM, `0x00010000` scratchpad), fast NID HLE dispatch, Allegrex interpreter, and resolution-scaled GE software renderer |
| `crates/mhp3rd-launcher` | `eframe`/`egui` desktop launcher, settings/mods/save manager, Recomp Lab, dedicated emulation worker thread, and modular `screens/` viewport handlers |

### Folder Structure

```text
mhp3rd-unite/
├── Cargo.toml                          # Workspace manifest
├── mhp3rd-unite.toml                   # Saved launcher & control settings
├── assets/                             # Launcher banner & static assets
├── mods/                               # Virtual mod packages (mod.toml)
├── savedata/                           # PSP/PPSSPP save slots & backups
└── crates/
    ├── allegrex/src/
    │   ├── lib.rs                      # Crate root
    │   ├── decode.rs                   # MIPS32r2 / Allegrex / VFPU decoder
    │   └── lifter.rs                   # Static Rust lifter
    ├── psp-decrypt/src/
    │   └── lib.rs                      # ~PSP KIRK CMD1/7 & PRX decrypter
    ├── psp-elf/src/
    │   └── lib.rs                      # PSP ELF, module info & NID stub parser
    ├── psp-iso/src/
    │   ├── lib.rs                      # Disc inspection & extraction API
    │   ├── iso9660.rs                  # ISO9660 & CISO (.cso) reader
    │   ├── sfo.rs                      # PARAM.SFO parser
    │   └── eboot.rs                    # EBOOT.BIN format detector
    ├── psp-hle/
    │   ├── src/
    │   │   ├── lib.rs                  # HLE crate root
    │   │   ├── cpu.rs                  # CpuState, threads & flat NID lookup
    │   │   ├── memory.rs               # RAM/VRAM/Scratchpad & page tracking
    │   │   ├── interp.rs               # Allegrex interpreter loop
    │   │   ├── nid.rs                  # PSP syscall/NID HLE & font rendering
    │   │   └── ge.rs                   # Software GE renderer, 1x–8x scaling & texture upscaler
    │   └── examples/
    │       ├── measure_splashes.rs     # Splash-to-title performance benchmark
    │       └── startup_imports.rs      # EBOOT import stub inspector
    └── mhp3rd-launcher/src/
        ├── main.rs                     # egui app, worker thread & runtime viewport
        ├── config.rs                   # LauncherConfig & keybindings
        ├── mods.rs                     # ./mods/ scanner
        ├── saves.rs                    # ./savedata/ manager
        └── screens/
            ├── mod.rs                  # ScreenRouter, GameScreen & ButtonPulseQueue
            ├── intro.rs                # Intro / splash & title screen handler
            ├── character_creation.rs   # Character creation screen handler
            └── menu/
                ├── mod.rs              # Main oval menu, Yukumo highlight & cursor sync
                ├── new_game.rs         # New Game submenu handler
                ├── continue_game.rs    # Continue / save slot handler
                ├── options.rs          # Options submenu handler
                └── download.rs         # Download submenu handler
```

## Launcher Features

- **ISO / CSO Picker & Drag-and-Drop**: Validates `PARAM.SFO` Disc IDs, previews `ICON0.PNG`, and caches extracted system/PRX files and `DATA.BIN` with a live progress bar.
- **Built-in `~PSP` Decryption**: Automatically decrypts supported `EBOOT.BIN` executables into raw ELFs with no external tools required.
- **Graphics & Display**: Internal resolution scaling (`1x–8x` up to 4K), cached `Scale2x`/`Scale3x` texture upscaling, linear framebuffer presentation, custom window resolution, FPS target (`30/60/120/Uncapped`), Aspect Ratio (`16:9`, `21:9`, `Stretch`), Fullscreen/Borderless/Windowed, VSync, and modern `Segoe UI Semibold` menu font rendering.
- **Controls & Menu Navigation**: True right-stick analog camera, Target Camera toggle, interactive keyboard/gamepad remapping, plus Yukumo-themed menu hover highlight with Left-Click confirm (`Circle`) and Right-Click back (`Cross`) on 2D menu screens.
- **Mods & Save Data**: Virtual `./mods/` folder scanner (`mod.toml` manifests) and `./savedata/` PSP/PPSSPP save import, export, and timestamped backups.
- **Recomp Lab**: Timestamped Dev Logs, decrypted ELF & NID inspection, entry-point Rust lifting preview, and filterable ISO9660 file tree.
- **Playtime Session**: Tracks active in-game runtime sessions and persists total playtime in `mhp3rd-unite.toml`.

## Quick Start

### Prerequisites
- [Rust](https://rustup.rs/) (`stable-x86_64-pc-windows-gnu` with MinGW-w64/WinLibs, or `stable-x86_64-pc-windows-msvc` with VS C++ Build Tools)

### Run the Launcher

```powershell
cargo start
```

### Run Tests

```powershell
cargo test --workspace
```

## Current Status

New Game now renders its submenu and supports hunter-name entry through a launcher dialog. The character preview and the rest of character creation are still incomplete; reaching the menu does not yet mean that a new game can be played or saved.

To check the NPJB40001 menu/name-entry path using your own disc image:

```powershell
$env:MHP3RD_ISO = 'path\to\your\game.iso'
cargo run --release -p psp-hle --example new_game_smoke
```

This headless check supplies a test name and checks for crashes and invalid camera math. It does not verify full 3D rendering or save support.

The launcher, ISO/CSO reader, pure-Rust `EBOOT.BIN` decrypter, ELF/NID parser, Allegrex/VFPU decoder, and `psp-hle` runtime are implemented—booting *Monster Hunter Portable 3rd* through the splash screens into the title and main menu with `1x–8x` internal resolution scaling, texture upscaling, and mouse/keyboard/gamepad navigation.

### Progress

| Area | Status | Details |
| :--- | :--- | :--- |
| ISO / CSO & Disc Inspector (`psp-iso`) | ✅ Done | ISO9660 & compressed `.cso` reader, `PARAM.SFO` parser, `ICON0.PNG` preview, `DATA.BIN` & system extraction |
| `~PSP` Decrypter (`psp-decrypt`) | ✅ Done | Pure-Rust KIRK CMD1/CMD7 + PRX Type 2 decryption & gzip decompression for `EBOOT.BIN` |
| ELF & NID Parser (`psp-elf`) | ✅ Done | 32-bit LE MIPS ELF loader, `.rodata.sceModuleInfo`, `.lib.stub` NID import resolution |
| Allegrex / VFPU Decoder (`allegrex`) | ✅ Done | MIPS32r2 + PSP Allegrex + COP2 VFPU instruction decoder & static Rust lifter |
| CPU & Memory Runtime (`psp-hle`) | ✅ Done | User-mode RAM/VRAM/Scratchpad mapping, inline RAM fast paths, flat NID table lookup, multi-thread scheduling |
| Splash-to-Title Optimization | ✅ Done | Booting through Patch + Capcom + Title under ~6–10s at `4x` scale |
| 2D Graphics & Upscaling (`sceGe`) | ✅ Done | `1x–8x` internal resolution scaling, cached `Scale2x`/`Scale3x` texture upscaling, SWAR alpha-blend fade fast paths |
| Fonts & Menu Text (`sceFont`) | ✅ Done | `Segoe UI Semibold` rendering, full-width ASCII (`0xFF01..=0xFF5E`) mapping, translated menu label fixes |
| Launcher & Viewport (`mhp3rd-launcher`) | ✅ Done | Dedicated emulation worker thread, zero-copy framebuffer swap, linear presentation, custom window resolution, playtime tracking |
| Screen Architecture (`screens/`) | ✅ Done | Modular `intro`, `menu/{new_game, continue_game, options, download}`, and `character_creation` handlers |
| Menu Mouse Navigation | ✅ Done | Yukumo-themed hover highlight, direct guest-RAM cursor sync (`0x09F4_FB80`), frame-latched Left-Click Confirm / Right-Click Back |
| Mods, Saves & Recomp Lab | ✅ Done | `./mods/` (`mod.toml`) scanner, `./savedata/` import/export/backups, Dev Logs, ELF/NID & ISO tree inspector |
| 3D `sceGe` Gameplay Pipeline | 🚧 In Progress | Projected triangles implemented; lighting, fog, Z-buffer/depth test, culling, and GPU acceleration in progress |
| Save Data & System Dialogs | 🚧 In Progress | Basic HLE stubs present; full `sceUtilitySavedata` & `sceUtilityMsgDialog` flows in progress |
| Audio (`sceAudio` / `sceAtrac3plus`) | ⏳ Planned | Host audio output, BGM/SFX decoding, and launcher volume mixing |
| Graphics Polish (MSAA / AF) | ⏳ Planned | UI settings wired in config; hardware MSAA and Anisotropic Filtering pending |
| Ad-Hoc Multiplayer | ⏳ Planned | Local/relay `sceNetAdhoc` support for Gathering Hall |

### What's Needed

| Area | Priority | Details |
| :--- | :--- | :--- |
| Full 3D `sceGe` Pipeline | High | Complete vertex lighting, fog, depth buffering/Z-test, culling, and hardware/GPU acceleration for 3D village & quests |
| Save Data & Dialogs | High | Full `sceUtilitySavedata` and `sceUtilityMsgDialog` flows for New Game, Continue, and saving |
| Audio (`sceAudio` / `Atrac3+`) | Medium | `sceAudio` host audio output, `sceAtrac3plus` BGM/SFX decoding, and volume mixing |
| Graphics Polish | Medium | MSAA, Anisotropic Filtering, and additional `blend_mode` / shader effects |
| Ad-Hoc Multiplayer | Low | Local/relay `sceNetAdhoc` support for Gathering Hall multiplayer |
