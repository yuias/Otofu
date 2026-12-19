//! The UI messages: the web editor's catalogue (`web/messages`) and the ones
//! only the app shows (`messages/`).

use std::sync::atomic::{AtomicU8, Ordering};

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locale {
    En,
    Ja,
}

/// Like paraglide's global `m.*`, the language is one process-wide setting.
static CURRENT: AtomicU8 = AtomicU8::new(Locale::En as u8);

impl Locale {
    /// The language of a BCP 47 tag such as `ja-JP`, if the app has it.
    pub fn from_tag(tag: &str) -> Option<Locale> {
        match tag.split(['-', '_']).next()?.to_ascii_lowercase().as_str() {
            "en" => Some(Locale::En),
            "ja" => Some(Locale::Ja),
            _ => None,
        }
    }

    /// The stored choice, otherwise the system's language, otherwise English.
    pub fn resolve(stored: Option<Locale>, system: Option<&str>) -> Locale {
        stored
            .or_else(|| system.and_then(Locale::from_tag))
            .unwrap_or(Locale::En)
    }

    /// [`Locale::resolve`] against the operating system's language.
    pub fn initial(stored: Option<Locale>) -> Locale {
        Locale::resolve(stored, sys_locale::get_locale().as_deref())
    }

    pub fn current() -> Locale {
        match CURRENT.load(Ordering::Relaxed) {
            0 => Locale::En,
            _ => Locale::Ja,
        }
    }

    pub fn set(self) {
        CURRENT.store(self as u8, Ordering::Relaxed);
    }
}

/// A message in the current language.
pub fn tr(msg: Msg) -> &'static str {
    let table = match Locale::current() {
        Locale::En => &EN,
        Locale::Ja => &JA,
    };
    table[msg as usize]
}

/// A message with its `{name}` parameters filled in. A parameter the message
/// does not use is ignored; one it names and the caller omits stays as written.
pub fn trf(msg: Msg, params: &[(&str, &str)]) -> String {
    params
        .iter()
        .fold(tr(msg).to_owned(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parameter names, sorted: a translation may reorder them.
    fn parameters(text: &str) -> Vec<&str> {
        let mut names: Vec<&str> = text
            .split('{')
            .skip(1)
            .filter_map(|rest| rest.split('}').next())
            .collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn every_english_message_has_a_japanese_one() {
        for msg in Msg::ALL {
            let (en, ja) = (EN[msg as usize], JA[msg as usize]);
            assert!(!en.is_empty(), "{} is empty in English", msg.key());
            assert!(!ja.is_empty(), "{} has no Japanese", msg.key());
            assert_eq!(
                parameters(en),
                parameters(ja),
                "{} differs in parameters",
                msg.key()
            );
        }
    }

    #[test]
    fn parameters_are_filled_by_name() {
        Locale::En.set();
        assert_eq!(
            trf(Msg::AppUnsavedTitle, &[("name", "Étude.otofu")]),
            "Save changes to Étude.otofu?"
        );
        assert_eq!(
            trf(Msg::StatusOpened, &[("count", "3"), ("name", "a.otofu")]),
            "a.otofu — pages: 3"
        );
    }

    #[test]
    fn a_japanese_system_locale_reads_japanese() {
        assert_eq!(Locale::resolve(None, Some("ja-JP")), Locale::Ja);
        assert_eq!(Locale::resolve(None, Some("ja_JP.UTF-8")), Locale::Ja);
        assert_eq!(Locale::resolve(None, Some("fr-FR")), Locale::En);
        assert_eq!(Locale::resolve(None, None), Locale::En);
        // The stored choice wins over the system.
        assert_eq!(Locale::resolve(Some(Locale::En), Some("ja-JP")), Locale::En);
    }
}
