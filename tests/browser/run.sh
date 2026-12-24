#!/bin/sh
# The page of Send in three browsers, by day and by night: run.sh PAGE-EXAMPLE PICTURES
# Needs node with playwright (NODE_PATH) and its browsers.
set -eu
page=$1 pictures=$2
here=$(dirname "$0")
tmp=$(mktemp -d)
server=
trap 'rm -rf "$tmp"; [ -z "$server" ] || kill "$server" 2>/dev/null || true' EXIT
mkdir -p "$pictures"
head -c 5000000 /dev/urandom >"$tmp/IMG_2041.jpg"
echo "Uçak bileti" >"$tmp/Uçak bileti.pdf"
for way in "chromium tr-TR light" "chromium en-US dark" "webkit tr-TR dark" "webkit en-US light" "firefox en-US dark"; do
    mkdir "$tmp/in"
    "$page" "$tmp/in" "$tmp/Uçak bileti.pdf" >"$tmp/address" 2>"$tmp/heard" &
    server=$!
    sleep 1
    WAY=$way timeout 90 node "$here/page.js" "$(cat "$tmp/address")" "$tmp/IMG_2041.jpg" "$tmp/in" "$pictures" ||
        { cat "$tmp/heard"; exit 1; }
    kill "$server"
    rm -r "$tmp/in"
done
