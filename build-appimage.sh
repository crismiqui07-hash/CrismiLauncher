#!/usr/bin/env bash
# Produit crismilauncher-<version>-x86_64.AppImage dans le dossier courant du projet.
set -euo pipefail
cd "$(dirname "$0")"

ARCH=x86_64
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
APPDIR=build/AppDir
TOOL=build/appimagetool-$ARCH.AppImage
OUT="CrismiLauncher-$VERSION-$ARCH.AppImage"

info() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
die()  { printf '\033[1;31merreur:\033[0m %s\n' "$*" >&2; exit 1; }

[[ "$(uname -m)" == "x86_64" ]] || die "ce script produit une AppImage x86_64 uniquement"
[[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"
command -v cargo >/dev/null 2>&1 || die "cargo introuvable, lance d'abord ./install.sh"
command -v curl  >/dev/null 2>&1 || die "curl requis : sudo apt install curl"

info "Compilation en release"
cargo build --release

info "Assemblage de l'AppDir"
rm -rf build
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" \
         "$APPDIR/usr/share/icons/hicolor/256x256/apps"
install -m 755 target/release/crismilauncher     "$APPDIR/usr/bin/crismilauncher"
install -m 755 target/release/crismilauncher-gui "$APPDIR/usr/bin/crismilauncher-gui"
cp assets/crismilauncher.png "$APPDIR/crismilauncher.png"
cp assets/crismilauncher.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/crismilauncher.png"

DESKTOP="$APPDIR/crismilauncher.desktop"
cat > "$DESKTOP" << DESKTOP_EOF
[Desktop Entry]
Type=Application
Name=CrismiLauncher
Comment=Lanceur Minecraft rapide
Exec=crismilauncher-gui
Icon=crismilauncher
Terminal=false
Categories=Game;
DESKTOP_EOF
cp "$DESKTOP" "$APPDIR/usr/share/applications/"

cat > "$APPDIR/AppRun" << 'APPRUN_EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/crismilauncher-gui" "$@"
APPRUN_EOF
chmod +x "$APPDIR/AppRun"

if [[ ! -x "$TOOL" ]]; then
    info "Téléchargement d'appimagetool"
    curl -fL -o "$TOOL" \
        "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
    chmod +x "$TOOL"
fi

info "Création de $OUT"
# Extraction sans FUSE, utile sur les systèmes où FUSE 2 n'est pas installé
ARCH=$ARCH APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" "$APPDIR" "$OUT"

info "Terminé : $OUT"
echo "  Lancer : chmod +x $OUT && ./$OUT"
