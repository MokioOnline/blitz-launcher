#!/bin/sh
# Blitz Launcher installer (Linux). The release workflow replaces @REPO@ with the repository name.
set -eu

REPO="@REPO@"
case "$(uname -m)" in
  x86_64|amd64) ARCH=x86_64 ;;
  aarch64|arm64) ARCH=aarch64 ;;
  *) echo "Unsupported CPU: $(uname -m)" >&2; exit 1 ;;
esac

NAME="blitz-launcher-linux-$ARCH.tar.gz"
BASE="https://github.com/$REPO/releases/latest/download"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "Downloading $NAME ..."
curl -fsSL "$BASE/$NAME" -o "$TMP/$NAME"
curl -fsSL "$BASE/$NAME.sha256" -o "$TMP/$NAME.sha256"
( cd "$TMP" && sha256sum -c "$NAME.sha256" )

BIN="$HOME/.local/bin"
ICON="$HOME/.local/share/icons"
APPS="$HOME/.local/share/applications"
mkdir -p "$BIN" "$ICON" "$APPS"
tar -xzf "$TMP/$NAME" -C "$TMP"
install -m 755 "$TMP/blitz-launcher" "$BIN/blitz-launcher"
install -m 644 "$TMP/blitz-launcher.png" "$ICON/blitz-launcher.png"

cat > "$APPS/blitz-launcher.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=Blitz Launcher
Comment=A Minecraft launcher
Exec=$BIN/blitz-launcher
Icon=$ICON/blitz-launcher.png
Categories=Game;
Terminal=false
StartupWMClass=blitz-launcher
DESK

echo "Installed to $BIN/blitz-launcher"
echo "Make sure $BIN is on your PATH, or start it from your app menu."
