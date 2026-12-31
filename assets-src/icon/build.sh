#!/bin/sh
# Rebuilds the program's icons from the drawings beside this script.
#
#   assets-src/icon/build.sh
#
# Needs ImageMagick 7 (`magick`).

set -eu

src=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$src/../.." && pwd)
icons=$root/packaging/icons
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

draw() {
    magick -background none "$src/$1.svg" -filter Lanczos -resize "$2x$2" -strip "$3"
}

mkdir -p "$icons"
draw icon 1024 "$icons/icon.png"
for s in 256 64; do draw icon $s "$icons/icon-$s.png"; done
for s in 32 16; do draw small $s "$icons/icon-$s.png"; done
draw small 48 "$work/icon-48.png"
magick "$icons/icon-256.png" "$icons/icon-64.png" "$work/icon-48.png" "$icons/icon-32.png" "$icons/icon-16.png" "$icons/icon.ico"
echo "wrote $icons"
