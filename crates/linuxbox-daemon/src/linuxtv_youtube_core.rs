#![forbid(unsafe_code)]
//! Pure patchers for `plugin.video.youtube` OAuth polling and localization catalogs.

const YT_SLOWDOWN_MARKER: &str = "# linuxbox-yt-slowdown-fix";

const YT_OLD_LOOP: &str = concat!(
    "                for _ in range(steps):\n",
    "                    progress_dialog.update()\n",
    "                    json_data = client.request_access_token(\n",
    "                        token_idx, device_code\n",
    "                    )\n",
    "                    if not json_data:\n",
    "                        break\n\n",
    "                    logging.debug('Requesting access token: {data!p}',\n",
    "                                  data=json_data)\n\n",
    "                    if 'error' not in json_data:\n",
    "                        access_token = json_data.get('access_token', '')\n",
    "                        refresh_token = json_data.get('refresh_token', '')\n",
    "                        if not access_token and not refresh_token:\n",
    "                            expiry = 0\n",
    "                        else:\n",
    "                            expiry = int(json_data.get('expires_in', 3600))\n",
    "                        new_token = (access_token, expiry, refresh_token)\n",
    "                        break\n\n",
    "                    if json_data['error'] != 'authorization_pending':\n",
    "                        message = json_data['error']\n",
    "                        title = '%s: %s' % (context.get_name(), message)\n",
    "                        ui.show_notification(message, title)\n",
    "                        logging.error_trace('Access token request error - %s',\n",
    "                                            message)\n",
    "                        break\n\n",
    "                    if progress_dialog.is_aborted():\n",
    "                        break\n\n",
    "                    context.sleep(interval)",
);

const YT_NEW_LOOP: &str = concat!(
    "                for _ in range(steps):\n",
    "                    # linuxbox-yt-slowdown-fix\n",
    "                    waited = 0.0\n",
    "                    while waited < float(interval) and not progress_dialog.is_aborted():\n",
    "                        context.sleep(0.5)\n",
    "                        waited += 0.5\n",
    "                    if progress_dialog.is_aborted():\n",
    "                        break\n",
    "                    progress_dialog.update()\n",
    "                    try:\n",
    "                        json_data = client.request_access_token(\n",
    "                            token_idx, device_code\n",
    "                        )\n",
    "                    except LoginException as exc:\n",
    "                        err_txt = repr(exc).lower()\n",
    "                        if 'slow_down' in err_txt:\n",
    "                            interval = min(interval + 5, 15)\n",
    "                            continue\n",
    "                        if 'authorization_pending' in err_txt:\n",
    "                            continue\n",
    "                        raise\n",
    "                    if not json_data:\n",
    "                        break\n\n",
    "                    logging.debug('Requesting access token: {data!p}',\n",
    "                                  data=json_data)\n\n",
    "                    if 'error' not in json_data:\n",
    "                        access_token = json_data.get('access_token', '')\n",
    "                        refresh_token = json_data.get('refresh_token', '')\n",
    "                        if not access_token and not refresh_token:\n",
    "                            expiry = 0\n",
    "                        else:\n",
    "                            expiry = int(json_data.get('expires_in', 3600))\n",
    "                        new_token = (access_token, expiry, refresh_token)\n",
    "                        break\n\n",
    "                    if json_data['error'] == 'slow_down':\n",
    "                        interval = min(interval + 5, 15)\n",
    "                        continue\n",
    "                    if json_data['error'] != 'authorization_pending':\n",
    "                        message = json_data['error']\n",
    "                        title = '%s: %s' % (context.get_name(), message)\n",
    "                        ui.show_notification(message, title)\n",
    "                        logging.error_trace('Access token request error - %s',\n",
    "                                            message)\n",
    "                        break",
);

const YT_PARTIAL_MARKER: &str = "# linuxbox-yt-partial-fix";
const YT_V3_GUARD_MARKER: &str = "# linuxbox-yt-v3-guard";
const YT_CHANNEL_V3_MARKER: &str = "# linuxbox-yt-channel-v3-guard";
const YT_RAMCACHE_BACK_MARKER: &str = "# linuxbox-yt-ramcache-back";
const YT_URI_GUARD_MARKER: &str = "# linuxbox-yt-uri-guard";

const YT_OLD_CHANNEL_MINE: &str = concat!(
    "        if self.logged_in:\n",
    "            context = self._context\n",
    "            function_cache = context.get_function_cache()",
);

