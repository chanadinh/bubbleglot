#!/bin/sh
# Puts dist/BubbleGlot.app in an installer: dist/BubbleGlot-Mac.dmg
set -e
cd "$(dirname "$0")"
tools="target/dmg-tools"
[ -x "$tools/bin/dmgbuild" ] || { python3 -m venv "$tools" && "$tools/bin/pip" install -q dmgbuild==2.0.0; }
rm -f dist/BubbleGlot-Mac.dmg
"$tools/bin/dmgbuild" -s mac/dmg.py "BubbleGlot" dist/BubbleGlot-Mac.dmg
codesign --sign - dist/BubbleGlot-Mac.dmg
echo "Built dist/BubbleGlot-Mac.dmg"
