"""Build the native app and bundle the verified Herdr Core distribution.

Run 'python3 scripts/package.py macos' on a Mac, or 'python scripts/package.py
windows' in a Windows x64 MSVC environment. For cross builds of Windows, install
the x86_64-pc-windows-gnullvm Rust target and put LLVM-MinGW's bin on PATH.
"""

import argparse
import hashlib
import json
import os
import platform
import plistlib
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# From https://releases.herdr.dev/core/0.1.23/manifest.json
CORE = "0.1.23"
CHECKSUMS = {
    "macos-aarch64.tar.gz": "42627cb9328d181b80aaa82f64e4f404fd7df12f9f8c723269d7208d5ea76d09",
    "macos-x86_64.tar.gz": "e0fb56a1ed6209bfff082ad78344e2b5847fbe3122db55df355d5bbb4c2a8e33",
    "windows-x86_64.zip": "453e31fdb4827b087ae0e8e596e73882fe66be0d6c9e9d27afe4a90f8b31d723",
}


def run(*args):
    subprocess.run(args, check=True)


def herdr(staging, archive):
    name = "herdr-core-" + archive
    src = staging / name
    run("curl", "-fsSL", "--retry", "2", "--max-time", "120", "-o", src,
        f"https://releases.herdr.dev/core/{CORE}/{name}")
    if hashlib.sha256(src.read_bytes()).hexdigest() != CHECKSUMS[archive]:
        raise SystemExit(f"Herdr Core {CORE} checksum mismatch")
    unpacked = staging / "herdr"
    unpacked.mkdir()
    if archive.endswith(".zip"):
        with zipfile.ZipFile(src) as bundle:
            bundle.extractall(unpacked)
    else:
        run("tar", "-xzf", src, "-C", unpacked)
        run("codesign", "--verify", "--strict", "-R",
            '=identifier "dev.herdr.core" and anchor apple generic and certificate leaf[subject.OU] = "2W9652Q7QR"',
            unpacked / "Herdr Core.app")
    return unpacked


def licenses(dest, core, target):
    dest.mkdir()
    for source in [ROOT / "LICENSE", *(ROOT / "design/assets").glob("LICENSE-*.txt")]:
        shutil.copyfile(source, dest / source.name)
    shutil.copytree(core, dest / "herdr-core", ignore=shutil.ignore_patterns(
        "Herdr Core.app", "herdr-core", "herdr-core.exe", "conpty"))

    meta = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version=1", "--filter-platform", target]))
    with (dest / "Rust.txt").open("w", encoding="utf-8") as out:
        for pkg in sorted(meta["packages"], key=lambda p: (p["name"], p["version"])):
            if not pkg["source"]:
                continue
            name, version = pkg["name"], pkg["version"]
            directory = Path(pkg["manifest_path"]).parent
            print(f"\n{name} {version} | {pkg['license']} | https://crates.io/crates/{name}/{version}",
                  *pkg["authors"], sep="\n", file=out)
            if pkg["license"] == "MPL-2.0":
                print(f"Unmodified source: https://crates.io/api/v1/crates/{name}/{version}/download",
                      file=out)
            files = [f for f in directory.iterdir() if f.is_file() and
                     f.name.lower().startswith(("license", "licence", "notice", "copying"))]
            if name in ("epaint_default_fonts", "ratex-katex-fonts"):
                files.extend((directory / "fonts").glob("*.txt"))
            for path in sorted(files):
                out.write(path.read_text(encoding="utf-8", errors="replace") + "\n")
            if not files and pkg["license"] == "MIT":
                # Several Apple bindings omit the workspace's shared MIT license.
                authors = ", ".join(pkg["authors"]) or f"{name} contributors"
                mit = (ROOT / "LICENSE").read_text(encoding="utf-8").split("\n\n", 2)[2]
                out.write(f"MIT License\n\nCopyright (c) {authors}\n\n{mit}")
    return next(p["version"] for p in meta["packages"] if p["id"] == meta["resolve"]["root"])


