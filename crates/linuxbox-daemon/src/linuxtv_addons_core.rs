#![forbid(unsafe_code)]
//! Pure XML repository parser for Kodi streaming addon dependencies.

use std::collections::BTreeMap;

use crate::linuxtv_setup_core::parse_version_tuple;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoAddonEntry {
    pub id: String,
    pub version: String,
    pub zip_url: String,
    pub reqs: Vec<(String, bool)>,
    pub repo: String,
}

fn xml_attr(tag: &str, name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let needle = format!("{name}={quote}");
        if let Some(pos) = tag.find(&needle) {
            let rest = &tag[pos + needle.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(rest[..end].trim().to_string());
            }
        }
    }
    None
}

fn extract_tag_inner<'a>(body: &'a str, tag: &str) -> Option<&'a str> {
    let start_pat = format!("<{tag}>");
    let end_pat = format!("</{tag}>");
    let start = body.find(&start_pat)? + start_pat.len();
    let end = body[start..].find(&end_pat)? + start;
    Some(body[start..end].trim())
}

fn is_broken_addon(body: &str) -> bool {
    let Some(ext_pos) = body.find("xbmc.addon.metadata") else {
        return false;
    };
    let ext_slice = &body[ext_pos..];
    let ext_end = ext_slice.find("</extension>").unwrap_or(ext_slice.len());
    ext_slice[..ext_end].contains("<broken")
}

/// Parses `<addon>` entries from a Kodi repository `addons.xml`, retaining the highest version.
pub fn parse_addons_xml(
    xml: &str,
    repo_name: &str,
    datadir: &str,
    catalog: &mut BTreeMap<String, RepoAddonEntry>,
) {
    let mut cursor = 0usize;
    while let Some(rel_start) = xml[cursor..].find("<addon ") {
        let start = cursor + rel_start;
        let Some(rel_gt) = xml[start..].find('>') else { break };
        let open_tag = &xml[start..=(start + rel_gt)];
        let body_start = start + rel_gt + 1;
        let (body, next_cursor) = if open_tag.ends_with("/>") {
            ("", body_start)
        } else if let Some(rel_end) = xml[body_start..].find("</addon>") {
            (&xml[body_start..body_start + rel_end], body_start + rel_end + "</addon>".len())
        } else {
            break;
        };
        cursor = next_cursor;

        let id = xml_attr(open_tag, "id").unwrap_or_default();
        let ver = xml_attr(open_tag, "version").unwrap_or_default();
        if id.is_empty() || ver.is_empty() || is_broken_addon(body) {
            continue;
        }
        let rel_path = body
            .find("xbmc.addon.metadata")
            .and_then(|pos| extract_tag_inner(&body[pos..], "path"))
            .map(|p| p.trim_start_matches('/').to_string())
            .filter(|p| !p.is_empty());
        let base = datadir.trim_end_matches('/');
        let zip_url = match rel_path {
            Some(p) => format!("{base}/{p}"),
            None => format!("{base}/{id}/{id}-{ver}.zip"),
        };
        let mut reqs = Vec::new();
        if let Some(req_body) = extract_tag_inner(body, "requires") {
            let mut rcur = 0usize;
            while let Some(rpos) = req_body[rcur..].find("<import ") {
                let istart = rcur + rpos;
                let Some(rend) = req_body[istart..].find('>') else { break };
                let tag = &req_body[istart..=(istart + rend)];
                if let Some(dep_id) = xml_attr(tag, "addon").filter(|s| !s.is_empty()) {
                    let optional = xml_attr(tag, "optional")
                        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
                    reqs.push((dep_id, optional));
                }
                rcur = istart + rend + 1;
            }
        }
        let replace = catalog
            .get(&id)
            .is_none_or(|cur| parse_version_tuple(&ver) > parse_version_tuple(&cur.version));
        if replace {
            catalog.insert(
                id.clone(),
                RepoAddonEntry { id, version: ver, zip_url, reqs, repo: repo_name.to_string() },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_addons_xml_skips_broken_and_picks_highest_version() {
        let xml = r#"<addons>
            <addon id="a.ok" version="1.2.0"><requires><import addon="b.dep" optional="true"/></requires><extension point="xbmc.addon.metadata"><path>zips/a-1.2.0.zip</path></extension></addon>
            <addon id="a.ok" version="1.1.0"><extension point="xbmc.addon.metadata"><path>zips/a-1.1.0.zip</path></extension></addon>
            <addon id="a.bad" version="2.0.0"><extension point="xbmc.addon.metadata"><broken>dead</broken></extension></addon>
        </addons>"#;
        let mut cat = BTreeMap::new();
        parse_addons_xml(xml, "repo1", "https://example.org/data/", &mut cat);
        assert!(!cat.contains_key("a.bad"));
        let entry = cat.get("a.ok").unwrap();
        assert_eq!(entry.version, "1.2.0");
        assert_eq!(entry.zip_url, "https://example.org/data/zips/a-1.2.0.zip");
        assert_eq!(entry.reqs, vec![("b.dep".to_string(), true)]);
    }
}
