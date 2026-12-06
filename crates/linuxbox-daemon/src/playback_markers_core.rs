#![forbid(unsafe_code)]
//! Deterministic pure planner for Skip Intro, Skip Credits, and Next Episode prompts.

use serde_json::{Value, json};

pub const LABEL_SKIP_INTRO: u32 = 32101;
pub const LABEL_NEXT_EPISODE: u32 = 32102;
pub const LABEL_SKIP_CREDITS: u32 = 32103;

#[derive(Debug, Clone)]
pub struct RawSkip {
    pub from: u64,
    pub to: u64,
}

#[derive(Debug, Clone)]
pub struct PlaybackPlanInput {
    pub total_sec: u64,
    pub has_next_episode: bool,
    pub next_file: Option<String>,
    pub skips: Vec<RawSkip>,
    pub upnext_offset: Option<u64>,
    pub credits_fallback_tail_sec: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptWindow {
    pub id: String,
    pub kind: String,
    pub start_sec: u64,
    pub end_sec: u64,
    pub target_sec: u64,
    pub next_file: Option<String>,
    pub label_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackPlan {
    pub windows: Vec<PromptWindow>,
}

pub fn parse_plan_input_json(raw: &str) -> Result<PlaybackPlanInput, String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("Invalid JSON: {e}"))?;
    let Some(obj) = val.as_object() else { return Err("Expected JSON object".into()) };
    let total_sec = obj.get("total_sec").and_then(Value::as_u64).ok_or("Missing total_sec")?;
    let has_next_episode = obj.get("has_next_episode").and_then(Value::as_bool).unwrap_or(false);
    let next_file = obj.get("next_file").and_then(Value::as_str).map(ToString::to_string);
    let upnext_offset = obj.get("upnext_offset").and_then(Value::as_u64);
    let credits_fallback_tail_sec = obj.get("credits_fallback_tail_sec").and_then(Value::as_u64);
    let skips = obj
        .get("skips")
        .and_then(Value::as_array)
        .map_or_default(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let m = item.as_object()?;
                    let from = m.get("from").and_then(Value::as_u64)?;
                    let to = m.get("to").and_then(Value::as_u64).unwrap_or(0);
                    Some(RawSkip { from, to })
                })
                .collect()
        });
    Ok(PlaybackPlanInput { total_sec, has_next_episode, next_file, skips, upnext_offset, credits_fallback_tail_sec })
}

pub fn plan_to_json(plan: &PlaybackPlan) -> Value {
    let wins: Vec<Value> = plan
        .windows
        .iter()
        .map(|w| {
            json!({
                "id": w.id,
                "kind": w.kind,
                "start_sec": w.start_sec,
                "end_sec": w.end_sec,
                "target_sec": w.target_sec,
                "next_file": w.next_file,
                "label_id": w.label_id,
            })
        })
        .collect();
    json!({ "windows": wins })
}

fn is_intro_skip(s: &RawSkip, total_sec: u64) -> bool {
    s.from < total_sec / 2 && s.to > s.from + 5 && s.to + 30 < total_sec
}

fn is_credits_skip(s: &RawSkip, total_sec: u64) -> bool {
    if is_intro_skip(s, total_sec) {
        return false;
    }
    s.to == 0
        || s.to + 5 >= total_sec
        || (total_sec >= 300 && s.from >= total_sec.saturating_sub(900).max(total_sec * 75 / 100))
}

/// Computes deterministic non-overlapping prompt windows for an active video item.
pub fn build_playback_plan(input: &PlaybackPlanInput) -> PlaybackPlan {
    let total_sec = input.total_sec;
    if total_sec == 0 {
        return PlaybackPlan { windows: Vec::new() };
    }

    let mut windows: Vec<PromptWindow> = Vec::new();
    let mut sorted = input.skips.clone();
    sorted.sort_by_key(|s| s.from);

    for (idx, s) in sorted.iter().enumerate() {
        if !is_intro_skip(s, total_sec) {
            continue;
        }
        let end_sec = (s.from + 22).min(s.to.saturating_sub(2));
        if end_sec <= s.from || windows.last().is_some_and(|prev| s.from < prev.end_sec) {
            continue;
        }
        windows.push(PromptWindow {
            id: format!("intro_{idx}"),
            kind: "skip_intro".to_string(),
            start_sec: s.from,
            end_sec,
            target_sec: s.to,
            next_file: None,
            label_id: LABEL_SKIP_INTRO,
        });
    }

    let next_file = input.next_file.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string);
    let has_next = input.has_next_episode || next_file.is_some();
    let intro_end_bound = windows.last().map_or(0, |w| w.end_sec);

    if has_next && let Some(off) = input.upnext_offset && off > 0 && off < total_sec {
        let start_sec = off.max(intro_end_bound);
        if start_sec < total_sec {
            windows.push(PromptWindow {
                id: "next_upnext".to_string(),
                kind: "next_episode".to_string(),
                start_sec,
                end_sec: total_sec,
                target_sec: total_sec,
                next_file,
                label_id: LABEL_NEXT_EPISODE,
            });
        }
        return PlaybackPlan { windows };
    }

    if let Some(s) = sorted.iter().find(|s| is_credits_skip(s, total_sec)) {
        if has_next {
            let start_sec = s.from.min(total_sec.saturating_sub(5)).max(intro_end_bound);
            if start_sec < total_sec {
                windows.push(PromptWindow {
                    id: "credits_next".to_string(),
                    kind: "next_episode".to_string(),
                    start_sec,
                    end_sec: total_sec,
                    target_sec: total_sec,
                    next_file,
                    label_id: LABEL_NEXT_EPISODE,
                });
            }
            return PlaybackPlan { windows };
        }
        if s.to > s.from + 5 && s.to + 5 < total_sec {
            let end_sec = (s.from + 20).min(s.to.saturating_sub(2));
            if end_sec > s.from && s.from >= intro_end_bound {
                windows.push(PromptWindow {
                    id: "skip_credits".to_string(),
                    kind: "skip_credits".to_string(),
                    start_sec: s.from,
                    end_sec,
                    target_sec: s.to,
                    next_file: None,
                    label_id: LABEL_SKIP_CREDITS,
                });
            }
        }
        return PlaybackPlan { windows };
    }

    if has_next && total_sec >= 600 {
        let tail = input.credits_fallback_tail_sec.unwrap_or(45).clamp(15, 120);
        let start_sec = total_sec.saturating_sub(tail).max(intro_end_bound);
        if start_sec < total_sec {
            windows.push(PromptWindow {
                id: "tail_next".to_string(),
                kind: "next_episode".to_string(),
                start_sec,
                end_sec: total_sec,
                target_sec: total_sec,
                next_file,
                label_id: LABEL_NEXT_EPISODE,
            });
        }
    }

    PlaybackPlan { windows }
}

