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
| `crates/psp-hle` | PSP user-mode memory map (`0x08000000` RAM, `0x04000000` VRAM, `0x00010000` scratchpad), NID HLE dispatch, and Allegrex execution engine |
| `crates/mhp3rd-launcher` | `eframe`/`egui` desktop launcher, settings/mods/save manager, Recomp Lab, and native `480×272` runtime viewport |

## Launcher Features

- **ISO / CSO Picker & Drag-and-Drop**: Validates `PARAM.SFO` Disc IDs, previews `ICON0.PNG`, and caches extracted system/PRX files and `DATA.BIN` with a live progress bar.
- **Built-in `~PSP` Decryption**: Automatically decrypts supported `EBOOT.BIN` executables into raw ELFs with no external tools required.
- **Graphics & Audio**: Resolution scaling (`1x–8x`), MSAA, Anisotropic Filtering, FPS target (`30/60/120/Uncapped`), Aspect Ratio (`16:9`, `21:9`, `Stretch`), Fullscreen, VSync, and volume sliders.
- **Controls**: True right-stick analog camera, Target Camera toggle, mouse sensitivity, and interactive keyboard remapping.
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

The launcher, ISO/CSO reader, pure-Rust `EBOOT.BIN` decrypter, ELF/NID parser, Allegrex/VFPU decoder, and initial `psp-hle` CPU/memory runtime are implemented. Full `sceGe` 3D rendering, `sceIo` UMD streaming, `sceAudio`/`sceAtrac3plus`, and multi-threaded kernel synchronization are actively in development.
