# Builds a game's logo from its emblem artwork. Sourced by each game's logo/build.sh, which sets:
#
#   root    the repository
#   emblem  the 1024x1024 artwork, its centre disc left empty for the lettering
#   text    the lettering, font its face and pointsize its size
#   logo    where the logo goes
#
# Needs ImageMagick 7 (`magick`).

set -eu

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Lettering, with a soft drop shadow, centred on the emblem.
magick -background none -font "$font" -pointsize "$pointsize" -kerning 10 -fill '#e6e0c8' label:"$text" -trim +repage "$work/text.png"
magick "$work/text.png" -alpha extract -background black -alpha shape -channel A -evaluate multiply 0.35 +channel "$work/shadow.png"
# It shows only where the emblem is the centre disc's own colour, so figures
# reaching into the disc stay in front of it.
disc=$(magick "$emblem" -crop 40x40+492+492 -scale 1x1! -format '%[pixel:p{0,0}]' info:)
magick "$emblem" -blur 0x2 \( +clone -fill "$disc" -colorize 100 \) -compose difference -composite \
    -colorspace gray -threshold 5% -morphology open disk:3 -morphology close disk:6 -negate -blur 0x1 \
    -alpha copy "$work/clear.png"
magick -size 1024x1024 xc:none \( "$work/shadow.png" \) -gravity center -geometry +0+5 -composite \
    \( "$work/text.png" \) -gravity center -composite "$work/clear.png" -compose DstIn -composite "$work/lettering.png"
magick "$emblem" "$work/lettering.png" -composite -strip "$logo"
