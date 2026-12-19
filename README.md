<p align="center">
  <img src="assets/banner.webp" alt="MHP3rd Unite Banner" width="560" />
</p>

# MHP3rd Unite

[Android installation, touch controls and APK build instructions](android/README.md)

A native Rust **Monster Hunter Portable 3rd** launcher, PSP disc/ELF inspector, `~PSP` decrypter, MIPS Allegrex JIT + HLE runtime, and Vulkan-accelerated renderer — building toward uniting *Monster Hunter Freedom Unite* (MHFU) content with *Portable 3rd*.

> **Note:** No copyrighted game files are included. You must provide your own legally dumped `.iso` or `.cso` image of *Monster Hunter Portable 3rd* (e.g. `ULJM05800`, `NPJH50398`, `NPJB40001`).

## Workspace Structure

| Crate | Purpose |
| :--- | :--- |
| `crates/psp-iso` | ISO9660 & compressed CISO (`.cso`) disc reader, `PARAM.SFO` parser, `EBOOT.BIN` inspector |
| `crates/psp-decrypt` | Pure-Rust `~PSP` KIRK CMD1/CMD7 + PRX Type 2 decrypter & gzip decompressor |
| `crates/psp-elf` | 32-bit little-endian MIPS ELF parser, `.rodata.sceModuleInfo`, and `.lib.stub` NID import tables |
| `crates/allegrex` | MIPS32r2 + PSP Allegrex + COP2 VFPU decoder and static Rust lifter |
| `crates/psp-hle` | PSP user-mode memory map (`0x08000000` RAM, `0x04000000` VRAM, `0x00010000` scratchpad), fast NID HLE dispatch, x86-64 Allegrex JIT (`jit_x64`) + interpreter fallback, Vulkan GPU rasterizer (`vulkan_raster`), geometry interpolation, HUD scaling, FMV/MPEG decoder, and mouse/weapon state samplers |
| `crates/mhp3rd-launcher` | `eframe`/`egui` desktop launcher, settings/mods/save manager, Recomp Lab, dedicated emulation worker thread, direct-to-menu fast boot, mouse camera/menu navigation, weapon HUD overlay, and `screens/` routing |

### Folder Structure

