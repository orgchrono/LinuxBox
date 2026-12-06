//! Imperative kernel `/dev/uinput` virtual Keyboard/Mouse & Gamepad device shell.

#[cfg(target_os = "linux")]
use std::fs::File;

use crate::input_bridge_core::InputCommand;
#[cfg(target_os = "linux")]
use crate::input_bridge_core::KeyAction;
#[cfg(target_os = "linux")]
use crate::input_keycodes_core::{
    GAMEPAD_AXIS_SPECS, GAMEPAD_BUTTON_CODES, KEY_LEFTSHIFT, KEYBOARD_EXTRA_CODES,
    ascii_char_to_keystroke,
};
#[cfg(target_os = "linux")]
use crate::ir_uinput::{
    BTN_LEFT_CODE, EV_ABS, EV_KEY, EV_REL, EV_SYN, REL_WHEEL, REL_X, REL_Y, SYN_REPORT,
    configure_uinput_device, destroy_uinput_fd, flush_uinput, write_uinput_event,
};

#[cfg(target_os = "linux")]
const BTN_GEAR_DOWN: u16 = 0x112;

#[cfg(target_os = "linux")]
struct UinputHandle {
    file: File,
    created: bool,
}

#[cfg(target_os = "linux")]
impl Drop for UinputHandle {
    fn drop(&mut self) {
        if self.created {
            destroy_uinput_fd(&self.file);
        }
    }
}

#[cfg(target_os = "linux")]
pub struct VirtualInputHub {
    mouse_kbd: UinputHandle,
    gamepad: Option<UinputHandle>,
}

#[cfg(not(target_os = "linux"))]
pub struct VirtualInputHub;

#[cfg(target_os = "linux")]
fn open_mouse_kbd() -> Option<UinputHandle> {
    let mut keys: Vec<u16> = (1u16..=127u16).collect();
    keys.extend_from_slice(KEYBOARD_EXTRA_CODES);
    keys.extend(BTN_LEFT_CODE..=BTN_GEAR_DOWN);
    let file = configure_uinput_device(
        &[EV_SYN, EV_KEY, EV_REL],
        &[REL_X, REL_Y, REL_WHEEL],
        &keys,
        &[],
        b"LinuxBox Virtual Mouse & Keyboard",
        0x4C43,
    )?;
    Some(UinputHandle { file, created: true })
}

#[cfg(target_os = "linux")]
fn open_gamepad() -> Option<UinputHandle> {
    let file = configure_uinput_device(
        &[EV_SYN, EV_KEY, EV_ABS],
        &[],
        GAMEPAD_BUTTON_CODES,
        GAMEPAD_AXIS_SPECS,
        b"LinuxBox Virtual Gamepad",
        0x4C44,
    )?;
    Some(UinputHandle { file, created: true })
}

#[cfg(target_os = "linux")]
fn emit_sync_key(file: &mut File, code: u16, action: KeyAction) -> bool {
    let ok = match action {
        KeyAction::Press => write_uinput_event(file, EV_KEY, code, 1) && write_uinput_event(file, EV_SYN, SYN_REPORT, 0),
        KeyAction::Release => write_uinput_event(file, EV_KEY, code, 0) && write_uinput_event(file, EV_SYN, SYN_REPORT, 0),
        KeyAction::Tap => {
            write_uinput_event(file, EV_KEY, code, 1)
                && write_uinput_event(file, EV_SYN, SYN_REPORT, 0)
                && write_uinput_event(file, EV_KEY, code, 0)
                && write_uinput_event(file, EV_SYN, SYN_REPORT, 0)
        }
    };
    flush_uinput(file);
    ok
}

impl VirtualInputHub {
    #[cfg(target_os = "linux")]
    pub fn open() -> Option<Self> {
        let mouse_kbd = open_mouse_kbd()?;
        let gamepad = open_gamepad();
        Some(Self { mouse_kbd, gamepad })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn open() -> Option<Self> {
        None
    }

    #[cfg(target_os = "linux")]
    pub fn dispatch(&mut self, cmd: &InputCommand) -> bool {
        match cmd {
            InputCommand::Ping => true,
            InputCommand::MouseMove { dx, dy } => {
                let f = &mut self.mouse_kbd.file;
                let ok = (*dx == 0 || write_uinput_event(f, EV_REL, REL_X, *dx))
                    && (*dy == 0 || write_uinput_event(f, EV_REL, REL_Y, *dy))
                    && write_uinput_event(f, EV_SYN, SYN_REPORT, 0);
                flush_uinput(f);
                ok
            }
            InputCommand::MouseWheel { delta } => {
                let f = &mut self.mouse_kbd.file;
                let ok = *delta != 0
                    && write_uinput_event(f, EV_REL, REL_WHEEL, *delta)
                    && write_uinput_event(f, EV_SYN, SYN_REPORT, 0);
                flush_uinput(f);
                ok
            }
            InputCommand::MouseButton { code, action } | InputCommand::Key { code, action } => {
                emit_sync_key(&mut self.mouse_kbd.file, *code, *action)
            }
            InputCommand::TypeText(txt) => {
                let f = &mut self.mouse_kbd.file;
                for ch in txt.chars() {
                    if let Some((code, shifted)) = ascii_char_to_keystroke(ch) {
                        if shifted {
                            let _ = write_uinput_event(f, EV_KEY, KEY_LEFTSHIFT, 1);
                            let _ = write_uinput_event(f, EV_SYN, SYN_REPORT, 0);
                        }
                        let _ = emit_sync_key(f, code, KeyAction::Tap);
                        if shifted {
                            let _ = write_uinput_event(f, EV_KEY, KEY_LEFTSHIFT, 0);
                            let _ = write_uinput_event(f, EV_SYN, SYN_REPORT, 0);
                        }
                    }
                }
                flush_uinput(f);
                true
            }
            InputCommand::GamepadButton { code, pressed } => {
                let Some(gp) = self.gamepad.as_mut() else { return false };
                emit_sync_key(&mut gp.file, *code, if *pressed { KeyAction::Press } else { KeyAction::Release })
            }
            InputCommand::GamepadAxis { code, value } => {
                let Some(gp) = self.gamepad.as_mut() else { return false };
                let ok = write_uinput_event(&mut gp.file, EV_ABS, *code, *value)
                    && write_uinput_event(&mut gp.file, EV_SYN, SYN_REPORT, 0);
                flush_uinput(&mut gp.file);
                ok
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn dispatch(&mut self, _cmd: &InputCommand) -> bool {
        let _ = self;
        false
    }
}
