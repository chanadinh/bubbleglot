#!/bin/sh
# Puts dist/Manga Translator.app in an installer: dist/Manga-Translator-Mac.dmg
set -e
cd "$(dirname "$0")"
tools="target/dmg-tools"
[ -x "$tools/bin/dmgbuild" ] || { python3 -m venv "$tools" && "$tools/bin/pip" install -q dmgbuild==2.0.0; }
rm -f dist/Manga-Translator-Mac.dmg
"$tools/bin/dmgbuild" -s mac/dmg.py "Manga Translator" dist/Manga-Translator-Mac.dmg
codesign --sign - dist/Manga-Translator-Mac.dmg
echo "Built dist/Manga-Translator-Mac.dmg"
