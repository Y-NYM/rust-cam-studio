#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ "$(uname -s)" != Darwin ]]; then echo 'Run this native build script on macOS with Xcode Command Line Tools and Rust installed.' >&2; exit 1; fi
export MACOSX_DEPLOYMENT_TARGET=11.0
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --locked --bin dazzcam --target aarch64-apple-darwin
cargo build --release --locked --bin dazzcam --target x86_64-apple-darwin
app="dist/macos/Rust Cam Studio.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create target/aarch64-apple-darwin/release/dazzcam target/x86_64-apple-darwin/release/dazzcam -output "$app/Contents/MacOS/RustCamStudio"
cp desktop/Info.plist "$app/Contents/Info.plist"
cp desktop/RustCam.icns "$app/Contents/Resources/RustCam.icns"
chmod 755 "$app/Contents/MacOS/RustCamStudio"
codesign --force --deep --sign - "$app"
ditto -c -k --sequesterRsrc --keepParent "$app" "dist/macos/RustCam-Studio-macOS-universal.zip"
echo "Built: $app"