```text
mhp3rd-unite/
├── Cargo.toml                            # Workspace manifest
├── mhp3rd-unite.toml                     # Saved launcher, HUD & control settings
├── assets/                               # Launcher banner & static assets
├── mods/                                 # Virtual mod packages (mod.toml)
├── savedata/                             # PSP/PPSSPP save slots & backups
└── crates/
    ├── allegrex/src/
    │   ├── lib.rs                        # Crate root
    │   ├── decode.rs                     # MIPS32r2 / Allegrex / VFPU decoder
    │   └── lifter.rs                     # Static Rust lifter
    ├── psp-decrypt/src/
    │   └── lib.rs                        # ~PSP KIRK CMD1/7 & PRX decrypter
    ├── psp-elf/src/
    │   └── lib.rs                        # PSP ELF, module info & NID stub parser
    ├── psp-iso/src/
    │   ├── lib.rs                        # Disc inspection & extraction API
    │   ├── iso9660.rs                    # ISO9660 & CISO (.cso) reader
    │   ├── sfo.rs                        # PARAM.SFO parser
    │   └── eboot.rs                      # EBOOT.BIN format detector
    ├── psp-hle/
    │   ├── src/
    │   │   ├── lib.rs                    # HLE crate root
    │   │   ├── cpu.rs                    # CpuState, threads, sleep/wakeup, disc flags & NID lookup
    │   │   ├── memory.rs                 # RAM/VRAM/Scratchpad & page write tracking
    │   │   ├── interp.rs                 # Frame scheduler, VBlank sub-intr dispatch & interpreter loop
    │   │   ├── jit_x64.rs                # x86-64 JIT compiler for Allegrex guest blocks
    │   │   ├── nid.rs                    # PSP syscall/NID HLE, thread sync & font rendering
    │   │   ├── ge.rs                     # GE command processor, 1x–8x scaling, HUD scaling & Vulkan bridge
    │   │   ├── vulkan_raster.rs          # wgpu/Vulkan GPU-resident 3D/2D rasterizer
    │   │   ├── vulkan_presentation.rs    # GPU snapshots for the game window
    │   │   ├── geometry_interpolation.rs # Vulkan replay of intermediate monster/world geometry
    │   │   ├── vulkan_raster.wgsl        # WGSL vertex/fragment shaders
    │   │   ├── mpeg.rs                   # PSMF/MPEG opening movie & audio VBlank pacing
    │   │   ├── character_save.rs         # Character creation & Memory Stick save automation
    │   │   ├── keyboard_prompts.rs       # Keyboard glyph prompt overrides (L/R/D-pad/face buttons)
    │   │   ├── mouse_camera.rs           # Live follow-camera pitch/yaw & gameplay detection
    │   │   ├── mouse_menu.rs             # Live menu detection & row/slot cue reader
    │   │   ├── weapon.rs                 # Live weapon class, gauge, mode & ammo state reader
    │   │   ├── savedata.rs               # Save directory & PARAM.SFO helpers
    │   │   ├── utility.rs                # OSK hunter name-entry utility dialog
    │   │   └── vfpu.rs                   # PSP VFPU matrix/vector operations
    │   └── examples/
    │       ├── measure_splashes.rs       # Splash-to-title performance benchmark
    │       ├── new_game_smoke.rs         # Headless New Game & character creation check
    │       ├── scene_regression_local.rs # Local 3D scene & interpolation regression probe
    │       ├── startup_imports.rs        # EBOOT import stub inspector
    │       └── vulkan_probe.rs           # Live Vulkan 4x scene & VBlank pacing benchmark
    └── mhp3rd-launcher/src/
        ├── main.rs                       # egui app, fast-boot, worker thread (1ms Win timer) & viewport
        ├── config.rs                     # LauncherConfig, FpsTarget, HUD percentages & keybindings
        ├── frame_interpolation.rs        # Motion-compensated frame presentation
        ├── mouse.rs                      # Captured mouse camera look & Left-Click attack handling
        ├── navigation.rs                 # Mouse hover & click navigation across menus/boxes
        ├── weapon_hud.rs                 # On-screen weapon controls, combos, gauges & ammo HUD
        ├── mods.rs                       # ./mods/ scanner
        ├── saves.rs                      # ./savedata/ manager
        └── screens/
            └── mod.rs                    # ScreenRouter, GameScreen & ButtonPulseQueue
```

## Launcher Features

- **ISO / CSO Picker & Drag-and-Drop**: Validates `PARAM.SFO` Disc IDs, previews `ICON0.PNG`, and caches extracted system/PRX files and `DATA.BIN` with a live progress bar.
- **Built-in `~PSP` Decryption**: Automatically decrypts supported `EBOOT.BIN` executables into raw ELFs with no external tools required.
- **Direct-to-Menu Fast Boot**: Automatically skips startup splash screens (patch/Memory Stick notice, Capcom, Dolby), the opening movie, and the Press Start screen on `NPJB40001` so the game lands directly on `New Game / Continue / Options / Download`.
- **Graphics, Display & HUD Scaling**: GPU-accelerated Vulkan 3D/2D rendering (`1x–8x` internal resolution with GPU-resident render targets), optional adaptive resolution, cached `Scale2x`/`Scale3x` texture upscaling, custom window resolution, `30 FPS` native presentation, motion-compensated `60`, `90`, and `120 FPS` presentation at normal game speed, fast-forward modes, 1 ms Windows timer pacing, Aspect Ratio (`16:9`, `21:9`, `Stretch`), Fullscreen/Borderless/Windowed, VSync, keyboard HUD button prompts (`keyboard_prompts.rs`), an optional Weapon Controls HUD (`weapon_hud.rs`), and independent `50%–100%` size sliders (defaulting to `50%`) for **Item HUD**, **Status HUD**, **Map HUD**, and **Select Box HUD**.
- **Modern Mouse, Camera & Menu Controls**: Captured mouse look (`mouse_camera`) and Left-Click attack during gameplay, true right-stick analog camera, Target Camera toggle, interactive keyboard/gamepad remapping, plus Yukumo-themed menu hover highlight with Left-Click confirm and Right-Click back (`navigation.rs`) on 2D menu screens, boxes, and supply boxes.
- **Mods & Save Data**: Virtual `./mods/` folder scanner (`mod.toml` manifests) and `./savedata/` PSP/PPSSPP save import, export, and timestamped backups.
- **Recomp Lab**: Timestamped Dev Logs, decrypted ELF & NID inspection, entry-point Rust lifting preview, and filterable ISO9660 file tree.
- **Playtime Session**: Tracks active in-game runtime sessions and persists total playtime in `mhp3rd-unite.toml`.

