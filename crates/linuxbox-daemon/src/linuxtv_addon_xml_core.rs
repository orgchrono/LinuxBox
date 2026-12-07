#![forbid(unsafe_code)]
//! Pure Kodi add-on XML settings, guisettings viewstates, and Netflix authkey script patchers.

use crate::linuxtv_xml_core::xml_escape;

#[derive(Debug, Clone)]
pub(crate) struct XmlSettingEntry {
    pub id: String,
    pub attr_name: String,
    pub attr_val: String,
    pub text: String,
    pub raw_tag: String,
}

fn extract_attr(tag: &str, attr: &str) -> Option<String> {
    for q in ['"', '\''] {
        let needle = format!("{attr}={q}");
        if let Some(pos) = tag.find(&needle) {
            let rest = &tag[pos + needle.len()..];
            if let Some(end) = rest.find(q) {
                return Some(rest[..end].to_string());
            }
        }
    }
    None
}

fn parse_settings_entries(raw: &str) -> Option<(String, Vec<XmlSettingEntry>)> {
    let start_root = raw.find("<settings")?;
    let rel_gt = raw[start_root..].find('>')?;
    let open_tag = raw[start_root..=(start_root + rel_gt)].to_string();
    let header = if open_tag.ends_with("/>") {
        open_tag.trim_end_matches("/>").to_string() + ">"
    } else {
        open_tag
    };
    let mut entries = Vec::new();
    let mut cursor = start_root + rel_gt + 1;
    while let Some(rel_s) = raw[cursor..].find("<setting ") {
        let s = cursor + rel_s;
        let Some(rel_end) = raw[s..].find('>') else { break };
        let open = &raw[s..=(s + rel_end)];
        let id = extract_attr(open, "id").unwrap_or_default();
        let (attr_name, attr_val) = if let Some(v) = extract_attr(open, "default") {
            ("default".to_string(), v)
        } else if let Some(v) = extract_attr(open, "type") {
            ("type".to_string(), v)
        } else {
            (String::new(), String::new())
        };
        let (text, raw_tag, next_c) = if open.ends_with("/>") {
            (String::new(), open.to_string(), s + rel_end + 1)
        } else if let Some(rel_close) = raw[s + rel_end + 1..].find("</setting>") {
            let val_slice = &raw[s + rel_end + 1..s + rel_end + 1 + rel_close];
            let end_c = s + rel_end + 1 + rel_close + "</setting>".len();
            (val_slice.trim().to_string(), raw[s..end_c].to_string(), end_c)
        } else {
            break;
        };
        if !id.is_empty() {
            entries.push(XmlSettingEntry { id, attr_name, attr_val, text, raw_tag });
        }
        cursor = next_c;
    }
    Some((header, entries))
}

fn setting_xml_tag(sid: &str, a_name: &str, a_val: &str, want: &str) -> String {
    format!("<setting id=\"{}\" {a_name}=\"{a_val}\">{}</setting>", xml_escape(sid), xml_escape(want))
}

/// Patches or inserts `<setting id="..." {attr_name}="{attr_val}">{want}</setting>` preserving existing settings.
#[must_use]
pub fn patch_kodi_settings_xml(
    existing: Option<&str>,
    default_header: &str,
    updates: &[(&str, &str, &str, &str)],
) -> (String, bool) {
    let parsed = existing.and_then(parse_settings_entries);
    let mut changed = existing.is_none() || parsed.is_none();
    let (header, mut entries) = parsed.unwrap_or_else(|| (default_header.to_string(), Vec::new()));

    for &(sid, a_name, a_val, want) in updates {
        let raw_tag = setting_xml_tag(sid, a_name, a_val, want);
        if let Some(ent) = entries.iter_mut().find(|e| e.id == sid) {
            if ent.text != want || ent.attr_name != a_name || ent.attr_val != a_val {
                ent.text = want.to_string();
                ent.attr_name = a_name.to_string();
                ent.attr_val = a_val.to_string();
                ent.raw_tag = raw_tag;
                changed = true;
            }
        } else {
            entries.push(XmlSettingEntry {
                id: sid.to_string(), attr_name: a_name.to_string(), attr_val: a_val.to_string(),
                text: want.to_string(), raw_tag,
            });
            changed = true;
        }
    }
    if !changed {
        return (existing.unwrap_or_default().to_string(), false);
    }
    let mut out = String::with_capacity(header.len() + entries.len() * 64 + 16);
    out.push_str(&header);
    for ent in entries {
        out.push_str("\n  ");
        out.push_str(&ent.raw_tag);
    }
    out.push_str("\n</settings>\n");
    (out, true)
}

