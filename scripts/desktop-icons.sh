#!/bin/sh
# Make the desktop application's icons from apps/desktop/src-tauri/icons/icon.svg.
# Run it after changing the SVG, with apps/desktop's npm packages installed.
#
# `tauri icon` makes every size from the one SVG, and also android/ and ios/
# folders this application does not ship, so it writes to a scratch folder and
# only the files already in icons/ are copied back.
#
# **icon.ico is made from the tile alone.** The SVG's tile covers 100 to 924 of
# its 1024 canvas, which is macOS's grid: the margin is where macOS draws the
# icon's shadow. Windows draws no shadow, and the icons beside it on the
# taskbar fill their square, so a padded tile was 19 px wide among neighbours
# of 24. The .ico is the only file Windows reads (the program's own icon, the
# window's and the taskbar's, the installers'), so it is made from a copy of
# the SVG whose viewBox is cropped to the tile.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
desktop="$root/apps/desktop"
icons="$desktop/src-tauri/icons"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# `tauri icon` lists every file it writes; only a failure is worth showing.
tauri_icon() {
    (cd "$desktop" && npm run --silent tauri -- icon "$1" -o "$2") >"$tmp/log" 2>&1 || {
        cat "$tmp/log" >&2
        exit 1
    }
}

tauri_icon "$icons/icon.svg" "$tmp/all"
for f in "$icons"/*; do
    name=$(basename "$f")
    [ "$name" = icon.svg ] && continue
    cp "$tmp/all/$name" "$f"
done

tile=$(sed -n 's/.*<rect id="tile" x="\([0-9.]*\)" y="\([0-9.]*\)" width="\([0-9.]*\)" height="\([0-9.]*\)".*/\1 \2 \3 \4/p' "$icons/icon.svg")
if [ -z "$tile" ]; then
    echo "desktop-icons.sh: no <rect id=\"tile\" x y width height> in icon.svg" >&2
    exit 1
fi
sed "s/viewBox=\"[^\"]*\"/viewBox=\"$tile\"/" "$icons/icon.svg" >"$tmp/windows.svg"
tauri_icon "$tmp/windows.svg" "$tmp/windows"
cp "$tmp/windows/icon.ico" "$icons/icon.ico"
