"""Persistent audio-track and forced-subtitle upgrade helpers across episodes."""

from __future__ import annotations

import json
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any
from urllib.parse import urlparse


def provider_key_for_url(playing_file: str) -> str:
    """Derive a stable provider namespace for persisting track choices."""
    raw = (playing_file or "").strip()
    if raw.startswith("plugin://"):
        host = urlparse(raw).netloc.strip().lower()
        if host:
            return host
    return "default"


def _lang_family(lang: str) -> str:
    low = (lang or "").strip().lower().replace("_", "-")
    if low in ("pob", "por", "pt", "pt-br", "pt-pt"):
        return "pt"
    if low in ("eng", "en", "en-us", "en-gb"):
        return "en"
    if low in ("spa", "es", "es-es", "es-419", "lat"):
        return "es"
    return low.split("-")[0] if low else ""


def score_audio_stream(stream: dict[str, Any], pref: dict[str, Any]) -> int:
    """Score an audio stream candidate against a saved preference dictionary."""
    if not isinstance(stream, dict) or not isinstance(pref, dict):
        return -1
    want_lang = (pref.get("language") or "").strip().lower()
    want_fam = _lang_family(want_lang)
    want_name = (pref.get("name") or "").strip().lower()
    want_ch = pref.get("channels")

    lang = (stream.get("language") or "").strip().lower()
    fam = _lang_family(lang)
    name = (stream.get("name") or "").strip().lower()
    ch = stream.get("channels")
    is_ad = "audio description" in name or "descriptive" in name or name.strip() == "ad"
    want_ad = "audio description" in want_name or "descriptive" in want_name

    score = 0
    if want_lang and lang == want_lang:
        score += 100
    elif want_fam and fam == want_fam:
        score += 70
    else:
        return -1

    if is_ad == want_ad:
        score += 20
    if want_name and name == want_name:
        score += 15
    if want_ch is not None and ch == want_ch:
        score += 5
    return score


def pick_preferred_audio_index(
    streams: list[dict[str, Any]],
    current: dict[str, Any] | None,
    pref: dict[str, Any] | None,
) -> int | None:
    """Return index of best matching audio stream if current track differs from saved pref."""
    if not streams or not pref:
        return None
    want_lang = (pref.get("language") or "").strip().lower()
    if not want_lang:
        return None
    cur = current or {}
    if score_audio_stream(cur, pref) >= 120:
        return None
    best_idx: int | None = None
    best_score = -1
    for st in streams:
        sc = score_audio_stream(st, pref)
        if sc > best_score and st.get("index") is not None:
            best_score = sc
            best_idx = int(st["index"])
    if best_idx is not None and best_idx != cur.get("index"):
        return best_idx
    return None


def pick_non_forced_subtitle_index(
    subs: list[dict[str, Any]],
    current: dict[str, Any] | None,
    enabled: bool,
) -> int | None:
    """Return non-forced full subtitle index matching current language when forced is active."""
    cur = current or {}
    if not subs or not enabled or not cur.get("isforced"):
        return None
    cur_lang = (cur.get("language") or "").lower()
    lang_keys = (cur_lang,) if cur_lang else ("pob", "por", "pt-br", "pt")

    def _score(item: dict[str, Any]) -> int:
        if item.get("isforced"):
            return -1
        il = (item.get("language") or "").lower()
        name = (item.get("name") or "").lower()
        if il in lang_keys or any(k in il for k in lang_keys):
            return 2 if not item.get("isimpaired") and "sdh" not in name else 1
        return 0

    best = max(subs, key=_score, default=None)
    if best is not None and _score(best) > 0 and best.get("index") is not None:
        return int(best["index"])
    return None


def _audio_sig(st: dict[str, Any] | None) -> tuple[str, str, int]:
    s = st or {}
    return (
        (s.get("language") or "").strip().lower(),
        (s.get("name") or "").strip().lower(),
        int(s.get("channels") or 0),
    )


