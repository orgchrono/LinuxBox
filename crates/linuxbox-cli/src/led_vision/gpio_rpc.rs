//! SSH JSON-line GPIO RPC client for fast optical calibration sweeps.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout};

use anyhow::{Context, Result, bail};
use linuxbox_schema::{DeviceConfig, LedPinDrive};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ssh::spawn_ssh_stdio;

#[derive(Debug, Deserialize)]
struct RpcReady {
    ready: bool,
    #[serde(default)]
    version: String,
}

#[derive(Debug, Deserialize)]
pub struct ElectricalProbeItem {
    pub chip: String,
    pub line: u32,
    #[serde(default)]
    pub rk: String,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub electrical_score: i32,
    #[serde(default)]
    pub priority_score: i32,
}

pub struct GpioRpcClient {
    child: Child,
    stdin: Option<ChildStdin>,
    reader: BufReader<ChildStdout>,
}

impl GpioRpcClient {
    pub fn connect(host: &str, cfg: &DeviceConfig) -> Result<Self> {
        let inner_rpc = "if [ -x /usr/local/bin/linuxbox-daemon ]; then exec /usr/local/bin/linuxbox-daemon led-ctl --gpio-rpc; else exec /usr/bin/python3 -u /usr/local/bin/led-ctl --gpio-rpc; fi";
        let remote_cmd = if cfg.user == "root" {
            inner_rpc.to_string()
        } else {
            let pw = cfg.ssh_password.replace('\'', "'\\''");
            format!(
                "sudo -n true 2>/dev/null || printf '%s\\n' '{pw}' | sudo -S -v 2>/dev/null; exec sudo -n sh -c '{inner_rpc}'"
            )
        };
        let mut child = spawn_ssh_stdio(host, cfg, &remote_cmd)?;
        let stdin = child.stdin.take().context("Missing SSH RPC stdin pipe")?;
        let stdout = child.stdout.take().context("Missing SSH RPC stdout pipe")?;
        let mut reader = BufReader::new(stdout);

        let mut banner = String::new();
        reader.read_line(&mut banner)?;
        let parsed: RpcReady = serde_json::from_str(banner.trim()).with_context(|| {
            let err_msg = child
                .stderr
                .take()
                .map_or_default(|mut s| {
                    let mut buf = String::new();
                    let _ = s.read_to_string(&mut buf);
                    buf
                });
            format!(
                "Invalid RPC handshake from led-ctl --gpio-rpc: '{}' (stderr: {})",
                banner.trim(),
                err_msg.trim()
            )
        })?;
        if !parsed.ready {
            bail!("led-ctl --gpio-rpc reported ready=false");
        }
        let _ = parsed.version;
        Ok(Self {
            child,
            stdin: Some(stdin),
            reader,
        })
    }

    fn call(&mut self, req: &Value) -> Result<Value> {
        let stdin = self.stdin.as_mut().context("RPC stdin already closed")?;
        let line = serde_json::to_string(req)?;
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;

        let mut resp_line = String::new();
        let n = self.reader.read_line(&mut resp_line)?;
        if n == 0 {
            bail!("Unexpected EOF from led-ctl --gpio-rpc");
        }
        let val: Value = serde_json::from_str(resp_line.trim())
            .with_context(|| format!("Invalid JSON response from GPIO RPC: '{}'", resp_line.trim()))?;
        if !val.get("ok").and_then(Value::as_bool).unwrap_or(false) {
            let err = val.get("error").and_then(Value::as_str).unwrap_or("unknown RPC failure");
            bail!("GPIO RPC error: {err}");
        }
        Ok(val)
    }

    pub fn set_pins(&mut self, pins: &[LedPinDrive], release_others: bool) -> Result<()> {
        let json_pins: Vec<Value> = pins
            .iter()
            .map(|p| {
                let mut obj = json!({
                    "chip": p.chip,
                    "line": p.line,
                    "state": p.state.as_str(),
                });
                if let Some(d) = p.duty {
                    obj["duty"] = json!(d);
                }
                obj
            })
            .collect();
        self.call(&json!({ "op": "set", "pins": json_pins, "release_others": release_others }))?;
        Ok(())
    }

    pub fn release_all(&mut self) -> Result<()> {
        self.call(&json!({ "op": "release_all" }))?;
        Ok(())
    }

    pub fn probe_electrical(&mut self, all_free: bool) -> Result<Vec<ElectricalProbeItem>> {
        let val = self.call(&json!({ "op": "probe_electrical", "all_free": all_free }))?;
        let items: Vec<ElectricalProbeItem> = serde_json::from_value(
            val.get("probed").cloned().unwrap_or_else(|| json!([])),
        )?;
        Ok(items)
    }

    pub fn close(mut self) {
        if self.stdin.is_some() {
            let _ = self.call(&json!({ "op": "quit" }));
            self.stdin.take();
        }
        let _ = self.child.wait();
    }
}

impl Drop for GpioRpcClient {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.write_all(b"{\"op\":\"quit\"}\n");
            let _ = stdin.flush();
        }
        let _ = self.child.wait();
    }
}
