#![forbid(unsafe_code)]
//! Pure XML skin patchers for `skin.linuxbox`.

pub use crate::linuxtv_dialog_skin_core::{
    fnv1a64_fingerprint, patch_dialog_addon_settings_xml, patch_dialog_button_menu_xml,
    patch_dialog_confirm_xml, patch_dialog_notification_xml,
};
pub use crate::linuxtv_po_core::{merge_po_catalog, parse_i18n_skin_strings};

fn set_xml_attr(tag: &str, name: &str, val: &str) -> String {
    for q in ['"', '\''] {
        let needle = format!("{name}={q}");
        if let Some(pos) = tag.find(&needle) {
            let vstart = pos + needle.len();
            if let Some(rel_end) = tag[vstart..].find(q) {
                let mut out = String::with_capacity(tag.len() + val.len());
                out.push_str(&tag[..vstart]);
                out.push_str(val);
                out.push_str(&tag[vstart + rel_end..]);
                return out;
            }
        }
    }
    if let Some(gt) = tag.rfind('>') {
        let (head, tail) = tag.split_at(gt);
        return format!("{head} {name}=\"{val}\"{tail}");
    }
    tag.to_string()
}

pub fn patch_skin_addon_xml(base_xml: &str) -> String {
    let Some(start) = base_xml.find("<addon") else { return base_xml.to_string() };
    let Some(rel_gt) = base_xml[start..].find('>') else { return base_xml.to_string() };
    let end = start + rel_gt + 1;
    let mut open_tag = base_xml[start..end].to_string();
    for (k, v) in [
        ("id", "skin.linuxbox"),
        ("version", "1.0.0"),
        ("name", "LinuxBox TV"),
        ("provider-name", "LinuxBox"),
    ] {
        open_tag = set_xml_attr(&open_tag, k, v);
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<addon{}{}",
        open_tag.strip_prefix("<addon").unwrap_or(&open_tag),
        base_xml[end..].trim_end_matches('\n'),
    ) + "\n"
}

pub fn patch_estuary_variables_xml(xml: &str, card_thumb_var: &str) -> Result<String, String> {
    let prefixes = [
        "<variable name=\"LinuxBoxCardThumbVar\"", "<variable name=\"AlpineCardThumbVar\"",
        "<variable name=\"LinuxBoxIconThumbVar\"", "<variable name=\"AlpineIconThumbVar\"",
        "<variable name=\"LinuxBoxCardSubVar\"", "<variable name=\"AlpineCardSubVar\"",
        "<variable name=\"LinuxBoxHeroMetaVar\"", "<variable name=\"AlpineHeroMetaVar\"",
        "<variable name=\"LinuxBoxHeroBadgeVar\"", "<variable name=\"LinuxBoxHubLogoVar\"",
        "<variable name=\"LinuxBoxHeroThumbVar\"",
    ];
    let mut cleaned = xml.to_string();
    for pat in prefixes {
        while let Some(pos) = cleaned.find(pat) {
            let cut_start = cleaned[..pos].trim_end_matches(char::is_whitespace).len();
            let Some(rel_end) = cleaned[pos..].find("</variable>") else { break };
            let after = pos + rel_end + "</variable>".len();
            let cut_end = after + cleaned[after..].find(|c: char| !c.is_whitespace()).unwrap_or(cleaned.len() - after);
            cleaned.replace_range(cut_start..cut_end, "\n");
        }
    }
    if !cleaned.contains("</includes>") {
        return Err("Variables.xml missing </includes>".to_string());
    }
    Ok(cleaned.replacen("</includes>", &format!("\n{card_thumb_var}\n</includes>"), 1))
}

pub fn patch_myvideonav_xml(xml: &str) -> String {
    let mut out = xml.to_string();
    if let Some(pos) = out.find("<defaultcontrol")
        && let Some(gt) = out[pos..].find('>')
        && let Some(end_rel) = out[pos + gt..].find("</defaultcontrol>")
    {
        let inner = out[pos + gt + 1..pos + gt + end_rel].trim();
        if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
            out.replace_range(pos..pos + gt + end_rel + "</defaultcontrol>".len(), "<defaultcontrol>500</defaultcontrol>");
        }
    }
    if let Some(v0) = out.find("<views>")
        && let Some(v1) = out[v0..].find("</views>")
    {
        out.replace_range(v0..v0 + v1 + "</views>".len(), "<views>500,54,51,53,52,50,55,501,502</views>");
    }
    out
}

