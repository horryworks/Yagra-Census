// SPDX-License-Identifier: AGPL-3.0-only
//! The bundled list of countries (ISO 3166-1 alpha-2) and their top-level subdivisions
//! (ISO 3166-2), from Debian's iso-codes (ADR-013), and the IANA time zones of each country, from
//! tzdata (ADR-015); see `data/README.md`. Built into the binary: Census runs in closed networks
//! and never fetches it.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[schema(as = GeoEntry)]
pub(crate) struct Entry {
    pub(crate) code: String,
    pub(crate) en: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ja: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Data {
    countries: Vec<Entry>,
    states: Vec<Entry>,
    #[serde(default)]
    time_zones: BTreeMap<String, Vec<String>>,
}

/// A time zone a site may be in, and the country it belongs to (`None` for `UTC`).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(crate) struct TimeZone {
    pub(crate) zone: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) country: Option<String>,
}

/// The zone for a site that keeps UTC; tzdata lists it under no country.
const UTC: &str = "UTC";

pub(crate) struct Geo {
    pub(crate) countries: Vec<Entry>,
    states_by_country: HashMap<String, Vec<Entry>>,
    by_code: HashMap<String, Entry>,
    pub(crate) time_zones: Vec<TimeZone>,
}

pub(crate) fn geo() -> &'static Geo {
    static GEO: OnceLock<Geo> = OnceLock::new();
    GEO.get_or_init(|| {
        // The file is part of the source tree; a parse failure is a build mistake, caught by
        // the test below before it could ship.
        let data: Data = serde_json::from_str(include_str!("../data/geo.json")).unwrap_or_default();
        let mut states_by_country: HashMap<String, Vec<Entry>> = HashMap::new();
        for s in &data.states {
            if let Some(cc) = country_of_state(&s.code) {
                states_by_country
                    .entry(cc.to_owned())
                    .or_default()
                    .push(s.clone());
            }
        }
        let by_code = data
            .countries
            .iter()
            .chain(data.states.iter())
            .map(|e| (e.code.clone(), e.clone()))
            .collect();
        let mut time_zones: Vec<TimeZone> = data
            .time_zones
            .iter()
            .flat_map(|(cc, zones)| {
                zones.iter().map(|z| TimeZone {
                    zone: z.clone(),
                    country: Some(cc.clone()),
                })
            })
            .collect();
        time_zones.push(TimeZone {
            zone: UTC.to_owned(),
            country: None,
        });
        Geo {
            countries: data.countries,
            states_by_country,
            by_code,
            time_zones,
        }
    })
}

impl Geo {
    pub(crate) fn country(&self, code: &str) -> Option<&Entry> {
        self.by_code.get(code).filter(|_| !code.contains('-'))
    }

    pub(crate) fn state(&self, code: &str) -> Option<&Entry> {
        self.by_code.get(code).filter(|_| code.contains('-'))
    }

    pub(crate) fn states_of(&self, country: &str) -> &[Entry] {
        self.states_by_country
            .get(country)
            .map_or(&[], Vec::as_slice)
    }

    /// Whether `zone` is one of the bundled IANA zones.
    pub(crate) fn time_zone_known(&self, zone: &str) -> bool {
        self.time_zones.iter().any(|t| t.zone == zone)
    }

    /// The names a coded place goes by, per language, for the WebUI.
    pub(crate) fn names(&self, code: &str) -> Option<&Entry> {
        self.by_code.get(code)
    }
}

/// `JP` from `JP-13`.
pub(crate) fn country_of_state(code: &str) -> Option<&str> {
    code.split_once('-').map(|(cc, _)| cc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_list_parses_and_holds_what_ships() {
        let g = geo();
        assert!(g.countries.len() > 240, "{} countries", g.countries.len());
        assert_eq!(g.country("JP").unwrap().en, "Japan");
        assert_eq!(g.state("JP-13").unwrap().ja.as_deref(), Some("東京都"));
        assert_eq!(g.states_of("JP").len(), 47);
        assert!(g.country("JP-13").is_none() && g.state("JP").is_none());
        assert!(g.states_of("ZZ").is_empty());
        assert_eq!(country_of_state("US-CA"), Some("US"));
        assert!(g.time_zone_known("Asia/Tokyo") && g.time_zone_known("UTC"));
        assert!(!g.time_zone_known("Mars/Olympus"));
        assert!(g
            .time_zones
            .iter()
            .any(|t| t.zone == "Asia/Tokyo" && t.country.as_deref() == Some("JP")));
    }
}
