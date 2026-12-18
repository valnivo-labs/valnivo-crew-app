#!/bin/sh
# Builds crew-hands (main.swift) for the app bundle: one file per target name Tauri looks for (Apple silicon, Intel, and both in one).
set -eu
cd "$(dirname "$0")"; out=../src-tauri/binaries; mkdir -p "$out"
for a in arm64:aarch64 x86_64:x86_64; do
  xcrun swiftc -O -parse-as-library -swift-version 5 -target "${a%%:*}-apple-macos14.0" main.swift -o "$out/crew-hands-${a##*:}-apple-darwin" &
done
wait
lipo -create "$out/crew-hands-aarch64-apple-darwin" "$out/crew-hands-x86_64-apple-darwin" -output "$out/crew-hands-universal-apple-darwin"
