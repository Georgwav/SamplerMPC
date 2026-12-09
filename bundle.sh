#!/bin/sh
# Builds SamplerMPC.app and SamplerMPC.dmg in target/, signed for this Mac only.
set -e
cd "$(dirname "$0")"
cargo build --release
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/SamplerMPC.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/samplermpc "$app/Contents/MacOS/SamplerMPC"
cp assets/icon/SamplerMPC.icns "$app/Contents/Resources/"
cp LICENSE "$app/Contents/Resources/LICENSE.txt"
# Every library inside, with its licence.
cargo metadata --format-version 1 --locked |
  python3 -c 'import json,sys
for p in sorted(json.load(sys.stdin)["packages"], key=lambda p: p["name"]):
    print(p["name"], p["version"], "-", p.get("license") or "see source", "-", p.get("repository") or "")' \
  > "$app/Contents/Resources/NOTICES.txt"
cat >> "$app/Contents/Resources/NOTICES.txt" <<'NOTE'
ONNX Runtime - MIT - https://github.com/microsoft/onnxruntime
Hybrid Transformer Demucs, by Meta - MIT - https://github.com/facebookresearch/demucs
  The splitter's network is built from its design. Its trained weights are fetched from
  the authors' own address on the first split and are not part of this app.
NOTE
cat assets/fonts/*-OFL.txt >> "$app/Contents/Resources/NOTICES.txt"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>SamplerMPC</string>
<key>CFBundleIdentifier</key><string>com.georgwav.samplermpc</string>
<key>CFBundleName</key><string>SamplerMPC</string>
<key>CFBundleDisplayName</key><string>SamplerMPC</string>
<key>CFBundleIconFile</key><string>SamplerMPC</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.music</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSMicrophoneUsageDescription</key><string>To sample from a microphone or an instrument.</string>
<key>NSHumanReadableCopyright</key><string>GPL-3.0-or-later</string>
</dict></plist>
PLIST
codesign --force --deep --sign - "$app"
rm -f target/SamplerMPC.dmg
staging=target/dmg
rm -rf "$staging" && mkdir -p "$staging"
cp -R "$app" "$staging/" && ln -s /Applications "$staging/Applications"
hdiutil create -quiet -volname SamplerMPC -srcfolder "$staging" -format UDZO target/SamplerMPC.dmg
rm -rf "$staging"
echo "target/SamplerMPC.dmg"
