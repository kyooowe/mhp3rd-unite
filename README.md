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
| `crates/psp-hle` | PSP user-mode memory map (`0x08000000` RAM, `0x04000000` VRAM, `0x00010000` scratchpad), fast NID HLE dispatch, Allegrex interpreter, Vulkan GPU rasterizer (`vulkan_raster`), FMV/MPEG decoder, and resolution-scaled GE fallback |
| `crates/mhp3rd-launcher` | `eframe`/`egui` desktop launcher, settings/mods/save manager, Recomp Lab, dedicated emulation worker thread, and `screens/` input/routing |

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
    │   │   ├── cpu.rs                  # CpuState, threads, sleep/wakeup & flat NID lookup
    │   │   ├── memory.rs               # RAM/VRAM/Scratchpad & page tracking
    │   │   ├── interp.rs               # Allegrex interpreter loop & VBlank sub-intr dispatch
    │   │   ├── nid.rs                  # PSP syscall/NID HLE, thread sync & font rendering
    │   │   ├── ge.rs                   # GE command processor, 1x–8x scaling & Vulkan bridge
    │   │   ├── vulkan_raster.rs        # wgpu/Vulkan GPU-resident 3D/2D rasterizer
    │   │   ├── vulkan_raster.wgsl      # WGSL vertex/fragment shaders
    │   │   ├── mpeg.rs                 # PSMF/MPEG opening movie & audio VBlank pacing
    │   │   ├── character_save.rs       # Character creation & Memory Stick save automation
    │   │   ├── keyboard_prompts.rs     # Keyboard glyph prompt overrides (L/R/D-pad/face buttons)
    │   │   ├── savedata.rs             # Save directory & PARAM.SFO helpers
    │   │   ├── utility.rs              # OSK hunter name-entry utility dialog
    │   │   └── vfpu.rs                 # PSP VFPU matrix/vector operations
    │   └── examples/
    │       ├── measure_splashes.rs     # Splash-to-title performance benchmark
    │       ├── new_game_smoke.rs       # Headless New Game & character creation check
    │       ├── startup_imports.rs      # EBOOT import stub inspector
    │       └── vulkan_probe.rs         # Live Vulkan 4x scene & VBlank pacing benchmark
    └── mhp3rd-launcher/src/
        ├── main.rs                     # egui app, worker thread (1ms Win timer) & runtime viewport
        ├── config.rs                   # LauncherConfig, FpsTarget & keybindings
        ├── mods.rs                     # ./mods/ scanner
        ├── saves.rs                    # ./savedata/ manager
        └── screens/
            └── mod.rs                  # ScreenRouter, GameScreen & ButtonPulseQueue
