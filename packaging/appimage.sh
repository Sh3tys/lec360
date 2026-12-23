#!/bin/bash
# Fabrique target/appimage/lec360-x86_64.AppImage avec podman ou docker : packaging/appimage.sh
# Tout se passe dans Ubuntu 24.04 : le résultat marche sur les distributions aussi récentes ou plus.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -e /run/.containerenv ] && [ ! -e /.dockerenv ]; then
    mkdir -p target/appimage
    exec "$(command -v podman || command -v docker)" run --rm -v "$PWD:/src:ro" \
        -v "$PWD/target/appimage:/out" docker.io/library/ubuntu:24.04 /src/packaging/appimage.sh
fi

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
# libxkbcommon-x11, libxcursor et libxi : la fenêtre les charge elle-même, ldd ne les voit pas.
apt-get install -y -qq --no-install-recommends build-essential ca-certificates curl ffmpeg \
    libmpv-dev libxcursor1 libxi6 libxkbcommon-x11-0 patchelf squashfs-tools >/dev/null
curl -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal
. ~/.cargo/env
cargo build --release --locked --target-dir /tmp/target

app=/tmp/lec360.AppDir
libs=/usr/lib/x86_64-linux-gnu
install -Dt $app/usr/bin /tmp/target/release/lec360 /usr/bin/ffmpeg /usr/bin/ffprobe
install -t $app packaging/AppRun
install -m644 -t $app packaging/lec360.desktop packaging/lec360.png
ln -s lec360.png $app/.DirIcon
install -Dm644 -t $app/usr/share/doc/lec360 LICENSE
install -Dm644 -t $app/usr/share/doc/lec360/models models/LICENSE models/NOTICE

# La glibc ne s'emporte pas. Le second groupe sert aussi aux pilotes et aux services de
# l'ordinateur : ses versions passent avant les nôtres, voir AppRun.
glibc='^(ld-linux|lib(c|m|mvec|dl|pthread|rt|resolv|util|anl)\.so)'
host='^lib(X|GL|EGL|(stdc\+\+|gcc_s|drm|gbm|va|vdpau|OpenCL|vulkan|xcb|xkbcommon|wayland|asound|jack|pipewire|fontconfig|freetype|expat|z|zstd|lzma|lz4|ffi|tinfo|ncursesw|bsd|md|elf|dbus|systemd|udev|cap|usb|selinux|mount|blkid|uuid|pcre2)[-.])'
ldd $app/usr/bin/* $libs/lib{Xcursor.so.1,Xi.so.6,xkbcommon-x11.so.0} |
    awk '$2 == "=>" && $3 ~ "^/" {print $1, $3}' |
    cat - <(for l in Xcursor.so.1 Xi.so.6 xkbcommon-x11.so.0; do echo "lib$l $libs/lib$l"; done) |
    sort -u | while read -r name path; do
    [[ $name =~ $glibc ]] && continue
    dir=$app/usr/lib near='$ORIGIN'
    if [[ $name =~ $host ]]; then
        # Celles-ci connaissent les détails internes l'une de l'autre : jamais deux versions.
        case $name in
        libxkbcommon*) family=libxkbcommon ;;
        libva*) family=libva ;;
        libGL* | libEGL*) family=libGL ;;
        *) family=$name ;;
        esac
        dir=$app/usr/fallback/$family near='$ORIGIN/../../lib'
    fi
    install -Dm644 "$path" "$dir/$name"
    patchelf --set-rpath "$near" "$dir/$name"
    package=$(dpkg -S "*/$(basename "$(readlink -f "$path")")" | head -1 | cut -d: -f1)
    install -Dm644 -t "$app/usr/share/doc/$package" "/usr/share/doc/$package/copyright"
done
patchelf --set-rpath '$ORIGIN/../lib' $app/usr/bin/*
install -Dm644 -t $app/usr/share/doc/ffmpeg /usr/share/doc/ffmpeg/copyright
for crate in ~/.cargo/registry/src/*/*/; do
    find "$crate" -maxdepth 1 -type f \( -iname 'LICEN[CS]E*' -o -iname 'COPYING*' \) \
        -exec install -Dm644 -t "$app/usr/share/doc/crates/$(basename "$crate")" {} +
done

# Un AppImage est ce petit lanceur suivi de l'archive du dossier.
runtime=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
curl -sSLfo /tmp/runtime $runtime
echo "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  /tmp/runtime" | sha256sum -c --quiet
mksquashfs $app /tmp/app.squashfs -root-owned -noappend -quiet -no-progress -comp zstd -Xcompression-level 19
cat /tmp/runtime /tmp/app.squashfs >/out/lec360-x86_64.AppImage
chmod 755 /out/lec360-x86_64.AppImage
