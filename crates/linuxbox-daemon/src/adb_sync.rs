//! Imperative Android ADB SYNC v1 sub-protocol (`STAT`, `LIST`, `SEND`, `RECV`, `QUIT`).

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::mpsc;
#[cfg(not(unix))]
use std::time::UNIX_EPOCH;

use crate::adb_core::{
    encode_sync_dent, encode_sync_done_dent, encode_sync_fail, encode_sync_stat,
    encode_sync_status, parse_send_spec,
};

const MAX_SYNC_SPEC: usize = 4096;
const MAX_SYNC_CHUNK: usize = 32_768;

struct ChannelReader {
    rx: mpsc::Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
}

impl ChannelReader {
    fn new(rx: mpsc::Receiver<Vec<u8>>) -> Self {
        Self { rx, buf: Vec::new(), pos: 0 }
    }
}

impl Read for ChannelReader {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.buf.len() {
            match self.rx.recv() {
                Ok(chunk) if chunk.is_empty() => {}
                Ok(chunk) => {
                    self.buf = chunk;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let n = dst.len().min(self.buf.len() - self.pos);
        dst[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

fn meta_fields(meta: &fs::Metadata) -> (u32, u32, u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (
            meta.mode(),
            u32::try_from(meta.size()).unwrap_or(u32::MAX),
            u32::try_from(meta.mtime().max(0)).unwrap_or(u32::MAX),
        )
    }
    #[cfg(not(unix))]
    {
        let mode = if meta.is_dir() { 0o040_755 } else { 0o100_644 };
        let size = u32::try_from(meta.len()).unwrap_or(u32::MAX);
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| u32::try_from(d.as_secs()).unwrap_or(u32::MAX));
        (mode, size, mtime)
    }
}

fn read_sync_str(rd: &mut ChannelReader, len: u32) -> io::Result<String> {
    let cap = len as usize;
    if cap > MAX_SYNC_SPEC {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "sync path too long"));
    }
    let mut buf = vec![0u8; cap];
    rd.read_exact(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn handle_stat<W: FnMut(&[u8]) -> bool>(path: &str, send: &mut W) -> bool {
    let frame = match fs::metadata(path) {
        Ok(meta) => {
            let (mode, size, mtime) = meta_fields(&meta);
            encode_sync_stat(mode, size, mtime)
        }
        Err(_) => encode_sync_stat(0, 0, 0),
    };
    send(&frame)
}

fn handle_list<W: FnMut(&[u8]) -> bool>(path: &str, send: &mut W) -> bool {
    let mut batch = Vec::with_capacity(4096);
    if let Ok(rd) = fs::read_dir(path) {
        for entry in rd.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            let (mode, size, mtime) = meta_fields(&meta);
            let name = entry.file_name().to_string_lossy().into_owned();
            batch.extend_from_slice(&encode_sync_dent(mode, size, mtime, &name));
            if batch.len() >= 16_384 {
                if !send(&batch) {
                    return false;
                }
                batch.clear();
            }
        }
    }
    batch.extend_from_slice(&encode_sync_done_dent());
    send(&batch)
}

fn handle_recv<W: FnMut(&[u8]) -> bool>(path: &str, send: &mut W) -> bool {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) => return send(&encode_sync_fail(&format!("open {path}: {e}"))),
    };
    let mut frame = vec![0u8; 8 + MAX_SYNC_CHUNK];
    loop {
        match file.read(&mut frame[8..]) {
            Ok(0) => return send(&encode_sync_status(*b"DONE", 0)),
            Ok(n) => {
                let sz = u32::try_from(n).unwrap_or(u32::MAX);
                frame[0..8].copy_from_slice(&encode_sync_status(*b"DATA", sz));
                if !send(&frame[..8 + n]) {
                    return false;
                }
            }
            Err(e) => return send(&encode_sync_fail(&format!("read {path}: {e}"))),
        }
    }
}

fn copy_exact_to_file(rd: &mut ChannelReader, file: &mut File, total: usize) -> io::Result<()> {
    let mut buf = [0u8; 8192];
    let mut rem = total;
    while rem > 0 {
        let want = rem.min(buf.len());
        rd.read_exact(&mut buf[..want])?;
        file.write_all(&buf[..want])?;
        rem -= want;
    }
    Ok(())
}

