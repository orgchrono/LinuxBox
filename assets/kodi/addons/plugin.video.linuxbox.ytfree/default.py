"""Zero-API-key YouTube browse/search Kodi video bridge backed by native linuxbox-daemon."""

import contextlib
import json
import os
import subprocess
import sys
import time
import urllib.parse
from pathlib import Path

import xbmc
import xbmcgui
import xbmcplugin

DAEMON_BIN = "/usr/local/bin/linuxbox-daemon"

def _detect_labels():
    consts_p = Path("/etc/linuxbox/constants.json")
    i18n_p = Path("/etc/linuxbox/i18n.json")
    loc = os.environ.get("LINUXBOX_LANG", "") or os.environ.get("LINUXBOX_LOCALE", "")
    rt = Path("/etc/linuxbox/runtime.env")
    if not loc and rt.is_file():
        for ln in rt.read_text(encoding="utf-8", errors="ignore").splitlines():
            if ln.startswith("LINUXBOX_LOCALE="):
                loc = ln.split("=", 1)[1].strip().strip("'\"")
                break
    norm = loc.split(".", 1)[0].replace("_", "-").lower()
    if norm == "pt" or norm.startswith("pt-"):
        lang_tag = "pt-BR"
    elif norm == "es" or norm.startswith("es-"):
        lang_tag = "es-ES"
    else:
        lang_tag = "en-US"
    acc = {}
    if i18n_p.is_file():
        try:
            msgs = json.loads(i18n_p.read_text(encoding="utf-8", errors="ignore")).get("messages") or {}
            acc = (msgs.get(lang_tag) or {}).get("accounts") or (msgs.get("en-US") or {}).get("accounts") or {}
        except (OSError, ValueError):
            acc = {}
    if not acc and consts_p.is_file():
        acc = {}
    defaults = {
        "title": "YouTube Free",
        "search": "Search Videos",
        "trending": "Trending",
        "music": "Music",
        "gaming": "Gaming",
        "news": "News",
        "sports": "Sports",
        "history": "Recent Searches",
        "favorites": "Local Favorites",
        "fav_menu": "Add / Remove favorite",
        "fav_add": "Added to favorites",
        "fav_del": "Removed from favorites",
        "search_prompt": "Search YouTube (No API)",
        "no_yt": "Add-on plugin.video.youtube not found.",
    }
    return {
        key: str(acc.get(f"ytfree_{key}") or fallback)
        for key, fallback in defaults.items()
    }


def _resolve_home():
    user = os.environ.get("LINUXBOX_USER", "").strip()
    if user:
        cand = Path("/home") / user
        if cand.is_dir():
            return cand
    return Path.home()


def _daemon_call(args, timeout=10.0):
    if not os.path.isfile(DAEMON_BIN):
        return ""
    try:
        return subprocess.check_output([DAEMON_BIN, "account-hub", *args], text=True, timeout=timeout).strip()
    except (OSError, subprocess.SubprocessError):
        return ""


def _parse_dur_sec(txt):
    parts = [p for p in str(txt or "").split(":") if p.isdigit()]
    sec = 0
    for p in parts:
        sec = sec * 60 + int(p)
    return sec


def _add_dir(handle, base_url, label, params, thumb="", fanart=""):
    li = xbmcgui.ListItem(label=label)
    art = {}
    if thumb:
        art["thumb"] = thumb
        art["icon"] = thumb
    if fanart:
        art["fanart"] = fanart
    if art:
        li.setArt(art)
    xbmcplugin.addDirectoryItem(handle, f"{base_url}?{urllib.parse.urlencode(params)}", li, isFolder=True)


def _add_videos(handle, base_url, items, lbl):
    for it in items:
        vid = str(it.get("video_id", "") or "").strip()
        if not vid:
            continue
        title = str(it.get("title") or vid)
        channel = str(it.get("channel") or "")
        duration = str(it.get("duration") or "")
        views = str(it.get("views") or "")
        thumb = str(it.get("thumb") or f"https://i.ytimg.com/vi/{vid}/hq720.jpg")
        plot = " | ".join(p for p in (channel, duration, views) if p)
        li = xbmcgui.ListItem(label=title, label2=channel)
        li.setProperty("IsPlayable", "true")
        li.setArt({"thumb": thumb, "icon": thumb, "fanart": thumb, "landscape": thumb})
        li.setInfo("video", {"title": title, "plot": plot, "studio": channel, "duration": _parse_dur_sec(duration)})
        fav_payload = {
            "action": "toggle_fav",
            "video_id": vid,
            "title": title,
            "channel": channel,
            "duration": duration,
        }
        fav_url = f"{base_url}?" + urllib.parse.urlencode(fav_payload)
        li.addContextMenuItems([(lbl["fav_menu"], f"RunPlugin({fav_url})")])
        play_url = f"{base_url}?{urllib.parse.urlencode({'action': 'play', 'video_id': vid})}"
        xbmcplugin.addDirectoryItem(handle, play_url, li, isFolder=False)


def _list_root(handle, base_url, home_dir, lbl):
    fanart = str(home_dir / ".kodi/addons/plugin.video.youtube/resources/media/fanart.jpg")
    fa = fanart if Path(fanart).is_file() else ""
    cats = (
        (lbl["search"], {"action": "search"}, "DefaultAddonsSearch.png"),
        (lbl["trending"], {"action": "feed", "feed": "trending"}, "DefaultRecentlyAddedMovies.png"),
        (lbl["music"], {"action": "feed", "feed": "music"}, "DefaultMusicVideos.png"),
        (lbl["gaming"], {"action": "feed", "feed": "gaming"}, "DefaultAddonGame.png"),
        (lbl["news"], {"action": "feed", "feed": "news"}, "DefaultTVShows.png"),
        (lbl["sports"], {"action": "feed", "feed": "sports"}, "DefaultMovies.png"),
        (lbl["history"], {"action": "history"}, "DefaultYear.png"),
        (lbl["favorites"], {"action": "favorites"}, "DefaultFavourites.png"),
    )
    for text, params, icon in cats:
        _add_dir(handle, base_url, text, params, thumb=icon, fanart=fa)
    xbmcplugin.endOfDirectory(handle)


