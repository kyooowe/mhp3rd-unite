# Android launcher

The APK targets Android 8.0 (API 26) and newer. Use the ARM64 build on a 64-bit Android phone. The x86_64 build is for emulator testing. Both are local debug builds.

## First launch

1. Install the APK and open MHP3rd Unite in landscape.
2. Tap **Select game** and choose your own disc image. The app copies it to private storage, so allow room for another copy of the file.
3. Tap **Extract system**. When the button changes to **Play**, tap it to start. Use **Game files** to switch discs, repeat extraction after changing images, or cache DATA.BIN.
4. To bring over a save, open **Saves** and choose a single save slot folder that contains PARAM.SFO or MHP3RD.BIN.runtime. Import leaves existing slots intact. Export your saves before uninstalling or clearing app data.

Use the left navigation rail to open Graphics, Controls, Saves, Mods, Online or Lab. The Graphics and Save slots shortcuts on Home open the same settings. Open **Controls** to preview and adjust the size (60?125%) and opacity (10?100%) of the in-game touch controls. Changes save automatically. **Reset to defaults** restores 100% size and 82% opacity. The game runs in the same window. **Dev Play** opens the Amatsu quest with full buffs using a disposable copy of your hunter. Tap it on Home to select an NPJB40001 image, then tap again to extract if needed. Create a hunter in Play or import the ULJM05800 folder containing MHP3RD.BIN.runtime via Saves. Once ready, tap Dev Play to start the quest.

## Touch controls

