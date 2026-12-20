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

- Drag the lower-left stick to move. Use the directional pad above it for menus.
- Hold L for the item selector. In a quest, press **Basic Attack** to draw or attack. Each button sends its command immediately. Keep the button held for a sustained input such as charging or guarding. Moving your finger after pressing never switches attacks.
- The upper action changes with the weapon and stance, for example Sprint, Guard, Spirit, Charge or Aim. Drawn bowguns have separate Fire and Reload buttons. With Sword & Shield drawn, hold Guard and tap Sheathe to use an item. Menus retain their original face buttons.
- In **Controls ? Combos**, choose a slot from 1 to 10 and tap the buttons to combine. For example, select 1, R, Triangle and Circle to create C1. Each assigned slot appears in combat and presses the selected buttons simultaneously. Use **Clear slot** to remove it.
- In **Controls ? Layout**, drag any button or tap it and adjust its individual size (60?160% of the global size). Reset a button or the whole layout without clearing combos. Changes save when you release the control.
- Swipe the empty middle area to move the camera. Fingers can independently control movement, camera and actions.
- Start and Select sit near the bottom left. Tap **Exit** twice within two seconds to return to the launcher. Save in-game first.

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

Android uses the CPU interpreter and starts at 30 FPS with 2x internal resolution. The launcher uses OpenGL ES. Game rendering can use Vulkan on compatible ARM64 devices. Android video decoding uses MediaCodec for planar YUV420 and NV12 output. Actual frame rates and video compatibility depend on the device.