pub fn patch_view54_infowall_xml(xml: &str) -> String {
    let mut out = xml.replace(
        "<scrolltime tween=\"cubic\" easing=\"out\">500</scrolltime>",
        "<scrolltime tween=\"cubic\" easing=\"out\">180</scrolltime>",
    );
    if let Some(m_start) = out.find("<include name=\"InfoWallEpisodeLayout\">")
        && let Some(m_rel) = out[m_start..].find("</include>")
    {
        let m_end = m_start + m_rel;
        let ep_block = out[m_start..m_end]
            .replace("$VAR[InfoWallThumbVar]", "$VAR[LinuxBoxCardThumbVar]")
            .replace("<aspectratio>scale</aspectratio>", "<aspectratio>keep</aspectratio>");
        out.replace_range(m_start..m_end, &ep_block);
    }
    if let Some(v54_idx) = out.find("<include name=\"View_54_InfoWall\">")
        && let Some(vis_rel) = out[v54_idx..].find("<visible>Container.Content(")
    {
        let vis_start = v54_idx + vis_rel + "<visible>".len();
        if let Some(vis_end_rel) = out[vis_start..].find("</visible>") {
            let vis_end = vis_start + vis_end_rel;
            let mut inner = out[vis_start..vis_end].to_string();
            for tok in ["Container.Content()", "Container.Content(files)", "Container.Content(videos)"] {
                if !inner.contains(tok) {
                    inner.push_str(" | ");
                    inner.push_str(tok);
                }
            }
            out.replace_range(vis_start..vis_end, &inner);
        }
    }
    out
}

pub fn patch_video_osd_xml(xml: &str) -> String {
    xml.replace("time=\"300\"", "time=\"180\"")
}

/// Gives top-right Kodi clock controls safe right margin and fixed alignment width.
pub fn patch_topbar_clock_xml(xml: &str) -> String {
    let lines: Vec<&str> = xml.lines().collect();
    let mut out = Vec::with_capacity(lines.len() + 1);
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        let ind = &line[..line.len() - line.trim_start().len()];
        let prev = i.checked_sub(1).and_then(|j| lines.get(j)).map_or("", |s| s.trim());
        let next = lines.get(i + 1).map_or("", |s| s.trim());
        let p2 = i.checked_sub(2).and_then(|j| lines.get(j)).map_or("", |s| s.trim());
        let p3 = i.checked_sub(3).and_then(|j| lines.get(j)).map_or("", |s| s.trim());
        let want_right48 = (t == "<right>20</right>"
            && matches!(prev, "<align>right</align>" | "<top>0</top>")
            && next == "<height>200</height>")
            || (prev == "<control type=\"grouplist\">"
                && ((t == "<right>10</right>" && next == "<top>70</top>")
                    || (t == "<right>24</right>" && next == "<top>74</top>")));
        if want_right48 {
            out.push(format!("{ind}<right>48</right>"));
        } else if t == "<width>900</width>" && prev == "<orientation>horizontal</orientation>" && p3 == "<right>20</right>" {
            out.push(format!("{ind}<width>960</width>"));
        } else if t == "<width>auto</width>" && p3 == "<font>font_clock</font>" {
            out.push(format!("{ind}<width>280</width>\n{ind}<align>right</align>"));
        } else if t == "<width>600</width>" && p2 == "<right>20</right>" && next == "<align>right</align>" {
            out.push(format!("{ind}<width>280</width>"));
        } else {
            out.push((*line).to_string());
        }
    }
    let mut joined = out.join("\n");
    if xml.ends_with('\n') { joined.push('\n'); }
    joined
}

