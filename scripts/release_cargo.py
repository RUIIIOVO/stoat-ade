"""Run a release Cargo command without embedding the builder's local directories."""
import os
from pathlib import Path
import subprocess
import sys


def release_env(target, source):
    env = source.copy()
    # Honor Cargo's environment precedence. Encoded flags keep directory names
    # with spaces and caller-supplied argument boundaries intact.
    target_flags = "CARGO_TARGET_" + target.upper().replace("-", "_") + "_RUSTFLAGS"
    if "CARGO_ENCODED_RUSTFLAGS" in env:
        flags = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
    else:
        raw = env.get("RUSTFLAGS", env.get(target_flags, env.get("CARGO_BUILD_RUSTFLAGS", "")))
        flags = raw.split(" ")

    root = Path(__file__).resolve().parents[1]
    home = Path.home()
    paths = [(home, "/build"), (root, "/build/stoat")]
    for key in ("CARGO_HOME", "RUSTUP_HOME", "CARGO_TARGET_DIR"):
        if env.get(key):
            paths.append((Path(env[key]).resolve(), "/build/" + key.lower()))
    remaps = []
    covered = []
    for path, alias in paths:
        if path == path.parent or any(path.is_relative_to(parent) for parent in covered):
            continue
        remaps.append(f"--remap-path-prefix={path}={alias}")
        covered.append(path)
    if target.endswith("-linux-android"):
        flags.extend(["-C", "link-arg=-Wl,-z,max-page-size=16384"])
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(remaps + [flag for flag in flags if flag])
    return env


if __name__ == "__main__":
    triple, *arguments = sys.argv[1:]
    raise SystemExit(subprocess.run(["cargo", *arguments], env=release_env(triple, os.environ)).returncode)