def _ensure_youtube_enabled():
    import http.client

    port = 8085
    consts_p = Path("/etc/linuxbox/constants.json")
    if consts_p.is_file():
        with contextlib.suppress(OSError, ValueError):
            net_cfg = json.loads(consts_p.read_text(encoding="utf-8", errors="ignore")).get("network") or {}
            port = int(net_cfg.get("kodi_jsonrpc_port") or 8085)

    def _rpc(method, params):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=2.5)
        try:
            body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
            conn.request("POST", "/jsonrpc", body=body, headers={"Content-Type": "application/json"})
            resp = conn.getresponse()
            return json.loads(resp.read().decode("utf-8", errors="ignore"))
        finally:
            conn.close()

    try:
        details = _rpc("Addons.GetAddonDetails", {"addonid": "plugin.video.youtube", "properties": ["enabled"]})
        res = details.get("result") or {}
        if (res.get("addon") or {}).get("enabled") is True:
            return
        _rpc("Addons.SetAddonEnabled", {"addonid": "plugin.video.youtube", "enabled": True})
        time.sleep(1.0)
    except (OSError, ValueError):
        pass


def _play_video(handle, home_dir, vid, lbl):
    if not (home_dir / ".kodi/addons/plugin.video.youtube").is_dir():
        xbmcgui.Dialog().notification(lbl["title"], lbl["no_yt"], xbmcgui.NOTIFICATION_ERROR, 4000)
        xbmcplugin.setResolvedUrl(handle, False, xbmcgui.ListItem())
        return
    _ensure_youtube_enabled()
    target = f"plugin://plugin.video.youtube/play/?video_id={urllib.parse.quote(vid)}"
    xbmcplugin.setResolvedUrl(handle, True, xbmcgui.ListItem(path=target))


def main():
    base_url = sys.argv[0]
    handle = int(sys.argv[1]) if len(sys.argv) > 1 else -1
    arg2 = sys.argv[2] if len(sys.argv) > 2 else ""
    raw_qs = arg2[1:] if arg2.startswith("?") else arg2
    params = dict(urllib.parse.parse_qsl(raw_qs))
    action = params.get("action", "")
    home_dir = _resolve_home()
    h_arg = ["--home", str(home_dir)]
    lbl = _detect_labels()

    if action == "play":
        _play_video(handle, home_dir, params.get("video_id", ""), lbl)
        return
    if action == "toggle_fav":
        res = json.loads(_daemon_call([*h_arg, "--ytfree-toggle-fav", json.dumps(params)]) or "{}")
        msg = lbl["fav_add"] if res.get("added") else lbl["fav_del"]
        xbmcgui.Dialog().notification(lbl["title"], msg, xbmcgui.NOTIFICATION_INFO, 2500)
        xbmc.executebuiltin("Container.Refresh")
        return
    if action == "search":
        query = (params.get("q") or "").strip() or (xbmcgui.Dialog().input(lbl["search_prompt"]) or "").strip()
        if not query:
            xbmcplugin.endOfDirectory(handle, succeeded=False)
            return
        direct_vid = _daemon_call([*h_arg, "--ytfree-extract-id", query])
        if len(direct_vid) == 11:
            _ensure_youtube_enabled()
            xbmc.executebuiltin(f"PlayMedia(plugin://plugin.video.youtube/play/?video_id={urllib.parse.quote(direct_vid)})")
            xbmcplugin.endOfDirectory(handle, succeeded=False)
            return
        _daemon_call([*h_arg, "--ytfree-record-search", query])
        items = json.loads(_daemon_call([*h_arg, "--ytfree-search", query], timeout=12.0) or "[]")
        xbmcplugin.setContent(handle, "videos")
        _add_videos(handle, base_url, items, lbl)
        xbmcplugin.endOfDirectory(handle, cacheToDisc=False)
        return
    if action == "feed":
        feed_name = params.get("feed", "trending")
        items = json.loads(_daemon_call([*h_arg, "--ytfree-feed", feed_name], timeout=12.0) or "[]")
        xbmcplugin.setContent(handle, "videos")
        _add_videos(handle, base_url, items, lbl)
        xbmcplugin.endOfDirectory(handle, cacheToDisc=False)
        return
    if action == "history":
        st = json.loads(_daemon_call([*h_arg, "--ytfree-state"]) or "{}")
        for q in st.get("history", []):
            _add_dir(handle, base_url, str(q), {"action": "search", "q": str(q)}, thumb="DefaultAddonsSearch.png")
        xbmcplugin.endOfDirectory(handle, cacheToDisc=False)
        return
    if action == "favorites":
        st = json.loads(_daemon_call([*h_arg, "--ytfree-state"]) or "{}")
        xbmcplugin.setContent(handle, "videos")
        _add_videos(handle, base_url, st.get("favorites", []), lbl)
        xbmcplugin.endOfDirectory(handle, cacheToDisc=False)
        return

    _list_root(handle, base_url, home_dir, lbl)


if __name__ == "__main__":
    main()
