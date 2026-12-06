//! Read-only stdio JSON-RPC 2.0 Model Context Protocol (MCP) server for `LinuxBox` SSOT & diagnostics.

use std::io::{self, BufRead, Write};
use std::path::Path;

use anyhow::Result;
use serde_json::{Value, json};

use crate::board_probe::list_boards_summary;
use crate::context::AppContext;
use crate::ssh::{resolve_ssh_target, run_ssh_command};
use linuxbox_schema::{validate_all, validate_sources};

#[must_use]
pub fn mcp_tools_manifest() -> Value {
    json!([
        {
            "name": "linuxbox_validate",
            "description": "Validate LinuxBox SSOT configuration (config, board, profiles, remotes, sources).",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "linuxbox_list_boards",
            "description": "List all declared SSOT boards with SoC, arch, RAM, and LED counts.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "linuxbox_list_editions",
            "description": "List available OS editions and default mode under editions/*.toml.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "linuxbox_list_sources",
            "description": "Inspect upstream firmware/rootfs/Kodi source pins from sources.toml.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "linuxbox_device_status",
            "description": "Read-only SSH query of live box mode, uptime, temp, memory, and running daemons.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "host": {"type": "string", "description": "Optional IP/hostname override"}
                },
                "additionalProperties": false
            }
        }
    ])
}

pub fn handle_mcp_request(
    req: &Value,
    root_opt: Option<&Path>,
    cfg_opt: Option<&Path>,
) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }

    let resp = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "linuxbox-mcp", "version": env!("CARGO_PKG_VERSION")}
            }
        }),
        "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {"tools": mcp_tools_manifest()}
        }),
        "tools/call" => {
            let params = req.get("params").unwrap_or(&Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").unwrap_or(&Value::Null);
            match execute_tool(name, args, root_opt, cfg_opt) {
                Ok(text) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {"content": [{"type": "text", "text": text}]}
                }),
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {"isError": true, "content": [{"type": "text", "text": err.to_string()}]}
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("Method not found: {method}")}
        }),
    };
    Some(resp)
}

fn execute_tool(
    name: &str,
    args: &Value,
    root_opt: Option<&Path>,
    cfg_opt: Option<&Path>,
) -> Result<String> {
    let ctx = AppContext::load(root_opt, cfg_opt)?;
    match name {
        "linuxbox_validate" => {
            validate_all(&ctx.config, &ctx.board, &ctx.profiles)?;
            validate_sources(&ctx.sources)?;
            Ok(serde_json::to_string_pretty(&json!({
                "ok": true,
                "edition": ctx.plan.effective_edition_id(),
                "board": ctx.board.id,
                "soc": ctx.board.soc,
                "arch": ctx.board.arch,
                "profiles": ctx.config.profiles,
                "leds": ctx.board.leds.len()
            }))?)
        }
        "linuxbox_list_boards" => {
            let boards = list_boards_summary(&ctx.root.join("boards"))?;
            Ok(serde_json::to_string_pretty(&boards)?)
        }
        "linuxbox_list_editions" => {
            let mut items = Vec::new();
            let ed_dir = ctx.root.join("editions");
            if let Ok(entries) = std::fs::read_dir(ed_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                        let raw = std::fs::read_to_string(&p).unwrap_or_default();
                        items.push(json!({"id": stem, "bytes": raw.len()}));
                    }
                }
            }
            items.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
            Ok(serde_json::to_string_pretty(&items)?)
        }
        "linuxbox_list_sources" => Ok(serde_json::to_string_pretty(&ctx.sources)?),
        "linuxbox_device_status" => {
            let host_opt = args.get("host").and_then(Value::as_str);
            let target = resolve_ssh_target(host_opt, &ctx.config.device, &ctx.state.last_discovered_ip);
            let cmd = "printf 'mode=%s\\npower=%s\\n' \"$(cat /run/linuxbox-session-mode 2>/dev/null || echo unknown)\" \"$(cat /run/linuxbox_power_state 2>/dev/null || echo unknown)\"; uptime; free -m | head -n 2; pgrep -a 'linuxbox-daemon|kodi|Xorg' || true";
            let out = run_ssh_command(&target, &ctx.config.device, cmd)?;
            Ok(format!(
                "host={target}\nstatus={}\n{}",
                out.status,
                String::from_utf8_lossy(&out.stdout)
            ))
        }
        _ => anyhow::bail!("Unknown MCP tool '{name}'"),
    }
}

/// Runs the line-delimited JSON-RPC stdio loop for the `LinuxBox` MCP server.
///
/// # Errors
/// Returns an error if reading stdin or writing serialized JSON responses fails.
pub fn run_mcp_stdio(root_opt: Option<&Path>, cfg_opt: Option<&Path>) -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Value>(trimmed) {
            Ok(val) => handle_mcp_request(&val, root_opt, cfg_opt),
            Err(err) => Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": {"code": -32700, "message": format!("Parse error: {err}")}
            })),
        };
        if let Some(payload) = resp {
            serde_json::to_writer(&mut out, &payload)?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_lists_tools_and_validates_ssot() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..");
        let req_list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let resp_list = handle_mcp_request(&req_list, Some(&root), None).unwrap();
        let tools = resp_list["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "linuxbox_validate"));
        assert!(tools.iter().any(|t| t["name"] == "linuxbox_list_boards"));

        let req_call = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {"name": "linuxbox_validate", "arguments": {}}
        });
        let resp_call = handle_mcp_request(&req_call, Some(&root), None).unwrap();
        assert_ne!(resp_call["result"]["isError"], Value::Bool(true));
    }
}
