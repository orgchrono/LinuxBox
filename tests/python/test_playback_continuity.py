"""Unit tests for cross-episode audio persistence, subtitle upgrade, and EOF stall guard."""

from __future__ import annotations

import sys
import tempfile
import types
import unittest
from pathlib import Path
from typing import Any

ADDON_DIR = Path(__file__).resolve().parents[2] / "assets" / "kodi" / "addons" / "service.linuxbox.accounts"


def _stub_module(name: str, **attrs: Any) -> types.ModuleType:
    mod = types.ModuleType(name)
    mod.__dict__.update(attrs)
    return mod


def _load_addon_modules(
    xbmc_stub: types.ModuleType,
    xbmcgui_stub: types.ModuleType,
) -> tuple[Any, Any, dict[str, types.ModuleType | None], list[str]]:
    old_mods: dict[str, types.ModuleType | None] = {
        k: sys.modules.get(k) for k in ("xbmc", "xbmcgui", "xbmcaddon", "playback_tracks", "playback_prompt")
    }
    sys.modules["xbmc"] = xbmc_stub
    sys.modules["xbmcgui"] = xbmcgui_stub
    sys.modules["xbmcaddon"] = _stub_module(
        "xbmcaddon",
        Addon=lambda *_a: types.SimpleNamespace(getAddonInfo=lambda *_k: str(ADDON_DIR)),
    )
    old_path = list(sys.path)
    sys.path.insert(0, str(ADDON_DIR))
    try:
        sys.modules.pop("playback_tracks", None)
        sys.modules.pop("playback_prompt", None)
        import playback_prompt
        import playback_tracks
        return playback_tracks, playback_prompt, old_mods, old_path
    except Exception:
        sys.path[:] = old_path
        raise


def _restore_modules(old_mods: dict[str, types.ModuleType | None], old_path: list[str]) -> None:
    sys.path[:] = old_path
    for k, prev in old_mods.items():
        if prev is None:
            sys.modules.pop(k, None)
        else:
            sys.modules[k] = prev