```

## Launcher Features

- **ISO / CSO Picker & Drag-and-Drop**: Validates `PARAM.SFO` Disc IDs, previews `ICON0.PNG`, and caches extracted system/PRX files and `DATA.BIN` with a live progress bar.
- **Built-in `~PSP` Decryption**: Automatically decrypts supported `EBOOT.BIN` executables into raw ELFs with no external tools required.
- **Graphics & Display**: GPU-accelerated Vulkan 3D/2D rendering (`1x–8x` internal resolution with GPU-resident render targets), cached `Scale2x`/`Scale3x` texture upscaling, linear framebuffer presentation, custom window resolution, FPS target presets (`30 FPS`, `60 FPS (Best Experience)`, `120 FPS`, `144 FPS`, `165 FPS`, `180 FPS`, `Uncapped`) with 1 ms Windows timer pacing, Aspect Ratio (`16:9`, `21:9`, `Stretch`), Fullscreen/Borderless/Windowed, VSync, and keyboard HUD button prompts (`keyboard_prompts.rs`).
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

*Monster Hunter Portable 3rd* (`NPJB40001`) now boots through the splash screens, title menu, opening FMV movie (`mpeg.rs`), New Game / character creation / Memory Stick save flow, and Continue save loading into the **3D Yukumo hot-spring gameplay scene** with Vulkan GPU rendering at `4x` (`1920x1088`), fixed vertex-alpha lighting/water effects, and keyboard button prompts.

To check the NPJB40001 menu/name-entry path or benchmark Vulkan 4× gameplay pacing using your own disc image:

```powershell
$env:MHP3RD_ISO = 'path\to\your\game.iso'
cargo run --release -p psp-hle --example new_game_smoke
```

### Frame Rate & Speed Pacing

| Target / Mode | Status | Actual Behavior |
| :--- | :--- | :--- |
| **`60 FPS (Best Experience)`** *(Default)* | ✅ Fixed (1× Speed) | Paces PSP VBlank at **60 Hz** (`16,667 µs`). MHP3rd's own VBlank handler (`sub_intr(30,0)`) wakes the main thread via `sceKernelSleepThreadCB` / `sceKernelWakeupThread` every 2 VBlanks, yielding **30 rendered FPS at 1.0× normal PSP speed** (`~10–12 ms` avg work / `~5–6 ms` headroom at 4× Vulkan on RX 6600 XT). |
| **True `60 FPS` (1× Normal Speed)** | ⏳ Planned / Next Up | Currently **not** implemented. MHP3rd natively renders gameplay at 30 FPS and ties animations/physics/timers to each frame; achieving **60 rendered FPS at 1× normal speed** requires a game-specific 60 FPS speed-patch (unlocking the 2-VBlank divider + halving per-frame step rates) and bringing full 4× CPU + Vulkan frame work under `16.6 ms`. |
| **`90 FPS`** | ➖ Not a Preset | Not currently in `FpsTarget`. Pacing VBlanks at 90 Hz without a speed patch would run gameplay at **~45 FPS (~1.5× fast-forward)**. |
| **`120 FPS` (and `144` / `165` / `180 FPS`)** | ✅ Enabled (Fast-Forward) | Available in Graphics settings (`8,333`–`5,556 µs` VBlank interval). Because MHP3rd updates per rendered frame without a speed patch, **120 Hz VBlank runs ~60 rendered FPS at ~2× speed**. |
| **`Uncapped`** | ✅ Enabled (Fast-Forward) | Disables VBlank sleep (`interval_us = 0`) and runs as fast as the CPU MIPS interpreter + GPU finish (`~16–20 ms` per full gameplay frame at 4× Vulkan, i.e., **~50–58 FPS fast-forward** in 3D scenes and faster in menus). |

### Progress

| Area | Status | Details |
| :--- | :--- | :--- |
| ISO / CSO & Disc Inspector (`psp-iso`) | ✅ Done | ISO9660 & compressed `.cso` reader, `PARAM.SFO` parser, `ICON0.PNG` preview, `DATA.BIN` & system extraction |
| `~PSP` Decrypter (`psp-decrypt`) | ✅ Done | Pure-Rust KIRK CMD1/CMD7 + PRX Type 2 decryption & gzip decompression for `EBOOT.BIN` |
| ELF & NID Parser (`psp-elf`) | ✅ Done | 32-bit LE MIPS ELF loader, `.rodata.sceModuleInfo`, `.lib.stub` NID import resolution |
| Allegrex / VFPU Decoder (`allegrex`) | ✅ Done | MIPS32r2 + PSP Allegrex + COP2 VFPU instruction decoder & static Rust lifter |
| CPU, Threads & Memory (`psp-hle`) | ✅ Done | User-mode RAM/VRAM/Scratchpad mapping, `SleepThreadCB`/`WakeupThread`, VBlank `sub_intr(30,0)` pacing, secondary-thread VBlank guard |
| Vulkan 3D & 2D Renderer (`vulkan_raster`) | ✅ Done | GPU-resident color/depth render targets, batched 2D/clear/3D submission, 16-bit (`5551`/`4444`) vertex alpha fix, lazy readback |
| 2D Graphics, Upscaling & HUD Prompts | ✅ Done | `1x–8x` internal resolution scaling, cached `Scale2x`/`Scale3x` texture upscaling, L/R/D-pad/face keyboard glyph replacements (`keyboard_prompts.rs`) |
| Fonts & Menu Text (`sceFont`) | ✅ Done | `Segoe UI Semibold` rendering, full-width ASCII (`0xFF01..=0xFF5E`) mapping, fixed launcher UTF-8 UI strings |
| FMV Playback & Save Automation | ✅ Done | PSMF/MPEG video + audio VBlank pacing (`mpeg.rs`), New Game / Continue save-data flow (`character_save.rs`, `savedata.rs`), OSK name entry (`utility.rs`) |
| Launcher & Frame Pacing (`mhp3rd-launcher`) | ✅ Done | `60 FPS (Best Experience)` default, `30/60/120/144/165/180/Uncapped` presets, Windows 1 ms timer (`timeBeginPeriod(1)` + spin tail), Vulkan resolution preservation |
| True `60 FPS` (1× Speed) + CPU Speedup | 🚧 Next Up | MHP3rd 60 FPS speed-patch (1× speed at 60 rendered FPS) and reducing ~14.5 ms MIPS CPU frame time below `16.6 ms` |
| `90 FPS` Option / Smooth Frame Pacing | ⏳ Planned | Optional 90 Hz preset evaluation or presentation/interpolation work after true 60 FPS speed-patch support |
| Audio (`sceAudio` / `sceAtrac3plus`) | ⏳ Planned | Host audio output, BGM/SFX decoding, and launcher volume mixing |
| Graphics Polish (MSAA / AF) | ⏳ Planned | UI settings wired in config; hardware MSAA and Anisotropic Filtering pending |
| Ad-Hoc Multiplayer | ⏳ Planned | Local/relay `sceNetAdhoc` support for Gathering Hall |

### What's Needed

| Area | Priority | Details |
| :--- | :--- | :--- |
| True `60 FPS` (1× Normal Speed) | High | Implement MHP3rd (`NPJB40001`) 60 FPS step-divider patch so 60 rendered FPS plays at 1× speed (unlocking `60` / `90` / `120` FPS without fast-forward), plus optimize MIPS CPU interpreter overhead (`< 16.6 ms` at 4×) |
| Audio (`sceAudio` / `Atrac3+`) | Medium | `sceAudio` host audio output, `sceAtrac3plus` BGM/SFX decoding, and volume mixing |
| Graphics Polish | Medium | Hardware MSAA, Anisotropic Filtering, and further Vulkan shader/readback optimizations |
| Ad-Hoc Multiplayer | Low | Local/relay `sceNetAdhoc` support for Gathering Hall multiplayer |
