#!/bin/sh
# Builds the phone release tarball: ArrCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (arrctrl, icon, desktop entry, install.sh).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sh scripts/build-phone.sh --release
R=target/release-pkg/ArrCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp target/aarch64-unknown-linux-musl/release/arrctrl "$R/"
cp data/com.vknxworks.ArrCtrl.desktop data/com.vknxworks.ArrCtrl.metainfo.xml data/icons/com.vknxworks.ArrCtrl.png LICENSE "$R/"
cat > "$R/install.sh" <<'INST'
#!/bin/sh
# Installs ArrCtrl for the current user (no root). Run on the phone:  sh install.sh
# Needs: gtk4.0 libadwaita gnome-keyring (and gst-plugins-good for scanning QR codes)
#   sudo apk add gtk4.0 libadwaita gnome-keyring gst-plugins-good
set -eu
cd "$(dirname "$0")"
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 arrctrl ~/.local/bin/
sed "s#^Exec=arrctrl#Exec=$HOME/.local/bin/arrctrl#" com.vknxworks.ArrCtrl.desktop > ~/.local/share/applications/com.vknxworks.ArrCtrl.desktop
install -m 644 com.vknxworks.ArrCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
pkill -x arrctrl 2>/dev/null || true
gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
for m in x-scheme-handler/arrctrl x-scheme-handler/magnet application/x-bittorrent; do xdg-mime default com.vknxworks.ArrCtrl.desktop $m 2>/dev/null || true; done
echo "ArrCtrl installed. Open it from the app grid."
INST
chmod +x "$R/install.sh"
tar -czf "$R.tar.gz" -C target/release-pkg "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
