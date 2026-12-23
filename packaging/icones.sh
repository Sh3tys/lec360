#!/bin/sh
# Refait les images de l'icône à partir de son dessin, lec360.svg.
set -e
cd "$(dirname "$0")"
rsvg-convert -w 256 lec360.svg -o lec360.png
# macOS veut une marge : 824 points dessinés sur 1024.
sed 's/viewBox="[^"]*"/viewBox="-16.15 -16.15 288.3 288.3"/' lec360.svg |
    rsvg-convert -w 1024 -o macos/lec360.png