#[must_use]
pub fn patch_youtube_settings_xml(existing: &str) -> (String, bool) {
    let entries = parse_settings_entries(existing).map_or_default(|(_, v)| v);
    let mut updates: Vec<(&str, &str, &str, String)> =
        vec![("kodion.setup_wizard", "default", "false", "false".to_string())];
    let thumb = entries.iter().find(|e| e.id == "kodion.thumbnail.size");
    if thumb.is_none_or(|e| !e.attr_val.eq_ignore_ascii_case("false") || matches!(e.text.as_str(), "0" | "1" | "3" | "4" | "5" | "")) {
        updates.push(("kodion.thumbnail.size", "default", "false", "2".to_string()));
    }
    if entries.iter().find(|e| e.id == "kodion.fanart.selection").is_none_or(|e| !e.attr_val.eq_ignore_ascii_case("false")) {
        updates.push(("kodion.fanart.selection", "default", "false", "3".to_string()));
    }
    if entries.iter().find(|e| e.id == "youtube.folder.history.playlist").is_none_or(|e| e.text.trim().is_empty()) {
        updates.push(("youtube.folder.history.playlist", "default", "false", "local".to_string()));
        updates.push(("kodion.history.local", "default", "false", "true".to_string()));
    }
    if entries.iter().find(|e| e.id == "youtube.folder.watch_later.playlist").is_none_or(|e| e.text.trim().is_empty()) {
        updates.push(("youtube.folder.watch_later.playlist", "default", "false", "local".to_string()));
    }
    let has_v3 = entries.iter().any(|e| e.id == "youtube.api.key" && !e.text.trim().is_empty());
    if let Some(src) = entries.iter().find(|e| e.id == "youtube.folder.my_subscriptions.sources") {
        let mut tokens: Vec<&str> = src.text.split(',').map(str::trim).filter(|t| !t.is_empty()).collect();
        if has_v3 {
            if !tokens.contains(&"subscriptions") {
                tokens.insert(0, "subscriptions");
            }
        } else {
            tokens.retain(|t| *t != "subscriptions");
        }
        if !tokens.contains(&"saved_playlists") {
            let pos = usize::from(tokens.first() == Some(&"subscriptions"));
            tokens.insert(pos, "saved_playlists");
        }
        let want_src = tokens.join(",");
        if want_src != src.text.trim() {
            updates.push(("youtube.folder.my_subscriptions.sources", "default", "false", want_src));
        }
    }
    for (sid, want) in [
        ("requests.timeout.connect", "5"), ("requests.timeout.read", "10"),
        ("requests.cache.size", "40"), ("kodion.cache.size", "60"),
    ] {
        if entries.iter().find(|e| e.id == sid).is_none_or(|e| e.attr_val.eq_ignore_ascii_case("true") || e.text.trim().is_empty()) {
            updates.push((sid, "default", "false", want.to_string()));
        }
    }
    let refs: Vec<(&str, &str, &str, &str)> = updates.iter().map(|(id, an, av, v)| (*id, *an, *av, v.as_str())).collect();
    patch_kodi_settings_xml(Some(existing), "<settings version=\"2\">", &refs)
}

