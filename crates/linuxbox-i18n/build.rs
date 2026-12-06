use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

const LOCALE_FILES: &[(&str, &str, &str)] = &[
    ("EnUs", "en-US", "en-US.toml"),
    ("PtBr", "pt-BR", "pt-BR.toml"),
    ("EsEs", "es-ES", "es-ES.toml"),
];

const EXPECTED_SECTIONS: &[&str] = &["cli", "tui", "errors", "ir", "netflix", "webhub", "kodi", "splash", "accounts"];

type LocaleSections = BTreeMap<String, BTreeMap<String, String>>;

fn extract_placeholders(template: &str) -> Vec<String> {
    let mut vars = Vec::new();
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(end_rel) = template[i + 1..].find('}')
        {
            let inner = &template[i + 1..i + 1 + end_rel];
            if !inner.is_empty()
                && inner
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                vars.push(inner.to_string());
            }
            i += 1 + end_rel + 1;
            continue;
        }
        i += 1;
    }
    vars.sort();
    vars
}

fn to_pascal_ident(section: &str, key: &str) -> String {
    let mut out = String::new();
    for part in [section, key] {
        for segment in part.split(|c: char| !c.is_ascii_alphanumeric()) {
            if segment.is_empty() {
                continue;
            }
            let mut chars = segment.chars();
            if let Some(first) = chars.next() {
                out.push(first.to_ascii_uppercase());
                out.push_str(chars.as_str());
            }
        }
    }
    out
}

fn parse_locale_table(path: &Path) -> LocaleSections {
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed to read i18n file {}: {e}", path.display()));
    let root: toml::Table = toml::from_str(&raw)
        .unwrap_or_else(|e| panic!("failed to parse TOML {}: {e}", path.display()));

    let mut sections = BTreeMap::new();
    for (section, val) in root {
        let table = val.as_table().unwrap_or_else(|| {
            panic!(
                "section [{section}] in {} must be a TOML table",
                path.display()
            )
        });
        let mut entries = BTreeMap::new();
        for (k, v) in table {
            let text = v.as_str().unwrap_or_else(|| {
                panic!(
                    "key {section}.{k} in {} must be a string",
                    path.display()
                )
            });
            assert!(
                !text.trim().is_empty(),
                "translation {section}.{k} in {} must not be empty",
                path.display()
            );
            entries.insert(k.clone(), text.to_string());
        }
        sections.insert(section, entries);
    }
    sections
}

fn validate_locales(parsed: &[(&str, &str, LocaleSections)]) {
    let (_, base_tag, base_sections) = &parsed[0];
    let expected_section_set: BTreeSet<String> =
        EXPECTED_SECTIONS.iter().map(|s| (*s).to_string()).collect();
    let base_section_set: BTreeSet<String> = base_sections.keys().cloned().collect();
    assert_eq!(
        base_section_set, expected_section_set,
        "base locale {base_tag} sections mismatch"
    );

    let kodi_entries = &base_sections["kodi"];
    for id in 32001..=32104 {
        let k = format!("s{id}");
        assert!(
            kodi_entries.contains_key(&k),
            "missing kodi.{k} in {base_tag}"
        );
    }

    for (_, tag, sections) in &parsed[1..] {
        let sec_set: BTreeSet<String> = sections.keys().cloned().collect();
        assert_eq!(
            sec_set, base_section_set,
            "locale {tag} sections do not match {base_tag}"
        );
        for (sec, base_map) in base_sections {
            let loc_map = &sections[sec];
            let base_keys: BTreeSet<&String> = base_map.keys().collect();
            let loc_keys: BTreeSet<&String> = loc_map.keys().collect();
            assert_eq!(
                loc_keys, base_keys,
                "locale {tag} keys in section [{sec}] do not match {base_tag}"
            );
            for (k, base_str) in base_map {
                let loc_str = &loc_map[k];
                let base_ph = extract_placeholders(base_str);
                let loc_ph = extract_placeholders(loc_str);
                assert_eq!(
                    loc_ph, base_ph,
                    "placeholder mismatch for {sec}.{k} in {tag}: expected {base_ph:?}, got {loc_ph:?}"
                );
            }
        }
    }
}

