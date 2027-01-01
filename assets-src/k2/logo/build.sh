#!/bin/sh
# Rebuilds K2's logo.
#
#   assets-src/k2/logo/build.sh
#
# Needs ImageMagick 7 (`magick`).

src=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$src/../../.." && pwd)
emblem=$src/emblem.jpg
text=K2 pointsize=220
font=$src/CinzelDecorative-700.ttf
logo=$root/mods/k2/modernui/Modern/logo.png
. "$root/assets-src/logo.sh"

echo "wrote $logo"