The [Yakumo touch layout](https://github.com/TeamGDB/Yakumo/blob/HEAD/profiles/mhp3rd/host/input/touch_action.cpp) informed the thumb positions, action groups, and swipe behavior. Unite draws its own controls.

- Drag the lower-left stick to move.
- While seated in the hot spring, tap **Gestures** to cycle through the seven gesture inputs or **Stand Up** to leave the bath. These two pixel buttons replace the original shortcut strip.
- Touch controls disappear during loading. Movies and detected monster entrances show only **Skip** in the upper right. Skip sends the game's Select input during monster entrances and keeps rendering the transition.
- In a quest, press **Basic Attack** to draw or attack. With your weapon drawn, tap once for Sword & Shield Rising Slash or Guard Slash, Great Sword Kick, Lance Counter or Dash Attack, and Gunlance Reload or Wyvern's Fire. The game raises the shield first when needed. Keep the button held for a sustained input such as charging or guarding. Moving your finger after pressing never switches attacks.
- Weapon attacks use the equipped weapon icon from your game’s quest HUD. Gold sweeps distinguish secondary and combined attacks, and circular arrows mark Switch Axe Morph. Guard, Aim, Reload, Sheathe, Evade, Sprint and Interact use the red weapon palette. Gold attack accents use pixel art even while the weapon texture loads. The original vector buttons remain available while the HUD loads or if the sprite is unavailable.
- During a melee attack, a quick tap just before a valid follow-up opens can chain into that move. Only one tap is remembered for up to ten emulated frames. Evading, guarding or opening a menu cancels it. Ranged attacks keep their original timing.
- Sheathe disappears when the weapon is put away. Drag the bottom-center item wheel left or right and release to select the next or previous item directly. The compact wheel previews two items on each side, wrapping around the pouch. Adjust its size from 75% to 100% in Graphics. Tap the center to use the selected item. A drawn weapon is automatically sheathed first. The upper action changes with the weapon and stance, for example Sprint, Guard, Spirit, Charge or Aim. Drawn bowguns have separate Fire and Reload buttons. With Sword & Shield drawn, hold Guard and tap Sheathe to use an item.
- In menus and dialogs, use the pixelated directional **arrows**, **Confirm**, and **Cancel** buttons (or tap directly on the screen) to navigate, select, or go back.
- Open **Controls > Move & resize** or tap the preview. Pick any weapon in **Controls** or the editor toolbar to preview its synced pixelated weapon logo and customize its attack button placement and size independently from the other weapons. Drag a control to move it, or choose it from the list and adjust **Size** from 60% to 160% of the global size. Use **Move down** or **Move up** to uncover buttons behind the toolbar, and switch between **Drawn** and **Sheathed** to check positions. Changes save on release. **Reset button** restores one control, **Reset weapon** restores the active weapon's attack layout, and **Reset all** restores the entire layout. Tap **Done** to return.
- Swipe the empty middle area to move the camera. Fingers can independently control movement, camera and actions.
- In a hunt, tap a monster badge at the upper right to select it. The camera turns smoothly toward the monster. Swipe to interrupt the turn, or tap the crosshair to recenter. Tap the same badge again to deselect, or tap another to switch. Only living large monsters in your area appear.
- **Graphics → Weapon status** controls gauges and ammo counts. The touch attack buttons work with weapon status on or off.
- Under **Controls**, switch on **Follow selected monster** for continuous tracking. Swiping pauses tracking briefly. Tap the crosshair to resume immediately. Turn off **Target camera** to hide the badges.
- The **Option** button sits near the bottom left. Tap **Exit** twice within two seconds to return to the launcher. Save in-game first.
- Opening **Option** hides the gear. In the quest menu, the pixel antenna sends **Beacon**. It sits beside **Cancel** and **Confirm** in place of the Map Zoom / Beacon prompt strip.

## Build

Install Python 3, Rust, a JDK with javac and keytool on PATH, Android SDK platform 36, Build Tools 36.0.0 and NDK r27 or newer. Set ANDROID_HOME to the SDK directory. Set ANDROID_NDK_HOME to select a specific NDK.

From the repository root, run the following commands.

```sh
rustup target add aarch64-linux-android
python android/build.py
```

For the emulator, use the following commands.

```sh
rustup target add x86_64-linux-android
python android/build.py --abi x86_64
```

The script signs and verifies the APK in `target/android/`. It generates a local debug key on the first run. Keep that key for subsequent test updates. Use separate release signing before distribution. Game files and saves are excluded.

## Quest shortcuts

- Stand still with your weapon sheathed and hold **Interact** to gather, mine or carve repeatedly. Keep holding through the animation. Releasing the button stops the next action.
- In an offline hunt, **Skip** appears at the top center during the return countdown. Tap it after carving to proceed to the normal quest finish and rewards. Ad-Hoc mode disables this shortcut.

## Android performance

ARM64 uses the JIT with interpreter fallback. On compatible devices the launcher and renderer share a Vulkan device. The launcher falls back to OpenGL ES if Vulkan initialization fails. Android video decoding uses MediaCodec for planar YUV420 and NV12 output.

New installations choose a preset using the reported chipset, RAM and supported display rates. Existing installations keep their saved resolution and FPS target. Tap **Graphics ? Use device preset** to apply the recommendations again. The preset leaves the Vulkan switches alone.

| Device tier | Maximum internal resolution | Presentation target |
| --- | --- | --- |
| Low memory or recognized entry-level chipset | 1? | 60 FPS |
| Standard | 2? | Up to 90 FPS |
| Recognized high-end Snapdragon with sufficient RAM | 3? | Up to 120 FPS |

The 60, 90 and 120 FPS modes interpolate between game frames and preserve normal gameplay speed. The display can decline a refresh-rate request. Enable **Performance overlay** to check actual frame delivery in a hunt.

- **Half-resolution interpolation** halves the scale of generated frames, rounding up to a whole multiple of 480?272. Source frames keep their own resolution.
- **Adaptive resolution** adjusts source resolution to the emulation budget and reduces interpolation work after sustained missed frames. Repeated menu repaints do not count as new frames.
- **Thermal scaling** reduces work at moderate heat, caps presentation at 60 FPS at severe heat and 30 FPS at critical heat, and waits ten seconds before relaxing limits. This needs Android 10 or newer for thermal status.
- Vulkan pipeline data is saved in private app storage on orderly renderer shutdown when the driver supports caching. Disc reads use bounded read-ahead hints after sequential accesses.
