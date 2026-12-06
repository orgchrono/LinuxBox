pub mod remote;

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Subcommand;
use linuxbox_schema::{load_remote, validate_remote, RemoteSpec};

use crate::context::AppContext;
use crate::discover::pick_target_host;
use remote::{run_ir_audit, run_ir_capture};

#[derive(Debug, Subcommand)]
pub enum IrAction {
    /// Capture live IR scancodes on physical remote
    Capture {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        duration: Option<u64>,
        #[arg(long, default_value = "custom-remote")]
        remote_id: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Show dual-mode `LinuxTV` vs `PCBox` remote action table
    Map {
        #[arg(long)]
        remote: Option<String>,
    },
    /// Audit IR daemon, actions JSON, keymaps, and /dev/input/event*
    Test {
        #[arg(long)]
        host: Option<String>,
    },
}

/// Formats the side-by-side `LinuxTV` vs `PCBox` action mapping table for a remote profile.
#[must_use]
pub fn render_ir_map_table(spec: &RemoteSpec) -> String {
    let mut keys: Vec<String> = spec
        .actions
        .linuxtv
        .keys()
        .chain(spec.actions.pcbox.keys())
        .cloned()
        .collect();
    keys.sort();
    keys.dedup();

    let mut out = format!(
        "{}\n{}\n{}\n",
        linuxbox_i18n::tf(
            linuxbox_i18n::MsgKey::CliIrTableHeaderMeta,
            &[
                ("id", &spec.id),
                ("name", &spec.name),
                ("protocol", &spec.protocol),
                ("variant", &spec.variant),
                ("keymap", &spec.keymap_file),
            ],
        ),
        linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliIrTableCols),
        "-".repeat(68)
    );
    for k in keys {
        let ltv = spec
            .actions
            .linuxtv
            .get(&k)
            .map_or("-", String::as_str);
        let pc = spec
            .actions
            .pcbox
            .get(&k)
            .map_or("-", String::as_str);
        let _ = writeln!(out, "{k:<18} {ltv:<24} {pc:<24}");
    }
    out
}

/// Executes the `linuxbox ir` CLI subcommand.
///
/// # Errors
/// Returns an error if remote loading, validation, capture, or audit fails.
pub fn handle_ir(ctx: &mut AppContext, action: IrAction) -> Result<()> {
    match action {
        IrAction::Map { remote } => {
            let rem_id = remote
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(|| ctx.plan.effective_remote_id(), String::from);
            let spec = load_remote(&ctx.root.join("remotes"), &rem_id).with_context(|| {
                linuxbox_i18n::tf(linuxbox_i18n::MsgKey::ErrorsIrLoadFailed, &[("id", &rem_id)])
            })?;
            validate_remote(&spec).map_err(|e| {
                anyhow::anyhow!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::ErrorsIrInvalidSpec,
                        &[("id", &rem_id), ("err", &e.to_string())],
                    )
                )
            })?;
            print!("{}", render_ir_map_table(&spec));
        }
        IrAction::Capture {
            host,
            duration,
            remote_id,
            out,
        } => {
            let ip = pick_target_host(ctx, host.as_deref(), true)?;
            run_ir_capture(ctx, &ip, duration, &remote_id, out.as_deref())?;
        }
        IrAction::Test { host } => {
            let ip = pick_target_host(ctx, host.as_deref(), true)?;
            run_ir_audit(ctx, &ip)?;
        }
    }
    Ok(())
}
