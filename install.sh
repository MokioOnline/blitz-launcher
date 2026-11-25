#!/bin/sh
# Installs Blitz Launcher for the current user: no root, nothing else to set up.
#
#   curl -fsSL https://github.com/@REPO@/releases/latest/download/install.sh | sh
#
# It downloads the newest release for this machine, checks it, puts the program in
# ~/.local/bin and adds an entry to the applications menu. Run it again any time to
# reinstall. (Once installed, Blitz updates itself.)
#
# Options (environment variables):
#   BLITZ_INSTALL_DIR   where the program goes (default ~/.local/bin)
#   BLITZ_REPO          owner/name of the GitHub repository (stamped in by the release)
#   BLITZ_DOWNLOAD_BASE where the release files are (default: the repository's latest release)

set -eu

REPO="${BLITZ_REPO:-@REPO@}"
# ("@""REPO@" is written in two pieces so that stamping the release's name over the line
# above does not also rewrite this check)
case "$REPO" in
  "@""REPO@"|"")
    echo "This copy of install.sh has no repository name in it." >&2
    echo "Use the install.sh attached to a release, or run: BLITZ_REPO=owner/name sh install.sh" >&2
    exit 1
    ;;
esac
BASE="${BLITZ_DOWNLOAD_BASE:-https://github.com/$REPO/releases/latest/download}"
BIN_DIR="${BLITZ_INSTALL_DIR:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"

say() { printf '%s\n' "$*"; }
die() { printf 'Error: %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = "Linux" ] || die "this installer is for Linux."
case "$(uname -m)" in
  x86_64|amd64)  ARCH=x86_64 ;;
  aarch64|arm64) ARCH=aarch64 ;;
  *) die "unsupported processor: $(uname -m) (x86_64 and aarch64 are supported)." ;;
esac

if command -v curl >/dev/null 2>&1; then
  get() { curl -fsSL --retry 3 -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  get() { wget -q -O "$2" "$1"; }
else
  die "curl or wget is needed to download Blitz."
fi

NAME="blitz-launcher-linux-$ARCH.tar.gz"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT INT TERM

say "Downloading Blitz Launcher ($ARCH)..."
get "$BASE/$NAME" "$TMP/$NAME" || die "could not download $BASE/$NAME (is there a release yet?)"

# check the download against the checksum published with the release
if get "$BASE/$NAME.sha256" "$TMP/$NAME.sha256" 2>/dev/null; then
  WANT="$(cut -d ' ' -f 1 "$TMP/$NAME.sha256" | head -n 1)"
  if command -v sha256sum >/dev/null 2>&1; then
    GOT="$(sha256sum "$TMP/$NAME" | cut -d ' ' -f 1)"
    [ "$WANT" = "$GOT" ] || die "the download is damaged (checksum does not match). Try again."
  else
    say "(sha256sum not found: skipping the checksum check)"
  fi
fi

mkdir "$TMP/x"
tar -xzf "$TMP/$NAME" -C "$TMP/x" || die "the download is not a valid archive."
[ -f "$TMP/x/blitz-launcher" ] || die "the download does not contain the launcher."

mkdir -p "$BIN_DIR" "$DATA_DIR/blitz-launcher" "$DATA_DIR/applications"
# write next to the target and rename, so a running launcher is replaced safely
cp "$TMP/x/blitz-launcher" "$BIN_DIR/.blitz-launcher.new"
chmod 755 "$BIN_DIR/.blitz-launcher.new"
mv -f "$BIN_DIR/.blitz-launcher.new" "$BIN_DIR/blitz-launcher"

ICON=""
if [ -f "$TMP/x/blitz-launcher.png" ]; then
  cp "$TMP/x/blitz-launcher.png" "$DATA_DIR/blitz-launcher/blitz-launcher.png"
  ICON="$DATA_DIR/blitz-launcher/blitz-launcher.png"
fi

cat > "$DATA_DIR/applications/blitz-launcher.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Blitz Launcher
Comment=Minecraft launcher
Exec=$BIN_DIR/blitz-launcher
Icon=${ICON:-applications-games}
Terminal=false
Categories=Game;
StartupWMClass=blitz-launcher
DESKTOP
chmod 644 "$DATA_DIR/applications/blitz-launcher.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$DATA_DIR/applications" >/dev/null 2>&1 || true
fi

VERSION="$("$BIN_DIR/blitz-launcher" --version 2>/dev/null || true)"
say ""
say "Installed: ${VERSION:-Blitz Launcher} -> $BIN_DIR/blitz-launcher"
say "Find it in your applications menu, or run: blitz-launcher"
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) say "Note: $BIN_DIR is not in your PATH, so start it from the menu or with the full path." ;;
esac
