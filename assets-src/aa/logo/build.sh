#!/bin/sh
# Rebuilds AA's logo and app icons.
#
#   assets-src/aa/logo/build.sh
#
# Needs ImageMagick 7 (`magick`).

src=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$src/../../.." && pwd)
emblem=$src/emblem.jpg
text=AA pointsize=280
font=$root/data/Fonts/TrueType/BigShouldersStencilDisplay-800.ttf
outer=452 inner=230
logo=$root/mods/aa/modernui/Modern/logo.png
icons=$root/packaging/aa/icons
. "$root/assets-src/logo.sh"

echo "wrote $logo and $icons"