const YT_NEW_CHANNEL_MINE: &str = concat!(
    "        if self.logged_in and bool(getattr(self, '_configs', {}).get('user', {}).get('key')):  # linuxbox-yt-channel-v3-guard\n",
    "            context = self._context\n",
    "            function_cache = context.get_function_cache()",
);

const YT_OLD_TOKEN_STATUS: &str = concat!(
    "                if token:\n",
    "                    token_status |= 2\n",
    "                elif token_type != 'dev':\n",
    "                    token_status |= 1",
);

const YT_NEW_TOKEN_STATUS: &str = concat!(
    "                if token:\n",
    "                    token_status |= 2\n",
    "                elif token_type != 'dev' and (token_type != 'user' or bool(type(self)._configs.get('user', {}).get('key'))):  # linuxbox-yt-partial-fix\n",
    "                    token_status |= 1",
);

const YT_V3_MENUS: [&str; 7] = [
    "SHOW_MY_CHANNEL",
    "SHOW_LIKED",
    "SHOW_DISLIKED",
    "SHOW_PLAYLISTS",
    "SHOW_SAVED_PLAYLISTS",
    "SHOW_SUBSCRIPTIONS",
    "SHOW_BROWSE_CHANNELS",
];

/// Patches `plugin.video.youtube`'s `yt_login.py` to wait `interval` before polling and handle `slow_down`.
#[must_use]
pub fn patch_youtube_yt_login_py(src: &str) -> Option<String> {
    if src.contains(YT_SLOWDOWN_MARKER) || !src.contains(YT_OLD_LOOP) {
        return None;
    }
    Some(src.replacen(YT_OLD_LOOP, YT_NEW_LOOP, 1))
}

/// Treats `YouTube` as logged in when TV/VR OAuth tokens are active without a personal Data API v3 key.
#[must_use]
pub fn patch_youtube_login_client_py(src: &str) -> Option<String> {
    if src.contains(YT_PARTIAL_MARKER) || !src.contains(YT_OLD_TOKEN_STATUS) {
        return None;
    }
    Some(src.replacen(YT_OLD_TOKEN_STATUS, YT_NEW_TOKEN_STATUS, 1))
}

/// Skips `get_channel_by_identifier('mine')` when no Data API v3 user key is configured.
#[must_use]
pub fn patch_youtube_data_client_py(src: &str) -> Option<String> {
    if src.contains(YT_CHANNEL_V3_MARKER) || !src.contains(YT_OLD_CHANNEL_MINE) {
        return None;
    }
    Some(src.replacen(YT_OLD_CHANNEL_MINE, YT_NEW_CHANNEL_MINE, 1))
}

/// Guards `xbmc_context.py::is_plugin_path` when `Container.FolderPath` returns a boolean instead of `str`.
#[must_use]
pub fn patch_youtube_xbmc_context_py(src: &str) -> Option<String> {
    if src.contains(YT_URI_GUARD_MARKER) {
        return None;
    }
    let mut out = src.to_string();
    let mut changed = false;
    for (old, new) in [
        (
            "            return uri.startswith(tuple(paths))",
            "            return isinstance(uri, str) and uri.startswith(tuple(paths))  # linuxbox-yt-uri-guard",
        ),
        (
            "        return uri.startswith(uri_path)",
            "        return isinstance(uri, str) and uri.startswith(uri_path)  # linuxbox-yt-uri-guard",
        ),
    ] {
        if out.contains(old) {
            out = out.replacen(old, new, 1);
            changed = true;
        }
    }
    changed.then_some(out)
}

