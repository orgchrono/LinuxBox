pub mod boot_leds;
pub mod runtime;
pub mod schemas;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::board::{BoardSpec, LedSemanticsSpec, XorgDriver};
use crate::config::UserConfig;
use crate::edition::EditionSpec;
use crate::profile::{HubLink, OpenRcSpec, PackageList, ProfileSpec};
use crate::remote::RemoteSpec;
use crate::SchemaError;

pub use schemas::export_json_schemas;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedPlan {
    pub board: BoardSpec,
    pub config: UserConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<EditionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteSpec>,
    #[serde(default)]
    pub effective_led_semantics: LedSemanticsSpec,
    pub xorg_driver: XorgDriver,
    pub zram_mb: u32,
    pub zram_algo: String,
    pub swappiness: u32,
    pub packages: PackageList,
    pub openrc: OpenRcSpec,
    pub hub_links: Vec<HubLink>,
}

pub(crate) fn push_unique(dst: &mut Vec<String>, seen: &mut HashSet<String>, items: &[String]) {
    for item in items {
        if seen.insert(item.clone()) {
            dst.push(item.clone());
        }
    }
}

impl ResolvedPlan {
    #[must_use]
    pub fn resolve(config: &UserConfig, board: &BoardSpec, profiles: &[ProfileSpec]) -> Self {
        Self::resolve_with_ssot(config, board, profiles, None, None)
    }

    #[must_use]
    pub fn resolve_with_ssot(
        config: &UserConfig,
        board: &BoardSpec,
        profiles: &[ProfileSpec],
        edition: Option<EditionSpec>,
        remote: Option<RemoteSpec>,
    ) -> Self {
        let mut packages = PackageList::default();
        let mut seen_alp_req = HashSet::new();
        let mut seen_alp_opt = HashSet::new();
        let mut seen_deb_req = HashSet::new();
        let mut seen_deb_opt = HashSet::new();

        let mut openrc = OpenRcSpec::default();
        let mut seen_sysinit = HashSet::new();
        let mut seen_boot = HashSet::new();
        let mut seen_default = HashSet::new();

        let mut hub_links = Vec::new();
        let mut seen_links = HashSet::new();

        for p in profiles {
            push_unique(
                &mut packages.alpine_required,
                &mut seen_alp_req,
                &p.packages.alpine_required,
            );
            push_unique(
                &mut packages.alpine_optional,
                &mut seen_alp_opt,
                &p.packages.alpine_optional,
            );
            push_unique(
                &mut packages.debian_required,
                &mut seen_deb_req,
                &p.packages.debian_required,
            );
            push_unique(
                &mut packages.debian_optional,
                &mut seen_deb_opt,
                &p.packages.debian_optional,
            );

            push_unique(&mut openrc.sysinit, &mut seen_sysinit, &p.openrc.sysinit);
            push_unique(&mut openrc.boot, &mut seen_boot, &p.openrc.boot);
            push_unique(&mut openrc.default, &mut seen_default, &p.openrc.default);

            for lnk in &p.hub_links {
                if seen_links.insert((lnk.name.clone(), lnk.port)) {
                    hub_links.push(lnk.clone());
                }
            }
        }

        packages.alpine_optional.retain(|p| !seen_alp_req.contains(p));
        packages.debian_optional.retain(|p| !seen_deb_req.contains(p));

        let effective_led_semantics = config.leds.resolve_semantics(&board.led_semantics);

        Self {
            board: board.clone(),
            config: config.clone(),
            edition,
            remote,
            effective_led_semantics,
            xorg_driver: config.desktop.xorg_driver.unwrap_or(board.boot.xorg_driver),
            zram_mb: config.memory.zram_mb.unwrap_or(board.memory.default_zram_mb),
            zram_algo: config
                .memory
                .zram_algo
                .clone()
                .unwrap_or_else(|| board.memory.zram_algo.clone()),
            swappiness: config.memory.swappiness.unwrap_or(board.memory.swappiness),
            packages,
            openrc,
            hub_links,
        }
    }

    #[must_use]
    pub fn effective_edition_id(&self) -> &str {
        if let Some(ref ed) = self.edition {
            return &ed.id;
        }
        if !self.config.edition.trim().is_empty() {
            return &self.config.edition;
        }
        "linuxbox"
    }

    #[must_use]
    pub fn effective_default_mode(&self) -> &str {
        if let Some(ref ed) = self.edition {
            return match ed.default_mode.as_str() {
                "pcbox" => "pcbox",
                "headless" => "headless",
                "libreelec" => "libreelec",
                _ => "linuxtv",
            };
        }
        if self.config.profiles.iter().any(|p| p == "linuxtv") {
            "linuxtv"
        } else {
            "pcbox"
        }
    }

    #[must_use]
    pub fn effective_remote_id(&self) -> String {
        self.remote
            .as_ref()
            .map(|r| r.id.clone())
            .or_else(|| self.config.remote.clone())
            .or_else(|| self.board.ir.remote.clone())
            .unwrap_or_else(|| crate::defaults::DEFAULTS.defaults.remote.clone())
    }

    #[must_use]
    pub fn effective_keymap_filename(&self) -> String {
        if let Some(ref rem) = self.remote
            && !rem.keymap_file.trim().is_empty()
        {
            return rem.keymap_file.trim().to_string();
        }
        self.board.ir.keymap.trim().to_string()
    }

    /// Serializes the resolved plan to pretty JSON for build tooling.
    ///
    /// # Errors
    /// Returns `SchemaError::Json` if JSON serialization fails.
    pub fn to_build_plan_json(&self) -> Result<String, SchemaError> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}
