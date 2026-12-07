#![forbid(unsafe_code)]
//! Pure XML/config generators and upgrade checks for Kodi userdata.

pub use crate::linuxtv_addon_xml_core::{
    patch_disney_api_py, patch_guisettings_viewstates, patch_kodi_settings_xml,
    patch_netflix_credentials_py, patch_slyguy_player_py, patch_slyguy_plugin_py,
    patch_slyguy_proxy_py, patch_youtube_settings_xml,
};

pub fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Converts UNIX epoch seconds into `YYYY-MM-DD HH:MM:SS` UTC.
pub fn format_utc_timestamp(unix_secs: u64) -> String {
    let days = i64::try_from(unix_secs / 86_400).unwrap_or(0);
    let rem = unix_secs % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097).clamp(0, 146_096).cast_unsigned();
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe.cast_signed() + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + i64::from(m <= 2);
    format!("{yr:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, (rem % 3600) / 60, rem % 60)
}

pub fn build_advanced_settings_xml(cache_mb: u32) -> String {
    let mem_bytes = u64::from(cache_mb.clamp(16, 128)) * 1024 * 1024;
    format!(
        "<advancedsettings version=\"1.0\">\n\
         \x20\x20<imageres>360</imageres>\n\
         \x20\x20<fanartres>540</fanartres>\n\
         \x20\x20<cache>\n\
         \x20\x20\x20\x20<buffermode>0</buffermode>\n\
         \x20\x20\x20\x20<memorysize>{mem_bytes}</memorysize>\n\
         \x20\x20\x20\x20<readfactor>4.0</readfactor>\n\
         \x20\x20\x20\x20<chunksize>131072</chunksize>\n\
         \x20\x20</cache>\n\
         \x20\x20<network>\n\
         \x20\x20\x20\x20<curlclienttimeout>10</curlclienttimeout>\n\
         \x20\x20\x20\x20<curllowspeedtime>10</curllowspeedtime>\n\
         \x20\x20</network>\n\
         \x20\x20<video>\n\
         \x20\x20\x20\x20<usetimeseeking>true</usetimeseeking>\n\
         \x20\x20\x20\x20<playcountminimumpercent>90</playcountminimumpercent>\n\
         \x20\x20\x20\x20<ignoresecondsatstart>15</ignoresecondsatstart>\n\
         \x20\x20\x20\x20<ignorepercentatend>8</ignorepercentatend>\n\
         \x20\x20</video>\n\
         \x20\x20<gui>\n\
         \x20\x20\x20\x20<algorithmdirtyregions>3</algorithmdirtyregions>\n\
         \x20\x20\x20\x20<smartredraw>true</smartredraw>\n\
         \x20\x20</gui>\n\
         \x20\x20<splash>false</splash>\n\
         </advancedsettings>\n"
    )
}

pub fn build_favourites_xml(items: &[(&str, &str, Option<&str>)]) -> String {
    let mut lines = Vec::with_capacity(items.len() + 2);
    lines.push("<favourites>".to_string());
    for &(label, plugin_url, icon_opt) in items {
        let thumb_attr = match icon_opt {
            Some(icon) if !icon.is_empty() => format!(" thumb=\"{}\"", xml_escape(icon)),
            _ => String::new(),
        };
        let action = format!("ActivateWindow(10025,&quot;{plugin_url}&quot;,return)");
        lines.push(format!("  <favourite name=\"{}\"{thumb_attr}>{action}</favourite>", xml_escape(label)));
    }
    lines.push("</favourites>\n".to_string());
    lines.join("\n")
}

pub fn build_sources_xml(home_str: &str) -> String {
    let sep = if home_str.ends_with('/') { "" } else { "/" };
    let videos = xml_escape(&format!("{home_str}{sep}Videos"));
    let music = xml_escape(&format!("{home_str}{sep}Music"));
    let home = xml_escape(home_str);
    format!(
        "<sources>\n\
         \x20\x20<programs><default pathversion=\"1\"></default></programs>\n\
         \x20\x20<video>\n\
         \x20\x20\x20\x20<default pathversion=\"1\"></default>\n\
         \x20\x20\x20\x20<source><name>Local Videos</name><path pathversion=\"1\">{videos}</path><allowsharing>true</allowsharing></source>\n\
         \x20\x20\x20\x20<source><name>USB &amp; External Media (/mnt)</name><path pathversion=\"1\">/mnt</path><allowsharing>true</allowsharing></source>\n\
         \x20\x20</video>\n\
         \x20\x20<music>\n\
         \x20\x20\x20\x20<default pathversion=\"1\"></default>\n\
         \x20\x20\x20\x20<source><name>Music</name><path pathversion=\"1\">{music}</path><allowsharing>true</allowsharing></source>\n\
         \x20\x20</music>\n\
         \x20\x20<pictures><default pathversion=\"1\"></default></pictures>\n\
         \x20\x20<files>\n\
         \x20\x20\x20\x20<default pathversion=\"1\"></default>\n\
         \x20\x20\x20\x20<source><name>User Home</name><path pathversion=\"1\">{home}</path><allowsharing>true</allowsharing></source>\n\
         \x20\x20\x20\x20<source><name>Mounted Media (/mnt)</name><path pathversion=\"1\">/mnt</path><allowsharing>true</allowsharing></source>\n\
         \x20\x20\x20\x20<source><name>SlyGuy</name><path pathversion=\"1\">https://slyguy.uk/</path><allowsharing>true</allowsharing></source>\n\
         \x20\x20\x20\x20<source><name>CastagnaIT (Netflix)</name><path pathversion=\"1\">https://castagnait.github.io/repository.castagnait/</path><allowsharing>true</allowsharing></source>\n\
         \x20\x20</files>\n\
         </sources>\n"
    )
}

