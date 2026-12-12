#!/bin/bash
set -eu
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="$PWD/target"
cargo build --locked --release --features desktop --example cubes
app="$CARGO_TARGET_DIR/ELF-MN1 Cubes.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Helpers"
cp examples/macos/Info.plist "$app/Contents/Info.plist"
cp "$CARGO_TARGET_DIR/release/examples/cubes" "$app/Contents/Helpers/cubes"
swiftc -module-cache-path "$CARGO_TARGET_DIR/swift-modules" -O examples/macos/main.swift -o "$app/Contents/MacOS/Picker"
codesign --force --sign - "$app/Contents/Helpers/cubes"
codesign --force --sign - "$app"
codesign --verify --strict --deep "$app"
"$app/Contents/MacOS/Picker" --self-test
printf 'Built %s\n' "$app"
