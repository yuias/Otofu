//! Generates the message tables from the web editor's catalogue, so that the
//! two front ends share one set of strings and a misspelled key does not
//! compile, and embeds the Windows icon. The messages only the app shows are
//! in `messages/`: the web bundle keeps every message of its own catalogue,
//! since a label is looked up there by a key built at run time.

use std::{collections::BTreeMap, env, fs, path::Path};

fn main() {
    let manifest = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).to_path_buf();
    let read = |locale: &str| -> BTreeMap<String, serde_json::Value> {
        let mut catalogue = BTreeMap::new();
        for dir in [
            manifest.join("../../web/messages"),
            manifest.join("messages"),
        ] {
            let path = dir.join(format!("{locale}.json"));
            println!("cargo:rerun-if-changed={}", path.display());
            let text =
                fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let messages: BTreeMap<String, serde_json::Value> =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            for (key, value) in messages {
                assert!(
                    catalogue.insert(key.clone(), value).is_none() || key == "$schema",
                    "{}: {key} is in both catalogues",
                    path.display()
                );
            }
        }
        catalogue
    };
    let english = read("en");
    let japanese = read("ja");

    let text_of = |locale: &str, key: &str, value: &serde_json::Value| -> String {
        let text = value
            .as_str()
            .unwrap_or_else(|| panic!("{locale}.json: {key} is not a string"));
        check_parameters(text).unwrap_or_else(|e| panic!("{locale}.json: {key}: {e}"));
        text.to_owned()
    };

    // The English file decides which messages exist. A message the Japanese file
    // lacks is empty there, which a unit test reports by name.
    let keys: Vec<&String> = english.keys().filter(|key| *key != "$schema").collect();
    let mut code = String::from(
        "/// A message of the shared catalogue.\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum Msg {\n",
    );
    for key in &keys {
        code += &format!("    {},\n", camel_case(key));
    }
    code += "}\n\nimpl Msg {\n    pub const ALL: [Msg; ";
    code += &format!("{}] = [\n", keys.len());
    for key in &keys {
        code += &format!("        Msg::{},\n", camel_case(key));
    }
    code += "    ];\n\n    /// The catalogue key, for failure messages.\n    pub fn key(self) -> &'static str {\n        match self {\n";
    for key in &keys {
        code += &format!("            Msg::{} => {key:?},\n", camel_case(key));
    }
    code += "        }\n    }\n}\n\n";
    for (name, locale, catalogue) in [("EN", "en", &english), ("JA", "ja", &japanese)] {
        code += &format!("static {name}: [&str; {}] = [\n", keys.len());
        for key in &keys {
            let text = catalogue
                .get(*key)
                .map(|value| text_of(locale, key, value))
                .unwrap_or_default();
            code += &format!("    {text:?},\n");
        }
        code += "];\n\n";
    }

    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("messages.rs");
    fs::write(out, code).unwrap();

    // The resource compiler exists only on a Windows host, so a cross check for
    // Windows from another system skips the icon.
    #[cfg(windows)]
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        println!("cargo:rerun-if-changed=icon/otofu.ico");
        winresource::WindowsResource::new()
            .set_icon("icon/otofu.ico")
            .compile()
            .unwrap();
    }
}

/// `menu_import_midi` -> `MenuImportMidi`.
fn camel_case(key: &str) -> String {
    key.split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect()
}

/// The only parameter syntax is `{name}`; anything else with a brace in it is
/// something the app's lookup would print literally.
fn check_parameters(text: &str) -> Result<(), String> {
    let mut rest = text;
    while let Some(open) = rest.find(['{', '}']) {
        let after = &rest[open..];
        let name_end = after
            .strip_prefix('{')
            .and_then(|inner| inner.find('}'))
            .ok_or_else(|| format!("unmatched brace in {text:?}"))?;
        let name = &after[1..=name_end];
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            return Err(format!("unsupported parameter {{{name}}} in {text:?}"));
        }
        rest = &after[name_end + 2..];
    }
    Ok(())
}
