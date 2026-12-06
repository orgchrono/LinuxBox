"""Deterministic Skip Intro, Skip Credits, and Next Episode overlay prompt for Kodi playback."""

import base64
import contextlib
import json
import subprocess
import threading
import time

import xbmc
import xbmcaddon
import xbmcgui

DAEMON_BIN = "/usr/local/bin/linuxbox-daemon"
ADDON_ID = "service.linuxbox.accounts"
XML_NAME = "DialogLinuxBoxPrompt.xml"
DISMISS_ACTIONS = (10, 13, 92, 101)
LABEL_DEFAULTS = {
    32101: "Skip Intro  [OK]", 32102: "Next Episode  [OK]",
    32103: "Skip Credits  [OK]", 32104: "OK to confirm · Back to hide",
}


class PromptDialog(xbmcgui.WindowXMLDialog):
    """Floating bottom-right prompt pill focusing button 6012 for single-click OK action."""

    def __init__(self, *args, **kwargs):
        self._on_confirm = kwargs.pop("on_confirm", None)
        self._on_dismiss = kwargs.pop("on_dismiss", None)
        self._closed = False
        super().__init__(*args)

    def onInit(self):
        with contextlib.suppress(AttributeError, RuntimeError):
            self.setFocusId(6012)

    def onClick(self, control_id):
        if control_id == 6012 and not self._closed:
            self._closed = True
            cb = self._on_confirm
            self.close()
            if cb:
                cb()

    def onAction(self, action):
        aid = action.getId()
        if aid in DISMISS_ACTIONS and not self._closed:
            self._closed = True
            cb = self._on_dismiss
            self.close()
            if cb:
                cb()
        elif aid == 12:
            xbmc.Player().pause()
        elif aid == 24:
            self._closed = True
            self.close()
            xbmc.executebuiltin("ActivateWindow(videoosd)")

    def safe_close(self):
        if not self._closed:
            self._closed = True
            with contextlib.suppress(AttributeError, RuntimeError):
                self.close()

def _decode_notification(raw):
    if not raw:
        return {}
    try:
        parsed = json.loads(raw)
    except ValueError:
        return {}
    if isinstance(parsed, list) and parsed and isinstance(parsed[0], str):
        b64 = parsed[0] + "=" * ((4 - len(parsed[0]) % 4) % 4)
        try:
            parsed = json.loads(base64.b64decode(b64).decode("utf-8", errors="ignore"))
        except (ValueError, UnicodeDecodeError):
            return {}
    return parsed if isinstance(parsed, dict) else {}


def _prompt_text(lid):
    txt = (xbmc.getInfoLabel(f"$LOCALIZE[{lid}]") or "").strip()
    return txt if txt and txt != "0" else (xbmc.getLocalizedString(lid) or LABEL_DEFAULTS.get(lid, ""))


def _daemon_bin():
    try:
        from bridge_common import daemon_bin_path
        return daemon_bin_path()
    except ImportError:
        return DAEMON_BIN


def _run_daemon_json(args):
    try:
        out = subprocess.check_output([_daemon_bin(), *args], text=True, timeout=2.0).strip()
        return json.loads(out) if out else {}
    except (OSError, subprocess.SubprocessError, ValueError):
        return {}


