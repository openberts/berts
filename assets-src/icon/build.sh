#!/bin/sh
# Rebuilds the program's icons from the drawings beside this script.
#
#   assets-src/icon/build.sh
#
# Needs ImageMagick 7 (`magick`), and macOS for its `iconutil`.

set -eu

src=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$src/../.." && pwd)
icons=$root/packaging/icons
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# At 8 bits a channel, which is all a window's icon can have.
draw() {
    magick -background none "$src/$1.svg" -filter Lanczos -resize "$2x$2" -strip "PNG32:$3"
}

mkdir -p "$icons"
draw icon 1024 "$icons/icon.png"
for s in 256 64; do draw icon $s "$icons/icon-$s.png"; done
for s in 32 16; do draw small $s "$icons/icon-$s.png"; done
draw small 48 "$work/icon-48.png"
magick "$icons/icon-256.png" "$icons/icon-64.png" "$work/icon-48.png" "$icons/icon-32.png" "$icons/icon-16.png" "$icons/icon.ico"

# macOS draws an icon's shape inside a margin, 824 of its 1024 pixels wide.
set=$work/icon.iconset
mkdir "$set"
mac() {
    magick -background none "$src/$1.svg" -filter Lanczos -resize "$(($2 * 824 / 1024))x" \
        -gravity center -extent "$2x$2" -strip "$set/icon_$3.png"
}
mac small 16 16x16
mac small 32 16x16@2x
mac small 32 32x32
mac icon 64 32x32@2x
for s in 128 256 512; do
    mac icon $s "${s}x$s"
    mac icon $((s * 2)) "${s}x$s@2x"
done
iconutil --convert icns --output "$icons/icon.icns" "$set"
echo "wrote $icons"
