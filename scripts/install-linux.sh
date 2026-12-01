#!/usr/bin/env bash
# Build and install Padisah for the current user (Linux).
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "${1:-}" != "--no-build" ]; then
    echo "==> Building (release)"
    cargo build --release -p padisah
fi

echo "==> Installing binary, desktop entry and icon"
install -Dm755 target/release/padisah "$HOME/.local/bin/padisah"
install -Dm644 packaging/padisah.desktop "$HOME/.local/share/applications/padisah.desktop"
install -Dm644 packaging/padisah.svg "$HOME/.local/share/icons/hicolor/scalable/apps/padisah.svg"

if [ ! -f /etc/udev/rules.d/70-padisah.rules ]; then
    echo "==> Installing udev rules (needs sudo)"
    sudo install -m644 udev/70-padisah.rules /etc/udev/rules.d/
    sudo udevadm control --reload-rules
    sudo udevadm trigger
    echo "    Unplug and replug your controller once."
fi

echo
echo "Done. Start 'Padisah' from your app menu or run: padisah"
echo "Make sure ~/.local/bin is in your PATH."
