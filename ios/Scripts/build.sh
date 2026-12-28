#!/bin/sh
set -eu
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
cd "$SRCROOT/.."
python3 ios/Scripts/assets.py
case "$PLATFORM_NAME" in
    iphoneos) rust_target=aarch64-apple-ios ;;
    iphonesimulator) rust_target=aarch64-apple-ios-sim ;;
    *) echo "Unsupported platform $PLATFORM_NAME" >&2; exit 1 ;;
esac
if [ "$CONFIGURATION" = "Release" ]; then
    profile=release
else
    profile=dev
fi
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR="$PWD/target"
set -- build --locked -p stoat-mobile --lib --target "$rust_target" --profile "$profile"
if [ "$profile" = "release" ]; then
    exec python3 scripts/release_cargo.py "$rust_target" "$@"
fi
exec cargo "$@"
