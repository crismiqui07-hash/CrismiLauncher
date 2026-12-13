#!/usr/bin/env bash
# Compile crismilauncher et installe le CLI et l'interface dans ~/.local.
#   ./install.sh               installation
#   ./install.sh --uninstall   suppression (instances et cache conservés)
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
APP_DIR="$PREFIX/share/applications"
SRC_DIR="$(cd "$(dirname "$0")" && pwd)"

info() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33mattention:\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31merreur:\033[0m %s\n' "$*" >&2; exit 1; }

if [[ "${1:-}" == "--uninstall" ]]; then
    rm -f "$BIN_DIR/crismilauncher" "$BIN_DIR/crismilauncher-gui" "$APP_DIR/crismilauncher.desktop"
    info "crismilauncher désinstallé. Instances et cache conservés dans ~/.local/share/crismilauncher"
    exit 0
fi

[[ "$(uname -s)" == "Linux" ]] || die "ce script est prévu pour Linux"

# Le paquet cargo d'Ubuntu est trop ancien pour ce projet : on passe par rustup.
if [[ -f "$HOME/.cargo/env" ]]; then
    # shellcheck source=/dev/null
    source "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null 2>&1; then
    warn "Rust (cargo) n'est pas installé."
    read -r -p "Installer Rust avec rustup maintenant ? [O/n] " answer || answer=""
    case "${answer:-O}" in
        [OoYy]*)
            command -v curl >/dev/null 2>&1 || die "curl est requis : sudo apt install curl"
            curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
            # shellcheck source=/dev/null
            source "$HOME/.cargo/env"
            ;;
        *)
            die "Rust est requis. Installe-le avec rustup : https://rustup.rs"
            ;;
    esac
fi
info "cargo : $(cargo --version)"
if ! command -v java >/dev/null 2>&1; then
    warn "Java introuvable. Installe-le avec : sudo apt install openjdk-21-jre-headless"
fi

info "Compilation en mode release (la première fois peut prendre quelques minutes)..."
(cd "$SRC_DIR" && cargo build --release)

info "Installation dans $BIN_DIR"
mkdir -p "$BIN_DIR" "$APP_DIR"
install -m 755 "$SRC_DIR/target/release/crismilauncher"     "$BIN_DIR/crismilauncher"
install -m 755 "$SRC_DIR/target/release/crismilauncher-gui" "$BIN_DIR/crismilauncher-gui"

info "Création de l'entrée de menu"
cat > "$APP_DIR/crismilauncher.desktop" << DESKTOP
[Desktop Entry]
Type=Application
Name=CrismiLauncher
Comment=Lanceur Minecraft rapide
Exec=$BIN_DIR/crismilauncher-gui
Terminal=false
Categories=Game;
DESKTOP

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" || true
fi

info "Terminé."
echo "  Interface : crismilauncher-gui   (ou via le menu des applications)"
echo "  Terminal  : crismilauncher list | install | launch"
case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) warn "$BIN_DIR n'est pas dans ton PATH. Ajoute : export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac
