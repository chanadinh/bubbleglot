#!/bin/sh
# Builds the Windows version on a Mac. Needs: brew install rustup mingw-w64
set -e
cd "$(dirname "$0")"
[ -d /opt/homebrew/opt/rustup/bin ] && PATH="/opt/homebrew/opt/rustup/bin:$PATH"
# Keep this computer's folder names out of the app.
export RUSTFLAGS="--remap-path-prefix=$HOME=/home"
cargo build --release --target x86_64-pc-windows-gnu
from="target/x86_64-pc-windows-gnu/release"
to="dist/Manga Translator for Windows"
rm -rf "$to"
mkdir -p "$to/fonts"
cp "$from/manga-translator.exe" "$to/Manga Translator.exe"
cp "$from/manga.exe" "$from/WebView2Loader.dll" windows/README.txt "$to/"
# The comic fonts named in fonts.json, from this Mac.
for font in "000SpinerRackBB-Normal.otf" "CCSpellcaster.ttf" "000 WildWords2 TB Italic.ttf" \
  "000CCBattleCryTB-Regular.otf" "000ZoinksiCiel-Regular.ttf" "000 CCMonologous [TeddyBear].ttf" \
  "MTO Wahroonga.ttf" "000MilkMustacheBB-Bold.otf" "000 Entrails BB [TeddyBear].ttf"; do
  cp "$HOME/Library/Fonts/$font" "$to/fonts/" || echo "missing font: $font"
done
(cd dist && rm -f "Manga Translator for Windows.zip" && zip -qr "Manga Translator for Windows.zip" "Manga Translator for Windows")
# For sharing: the fonts belong to their makers, so they stay out.
(cd dist && rm -f Manga-Translator-Windows.zip && zip -qr Manga-Translator-Windows.zip "Manga Translator for Windows" -x "*/fonts/*")
echo "Built $to"
