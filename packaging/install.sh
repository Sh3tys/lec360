#!/bin/sh
# Compile lec360 et l'installe pour l'utilisateur en cours : packaging/install.sh
# Autre endroit : PREFIX=/usr/local packaging/install.sh ; retirer : packaging/install.sh --remove
set -eu
cd "$(dirname "$0")/.."
prefix=${PREFIX:-$HOME/.local}
case $prefix in /*) ;; *) prefix=$PWD/$prefix ;; esac
share=$prefix/share

if [ "${1:-}" = --remove ]; then
    rm -f "$prefix/bin/lec360" "$share/applications/lec360.desktop" \
        "$share/icons/hicolor/scalable/apps/lec360.svg" "$share/mime/packages/lec360-mime.xml"
else
    cargo build --release --locked
    install -Dm755 target/release/lec360 "$prefix/bin/lec360"
    # Chemin complet : le menu ne connaît pas toujours ~/.local/bin.
    # shortcut: un dossier avec " $ ` \ ou % dans son nom donnerait une entrée invalide.
    program=$prefix/bin/lec360
    # Sans guillemets quand c'est possible : xdg-mime ne les comprend pas.
    case $program in *[!A-Za-z0-9/._-]*) program=\"$program\" ;; esac
    program=$(printf %s "$program" | sed 's/[&|]/\\&/g')
    mkdir -p "$share/applications"
    sed "s|^Exec=lec360|Exec=$program|" packaging/lec360.desktop \
        > "$share/applications/lec360.desktop"
    install -Dm644 packaging/lec360.svg "$share/icons/hicolor/scalable/apps/lec360.svg"
    install -Dm644 packaging/lec360-mime.xml "$share/mime/packages/lec360-mime.xml"
fi
# Absents sur un bureau minimal : le menu se mettra à jour plus tard.
update-mime-database "$share/mime" 2>/dev/null || true
update-desktop-database "$share/applications" 2>/dev/null || true
