//! Blind write-only Linux authentication status and password verification/rotation helpers.

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::common::{RuntimeConfig, ct_eq, find_in_path};

pub fn is_valid_username(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    (bytes[0].is_ascii_lowercase() || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub fn parse_shadow_hash_entry<'a>(shadow_text: &'a str, user: &str) -> Option<&'a str> {
    for line in shadow_text.lines() {
        let mut parts = line.split(':');
        let Some(u) = parts.next() else { continue };
        if u == user {
            return parts.next();
        }
    }
    None
}

#[must_use]
pub fn shadow_hash_is_usable(hash: &str) -> bool {
    let trimmed = hash.trim();
    !trimmed.is_empty() && !trimmed.starts_with('!') && !trimmed.starts_with('*')
}

pub fn count_authorized_keys_lines(raw: &str) -> usize {
    raw.lines()
        .map(str::trim)
        .filter(|ln| !ln.is_empty() && !ln.starts_with('#'))
        .count()
}

pub fn parse_sshd_password_auth(cfg_texts: &[&str]) -> bool {
    for raw in cfg_texts {
        for line in raw.lines() {
            let code = line.split('#').next().unwrap_or("").trim();
            if code.is_empty() {
                continue;
            }
            let mut parts = code.split_whitespace();
            if let Some(key) = parts.next()
                && key.eq_ignore_ascii_case("PasswordAuthentication")
                && let Some(val) = parts.next()
            {
                return !val.eq_ignore_ascii_case("no");
            }
        }
    }
    true
}

/// Validates that a candidate password meets minimum length and character safety rules.
///
/// # Errors
/// Returns an error if the password is shorter than 8 characters or contains control characters.
pub fn validate_new_password(pw: &str) -> Result<(), String> {
    if pw.len() < 8 {
        return Err("Password must be at least 8 characters long".to_string());
    }
    if pw.contains(['\n', '\r', '\0']) {
        return Err("Password cannot contain control characters".to_string());
    }
    Ok(())
}

fn load_authorized_key_count(path: &Path) -> usize {
    fs::read_to_string(path).map_or(0, |raw| count_authorized_keys_lines(&raw))
}

fn detect_sudo_mode() -> &'static str {
    let Ok(rd) = fs::read_dir("/etc/sudoers.d") else {
        return "unknown";
    };
    let mut has_appliance = false;
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path) {
            if raw.contains("NOPASSWD: ALL") || raw.contains("NOPASSWD:ALL") {
                return "legacy-nopasswd-all";
            }
            if path.file_name().and_then(|n| n.to_str()) == Some("linuxbox-appliance") {
                has_appliance = true;
            }
        }
    }
    if has_appliance {
        "least-privilege"
    } else {
        "standard"
    }
}

fn detect_ssh_password_auth() -> bool {
    let mut files = Vec::new();
    if let Ok(rd) = fs::read_dir("/etc/ssh/sshd_config.d") {
        let mut dropins: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        dropins.sort();
        for p in dropins {
            if p.extension().and_then(|e| e.to_str()) == Some("conf")
                && let Ok(raw) = fs::read_to_string(p)
            {
                files.push(raw);
            }
        }
    }
    if let Ok(main_cfg) = fs::read_to_string("/etc/ssh/sshd_config") {
        files.push(main_cfg);
    }
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    parse_sshd_password_auth(&refs)
}

#[must_use]
pub fn build_auth_status(user: &str) -> Value {
    let shadow_raw = fs::read_to_string("/etc/shadow").unwrap_or_default();
    let root_locked = parse_shadow_hash_entry(&shadow_raw, "root")
        .is_none_or(|h| !shadow_hash_is_usable(h));
    let user_has_password = parse_shadow_hash_entry(&shadow_raw, user)
        .is_some_and(shadow_hash_is_usable);

    let user_keys = load_authorized_key_count(&Path::new("/home").join(user).join(".ssh/authorized_keys"));
    let root_keys = load_authorized_key_count(Path::new("/root/.ssh/authorized_keys"));

    json!({
        "user": user,
        "root_locked": root_locked,
        "user_has_password": user_has_password,
        "ssh_password_auth": detect_ssh_password_auth(),
        "authorized_keys_count": user_keys,
        "root_authorized_keys_count": root_keys,
        "sudo_mode": detect_sudo_mode(),
    })
}

