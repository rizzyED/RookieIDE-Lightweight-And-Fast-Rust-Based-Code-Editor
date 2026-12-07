#!/usr/bin/env bash
# Installs RookieIDE's icon and desktop entry for the current user so the dock shows
# the right icon during development. Run from anywhere: ./install-dev.sh [--release]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROFILE="debug"
[[ "${1:-}" == "--release" ]] && PROFILE="release"

APP_ID="com.rizzyed.rookieide"
BIN="$ROOT/target/$PROFILE/rookieide"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
ICON_SRC="$ROOT/data/icons/hicolor"
DESKTOP_SRC="$ROOT/data/$APP_ID.desktop"

[[ -f "$DESKTOP_SRC" ]] || { echo "Missing $DESKTOP_SRC" >&2; exit 1; }
[[ -f "$ICON_SRC/scalable/apps/$APP_ID.svg" ]] || {
    echo "Missing $ICON_SRC/scalable/apps/$APP_ID.svg" >&2; exit 1; }
[[ -x "$BIN" ]] || echo "Note: $BIN not built yet (run cargo build${1:+ $1})." >&2

# Icons (scalable, plus the symbolic one if present)
install -Dm644 "$ICON_SRC/scalable/apps/$APP_ID.svg" \
    "$DATA_HOME/icons/hicolor/scalable/apps/$APP_ID.svg"
if [[ -f "$ICON_SRC/symbolic/apps/$APP_ID-symbolic.svg" ]]; then
    install -Dm644 "$ICON_SRC/symbolic/apps/$APP_ID-symbolic.svg" \
        "$DATA_HOME/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"
fi

# Desktop entry, pointing Exec at the local build
mkdir -p "$DATA_HOME/applications"
sed "s|^Exec=.*|Exec=$BIN|" "$DESKTOP_SRC" > "$DATA_HOME/applications/$APP_ID.desktop"

# Refresh caches (ignore failures if the tools aren't installed)
command -v gtk-update-icon-cache >/dev/null && \
    gtk-update-icon-cache -f -t "$DATA_HOME/icons/hicolor" || true
command -v update-desktop-database >/dev/null && \
    update-desktop-database "$DATA_HOME/applications" || true

echo "Installed $APP_ID ($PROFILE build). Restart RookieIDE; if the dock still shows"
echo "a generic icon, log out and back in."
