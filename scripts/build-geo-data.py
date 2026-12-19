#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
"""Build crates/census-core/data/geo.json from Debian's iso-codes (ADR-013).

Run where the iso-codes package is installed (Debian/Ubuntu: `apt install iso-codes`), e.g. from
the repository root on Windows:

    wsl -e python3 scripts/build-geo-data.py

Countries are ISO 3166-1 alpha-2; states are the top level of ISO 3166-2 (entries with no
parent). Names are English and, where iso-codes has a translation, Japanese. Japanese prefecture
names get their 都・道・府・県 suffix here, since iso-codes leaves it off.

Time zones (ADR-015) come from the tzdata package's `zone.tab`: the IANA zones of each country,
plus `UTC`. tzdata is in the public domain.
"""

import gettext
import json
import os
import sys

ROOT = "/usr/share/iso-codes/json"
LOCALES = "/usr/share/locale"
ZONE_TAB = "/usr/share/zoneinfo/zone.tab"
OUT = os.path.join(os.path.dirname(__file__), "..", "crates", "census-core", "data", "geo.json")

# Japanese country names iso-codes words in a way people do not use day to day; the plain,
# commonly used name is shown instead. Keep this list short and say why for each entry.
JA_COUNTRY_OVERRIDES = {
    "TW": "台湾",  # iso-codes: 中国領・台湾 — a political wording, not the everyday name.
}

# Prefecture suffixes: Tokyo is a 都, Hokkaido already reads 北海道, Kyoto and Osaka are 府.
JP_SUFFIX = {"JP-01": "", "JP-13": "都", "JP-26": "府", "JP-27": "府"}


def load(name):
    with open(os.path.join(ROOT, f"{name}.json"), encoding="utf-8") as f:
        return json.load(f)


def translator(domain):
    return gettext.translation(domain, LOCALES, ["ja"]).gettext


def main():
    version = open("/usr/share/doc/iso-codes/version", encoding="utf-8").read().strip() \
        if os.path.exists("/usr/share/doc/iso-codes/version") else None
    if version is None:
        # Debian records the version in its package database rather than in a file.
        version = os.popen("dpkg-query -W -f='${Version}' iso-codes").read().strip() or "unknown"
    ja1 = translator("iso_3166-1")
    ja2 = translator("iso_3166-2")

    countries = []
    for c in load("iso_3166-1")["3166-1"]:
        en = c.get("common_name", c["name"])
        ja = JA_COUNTRY_OVERRIDES.get(c["alpha_2"]) or ja1(c["name"])
        countries.append({"code": c["alpha_2"], "en": en, "ja": ja if ja != c["name"] else None})
    countries.sort(key=lambda c: c["code"])

    states = []
    for s in load("iso_3166-2")["3166-2"]:
        if "parent" in s:
            continue  # Only the top level (ADR-013).
        ja = ja2(s["name"])
        ja = ja if ja != s["name"] else None
        if ja and s["code"].startswith("JP-"):
            ja += JP_SUFFIX.get(s["code"], "県")
        states.append({"code": s["code"], "en": s["name"], "ja": ja})
    states.sort(key=lambda s: s["code"])

    tz_version = os.popen("dpkg-query -W -f='${Version}' tzdata").read().strip() or "unknown"
    time_zones = {}
    with open(ZONE_TAB, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#") or not line.strip():
                continue
            cc, _coords, zone = line.split("\t")[:3]
            time_zones.setdefault(cc, []).append(zone.strip())
    time_zones = {cc: sorted(z) for cc, z in sorted(time_zones.items())}

    data = {
        "source": f"Debian iso-codes {version} (LGPL-2.1-or-later); tzdata {tz_version} (public domain)",
        "countries": countries,
        "states": states,
        "time_zones": time_zones,
    }
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        json.dump(data, f, ensure_ascii=False, separators=(",", ":"))
        f.write("\n")
    zones = sum(len(z) for z in time_zones.values())
    print(f"{len(countries)} countries, {len(states)} states, {zones} time zones -> {os.path.normpath(OUT)}",
          file=sys.stderr)


if __name__ == "__main__":
    main()
