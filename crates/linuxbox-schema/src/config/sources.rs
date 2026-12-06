use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SourcesManifest {
    pub version: String,
    pub rkbin: RkbinSource,
    #[serde(default)]
    pub nura: NuraSource,
    #[serde(alias = "alpine")]
    pub rootfs: RootfsSource,
    pub images: ImagesManifest,
    #[serde(default)]
    pub kodi: KodiSource,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RkbinSource {
    pub loader_name: String,
    pub loader_url: String,
    #[serde(default)]
    pub loader_sha256: String,
    pub repo_url: String,
    #[serde(default)]
    pub alt_loader_url: String,
    #[serde(default)]
    pub rkdeveloptool_url: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct NuraSource {
    #[serde(default)]
    pub home_url: String,
    #[serde(default)]
    pub wiki_url: String,
    #[serde(default)]
    pub pmbootstrap_repo: String,
    #[serde(default)]
    pub pmaports_repo: String,
    #[serde(default)]
    pub device_target: String,
    #[serde(default)]
    pub repo_mirror: String,
    #[serde(default)]
    pub images_url: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct RootfsLayers {
    #[serde(default = "default_core_layer")]
    pub core: String,
    #[serde(default = "default_tv_layer")]
    pub tv: String,
    #[serde(default = "default_pc_layer")]
    pub pc: String,
}

fn default_core_layer() -> String {
    "core-rootfs".to_string()
}

fn default_tv_layer() -> String {
    "tv-rootfs".to_string()
}

fn default_pc_layer() -> String {
    "pc-rootfs".to_string()
}

fn default_rootfs_provider() -> String {
    "alpine".to_string()
}

fn default_rootfs_arch() -> String {
    "armv7".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RootfsSource {
    #[serde(default = "default_rootfs_provider")]
    pub provider: String,
    #[serde(default = "default_rootfs_arch")]
    pub arch: String,
    pub branch: String,
    pub mirror: String,
    #[serde(default)]
    pub repos: Vec<String>,
    #[serde(default)]
    pub pmbootstrap_repo: String,
    #[serde(default)]
    pub minirootfs_url: String,
    #[serde(default)]
    pub minirootfs_sha256: String,
    #[serde(default)]
    pub layers: RootfsLayers,
}

pub type AlpineSource = RootfsSource;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImagesManifest {
    pub armbian: ImageSource,
    pub libreelec: ImageSource,
    #[serde(default)]
    pub multitool: Option<ImageSource>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ImageSource {
    pub filename: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub page_url: String,
    #[serde(default)]
    pub releases_url: String,
    #[serde(default)]
    pub releases_api_url: String,
    #[serde(default)]
    pub asset_contains: Vec<String>,
    #[serde(default)]
    pub repo_url: String,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct KodiRepoSource {
    pub id: String,
    pub xml_url: String,
    pub datadir: String,
    #[serde(default)]
    pub zip_fallback_id: String,
    #[serde(default)]
    pub zip_fallback_url: String,
    #[serde(default)]
    pub project_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct KodiSource {
    #[serde(default)]
    pub release_series: String,
    #[serde(default)]
    pub widevine_modules_url: String,
    #[serde(default)]
    pub widevine_base_url: String,
    #[serde(default)]
    pub repos: Vec<KodiRepoSource>,
}