def create_track_tracker(
    rpc_call: Callable[..., dict[str, Any]],
    prefs_path: Path,
    clock: Callable[[], float] = time.monotonic,
) -> dict[str, Any]:
    """Create a stateful closure enforcing preferred audio/subtitle tracks across episodes."""
    state: dict[str, Any] = {
        "file": "",
        "started_at": 0.0,
        "sub_done": False,
        "sub_checks": 0,
        "audio_applied": False,
        "audio_checks": 0,
        "last_sig": None,
        "prefs": None,
    }

    def load_prefs() -> dict[str, Any]:
        if state["prefs"] is not None:
            return dict(state["prefs"])
        try:
            data = json.loads(prefs_path.read_text(encoding="utf-8", errors="ignore"))
            loaded = data if isinstance(data, dict) else {}
        except (OSError, ValueError):
            loaded = {}
        state["prefs"] = loaded
        return dict(loaded)

    def save_prefs(prefs: dict[str, Any]) -> None:
        state["prefs"] = dict(prefs)
        try:
            prefs_path.parent.mkdir(parents=True, exist_ok=True)
            tmp = prefs_path.with_suffix(".tmp")
            tmp.write_text(json.dumps(prefs, indent=2) + "\n", encoding="utf-8")
            tmp.replace(prefs_path)
        except OSError:
            pass

    def reset() -> None:
        state["file"] = ""
        state["sub_done"] = False
        state["sub_checks"] = 0
        state["audio_applied"] = False
        state["audio_checks"] = 0
        state["last_sig"] = None

    def tick(playing_file: str) -> None:
        clean_file = (playing_file or "").strip()
        if not clean_file:
            reset()
            return
        if clean_file != state["file"]:
            state["file"] = clean_file
            state["started_at"] = clock()
            state["sub_done"] = False
            state["sub_checks"] = 0
            state["audio_applied"] = False
            state["audio_checks"] = 0
            state["last_sig"] = None

        need_sub = not state["sub_done"] and state["sub_checks"] < 15
        need_audio = not state["audio_applied"] and state["audio_checks"] < 15
        res = rpc_call(
            "Player.GetProperties",
            {
                "playerid": 1,
                "properties": ["audiostreams", "currentaudiostream", "subtitles", "currentsubtitle", "subtitleenabled"],
            },
            timeout=1.5,
        ).get("result") or {}

        if need_sub:
            subs = res.get("subtitles") or []
            if subs:
                state["sub_checks"] += 1
                sub_idx = pick_non_forced_subtitle_index(
                    subs, res.get("currentsubtitle"), bool(res.get("subtitleenabled"))
                )
                if sub_idx is not None:
                    rpc_call("Player.SetSubtitle", {"playerid": 1, "subtitle": sub_idx, "enable": True}, timeout=1.5)
                    state["sub_done"] = True
                elif not (res.get("currentsubtitle") or {}).get("isforced"):
                    state["sub_done"] = True

        streams = res.get("audiostreams") or []
        cur_audio = res.get("currentaudiostream") or {}
        if not streams or not cur_audio:
            return
        pkey = provider_key_for_url(clean_file)
        prefs = load_prefs()

        if need_audio:
            state["audio_checks"] += 1
            pref_audio = ((prefs.get("audio") or {}).get(pkey)) if isinstance(prefs.get("audio"), dict) else None
            target_idx = pick_preferred_audio_index(streams, cur_audio, pref_audio)
            if target_idx is not None:
                rpc_call("Player.SetAudioStream", {"playerid": 1, "stream": target_idx}, timeout=1.5)
                chosen = next((s for s in streams if s.get("index") == target_idx), cur_audio)
                state["last_sig"] = _audio_sig(chosen)
                state["audio_applied"] = True
                return
            state["last_sig"] = _audio_sig(cur_audio)
            state["audio_applied"] = True
            return

        cur_sig = _audio_sig(cur_audio)
        if state["last_sig"] is not None and cur_sig != state["last_sig"] and (clock() - state["started_at"]) >= 4.0:
            state["last_sig"] = cur_sig
            audio_map = dict(prefs.get("audio") or {}) if isinstance(prefs.get("audio"), dict) else {}
            audio_map[pkey] = {
                "language": cur_sig[0],
                "name": cur_audio.get("name") or "",
                "channels": cur_sig[2],
            }
            prefs["audio"] = audio_map
            save_prefs(prefs)

    return {"tick": tick, "reset": reset, "load_prefs": load_prefs}
