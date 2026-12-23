#!/usr/bin/env bash
# Compile CrismiLauncher pour Windows depuis Linux, sans Git.
#   ./build-windows.sh          → version DEV (hors ligne, à ne pas diffuser)
#   ./build-windows.sh public   → version publique
# Résultat : ~/CrismiLauncher-WINDOWS-<dev|public>/ contient les deux .exe (même dossier).
set -euo pipefail
cd "$(dirname "$0")"

KIND="${1:-dev}"
TARGET=x86_64-pc-windows-gnu
FEATURES=""
if [[ "$KIND" == "dev" ]]; then
    FEATURES="--features dev-tools"
elif [[ "$KIND" != "public" ]]; then
    echo "usage : $0 [dev|public]" >&2
    exit 1
fi

[[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"
command -v cargo >/dev/null || { echo "cargo introuvable : installe Rust (rustup.rs)" >&2; exit 1; }
command -v x86_64-w64-mingw32-gcc >/dev/null || { echo "MinGW absent : sudo pacman -S mingw-w64-gcc" >&2; exit 1; }

echo "==> Cible Windows"
rustup target add "$TARGET"

echo "==> Compilation ($KIND)"
cargo build --release --bins $FEATURES --target "$TARGET"

OUT="$HOME/CrismiLauncher-WINDOWS-$KIND"
mkdir -p "$OUT"
cp "target/$TARGET/release/crismilauncher.exe" "target/$TARGET/release/crismilauncher-gui.exe" "$OUT/"
echo "==> Terminé : $OUT"
ls -la "$OUT"