/// Routes `Watch Later` and `History` locally, hides API-v3-only menus, and enables Back RAM cache.
#[must_use]
pub fn patch_youtube_provider_py(src: &str) -> Option<String> {
    let mut out = src.to_string();
    let mut changed = false;
    let old_root = "        logged_in = provider.get_client(context).logged_in";
    if !out.contains(YT_V3_GUARD_MARKER) && out.contains(old_root) {
        let new_root = concat!(
            "        _yt_client = provider.get_client(context)\n",
            "        logged_in = _yt_client.logged_in\n",
            "        _has_v3 = bool(getattr(_yt_client, '_configs', {}).get('user', {}).get('key'))  # linuxbox-yt-v3-guard\n",
            "        _v3_logged_in = bool(logged_in and _has_v3)",
        );
        out = out
            .replacen(old_root, new_root, 1)
            .replacen(
                "        watch_later_id = logged_in and access_manager.get_watch_later_id()\n        history_id = logged_in and access_manager.get_watch_history_id()",
                "        watch_later_id = _v3_logged_in and access_manager.get_watch_later_id()\n        history_id = _v3_logged_in and access_manager.get_watch_history_id()",
                1,
            );
        for key in YT_V3_MENUS {
            let old_if = format!("        if logged_in and settings_bool(settings.{key}, True):");
            let new_if = format!("        if _v3_logged_in and settings_bool(settings.{key}, True):");
            out = out.replace(&old_if, &new_if);
        }
        changed = true;
    }
    if !out.contains(YT_RAMCACHE_BACK_MARKER) {
        let old_root_c = "            provider.CACHE_TO_DISC: False,\n        }";
        let new_root_c = "            provider.CACHE_TO_DISC: True,  # linuxbox-yt-ramcache-back\n        }";
        if out.contains(old_root_c) {
            out = out.replacen(old_root_c, new_root_c, 1);
            changed = true;
        }
        let old_search_c = concat!(
            "        options = {\n",
            "            self.CACHE_TO_DISC: False,\n",
            "            self.CONTENT_TYPE: {\n",
            "                'content_type': (\n",
            "                    CONTENT.VIDEO_CONTENT\n",
            "                    if search_type == 'video' else",
        );
        let new_search_c = concat!(
            "        options = {\n",
            "            self.CACHE_TO_DISC: search_type == 'video',  # linuxbox-yt-ramcache-back\n",
            "            self.CONTENT_TYPE: {\n",
            "                'content_type': (\n",
            "                    CONTENT.VIDEO_CONTENT\n",
            "                    if search_type == 'video' else",
        );
        if out.contains(old_search_c) {
            out = out.replacen(old_search_c, new_search_c, 1);
            changed = true;
        }
    }
    changed.then_some(out)
}

fn po_translations(lang: &str) -> Option<[(&'static str, &'static str); 3]> {
    match lang {
        "pt_br" => Some([
            ("30546", "Faça login e conclua todas as solicitações de autorização"),
            ("30547", "Você poderá ser solicitado a entrar e autorizar o acesso para que este add-on funcione corretamente."),
            ("30548", "Falha no processo de autorização. Verifique o log para mais detalhes.[CR][CR]Instruções: [B]https://ytaddon.page.link/keys[/B]"),
        ]),
        "es_es" => Some([
            ("30546", "Inicia sesión y completa todas las solicitudes de autorización"),
            ("30547", "Es posible que se te pida iniciar sesión y autorizar el acceso para que este complemento funcione correctamente."),
            ("30548", "Error en el proceso de autorización. Revisa el registro para más información.[CR][CR]Instrucciones: [B]https://ytaddon.page.link/keys[/B]"),
        ]),
        "en_us" => Some([
            ("30546", "Please sign in and complete all access authorization prompts"),
            ("30547", "You may be prompted to sign in and enable access to multiple applications so that this addon can function properly."),
            ("30548", "Authorization process failed. Check the log for more information about this message.[CR][CR]Refer to the wiki for detailed setup instructions: [B]https://ytaddon.page.link/keys[/B]"),
        ]),
        _ => None,
    }
}