def macos(staging, dist, target):
    arm = target.startswith("aarch64-")
    arch = "aarch64" if arm else "x86_64"
    core = herdr(staging, f"macos-{arch}.tar.gz")
    app = staging / "Stoat.app"
    contents = app / "Contents"
    resources = contents / "Resources"
    resources.mkdir(parents=True)
    (contents / "MacOS").mkdir()
    (contents / "Helpers").mkdir()
    shutil.copy2(dist.parent / "release/stoat", contents / "MacOS/Stoat")
    shutil.copy2("assets/logo/macos/stoat.icns", resources)
    shutil.copytree(core / "Herdr Core.app", contents / "Helpers/Herdr Core.app", symlinks=True)
    # Core checks the inode of its terminal holder. Replacing an identical
    # executable can strand an already running server on the next launch.
    helper = Path("Contents/Helpers/Herdr Core.app/Contents/MacOS/herdr-core")
    previous = dist / app.name / helper
    fresh = app / helper
    if (previous.is_file() and not previous.is_symlink()
            and previous.stat().st_mode == fresh.stat().st_mode
            and previous.read_bytes() == fresh.read_bytes()):
        shared = staging / "same-core"
        os.link(previous, shared)
        shared.replace(fresh)
    version = licenses(resources / "Licenses", core, target)
    info = dict(
        CFBundleName="Stoat", CFBundleExecutable="Stoat",
        CFBundleIdentifier="com.ruiiiovo.stoat", CFBundlePackageType="APPL",
        CFBundleShortVersionString=version, CFBundleVersion=version,
        CFBundleIconFile="stoat.icns", LSMinimumSystemVersion="11.0",
        NSHighResolutionCapable=True, CFBundleDevelopmentRegion="en",
        NSLocalNetworkUsageDescription="Connect an authorized phone to Stoat terminals on this Mac.",
        CFBundleLocalizations=["en", "zh-Hans"], NSPrincipalClass="NSApplication",
    )
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    for language, text in [("en", info["NSLocalNetworkUsageDescription"]),
                           ("zh-Hans", "允许已授权的手机在局域网内连接此 Mac 上的 Stoat 终端。")]:
        localized = resources / f"{language}.lproj"
        localized.mkdir()
        (localized / "InfoPlist.strings").write_text(
            f'"NSLocalNetworkUsageDescription" = "{text}";\n', encoding="utf-8")
    # Sign the outer app only. Keep Herdr's original Developer ID signature.
    identity = os.environ.get("STOAT_MACOS_SIGN_IDENTITY") or "-"
    run("codesign", "--force", "--sign", identity, app)
    run("codesign", "--verify", "--deep", "--strict", app)
    name = "Stoat-macOS-" + ("arm64" if arm else "x64") + ".zip"
    run("ditto", "-c", "-k", "--norsrc", "--keepParent", app, staging / name)
    if (dist / app.name).exists():
        (dist / app.name).rename(staging / "previous.app")
    app.rename(dist / app.name)
    return name


def windows(staging, dist, target):
    core = herdr(staging, "windows-x86_64.zip")
    folder = staging / "Stoat"
    folder.mkdir()
    shutil.copyfile(dist.parent / target / "release/stoat.exe", folder / "Stoat.exe")
    shutil.copyfile(core / "herdr-core.exe", folder / "herdr-core.exe")
    shutil.copytree(core / "conpty", folder / "conpty")
    licenses(folder / "Licenses", core, target)
    if target.endswith("gnullvm"):
        linker = shutil.which(os.environ["CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER"])
        llvm_license = Path(linker).parent.parent / "LICENSE.TXT"
        if llvm_license.is_file():
            shutil.copyfile(llvm_license, folder / "Licenses/LLVM.txt")
    name = "Stoat-Windows-x64.zip"
    shutil.make_archive(str(staging / name[:-4]), "zip", staging, folder.name)
    return name


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=["macos", "windows"])
    args = parser.parse_args()
    os.chdir(ROOT)
    os.environ["STOAT_BUNDLED_CORE"] = CORE
    if (ROOT / ".git").exists() and shutil.which("git"):
        revision = subprocess.run(
            ["git", "describe", "--always", "--dirty", "--exclude", "*"],
            capture_output=True, text=True)
        if revision.returncode == 0:
            os.environ["STOAT_BUILD_REVISION"] = revision.stdout.strip()
    dist = Path(os.environ.get("CARGO_TARGET_DIR", "target")).resolve() / "dist"
    dist.mkdir(parents=True, exist_ok=True)
    if args.platform == "macos":
        if platform.system() != "Darwin":
            parser.error("macOS packaging requires a Mac")
        target = subprocess.check_output(["rustc", "-vV"], text=True).split("host: ")[1].splitlines()[0]
        run(sys.executable, ROOT / "scripts/release_cargo.py", target, "build", "--release", "--locked")
        pack = macos
    else:
        if sys.platform == "win32":
            target = "x86_64-pc-windows-msvc"
        else:
            target = "x86_64-pc-windows-gnullvm"
            os.environ.setdefault("CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER", "x86_64-w64-mingw32-clang")
            os.environ.setdefault("WINDRES", "x86_64-w64-mingw32-windres")
        # Include the unwinder in the portable executable. LLVM-MinGW normally
        # imports libunwind.dll, which a clean Windows installation lacks.
        run(sys.executable, ROOT / "scripts/release_cargo.py", target,
            "rustc", "--release", "--locked", "--target", target,
            "--bin", "stoat", "--", "-C", "target-feature=+crt-static")
        pack = windows
    with tempfile.TemporaryDirectory(dir=dist) as temp:
        staging = Path(temp)
        name = pack(staging, dist, target)
        (staging / name).replace(dist / name)
        print(dist / name)


if __name__ == "__main__":
    main()
