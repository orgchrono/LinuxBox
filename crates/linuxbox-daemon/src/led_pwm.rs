//! Lock-free 200 Hz software PWM engine backed by pre-opened `gpiochip` handles.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use crate::led_config_core::{DriveState, DriveTarget, PWM_HZ, PWM_RT_PRIORITY, PinKey};
use crate::led_gpio::GpioClient;
#[cfg(target_os = "linux")]
use crate::led_gpio::write_line_fd;

struct PwmShared {
    targets: BTreeMap<PinKey, DriveTarget>,
    dirty: bool,
    stop: bool,
}

struct PwmControl {
    state: Mutex<PwmShared>,
    cv: Condvar,
    stop: AtomicBool,
    dirty: AtomicBool,
}

pub struct PwmEngine {
    ctrl: Arc<PwmControl>,
    gpio: Arc<Mutex<GpioClient>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl PwmEngine {
    pub fn start(gpio: Arc<Mutex<GpioClient>>) -> Self {
        let ctrl = Arc::new(PwmControl {
            state: Mutex::new(PwmShared {
                targets: BTreeMap::new(),
                dirty: false,
                stop: false,
            }),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            dirty: AtomicBool::new(false),
        });
        let st = Arc::clone(&ctrl);
        let gp = Arc::clone(&gpio);
        let thread = thread::spawn(move || pwm_worker_loop(&st, &gp));
        Self {
            ctrl,
            gpio,
            thread: Some(thread),
        }
    }

    pub fn set_targets(&self, desired: BTreeMap<PinKey, DriveTarget>) {
        if let Ok(mut guard) = self.ctrl.state.lock() {
            if guard.targets == desired && !guard.dirty {
                return;
            }
            guard.targets = desired;
            guard.dirty = true;
            self.ctrl.dirty.store(true, Ordering::Release);
            self.ctrl.cv.notify_all();
        }
    }

    pub fn stop(&mut self) {
        self.ctrl.stop.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.ctrl.state.lock() {
            guard.stop = true;
            self.ctrl.cv.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        if let Ok(mut g) = self.gpio.lock() {
            g.close_all();
        }
    }
}

fn build_pwm_stages(duties: &[u8], period_ns: u64) -> Vec<(u64, Vec<usize>)> {
    let mut stages: Vec<(u64, Vec<usize>)> = Vec::new();
    for (idx, &duty) in duties.iter().enumerate() {
        let off_ns = u64::try_from(u128::from(period_ns) * u128::from(duty) / 100).unwrap_or(period_ns);
        if let Some(last) = stages.last_mut() && last.0 == off_ns {
            last.1.push(idx);
        } else {
            stages.push((off_ns, vec![idx]));
        }
    }
    stages
}

fn drive_active_pins(
    gpio: &Mutex<GpioClient>,
    active: &[(PinKey, u8, i32)],
    indices: Option<&[usize]>,
    high: bool,
) {
    #[cfg(target_os = "linux")]
    {
        let _ = gpio;
        let val = u8::from(high);
        match indices {
            Some(idxs) => {
                for &idx in idxs {
                    let fd = active[idx].2;
                    if fd >= 0 {
                        write_line_fd(fd, val);
                    }
                }
            }
            None => {
                for &(_, _, fd) in active {
                    if fd >= 0 {
                        write_line_fd(fd, val);
                    }
                }
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    if let Ok(mut g) = gpio.lock() {
        let st = if high { DriveState::High } else { DriveState::Low };
        match indices {
            Some(idxs) => {
                for &idx in idxs {
                    let pin = &active[idx].0;
                    let _ = g.set_state(&pin.0, pin.1, st);
                }
            }
            None => {
                for (pin, _, _) in active {
                    let _ = g.set_state(&pin.0, pin.1, st);
                }
            }
        }
    }
}

fn pwm_worker_loop(ctrl: &PwmControl, gpio: &Mutex<GpioClient>) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Positive 125.0 Hz PWM carrier constant
    let period_ns = ((1_000_000_000.0 / PWM_HZ).round() as u64).max(1_000_000);
    let mut cur_targets: BTreeMap<PinKey, DriveTarget> = BTreeMap::new();
    let mut active_pwm: Vec<(PinKey, u8, i32)> = Vec::new();
    let mut stages: Vec<(u64, Vec<usize>)> = Vec::new();
    let _ = crate::led_rt::make_thread_realtime(PWM_RT_PRIORITY);

    loop {
        if ctrl.stop.load(Ordering::Relaxed) {
            return;
        }
        let mut updated = false;
        if (active_pwm.is_empty() || ctrl.dirty.load(Ordering::Acquire))
            && let Ok(mut guard) = ctrl.state.lock()
        {
            while !guard.stop && !guard.dirty && active_pwm.is_empty() {
                guard = match ctrl.cv.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if guard.stop {
                return;
            }
            if guard.dirty {
                cur_targets = guard.targets.clone();
                guard.dirty = false;
                ctrl.dirty.store(false, Ordering::Release);
                updated = true;
            }
        }

        if updated {
            let mut next_pwm: Vec<(PinKey, u8, i32)> = Vec::new();
            if let Ok(mut g) = gpio.lock() {
                for k in g.held_keys() {
                    if !cur_targets.contains_key(&k) {
                        g.close_key(&k);
                    }
                }
                for (key, &(st, duty)) in &cur_targets {
                    if let Some(d) = duty && st == DriveState::High {
                        if !active_pwm.iter().any(|(pk, _, _)| pk == key) {
                            let _ = g.set_state(&key.0, key.1, DriveState::Low);
                        }
                        #[cfg(target_os = "linux")]
                        let fd = g.handle_fd(key).unwrap_or(-1);
                        #[cfg(not(target_os = "linux"))]
                        let fd = -1;
                        next_pwm.push((key.clone(), d, fd));
                    } else {
                        let _ = g.set_state(&key.0, key.1, st);
                    }
                }
            }
            next_pwm.sort_by_key(|a| a.1);
            let duties: Vec<u8> = next_pwm.iter().map(|a| a.1).collect();
            stages = build_pwm_stages(&duties, period_ns);
            active_pwm = next_pwm;
            if active_pwm.is_empty() {
                continue;
            }
        }

        // Measure ON pulse from the exact drive edge and compensate any IRQ overshoot in the OFF window.
        drive_active_pins(gpio, &active_pwm, None, true);
        let pulse_start = crate::led_rt::now_ns();
        let mut aborted = false;
        let mut worst_over = 0u64;
        for (edge_ns, idxs) in &stages {
            let deadline = pulse_start + *edge_ns;
            crate::led_rt::sleep_until_ns(deadline);
            let over = crate::led_rt::now_ns().saturating_sub(deadline);
            if over > worst_over {
                worst_over = over;
            }
            drive_active_pins(gpio, &active_pwm, Some(idxs), false);
            if ctrl.stop.load(Ordering::Relaxed) || ctrl.dirty.load(Ordering::Acquire) {
                aborted = true;
                break;
            }
        }
        if !aborted {
            let extra_off = worst_over.min(period_ns);
            crate::led_rt::sleep_until_ns(pulse_start + period_ns + extra_off);
        }
    }
}
