#!/usr/bin/env bash
# Construit les installeurs graphiques de CrismiLauncher.
#
#   Linux   : ./installer/build-installers.sh        -> dist/CrismiLauncher-Setup-linux-x86_64
#   Windows : sur Windows, cargo build --release --features installer --bin crismilauncher-setup
#             ou, depuis Linux avec MinGW :  ./installer/build-installers.sh --windows
#                                                    -> dist/CrismiLauncher-Setup-windows-x86_64.exe
#
# Chaque installeur embarque le lanceur et son interface : rien d'autre à télécharger.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd)"
DIST="$ROOT/dist"
mkdir -p "$DIST"
[[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"

# 1. Linux : lanceur, interface, puis installeur (ce dernier embarque les deux précédents)
echo "==> Linux : lanceur et interface"
cargo build --release --bins
mkdir -p installer/payload/linux
cp target/release/crismilauncher target/release/crismilauncher-gui installer/payload/linux/
echo "==> Linux : installeur"
cargo build --release --features installer --bin crismilauncher-setup
cp target/release/crismilauncher-setup "$DIST/CrismiLauncher-Setup-linux-x86_64"
echo "    $DIST/CrismiLauncher-Setup-linux-x86_64 ($VERSION)"

# 2. Windows (optionnel) : compilation croisée avec MinGW
if [[ "${1:-}" == "--windows" ]]; then
    command -v x86_64-w64-mingw32-gcc >/dev/null || { echo "MinGW absent (paquet mingw-w64)" >&2; exit 1; }
    rustup target add x86_64-pc-windows-gnu
    echo "==> Windows : lanceur et interface"
    cargo build --release --target x86_64-pc-windows-gnu --bins
    mkdir -p installer/payload/windows
    cp target/x86_64-pc-windows-gnu/release/crismilauncher.exe target/x86_64-pc-windows-gnu/release/crismilauncher-gui.exe installer/payload/windows/
    echo "==> Windows : installeur"
    cargo build --release --target x86_64-pc-windows-gnu --features installer --bin crismilauncher-setup
    cp target/x86_64-pc-windows-gnu/release/crismilauncher-setup.exe "$DIST/CrismiLauncher-Setup-windows-x86_64.exe"
    echo "    $DIST/CrismiLauncher-Setup-windows-x86_64.exe"
fi
echo "==> Terminé"