pub fn patch_includes_perf_hud_xml(xml: &str) -> String {
    let cleaned = xml
        .replace("\t<include file=\"Includes_PerfHud.xml\" />\n", "")
        .replace("<include file=\"Includes_PerfHud.xml\" />", "")
        .replace("<include file=\"Includes_PerfHud.xml\"/>", "");
    if let Some(pos) = cleaned.rfind("</includes>") {
        let mut out = cleaned;
        out.insert_str(pos, "\t<include file=\"Includes_PerfHud.xml\" />\n");
        return out;
    }
    cleaned
}

pub fn patch_window_perf_hud_xml(xml: &str) -> String {
    let cleaned = xml
        .replace("\t\t<include>LinuxBoxPerfHud</include>\n", "")
        .replace("<include>LinuxBoxPerfHud</include>", "");
    if let Some(pos) = cleaned.rfind("</controls>") {
        let mut out = cleaned;
        out.insert_str(pos, "\t\t<include>LinuxBoxPerfHud</include>\n");
        return out;
    }
    cleaned
}

pub fn patch_dialog_seekbar_xml(xml: &str) -> String {
    xml.replace("time=\"300\" delay=\"250\"", "time=\"180\" delay=\"120\"")
        .replace("time=\"300\"", "time=\"180\"")
        .replace("<texture flipy=\"true\">frame/osdfade.png</texture>", "<texture colordiffuse=\"D805080E\">colors/black.png</texture>")
        .replace("<texture>dialogs/dialog-bg-nobo.png</texture>", "<texture colordiffuse=\"E6070A10\">colors/black.png</texture>")
        .replace("<height>16</height>", "<height>10</height>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_skin_xmls_idempotently_and_merges_po() {
        let base = "<?xml version=\"1.0\"?>\n<addon id=\"skin.estuary\" version=\"3.0\" name=\"Estuary\" provider-name=\"Team Kodi\">\n</addon>\n";
        assert!(patch_skin_addon_xml(base).contains("id=\"skin.linuxbox\""));
        let vars = patch_estuary_variables_xml("<includes><variable name=\"AlpineCardThumbVar\">x</variable></includes>", "\t<variable name=\"LinuxBoxCardThumbVar\">y</variable>").unwrap();
        assert!(!vars.contains("AlpineCardThumbVar") && vars.contains("LinuxBoxCardThumbVar"));
        let po = merge_po_catalog("", "pt_BR", &[(32001, "Hello", "Ola")]);
        assert!(po.contains("msgctxt \"#32001\"") && po.contains("msgstr \"Ola\""));
        let inc = "<control type=\"grouplist\">\n\t<top>0</top>\n\t<align>right</align>\n\t<right>20</right>\n\t<height>200</height>\n\t<orientation>horizontal</orientation>\n\t<width>900</width>\n\t<control type=\"label\">\n\t\t<font>font_clock</font>\n\t\t<shadowcolor>text_shadow</shadowcolor>\n\t\t<height>200</height>\n\t\t<width>auto</width>\n\t\t<label>$INFO[System.Time]</label>\n\t</control>\n</control>\n<control type=\"grouplist\">\n\t<right>10</right>\n\t<top>70</top>\n</control>\n";
        let inc1 = patch_topbar_clock_xml(inc);
        assert!(inc1.contains("<right>48</right>") && inc1.contains("<width>960</width>") && inc1.contains("<width>280</width>\n\t\t<align>right</align>") && inc1.matches("<right>48</right>").count() == 2);
        assert_eq!(inc1, patch_topbar_clock_xml(&inc1));
        let ov = "<control type=\"label\">\n\t<font>font_clock</font>\n\t<top>0</top>\n\t<right>20</right>\n\t<height>200</height>\n\t<width>600</width>\n\t<align>right</align>\n\t<label>$INFO[System.Time]</label>\n</control>\n<control type=\"grouplist\">\n\t<right>24</right>\n\t<top>74</top>\n</control>\n";
        let ov1 = patch_topbar_clock_xml(ov);
        assert_eq!(ov1.matches("<right>48</right>").count(), 2);
        assert!(ov1.contains("<width>280</width>\n\t<align>right</align>"));
        assert_eq!(ov1, patch_topbar_clock_xml(&ov1));
    }
}
