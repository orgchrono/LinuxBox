#![forbid(unsafe_code)]
//! Pure `.po` translation catalog merger and `i18n.json` `kodi_po` parser for `skin.linuxbox`.

use serde_json::Value;

fn escape_po(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// Merges managed `skin.linuxbox` `.po` string entries while preserving upstream Estuary strings.
#[must_use]
pub fn merge_po_catalog(existing: &str, lang_tag: &str, entries: &[(u32, &str, &str)]) -> String {
    let mut cleaned = existing.to_string();
    let (legacy_begin, legacy_end) = (
        "# --- AlpineBox TV skin strings begin ---",
        "# --- AlpineBox TV skin strings end ---",
    );
    if let Some(b0) = cleaned.find(legacy_begin)
        && let Some(e_rel) = cleaned[b0..].find(legacy_end)
    {
        let h = cleaned[..b0].trim_end_matches('\n').to_string();
        let t = cleaned[b0 + e_rel + legacy_end.len()..]
            .trim_start_matches('\n')
            .to_string();
        cleaned = format!("{h}\n{t}");
    }
    let (bm, em) = (
        "# --- LinuxBox TV skin strings begin ---",
        "# --- LinuxBox TV skin strings end ---",
    );
    let (mut head, tail) = if let Some(b0) = cleaned.find(bm)
        && let Some(e_rel) = cleaned[b0..].find(em)
    {
        (
            cleaned[..b0].trim_end_matches('\n').to_string(),
            cleaned[b0 + e_rel + em.len()..]
                .trim_start_matches('\n')
                .to_string(),
        )
    } else {
        (cleaned.trim_end_matches('\n').to_string(), String::new())
    };
    if head.trim().is_empty() {
        head = format!(
            "# Kodi Media Center language file\n# Addon Name: LinuxBox TV\n# Addon id: skin.linuxbox\nmsgid \"\"\nmsgstr \"\"\n\
             \"MIME-Version: 1.0\\n\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\"Content-Transfer-Encoding: 8bit\\n\"\n\
             \"Language: {lang_tag}\\n\"\n\"Plural-Forms: nplurals=2; plural=(n != 1);\\n\""
        );
    }
    let mut block = vec![bm.to_string()];
    for &(id, src, dst) in entries {
        block.push(String::new());
        block.push(format!("msgctxt \"#{id}\""));
        block.push(format!("msgid \"{}\"", escape_po(src)));
        block.push(format!("msgstr \"{}\"", escape_po(dst)));
    }
    block.push(em.to_string());
    let mut out = format!("{head}\n\n{}\n", block.join("\n"));
    if !tail.trim().is_empty() {
        out.push('\n');
        out.push_str(tail.trim());
        out.push('\n');
    }
    out
}

/// Extracts `(id, en_gb, pt_br, es_es)` tuples from `/etc/linuxbox/i18n.json`.
#[must_use]
pub fn parse_i18n_skin_strings(i18n_json: &Value) -> Vec<(u32, String, String, String)> {
    let Some(po) = i18n_json.get("kodi_po") else {
        return Vec::new();
    };
    let (english_po, portuguese_po, spanish_po) = (po.get("en_gb"), po.get("pt_br"), po.get("es_es"));
    let Some(en_obj) = english_po.and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut ids: Vec<u32> = en_obj.keys().filter_map(|k| k.parse::<u32>().ok()).collect();
    ids.sort_unstable();
    let mut out = Vec::new();
    for idx in ids {
        let key = idx.to_string();
        let en = en_obj.get(&key).and_then(Value::as_str).unwrap_or("");
        if en.is_empty() {
            continue;
        }
        let pt = portuguese_po
            .and_then(|m| m.get(&key))
            .and_then(Value::as_str)
            .unwrap_or(en);
        let es = spanish_po
            .and_then(|m| m.get(&key))
            .and_then(Value::as_str)
            .unwrap_or(en);
        out.push((idx, en.to_string(), pt.to_string(), es.to_string()));
    }
    out
}
