#!/bin/bash
# Fabrique target/macos/lec360-macos.zip sur un Mac Apple Silicon, avec Homebrew et Rust :
# packaging/macos/app.sh ; ou seulement la bibliothèque mpv, pour les tests : packaging/macos/app.sh mpv
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$PWD/target/macos
mkdir -p "$out"
export LIBRARY_PATH=$out/mpv/lib MACOSX_DEPLOYMENT_TARGET=15.0

brew install --quiet ffmpeg libass libplacebo meson ninja pkgconf dylibbundler

# Le mpv de Homebrew emporterait Python et Vulkan : lec360 n'a besoin que de lire et de dessiner.
version=0.42.0
if [ ! -e "$out/mpv/lib/libmpv.dylib" ]; then
    curl -sSfL -o "$out/mpv.tar.gz" "https://github.com/mpv-player/mpv/archive/refs/tags/v$version.tar.gz"
    echo "bcfebbfa2b65a6d88dc97ea18117831072373e38b5785a2afb874ed4df5070dd  $out/mpv.tar.gz" | shasum -a 256 -c -
    tar xzf "$out/mpv.tar.gz" -C "$out"
    meson setup "$out/mpv-build" "$out/mpv-$version" --prefix="$out/mpv" --libdir=lib \
        --buildtype=release --auto-features=disabled -Dcplayer=false -Dlibmpv=true \
        -Dplain-gl=enabled -Dcoreaudio=enabled
    meson install -C "$out/mpv-build" --quiet
fi
[ "${1:-}" = mpv ] && exit

cargo build --release --locked

app=$out/lec360.app/Contents
rm -rf "$out/lec360.app"
mkdir -p "$app"/{MacOS,Frameworks,Resources/licences}
cp target/release/lec360 "$(brew --prefix)"/bin/{ffmpeg,ffprobe} "$app/MacOS"
chmod u+w "$app"/MacOS/*
number=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sed "s/VERSION/$number/" packaging/macos/Info.plist >"$app/Info.plist"

icons=$out/lec360.iconset
mkdir -p "$icons"
for size in 16 32 128 256 512; do
    sips -z $size $size packaging/macos/lec360.png --out "$icons/icon_${size}x$size.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) packaging/macos/lec360.png --out "$icons/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Resources/lec360.icns"

dylibbundler -cd -of -b -x "$app/MacOS/lec360" -x "$app/MacOS/ffmpeg" -x "$app/MacOS/ffprobe" \
    -d "$app/Frameworks" -p @executable_path/../Frameworks/ -s "$out/mpv/lib" </dev/null
if otool -L "$app"/MacOS/* "$app"/Frameworks/* | grep -E '^[[:space:]]+(/opt|/usr/local|@rpath|/Users)'; then
    echo "Une bibliothèque de cet ordinateur serait cherchée sur les autres." >&2
    exit 1
fi

cp LICENSE "$app/Resources/licences/lec360"
cp models/LICENSE "$app/Resources/licences/models"
cp models/NOTICE "$app/Resources/licences/models-notice"
for name in ffmpeg libass libplacebo $(brew deps --union ffmpeg libass libplacebo); do
    find "$(brew --prefix "$name")/" -maxdepth 1 -type f \( -iname 'LICEN[CS]E*' -o -iname 'COPYING*' \) |
        while read -r file; do cp "$file" "$app/Resources/licences/$name-$(basename "$file")"; done
done
brew list --versions $(brew deps --union ffmpeg libass libplacebo) ffmpeg libass libplacebo >"$app/Resources/licences/versions"
cp "$out/mpv-$version/Copyright" "$app/Resources/licences/mpv"
cp "$out/mpv-$version/LICENSE.GPL" "$app/Resources/licences/mpv-GPL"
for crate in ~/.cargo/registry/src/*/*/; do
    find "$crate" -maxdepth 1 -type f \( -iname 'LICEN[CS]E*' -o -iname 'COPYING*' \) |
        while read -r file; do cp "$file" "$app/Resources/licences/$(basename "$crate")-$(basename "$file")"; done
done

# Signature sans identité : Apple Silicon refuse un programme qui n'en a aucune.
codesign --force --sign - "$app"/Frameworks/*.dylib "$app/MacOS/ffmpeg" "$app/MacOS/ffprobe"
codesign --force --sign - "$out/lec360.app"
codesign --verify --deep --strict "$out/lec360.app"
"$app/MacOS/ffmpeg" -version >/dev/null
"$app/MacOS/ffprobe" -version >/dev/null
rm -f "$out/lec360-macos.zip"
ditto -c -k --keepParent "$out/lec360.app" "$out/lec360-macos.zip"
