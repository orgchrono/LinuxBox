#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::env;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU8, Ordering};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub enum Locale {
    EnUs,
    PtBr,
    EsEs,
}

impl Locale {
    pub const ALL: [Self; 3] = [Self::EnUs, Self::PtBr, Self::EsEs];

    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::PtBr => "pt-BR",
            Self::EsEs => "es-ES",
        }
    }

    #[must_use]
    pub fn kodi_code(self) -> &'static str {
        match self {
            Self::EnUs => "en_gb",
            Self::PtBr => "pt_br",
            Self::EsEs => "es_es",
        }
    }

    #[must_use]
    pub fn from_tag(raw: &str) -> Option<Self> {
        let normalized = raw
            .trim()
            .split('.')
            .next()
            .unwrap_or("")
            .replace('_', "-")
            .to_ascii_lowercase();
        if normalized.is_empty() {
            return None;
        }
        if normalized == "pt" || normalized.starts_with("pt-") {
            Some(Self::PtBr)
        } else if normalized == "es" || normalized.starts_with("es-") {
            Some(Self::EsEs)
        } else if normalized == "en" || normalized.starts_with("en-") || normalized == "c" || normalized == "posix" {
            Some(Self::EnUs)
        } else {
            None
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::EnUs => 0,
            Self::PtBr => 1,
            Self::EsEs => 2,
        }
    }

    fn from_u8(val: u8) -> Self {
        match val {
            1 => Self::PtBr,
            2 => Self::EsEs,
            _ => Self::EnUs,
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/generated.rs"));

static ACTIVE_LOCALE: AtomicU8 = AtomicU8::new(0);

pub fn set_locale(locale: Locale) {
    ACTIVE_LOCALE.store(locale.as_u8(), Ordering::Relaxed);
}

#[must_use]
pub fn current_locale() -> Locale {
    Locale::from_u8(ACTIVE_LOCALE.load(Ordering::Relaxed))
}

fn is_neutral_posix_locale(raw: &str) -> bool {
    let base = raw
        .trim()
        .split(['.', '@'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    base == "c" || base == "posix"
}

#[must_use]
pub fn detect_locale_with_env<F>(
    cli_lang: Option<&str>,
    config_locale: Option<&str>,
    default_lang: &str,
    mut get_env: F,
) -> Locale
where
    F: FnMut(&str) -> Option<String>,
{
    if let Some(raw) = cli_lang
        && let Some(loc) = Locale::from_tag(raw)
    {
        return loc;
    }
    if let Some(raw) = get_env("LINUXBOX_LANG")
        && let Some(loc) = Locale::from_tag(&raw)
    {
        return loc;
    }
    if let Some(raw) = config_locale
        && let Some(loc) = Locale::from_tag(raw)
    {
        return loc;
    }
    for env_key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(raw) = get_env(env_key)
            && !is_neutral_posix_locale(&raw)
            && let Some(loc) = Locale::from_tag(&raw)
        {
            return loc;
        }
    }
    Locale::from_tag(default_lang).unwrap_or(Locale::EnUs)
}

#[must_use]
pub fn detect_locale(
    cli_lang: Option<&str>,
    config_locale: Option<&str>,
    default_lang: &str,
) -> Locale {
    detect_locale_with_env(cli_lang, config_locale, default_lang, |k| env::var(k).ok())
}

#[must_use]
pub fn t(key: MsgKey) -> &'static str {
    translate(current_locale(), key)
}

#[must_use]
pub fn t_locale(locale: Locale, key: MsgKey) -> &'static str {
    translate(locale, key)
}

#[must_use]
pub fn tf(key: MsgKey, args: &[(&str, &str)]) -> String {
    tf_locale(current_locale(), key, args)
}

#[must_use]
pub fn tf_locale(locale: Locale, key: MsgKey, args: &[(&str, &str)]) -> String {
    format_template(translate(locale, key), args)
}

fn format_template(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after_brace = &rest[start + 1..];
        if let Some(end) = after_brace.find('}') {
            let name = &after_brace[..end];
            if let Some((_, val)) = args.iter().find(|(k, _)| *k == name) {
                out.push_str(val);
            } else {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
            rest = &after_brace[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct I18nLocaleMeta {
    pub tag: String,
    pub kodi_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct I18nCatalogSchema {
    pub schema_version: u32,
    pub default_locale: String,
    pub supported_locales: Vec<I18nLocaleMeta>,
    pub messages: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>,
    pub kodi_po: BTreeMap<String, BTreeMap<String, String>>,
}

#[must_use]
pub fn build_i18n_catalog(default_locale: &str) -> I18nCatalogSchema {
    let supported_locales = Locale::ALL
        .iter()
        .map(|loc| I18nLocaleMeta {
            tag: loc.tag().to_string(),
            kodi_code: loc.kodi_code().to_string(),
        })
        .collect();

    let mut messages: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>> = BTreeMap::new();
    let mut kodi_po: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();

    for &loc in &Locale::ALL {
        let mut loc_sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for &key in ALL_KEYS {
            let (section, name) = msg_section_key(key);
            loc_sections
                .entry(section.to_string())
                .or_default()
                .insert(name.to_string(), translate(loc, key).to_string());
        }
        messages.insert(loc.tag().to_string(), loc_sections);

        let mut po_map = BTreeMap::new();
        for &(id, key) in ALL_KODI_ENTRIES {
            po_map.insert(id.to_string(), translate(loc, key).to_string());
        }
        kodi_po.insert(loc.kodi_code().to_string(), po_map);
    }

    I18nCatalogSchema {
        schema_version: 1,
        default_locale: default_locale.to_string(),
        supported_locales,
        messages,
        kodi_po,
    }
}

/// Serializes the full i18n catalog and Kodi `.po` map to pretty JSON.
///
/// # Errors
/// Returns an error if `serde_json` serialization fails.
pub fn export_i18n_json(default_locale: &str) -> Result<String, serde_json::Error> {
    let catalog = build_i18n_catalog(default_locale);
    Ok(serde_json::to_string_pretty(&catalog)? + "\n")
}

fn po_escape(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

#[must_use]
pub fn export_kodi_po(locale: Locale) -> String {
    let mut out = String::new();
    out.push_str("# LinuxBox Kodi Skin strings (generated from SSOT i18n)\n");
    out.push_str("msgid \"\"\n");
    out.push_str("msgstr \"\"\n");
    out.push_str("\"Project-Id-Version: skin.linuxbox\\n\"\n");
    out.push_str("\"MIME-Version: 1.0\\n\"\n");
    out.push_str("\"Content-Type: text/plain; charset=UTF-8\\n\"\n");
    out.push_str("\"Content-Transfer-Encoding: 8bit\\n\"\n");
    let _ = writeln!(out, "\"Language: {}\\n\"\n", locale.kodi_code());

    for &(id, key) in ALL_KODI_ENTRIES {
        let en = translate(Locale::EnUs, key);
        let tr = translate(locale, key);
        let msgstr = if locale == Locale::EnUs || tr == en {
            ""
        } else {
            tr
        };
        let _ = writeln!(out, "msgctxt \"#{id}\"");
        let _ = writeln!(out, "msgid \"{}\"", po_escape(en));
        let _ = writeln!(out, "msgstr \"{}\"\n", po_escape(msgstr));
    }
    out
}
