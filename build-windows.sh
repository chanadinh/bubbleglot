#!/bin/sh
# Builds the Windows version on a Mac. Needs: brew install rustup mingw-w64
set -e
cd "$(dirname "$0")"
[ -d /opt/homebrew/opt/rustup/bin ] && PATH="/opt/homebrew/opt/rustup/bin:$PATH"
# Keep this computer's folder names out of the app.
export RUSTFLAGS="--remap-path-prefix=$HOME=/home"
cargo build --release --target x86_64-pc-windows-gnu
from="target/x86_64-pc-windows-gnu/release"
to="dist/BubbleGlot for Windows"
rm -rf "$to"
mkdir -p "$to/fonts"
cp "$from/bubbleglot.exe" "$to/BubbleGlot.exe"
cp "$from/manga.exe" "$from/WebView2Loader.dll" windows/README.txt "fonts/Font license.txt" "$to/"
# The author's own comic fonts named in fonts.json, from this Mac. The free ones are in the app.
for font in "000SpinerRackBB-Normal.otf" "CCSpellcaster.ttf" "000 WildWords2 TB Italic.ttf" \
  "000CCBattleCryTB-Regular.otf" "000ZoinksiCiel-Regular.ttf" "000 CCMonologous [TeddyBear].ttf" \
  "MTO Wahroonga.ttf" "000MilkMustacheBB-Bold.otf" "000 Entrails BB [TeddyBear].ttf"; do
  # Elsewhere, such as on GitHub, there are none, and none are needed.
  [ ! -f "$HOME/Library/Fonts/$font" ] || cp "$HOME/Library/Fonts/$font" "$to/fonts/"
done
(cd dist && rm -f "BubbleGlot for Windows.zip" && zip -qr "BubbleGlot for Windows.zip" "BubbleGlot for Windows")
# For sharing: those fonts belong to their makers, so they stay out.
(cd dist && rm -f BubbleGlot-Windows.zip && zip -qr BubbleGlot-Windows.zip "BubbleGlot for Windows" -x "*/fonts/*")
echo "Built $to"
