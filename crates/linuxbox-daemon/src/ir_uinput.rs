//! Virtual kernel `/dev/uinput` mouse adapter for `PCBox` mode + pure acceleration math.

use std::mem::size_of;

#[cfg(target_os = "linux")]
use std::fs::{File, OpenOptions};
#[cfg(target_os = "linux")]
use std::io::Write;
#[cfg(target_os = "linux")]
use std::os::unix::io::AsRawFd;

pub(crate) const EV_SYN: u16 = 0x00;
pub(crate) const EV_KEY: u16 = 0x01;
pub(crate) const EV_REL: u16 = 0x02;
#[cfg(target_os = "linux")]
pub(crate) const EV_ABS: u16 = 0x03;
pub(crate) const SYN_REPORT: u16 = 0x00;
pub(crate) const REL_X: u16 = 0x00;
pub(crate) const REL_Y: u16 = 0x01;
pub(crate) const REL_WHEEL: u16 = 0x08;
pub const BTN_LEFT_CODE: u16 = 0x110;
pub const BTN_RIGHT_CODE: u16 = 0x111;

#[cfg(target_os = "linux")]
pub(crate) const UI_DEV_CREATE: u32 = 0x5501;
#[cfg(target_os = "linux")]
pub(crate) const UI_DEV_DESTROY: u32 = 0x5502;
#[cfg(target_os = "linux")]
pub(crate) const UI_SET_EVBIT: u32 = 0x4004_5564;
#[cfg(target_os = "linux")]
pub(crate) const UI_SET_KEYBIT: u32 = 0x4004_5565;
#[cfg(target_os = "linux")]
pub(crate) const UI_SET_RELBIT: u32 = 0x4004_5566;
#[cfg(target_os = "linux")]
pub(crate) const UI_SET_ABSBIT: u32 = 0x4004_5567;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KernelInputEvent {
    pub sec: usize,
    pub usec: usize,
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

const _: () = assert!(
    size_of::<KernelInputEvent>() == if cfg!(target_pointer_width = "32") { 16 } else { 24 }
);

#[repr(C)]
pub(crate) struct UinputId {
    pub(crate) bustype: u16,
    pub(crate) vendor: u16,
    pub(crate) product: u16,
    pub(crate) version: u16,
}

#[repr(C)]
pub(crate) struct UinputUserDev {
    pub(crate) name: [u8; 80],
    pub(crate) id: UinputId,
    pub(crate) ff_effects_max: u32,
    pub(crate) absmax: [i32; 64],
    pub(crate) absmin: [i32; 64],
    pub(crate) absfuzz: [i32; 64],
    pub(crate) absflat: [i32; 64],
}

impl UinputUserDev {
    #[cfg(target_os = "linux")]
    pub(crate) fn new_virtual(label: &[u8], product: u16) -> Self {
        let mut dev = Self {
            name: [0u8; 80],
            id: UinputId { bustype: 0x06, vendor: 0x1209, product, version: 1 },
            ff_effects_max: 0,
            absmax: [0i32; 64],
            absmin: [0i32; 64],
            absfuzz: [0i32; 64],
            absflat: [0i32; 64],
        };
        let n = label.len().min(79);
        dev.name[..n].copy_from_slice(&label[..n]);
        dev
    }
}

#[cfg(target_os = "linux")]
#[allow(clippy::cast_possible_wrap)] // uinput uapi ioctl constants pass bit-preserved to libc::ioctl
pub(crate) const fn ioctl_req(raw: u32) -> libc::Ioctl {
    raw as _
}

#[cfg(target_os = "linux")]
pub(crate) fn create_uinput_device(file: &mut File, dev: &UinputUserDev) -> bool {
    let fd = file.as_raw_fd();
    // SAFETY: `UinputUserDev` has verified 1116-byte uapi layout and valid open fd.
    let dev_bytes = unsafe {
        std::slice::from_raw_parts(std::ptr::from_ref(dev).cast::<u8>(), size_of::<UinputUserDev>())
    };
    if file.write_all(dev_bytes).is_err() {
        return false;
    }
    // SAFETY: Creating registered virtual input device on configured fd.
    unsafe { libc::ioctl(fd, ioctl_req(UI_DEV_CREATE)) >= 0 }
}

#[cfg(target_os = "linux")]
pub(crate) fn configure_uinput_device(
    ev_bits: &[u16],
    rel_bits: &[u16],
    key_bits: &[u16],
    abs_specs: &[(u16, i32, i32)],
    label: &[u8],
    product: u16,
) -> Option<File> {
    let mut file = OpenOptions::new().write(true).open("/dev/uinput").ok()?;
    let fd = file.as_raw_fd();
    // SAFETY: Configuring bitmasks on a valid opened /dev/uinput file descriptor.
    unsafe {
        for &ev in ev_bits {
            if libc::ioctl(fd, ioctl_req(UI_SET_EVBIT), libc::c_int::from(ev)) < 0 {
                return None;
            }
        }
        for &rel in rel_bits {
            if libc::ioctl(fd, ioctl_req(UI_SET_RELBIT), libc::c_int::from(rel)) < 0 {
                return None;
            }
        }
        for &key in key_bits {
            let _ = libc::ioctl(fd, ioctl_req(UI_SET_KEYBIT), libc::c_int::from(key));
        }
        for &(abs, _, _) in abs_specs {
            if libc::ioctl(fd, ioctl_req(UI_SET_ABSBIT), libc::c_int::from(abs)) < 0 {
                return None;
            }
        }
    }
    let mut dev = UinputUserDev::new_virtual(label, product);
    for &(axis, min_v, max_v) in abs_specs {
        let idx = usize::from(axis);
        if idx < dev.absmin.len() {
            dev.absmin[idx] = min_v;
            dev.absmax[idx] = max_v;
        }
    }
    if create_uinput_device(&mut file, &dev) {
        Some(file)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn flush_uinput(file: &mut File) {
    let _ = file.flush();
}

#[cfg(target_os = "linux")]
pub(crate) fn write_uinput_event(file: &mut File, kind: u16, code: u16, value: i32) -> bool {
    let ev = KernelInputEvent { sec: 0, usec: 0, kind, code, value };
    // SAFETY: `KernelInputEvent` matches Linux kernel `input_event` ABI.
    let raw = unsafe {
        std::slice::from_raw_parts(std::ptr::from_ref(&ev).cast::<u8>(), size_of::<KernelInputEvent>())
    };
    file.write_all(raw).is_ok()
}

#[cfg(target_os = "linux")]
pub(crate) fn destroy_uinput_fd(file: &File) {
    // SAFETY: Destroying registered uinput device before closing fd.
    unsafe {
        let _ = libc::ioctl(file.as_raw_fd(), ioctl_req(UI_DEV_DESTROY));
    }
}

#[cfg(not(target_os = "linux"))]
pub struct VirtualMouse;

const _: () = assert!(size_of::<UinputUserDev>() == 1116);

#[cfg(target_os = "linux")]
pub struct VirtualMouse {
    file: File,
    created: bool,
}

impl VirtualMouse {
    #[cfg(target_os = "linux")]
    pub fn open() -> Option<Self> {
        let mut keys = vec![
            BTN_LEFT_CODE, BTN_RIGHT_CODE, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 14, 28,
            103, 104, 105, 106, 108, 109, 128, 163, 164, 165,
        ];
        keys.sort_unstable();
        keys.dedup();
        let file = configure_uinput_device(
            &[EV_SYN, EV_KEY, EV_REL],
            &[REL_X, REL_Y, REL_WHEEL],
            &keys,
            &[],
            b"LinuxBox IR Virtual Mouse",
            0x4C42,
        )?;
        Some(Self { file, created: true })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn open() -> Option<Self> {
        None
    }

    #[cfg(target_os = "linux")]
    fn emit(&mut self, kind: u16, code: u16, value: i32) -> bool {
        write_uinput_event(&mut self.file, kind, code, value)
    }

    #[cfg(target_os = "linux")]
    pub fn move_rel(&mut self, dx: i32, dy: i32) -> bool {
        let ok = (dx == 0 || self.emit(EV_REL, REL_X, dx))
            && (dy == 0 || self.emit(EV_REL, REL_Y, dy))
            && self.emit(EV_SYN, SYN_REPORT, 0);
        let _ = self.file.flush();
        ok
    }

    #[cfg(not(target_os = "linux"))]
    pub fn move_rel(&mut self, _dx: i32, _dy: i32) -> bool {
        let _ = self;
        false
    }

    #[cfg(target_os = "linux")]
    pub fn click(&mut self, button: u16) -> bool {
        let ok = self.emit(EV_KEY, button, 1)
            && self.emit(EV_SYN, SYN_REPORT, 0)
            && self.emit(EV_KEY, button, 0)
            && self.emit(EV_SYN, SYN_REPORT, 0);
        let _ = self.file.flush();
        ok
    }

    pub fn tap_key(&mut self, code: u16) -> bool {
        self.click(code)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn click(&mut self, _button: u16) -> bool {
        let _ = self;
        false
    }

    #[cfg(target_os = "linux")]
    pub fn scroll_rel(&mut self, wheel: i32) -> bool {
        let ok = wheel != 0 && self.emit(EV_REL, REL_WHEEL, wheel) && self.emit(EV_SYN, SYN_REPORT, 0);
        let _ = self.file.flush();
        ok
    }

    #[cfg(not(target_os = "linux"))]
    pub fn scroll_rel(&mut self, _wheel: i32) -> bool {
        let _ = self;
        false
    }
}

#[cfg(target_os = "linux")]
impl Drop for VirtualMouse {
    fn drop(&mut self) {
        if self.created {
            destroy_uinput_fd(&self.file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_event_and_uinput_sizes_match_abi() {
        assert_eq!(size_of::<UinputUserDev>(), 1116);
        assert_eq!(EV_REL, 2);
        assert_eq!(EV_KEY, 1);
        assert_eq!(EV_SYN, 0);
        assert_eq!(SYN_REPORT, 0);
        assert_eq!(REL_X, 0);
        assert_eq!(REL_Y, 1);
    }
}
