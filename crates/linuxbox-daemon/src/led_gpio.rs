//! Linux gpiochip character device client with protected-pin guardrails.

use std::collections::{BTreeSet, HashMap};

use crate::led_config_core::{DriveState, LedConfig, PinKey};

#[cfg(target_os = "linux")]
const GPIO_GET_LINEHANDLE_IOCTL: u32 = 0xC16C_B403;
#[cfg(target_os = "linux")]
const GPIOHANDLE_GET_LINE_VALUES_IOCTL: u32 = 0xC040_B408;
#[cfg(target_os = "linux")]
const GPIOHANDLE_SET_LINE_VALUES_IOCTL: u32 = 0xC040_B409;
#[cfg(target_os = "linux")]
const GPIOHANDLE_REQUEST_INPUT: u32 = 0x01;
#[cfg(target_os = "linux")]
const GPIOHANDLE_REQUEST_OUTPUT: u32 = 0x02;

#[cfg(target_os = "linux")]
#[repr(C)]
struct GpioHandleRequest {
    lineoffsets: [u32; 64],
    flags: u32,
    default_values: [u8; 64],
    consumer_label: [u8; 32],
    lines: u32,
    fd: i32,
}

#[cfg(target_os = "linux")]
const _: () = assert!(std::mem::size_of::<GpioHandleRequest>() == 364);

#[cfg(target_os = "linux")]
#[repr(C)]
struct GpioHandleData {
    values: [u8; 64],
}

#[cfg(target_os = "linux")]
const _: () = assert!(std::mem::size_of::<GpioHandleData>() == 64);

#[cfg(target_os = "linux")]
#[allow(clippy::cast_possible_wrap)] // Linux GPIO chardev ioctl constants pass bit-preserved to musl libc::ioctl
const fn gpio_ioctl(raw: u32) -> libc::Ioctl {
    raw as _
}

