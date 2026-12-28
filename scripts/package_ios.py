"""Build Stoat on an Apple Silicon Mac using Xcode, XcodeGen and Rust.

Install Rust targets once:
  rustup target add aarch64-apple-ios aarch64-apple-ios-sim
Run the full build:
  python3 scripts/package_ios.py
Run the native test suites on a disposable simulator:
  python3 scripts/package_ios.py test
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
XCODE = ROOT / "target/ios-package"
DIST = ROOT / "target/dist"
PROJECT = ROOT / "ios/Stoat.xcodeproj"
BASE = ["xcodebuild", "-quiet", "-project", PROJECT, "-scheme", "Stoat", "-derivedDataPath", XCODE]
if os.environ.get("CARGO_BUILD_JOBS", "").isdigit():
    BASE.extend(["-jobs", os.environ["CARGO_BUILD_JOBS"]])


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def generate():
    run("python3", ROOT / "ios/Scripts/assets.py")
    run("xcodegen", "generate", "--spec", ROOT / "ios/project.yml", "--quiet")


def build(sdk):
    simulator = sdk == "iphonesimulator"
    device = "iOS Simulator" if simulator else "iOS"
    sign = [] if simulator else ["CODE_SIGNING_ALLOWED=NO", "CODE_SIGNING_REQUIRED=NO"]
    # Keep Xcode's local object paths (OSO debug records) out of the app.
    run(*BASE, "-configuration", "Release", "-destination", "generic/platform=" + device,
        "-sdk", sdk, *sign, "OTHER_LDFLAGS=$(inherited) -Wl,-S",
        "DEBUG_INFORMATION_FORMAT=", "GCC_GENERATE_DEBUGGING_SYMBOLS=NO", "build")
    app = XCODE / "Build/Products" / ("Release-" + sdk) / "Stoat.app"
    run("plutil", "-lint", app / "Info.plist")
    run("xcrun", "lipo", "-verify_arch", "arm64", app / "Stoat")
    imports = subprocess.check_output(["xcrun", "otool", "-L", app / "Stoat"], text=True)
    for line in imports.splitlines()[1:]:
        library = line.strip().partition(" (compatibility")[0]
        if not library.startswith(("/usr/lib/", "/System/Library/", "@rpath/libswift")):
            raise RuntimeError("Unexpected iOS dynamic library: " + library)
    if simulator:
        run("codesign", "--verify", "--strict", app)
    elif (app / "embedded.mobileprovision").exists() or (app / "_CodeSignature").exists():
        raise RuntimeError("Expected an unsigned iPhone build")
    folder = DIST / "iOS" / ("Simulator" if simulator else "Device")
    folder.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder) as td:
        staging = Path(td)
        container = staging / "Payload"
        bundle = container / "Stoat.app"
        shutil.copytree(app, bundle, symlinks=True)
        if simulator:
            archive = staging / "Stoat-iOS-simulator-arm64.zip"
            run("ditto", "-c", "-k", "--norsrc", "--keepParent", bundle, archive)
        else:
            archive = staging / "Stoat-iOS-arm64-unsigned.ipa"
            run("ditto", "-c", "-k", "--norsrc", "--keepParent", container, archive)
        if (folder / bundle.name).exists():
            (folder / bundle.name).rename(staging / "previous.app")
        bundle.rename(folder / bundle.name)
        archive.replace(DIST / archive.name)
        print(DIST / archive.name)


def test():
    runtimes = json.loads(subprocess.check_output(["xcrun", "simctl", "list", "runtimes", "-j"]))
    runtime = next(r for r in reversed(runtimes["runtimes"])
                   if r["name"].startswith("iOS ") and r["isAvailable"] and
                   int(r["version"].split(".")[0]) >= 17)
    kind = "iPhone-16" if int(runtime["version"].split(".")[0]) >= 18 else "iPhone-15"
    simulator = subprocess.check_output([
        "xcrun", "simctl", "create", "Stoat tests",
        "com.apple.CoreSimulator.SimDeviceType." + kind, runtime["identifier"]
    ], text=True).strip()
    try:
        run("xcrun", "simctl", "boot", simulator)
        run("xcrun", "simctl", "bootstatus", simulator, "-b")
        run(*BASE, "-destination", "platform=iOS Simulator,id=" + simulator,
            "-parallel-testing-enabled", "NO", "-collect-test-diagnostics", "never", "test")
    finally:
        subprocess.run(["xcrun", "simctl", "shutdown", simulator], check=False)
        run("xcrun", "simctl", "delete", simulator)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["all", "project", "device", "simulator", "test"],
                        default="all", nargs="?")
    args = parser.parse_args()
    os.chdir(ROOT)
    generate()
    if args.mode in {"all", "simulator"}:
        build("iphonesimulator")
    if args.mode in {"all", "device"}:
        build("iphoneos")
    if args.mode == "test":
        test()


if __name__ == "__main__":
    main()
