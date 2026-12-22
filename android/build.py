"""Build a local Android debug APK with the SDK tools, NDK and Rust."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import zipfile

ROOT = Path(__file__).resolve().parent.parent
os.chdir(ROOT)
SDK = Path(os.environ["ANDROID_HOME"])
OUT = ROOT / "target/android"
OUT.mkdir(parents=True, exist_ok=True)
WIN = sys.platform == "win32"
HOST = "windows-x86_64" if WIN else "darwin-x86_64" if sys.platform == "darwin" else "linux-x86_64"
NDK = Path(os.environ.get("ANDROID_NDK_HOME") or sorted((SDK/"ndk").iterdir())[-1])
LLVM = NDK / "toolchains/llvm/prebuilt" / HOST / "bin"
TOOLS = SDK / "build-tools/36.0.0"
JAR = SDK / "platforms/android-36/android.jar"
TARGETS = {"arm64-v8a": "aarch64-linux-android", "x86_64": "x86_64-linux-android"}

def run(*args, **kwargs):
    subprocess.run([str(x) for x in args], check=True, **kwargs)

def native(abi, arch_profile="baseline", pgo_generate=None, pgo_use=None):
    triple = TARGETS[abi]
    key = triple.replace("-", "_")
    cc = str(LLVM / (triple+"26-clang"+(".cmd" if WIN else "")))
    env = os.environ.copy()
    env["CC_"+key] = cc
    env["AR_"+key] = str(LLVM / ("llvm-ar.exe" if WIN else "llvm-ar"))
    env["CARGO_TARGET_"+key.upper()+"_LINKER"] = cc
    rustflags = ["-C", "link-arg=-Wl,-z,max-page-size=16384"]
    if abi == "arm64-v8a" and arch_profile == "armv82":
        rustflags.extend(["-C", "target-feature=+fp16,+dotprod,+crc,+lse"])
    if pgo_generate:
        rustflags.extend(["-C", f"profile-generate={pgo_generate}"])
    elif pgo_use:
        rustflags.extend([
            "-C", f"profile-use={pgo_use}",
            "-C", "llvm-args=-pgo-warn-missing-function",
        ])
    env["CARGO_TARGET_"+key.upper()+"_RUSTFLAGS"] = " ".join(rustflags)
    run("cargo", "build", "--locked", "--lib", "--release", "-j", "6", "-p", "mhp3rd-launcher", "--target", triple, env=env)
    return ROOT/"target"/triple/"release/libunite.so"

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--abi", choices=TARGETS, default="arm64-v8a")
    parser.add_argument("--arch-profile", choices=("baseline", "armv82"), default="baseline")
    parser.add_argument("--pgo-generate", default=None, help="Directory for LLVM PGO raw profile output")
    parser.add_argument("--pgo-use", default=None, help="Path to merged .profdata file for PGO")
    args = parser.parse_args()
    if args.pgo_generate and args.pgo_use:
        parser.error("--pgo-generate and --pgo-use are mutually exclusive")
    lib = native(args.abi, args.arch_profile, args.pgo_generate, args.pgo_use)
    classes = OUT/"classes"
    classes.mkdir(exist_ok=True)
    run("javac", "-encoding", "UTF-8", "--release", "8", "-classpath", JAR, "-d", classes, "android/MainActivity.java")
    run(TOOLS/("d8.bat" if WIN else "d8"), "--lib", JAR, "--min-api", "26", "--output", OUT, *classes.rglob("*.class"))
    unsigned = OUT/"base.apk"
    run(TOOLS/"aapt2", "link", "-o", unsigned, "--manifest", "android/AndroidManifest.xml", "-I", JAR)
    with zipfile.ZipFile(unsigned, "a", compression=zipfile.ZIP_DEFLATED) as apk:
        apk.write(OUT/"classes.dex","classes.dex")
        apk.write("assets/fonts/vtc-goblin-hand/VTCinfo.txt", "assets/licenses/VTCinfo.txt")
        apk.write(lib, "lib/"+args.abi+"/libunite.so")
    aligned = OUT/"aligned.apk"
    run(TOOLS/"zipalign", "-f", "4", unsigned, aligned)
    key = OUT/"debug.keystore"
    if not key.exists():
        run("keytool", "-genkeypair", "-keystore", key, "-storepass", "android", "-keypass", "android",
            "-alias", "androiddebugkey", "-keyalg", "RSA", "-keysize", "2048", "-validity", "10000",
            "-dname", "CN=Android Debug,O=Android,C=US")
    suffix = "-v82" if (args.abi == "arm64-v8a" and args.arch_profile == "armv82") else ""
    apk = OUT/("MHP3rd-Unite-"+args.abi+suffix+"-debug.apk")
    signer = TOOLS/("apksigner.bat" if WIN else "apksigner")
    run(signer, "sign", "--ks", key, "--ks-pass", "pass:android", "--out", apk, aligned)
    run(signer, "verify", "--verbose", apk)
    print(apk)
