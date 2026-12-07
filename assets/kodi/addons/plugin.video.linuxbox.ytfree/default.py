"""Thin Kodi UI bridge for YouTube Free backed natively by linuxbox-daemon."""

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


def _daemon(args, timeout=10.0):
    if not os.path.isfile(DAEMON_BIN):
        return ""
    try:
        return subprocess.check_output([DAEMON_BIN, "account-hub", *args], text=True, timeout=timeout).strip()
    except (OSError, subprocess.SubprocessError):
        return ""


def _add_dir(handle, base_url, label, params, thumb="", fanart=""):
    li = xbmcgui.ListItem(label=label)
    art = {"thumb": thumb, "icon": thumb} if thumb else {}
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
        title, ch, dur = str(it.get("title") or vid), str(it.get("channel") or ""), str(it.get("duration") or "")
        thumb = str(it.get("thumb") or f"https://i.ytimg.com/vi/{vid}/hqdefault.jpg")
        plot = " | ".join(p for p in (ch, dur, str(it.get("views") or "")) if p)
        li = xbmcgui.ListItem(label=title, label2=ch)
        li.setProperty("IsPlayable", "true")
        li.setArt({"thumb": thumb, "icon": thumb, "fanart": thumb, "landscape": thumb})
        li.setInfo("video", {"title": title, "plot": plot, "studio": ch, "duration": int(it.get("duration_sec") or 0)})
        fav_args = {"action": "toggle_fav", "video_id": vid, "title": title, "channel": ch, "duration": dur}
        fav_q = urllib.parse.urlencode(fav_args)
        li.addContextMenuItems([(lbl.get("fav_menu", "Favorite"), f"RunPlugin({base_url}?{fav_q})")])
        play_q = urllib.parse.urlencode({"action": "play", "video_id": vid})
        xbmcplugin.addDirectoryItem(handle, f"{base_url}?{play_q}", li, isFolder=False)


def _ensure_yt_enabled():
    import http.client

    try:
        consts = json.loads(Path("/etc/linuxbox/constants.json").read_text(encoding="utf-8"))
        port = int((consts.get("network") or {}).get("kodi_jsonrpc_port") or 8085)
        for step in range(2):
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=2.5)
            rpc_params = (
                {"addonid": "plugin.video.youtube", "properties": ["enabled"]}
                if step == 0
                else {"addonid": "plugin.video.youtube", "enabled": True}
            )
            body = json.dumps({
                "jsonrpc": "2.0", "id": 1,
                "method": "Addons.GetAddonDetails" if step == 0 else "Addons.SetAddonEnabled",
                "params": rpc_params,
            })
            conn.request("POST", "/jsonrpc", body=body, headers={"Content-Type": "application/json"})
            res = json.loads(conn.getresponse().read().decode("utf-8", errors="ignore"))
            conn.close()
            if step == 0 and ((res.get("result") or {}).get("addon") or {}).get("enabled") is True:
                return
        time.sleep(1.0)
    except (OSError, ValueError):
        pass


def main():
    base_url = sys.argv[0]
    handle = int(sys.argv[1]) if len(sys.argv) > 1 else -1
    arg2 = sys.argv[2] if len(sys.argv) > 2 else ""
    raw_qs = arg2[1:] if arg2.startswith("?") else arg2
    params = dict(urllib.parse.parse_qsl(raw_qs))
    action = params.get("action", "")
    lbl = json.loads(_daemon(["--ytfree-labels"]) or "{}")

    if action == "play":
        if not Path.home().joinpath(".kodi/addons/plugin.video.youtube").is_dir():
            no_yt = lbl.get("no_yt", "YouTube add-on missing")
            xbmcgui.Dialog().notification(lbl.get("title", "YouTube Free"), no_yt, xbmcgui.NOTIFICATION_ERROR, 4000)
            xbmcplugin.setResolvedUrl(handle, False, xbmcgui.ListItem())
            return
        _ensure_yt_enabled()
        yt_play = f"plugin://plugin.video.youtube/play/?video_id={urllib.parse.quote(params.get('video_id', ''))}"
        xbmcplugin.setResolvedUrl(handle, True, xbmcgui.ListItem(path=yt_play))
        return
    if action == "toggle_fav":
        res = json.loads(_daemon(["--ytfree-toggle-fav", json.dumps(params)]) or "{}")
        msg = lbl.get("fav_add" if res.get("added") else "fav_del", "Updated")
        xbmcgui.Dialog().notification(lbl.get("title", "YouTube Free"), msg, xbmcgui.NOTIFICATION_INFO, 2500)
        xbmc.executebuiltin("Container.Refresh")
        return
    if action == "search":
        prompt = lbl.get("search_prompt", "Search")
        q = (params.get("q") or "").strip() or (xbmcgui.Dialog().input(prompt) or "").strip()
        if not q:
            xbmcplugin.endOfDirectory(handle, succeeded=False)
            return
        vid = _daemon(["--ytfree-extract-id", q])
        if len(vid) == 11:
            _ensure_yt_enabled()
            xbmc.executebuiltin(f"PlayMedia(plugin://plugin.video.youtube/play/?video_id={urllib.parse.quote(vid)})")
            xbmcplugin.endOfDirectory(handle, succeeded=False)
            return
        _daemon(["--ytfree-record-search", q])
        items = json.loads(_daemon(["--ytfree-search", q], timeout=12.0) or "[]")
        xbmcplugin.setContent(handle, "videos")
        _add_videos(handle, base_url, items, lbl)
        xbmcplugin.endOfDirectory(handle, cacheToDisc=False)
        return
    if action == "feed":
        items = json.loads(_daemon(["--ytfree-feed", params.get("feed", "trending")], timeout=12.0) or "[]")
        xbmcplugin.setContent(handle, "videos")
        _add_videos(handle, base_url, items, lbl)
        xbmcplugin.endOfDirectory(handle, cacheToDisc=False)
        return
    if action in ("history", "favorites"):
        st = json.loads(_daemon(["--ytfree-state"]) or "{}")
        if action == "favorites":
            xbmcplugin.setContent(handle, "videos")
            _add_videos(handle, base_url, st.get("favorites", []), lbl)
        else:
            for q in st.get("history", []):
                _add_dir(handle, base_url, str(q), {"action": "search", "q": str(q)}, thumb="DefaultAddonsSearch.png")
        xbmcplugin.endOfDirectory(handle, cacheToDisc=False)
        return

    fanart_p = Path.home() / ".kodi/addons/plugin.video.youtube/resources/media/fanart.jpg"
    fa = str(fanart_p) if fanart_p.is_file() else ""
    for key, prm, icon in (
        ("search", {"action": "search"}, "DefaultAddonsSearch.png"),
        ("trending", {"action": "feed", "feed": "trending"}, "DefaultRecentlyAddedMovies.png"),
        ("music", {"action": "feed", "feed": "music"}, "DefaultMusicVideos.png"),
        ("gaming", {"action": "feed", "feed": "gaming"}, "DefaultAddonGame.png"),
        ("news", {"action": "feed", "feed": "news"}, "DefaultTVShows.png"),
        ("sports", {"action": "feed", "feed": "sports"}, "DefaultMovies.png"),
        ("history", {"action": "history"}, "DefaultYear.png"),
        ("favorites", {"action": "favorites"}, "DefaultFavourites.png"),
    ):
        _add_dir(handle, base_url, lbl.get(key, key.title()), prm, thumb=icon, fanart=fa)
    xbmcplugin.endOfDirectory(handle)


if __name__ == "__main__":
    main()
