//! Generate borrowed UI text, stable contribution IDs and checked format! calls.
//! Build-time embedding keeps the signed Windows payload unchanged.
use serde::Deserialize;
use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

type Catalog = BTreeMap<String, String>;

#[derive(Deserialize)]
struct Locale {
    variant: String,
    name: String,
    code: String,
    alias: String,
    menu_width: u16,
    context_width: u16,
    #[serde(skip)]
    text: Catalog,
}

fn read(name: &str) -> String {
    let path = format!("locales/{name}.json");
    println!("cargo:rerun-if-changed={path}");
    fs::read_to_string(path).unwrap()
}

fn fields(text: &str) -> impl Iterator<Item = &str> {
    text.split('{')
        .skip(1)
        .map(|s| s.split_once('}').expect("Unclosed placeholder").0)
}
fn placeholders(value: &str) -> Vec<&str> {
    let mut parts: Vec<_> = fields(value).collect();
    parts.sort_unstable();
    parts
}
fn validate(source: &Catalog, locale: &Locale) {
    for (key, value) in source {
        let translated = locale
            .text
            .get(key)
            .unwrap_or_else(|| panic!("{} missing {key}", locale.code));
        assert!(
            !translated.trim().is_empty() || !value.is_empty() && value.trim().is_empty(),
            "Empty translation for {key}"
        );
        // Prompt examples include JSON objects, not format arguments.
        if !key.starts_with("ai_output_") {
            assert_eq!(
                placeholders(value),
                placeholders(translated),
                "{} placeholders for {key}",
                locale.code
            );
        }
    }
    assert_eq!(
        source.len(),
        locale.text.len(),
        "{} has extra entries",
        locale.code
    );
}

fn languages(code: &mut String, locales: &[Locale]) {
    code.push_str("#[derive(Clone,Copy,Debug,Default,Eq,PartialEq,Serialize,Deserialize)]\n#[repr(usize)]\npub enum Language {\n");
    // serde's fallback variant must be last.
    for (i, locale) in locales.iter().enumerate().rev() {
        writeln!(
            code,
            "#[serde(rename={:?},alias={:?})]",
            locale.code, locale.alias
        )
        .unwrap();
        if i == 0 {
            code.push_str("#[default]\n#[serde(other)]\n");
        }
        writeln!(code, "{}={i},", locale.variant).unwrap();
    }
    writeln!(
        code,
        "}}\nimpl Language {{pub const ALL:[Self;{}]=[",
        locales.len()
    )
    .unwrap();
    for l in locales {
        writeln!(code, "Self::{},", l.variant).unwrap();
    }
    code.push_str("];\npub fn name(self)-> &'static str { match self {\n");
    for l in locales {
        writeln!(code, "Self::{} => {:?},", l.variant, l.name).unwrap();
    }
    code.push_str("}}\npub fn catalog(self) -> &'static Catalog { match self {\n");
    for l in locales {
        writeln!(
            code,
            "Self::{} => &{},",
            l.variant,
            l.variant.to_uppercase()
        )
        .unwrap();
    }
    code.push_str("}}}\n");
}

fn messages(code: &mut String, locales: &[Locale]) {
    let keys: Vec<_> = locales[0]
        .text
        .keys()
        .filter(|k| !k.starts_with("fmt_"))
        .collect();
    code.push_str("pub struct Catalog {\n");
    code.push_str("pub locale_code: &'static str, pub menu_width: f32, pub context_width: f32,\n");
    for key in &keys {
        writeln!(code, "pub {key}: &'static str,").unwrap();
    }
    code.push_str("}\n");
    for l in locales {
        writeln!(
            code,
            "static {}: Catalog = Catalog {{",
            l.variant.to_uppercase()
        )
        .unwrap();
        writeln!(
            code,
            "locale_code: {:?}, menu_width: {}., context_width: {}.,",
            l.code, l.menu_width, l.context_width
        )
        .unwrap();
        for &key in &keys {
            writeln!(code, "{key}: {:?},", l.text[key]).unwrap();
        }
        code.push_str("};\n");
    }
    // Commands and menu groups live in static slices. Translate only on display.
    code.push_str("pub mod id {\n");
    for key in &keys {
        writeln!(code, "pub const {}: &str = \"@{key}\";", key.to_uppercase()).unwrap();
    }
    code.push_str("}\npub fn localize(id: &str) -> &str { match id {\n");
    for key in &keys {
        writeln!(code, "\"@{key}\" => ui().{key},").unwrap();
    }
    code.push_str("_=>id, } }\n");
}

fn formats(code: &mut String, locales: &[Locale]) {
    code.push_str("#[macro_export]\nmacro_rules! fmt {\n");
    for (key, value) in &locales[0].text {
        let Some(id) = key.strip_prefix("fmt_") else {
            continue;
        };
        // Capture named arguments at the call site. Translators may reorder them.
        let mut names = Vec::new();
        for field in fields(value) {
            let name = field.split(':').next().unwrap();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        let pattern = names
            .iter()
            .map(|n| format!(", ${n}:ident"))
            .collect::<String>();
        let named = names
            .iter()
            .map(|n| format!(", {n}=${n}"))
            .collect::<String>();
        writeln!(
            code,
            "({id}{pattern} $(, $args:expr)* $(,)?) => {{ match $crate::language() {{"
        )
        .unwrap();
        for l in locales {
            writeln!(
                code,
                "$crate::Language::{} => format!({:?} $(, $args)* {named}),",
                l.variant, l.text[key]
            )
            .unwrap();
        }
        code.push_str("} };\n");
    }
    code.push_str("}\n");
}

fn main() {
    let mut locales: Vec<Locale> = serde_json::from_str(&read("languages")).unwrap();
    for locale in &mut locales {
        locale.text = serde_json::from_str(&read(&locale.code)).unwrap();
    }
    for locale in &locales {
        validate(&locales[0].text, locale);
    }
    let mut code = String::new();
    languages(&mut code, &locales);
    messages(&mut code, &locales);
    formats(&mut code, &locales);
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("catalog.rs"),
        code,
    )
    .unwrap();
}
