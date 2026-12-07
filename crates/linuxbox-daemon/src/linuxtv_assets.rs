#![forbid(unsafe_code)]
//! Static Kodi skin, userdata, and helper add-on assets embedded verbatim from `assets/kodi/`.

pub const LINUXBOX_SKIN_REV: &str = "1";
pub const LINUXBOX_ACCOUNTS_ADDON_REV: &str = "1";
pub const LINUXBOX_YTFREE_ADDON_REV: &str = "1";

pub const SKIN_COLORS_DEFAULTS_XML: &str =
    include_str!("../../../assets/kodi/skin/colors_defaults.xml");
pub const SKIN_CARD_THUMB_VAR_XML: &str =
    include_str!("../../../assets/kodi/skin/card_thumb_var.xml");
pub const SKIN_VIEW_500_WALL_XML: &str =
    include_str!("../../../assets/kodi/skin/view_500_wall.xml");
pub const SKIN_HOME_XML: &str = include_str!("../../../assets/kodi/skin/home.xml");
pub const SKIN_INCLUDES_PERF_HUD_XML: &str =
    include_str!("../../../assets/kodi/skin/includes_perf_hud.xml");
pub const SKIN_DIALOG_QR_PANEL_XML: &str =
    include_str!("../../../assets/kodi/skin/dialog_qr_panel.xml");
pub const REMOTE_KEYMAP_XML: &str =
    include_str!("../../../assets/kodi/userdata/remote_keymap.xml");

pub const ACCOUNTS_ADDON_XML: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/addon.xml");
pub const ACCOUNTS_SERVICE_PY: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/service.py");
pub const ACCOUNTS_MANAGER_PY: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/manager.py");
pub const ACCOUNTS_BRIDGE_COMMON_PY: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/bridge_common.py");
pub const ACCOUNTS_ACCOUNTS_UI_PY: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/accounts_ui.py");
pub const ACCOUNTS_SYSTEM_UI_PY: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/system_ui.py");
pub const ACCOUNTS_DISPLAY_UI_PY: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/display_ui.py");
pub const ACCOUNTS_PLAYBACK_TRACKS_PY: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/playback_tracks.py");
pub const ACCOUNTS_PLAYBACK_PROMPT_PY: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/playback_prompt.py");
pub const ACCOUNTS_WIFI_UI_PY: &str =
    include_str!("../../../assets/kodi/addons/service.linuxbox.accounts/wifi_ui.py");
pub const ACCOUNTS_PROMPT_DIALOG_XML: &str =
    include_str!("../../../assets/kodi/skin/dialog_playback_prompt.xml");

pub const YTFREE_ADDON_XML: &str =
    include_str!("../../../assets/kodi/addons/plugin.video.linuxbox.ytfree/addon.xml");
pub const YTFREE_DEFAULT_PY: &str =
    include_str!("../../../assets/kodi/addons/plugin.video.linuxbox.ytfree/default.py");
pub const YTFREE_ICON_PNG: &[u8] =
    include_bytes!("../../../assets/kodi/addons/plugin.video.linuxbox.ytfree/icon.png");

pub const OBSOLETE_ADDONS: &[&str] = &[
    "skin.alpinebox",
    "service.alpinebox.accounts",
    "plugin.video.alpinebox.ytfree",
];

pub const SYSTEM_BINARY_ADDONS: &[&str] = &[
    "inputstream.adaptive",
    "inputstream.ffmpegdirect",
    "inputstream.rtmp",
    "pvr.iptvsimple",
    "vfs.libarchive",
];

pub const ESTUARY_HIDE_EMPTY_SETTINGS: &[&str] = &[
    "homemenunomoviebutton",
    "homemenunotvshowbutton",
    "homemenunomusicbutton",
    "homemenunomusicvideobutton",
    "homemenunotvbutton",
    "homemenunoradiobutton",
    "homemenunogamesbutton",
    "homemenunopicturesbutton",
    "homemenunoweatherbutton",
    "home_no_categories_widget",
];

pub const NETFLIX_VIEWMODE_KEYS: &[&str] = &[
    "viewmodeprofilesid",
    "viewmodemainmenuid",
    "viewmodemylistid",
    "viewmodefolderid",
    "viewmodemovieid",
    "viewmodeshowid",
    "viewmodeseasonid",
    "viewmodeepisodeid",
    "viewmodesearchid",
    "viewmodeexportedid",
];

pub const FAVOURITE_ADDONS: &[(&str, &str, &str)] = &[
    ("Disney+", "slyguy.disney.plus", "plugin://slyguy.disney.plus/"),
    ("Netflix", "plugin.video.netflix", "plugin://plugin.video.netflix/"),
    ("Prime Video", "plugin.video.amazon-test", "plugin://plugin.video.amazon-test/"),
    ("HBO Max", "slyguy.max", "plugin://slyguy.max/"),
    ("Paramount+", "slyguy.paramount.plus", "plugin://slyguy.paramount.plus/"),
    ("YouTube", "plugin.video.youtube", "plugin://plugin.video.youtube/"),
    ("Pluto TV (Free)", "slyguy.pluto.tv.provider", "plugin://slyguy.pluto.tv.provider/"),
    ("Samsung TV Plus (Free)", "slyguy.samsung.tv.plus", "plugin://slyguy.samsung.tv.plus/"),
    ("Plex Live (Free)", "slyguy.plex.live", "plugin://slyguy.plex.live/"),
];

pub const INPUTSTREAM_ADAPTIVE_SETTINGS_XML: &str = "\
<settings version=\"2\">
  <setting id=\"adaptivestream.type\" default=\"false\">fixed-res</setting>
  <setting id=\"adaptivestream.res.max\" default=\"false\">4K</setting>
  <setting id=\"adaptivestream.res.secure.max\" default=\"false\">4K</setting>
  <setting id=\"overrides.ignore.screen.res\" default=\"false\">true</setting>
  <setting id=\"DECRYPTERPATH\" default=\"false\">special://home/cdm</setting>
</settings>
";

pub const YOUTUBE_SETTINGS_XML: &str = "\
<settings version=\"2\">
  <setting id=\"kodion.setup_wizard\" default=\"false\">false</setting>
  <setting id=\"kodion.thumbnail.size\" default=\"false\">2</setting>
  <setting id=\"kodion.fanart.selection\" default=\"false\">3</setting>
</settings>
";
