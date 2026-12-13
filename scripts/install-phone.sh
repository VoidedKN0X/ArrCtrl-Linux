#!/bin/sh
# Build ArrCtrl for the phone here, then install it into the phone user's ~/.local
# (no root needed): binary, app-grid entry and icon.
#   PHONE=user@172.16.42.1 scripts/install-phone.sh
set -eu
cd "$(dirname "$0")/.."
PHONE="${PHONE:-user@172.16.42.1}"
SSH_OPTS="${SSH_OPTS:-}"
sh scripts/build-phone.sh --release
tar -cf - -C target/aarch64-unknown-linux-musl/release arrctrl -C "$PWD/data" com.vknxworks.ArrCtrl.desktop -C "$PWD/data/icons" com.vknxworks.ArrCtrl.png |
ssh $SSH_OPTS "$PHONE" 'set -e
  d=$(mktemp -d); tar -xf - -C "$d"
  mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
  install -m 755 "$d/arrctrl" ~/.local/bin/arrctrl
  sed "s#^Exec=arrctrl#Exec=$HOME/.local/bin/arrctrl#" "$d/com.vknxworks.ArrCtrl.desktop" > ~/.local/share/applications/com.vknxworks.ArrCtrl.desktop
  install -m 644 "$d/com.vknxworks.ArrCtrl.png" ~/.local/share/icons/hicolor/256x256/apps/
  # A running background instance keeps the old binary: restart it.
  pkill -x arrctrl 2>/dev/null || true
  rm -rf "$d"
  gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
  update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
  for m in x-scheme-handler/arrctrl x-scheme-handler/magnet application/x-bittorrent; do xdg-mime default com.vknxworks.ArrCtrl.desktop $m 2>/dev/null || true; done
  echo "installed: ~/.local/bin/arrctrl"'
