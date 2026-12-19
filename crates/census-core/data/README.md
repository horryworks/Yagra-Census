# Bundled reference data

`geo.json` lists the countries (ISO 3166-1 alpha-2) and their top-level subdivisions (ISO 3166-2)
that the Sites tree offers for its Country and State levels (ADR-013). Census runs in closed
networks, so the list ships with each release instead of being fetched. It also lists the IANA time
zones of each country, offered for a site's time zone (ADR-015).

- **Source:** Debian's [iso-codes](https://salsa.debian.org/iso-codes-team/iso-codes) — the version
  is in the file's `source` field. iso-codes is licensed under the GNU Lesser General Public License,
  version 2.1 or later; the licence text is in `LICENSE-iso-codes-LGPL-2.1.txt`.
- **Time zones:** the tzdata package's `zone.tab` (IANA time zone database, public domain), plus
  `UTC`. The version is in the same `source` field.
- **Changes made here:** only the top level of ISO 3166-2 is kept; Japanese prefecture names get
  their 都・道・府・県 suffix; a few Japanese country names are replaced by their everyday form
  (`scripts/build-geo-data.py`, `JA_COUNTRY_OVERRIDES`, each with its reason).
- **Rebuild:** `wsl -e python3 scripts/build-geo-data.py` (needs the `iso-codes` and `tzdata` packages).
