"""Asks Flathub for every app in the table of First steps."""
import json
import sys
import urllib.request

table = json.load(open(sys.argv[1], encoding="utf-8"))
bad = []
for app in table["apps"]:
    request = urllib.request.Request(f"https://flathub.org/api/v2/appstream/{app}", headers={"User-Agent": "links"})
    try:
        with urllib.request.urlopen(request, timeout=20) as answer:
            if json.load(answer).get("is_eol"):
                bad.append(f"{app}: no longer kept up")
    except OSError as e:
        bad.append(f"{app}: {e}")
print("\n".join(bad) or f"all {len(table['apps'])} apps are there")
sys.exit(bool(bad))
