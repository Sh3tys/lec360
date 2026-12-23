#!/bin/sh
# Installe ou met à jour lec360 dans les Applications d'un Mac Apple Silicon :
# curl -fsSL https://raw.githubusercontent.com/Sh3tys/lec360/main/packaging/macos/install.sh | sh
set -eu

# Dans une fonction : un téléchargement coupé en route ne lance rien.
install_app() {
    if [ "$(uname -sm)" != "Darwin arm64" ] || [ "$(sw_vers -productVersion | cut -d. -f1)" -lt 15 ]; then
        echo "lec360 demande un Mac Apple Silicon avec macOS 15 ou plus récent." >&2
        echo "lec360 needs an Apple Silicon Mac with macOS 15 or later." >&2
        exit 1
    fi
    apps=/Applications
    [ -w "$apps" ] || apps=$HOME/Applications
    mkdir -p "$apps"
    tmp=$(mktemp -d "$apps/.lec360.XXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    curl -fL --progress-bar -o "$tmp/lec360.zip" \
        https://github.com/Sh3tys/lec360/releases/latest/download/lec360-macos.zip
    ditto -x -k "$tmp/lec360.zip" "$tmp"
    codesign --verify --deep --strict "$tmp/lec360.app"
    rm -rf "$apps/lec360.app"
    mv "$tmp/lec360.app" "$apps/"
    echo "$apps/lec360.app"
    open "$apps/lec360.app"
}

install_app
