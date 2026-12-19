// SPDX-License-Identifier: AGPL-3.0-only
//! The bundled list of countries (ISO 3166-1 alpha-2) and their top-level subdivisions
//! (ISO 3166-2), from Debian's iso-codes (ADR-013, `data/README.md`). Built into the binary:
//! Census runs in closed networks and never fetches it.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub(crate) code: String,
    pub(crate) en: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) ja: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Data {
    countries: Vec<Entry>,
    states: Vec<Entry>,
}

pub(crate) struct Geo {
    pub(crate) countries: Vec<Entry>,
    states_by_country: HashMap<String, Vec<Entry>>,
    by_code: HashMap<String, Entry>,
}

pub(crate) fn geo() -> &'static Geo {
    static GEO: OnceLock<Geo> = OnceLock::new();
    GEO.get_or_init(|| {
        // The file is part of the source tree; a parse failure is a build mistake, caught by
        // the test below before it could ship.
        let data: Data = serde_json::from_str(include_str!("../data/geo.json")).unwrap_or(Data {
            countries: Vec::new(),
            states: Vec::new(),
        });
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
        Geo {
            countries: data.countries,
            states_by_country,
            by_code,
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
    }
}
