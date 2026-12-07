#![forbid(unsafe_code)]
//! Pure Kodi dialog XML patchers and deterministic asset fingerprinting for `skin.linuxbox`.

pub const DIALOG_PATCHER_TAG: &[u8] = b"dialog-patch-v6";

/// Computes a deterministic 64-bit FNV-1a fingerprint across ordered byte slices.
pub fn fnv1a64_fingerprint(slices: &[&[u8]]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for s in slices {
        h ^= u64::try_from(s.len()).unwrap_or(u64::MAX);
        h = h.wrapping_mul(0x0100_0000_01b3);
        for &b in *s {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

pub(crate) fn find_balanced_control_end(slice: &str) -> Option<usize> {
    let mut cursor = 0usize;
    let mut depth = 0isize;
    while cursor < slice.len() {
        let next_open = slice[cursor..].find("<control").and_then(|i| {
            let abs = cursor + i;
            let after = slice.as_bytes().get(abs + "<control".len()).copied();
            if matches!(after, Some(b' ' | b'>' | b'/' | b'\t' | b'\n' | b'\r')) {
                Some(abs)
            } else {
                None
            }
        });
        let next_close = slice[cursor..].find("</control>").map(|i| cursor + i);
        match (next_open, next_close) {
            (Some(o), Some(c)) if o < c => {
                let gt_rel = slice[o..].find('>')?;
                let gt_abs = o + gt_rel;
                if !slice[o..=gt_abs].ends_with("/>") {
                    depth += 1;
                }
                cursor = gt_abs + 1;
            }
            (_, Some(c)) => {
                depth -= 1;
                cursor = c + "</control>".len();
                if depth <= 0 {
                    return Some(cursor);
                }
            }
            _ => return None,
        }
    }
    None
}

pub fn patch_dialog_confirm_xml(xml: &str, qr_panel: &str) -> String {
    let mut out = xml
        .replace("<width>915</width>", "<width>1110</width>")
        .replace("<param name=\"width\" value=\"915\" />", "<param name=\"width\" value=\"1110\" />")
        .replace("<width>855</width>", "<width>1050</width>")
        .replace("\n\t\t\t\t\t<param name=\"width\" value=\"360\" />", "")
        .replace("\n\t\t\t\t\t<param name=\"wrapmultiline\" value=\"true\" />", "")
        .replace(
            "<include content=\"DefaultDialogButton\">",
            "<include content=\"DefaultDialogButton\">\n\t\t\t\t\t<param name=\"width\" value=\"360\" />\n\t\t\t\t\t<param name=\"wrapmultiline\" value=\"true\" />",
        );
    while let Some(pos) = out.find("<control type=\"group\" id=\"9950\">") {
        let Some(end_rel) = find_balanced_control_end(&out[pos..]) else { break };
        let cut_start = out[..pos].trim_end_matches(char::is_whitespace).len();
        let after = pos + end_rel;
        let cut_end = after + out[after..].find(|c: char| !c.is_whitespace()).unwrap_or(out.len() - after);
        out.replace_range(cut_start..cut_end, "");
    }
    let mut anim_cursor = 0usize;
    while let Some(rel_pos) = out[anim_cursor..].find("<animation") {
        let a_pos = anim_cursor + rel_pos;
        let Some(end_rel) = out[a_pos..].find("</animation>") else { break };
        let block_end = a_pos + end_rel + "</animation>".len();
        let blk = &out[a_pos..block_end];
        if blk.contains("LinuxBoxQR.Image") || blk.contains("AlpineQR.Image") {
            let cut_start = out[..a_pos].trim_end_matches(char::is_whitespace).len();
            out.replace_range(cut_start..block_end, "");
            anim_cursor = cut_start;
        } else {
            anim_cursor = block_end;
        }
    }
    if let Some(c0) = out.find("<controls>")
        && let Some(g_rel) = out[c0 + "<controls>".len()..].find("<control type=\"group\"")
    {
        let g_pos = c0 + "<controls>".len() + g_rel;
        if let Some(gt_rel) = out[g_pos..].find('>') {
            let insert_pos = g_pos + gt_rel + 1;
            let anim = "\n\t\t\t<animation effect=\"slide\" end=\"-180,0\" time=\"150\" condition=\"!String.IsEmpty(Window(Home).Property(LinuxBoxQR.Image))\">Conditional</animation>";
            out.insert_str(insert_pos, anim);
        }
    }
    if let Some(end_pos) = out.find("</controls>") {
        let trimmed_start = out[..end_pos].trim_end_matches(char::is_whitespace).len();
        out.replace_range(trimmed_start..end_pos, &format!("\n{qr_panel}\n\t"));
    }
    out
}

/// Removes popup fade animations and adds a solid dark scrim behind `DialogAddonSettings`.
pub fn patch_dialog_addon_settings_xml(xml: &str) -> String {
    let mut out = xml
        .replace("\n\t\t\t<include>Animation_DialogPopupVisible</include>", "")
        .replace("<include>Animation_DialogPopupVisible</include>", "")
        .replace("<include>Animation_DialogPopupOpenClose</include>", "<depth>DepthDialog</depth>");
    while let Some(pos) = out.find("<control type=\"image\" id=\"9940\">") {
        let Some(end_rel) = find_balanced_control_end(&out[pos..]) else { break };
        let cut_start = out[..pos].trim_end_matches(char::is_whitespace).len();
        out.replace_range(cut_start..pos + end_rel, "");
    }
    if let Some(c0) = out.find("<controls>") {
        out.insert_str(
            c0 + "<controls>".len(),
            "\n\t\t<control type=\"image\" id=\"9940\">\n\t\t\t<left>0</left>\n\t\t\t<top>0</top>\n\t\t\t<width>1920</width>\n\t\t\t<height>1080</height>\n\t\t\t<texture colordiffuse=\"F005080E\">colors/black.png</texture>\n\t\t</control>",
        );
    }
    out
}

/// Places `DialogNotification.xml` bottom-right (clear of header/ribbon) with clean readable typography.
pub fn patch_dialog_notification_xml(xml: &str) -> String {
    xml.replace("<top>85</top>", "<top>812</top>\n\t\t\t<height>126</height>")
        .replace("<right>0</right>", "<right>36</right>")
        .replace("<width>640</width>", "<width>760</width>")
        .replace("<height>160</height>", "<height>126</height>")
        .replace("<left>25</left>", "<left>26</left>")
        .replace("<top>25</top>", "<top>26</top>")
        .replace("<width>110</width>", "<width>74</width>")
        .replace("<height>110</height>", "<height>74</height>")
        .replace("<aspectratio>stretch</aspectratio>", "<aspectratio>keep</aspectratio>")
        .replace("<left>150</left>", "<left>116</left>")
        .replace("<left>151</left>", "<left>116</left>")
        .replace("<top>40</top>", "<top>24</top>")
        .replace("<height>18</height>", "<height>34</height>")
        .replace("<font>font37</font>", "<font>font13</font>")
        .replace("<top>68</top>", "<top>60</top>")
        .replace("<height>60</height>", "<height>42</height>")
        .replace("<width>450</width>", "<width>604</width>")
        .replace("<font>font27_narrow</font>", "<font>font12</font>")
}

pub fn patch_dialog_button_menu_xml(xml: &str) -> String {
    let mut out = xml.to_string();
    let (b_mark, e_mark) = ("<!-- linuxbox-menu-begin -->", "<!-- linuxbox-menu-end -->");
    if let Some(b0) = out.find(b_mark)
        && let Some(e0_rel) = out[b0..].find(e_mark)
    {
        let cut_start = out[..b0].trim_end_matches(char::is_whitespace).len();
        let after = b0 + e0_rel + e_mark.len();
        let cut_end = after + out[after..].find(|c: char| !c.is_whitespace()).unwrap_or(0);
        out.replace_range(cut_start..cut_end, "\n");
    }
    let snippet = concat!(
        "\n\t\t\t\t\t<!-- linuxbox-menu-begin -->\n",
        "\t\t\t\t\t<item>\n\t\t\t\t\t\t<label>$LOCALIZE[32004]</label>\n\t\t\t\t\t\t<onclick>Dialog.Close(shutdownmenu)</onclick>\n\t\t\t\t\t\t<onclick>NotifyAll(linuxbox,cmd:mode:pcbox)</onclick>\n\t\t\t\t\t</item>\n",
        "\t\t\t\t\t<item>\n\t\t\t\t\t\t<label>$LOCALIZE[32090]</label>\n\t\t\t\t\t\t<onclick>Dialog.Close(shutdownmenu)</onclick>\n\t\t\t\t\t\t<onclick>ActivateWindow(10025,&quot;plugin://plugin.video.linuxbox.ytfree/&quot;,return)</onclick>\n\t\t\t\t\t</item>\n",
        "\t\t\t\t\t<item>\n\t\t\t\t\t\t<label>$LOCALIZE[32072]</label>\n\t\t\t\t\t\t<onclick>Dialog.Close(shutdownmenu)</onclick>\n\t\t\t\t\t\t<onclick>NotifyAll(linuxbox,cmd:status)</onclick>\n\t\t\t\t\t</item>\n",
        "\t\t\t\t\t<item>\n\t\t\t\t\t\t<label>$LOCALIZE[32099]</label>\n\t\t\t\t\t\t<onclick>Dialog.Close(shutdownmenu)</onclick>\n\t\t\t\t\t\t<onclick>NotifyAll(linuxbox,cmd:display_menu)</onclick>\n\t\t\t\t\t</item>\n",
        "\t\t\t\t\t<item>\n\t\t\t\t\t\t<label>$LOCALIZE[32100]</label>\n\t\t\t\t\t\t<onclick>Dialog.Close(shutdownmenu)</onclick>\n\t\t\t\t\t\t<onclick>NotifyAll(linuxbox,cmd:perf_hud_toggle)</onclick>\n\t\t\t\t\t</item>\n",
        "\t\t\t\t\t<item>\n\t\t\t\t\t\t<label>$LOCALIZE[32097]</label>\n\t\t\t\t\t\t<onclick>Dialog.Close(shutdownmenu)</onclick>\n\t\t\t\t\t\t<onclick>NotifyAll(linuxbox,cmd:remote_mapper)</onclick>\n\t\t\t\t\t</item>\n",
        "\t\t\t\t\t<item>\n\t\t\t\t\t\t<label>$LOCALIZE[32098]</label>\n\t\t\t\t\t\t<onclick>Dialog.Close(shutdownmenu)</onclick>\n\t\t\t\t\t\t<onclick>NotifyAll(linuxbox,cmd:dev_mode)</onclick>\n\t\t\t\t\t</item>\n",
        "\t\t\t\t\t<item>\n\t\t\t\t\t\t<label>$LOCALIZE[32105]</label>\n\t\t\t\t\t\t<onclick>Dialog.Close(shutdownmenu)</onclick>\n\t\t\t\t\t\t<onclick>NotifyAll(linuxbox,cmd:wifi_menu)</onclick>\n\t\t\t\t\t</item>\n",
        "\t\t\t\t\t<!-- linuxbox-menu-end -->",
    );
    if let Some(id_pos) = out.find("id=\"9000\"")
        && let Some(cnt_rel) = out[id_pos..].find("<content")
        && let Some(gt_rel) = out[id_pos + cnt_rel..].find('>')
    {
        out.insert_str(id_pos + cnt_rel + gt_rel + 1, snippet);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_dialog_xmls_idempotently_and_fingerprints() {
        let dc = "<controls><control type=\"group\"><width>915</width><param name=\"width\" value=\"915\" /><width>855</width><include content=\"DefaultDialogButton\"><param name=\"id\" value=\"11\" /></include></control></controls>";
        let dc1 = patch_dialog_confirm_xml(dc, "\t<control type=\"group\" id=\"9950\"><control type=\"image\"/></control>");
        assert!(dc1.contains("<width>1110</width>") && dc1.contains("<width>1050</width>") && dc1.contains("<param name=\"width\" value=\"360\" />"));
        assert_eq!(dc1.matches("id=\"9950\"").count(), 1);
        assert_eq!(dc1, patch_dialog_confirm_xml(&dc1, "\t<control type=\"group\" id=\"9950\"><control type=\"image\"/></control>"));

        let da = "<window>\n\t<include>Animation_DialogPopupOpenClose</include>\n\t<controls>\n\t\t<control type=\"group\">\n\t\t\t<include>Animation_DialogPopupVisible</include>\n\t\t</control>\n\t</controls>\n</window>";
        let da1 = patch_dialog_addon_settings_xml(da);
        assert!(!da1.contains("Animation_DialogPopup") && da1.contains("<depth>DepthDialog</depth>") && da1.matches("id=\"9940\"").count() == 1);
        assert_eq!(da1, patch_dialog_addon_settings_xml(&da1));

        let dn = concat!(
            "<control type=\"group\"><top>85</top><right>0</right><width>640</width><height>160</height>",
            "<control type=\"image\" id=\"400\"><left>25</left><top>25</top><width>110</width><height>110</height><aspectratio>stretch</aspectratio></control>",
            "<control type=\"fadelabel\" id=\"401\"><left>150</left><top>40</top><width>450</width><height>18</height><font>font37</font></control>",
            "<control type=\"fadelabel\" id=\"402\"><left>151</left><top>68</top><width>450</width><height>60</height><font>font27_narrow</font></control></control>",
        );
        let dn1 = patch_dialog_notification_xml(dn);
        assert!(dn1.contains("<top>812</top>\n\t\t\t<height>126</height>") && dn1.contains("<right>36</right>") && dn1.contains("<width>760</width>") && dn1.contains("<height>126</height>") && dn1.contains("<width>604</width>") && dn1.contains("<font>font13</font>") && dn1.contains("<font>font12</font>"));
        assert_eq!(dn1, patch_dialog_notification_xml(&dn1));

        assert_eq!(fnv1a64_fingerprint(&[b"abc", b"123"]), fnv1a64_fingerprint(&[b"abc", b"123"]));
        assert_ne!(fnv1a64_fingerprint(&[b"abc", b"123"]), fnv1a64_fingerprint(&[b"ab", b"c123"]));
    }
}
