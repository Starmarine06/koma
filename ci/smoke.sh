#!/bin/sh
# Runs as root inside a clean distribution image: install the package the way a user would, then drive the app.
set -eu
kind="$1"

if command -v dnf >/dev/null; then
    # exactly the user's command; it must pull in everything the app needs
    dnf install -y ./out/*.rpm
    dnf install -y xorg-x11-server-Xvfb dbus-daemon python3 ImageMagick procps-ng
    dnf install -y /usr/bin/WebKitWebDriver || true
elif command -v zypper >/dev/null; then
    zypper --non-interactive --gpg-auto-import-keys refresh
    zypper --non-interactive --no-gpg-checks install --allow-unsigned-rpm ./out/*.rpm
    zypper --non-interactive install xorg-x11-server-Xvfb dbus-1-daemon python3 ImageMagick procps
    command -v dbus-run-session || zypper --non-interactive install dbus-1-tools
    zypper --non-interactive install webkit2gtk-4_1-driver || true
else
    export DEBIAN_FRONTEND=noninteractive
    apt-get update
    if [ "$kind" = appimage ]; then
        # an AppImage carries its libraries; only what any desktop already has is added
        apt-get install -y libgtk-3-0t64 libegl1 libgl1 libfontconfig1 libharfbuzz0b libfribidi0 libasound2t64 || true
    else
        apt-get install -y ./out/*.deb
    fi
    apt-get install -y xvfb xauth dbus python3 imagemagick procps
    apt-get install -y webkit2gtk-driver || true
fi

if [ "$kind" = appimage ]; then
    cp out/*.AppImage /tmp/koma.AppImage
    chmod +x /tmp/koma.AppImage
    export APPIMAGE_EXTRACT_AND_RUN=1
    app=/tmp/koma.AppImage
else
    app=/usr/bin/koma-app
    [ -x "$app" ]
fi

mkdir -p shots "$HOME/.local/share/app.koma.desktop/downloads"
cp out/smoke.mp4 "$HOME/.local/share/app.koma.desktop/downloads/smoke.mp4"

Xvfb :99 -screen 0 1280x800x24 >/dev/null 2>&1 &
export DISPLAY=:99 NO_AT_BRIDGE=1 WEBKIT_DISABLE_COMPOSITING_MODE=1
export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
sleep 2
dbus-run-session -- python3 ci/smoke.py "$app"