#[cfg(target_os = "linux")]
#[inline]
pub(crate) fn write_line_fd(hfd: i32, val: u8) -> bool {
    let mut data = GpioHandleData { values: [0u8; 64] };
    data.values[0] = val;
    // SAFETY: `hfd` is a valid `GPIOHANDLE` FD and `data` matches `struct gpiohandle_data`.
    unsafe { libc::ioctl(hfd, gpio_ioctl(GPIOHANDLE_SET_LINE_VALUES_IOCTL), &mut data) == 0 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandleDir {
    In,
    Out,
}

pub struct GpioClient {
    protected: BTreeSet<PinKey>,
    critical: BTreeSet<PinKey>,
    valid_chips: BTreeSet<String>,
    max_lines: u32,
    #[cfg(target_os = "linux")]
    handles: HashMap<PinKey, (i32, HandleDir)>,
    #[cfg(not(target_os = "linux"))]
    handles: HashMap<PinKey, (DriveState, HandleDir)>,
}

impl GpioClient {
    pub fn new(cfg: &LedConfig) -> Self {
        let protected = cfg.protected.union(&cfg.critical_pins).cloned().collect();
        Self {
            protected,
            critical: cfg.critical_pins.clone(),
            valid_chips: cfg.valid_chips.clone(),
            max_lines: cfg.max_lines,
            handles: HashMap::new(),
        }
    }

    pub fn update_policy(&mut self, cfg: &LedConfig) {
        self.critical.clone_from(&cfg.critical_pins);
        self.valid_chips.clone_from(&cfg.valid_chips);
        self.max_lines = cfg.max_lines;
        self.protected = cfg.protected.union(&cfg.critical_pins).cloned().collect();
    }

    pub fn is_blocked(&self, key: &PinKey) -> bool {
        self.protected.contains(key)
            || self.critical.contains(key)
            || !self.valid_chips.contains(&key.0)
            || key.1 >= self.max_lines
    }

    pub fn set_state(&mut self, chip: &str, line: u32, state: DriveState) -> bool {
        let key = (chip.to_string(), line);
        if self.is_blocked(&key) {
            return false;
        }

        #[cfg(target_os = "linux")]
        {
            let target_dir = if state == DriveState::Hiz {
                HandleDir::In
            } else {
                HandleDir::Out
            };
            let raw_val = u8::from(state == DriveState::High);
            if let Some(&(hfd, cur_dir)) = self.handles.get(&key) {
                if cur_dir == target_dir
                    && (target_dir == HandleDir::In || write_line_fd(hfd, raw_val))
                {
                    return true;
                }
                self.close_key(&key);
            }

            let Ok(dev_c) = std::ffi::CString::new(format!("/dev/{chip}")) else {
                return false;
            };
            // SAFETY: NUL-terminated path with `O_RDONLY | O_CLOEXEC`.
            let cfd = unsafe { libc::open(dev_c.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
            if cfd < 0 {
                return false;
            }
            let mut req = GpioHandleRequest {
                lineoffsets: [0u32; 64],
                flags: if target_dir == HandleDir::In {
                    GPIOHANDLE_REQUEST_INPUT
                } else {
                    GPIOHANDLE_REQUEST_OUTPUT
                },
                default_values: [0u8; 64],
                consumer_label: [0u8; 32],
                lines: 1,
                fd: -1,
            };
            req.lineoffsets[0] = line;
            if target_dir == HandleDir::Out {
                req.default_values[0] = raw_val;
            }
            let lbl = b"linuxbox-led\0";
            req.consumer_label[..lbl.len()].copy_from_slice(lbl);

            // SAFETY: `cfd` is open and `req` matches `struct gpiohandle_request` (364 bytes).
            let rc = unsafe { libc::ioctl(cfd, gpio_ioctl(GPIO_GET_LINEHANDLE_IOCTL), &mut req) };
            // SAFETY: `cfd` is an owned open gpiochip descriptor closed right after handle acquisition.
            unsafe { libc::close(cfd) };
            if rc == 0 && req.fd > 0 {
                self.handles.insert(key, (req.fd, target_dir));
                return true;
            }
            false
        }

        #[cfg(not(target_os = "linux"))]
        {
            let target_dir = if state == DriveState::Hiz {
                HandleDir::In
            } else {
                HandleDir::Out
            };
            self.handles.insert(key, (state, target_dir));
            true
        }
    }

    pub fn held_keys(&self) -> Vec<PinKey> {
        self.handles.keys().cloned().collect()
    }

    #[cfg(target_os = "linux")]
    pub fn handle_fd(&self, key: &PinKey) -> Option<i32> {
        self.handles.get(key).map(|&(fd, _)| fd)
    }

    pub fn release_pin(&mut self, chip: &str, line: u32) {
        self.close_key(&(chip.to_string(), line));
    }

    pub fn read_input(&mut self, chip: &str, line: u32) -> Option<u8> {
        if !self.set_state(chip, line, DriveState::Hiz) {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            let &(hfd, _) = self.handles.get(&(chip.to_string(), line))?;
            let mut data = GpioHandleData { values: [0u8; 64] };
            // SAFETY: `hfd` is an open input line handle FD and `data` is 64 bytes matching kernel ABI.
            let rc = unsafe { libc::ioctl(hfd, gpio_ioctl(GPIOHANDLE_GET_LINE_VALUES_IOCTL), &mut data) };
            if rc == 0 { Some(data.values[0] & 1) } else { None }
        }
        #[cfg(not(target_os = "linux"))]
        Some(0)
    }

    pub fn close_key(&mut self, key: &PinKey) {
        if let Some(entry) = self.handles.remove(key) {
            #[cfg(target_os = "linux")]
            // SAFETY: `entry.0` was obtained via `GPIO_GET_LINEHANDLE_IOCTL`.
            unsafe {
                libc::close(entry.0);
            }
            #[cfg(not(target_os = "linux"))]
            let _ = entry;
        }
    }

    pub fn close_all(&mut self) {
        let keys: Vec<PinKey> = self.handles.keys().cloned().collect();
        for k in keys {
            self.close_key(&k);
        }
    }
}

impl Drop for GpioClient {
    fn drop(&mut self) {
        self.close_all();
    }
}