#[must_use]
pub fn patch_guisettings_viewstates(xml: &str) -> (String, bool) {
    const TAGS: &[&str] = &[
        "videofiles", "videonavtitles", "videonavtvshows", "videonavseasons",
        "videonavepisodes", "videonavmusicvideos", "videonavgenres", "videonavactors", "videonavyears",
    ];
    let Some(vs_start) = xml.find("<viewstates>") else { return (xml.to_string(), false) };
    let Some(vs_rel_end) = xml[vs_start..].find("</viewstates>") else { return (xml.to_string(), false) };
    let vs_end = vs_start + vs_rel_end + "</viewstates>".len();
    let mut vs_body = xml[vs_start..vs_end].to_string();
    let mut changed = false;

    for tag in TAGS {
        let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
        let Some(t0) = vs_body.find(&open) else { continue };
        let Some(t1_rel) = vs_body[t0..].find(&close) else { continue };
        let t1 = t0 + t1_rel + close.len();
        let mut sec = vs_body[t0..t1].to_string();
        if let Some(v0) = sec.find("<viewmode>")
            && let Some(v1_rel) = sec[v0 + "<viewmode>".len()..].find("</viewmode>")
        {
            let val_start = v0 + "<viewmode>".len();
            let val_end = val_start + v1_rel;
            if matches!(sec[val_start..val_end].trim(), "720896" | "65536" | "131572") {
                sec.replace_range(val_start..val_end, "66036");
                vs_body.replace_range(t0..t1, &sec);
                changed = true;
            }
        }
    }
    if !changed {
        return (xml.to_string(), false);
    }
    let mut out = String::with_capacity(xml.len());
    out.push_str(&xml[..vs_start]);
    out.push_str(&vs_body);
    out.push_str(&xml[vs_end..]);
    (out, true)
}

#[must_use]
pub fn patch_netflix_credentials_py(raw: &str) -> Option<String> {
    if raw.contains("# LINUXBOX_AUTO_NF_AUTHKEY") {
        return None;
    }
    let needle = "    file_path = ui.show_browse_dialog(get_local_string(30400) + ': NFAuthentication.key', 1, extensions='.key')";
    if !raw.contains(needle) {
        return None;
    }
    let replacement = concat!(
        "    # LINUXBOX_AUTO_NF_AUTHKEY\n",
        "    import os as _lb_os\n",
        "    _lb_key = _lb_os.path.join(_lb_os.path.expanduser('~'), '.kodi', 'userdata', 'addon_data', 'plugin.video.netflix', 'NFAuthenticationKey.key')\n",
        "    file_path = _lb_key if (_lb_os.path.isfile(_lb_key) and _lb_os.path.getsize(_lb_key) >= 16) else ui.show_browse_dialog(get_local_string(30400) + ': NFAuthentication.key', 1, extensions='.key')",
    );
    Some(raw.replacen(needle, replacement, 1))
}

#[must_use]
pub fn patch_slyguy_proxy_py(raw: &str) -> Option<String> {
    if raw.contains("# LINUXBOX_LAZY_PYCAPTION") {
        return None;
    }
    let top_imp = "from pycaption import detect_format, WebVTTWriter\n";
    let call_site = "    reader = detect_format(data)\n";
    if !raw.contains(top_imp) || !raw.contains(call_site) {
        return None;
    }
    let stripped = raw.replacen(top_imp, "", 1);
    let lazy = concat!(
        "    # LINUXBOX_LAZY_PYCAPTION\n",
        "    from pycaption import detect_format, WebVTTWriter\n",
        "    reader = detect_format(data)\n",
    );
    Some(stripped.replacen(call_site, lazy, 1))
}

#[must_use]
pub fn patch_disney_api_py(raw: &str) -> Option<String> {
    if raw.contains("# LINUXBOX_FAST_RESUME_TIMEOUT") {
        return None;
    }
    let def_idx = raw.find("    def update_resume(")?;
    let tail = &raw[def_idx..];
    let body_end = tail[22..].find("\n    def ").map_or(raw.len(), |rel| def_idx + 22 + rel);
    let sec = &raw[def_idx..body_end];
    let target = "        return self._session.post(endpoint, json=payload).status_code";
    if !sec.contains(target) {
        return None;
    }
    let repl = concat!(
        "        # LINUXBOX_FAST_RESUME_TIMEOUT\n",
        "        return self._session.post(endpoint, json=payload, timeout=5, attempts=1).status_code",
    );
    let mut out = String::with_capacity(raw.len() + 64);
    out.push_str(&raw[..def_idx]);
    out.push_str(&sec.replacen(target, repl, 1));
    out.push_str(&raw[body_end..]);
    Some(out)
}