/// Classifies a container chapter title into `"skip_intro"` or `"next_episode"`.
pub fn classify_chapter_name(name: &str) -> Option<&'static str> {
    let low = name.trim().to_lowercase();
    if low.is_empty() {
        return None;
    }
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| matches!(*w, "intro" | "opening" | "recap" | "abertura" | "resumo"))
        || ["opening", "abertura", "recap", "resumo"].iter().any(|tok| low.contains(tok))
    {
        return Some("skip_intro");
    }
    if words.iter().any(|w| matches!(*w, "credits" | "créditos" | "creditos" | "ending" | "outro" | "encerramento"))
        || ["credits", "créditos", "creditos", "encerramento"].iter().any(|tok| low.contains(tok))
    {
        return Some("next_episode");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disney_intro_and_credits_produce_deterministic_windows() {
        let input = parse_plan_input_json(
            r#"{"total_sec":1800,"has_next_episode":true,"next_file":"plugin://slyguy.disney.plus/?_=play&id=ep2","skips":[{"from":45,"to":105},{"from":1680,"to":0}]}"#,
        ).unwrap();
        let plan = build_playback_plan(&input);
        assert_eq!(plan.windows.len(), 2);
        assert_eq!(plan.windows[0].kind, "skip_intro");
        assert_eq!((plan.windows[0].start_sec, plan.windows[0].end_sec, plan.windows[0].target_sec), (45, 67, 105));
        assert_eq!(plan.windows[0].label_id, LABEL_SKIP_INTRO);
        assert_eq!(plan.windows[1].kind, "next_episode");
        assert_eq!((plan.windows[1].start_sec, plan.windows[1].end_sec), (1680, 1800));
        assert_eq!(plan.windows[1].label_id, LABEL_NEXT_EPISODE);
    }

    #[test]
    fn post_credits_scene_without_next_episode_emits_skip_credits() {
        let input = PlaybackPlanInput {
            total_sec: 7200,
            has_next_episode: false,
            next_file: None,
            skips: vec![RawSkip { from: 6900, to: 7120 }],
            upnext_offset: None,
            credits_fallback_tail_sec: None,
        };
        let plan = build_playback_plan(&input);
        assert_eq!(plan.windows.len(), 1);
        assert_eq!(plan.windows[0].kind, "skip_credits");
        assert_eq!((plan.windows[0].start_sec, plan.windows[0].end_sec, plan.windows[0].target_sec), (6900, 6920, 7120));
        assert_eq!(plan.windows[0].label_id, LABEL_SKIP_CREDITS);
    }

    #[test]
    fn playlist_episode_without_server_markers_falls_back_to_tail_only() {
        let input = PlaybackPlanInput {
            total_sec: 2400,
            has_next_episode: true,
            next_file: None,
            skips: vec![],
            upnext_offset: None,
            credits_fallback_tail_sec: Some(45),
        };
        let plan = build_playback_plan(&input);
        assert_eq!(plan.windows.len(), 1);
        assert_eq!(plan.windows[0].kind, "next_episode");
        assert_eq!((plan.windows[0].start_sec, plan.windows[0].end_sec), (2355, 2400));
    }

    #[test]
    fn classify_chapter_distinguishes_opening_from_end_credits() {
        assert_eq!(classify_chapter_name("Opening Credits"), Some("skip_intro"));
        assert_eq!(classify_chapter_name("Abertura"), Some("skip_intro"));
        assert_eq!(classify_chapter_name("Previously On... (Recap)"), Some("skip_intro"));
        assert_eq!(classify_chapter_name("End Credits"), Some("next_episode"));
        assert_eq!(classify_chapter_name("Créditos Finais"), Some("next_episode"));
        assert_eq!(classify_chapter_name("Introduction to Darth Maul"), None);
        assert_eq!(classify_chapter_name("Chapter 3"), None);
    }
}