class TestPlaybackContinuity(unittest.TestCase):
    def test_track_tracker_persists_chosen_audio_across_episodes_and_upgrades_forced_subs(self) -> None:
        xbmc_stub = _stub_module("xbmc")
        xbmcgui_stub = _stub_module("xbmcgui", WindowXMLDialog=object)
        tracks_mod, _, old_mods, old_path = _load_addon_modules(xbmc_stub, xbmcgui_stub)
        try:
            with tempfile.TemporaryDirectory() as td:
                prefs_path = Path(td) / "playback_prefs.json"
                clock_t = [0.0]
                rpc_calls: list[tuple[str, dict[str, Any] | None]] = []
                cur_state = {
                    "audiostreams": [
                        {"index": 0, "language": "eng", "name": "English", "channels": 2},
                        {"index": 1, "language": "pob", "name": "Portugues (Brasil)", "channels": 2},
                    ],
                    "currentaudiostream": {"index": 0, "language": "eng", "name": "English", "channels": 2},
                    "subtitles": [
                        {"index": 0, "language": "pob", "name": "Forced", "isforced": True, "isimpaired": False},
                        {"index": 1, "language": "pob", "name": "Full", "isforced": False, "isimpaired": False},
                    ],
                    "currentsubtitle": {"index": 0, "language": "pob", "name": "Forced", "isforced": True},
                    "subtitleenabled": True,
                }

                def fake_rpc(method: str, params: dict[str, Any] | None = None, timeout: float = 1.5) -> dict[str, Any]:
                    rpc_calls.append((method, params))
                    if method == "Player.GetProperties":
                        return {"result": cur_state}
                    return {"result": "OK"}

                tracker = tracks_mod.create_track_tracker(fake_rpc, prefs_path, clock=lambda: clock_t[0])
                ep1 = "plugin://slyguy.disney.plus/?_=play&id=ep1"
                tracker["tick"](ep1)
                self.assertTrue(
                    any(m == "Player.SetSubtitle" and p is not None and p["subtitle"] == 1 for m, p in rpc_calls)
                )

                # User manually switches to PT-BR after 6 seconds of playback.
                clock_t[0] = 6.0
                cur_state["currentaudiostream"] = {
                    "index": 1,
                    "language": "pob",
                    "name": "Portugues (Brasil)",
                    "channels": 2,
                }
                tracker["tick"](ep1)
                self.assertIn("pob", prefs_path.read_text(encoding="utf-8"))

                # Episode 2 starts with English default: tracker restores PT-BR automatically.
                rpc_calls.clear()
                clock_t[0] = 10.0
                cur_state["currentaudiostream"] = {"index": 0, "language": "eng", "name": "English", "channels": 2}
                cur_state["currentsubtitle"] = {"index": 1, "language": "pob", "isforced": False}
                ep2 = "plugin://slyguy.disney.plus/?_=play&id=ep2"
                tracker["tick"](ep2)
                self.assertTrue(
                    any(m == "Player.SetAudioStream" and p is not None and p["stream"] == 1 for m, p in rpc_calls)
                )
        finally:
            _restore_modules(old_mods, old_path)

    def test_eof_stall_guard_advances_to_next_episode_or_stops_cleanly(self) -> None:
        events: list[str] = []
        player_state: dict[str, Any] = {
            "playing_file": "plugin://slyguy.disney.plus/?_=play&id=ep1",
            "total": 1200,
            "cur": 1199,
            "paused": False,
        }

        class FakePlayer:
            def isPlayingVideo(self) -> bool: return True
            def getPlayingFile(self) -> str: return str(player_state["playing_file"])
            def getTotalTime(self) -> int: return int(player_state["total"])
            def getTime(self) -> int: return int(player_state["cur"])
            def playnext(self) -> None: events.append("playnext")
            def stop(self) -> None: events.append("stop")

        class FakePlayList:
            def __init__(self, _kind: int) -> None: pass
            def getposition(self) -> int: return 0
            def size(self) -> int: return 1

        xbmc_stub = _stub_module(
            "xbmc",
            PLAYLIST_VIDEO=1,
            Player=FakePlayer,
            PlayList=FakePlayList,
            getCondVisibility=lambda cond: cond == "Player.HasVideo",
            executebuiltin=lambda cmd: events.append(cmd),
            getLocalizedString=lambda _lid: "",
            getInfoLabel=lambda _lbl: "0",
        )
        xbmcgui_stub = _stub_module("xbmcgui", WindowXMLDialog=object)
        _, prompt_mod, old_mods, old_path = _load_addon_modules(xbmc_stub, xbmcgui_stub)
        prompt_mod._run_daemon_json = lambda *_a: {"windows": []}
        try:
            now_t = [100.0]
            ctl = prompt_mod.PlaybackPromptController(clock=lambda: now_t[0])
            home_win = types.SimpleNamespace(
                getProperty=lambda _k: '{"playing_file":"plugin://slyguy.disney.plus/?_=play&id=ep1","next":{"next_file":"plugin://slyguy.disney.plus/?_=play&id=ep2"}}',
                setProperty=lambda *_a: None,
                clearProperty=lambda *_a: None,
            )
            ctl.capture_slyguy_play_data(home_win)
            ctl.tick(home_win, False)
            self.assertEqual(events, [])
            now_t[0] = 102.6
            ctl.tick(home_win, False)
            self.assertEqual(events, ["PlayMedia(plugin://slyguy.disney.plus/?_=play&id=ep2)"])

            # Single movie with no next_file calls stop() after 2.5s EOF freeze.
            events.clear()
            player_state["playing_file"] = "plugin://slyguy.disney.plus/?_=play&id=movie"
            player_state["cur"] = 1200
            now_t[0] = 200.0
            ctl.tick(home_win, False)
            now_t[0] = 202.6
            ctl.tick(home_win, False)
            self.assertEqual(events, ["stop"])

            # Consecutive tick with empty skips in _slyguy_play_data must keep captured _linuxbox_play_data skips.
            props = {
                "_linuxbox_play_data": '{"playing_file":"plugin://slyguy.disney.plus/?_=play&id=ep1","skips":[{"from":40,"to":85}],"next":{"next_file":"plugin://slyguy.disney.plus/?_=play&id=ep2"}}',
                "_slyguy_play_data": '{"playing_file":"plugin://slyguy.disney.plus/?_=play&id=ep1","skips":[],"next":{"next_file":"plugin://slyguy.disney.plus/?_=play&id=ep2"}}',
            }
            stateful_win = types.SimpleNamespace(
                getProperty=lambda k: props.get(k, ""),
                setProperty=lambda k, v: props.__setitem__(k, v),
                clearProperty=lambda k: props.pop(k, None),
            )
            ctl.capture_slyguy_play_data(stateful_win)
            ctl.capture_slyguy_play_data(stateful_win)
            self.assertEqual(
                ctl._captured["plugin://slyguy.disney.plus/?_=play&id=ep1"]["skips"],
                [{"from": 40, "to": 85}],
            )

            # DASH multi-period clock overrun (cur >= total + 3) advances immediately.
            events.clear()
            player_state["playing_file"] = "plugin://slyguy.disney.plus/?_=play&id=ep1"
            player_state["cur"] = 1203
            now_t[0] = 300.0
            ctl.tick(home_win, False)
            self.assertEqual(events, ["PlayMedia(plugin://slyguy.disney.plus/?_=play&id=ep2)"])
        finally:
            _restore_modules(old_mods, old_path)


if __name__ == "__main__":
    unittest.main()
