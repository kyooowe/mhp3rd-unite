<div align="center">
  <img src="assets/banner.webp" alt="MHP3rd Unite" width="560" />

  <h1>MHP3rd Unite</h1>

  <p><strong>A native Rust PSP runtime and launcher for Monster Hunter Portable 3rd.</strong></p>

  <p>Modern controls, Vulkan-powered graphics, and a roadmap for MHFU content integration.</p>

  <p>
    <img alt="Rust" src="https://img.shields.io/badge/Rust-runtime-000000?style=flat-square&amp;logo=rust&amp;logoColor=white" />
    <img alt="Vulkan" src="https://img.shields.io/badge/Vulkan-renderer-AC162C?style=flat-square&amp;logo=vulkan&amp;logoColor=white" />
    <img alt="Windows" src="https://img.shields.io/badge/Windows-PC-0078D4?style=flat-square" />
    <img alt="Android" src="https://img.shields.io/badge/Android-mobile-3DDC84?style=flat-square&amp;logo=android&amp;logoColor=white" />
    <img alt="License: MIT" src="https://img.shields.io/badge/License-MIT-22C55E?style=flat-square" />
  </p>

  <p>
    <a href="#features">Features</a> ·
    <a href="#quick-start">Quick Start</a> ·
    <a href="#development-status">Development Status</a> ·
    <a href="#architecture">Architecture</a> ·
    <a href="android/README.md">Android Guide</a>
  </p>
</div>

---

MHP3rd Unite is an independent Rust-based launcher, PSP disc and ELF inspector, `~PSP` decrypter, Allegrex JIT/HLE runtime, and Vulkan renderer. The long-term goal is to support content integration from *Monster Hunter Freedom Unite* (MHFU) into the *Portable 3rd* runtime.

> [!IMPORTANT]
> No copyrighted game files are included. You must provide your own legally dumped `.iso` or `.cso` image of *Monster Hunter Portable 3rd* (e.g. `ULJM05800`, `NPJH50398`, `NPJB40001`).

## Features

| Feature | Description |
| :--- | :--- |
| Disc loading | ISO/CSO picker, drag-and-drop, Disc ID validation, `ICON0.PNG` preview, and cached system/PRX and `DATA.BIN` extraction with progress feedback. |
| Built-in decryption | Automatically decrypt supported `EBOOT.BIN` files into raw ELFs without external tools. |
| Fast boot | On `NPJB40001`, skip splash screens, the opening movie, and Press Start to reach the main menu directly. |
| Vulkan graphics | GPU-accelerated 3D/2D rendering at 1×–8× internal resolution, optional adaptive resolution, and cached Scale2x/Scale3x texture upscaling. |
| Display settings | Custom window resolution, 16:9 / 21:9 / Stretch, fullscreen, borderless, windowed, and VSync. |
| Smooth presentation | Native 30 FPS and interpolated 60/90/120 FPS modes at normal game speed, plus separate fast-forward modes and 1 ms Windows timer pacing. |
| Game audio | Real-time 44.1 kHz stereo audio (`sceAudio`), pure-Rust ATRAC3 (`0x0270`) BGM decoding (`sceAtrac3plus`), 32-voice VAG ADPCM SFX synthesis (`__sceSasCore`), Windows `waveOut` + Android `AAudio` output, and live Master/BGM/SFX volume sliders. |
| Quest interactions | With your weapon sheathed, stand still and hold **Interact** (default **E** or controller **Circle/B**) to repeat gathering, mining or carving while the action is available. Release to stop. |
| Offline quest return | After victory, tap **Skip** or press the mapped **Select** key (default **Tab**, controller **View/Share/?**) to end the return countdown. Finish carving first. The game handles rewards and saving. Skip is unavailable when Ad-Hoc is enabled. |
| Vulkan world textures | The renderer uses anisotropic mipmap filtering on distant surfaces and sharper interpolation on close surfaces across maps. Screen-space menus and text stay at mip level zero. |
| Modern controls | Captured mouse camera, left-click attack, right-stick analog camera, keyboard/gamepad remapping, and Yukumo-themed pointer navigation with left-click confirm and right-click back in menus and boxes. |
| Target camera | In NPJB40001 hunts on PC, use a controller to show monster icons above the combo guide. **R3** cycles targets and clears selection after the last monster. Tap **L** to center or hold it for items. Custom R3 bindings take priority. Keyboard or mouse input hides the icons and disables targeting. **Follow selected monster** enables continuous tracking. |
| Custom HUD | Independent Item, Status, Map, and Select Box HUD sliders. PC move hints include Cycle Target and Center Camera when a large monster is present. Android keeps weapon gauges and ammo counts without the combo key list. |
| Skill descriptions | On `NPJB40001`, runtime improvements to all 433 Armor Skill Trees (101), Active Armor Skills (210), Felyne Drink Skills (70), and Comrade Skills (52) with verified values and fixed mistranslations. |
| Mods & saves | Virtual `./mods/` packages with `mod.toml` manifests, PSP/PPSSPP save import/export, and timestamped backups in `./savedata/`. |
| Recomp Lab | Timestamped dev logs, decrypted ELF/NID inspection, entry-point Rust lifting preview, and a filterable ISO9660 file tree. |
| Playtime | Track active sessions and persist total playtime in `mhp3rd-unite.toml`. |

