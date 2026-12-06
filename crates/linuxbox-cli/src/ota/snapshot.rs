//! Remote pre-OTA backup snapshot capture and rollback execution over SSH.

use anyhow::{bail, Result};

use super::BACKUP_SNAPSHOT_ITEMS;
use crate::ssh::run_privileged_ssh;

/// Creates a tarball snapshot of managed `/etc` and `/usr/local/bin` files on `host`.
///
/// # Errors
/// Returns an error if SSH execution fails or the remote `tar` command returns non-zero.
pub fn create_remote_snapshot(
    host: &str,
    cfg: &linuxbox_schema::DeviceConfig,
) -> Result<Option<String>> {
    let snap_sh = format!(
        r#"mkdir -p /var/backups/linuxbox
BACKUP_PATH="/var/backups/linuxbox/pre_$(date -u +%Y%m%d_%H%M%S 2>/dev/null || echo 0).tar.gz"
ITEMS=""
for p in {BACKUP_SNAPSHOT_ITEMS}; do
    [ -e "/$p" ] && ITEMS="$ITEMS $p"
done
if [ -n "$ITEMS" ]; then
    tar -czf "$BACKUP_PATH" -C / $ITEMS 2>/dev/null || exit 1
    echo "[OTA_BACKUP_PATH] $BACKUP_PATH"
fi
BCOUNT=0
for bf in $(ls -1t /var/backups/linuxbox/pre_*.tar.gz 2>/dev/null); do
    BCOUNT=$((BCOUNT + 1))
    [ "$BCOUNT" -gt 3 ] && rm -f "$bf" 2>/dev/null || true
done"#
    );
    let out = run_privileged_ssh(host, cfg, &snap_sh)?;
    if !out.status.success() {
        bail!(
            "Failed to create remote backup snapshot on {host}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let path = stdout
        .lines()
        .find_map(|l| l.strip_prefix("[OTA_BACKUP_PATH] "))
        .map(|s| s.trim().to_string());
    Ok(path)
}

/// Restores a previously captured remote snapshot tarball and restarts target services.
///
/// # Errors
/// Returns an error if `backup_path` fails validation or remote extraction fails.
pub fn rollback_remote_backup(
    host: &str,
    cfg: &linuxbox_schema::DeviceConfig,
    backup_path: &str,
) -> Result<()> {
    let trimmed = backup_path.trim();
    if (!trimmed.starts_with("/var/backups/linuxbox/pre_")
        && !trimmed.starts_with("/var/backups/btv/pre_"))
        || !trimmed.ends_with(".tar.gz")
        || trimmed.contains("..")
        || trimmed.contains('\'')
    {
        bail!("Refusing invalid backup path for rollback: '{trimmed}'");
    }
    let inner = format!(
        "tar -xzf '{trimmed}' -C / && sysctl -p /etc/sysctl.conf >/dev/null 2>&1 || true; [ -x /etc/init.d/box-performance ] && /etc/init.d/box-performance restart >/dev/null 2>&1 || true; [ -x /etc/init.d/ir-remote ] && /etc/init.d/ir-remote restart >/dev/null 2>&1 || true; sync"
    );
    let out = run_privileged_ssh(host, cfg, &inner)?;
    if !out.status.success() {
        bail!("Rollback failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(())
}