## Quick Start

### Prerequisites
- [Rust](https://rustup.rs/) (`stable-x86_64-pc-windows-gnu` with MinGW-w64/WinLibs, or `stable-x86_64-pc-windows-msvc` with VS C++ Build Tools)
- A Vulkan-capable GPU driver for hardware 3D rendering (falls back to CPU rasterization if unavailable)

### Run the Launcher

```powershell
cargo start
```

(`cargo start` is aliased in `.cargo/config.toml` to `cargo run --release -p mhp3rd-launcher`.)

### Run Tests

```powershell
cargo test --workspace
```

## Development

### Runtime Architecture

1. **Disc Load & Decryption (`psp-iso`, `psp-decrypt`, `psp-elf`)**:
   Loads `EBOOT.BIN` (or cached `EBOOT_DEC.BIN`), decrypts `~PSP` headers if needed, resolves `.rodata.sceModuleInfo` and `.lib.stub` NID imports into guest RAM, and configures disc-specific hooks (`NPJB40001`).
2. **Emulation Worker & CPU Execution (`mhp3rd-launcher`, `psp-hle/src/interp.rs`, `psp-hle/src/jit_x64.rs`)**:
   A dedicated worker thread (`spawn_emulation_worker`) elevates Windows timer resolution to `1 ms` and drives `run_frame`. Guest Allegrex code runs primarily through the x86-64 JIT (`jit_x64.rs`), dropping to `interp.rs` for syscalls/NIDs (`nid.rs`), scheduler yields, and VBlank sub-interrupt dispatch.
3. **GE Rendering & Presentation (`psp-hle/src/ge.rs`, `vulkan_raster.rs`, `geometry_interpolation.rs`)**:
   Display lists execute on the GPU via `wgpu`/Vulkan (`1x–8x` scaled render targets), track page-level guest writes when resolution scaling is active, apply configurable `Item`, `Status`, `Map`, and `Select Box` HUD scaling during active gameplay, and emit `GeometryFrame` snapshots so `frame_interpolation.rs` can render smooth `60`/`90`/`120 FPS` intermediate poses without altering the 60 Hz guest simulation clock.
4. **Launcher UI & Live Game Bridges (`mhp3rd-launcher`, `mouse_*.rs`, `weapon.rs`)**:
   `egui` presents the shared Vulkan texture (or CPU framebuffer) and overlays `weapon_hud.rs` (`Move hints`, `Weapon gauges`, `Ammo counters`), while `mouse.rs` and `navigation.rs` inspect live game state (`mouse_camera::gameplay`, `mouse_menu::active`, `MenuCues`) so mouse look/attack and menu pointer interactions work seamlessly.

### Building & Local Verification

```powershell
# Run workspace unit tests
cargo test --workspace --offline

# Check diff hygiene
git diff --check

# Build optimized launcher binary
cargo build --release -p mhp3rd-launcher
```

To run the headless `NPJB40001` menu/name-entry smoke test or live Vulkan 4× probe against your own disc image:

```powershell
$env:MHP3RD_ISO = 'path\to\your\game.iso'
cargo run --release -p psp-hle --example new_game_smoke
cargo run --release -p psp-hle --example vulkan_probe
```

### Frame Rate & Speed Pacing

| Target / Mode | Status | Actual Behavior |
| :--- | :--- | :--- |
| **`30 FPS`** | Native | A 60 Hz PSP clock preserves normal speed and presents the game's own frames. |
| **`60 FPS`** *(Default)* | Interpolated | Targets 60 display frames per second at normal game speed. |
| **`90 FPS` / `120 FPS`** | Interpolated | Targets 90 or 120 display frames per second at normal game speed. |
| **`144` / `165` / `180 Hz Fast-Forward`** | Fast-forward | Increases the PSP VBlank rate and speeds up the game. |
| **`Uncapped Fast-Forward`** | Fast-forward | Removes host pacing between guest VBlanks. |

With Vulkan enabled, interpolation matches the game's triangles across frames and redraws their intermediate poses on the GPU. Animated menu artwork uses the same display clock, and HUD sprites in 3D scenes stay at their original poses. The software renderer uses image-based interpolation. Gameplay still uses its original simulation and render cadence, typically 30 rendered FPS. Interpolation adds up to one source frame of display latency and skips incompatible frame pairs, such as scene cuts. Internal resolution stays at the selected scale by default. Enable **Adaptive Resolution** in Graphics to let the runtime lower it under load. Achievable display rates depend on display refresh, VSync, and available CPU/GPU time.

The Vulkan renderer and game window share a GPU device. The window samples completed GPU snapshots of original and interpolated frames directly. Movies and software rendering use the framebuffer transfer path.

The game's animated **Now Loading** screen also uses Vulkan interpolation at the selected 60, 90, or 120 FPS target. The renderer interpolates the rotating diamonds and leaves the lettering and background in place. Loading and game timing still follow the guest clock.

## In Progress

MHFU content integration & cross-game expansion roadmap:

- **Add MHFU Monsters**: Import/port *Monster Hunter Freedom Unite* monster models, animations, AI behaviors, hitboxes, and quest roster entries into the MHP3rd runtime.
- **Add MHFU Maps**: Port classic MHFU hunting locales, zone transitions, collision meshes, gather points, and minimap atlases.
- **Add MHFU Weapons and Armor**: Integrate MHFU weapon trees, armor sets, equipment models/textures, stats, skills, and crafting recipes.
- **Add MHFU Materials**: Add MHFU monster carves, quest rewards, gathering materials, item icons, descriptions, and drop tables.

### Component Progress

| Area | Status | Details |
| :--- | :--- | :--- |
| ISO / CSO & Disc Inspector (`psp-iso`) | ✅ Done | ISO9660 & compressed `.cso` reader, `PARAM.SFO` parser, `ICON0.PNG` preview, `DATA.BIN` & system extraction |
| `~PSP` Decrypter (`psp-decrypt`) | ✅ Done | Pure-Rust KIRK CMD1/CMD7 + PRX Type 2 decryption & gzip decompression for `EBOOT.BIN` |
| ELF & NID Parser (`psp-elf`) | ✅ Done | 32-bit LE MIPS ELF loader, `.rodata.sceModuleInfo`, `.lib.stub` NID import resolution |
| Allegrex / VFPU Decoder & x86-64 JIT | ✅ Done | MIPS32r2 + PSP Allegrex + COP2 VFPU decoder, static Rust lifter (`allegrex`), and x86-64 JIT (`jit_x64.rs`) |
| CPU, Threads & Memory (`psp-hle`) | ✅ Done | User-mode RAM/VRAM/Scratchpad mapping, `SleepThreadCB`/`WakeupThread`, VBlank `sub_intr(30,0)` pacing, secondary-thread VBlank guard |
| Vulkan 3D & 2D Renderer (`vulkan_raster`) | ✅ Done | GPU-resident color/depth render targets, batched 2D/clear/3D submission, 16-bit (`5551`/`4444`) vertex alpha fix, lazy readback |
| 2D Graphics, Upscaling & HUD Scaling | ✅ Done | `1x–8x` internal resolution scaling, cached `Scale2x`/`Scale3x` texture upscaling, keyboard glyph prompts, and independent `50%–100%` Item / Status / Map / Select Box HUD sliders |
| Modern Controls & Weapon HUD | ✅ Done | Captured mouse camera + Left-Click attack, mouse menu/box/supply navigation (`navigation.rs`), live Weapon Controls HUD (`weapon_hud.rs`) |
| Fast Boot, FMV Playback & Save Automation | ✅ Done | Direct-to-menu fast boot (`FastBoot`), PSMF/MPEG opening movie & VBlank pacing (`mpeg.rs`), New Game / Continue save flow (`character_save.rs`, `savedata.rs`), OSK name entry (`utility.rs`) |
| Launcher & Frame Pacing (`mhp3rd-launcher`) | ✅ Done | Normal-speed 30/60/90/120 FPS modes, Vulkan geometry interpolation, separate fast-forward presets, adaptive resolution, and Windows 1 ms timer |
| MHFU Content Integration | 🚧 In Progress | Porting MHFU monsters, maps, weapons, armor, and crafting materials |
| Native gameplay above 30 FPS | ⏳ Planned | Validate game-side animation, timers, and combat at higher render rates |
| Audio (`sceAudio` / `sceAtrac3plus`) | ⏳ Planned | Host audio output, BGM/SFX decoding, and launcher volume mixing |
| Graphics Polish (MSAA / AF) | ⏳ Planned | UI settings wired in config; hardware MSAA and Anisotropic Filtering pending |
| Ad-Hoc Multiplayer | ⏳ Planned | Local/relay `sceNetAdhoc` support for Gathering Hall |

### What's Needed

| Area | Priority | Details |
| :--- | :--- | :--- |
| MHFU Asset & Data Pipeline | High | Load/patch MHFU monsters, maps, weapons, armor, and materials via `./mods/` or runtime asset loaders |
| Native high-FPS gameplay | High | Investigate game-side timing and reduce CPU/GPU overhead at high internal resolutions |
| Audio (`sceAudio` / `Atrac3+`) | Medium | `sceAudio` host audio output, `sceAtrac3plus` BGM/SFX decoding, and volume mixing |
| Graphics Polish | Medium | Hardware MSAA, Anisotropic Filtering, and further Vulkan shader/readback optimizations |
| Ad-Hoc Multiplayer | Low | Local/relay `sceNetAdhoc` support for Gathering Hall multiplayer |

---

## Author

- **kyooowe** — [GitHub (@kyooowe)](https://github.com/kyooowe)

## Credits

- **Capcom** — *Monster Hunter Portable 3rd* and *Monster Hunter Freedom Unite* (no game assets or copyrighted files are distributed in this repository)
- **Rust Ecosystem** — [`eframe` / `egui`](https://github.com/emilk/egui), [`wgpu`](https://github.com/gfx-rs/wgpu), [`gilrs`](https://gitlab.com/gilrs-project/gilrs), [`ab_glyph`](https://github.com/alexheretic/ab-glyph), [`image`](https://github.com/image-rs/image), [`serde`](https://serde.rs/), and [`rfd`](https://github.com/PolyMeilex/rfd)
- **PSP Homebrew & Emulation Community** — Allegrex, VFPU, KIRK, and PSP HLE/NID documentation

## License

This project is licensed under the **MIT License**.

```text
MIT License

Copyright (c) 2026 kyooowe

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