/// Fills missing translations and fixes UK "authorisation" spelling in `YouTube` `strings.po`.
#[must_use]
pub fn patch_youtube_strings_po(src: &str, lang: &str) -> Option<String> {
    let items = po_translations(lang)?;
    let mut lines: Vec<String> = src.lines().map(ToString::to_string).collect();
    let mut cur_id: Option<String> = None;
    let mut changed = false;

    for line in &mut lines {
        let trim = line.trim();
        if let Some(rest) = trim.strip_prefix("msgctxt \"#")
            && let Some(id) = rest.strip_suffix('"')
        {
            cur_id = Some(id.to_string());
        } else if trim == "msgstr \"\""
            && let Some(ref cid) = cur_id
            && let Some(&(_, want)) = items.iter().find(|&&(id, _)| id == cid)
        {
            *line = format!("msgstr \"{want}\"");
            changed = true;
            cur_id = None;
        } else if trim.starts_with("msgstr ") {
            cur_id = None;
        }
    }
    if !changed {
        return None;
    }
    let mut out = lines.join("\n");
    if src.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_yt_login_slow_down_idempotently() {
        let src = format!("def f():\n    with ui.create_progress_dialog() as pd:\n{YT_OLD_LOOP}\n");
        let p1 = patch_youtube_yt_login_py(&src).expect("should patch upstream loop");
        assert!(p1.contains("# linuxbox-yt-slowdown-fix"));
        assert!(p1.contains("interval = min(interval + 5, 15)"));
        assert!(patch_youtube_yt_login_py(&p1).is_none());
    }

    #[test]
    fn patches_po_catalogs_and_fixes_authorisation_spelling() {
        let po = concat!(
            "msgctxt \"#30546\"\n",
            "msgid \"Please sign in and complete all access authorisation prompts\"\n",
            "msgstr \"\"\n\n",
            "msgctxt \"#30547\"\n",
            "msgid \"You may be prompted...\"\n",
            "msgstr \"\"\n\n",
            "msgctxt \"#30548\"\n",
            "msgid \"Authorisation process failed...\"\n",
            "msgstr \"\"\n",
        );
        let pt = patch_youtube_strings_po(po, "pt_br").unwrap();
        assert!(pt.contains("msgstr \"Faça login e conclua todas as solicitações de autorização\""));
        assert!(patch_youtube_strings_po(&pt, "pt_br").is_none());

        let en = patch_youtube_strings_po(po, "en_us").unwrap();
        assert!(en.contains("msgstr \"Authorization process failed."));
        assert!(patch_youtube_strings_po(&en, "en_us").is_none());
    }

    #[test]
    fn patches_login_client_and_provider_v3_guards_idempotently() {
        let lc = format!("class C:\n    def f(self):\n{YT_OLD_TOKEN_STATUS}\n");
        let lc1 = patch_youtube_login_client_py(&lc).expect("should patch login_client");
        assert!(lc1.contains("# linuxbox-yt-partial-fix") && lc1.contains("_configs.get('user', {}).get('key')"));
        assert!(patch_youtube_login_client_py(&lc1).is_none());

        let prov = concat!(
            "def on_root(provider, context, re_match):\n",
            "        logged_in = provider.get_client(context).logged_in\n",
            "        watch_later_id = logged_in and access_manager.get_watch_later_id()\n",
            "        history_id = logged_in and access_manager.get_watch_history_id()\n",
            "        if logged_in and settings_bool(settings.SHOW_MY_CHANNEL, True): pass\n",
            "        if logged_in and settings_bool(settings.SHOW_LIKED, True): pass\n",
            "        if logged_in and settings_bool(settings.SHOW_DISLIKED, True): pass\n",
            "        if logged_in and settings_bool(settings.SHOW_PLAYLISTS, True): pass\n",
            "        if logged_in and settings_bool(settings.SHOW_SAVED_PLAYLISTS, True): pass\n",
            "        if logged_in and settings_bool(settings.SHOW_SUBSCRIPTIONS, True): pass\n",
            "        if logged_in and settings_bool(settings.SHOW_BROWSE_CHANNELS, True): pass\n",
            "        if logged_in and settings_bool(settings.SHOW_SIGN_OUT, True): pass\n",
        );
        let p1 = patch_youtube_provider_py(prov).expect("should patch provider");
        assert!(p1.contains("# linuxbox-yt-v3-guard"));
        assert!(p1.contains("watch_later_id = _v3_logged_in and access_manager.get_watch_later_id()"));
        assert!(p1.contains("history_id = _v3_logged_in and access_manager.get_watch_history_id()"));
        assert_eq!(p1.matches("_v3_logged_in and settings_bool").count(), 7);
        assert!(p1.contains("if logged_in and settings_bool(settings.SHOW_SIGN_OUT, True):"));
        assert!(patch_youtube_provider_py(&p1).is_none());

        let dc = format!("class YouTubeDataClient:\n    def set_access_token(self):\n{YT_OLD_CHANNEL_MINE}\n");
        let dc1 = patch_youtube_data_client_py(&dc).expect("should patch data_client");
        assert!(dc1.contains("# linuxbox-yt-channel-v3-guard"));
        assert!(patch_youtube_data_client_py(&dc1).is_none());

        let xc = "def f(uri, paths, uri_path):\n            return uri.startswith(tuple(paths))\n        return uri.startswith(uri_path)\n";
        let xc1 = patch_youtube_xbmc_context_py(xc).expect("should guard uri.startswith");
        assert!(xc1.contains("isinstance(uri, str)") && patch_youtube_xbmc_context_py(&xc1).is_none());
    }
}