#[cfg(target_os = "linux")]
fn verify_crypt_hash(password: &str, stored_hash: &str) -> bool {
    use std::ffi::{CStr, CString, c_char};

    #[cfg_attr(not(target_env = "musl"), link(name = "crypt"))]
    unsafe extern "C" {
        fn crypt(phrase: *const c_char, setting: *const c_char) -> *mut c_char;
    }

    let Ok(pw_c) = CString::new(password) else {
        return false;
    };
    let Ok(salt_c) = CString::new(stored_hash) else {
        return false;
    };
    // SAFETY: crypt reads valid NUL-terminated C strings and returns either NULL or a static NUL-terminated digest.
    let ptr = unsafe { crypt(pw_c.as_ptr(), salt_c.as_ptr()) };
    if ptr.is_null() {
        return false;
    }
    // SAFETY: ptr is non-null and NUL-terminated when returned by POSIX crypt().
    let Ok(computed) = unsafe { CStr::from_ptr(ptr) }.to_str() else {
        return false;
    };
    ct_eq(computed, stored_hash)
}

#[must_use]
pub fn verify_user_password(user: &str, password: &str) -> bool {
    if !is_valid_username(user) || password.is_empty() {
        return false;
    }
    let Ok(shadow_raw) = fs::read_to_string("/etc/shadow") else {
        return false;
    };
    let Some(stored) = parse_shadow_hash_entry(&shadow_raw, user) else {
        return false;
    };
    if !shadow_hash_is_usable(stored) {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        verify_crypt_hash(password, stored)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (password, stored, ct_eq("", ""));
        false
    }
}

/// Updates the Linux password for `user` blindly via `chpasswd` stdin (never logged or returned).
///
/// # Errors
/// Returns an error if validation fails or `chpasswd` exits non-zero.
pub fn rotate_user_password(user: &str, new_password: &str) -> Result<(), String> {
    if !is_valid_username(user) {
        return Err("Invalid username".to_string());
    }
    validate_new_password(new_password)?;

    let chpasswd = find_in_path("chpasswd")
        .or_else(|| {
            let p = Path::new("/usr/sbin/chpasswd");
            p.is_file().then(|| p.to_path_buf())
        })
        .ok_or_else(|| "chpasswd binary not available on target".to_string())?;

    let mut child = Command::new(chpasswd)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to launch chpasswd: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let line = format!("{user}:{new_password}\n");
        stdin
            .write_all(line.as_bytes())
            .map_err(|e| format!("Failed to write to chpasswd: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for chpasswd: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("chpasswd failed ({})", out.status)
        } else {
            err
        });
    }
    Ok(())
}

pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    if args.is_empty() || args.iter().any(|a| a == "--status" || a == "status") {
        println!("{}", build_auth_status(&cfg.user));
        return 0;
    }
    if args.iter().any(|a| a == "--rotate-password") {
        let target_user = args
            .windows(2)
            .find_map(|w| if w[0] == "--user" { Some(w[1].as_str()) } else { None })
            .unwrap_or(cfg.user.as_str());
        let mut raw = String::new();
        if io::stdin().read_to_string(&mut raw).is_err() {
            eprintln!("ERR: failed to read password from stdin");
            return 1;
        }
        let pw = raw.trim_end_matches(['\r', '\n']);
        return match rotate_user_password(target_user, pw) {
            Ok(()) => {
                println!("{}", json!({"ok": true, "user": target_user}));
                0
            }
            Err(err) => {
                println!("{}", json!({"ok": false, "error": err}));
                1
            }
        };
    }
    eprintln!("Usage: linuxbox-daemon auth-ctl [--status | --rotate-password [--user <name>]]");
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shadow_locks_and_sshd_dropins_safely() {
        let shadow = "root:!:19900:0:99999:7:::\nbox:$6$abc$xyz:19900:0:99999:7:::\n";
        assert!(!shadow_hash_is_usable(parse_shadow_hash_entry(shadow, "root").unwrap()));
        assert!(shadow_hash_is_usable(parse_shadow_hash_entry(shadow, "box").unwrap()));
        assert!(!parse_sshd_password_auth(&[
            "PasswordAuthentication no\n",
            "PasswordAuthentication yes\n",
        ]));
        assert_eq!(
            count_authorized_keys_lines("# comment\n\nssh-ed25519 AAAA linuxbox\n"),
            1
        );
        assert!(validate_new_password("1234567").is_err());
        assert!(validate_new_password("StrongPass123").is_ok());
    }
}
