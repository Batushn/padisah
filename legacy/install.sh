#!/usr/bin/env bash
# Maschine Mikro MK3 sürücüsünü kurar: udev kuralı + kullanıcı servisi + ayar dosyası
set -euo pipefail
cd "$(dirname "$0")"

echo "==> udev kuralı kuruluyor (sudo şifresi istenebilir)"
sudo install -m644 ../udev/70-padisah.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=usb

echo "==> Sürücü ~/.local/share/maschine-mk3 içine kopyalanıyor"
install -Dm755 maschine_mk3.py "$HOME/.local/share/maschine-mk3/maschine_mk3.py"

if [ ! -f "$HOME/.config/maschine-mk3/config.toml" ]; then
    install -Dm644 config.example.toml "$HOME/.config/maschine-mk3/config.toml"
    echo "==> Ayar dosyası: ~/.config/maschine-mk3/config.toml"
fi

echo "==> systemd kullanıcı servisi etkinleştiriliyor"
install -Dm644 systemd/maschine-mk3.service "$HOME/.config/systemd/user/maschine-mk3.service"
systemctl --user daemon-reload
systemctl --user enable --now maschine-mk3.service
systemctl --user restart maschine-mk3.service

echo
echo "Tamam! Durum: systemctl --user status maschine-mk3"
echo "Loglar:       journalctl --user -u maschine-mk3 -f"
