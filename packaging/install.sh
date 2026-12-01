#!/usr/bin/env bash
# Install a downloaded Padisah build for the current user (Linux).
# Run it from the unzipped folder: ./install.sh
set -euo pipefail
cd "$(dirname "$0")"

echo "==> Installing binary, desktop entry and icon"
install -Dm755 padisah "$HOME/.local/bin/padisah"
install -Dm644 packaging/padisah.desktop "$HOME/.local/share/applications/padisah.desktop"
install -Dm644 packaging/padisah.svg "$HOME/.local/share/icons/hicolor/scalable/apps/padisah.svg"

if [ ! -f /etc/udev/rules.d/70-padisah.rules ]; then
    echo "==> Installing udev rules so Padisah can reach the controller (needs sudo)"
    sudo install -m644 udev/70-padisah.rules /etc/udev/rules.d/
    sudo udevadm control --reload-rules
    sudo udevadm trigger
    echo "    Unplug and replug your controller once."
fi

echo
echo "Done. Start 'Padisah' from your app menu or run: padisah"
echo "Make sure ~/.local/bin is in your PATH."
