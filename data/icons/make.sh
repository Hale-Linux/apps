#!/bin/sh
# Makes the icons for every theme and size: make.sh FOLDER. Sizes, widths and colours are those of brand; a test
# (crates/common/tests/icons.rs) fails when its tokens have other colours.
set -eu
out=$1
here=$(dirname "$0")

# theme folder size width text accent [follows]
draw() {
    style=
    text=$5 accent=$6
    if [ -n "${7:-}" ]; then
        style="<style type=\"text/css\" id=\"current-color-scheme\">.ColorScheme-Accent{color:$accent}.ColorScheme-Text{color:$text}</style>"
        text=currentColor accent=currentColor
    fi
    mkdir -p "$out/$1/$2"
    for icon in "$here"/*.svg.in; do
        name=${icon##*/}
        sed "s|@STYLE@|$style|; s|@SIZE@|$3|g; s|@WIDTH@|$4|; s|@TEXT@|$text|g; s|@ACCENT@|$accent|g" \
            "$icon" >"$out/$1/$2/${name%.in}"
    done
}

for kind in "16 1.95" "22 1.636" "32 1.275" "64 0.9"; do
    size=${kind% *} width=${kind#* }
    draw Hale "$size/apps" "$size" "$width" "#2A2723" "#92703E" follows
    draw Hale-dark "$size/apps" "$size" "$width" "#ECE9E3" "#C6A06A" follows
    # Nobody knows the ground here, so nothing is recoloured, and everything has the bronze of brand.
    draw hicolor "${size}x$size/apps" "$size" "$width" "#B08D57" "#B08D57"
done
draw hicolor scalable/apps 64 1.275 "#B08D57" "#B08D57"
