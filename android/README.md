# Android launcher

The APK targets Android 8.0 (API 26) and newer. Use the ARM64 build on a 64-bit Android phone. The x86_64 build is for emulator testing. Both are local debug builds.

## First launch

1. Install the APK and open MHP3rd Unite in landscape.
2. Tap **Select ISO/CSO** and choose your own disc image. The app copies it to private storage, so allow room for another copy of the file.
3. Tap **Extract System** and wait for completion, then tap **Play**. Repeat extraction if you change disc images.
4. To bring over a save, open **Saves** and choose a single save slot folder that contains PARAM.SFO or MHP3RD.BIN.runtime. Import leaves existing slots intact. Export your saves before uninstalling or clearing app data.

The launcher keeps the desktop tabs except **Controls**. The game runs in the same window. **Dev Play** requires a compatible NPJB40001 image and saved hunter. It uses a disposable copy of the save.

## Touch controls

The [Yakumo touch layout](https://github.com/TeamGDB/Yakumo/blob/HEAD/profiles/mhp3rd/host/input/touch_action.cpp) informed the thumb positions, action groups, and swipe behavior. Unite draws its own controls.

- Drag the lower-left stick to move. Use the directional pad above it for menus.
- Hold L for the item selector. Use the right-side face buttons and R for actions. The paired symbols send both inputs together.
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
