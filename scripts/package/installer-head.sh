#!/bin/bash
# GameCore for Manjaro: the installer. The release is in this very file, after the last line of this script.
#
#   gamecore-installer                          the questions, on the screen
#   gamecore-installer install --conf <file>    any command of gamecore-setup
set -euo pipefail
umask 022

fail() {
    echo "GameCore: $1" >&2
    # Started from a file manager, there is no terminal to read.
    if [ ! -t 2 ] && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        kdialog --title GameCore --error "$1" 2>/dev/null || zenity --title GameCore --error --text "$1" 2>/dev/null || true
    fi
    exit 1
}

[ "$(uname -m)" = x86_64 ] || fail "this PC is not a 64-bit PC (x86_64)."
if ! command -v pacman >/dev/null; then
    system=$(sed -n 's/^PRETTY_NAME=//p' /etc/os-release | tr -d '"')
    fail "it installs on Manjaro and Arch Linux only, and this is ${system:-another system}."
fi

self=$(realpath "$0")
if [ "$(id -u)" != 0 ]; then
    # Neither passes on where the screen is, and the questions are shown on it, in the player's account.
    screen=()
    for name in DISPLAY WAYLAND_DISPLAY XAUTHORITY; do
        [ -z "${!name:-}" ] || screen+=("$name=${!name}")
    done
    if [ -t 0 ] && command -v sudo >/dev/null; then
        exec sudo env "${screen[@]}" bash "$self" "$@"
    fi
    command -v pkexec >/dev/null || fail "start it from a terminal: sudo bash $self"
    # pkexec starts in the folder of root.
    exec pkexec env "${screen[@]}" bash -c 'cd "$1" && shift && exec bash "$@"' - "$PWD" "$self" "$@"
fi

# On a disk: /tmp is often memory. Made by root and written by nobody else, but the player's account runs the
# window that is in it.
work=$(mktemp -d /var/tmp/gamecore-installer.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT TERM HUP
chmod 755 "$work"
echo "Unpacking GameCore..."
start=$(($(grep -anm1 '^__RELEASE__$' "$self" | cut -d: -f1) + 1))
tail -n "+$start" "$self" | tar -xz --no-same-owner --no-same-permissions -C "$work" ||
    fail "this file is not whole, or the disk is full. Download it again."

[ $# -gt 0 ] || set -- wizard
code=0
"$work/bin/gamecore-setup" "$@" || code=$?
exit "$code"
__RELEASE__