fn between_tags<'a>(txt: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = txt.find(open)? + open.len();
    let end = txt[start..].find(close)? + start;
    Some(&txt[start..end])
}

pub fn should_upgrade_existing(key: &str, txt: &str, has_disney_icon: bool) -> bool {
    match key {
        "favourites.xml" => {
            txt.contains(">Quit<")
                || txt.contains(">Quit()<")
                || (txt.contains("slyguy.disney.plus") && !txt.contains("thumb=") && has_disney_icon)
        }
        "advancedsettings.xml" => {
            !txt.contains("<imageres>360</imageres>")
                || !txt.contains("<fanartres>540</fanartres>")
                || !txt.contains("<ignoresecondsatstart>15</ignoresecondsatstart>")
                || txt.contains("<imageres>720</imageres>")
                || txt.contains("<fanartres>1080</fanartres>")
                || txt.contains("<smartredraw>false</smartredraw>")
                || !txt.contains("<smartredraw>true</smartredraw>")
                || txt.contains("<splash>true</splash>")
                || txt.contains("<algorithmdirtyregions>1</algorithmdirtyregions>")
                || txt.contains("<algorithmdirtyregions>2</algorithmdirtyregions>")
                || txt.contains("<nofliptimeout>")
                || txt.contains("\\\n")
                || txt.contains("<curlclienttimeout>20</curlclienttimeout>")
                || txt.contains("<buffermode>1</buffermode>")
                || txt.contains("<memorysize>31457280</memorysize>")
                || txt.contains("<memorysize>41943040</memorysize>")
                || !txt.contains("<chunksize>131072</chunksize>")
        }
        "inputstream.adaptive/settings.xml" => {
            txt.contains(">720p<")
                || txt.contains(">default</setting>")
                || !txt.contains("overrides.ignore.screen.res")
                || !txt.contains(">4K<")
        }
        "keymaps/linuxbox_remote.xml" => {
            let g_txt = between_tags(txt, "<global>", "</global>").unwrap_or(txt);
            let kb_txt = between_tags(g_txt, "<keyboard>", "</keyboard>").unwrap_or("");
            let fv_txt = between_tags(txt, "<FullscreenVideo>", "</FullscreenVideo>").unwrap_or("");
            let fv_rem = between_tags(fv_txt, "<remote>", "</remote>").unwrap_or("");
            kb_txt.contains("<back>")
                || kb_txt.contains("<tv>")
                || kb_txt.contains("<video>")
                || fv_txt.contains("<keyboard>\n      <back>")
                || kb_txt.contains("<backspace>Back</backspace>")
                || fv_txt.contains("<backspace>Stop</backspace>")
                || fv_txt.contains("<green>ShowSubtitles</green>")
                || !kb_txt.contains("<return mod=\"longpress\">Select</return>")
                || !kb_txt.contains("<menu>noop</menu>")
                || !txt.contains("<home>")
                || !txt.contains("<Home>")
                || !txt.contains("<VideoOSD>")
                || !txt.contains("<FullscreenLiveTV>")
                || !fv_rem.contains("<back>Stop</back>")
                || !txt.contains("<VirtualKeyboard>")
                || !txt.contains("<NumericInput>")
                || !txt.contains("<config>")
                || !txt.contains("<info>")
                || !txt.contains(">AspectRatio<")
                || !txt.contains("<OSDSubtitleSettings>")
                || !txt.contains("<OSDAudioSettings>")
                || !txt.contains("<OSDVideoSettings>")
                || !fv_txt.contains("<return>OSD</return>")
                || fv_txt.contains("<return>PlayPause</return>")
        }
        "keymaps/btv_remote.xml" => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc_advanced_settings_and_patchers() {
        assert_eq!(format_utc_timestamp(0), "1970-01-01 00:00:00");
        assert_eq!(format_utc_timestamp(1_733_356_800), "2024-12-05 00:00:00");
        let adv = build_advanced_settings_xml(24);
        assert!(adv.contains("<memorysize>25165824</memorysize>"));
        assert!(adv.contains("<algorithmdirtyregions>3</algorithmdirtyregions>"));
        assert!(adv.contains("<smartredraw>true</smartredraw>"));
        assert!(!adv.contains("<smartredraw>false</smartredraw>") && !adv.contains("<nofliptimeout>"));
        assert!(should_upgrade_existing("advancedsettings.xml", "<advancedsettings><gui><smartredraw>false</smartredraw></gui></advancedsettings>", false));
        assert!(should_upgrade_existing("advancedsettings.xml", "<advancedsettings><cache><memorysize>41943040</memorysize></cache></advancedsettings>", false));
        assert!(!should_upgrade_existing("advancedsettings.xml", &adv, false));

        let (yt, ch) = patch_youtube_settings_xml(
            "<settings version=\"2\"><setting id=\"kodion.thumbnail.size\" default=\"true\">0</setting><setting id=\"youtube.folder.my_subscriptions.sources\">subscriptions,saved_playlists,bookmark_channels,bookmark_playlists</setting></settings>",
        );
        assert!(ch && yt.contains("id=\"kodion.thumbnail.size\" default=\"false\">2</setting>"));
        assert!(yt.contains("id=\"youtube.folder.history.playlist\" default=\"false\">local</setting>"));
        assert!(yt.contains("id=\"youtube.folder.watch_later.playlist\" default=\"false\">local</setting>"));
        assert!(yt.contains("id=\"youtube.folder.my_subscriptions.sources\" default=\"false\">saved_playlists,bookmark_channels,bookmark_playlists</setting>"));
        assert!(yt.contains("id=\"requests.timeout.connect\" default=\"false\">5</setting>"));
        assert!(yt.contains("id=\"kodion.cache.size\" default=\"false\">60</setting>"));
        let (yt_v3, _) = patch_youtube_settings_xml(
            "<settings version=\"2\"><setting id=\"youtube.api.key\" default=\"false\">KEY</setting><setting id=\"youtube.folder.my_subscriptions.sources\">subscriptions,bookmark_channels,bookmark_playlists</setting></settings>",
        );
        assert!(yt_v3.contains("id=\"youtube.folder.my_subscriptions.sources\" default=\"false\">subscriptions,saved_playlists,bookmark_channels,bookmark_playlists</setting>"));
        let (yt_custom, _) = patch_youtube_settings_xml(
            "<settings version=\"2\"><setting id=\"youtube.folder.history.playlist\" default=\"false\">PL_CUSTOM</setting></settings>",
        );
        assert!(yt_custom.contains(">PL_CUSTOM</setting>"));

        let (vs, vch) = patch_guisettings_viewstates("<guisettings><viewstates><videofiles><viewmode>720896</viewmode></videofiles></viewstates></guisettings>");
        assert!(vch && vs.contains("<viewmode>66036</viewmode>"));
        assert!(!patch_guisettings_viewstates(&vs).1);

        let proxy = "import json\nfrom pycaption import detect_format, WebVTTWriter\ndef f():\n    reader = detect_format(data)\n";
        let p1 = patch_slyguy_proxy_py(proxy).unwrap();
        assert!(!p1.starts_with("import json\nfrom pycaption") && p1.contains("# LINUXBOX_LAZY_PYCAPTION\n    from pycaption import detect_format, WebVTTWriter\n    reader = detect_format(data)"));
        assert!(patch_slyguy_proxy_py(&p1).is_none());

        let api = "class Api:\n    def update_resume(self, a, b, c):\n        return self._session.post(endpoint, json=payload).status_code\n    def logout(self):\n        pass\n";
        let a1 = patch_disney_api_py(api).unwrap();
        assert!(a1.contains("timeout=5, attempts=1") && patch_disney_api_py(&a1).is_none());

        let plugin_src = "def play():\n        set_kodi_string('_slyguy_play_data', json.dumps(play_data))\n";
        let sp1 = patch_slyguy_plugin_py(plugin_src).unwrap();
        assert!(sp1.contains("'_linuxbox_play_data'") && patch_slyguy_plugin_py(&sp1).is_none());

        let player_src = concat!(
            "class Player:\n",
            "    def f(self):\n",
            "            if callback:\n",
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
            "                last_callback = play_time\n",
            "        if callback and last_callback != play_time:\n",
            "            # Stop playback callback\n",
            "            pass\n",
            "    def onPlayBackEnded(self):\n",
            "        self._save_stop_time()\n",
            "    def onAVStarted(self):\n",
            "        self._stop_time = None\n",
        );
        let player_patched = patch_slyguy_player_py(player_src).unwrap();
        assert!(
            player_patched.contains("_lb_next_queued")
                && player_patched.contains("# LINUXBOX_THROTTLE_CALLBACK")
                && player_patched.contains("last_callback_ts = int(time.time())")
                && patch_slyguy_player_py(&player_patched).is_none()
        );

        let v1_only = player_src.replacen(
            "        if callback and last_callback != play_time:\n            # Stop playback callback",
            "        # LINUXBOX_FAST_NEXT_CALLBACK\n        if callback and last_callback != play_time:",
            1,
        );
        let upgraded = patch_slyguy_player_py(&v1_only).unwrap();
        assert!(upgraded.contains("# LINUXBOX_THROTTLE_CALLBACK") && patch_slyguy_player_py(&upgraded).is_none());
    }
}