class PlaybackPromptController:
    """Intercepts streaming markers, plans deterministic windows once via Rust, and drives the OK pill."""

    def __init__(self, clock=time.monotonic):
        self._clock = clock
        self._addon_path = None
        self._captured = {}
        self._active_file = ""
        self._plan_sig = None
        self._windows = []
        self._dismissed = set()
        self._upnext_offset = None
        self._upnext_url = None
        self._last_chapter = (None, "")
        self._chapter_kind = None
        self._dialog = None
        self._shown_id = None
        self._eof_stall_pos = None
        self._eof_stall_since = 0.0
        self._eof_advanced_file = ""
        self._lock = threading.Lock()

    def _get_addon_path(self):
        if not self._addon_path:
            self._addon_path = xbmcaddon.Addon(ADDON_ID).getAddonInfo("path")
        return self._addon_path

    def capture_slyguy_play_data(self, home_win):
        raw = (lb_raw := home_win.getProperty("_linuxbox_play_data")) or home_win.getProperty("_slyguy_play_data")
        if lb_raw:
            home_win.clearProperty("_linuxbox_play_data")
        if not raw:
            return
        try:
            data = json.loads(raw)
        except ValueError:
            return
        playing_file = (data.get("playing_file") or "").strip()
        if not playing_file:
            return
        skips = data.get("skips") or []
        next_file = ((data.get("next") or {}).get("next_file") or "").strip() or None
        prev = self._captured.get(playing_file) or {}
        self._captured[playing_file] = {
            "skips": skips or prev.get("skips") or [], "next_file": next_file or prev.get("next_file"),
        }
        if len(self._captured) > 6:
            self._captured.pop(next(iter(self._captured)), None)
        if skips and home_win.getProperty("_slyguy_play_data"):
            data["skips"] = []
            home_win.setProperty("_slyguy_play_data", json.dumps(data))

    def ingest_upnext_signal(self, raw_data):
        info = _decode_notification(raw_data)
        if not info:
            return
        off = info.get("notification_offset") or info.get("notification_time")
        play_url = (info.get("play_url") or "").strip() or None
        try:
            off_int = int(off) if off is not None else None
        except (TypeError, ValueError):
            off_int = None
        if off_int or play_url:
            self._upnext_offset, self._upnext_url, self._plan_sig = off_int, play_url, None

    def _close_dialog(self, home_win):
        dlg = self._dialog
        self._dialog = self._shown_id = None
        if dlg is not None:
            dlg.safe_close()
        home_win.clearProperty("LinuxBoxPrompt.Label")
        home_win.clearProperty("LinuxBoxPrompt.Sub")

    def _clear_eof_guard(self, clear_file=True):
        self._eof_stall_pos = None
        self._eof_stall_since = 0.0
        if clear_file:
            self._eof_advanced_file = ""

    def _reset_playback(self, home_win):
        self._close_dialog(home_win)
        self._active_file = ""
        self._plan_sig = None
        self._windows = []
        self._dismissed.clear()
        self._upnext_offset = self._upnext_url = self._chapter_kind = None
        self._last_chapter = (None, "")
        self._clear_eof_guard()

    def _advance_next(self, next_file, has_next_pl, player):
        if has_next_pl:
            player.playnext()
        elif next_file:
            xbmc.executebuiltin(f"PlayMedia({next_file})")
        else:
            player.stop()

    def _execute_window(self, win):
        kind = win.get("kind")
        player = xbmc.Player()
        if kind in ("skip_intro", "skip_credits"):
            target = int(win.get("target_sec") or 0)
            if target > 0 and player.isPlayingVideo():
                player.seekTime(target)
        elif kind == "chapter_intro":
            if int(xbmc.getInfoLabel("Player.ChapterCount") or "0") > 1:
                xbmc.executebuiltin("Action(ChapterOrBigStepForward)")
        elif kind == "next_episode":
            pl = xbmc.PlayList(xbmc.PLAYLIST_VIDEO)
            pos = pl.getposition()
            if pos >= 0 and (pos + 1) < pl.size():
                player.playnext()
            elif win.get("next_file"):
                xbmc.executebuiltin(f"PlayMedia({win['next_file']})")
        self._dismissed.add(win["id"])

    def _open_dialog(self, home_win, win):
        lid = int(win.get("label_id") or 32102)
        home_win.setProperty("LinuxBoxPrompt.Label", _prompt_text(lid))
        home_win.setProperty("LinuxBoxPrompt.Sub", _prompt_text(32104))
        wid = win["id"]
        dlg = PromptDialog(
            XML_NAME, self._get_addon_path(), "default", "1080i",
            on_confirm=lambda w=win: self._execute_window(w), on_dismiss=lambda: self._dismissed.add(wid),
        )
        self._dialog = dlg
        self._shown_id = wid

        def _runner():
            try:
                dlg.doModal()
            finally:
                with self._lock:
                    if self._dialog is dlg:
                        self._dialog = self._shown_id = None
                        home_win.clearProperty("LinuxBoxPrompt.Label")
                        home_win.clearProperty("LinuxBoxPrompt.Sub")

        threading.Thread(target=_runner, daemon=True).start()

    def _check_chapter_window(self, cap, pl_next, total):
        try:
            ch_count = int(xbmc.getInfoLabel("Player.ChapterCount") or "0")
        except ValueError:
            return None
        if ch_count <= 1:
            return None
        ch_idx = xbmc.getInfoLabel("Player.Chapter") or ""
        ch_name = (xbmc.getInfoLabel("Player.ChapterName") or "").strip()
        if not ch_name:
            return None
        if (ch_idx, ch_name) != self._last_chapter:
            self._last_chapter = (ch_idx, ch_name)
            try:
                cmd = [_daemon_bin(), "playback-plan", "--chapter", ch_name]
                self._chapter_kind = subprocess.check_output(cmd, text=True, timeout=1.5).strip() or None
            except (OSError, subprocess.SubprocessError):
                self._chapter_kind = None
        if self._chapter_kind == "skip_intro":
            wid = f"ch_intro_{ch_idx}"
            if wid not in self._dismissed:
                return {"id": wid, "kind": "chapter_intro", "label_id": 32101, "target_sec": 0, "next_file": None}
        elif self._chapter_kind == "next_episode":
            nxt = cap.get("next_file") or self._upnext_url or pl_next
            if nxt or pl_next:
                wid = f"ch_next_{ch_idx}"
                if wid not in self._dismissed:
                    return {"id": wid, "kind": "next_episode", "label_id": 32102, "target_sec": total, "next_file": nxt}
        return None

    def tick(self, home_win, dialog_active):
        if not xbmc.getCondVisibility("Player.HasVideo"):
            if self._active_file or self._dialog is not None or home_win.getProperty("LinuxBoxPrompt.Label"):
                self._reset_playback(home_win)
            return

        player = xbmc.Player()
        if not player.isPlayingVideo():
            return
        try:
            playing_file = (player.getPlayingFile() or "").strip()
            total = int(player.getTotalTime() or 0)
            cur = int(player.getTime() or 0)
        except (RuntimeError, ValueError, TypeError):
            return
        if not playing_file or total <= 0:
            return

        if playing_file != self._active_file:
            self._reset_playback(home_win)
            self._active_file = playing_file

        pl = xbmc.PlayList(xbmc.PLAYLIST_VIDEO)
        pos = pl.getposition()
        has_next_pl = pos >= 0 and (pos + 1) < pl.size()
        pl_next = pl[pos + 1].getPath() if has_next_pl else None
        cap = self._captured.get(playing_file) or {}
        next_file = cap.get("next_file") or self._upnext_url or pl_next

        paused = xbmc.getCondVisibility("Player.Paused")
        caching = xbmc.getCondVisibility("Player.Caching")
        if total >= 30 and not paused and cur >= (total - 3):
            now = self._clock()
            overrun = cur >= (total + 3)
            stall_limit = 6.0 if caching else 2.5
            if not overrun and self._eof_stall_pos != cur:
                self._eof_stall_pos = cur
                self._eof_stall_since = now
            elif (overrun or (now - self._eof_stall_since) >= stall_limit) and self._eof_advanced_file != playing_file:
                self._eof_advanced_file = playing_file
                with self._lock:
                    if self._dialog is not None:
                        self._close_dialog(home_win)
                self._advance_next(next_file, has_next_pl, player)
                return
        else:
            self._clear_eof_guard(clear_file=False)

        skips = cap.get("skips") or []
        sig = (playing_file, total, bool(next_file) or has_next_pl, len(skips), self._upnext_offset)
        if sig != self._plan_sig:
            self._plan_sig = sig
            payload = {
                "total_sec": total, "has_next_episode": bool(next_file) or has_next_pl,
                "next_file": next_file, "skips": skips, "upnext_offset": self._upnext_offset,
            }
            self._windows = _run_daemon_json(["playback-plan", "--json", json.dumps(payload)]).get("windows") or []

        active = next(
            (w for w in self._windows if w["start_sec"] <= cur < w["end_sec"] and w["id"] not in self._dismissed), None
        )
        if active is None:
            active = self._check_chapter_window(cap, pl_next, total)

        osd_vis = "Window.IsVisible(videoosd) | Window.IsVisible(seekbar)"
        blocked_cond = f"{osd_vis} | Window.IsVisible(fullscreeninfo) | Window.IsVisible(subtitlesearch)"
        blocked = dialog_active or xbmc.getCondVisibility(blocked_cond)
        with self._lock:
            if active is None or blocked:
                if self._dialog is not None:
                    self._close_dialog(home_win)
                return
            if self._dialog is None or self._shown_id != active["id"]:
                if self._dialog is not None:
                    self._close_dialog(home_win)
                self._open_dialog(home_win, active)
