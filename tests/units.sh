#!/bin/sh
# Lets systemd read the units, with programs that are there to be found.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for unit in "$1"/*; do
    sed "s|^ExecStart=/usr/bin/[^ ]*|ExecStart=/bin/true|" "$unit" >"$tmp/${unit##*/}"
done
said=$(cd "$tmp" && systemd-analyze --user --man=no verify ./*.service ./*.timer 2>&1 | grep "$tmp\|hale-" || true)
[ -z "$said" ] || { echo "$said"; exit 1; }
