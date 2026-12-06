#!/usr/bin/env bash
# Installs Horizon and the mod pack on a new Linux PC from horizon-transfert.tar.gz
# (see TRANSFERT.md). Usage: bash install_ubuntu.sh [path/to/horizon-transfert.tar.gz]
set -euo pipefail

VERSION="nightly-2026-11-22-f1bb66f"
BRANCH="claude/new-session-6850k7"
REPO_URL="https://github.com/ryzdeon/Mods-pack-horizon.git"

say() { printf '\n==> %s\n' "$*"; }

# 1. The archive: given, or on a USB stick, or in the usual folders.
ARCHIVE="${1:-}"
if [ -z "$ARCHIVE" ]; then
    for f in /media/"$USER"/*/horizon-transfert.tar.gz "$HOME"/horizon-transfert.tar.gz \
             "$HOME"/Téléchargements/horizon-transfert.tar.gz "$HOME"/Downloads/horizon-transfert.tar.gz; do
        if [ -f "$f" ]; then ARCHIVE="$f"; break; fi
    done
fi
if [ -z "$ARCHIVE" ] || [ ! -f "$ARCHIVE" ]; then
    echo "horizon-transfert.tar.gz introuvable : branche la clé USB, ou donne le chemin :"
    echo "  bash install_ubuntu.sh /chemin/vers/horizon-transfert.tar.gz"
    exit 1
fi
say "Archive : $ARCHIVE"
tar xzf "$ARCHIVE" -C "$HOME"
T="$HOME/horizon-transfert"

# 2. git, if missing.
if ! command -v git >/dev/null 2>&1; then
    say "Installation de git (mot de passe demandé)"
    sudo apt-get update && sudo apt-get install -y git
fi

# 3. The launcher, in the Downloads folder whatever its language.
DL="$(xdg-user-dir DOWNLOAD 2>/dev/null || true)"
[ -n "$DL" ] && [ "$DL" != "$HOME" ] || DL="$HOME/Téléchargements"
mkdir -p "$DL"
cp "$T/horizon-launcher" "$DL/horizon-launcher"
chmod +x "$DL/horizon-launcher"
L="$DL/horizon-launcher"
say "Launcher : $L"

say "Téléchargement de Horizon $VERSION (quelques minutes)"
if "$L" versions 2>/dev/null | grep -q "$VERSION"; then
    echo "déjà installée"
else
    "$L" install "$VERSION"
fi
say "Préparation de Horizon $VERSION"
"$L" prepare --version "$VERSION"
say "Installation de Rust pour compiler les mods"
"$L" rust install

# 4. Settings, worlds, waypoints, explored map (existing settings are kept aside).
GAME="$HOME/.local/share/horizon"
mkdir -p "$GAME"
# Only the first run keeps the PC's own settings aside (a second run would save ours).
if [ -f "$GAME/options.txt" ] && [ ! -f "$GAME/options.txt.avant-transfert" ]; then
    cp "$GAME/options.txt" "$GAME/options.txt.avant-transfert"
fi
cp -a "$T/jeu/." "$GAME/"
say "Réglages, mondes et waypoints remis dans $GAME"

# 5. The mods' code, from the archive's bundle (no GitHub needed), GitHub as its remote.
mkdir -p "$HOME/Documents"
P="$HOME/Documents/Mods-pack-horizon"
if [ -d "$P/.git" ]; then
    say "Le dépôt existe déjà : $P"
else
    git clone -b "$BRANCH" "$T/Mods-pack-horizon.bundle" "$P"
    git -C "$P" remote set-url origin "$REPO_URL"
fi

say "Construction des mods"
(cd "$P" && "$L" native-build mods --trust-native-code)

# 6. Opaque window under Wayland.
if [ "${XDG_SESSION_TYPE:-}" = "wayland" ]; then
    "$L" instance launch horizon --wrapper 'env -u WAYLAND_DISPLAY' >/dev/null
    say "Wayland : le jeu passera par XWayland (fenêtre opaque)"
fi

# 7. Claude's MCP helper.
cp "$T/hz_mcp.py" "$HOME/Documents/"

say "Terminé. Ouvre le launcher ($L) pour te connecter à ton compte Microsoft, puis joue."
echo "Les réglages graphiques viennent du vieux portable : remonte-les dans Options > Graphismes."
