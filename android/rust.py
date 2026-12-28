"""Build the JNI libraries with the workspace's locked Rust dependencies."""
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TRIPLES = {"arm64-v8a": "aarch64-linux-android", "x86_64": "x86_64-linux-android"}
HOST = {"Darwin": "darwin", "Linux": "linux", "Windows": "windows"}[platform.system()]


def build(ndk: Path, output: Path, abis: list[str]):
    tools = ndk / "toolchains" / "llvm" / "prebuilt" / (HOST + "-x86_64") / "bin"
    if not tools.is_dir():
        raise SystemExit(f"Missing Android NDK toolchain at {tools}. Set ANDROID_NDK_HOME.")
    if not abis or not set(abis).issubset(TRIPLES):
        raise SystemExit(f"Expected one or more Android ABIs from {list(TRIPLES)}")
    for abi, triple in TRIPLES.items():
        dest = output / abi
        if abi not in abis:
            (dest / "libstoat_mobile.so").unlink(missing_ok=True)
            continue
        env = os.environ.copy()
        cc = str(tools / (triple + "26-clang" + (".cmd" if HOST == "windows" else "")))
        key = triple.replace("-", "_")
        env["CC_" + key] = cc
        env["CXX_" + key] = cc.replace("26-clang", "26-clang++")
        env["AR_" + key] = str(tools / "llvm-ar")
        env["CARGO_TARGET_" + key.upper() + "_LINKER"] = cc
        env["CARGO_TARGET_" + key.upper() + "_RUSTFLAGS"] = "-C link-arg=-Wl,-z,max-page-size=16384"
        subprocess.run(["cargo", "build", "-p", "stoat-mobile", "--lib", "--locked", "--release",
                        "--jobs", "1", "--target", triple, "--target-dir", ROOT / "target"], cwd=ROOT, env=env, check=True)
        dest.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / "target" / triple / "release" / "libstoat_mobile.so", dest)


if __name__ == "__main__":
    build(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3].split(","))
