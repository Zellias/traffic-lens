#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
if [[ -x "$HOME/.cargo/bin/cargo" ]]; then
    export PATH="$HOME/.cargo/bin:$PATH"
fi

if (( $# > 0 )); then
    exec cargo run --locked -- --open "$@"
fi

printf 'Phone Wi-Fi IP (or Enter for Android Emulator): '
read -r phone
if [[ -z "$phone" ]]; then
    exec cargo run --locked -- --open --emulator
fi

interface="$(networksetup -listallhardwareports | awk '/^Hardware Port: Wi-Fi$/ {getline; print $2; exit}')"
mac_ip=""
if [[ -n "$interface" ]]; then
    mac_ip="$(ipconfig getifaddr "$interface" || true)"
fi
if [[ -n "$mac_ip" ]]; then
    printf 'Mac Wi-Fi IP [%s]: ' "$mac_ip"
    read -r override
    mac_ip="${override:-$mac_ip}"
else
    printf 'Mac network IP: '
    read -r mac_ip
fi
exec cargo run --locked -- --open --lan "$mac_ip" --device "$phone"
