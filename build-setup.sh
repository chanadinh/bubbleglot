#!/bin/sh
# Makes the Windows installers from the folder that build-windows.sh made. Needs: brew install makensis
set -e
export LC_ALL=en_US.UTF-8 # makensis crashes without a language
cd "$(dirname "$0")"
from="dist/BubbleGlot for Windows"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
setup() { makensis -V2 -NOCD -INPUTCHARSET UTF8 "-DVERSION=$version" "-DFROM=$from" "$@" windows/installer.nsi; }

setup "-DOUT=dist/BubbleGlot-Setup.exe"

# With the comic fonts, for your own PCs only: the fonts belong to their makers.
if [ -n "$(ls "$from/fonts" 2>/dev/null)" ]; then
  list=$(mktemp)
  ls "$from/fonts" | sed 's/.*/Delete "$INSTDIR\\fonts\\&"/' > "$list"
  setup "-DFONTS=$list" "-DOUT=dist/BubbleGlot Setup with fonts.exe"
  rm "$list"
fi
ls -l dist/*etup*.exe