fn emit_generated_rs(parsed: &[(&str, &str, LocaleSections)]) -> String {
    let (_, _, base_sections) = &parsed[0];
    let mut code = String::new();
    code.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]\n");
    code.push_str("#[allow(non_camel_case_types)]\n");
    code.push_str("pub enum MsgKey {\n");

    let mut ordered_keys: Vec<(String, String, String)> = Vec::new();
    let mut kodi_pairs: Vec<(u32, String)> = Vec::new();
    let mut seen_idents: BTreeSet<String> = BTreeSet::new();

    for (sec, map) in base_sections {
        for key in map.keys() {
            let ident = to_pascal_ident(sec, key);
            assert!(
                seen_idents.insert(ident.clone()),
                "duplicate MsgKey variant {ident} from {sec}.{key}"
            );
            let _ = writeln!(code, "    {ident},");
            if sec == "kodi"
                && let Some(num_str) = key.strip_prefix('s')
                && let Ok(num) = num_str.parse::<u32>()
            {
                kodi_pairs.push((num, ident.clone()));
            }
            ordered_keys.push((ident, sec.clone(), key.clone()));
        }
    }
    code.push_str("}\n\npub const ALL_KEYS: &[MsgKey] = &[\n");
    for (ident, _, _) in &ordered_keys {
        let _ = writeln!(code, "    MsgKey::{ident},");
    }
    code.push_str("];\n\n");

    kodi_pairs.sort_by_key(|(n, _)| *n);
    code.push_str("pub const ALL_KODI_ENTRIES: &[(u32, MsgKey)] = &[\n");
    for (num, ident) in &kodi_pairs {
        let _ = writeln!(code, "    ({num}, MsgKey::{ident}),");
    }
    code.push_str("];\n\n");

    emit_generated_lookup_fns(&mut code, parsed, base_sections, &ordered_keys);
    code
}

fn emit_generated_lookup_fns(
    code: &mut String,
    parsed: &[(&str, &str, LocaleSections)],
    base_sections: &LocaleSections,
    ordered_keys: &[(String, String, String)],
) {
    let allow = "#[allow(clippy::too_many_lines, clippy::match_same_arms)] // Auto-generated exhaustive enum match\n";
    let _ = write!(code, "#[must_use]\n{allow}pub fn msg_section_key(key: MsgKey) -> (&'static str, &'static str) {{\n    match key {{\n");
    for (ident, sec, k) in ordered_keys {
        let _ = writeln!(code, "        MsgKey::{ident} => ({sec:?}, {k:?}),");
    }
    let _ = write!(code, "    }}\n}}\n\n#[must_use]\n{allow}pub fn msg_key_str(key: MsgKey) -> &'static str {{\n    match key {{\n");
    for (ident, sec, k) in ordered_keys {
        let full = format!("{sec}.{k}");
        let _ = writeln!(code, "        MsgKey::{ident} => {full:?},");
    }
    let _ = write!(code, "    }}\n}}\n\n#[must_use]\n{allow}pub fn msg_placeholders(key: MsgKey) -> &'static [&'static str] {{\n    match key {{\n");
    for (ident, sec, k) in ordered_keys {
        let phs = extract_placeholders(&base_sections[sec][k]);
        let elems: Vec<String> = phs.iter().map(|p| format!("{p:?}")).collect();
        let _ = writeln!(code, "        MsgKey::{ident} => &[{}],", elems.join(", "));
    }
    let _ = write!(code, "    }}\n}}\n\n#[must_use]\n{allow}pub fn translate(locale: Locale, key: MsgKey) -> &'static str {{\n    match locale {{\n");
    for (variant, _, sections) in parsed {
        let _ = writeln!(code, "        Locale::{variant} => match key {{");
        for (ident, sec, k) in ordered_keys {
            let text = &sections[sec][k];
            let _ = writeln!(code, "            MsgKey::{ident} => {text:?},");
        }
        code.push_str("        },\n");
    }
    code.push_str("    }\n}\n");
}

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set");
    let i18n_dir = PathBuf::from(&manifest_dir).join("../../i18n");

    let mut parsed: Vec<(&str, &str, LocaleSections)> = Vec::new();
    for (variant, tag, filename) in LOCALE_FILES {
        let path = i18n_dir.join(filename);
        println!("cargo:rerun-if-changed={}", path.display());
        parsed.push((variant, tag, parse_locale_table(&path)));
    }

    validate_locales(&parsed);
    let code = emit_generated_rs(&parsed);
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    fs::write(out_dir.join("generated.rs"), code)
        .expect("failed to write generated i18n Rust code");
}
