use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use linuxbox_schema::{
    load_board, load_edition, load_profiles, load_remote, load_toml, validate_all,
    validate_edition, validate_remote, validate_sources, BoardSpec, EditionSpec, ProfileSpec,
    RemoteSpec, ResolvedPlan, RuntimeState, SourcesManifest, UserConfig,
};

#[derive(Debug, Clone)]
pub struct AppContext {
    pub root: PathBuf,
    pub config_path: PathBuf,
    pub config: UserConfig,
    pub board: BoardSpec,
    pub profiles: Vec<ProfileSpec>,
    pub edition: Option<EditionSpec>,
    pub remote: Option<RemoteSpec>,
    pub sources: SourcesManifest,
    pub plan: ResolvedPlan,
    pub state_path: PathBuf,
    pub state: RuntimeState,
}

impl AppContext {
    /// Loads and validates `linuxbox.toml`, `boards/`, `profiles/`, `editions/`, `remotes/`, and `sources.toml`.
    ///
    /// # Errors
    /// Returns an error if any SSOT file is missing, unreadable, or fails schema validation.
    pub fn load(root_opt: Option<&Path>, config_opt: Option<&Path>) -> Result<Self> {
        let root = resolve_repo_root(root_opt)?;
        let config_path = resolve_config_path(&root, config_opt)?;
        let config: UserConfig = load_toml(&config_path)
            .with_context(|| format!("Failed to load config '{}'", config_path.display()))?;
        let board = load_board(&root.join("boards"), &config.board)
            .with_context(|| format!("Failed to load board '{}'", config.board))?;
        let profiles = load_profiles(&root.join("profiles"), &config.profiles)
            .with_context(|| "Failed to load profiles")?;
        let sources: SourcesManifest = load_toml(&root.join("sources.toml"))
            .with_context(|| "Failed to load sources.toml")?;

        validate_all(&config, &board, &profiles)
            .map_err(|e| anyhow::anyhow!("SSOT validation failed: {e}"))?;
        validate_sources(&sources)
            .map_err(|e| anyhow::anyhow!("SSOT sources.toml validation failed: {e}"))?;

        let editions_dir = root.join("editions");
        let edition = if editions_dir.is_dir() {
            let ed = load_edition(&editions_dir, &config.edition)
                .with_context(|| format!("Failed to load edition '{}'", config.edition))?;
            validate_edition(&ed)
                .map_err(|e| anyhow::anyhow!("SSOT edition '{}' invalid: {e}", config.edition))?;
            Some(ed)
        } else {
            None
        };

        let remotes_dir = root.join("remotes");
        let effective_remote_id = config
            .remote
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(board.ir.remote.as_deref())
            .unwrap_or("");
        let remote = if remotes_dir.is_dir() && !effective_remote_id.trim().is_empty() {
            let rem = load_remote(&remotes_dir, effective_remote_id)
                .with_context(|| format!("Failed to load remote '{effective_remote_id}'"))?;
            validate_remote(&rem)
                .map_err(|e| anyhow::anyhow!("SSOT remote '{effective_remote_id}' invalid: {e}"))?;
            Some(rem)
        } else {
            None
        };

        let plan = ResolvedPlan::resolve_with_ssot(
            &config,
            &board,
            &profiles,
            edition.clone(),
            remote.clone(),
        );
        let state_path = root.join(&linuxbox_schema::DEFAULTS.paths.state_relpath);
        let legacy_state = root.join(".btv").join("state.json");
        let state = if state_path.is_file() {
            load_state(&state_path)
        } else {
            load_state(&legacy_state)
        };

        Ok(Self {
            root,
            config_path,
            config,
            board,
            profiles,
            edition,
            remote,
            sources,
            plan,
            state_path,
            state,
        })
    }

    /// Persists `.linuxbox/state.json` atomically after creating parent directories.
    ///
    /// # Errors
    /// Returns an error if serialization or filesystem writes fail.
    pub fn save_state(&self) -> Result<()> {
        if let Some(parent) = self.state_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(&self.state)?;
        fs::write(&self.state_path, body + "\n")?;
        Ok(())
    }

    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.root.join(&linuxbox_schema::DEFAULTS.paths.logs_relpath)
    }
}

/// Locates the `LinuxBox` workspace root from `root_opt`, `cwd`, or executable ancestors.
///
/// # Errors
/// Returns an error if no matching directory containing `boards/`, `profiles/`, and `assets/` exists.
pub fn resolve_repo_root(root_opt: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = root_opt {
        if is_repo_root(p) {
            return Ok(p.to_path_buf());
        }
        bail!("Directory '{}' does not contain boards/, profiles/, and assets/", p.display());
    }

    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        for anc in cwd.ancestors() {
            candidates.push(anc.to_path_buf());
        }
    }
    if let Ok(exe) = env::current_exe() {
        for anc in exe.ancestors() {
            candidates.push(anc.to_path_buf());
        }
    }

    for cand in candidates {
        if is_repo_root(&cand) {
            return Ok(cand);
        }
    }
    bail!("Could not locate LinuxBox repository root (expected boards/, profiles/, assets/)");
}

fn is_repo_root(p: &Path) -> bool {
    p.join("boards").is_dir() && p.join("profiles").is_dir() && p.join("assets").is_dir()
}

fn resolve_config_path(root: &Path, config_opt: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = config_opt {
        let joined = if p.is_absolute() {
            p.to_path_buf()
        } else {
            let cwd_p = env::current_dir()?.join(p);
            if cwd_p.exists() {
                cwd_p
            } else {
                root.join(p)
            }
        };
        if !joined.is_file() {
            bail!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::ErrorsMissingFile,
                    &[("path", &joined.display().to_string())],
                )
            );
        }
        return Ok(joined);
    }

    let user_cfg = root.join(&linuxbox_schema::DEFAULTS.paths.config_filename);
    if user_cfg.is_file() {
        return Ok(user_cfg);
    }
    let example_cfg = root.join(&linuxbox_schema::DEFAULTS.paths.example_config_filename);
    if example_cfg.is_file() {
        return Ok(example_cfg);
    }
    bail!(
        "{}",
        linuxbox_i18n::tf(
            linuxbox_i18n::MsgKey::ErrorsMissingFile,
            &[("path", &user_cfg.display().to_string())],
        )
    );
}

fn load_state(path: &Path) -> RuntimeState {
    if let Ok(raw) = fs::read_to_string(path)
        && let Ok(st) = serde_json::from_str::<RuntimeState>(&raw)
    {
        return st;
    }
    RuntimeState::default()
}