## Quick Start

### Windows

**Prerequisites**

- [Rust](https://rustup.rs/) — `stable-x86_64-pc-windows-gnu` with MinGW-w64/WinLibs, or `stable-x86_64-pc-windows-msvc` with Visual Studio C++ Build Tools.
- A Vulkan-capable GPU driver for hardware 3D rendering. CPU rasterization is the fallback.
- Your own legally dumped MHP3rd ISO or CSO.

Run from the repository root:

```powershell
cargo start
```

Select your disc image in the launcher.

> `cargo start` is defined in `.cargo/config.toml` as an alias for `cargo run --release -p mhp3rd-launcher`.

### Android

APK builds have been verified for `arm64-v8a` and `x86_64` using [`android/build.py`](android/build.py).

See the [Android installation, touch controls, and APK build guide](android/README.md).

### Charge Blade

Use **Play** with Ad-Hoc disabled on NPJB40001. Look for **Proto Impact CB** and **Proto Element CB** in the Equipment Box. Leave two empty equipment slots for the prototypes.

| Input | Action |
| --- | --- |
| Triangle | Draw or chain sword strikes. In axe mode, alternate rising and overhead swings. |
| Circle | Tap for a short sword stroke or hold through the wind-up for two cuts. In axe mode, chain discharges. |
| R + Circle | Load energy into phials. Yellow loads three and red loads five. Release R and press Circle during recovery to enter the first axe discharge. |
| R + Triangle | Draw or morph into axe mode. R alone in axe mode returns to sword. |
| Triangle + Circle | Advance from neutral or thrust after a sword slash. Repeat after the thrust for an amped discharge. |
| R during discharge wind-up | Spend loaded phials to charge the shield for 30 seconds each. |
| Back + Triangle during super discharge wind-up | Switch to a regular amped discharge and keep the shield charge. |

The five lights show loaded phials. The strip underneath shows sword energy. **Load!** warns of overheating. The timer shows remaining shield charge. Early follow-up presses are remembered for up to 150 ms before the next combo window.

Both prototypes can use the first Charge Blade model, texture and weapon motion tracks from a locally supplied, directly readable MH4U USA image. Run `python tools/import_charge_blade.py "path/to/game.3ds"` before building. Desktop and Android builds embed [the local import](extracted/charge_blade.bin) when present. Keep those builds private. To return to the [Kestrel models](assets/charge_blade), move the import out of that folder and rebuild.

Re-run the importer for the CB06 format. It includes 23 hunter clips and four weapon tracks. Clip assignments and joint pivots are approximate. The game still supplies the Sword & Shield actor, initial draw hit, movement, roll, guard and sheathing. After drawing, attacks use Charge Blade timing and approximate range checks against large monster positions. Damage goes directly to monster HP. Native hit zones, part damage, stagger, KO and small monster collision are unsupported. This experimental weapon is offline only.

### Gathering Hall - G-Rank quests

Use **Play** with the **NPJB40001** edition and Ad-Hoc disabled. Reach **HR 6**, then in the Gathering Hall walk up to **Suzu**, the middle receptionist between the pink and green handlers. She uses the pink handler's 3D model. Target her until **Suzu / G-Rank** appears, then use **Interact** (Circle). Finish the Guild introduction on your first visit.

| Rank | Hunts |
| --- | --- |
| G1 - Single | Zinogre, Tigrex, Duramboros, Diablos, Black Diablos, Glacial Agnaktor, Deviljho |
| G2 - Dual | Barioth + Jade Barroth, Green Nargacuga + Purple Ludroth, Nargacuga + Duramboros, Rathalos + Rathian, Sand Barioth + Black Diablos, Baleful Gigginox + Glacial Agnaktor, Steel Uragaan + Black Tigrex |
| G3 - Special | Silver Rathalos, Gold Rathian, Akantor, Ukanlos, Jhen Mohran, Amatsu, Alatreon, Deviljho |

Use up/down to choose G1, G2, or G3 in the Hall quest picker. Browse hunts with left/right, confirm with **Circle** and depart at the Hall gate. **Cross** backs out. The Guild handles fees and cancellations. Cancel any existing booking first.

G3 uses **Deviljho Stronghold**. The G1 Deviljho hunt remains available separately.

These solo variants give each target **50% more health**. They use your current hunter and the original Hall quest's objectives, time limit, rewards, and save system. Jhen Mohran can be slain or repelled. All three ranks unlock together at **HR 6**. There is no separate G-Rank completion record.

### Standalone G3 trial - Eye of the Tempest

For a one-faint Amatsu challenge, choose **G3 - Eye of the Tempest** on the Windows home page or **G3 Trial** on Android. Equip your default hunter, pack supplies and save before launching. The trial skips the village and uses a temporary copy of your hunter without Dev Play buffs. Items spent, rewards and results are discarded when the session ends.

## Development Status

**Status:** 🚧 In Progress · ✅ Done · ⏳ Planned

### Platform features

| Platform | Feature | Status | Details |
| :--- | :--- | :---: | :--- |
| Android | Camera controls | 🚧 In Progress | Refine touch-drag sensitivity, smoothing, and target-lock handling. |
| Android | Performance | 🚧 In Progress | Improve frame pacing, resolution scaling, and CPU/GPU overhead across mobile chipsets. |
| Android | APK builds | ✅ Done | Verified `arm64-v8a` and `x86_64` builds. |
| Android | Per-weapon custom controls | ✅ Done | Independent touch-button size and placement for each weapon with synced pixel-art weapon icons, movement stick, and menu/exit controls. |
| Android | Custom HUD | ✅ Done | Adjustable touch overlay scale/opacity, swipeable item wheel (75%–100%), and move-hint HUD with synced attack-key pills. |
| PC | Native desktop build | ✅ Done | Release builds via Cargo and launch with `cargo start`. |
| PC | Controller support | ✅ Done | `gilrs` gamepad support, Xbox/PlayStation/Nintendo prompt styles, analog camera, target camera, and keyboard/mouse controls. |
| PC | Custom HUD | ✅ Done | Independent HUD sizing, configurable Weapon HUD, and live-synced Weapon Attack Keys view. |

### Core runtime & roadmap

| Component | Status | Priority | Details |
| :--- | :---: | :---: | :--- |
| MHFU Content Integration | 🚧 In Progress | High | Integration roadmap: monsters (models, animations, AI, hitboxes, quests); maps (zones, collision, gathering, minimaps); equipment (trees, armor, stats, skills, recipes); materials (carves, rewards, icons, descriptions, drop tables). Asset/data pipeline via virtual mods or runtime asset loaders. |
| ISO / CSO & Disc Inspector (`psp-iso`) | ✅ Done | — | ISO9660 & compressed `.cso` reader, `PARAM.SFO` parser, `ICON0.PNG` preview, `DATA.BIN` & system extraction |
| `~PSP` Decrypter (`psp-decrypt`) | ✅ Done | — | Pure-Rust KIRK CMD1/CMD7 + PRX Type 2 decryption & gzip decompression for `EBOOT.BIN` |
| ELF & NID Parser (`psp-elf`) | ✅ Done | — | 32-bit LE MIPS ELF loader, `.rodata.sceModuleInfo`, `.lib.stub` NID import resolution |
| Allegrex / VFPU Decoder & x86-64 JIT | ✅ Done | — | MIPS32r2 + PSP Allegrex + COP2 VFPU decoder, static Rust lifter (`allegrex`), and x86-64 JIT (`jit_x64.rs`) |
| CPU, Threads & Memory (`psp-hle`) | ✅ Done | — | User-mode RAM/VRAM/Scratchpad mapping, `SleepThreadCB`/`WakeupThread`, VBlank `sub_intr(30,0)` pacing, secondary-thread VBlank guard |
| Vulkan 3D & 2D Renderer (`vulkan_raster`) | ✅ Done | — | GPU-resident color/depth render targets, batched 2D/clear/3D submission, 16-bit (`5551`/`4444`) vertex alpha fix, lazy readback |
| 2D Graphics, Upscaling & HUD Scaling | ✅ Done | — | `1x–8x` internal resolution scaling, cached `Scale2x`/`Scale3x` texture upscaling, keyboard glyph prompts, and independent `50%–100%` Item / Status / Map / Select Box HUD sliders |
| Modern Controls & Weapon HUD | ✅ Done | — | Captured mouse camera + Left-Click attack, mouse menu/box/supply navigation (`navigation.rs`), live Weapon Controls HUD (`weapon_hud.rs`) |
| Fast Boot, FMV Playback & Save Automation | ✅ Done | — | Direct-to-menu fast boot (`FastBoot`), PSMF/MPEG opening movie & VBlank pacing (`mpeg.rs`), New Game / Continue save flow (`character_save.rs`, `savedata.rs`), OSK name entry (`utility.rs`) |
| Improved Skill Descriptions | ✅ Done | — | Runtime `NPJB40001` patch (`skill_descriptions.rs`) updating all 433 Armor Skill Trees, Active Armor Skills, Felyne Drink Skills, and Comrade Skills with verified mechanics and fixed reversed descriptions |
| Audio (`sceAudio` / `sceAtrac3plus` / `sceSasCore`) | ✅ Done | — | 8-channel `sceAudio` hardware mixer, pure-Rust ATRAC3 (`0x0270`) BGM decoder, 32-voice VAG ADPCM `__sceSasCore` SFX synthesizer, Windows `waveOut` & Android `AAudio` playback, and live Master/BGM/SFX volume controls |
| Launcher & Frame Pacing (`mhp3rd-launcher`) | ✅ Done | — | Normal-speed 30/60/90/120 FPS modes, Vulkan geometry interpolation, separate fast-forward presets, adaptive resolution, and Windows 1 ms timer |
| Native gameplay above 30 FPS | ⏳ Planned | High | Validate game-side animation, timers, and combat at higher render rates; reduce CPU/GPU overhead at high internal resolutions. |
| Graphics Polish (MSAA / AF) | ⏳ Planned | Medium | UI settings wired in config; hardware MSAA, anisotropic filtering, and further Vulkan shader/readback optimizations pending. |
| Ad-Hoc Multiplayer | ⏳ Planned | Low | Local/relay `sceNetAdhoc` support for Gathering Hall |

### Planned Gameplay & Community Features

| Feature | Description | Priority | Status |
| :--- | :--- | :---: | :---: |
| Seamless Area Transitions | Preload adjacent zones to minimize loading screens. | High | ✅ Done |
| Transmog | Change armor appearance without affecting equipment stats. | High | ⏳ Planned |
| Weapon Transmog | Change weapon appearance while retaining its stats and moveset. | High | ⏳ Planned |
| Equipment Presets | Save armor, weapons, decorations, and item loadouts together. | High | ⏳ Planned |
| Improved Hitboxes | Improve collision accuracy while preserving combat difficulty. | Very High | ⏳ Planned |
| Dynamic Field of View | Customize the gameplay camera's field of view. | Medium | ⏳ Planned |
| Damage Numbers | Display optional floating damage indicators during combat. | Medium | ⏳ Planned |
| Training Arena | Practice weapon combos against a stationary training target. | High | ⏳ Planned |
| Quick Item Wheel | Access and use items through a customizable radial menu. | Low | ⏳ Planned |
| Account System | Register, sign in, and manage your personal hunter account. | High | ⏳ Planned |
| Cloud Saves | Automatically back up and synchronize save data across PC and Android. | High | ⏳ Planned |
| Leaderboards | Compete for the fastest quest completion times across global, regional, and weapon-specific rankings. | High | ⏳ Planned |
| Hunter Profiles | Showcase hunter rank, equipment, achievements, and hunting statistics. | Medium | ⏳ Planned |
| Mod Hub | Browse, search, and discover community-created mods directly from the launcher. | High | ⏳ Planned |
| Mod Upload | Publish and manage community-created mods with descriptions, screenshots, and version history. | High | ⏳ Planned |
| Mod Download | Download, install, and update mods directly from the launcher. | High | ⏳ Planned |
| Mod Manager | Enable, disable, organize, and manage mod compatibility and load order. | High | ⏳ Planned |
| Friends System | Add friends, view online status, and invite hunters to multiplayer sessions. | Medium | ⏳ Planned |
| Achievement System | Unlock achievements through hunting milestones, challenges, and equipment collection. | Medium | ⏳ Planned |
| Hunt Analytics | View detailed post-hunt statistics, damage dealt, critical hits, and completion times. | Medium | ⏳ Planned |
| Cross-Platform Multiplayer | Hunt together across supported PC and Android devices. | Very High | ⏳ Planned |
| Automatic Updates | Automatically check for and install new launcher releases. | Medium | ⏳ Planned |

More features to come! MHP3rd Unite is under active development. Additional gameplay enhancements, quality-of-life improvements, customization options, and community-driven features will be introduced in future updates while preserving the classic Monster Hunter experience.

## Frame Rate & Speed Pacing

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

## Audio Playback

Adjust volume during play on Windows or Android. Each slider runs from 0% to 100%. The launcher saves your settings.

| Windows | Android | Default | Controls |
| :--- | :--- | ---: | :--- |
| Master Volume | Master | 100% | Overall output |
| BGM Volume | Music | 85% | Background music |
| SFX Volume | Effects | 100% | Sound effects and reverb |

Playback may sound slightly quieter than in earlier builds because the mixer no longer adds a 20% boost. It preserves loud peaks until it applies your volume settings. At 100% volume, a sound effect playing alone stays below the final limiter's threshold. When several sounds overlap, the limiter softens the loudest peaks.

### Troubleshooting sound

- **Roars or weapon hits overpower the music.** Lower **SFX Volume** or **Effects**. The mixer keeps music and effects separate even when the game reuses an audio buffer. It clears old echoes when the game changes or disables reverb.
- **Audio skips during fast-forward.** Switch to **30 FPS** or **60 FPS** to check playback at normal speed. The mixer smooths transitions when the queue runs dry or fills up. Sustained fast-forward can still force it to skip older samples to keep audio from falling behind.
- **Music briefly cuts out.** The ATRAC3 decoder reads preceding frames when looping or seeking to keep playback continuous. If a packet is damaged or missing, playback fades out and back in. A short gap can remain.

## Architecture

1. **Disc Load & Decryption (`psp-iso`, `psp-decrypt`, `psp-elf`)**:
   Loads `EBOOT.BIN` (or cached `EBOOT_DEC.BIN`), decrypts `~PSP` headers if needed, resolves `.rodata.sceModuleInfo` and `.lib.stub` NID imports into guest RAM, and configures disc-specific hooks (`NPJB40001`).
2. **Emulation Worker & CPU Execution (`mhp3rd-launcher`, `psp-hle/src/interp.rs`, `psp-hle/src/jit_x64.rs`)**:
   A dedicated worker thread (`spawn_emulation_worker`) elevates Windows timer resolution to `1 ms` and drives `run_frame`. Guest Allegrex code runs primarily through the x86-64 JIT (`jit_x64.rs`), dropping to `interp.rs` for syscalls/NIDs (`nid.rs`), scheduler yields, and VBlank sub-interrupt dispatch.
3. **GE Rendering & Presentation (`psp-hle/src/ge.rs`, `vulkan_raster.rs`, `geometry_interpolation.rs`)**:
   Display lists execute on the GPU via `wgpu`/Vulkan (`1x–8x` scaled render targets), track page-level guest writes when resolution scaling is active, apply configurable `Item`, `Status`, `Map`, and `Select Box` HUD scaling during active gameplay, and emit `GeometryFrame` snapshots so `frame_interpolation.rs` can render smooth `60`/`90`/`120 FPS` intermediate poses without altering the 60 Hz guest simulation clock.
4. **Launcher UI & Live Game Bridges (`mhp3rd-launcher`, `mouse_*.rs`, `weapon.rs`)**:
   `egui` presents the shared Vulkan texture (or CPU framebuffer) and overlays `weapon_hud.rs` (`Move hints`, `Weapon gauges`, `Ammo counters`), while `mouse.rs` and `navigation.rs` inspect live game state (`mouse_camera::gameplay`, `mouse_menu::active`, `MenuCues`) so mouse look/attack and menu pointer interactions work seamlessly.

### Workspace

| Crate | Purpose |
| :--- | :--- |
| `crates/psp-iso` | ISO9660 & compressed CISO (`.cso`) disc reader, `PARAM.SFO` parser, `EBOOT.BIN` inspector |
| `crates/psp-decrypt` | Pure-Rust `~PSP` KIRK CMD1/CMD7 + PRX Type 2 decrypter & gzip decompressor |
| `crates/psp-elf` | 32-bit little-endian MIPS ELF parser, `.rodata.sceModuleInfo`, and `.lib.stub` NID import tables |
| `crates/allegrex` | MIPS32r2 + PSP Allegrex + COP2 VFPU decoder and static Rust lifter |
| `crates/psp-hle` | PSP user-mode memory map (`0x08000000` RAM, `0x04000000` VRAM, `0x00010000` scratchpad), fast NID HLE dispatch, x86-64 Allegrex JIT (`jit_x64`) + interpreter fallback, Vulkan GPU rasterizer (`vulkan_raster`), geometry interpolation, HUD scaling, FMV/MPEG decoder, and mouse/weapon state samplers |
| `crates/mhp3rd-launcher` | `eframe`/`egui` desktop launcher, settings/mods/save manager, Recomp Lab, dedicated emulation worker thread, direct-to-menu fast boot, mouse camera/menu navigation, weapon HUD overlay, and `screens/` routing |

<details>
<summary><strong>View repository structure</strong></summary>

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
    │   │   ├── audio.rs                  # sceAudio hardware channels, mixer & Windows/Android audio output
    │   │   ├── atrac3.rs                 # Pure-Rust ATRAC3 (0x0270) decoder & sceAtrac3plus HLE
    │   │   ├── sas.rs                    # __sceSasCore 32-voice VAG ADPCM synthesizer & reverb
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
    │   │   ├── mpeg.rs                   # PSMF/MPEG video, ATRAC3+ stereo audio via libatrac, and VBlank pacing
    │   │   ├── character_save.rs         # Character creation & Memory Stick save automation
    │   │   ├── keyboard_prompts.rs       # Keyboard glyph prompt overrides (L/R/D-pad/face buttons)
    │   │   ├── mouse_camera.rs           # Live follow-camera pitch/yaw & gameplay detection
    │   │   ├── mouse_menu.rs             # Live menu detection & row/slot cue reader
    │   │   ├── weapon.rs                 # Live weapon class, gauge, mode & ammo state reader
    │   │   ├── savedata.rs               # Save directory & PARAM.SFO helpers
    │   │   ├── skill_descriptions.rs     # NPJB40001 improved Armor & Felyne skill descriptions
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

</details>

## Development

### Build & verify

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

---

## Author

- **kyooowe** — [GitHub (@kyooowe)](https://github.com/kyooowe)

## Credits

- **Capcom** — *Monster Hunter Portable 3rd* and *Monster Hunter Freedom Unite* (no game assets or copyrighted files are distributed in this repository)
- **Rust Ecosystem** — [`eframe` / `egui`](https://github.com/emilk/egui), [`wgpu`](https://github.com/gfx-rs/wgpu), [`gilrs`](https://gitlab.com/gilrs-project/gilrs), [`ab_glyph`](https://github.com/alexheretic/ab-glyph), [`image`](https://github.com/image-rs/image), [`serde`](https://serde.rs/), and [`rfd`](https://github.com/PolyMeilex/rfd)
- **PSP Homebrew & Emulation Community** — Allegrex, VFPU, KIRK, and PSP HLE/NID documentation

## License

This project is licensed under the **[MIT License](LICENSE)** — see the [LICENSE](LICENSE) file for details.
