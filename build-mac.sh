#!/bin/sh
# Builds "Manga Translator.app" for this Mac.
set -e
cd "$(dirname "$0")"
[ -d /opt/homebrew/opt/rustup/bin ] && PATH="/opt/homebrew/opt/rustup/bin:$PATH"
# Keep this computer's folder names out of the app.
export RUSTFLAGS="--remap-path-prefix=$HOME=/home"
cargo build --release
app="dist/Manga Translator.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/manga-translator "$app/Contents/MacOS/"
cp icons/icon.icns "$app/Contents/Resources/"
cat > "$app/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>local.mangatranslator</string>
<key>CFBundleName</key><string>Manga Translator</string>
<key>CFBundleExecutable</key><string>manga-translator</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
codesign --force --sign - "$app"
(cd dist && rm -f Manga-Translator-Mac.zip && ditto -c -k --keepParent "Manga Translator.app" Manga-Translator-Mac.zip)
echo "Built $app"
