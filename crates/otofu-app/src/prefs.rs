//! What the user chose and the app remembers between runs.

use eframe::Storage;
use serde::{Deserialize, Serialize};

const KEY: &str = "otofu.prefs";

/// The colour the page is shown on. Only the screen changes: a PDF is written
/// on white paper whatever is chosen here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Paper {
    #[default]
    Neutral,
    Warm,
    White,
}

/// A field missing from what was stored takes its default, so that a field
/// added in a later version does not discard the choices already made.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub paper: Paper,
}

impl Prefs {
    /// The stored choices, or the defaults where there are none or they cannot
    /// be read.
    pub fn load(storage: Option<&dyn Storage>) -> Self {
        storage
            .and_then(|storage| eframe::get_value(storage, KEY))
            .unwrap_or_default()
    }

    pub fn save(&self, storage: &mut dyn Storage) {
        eframe::set_value(storage, KEY, self);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[derive(Default)]
    struct Memory(HashMap<String, String>);

    impl Storage for Memory {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }

        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_owned(), value);
        }

        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }

        fn flush(&mut self) {}
    }

    #[test]
    fn prefs_round_trip() {
        let mut storage = Memory::default();
        assert_eq!(Prefs::load(Some(&storage)), Prefs::default());

        let chosen = Prefs { paper: Paper::Warm };
        chosen.save(&mut storage);
        assert_eq!(Prefs::load(Some(&storage)), chosen);

        // Storage written before a field existed still loads.
        storage.set_string(KEY, "()".to_owned());
        assert_eq!(Prefs::load(Some(&storage)), Prefs::default());
    }
}
