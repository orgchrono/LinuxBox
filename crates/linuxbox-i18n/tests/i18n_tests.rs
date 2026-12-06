use std::collections::BTreeSet;

use linuxbox_i18n::{
    detect_locale, detect_locale_with_env, export_i18n_json, export_kodi_po, msg_key_str,
    msg_placeholders, tf_locale, translate, I18nCatalogSchema, Locale, MsgKey, ALL_KEYS,
    ALL_KODI_ENTRIES,
};

#[test]
fn all_keys_non_empty_and_placeholders_consistent() {
    assert_ne!(ALL_KEYS, []);
    let mut seen_keys = BTreeSet::new();
    for &key in ALL_KEYS {
        assert!(seen_keys.insert(msg_key_str(key)), "duplicate key string");
        let expected_phs = msg_placeholders(key);
        for &loc in &Locale::ALL {
            let txt = translate(loc, key);
            assert!(
                !txt.trim().is_empty(),
                "empty translation for {} in {:?}",
                msg_key_str(key),
                loc
            );
            for &ph in expected_phs {
                let needle = format!("{{{ph}}}");
                assert!(
                    txt.contains(&needle),
                    "translation {} in {:?} missing placeholder {}",
                    msg_key_str(key),
                    loc,
                    needle
                );
            }
        }
    }
}

#[test]
fn kodi_entries_cover_contiguous_32001_to_32105() {
    assert_eq!(ALL_KODI_ENTRIES.len(), 105);
    for (idx, &(id, _)) in ALL_KODI_ENTRIES.iter().enumerate() {
        let offset = u32::try_from(idx).expect("index fits u32");
        assert_eq!(id, 32001 + offset, "gap or out-of-order Kodi string ID");
    }
}

#[test]
fn export_i18n_json_and_kodi_po_roundtrip() {
    let raw = export_i18n_json("en-US").expect("serialize i18n.json");
    assert!(!raw.contains('\r'), "i18n.json export must be pure LF");
    let parsed: I18nCatalogSchema = serde_json::from_str(&raw).expect("parse I18nCatalogSchema");
    assert_eq!(parsed.default_locale, "en-US");
    assert_eq!(parsed.supported_locales.len(), 3);
    assert_eq!(parsed.messages.len(), 3);
    assert_eq!(parsed.kodi_po.get("en_gb").unwrap().len(), 105);
    assert_eq!(parsed.kodi_po.get("pt_br").unwrap().len(), 105);
    assert_eq!(parsed.kodi_po.get("es_es").unwrap().len(), 105);

    for loc in [Locale::PtBr, Locale::EsEs] {
        let po = export_kodi_po(loc);
        assert!(!po.contains('\r'), "kodi .po export must be pure LF");
        for id in 32001..=32105 {
            let marker = format!("msgctxt \"#{id}\"");
            assert!(po.contains(&marker), "missing {marker} in {loc:?}");
        }
    }

    let msg_pt = tf_locale(
        Locale::PtBr,
        MsgKey::CliDeployFinished,
        &[("host", "192.168.100.5")],
    );
    assert!(msg_pt.contains("192.168.100.5"));
    assert!(!msg_pt.contains("{host}"));
}

#[test]
fn detect_locale_respects_priority_chain() {
    assert_eq!(
        detect_locale(Some("es-ES"), Some("pt_BR.UTF-8"), "en-US"),
        Locale::EsEs
    );
    assert_eq!(
        detect_locale_with_env(Some("es-ES"), Some("pt_BR.UTF-8"), "en-US", |k| match k {
            "LINUXBOX_LANG" | "LANG" => Some("pt_BR.UTF-8".into()),
            _ => None,
        }),
        Locale::EsEs
    );
    assert_eq!(
        detect_locale_with_env(None, Some("en_US.UTF-8"), "es-ES", |k| match k {
            "LINUXBOX_LANG" => Some("pt".into()),
            "LANG" => Some("en_US.UTF-8".into()),
            _ => None,
        }),
        Locale::PtBr
    );
    assert_eq!(
        detect_locale_with_env(None, Some("pt_BR.UTF-8"), "en-US", |k| match k {
            "LANG" => Some("es_ES.UTF-8".into()),
            _ => None,
        }),
        Locale::PtBr
    );
    assert_eq!(
        detect_locale_with_env(None, None, "es-ES", |k| match k {
            "LC_ALL" => Some("POSIX".into()),
            "LANG" => Some("C.UTF-8".into()),
            _ => None,
        }),
        Locale::EsEs
    );
    assert_eq!(
        detect_locale_with_env(None, None, "en-US", |k| match k {
            "LANG" => Some("pt_BR.UTF-8".into()),
            _ => None,
        }),
        Locale::PtBr
    );
}