fn handle_send<W: FnMut(&[u8]) -> bool>(
    rd: &mut ChannelReader,
    spec: &str,
    owner: Option<(u32, u32)>,
    send: &mut W,
) -> bool {
    let (path, mode) = match parse_send_spec(spec) {
        Ok(parsed) => parsed,
        Err(e) => return send(&encode_sync_fail(&e)),
    };
    if let Some(parent) = Path::new(path).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    let mut file = match File::create(path) {
        Ok(f) => f,
        Err(e) => return send(&encode_sync_fail(&format!("create {path}: {e}"))),
    };
    let mut hdr = [0u8; 8];
    loop {
        if rd.read_exact(&mut hdr).is_err() {
            return false;
        }
        let arg = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        match &hdr[0..4] {
            b"DATA" => {
                if (arg as usize) > 1_048_576 {
                    let _ = send(&encode_sync_fail("sync DATA chunk exceeds 1 MiB"));
                    return false;
                }
                if let Err(e) = copy_exact_to_file(rd, &mut file, arg as usize) {
                    let _ = send(&encode_sync_fail(&format!("write {path}: {e}")));
                    return false;
                }
            }
            b"DONE" => {
                let _ = file.flush();
                drop(file);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o777));
                    if let Some((uid, gid)) = owner
                        && (path.starts_with("/tmp/") || path.starts_with("/home/"))
                    {
                        let _ = std::os::unix::fs::chown(path, Some(uid), Some(gid));
                    }
                }
                let _ = (mode, owner);
                return send(&encode_sync_status(*b"OKAY", 0));
            }
            _ => {
                let _ = send(&encode_sync_fail("unexpected sync SEND subcommand"));
                return false;
            }
        }
    }
}

pub fn handle_sync<W: FnMut(&[u8]) -> bool>(
    rx: mpsc::Receiver<Vec<u8>>,
    owner: Option<(u32, u32)>,
    mut send_chunk: W,
) {
    let mut rd = ChannelReader::new(rx);
    let mut hdr = [0u8; 8];
    while rd.read_exact(&mut hdr).is_ok() {
        let arg = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        match &hdr[0..4] {
            b"QUIT" => break,
            b"STAT" => {
                let Ok(path) = read_sync_str(&mut rd, arg) else { break };
                if !handle_stat(&path, &mut send_chunk) {
                    break;
                }
            }
            b"LIST" => {
                let Ok(path) = read_sync_str(&mut rd, arg) else { break };
                if !handle_list(&path, &mut send_chunk) {
                    break;
                }
            }
            b"RECV" => {
                let Ok(path) = read_sync_str(&mut rd, arg) else { break };
                if !handle_recv(&path, &mut send_chunk) {
                    break;
                }
            }
            b"SEND" => {
                let Ok(spec) = read_sync_str(&mut rd, arg) else { break };
                if !handle_send(&mut rd, &spec, owner, &mut send_chunk) {
                    break;
                }
            }
            _ => {
                let _ = send_chunk(&encode_sync_fail("unsupported sync request"));
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_send_stat_list_recv_and_quit_roundtrip() {
        let dir = std::env::temp_dir().join(format!("linuxbox_adb_sync_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("probe.txt");
        let spec = format!("{},33188", file.display());

        let len_u32 = |s: &str| u32::try_from(s.len()).unwrap();
        let file_s = file.display().to_string();
        let (tx, rx) = mpsc::channel();
        let mut send_req = Vec::new();
        send_req.extend_from_slice(&encode_sync_status(*b"SEND", len_u32(&spec)));
        send_req.extend_from_slice(spec.as_bytes());
        send_req.extend_from_slice(&encode_sync_status(*b"DATA", 5));
        send_req.extend_from_slice(b"hello");
        send_req.extend_from_slice(&encode_sync_status(*b"DONE", 100));
        send_req.extend_from_slice(&encode_sync_status(*b"STAT", len_u32(&file_s)));
        send_req.extend_from_slice(file_s.as_bytes());
        send_req.extend_from_slice(&encode_sync_status(*b"RECV", len_u32(&file_s)));
        send_req.extend_from_slice(file_s.as_bytes());
        let dir_s = dir.display().to_string();
        send_req.extend_from_slice(&encode_sync_status(*b"LIST", len_u32(&dir_s)));
        send_req.extend_from_slice(dir_s.as_bytes());
        send_req.extend_from_slice(&encode_sync_status(*b"QUIT", 0));

        for chunk in send_req.chunks(7) {
            tx.send(chunk.to_vec()).unwrap();
        }
        drop(tx);

        let mut out = Vec::new();
        handle_sync(rx, None, |bytes| {
            out.extend_from_slice(bytes);
            true
        });

        assert!(out.windows(8).any(|w| w == encode_sync_status(*b"OKAY", 0)));
        assert!(out.windows(4).any(|w| w == b"STAT"));
        assert!(out.windows(5).any(|w| w == b"hello"));
        assert!(out.windows(9).any(|w| w == b"probe.txt"));
        let _ = fs::remove_dir_all(&dir);
    }
}