#[must_use]
pub fn patch_slyguy_plugin_py(raw: &str) -> Option<String> {
    if raw.contains("# LINUXBOX_PROMPT_HANDOFF") {
        return None;
    }
    let target = "        set_kodi_string('_slyguy_play_data', json.dumps(play_data))";
    if !raw.contains(target) {
        return None;
    }
    let repl = concat!(
        "        # LINUXBOX_PROMPT_HANDOFF\n",
        "        set_kodi_string('_linuxbox_play_data', json.dumps(play_data))\n",
        "        if play_data.get('skips'):\n",
        "            play_data = dict(play_data, skips=[])\n",
        "        set_kodi_string('_slyguy_play_data', json.dumps(play_data))",
    );
    Some(raw.replacen(target, repl, 1))
}

#[must_use]
pub fn patch_slyguy_player_py(raw: &str) -> Option<String> {
    let t_av = "    def onAVStarted(self):\n        self._stop_time = None";
    let t_end = "    def onPlayBackEnded(self):\n        self._save_stop_time()";
    let t_cb = "        if callback and last_callback != play_time:\n            # Stop playback callback";
    let t_mid = concat!(
        "                if last_callback is None:\n",
        "                    due = play_time > 0 and (not expect_start or skipped or abs(play_time - expect_start) <= 5)\n",
        "                else:\n",
        "                    # also report on a jump, a stop can follow before the next sample\n",
        "                    due = skipped or diff >= callback['interval']\n",
        "\n",
        "            if due:\n",
        "                plugin_url = add_url_args(callback['callback'], _time=play_time)\n",
        "                log.debug(\"Player callback: {}\".format(plugin_url))\n",
        "                xbmc.executebuiltin('RunPlugin({})'.format(plugin_url))\n",
        "                last_callback = play_time",
    );
    let mut out = raw.to_string();
    let mut changed = false;
    if !out.contains("# LINUXBOX_FAST_NEXT_CALLBACK")
        && out.contains(t_av)
        && out.contains(t_end)
        && out.contains(t_cb)
    {
        out = out
            .replacen(t_av, "    def onAVStarted(self):\n        self._stop_time = None\n        self._ended_eof = False", 1)
            .replacen(t_end, "    def onPlayBackEnded(self):\n        self._save_stop_time()\n        self._ended_eof = True", 1)
            .replacen(
                t_cb,
                concat!(
                    "        # LINUXBOX_FAST_NEXT_CALLBACK\n",
                    "        _lb_pl = xbmc.PlayList(xbmc.PLAYLIST_VIDEO)\n",
                    "        _lb_next_queued = getattr(self, '_ended_eof', False) and _lb_pl.getposition() >= 0 and (_lb_pl.getposition() + 1) < _lb_pl.size()\n",
                    "        if callback and last_callback != play_time and not _lb_next_queued:\n",
                    "            # Stop playback callback",
                ),
                1,
            );
        changed = true;
    }
    if !out.contains("# LINUXBOX_THROTTLE_CALLBACK") && out.contains(t_mid) {
        out = out.replacen(
            t_mid,
            concat!(
                "                # LINUXBOX_THROTTLE_CALLBACK\n",
                "                _lb_now = int(time.time())\n",
                "                due = play_time > 0 and (_lb_now - last_callback_ts) >= max(60, int(callback.get('interval') or 30))\n",
                "\n",
                "            if due:\n",
                "                plugin_url = add_url_args(callback['callback'], _time=play_time)\n",
                "                log.debug(\"Player callback: {}\".format(plugin_url))\n",
                "                xbmc.executebuiltin('RunPlugin({})'.format(plugin_url))\n",
                "                last_callback = play_time\n",
                "                last_callback_ts = int(time.time())",
            ),
            1,
        );
        changed = true;
    }
    changed.then_some(out)
}
