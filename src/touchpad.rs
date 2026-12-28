//! Precision touchpad gestures, read from raw HID reports (usage page 0x0D Digitizers, usage 0x05 TouchPad), so that the add-on
//! hears them wherever the pointer is, not only over a RustyFiles window.
//!
//! * Two, three and four fingers swiped up, down, left or right: reported with the finger count and direction; what each one
//!   does is the user's choice (`settings.gestures`; two-finger swipes are `none` by default so two-finger scrolling is left
//!   alone until someone gives them an action).
//! * Two, three or four fingers tapped: reported as a tap (the action thread pairs quick taps of the same finger count into a
//!   double tap).
//!
//! Everything else on the pad (scrolling, pinches, five fingers) is left alone. A touchpad set to handle these gestures itself
//! in Windows' settings would do both: the Settings card says to set Windows' touchpad gestures to "Nothing". The HID report
//! decoding is adapted from Touch's gesture engine (SumirSeth/touch, MIT; see `THIRD_PARTY_NOTICES.md`).
//!
//! The worker thread only decodes and recognises; the handler it calls (set by the add-on) must return at once. Stopping never joins a
//! worker that is still running: a stop before the worker has even posted its message queue used to leave the window without a
//! `WM_CLOSE` to wake it, and the join waited for ever. Each start gets a generation; a worker that finds itself no longer the
//! current one leaves before it registers anything, and a stop posts the quit message straight to the worker's thread id (which is
//! queued even before the worker enters its message loop).

use std::collections::{HashMap, HashSet};
use std::mem::{size_of, zeroed};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::Devices::HumanInterfaceDevice::{
    HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidP_GetCaps, HidP_GetSpecificValueCaps, HidP_GetUsages, HidP_GetUsageValue,
    HidP_Input, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RIDI_DEVICENAME, RIDI_PREPARSEDDATA, RID_INPUT,
    RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEHID, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetWindowLongPtrW, GIDC_REMOVAL, GWLP_USERDATA,
    HWND_MESSAGE, IsWindow, MSG, PostThreadMessageW, RegisterClassW, SetWindowLongPtrW, TranslateMessage, WM_INPUT, WM_INPUT_DEVICE_CHANGE,
    WNDCLASSW,
};
use windows::core::w;

/// How much further the chosen axis must have travelled than the other one for a swipe to count.
const AXIS_DOMINANCE: f64 = 1.5;
/// A tap: fingers on the pad and off again without travelling further than [`TAP_TRAVEL_MM`] in all.
const TAP_TRAVEL_MM: f64 = 5.0;

const HID_USAGE_PAGE_DIGITIZERS: u16 = 0x0d;
const HID_USAGE_TOUCH_PAD: u16 = 5;

/// A message of our own (WM_APP is the first one Windows leaves to applications), posted to the worker's queue to end it.
const WM_APP_QUIT: u32 = 0x8000 + 1;

/// A direction a swipe travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// The distances and times the recognisers use; changed live from the launcher (`settings::Tuning`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    /// Finger travel (mm) along the locked axis before a two- or four-finger swipe fires its first step.
    pub four_start_mm: f64,
    /// Finger travel (mm) between the steps that follow while the fingers stay down.
    pub step_mm: f64,
    /// Finger travel (mm) before a three-finger swipe fires its first step.
    pub three_start_mm: f64,
    /// Longest touch (ms) that still counts as a tap.
    pub tap_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config { four_start_mm: 5.0, step_mm: 1.5, three_start_mm: 12.0, tap_ms: 320 }
    }
}

static CONFIG: OnceLock<std::sync::RwLock<Config>> = OnceLock::new();

fn config_lock() -> &'static std::sync::RwLock<Config> {
    CONFIG.get_or_init(|| std::sync::RwLock::new(Config::default()))
}

/// Sets the distances and times the worker's recogniser uses from its next frame on.
pub fn set_config(config: Config) {
    *config_lock().write().unwrap_or_else(|poison| poison.into_inner()) = Config {
        four_start_mm: config.four_start_mm.clamp(1.0, 40.0),
        step_mm: config.step_mm.clamp(0.3, 20.0),
        three_start_mm: config.three_start_mm.clamp(1.0, 60.0),
        tap_ms: config.tap_ms.clamp(60, 1500),
    };
}

fn config() -> Config {
    *config_lock().read().unwrap_or_else(|poison| poison.into_inner())
}

/// What the touchpad's recogniser reports; the action thread decides what each one does (`settings.gestures`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GestureEvent {
    /// Two, three or four fingers tapped the pad.
    Tap { fingers: u8 },
    /// A two-, three- or four-finger swipe: the first step locks the direction, the ones that follow repeat along the same
    /// axis (`first` is true only for the first event of a swipe).
    Swipe { fingers: u8, dir: Dir, first: bool },
}

/// The axis fingers are travelling along, locked when the first step fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Horizontal,
    Vertical,
}

/// Fingers touching the pad right now, while they could still turn out to be a tap.
struct Touch {
    start_ms: u64,
    /// The most fingers seen at once (five or more: never a tap).
    peak: usize,
    last_count: usize,
    last_center: (f64, f64),
    /// How far the fingers' centre has travelled in all, between frames with the same number of fingers.
    travel: f64,
    invalid: bool,
}

/// Turns touchpad frames (the fingers' centres, in mm, y growing downwards as the HID reports have it) into gestures. Pure:
/// only where the fingers are, when, and the distances/times in [`Config`]. A new swipe starts whenever the number of fingers
/// changes, the button is pressed or the fingers leave the pad; a tap is fingers on and off again quickly, without travelling or
/// pressing the button.
#[derive(Default)]
struct SwipeRecognizer {
    /// How many fingers the swipe in progress has (0: none yet).
    fingers: usize,
    /// Where the fingers' centre was when the swipe started, or at its last step.
    anchor: Option<(f64, f64)>,
    /// The axis the swipe has locked (none: still deciding, or diagonally ignored so far).
    axis: Option<Axis>,
    /// The fingers on the pad now, for tap recognition.
    touch: Option<Touch>,
}

impl SwipeRecognizer {
    fn cancel_tap(&mut self) {
        if let Some(t) = self.touch.as_mut() {
            t.invalid = true;
        }
    }

    /// A frame of the touchpad: the centre of the touching fingers in mm, whether the pad's button is down, the time in ms
    /// since the worker started and the config in force. Pure.
    fn on_frame(&mut self, frame: &Frame, now_ms: u64, cfg: &Config) -> Option<GestureEvent> {
        let fingers = frame.touching.len();
        let center = if fingers > 0 {
            (frame.touching.iter().map(|c| c.x).sum::<f64>() / fingers as f64, frame.touching.iter().map(|c| c.y).sum::<f64>() / fingers as f64)
        } else {
            (0.0, 0.0)
        };

        // 1. Taps: fingers on the pad and off again, quickly and without travelling or pressing the button. A finger landing or
        //    lifting a moment after the others (2 -> 3, then 4 -> 3 -> 2 -> 1 on the way up) neither breaks the tap nor counts as
        //    travel; a frame with the same count moved too far does.
        let mut tap = None;
        if fingers == 0 {
            if let Some(t) = self.touch.take() {
                let quick = now_ms.saturating_sub(t.start_ms) <= cfg.tap_ms;
                if !t.invalid && quick && t.travel <= TAP_TRAVEL_MM && !frame.button && (2..=4).contains(&t.peak) {
                    tap = Some(GestureEvent::Tap { fingers: t.peak as u8 });
                }
            }
        } else if frame.button {
            // (the pad's own button clicked: not a tap, and a click ends the swipe as before)
            self.cancel_tap();
        } else {
            match self.touch.as_mut() {
                None => {
                    self.touch = Some(Touch { start_ms: now_ms, peak: fingers.min(5), last_count: fingers, last_center: center, travel: 0.0, invalid: fingers > 4 });
                }
                Some(t) => {
                    if t.last_count == fingers {
                        let (dx, dy) = (center.0 - t.last_center.0, center.1 - t.last_center.1);
                        t.travel += (dx * dx + dy * dy).sqrt();
                    }
                    t.last_count = fingers;
                    t.last_center = center;
                    if fingers > t.peak {
                        t.peak = fingers.min(5);
                    }
                    if fingers > 4 || t.travel > TAP_TRAVEL_MM || now_ms.saturating_sub(t.start_ms) > cfg.tap_ms {
                        t.invalid = true;
                    }
                }
            }
        }

        // 2. Swipes: anything that is not exactly two, three or four fingers (or the pad's button) ends a swipe in progress.
        if fingers == 0 || frame.button || !matches!(fingers, 2 | 3 | 4) {
            self.fingers = 0;
            self.anchor = None;
            self.axis = None;
            return tap;
        }
        // (a finger landing or lifting starts a new swipe from where the hand is now)
        if self.fingers != fingers {
            self.fingers = fingers;
            self.anchor = Some(center);
            self.axis = None;
            return tap;
        }
        let Some((x, y)) = self.anchor else {
            self.anchor = Some(center);
            return tap;
        };
        let (dx, dy) = (center.0 - x, center.1 - y);

        // The first step locks the axis the hand travels along; every step afterwards follows that one axis from then on.
        // (three fingers have their own start distance; two and four fingers share the fine one)
        if self.axis.is_none() {
            let start = if fingers == 3 { cfg.three_start_mm } else { cfg.four_start_mm };
            let (ax, ay) = (dx.abs(), dy.abs());
            let horizontal = ax >= start && ax >= AXIS_DOMINANCE * ay;
            let vertical = ay >= start && ay >= AXIS_DOMINANCE * ax;
            if !horizontal && !vertical {
                // (a diagonal is nobody's gesture: wait until the hand picks a side)
                return tap;
            }
            let (axis, dir) = if horizontal {
                (Axis::Horizontal, if dx > 0.0 { Dir::Right } else { Dir::Left })
            } else {
                // (y grows downwards in the HID report: up is negative)
                (Axis::Vertical, if dy < 0.0 { Dir::Up } else { Dir::Down })
            };
            self.axis = Some(axis);
            self.anchor = Some(center);
            self.cancel_tap();
            return Some(GestureEvent::Swipe { fingers: fingers as u8, dir, first: true });
        }
        let axis = self.axis.unwrap_or(Axis::Horizontal);
        let along = match axis {
            Axis::Horizontal => dx,
            Axis::Vertical => dy,
        };
        if along.abs() < cfg.step_mm {
            return tap;
        }
        // (the anchor moves along even when the hand turns back, so a reversal steps the other way)
        self.anchor = Some(center);
        self.cancel_tap();
        let dir = match axis {
            Axis::Horizontal if along > 0.0 => Dir::Right,
            Axis::Horizontal => Dir::Left,
            Axis::Vertical if along < 0.0 => Dir::Up,
            Axis::Vertical => Dir::Down,
        };
        Some(GestureEvent::Swipe { fingers: fingers as u8, dir, first: false })
    }
}

/// One touching finger.
#[derive(Clone)]
struct Contact {
    id: u32,
    x: f64,
    y: f64,
}

/// One decoded touchpad report: the fingers touching it, in mm, and the button.
struct Frame {
    touching: Vec<Contact>,
    button: bool,
}

/// What the window procedure works on: the HID devices seen so far and the raw report buffer they are decoded into.
struct State {
    devices: HashMap<usize, Device>,
    failed_devices: HashSet<usize>,
    current_device: Option<usize>,
    recognizer: SwipeRecognizer,
    raw_buffer: Vec<u64>,
    /// When this worker started, for the time taps are measured against.
    started: std::time::Instant,
}

impl State {
    /// A raw input message: decodes the touchpad reports in it and passes what they say to the recognizer. Any other HID device
    /// (a mouse, a drawing tablet, a keyboard) is not touched past the first check.
    unsafe fn raw(&mut self, handle: HRAWINPUT) {
        let header_size = size_of::<RAWINPUTHEADER>() as u32;
        let mut size = 0u32;
        if unsafe { GetRawInputData(handle, RID_INPUT, None, &mut size, header_size) } == u32::MAX {
            return;
        }
        // (the header, then RAWHID's dwSizeHid and dwCount, then at least one report)
        if size < header_size + 12 || size > 1024 * 1024 {
            return;
        }
        self.raw_buffer.resize((size as usize).div_ceil(8), 0);
        if unsafe { GetRawInputData(handle, RID_INPUT, Some(self.raw_buffer.as_mut_ptr().cast()), &mut size, header_size) } == u32::MAX {
            return;
        }
        let header = unsafe { *(self.raw_buffer.as_ptr() as *const RAWINPUTHEADER) };
        if header.dwType != RIM_TYPEHID.0 {
            return;
        }
        let key = header.hDevice.0 as usize;
        if !self.devices.contains_key(&key) && !self.failed_devices.contains(&key) {
            match unsafe { Device::load(header.hDevice) } {
                Ok(device) => {
                    self.devices.insert(key, device);
                }
                Err(error) => {
                    crate::note!("hid: a HID device could not be read: {error}");
                    self.failed_devices.insert(key);
                    return;
                }
            }
        }
        // (the synthetic "HID RID" devices Windows makes for pen and touch injection are not a touchpad under the fingers)
        if self.devices.get(&key).is_some_and(|device| device.synthetic) {
            return;
        }
        if self.current_device != Some(key) {
            self.recognizer = SwipeRecognizer::default();
            self.current_device = Some(key);
        }

        let bytes = unsafe { std::slice::from_raw_parts(self.raw_buffer.as_ptr().cast::<u8>(), size as usize) };
        let payload_offset = header_size as usize + 8;
        let Some(hid) = bytes.get(header_size as usize..payload_offset) else { return };
        let report_size = u32::from_ne_bytes([hid[0], hid[1], hid[2], hid[3]]) as usize;
        let count = u32::from_ne_bytes([hid[4], hid[5], hid[6], hid[7]]) as usize;
        let payload_len = bytes.len().saturating_sub(payload_offset);
        if report_size == 0 || count == 0 || count > payload_len / report_size {
            return;
        }
        let now_ms = self.started.elapsed().as_millis() as u64;
        let cfg = config();
        for i in 0..count {
            let offset = payload_offset + i * report_size;
            let Some(chunk) = bytes.get(offset..offset + report_size) else { continue };
            // (HidP_GetUsages takes the report mutably; a copy keeps the raw buffer untouched and unaliased)
            let mut report = chunk.to_vec();
            let Some(device) = self.devices.get_mut(&key) else { return };
            if let Some(frame) = unsafe { device.report(&mut report) } {
                if let Some(event) = self.recognizer.on_frame(&frame, now_ms, &cfg) {
                    emit(event);
                }
            }
        }
    }
}

/// Hands an event to the handler the add-on set (none while nothing listens).
fn emit(event: GestureEvent) {
    if let Some(lock) = HANDLER.get() {
        let guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(callback) = guard.as_ref() {
            callback(event);
        }
    }
}

/// Receives the gestures (called on the worker thread: it must only hand the event on, never wait).
type Handler = Box<dyn Fn(GestureEvent) + Send + Sync>;
static HANDLER: OnceLock<Mutex<Option<Handler>>> = OnceLock::new();

/// Whether gestures are wanted now. Read under the lifecycle lock when a worker starts or stops, and by nothing else.
static ENABLED: AtomicBool = AtomicBool::new(false);
/// Bumped on every start and every stop, so an older worker cannot mistake a newer start for its own.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The worker that is listening now.
struct Sink {
    /// The worker thread's id, for `PostThreadMessageW`: queued whether or not the thread has reached its message loop yet.
    tid: u32,
    generation: u64,
}

#[derive(Default)]
struct Lifecycle {
    sink: Option<Sink>,
    /// Every worker started so far; finished ones are reaped (joined) the next time anything changes. A running one is never joined:
    /// a worker that is leaving ends by itself, and joining one from the thread that asked it to stop could wait for a message loop
    /// that has not started yet.
    workers: Vec<(u64, std::thread::JoinHandle<()>)>,
}

fn lifecycle() -> &'static Mutex<Lifecycle> {
    static LIFECYCLE: OnceLock<Mutex<Lifecycle>> = OnceLock::new();
    LIFECYCLE.get_or_init(|| Mutex::new(Lifecycle::default()))
}

fn lock_lifecycle() -> std::sync::MutexGuard<'static, Lifecycle> {
    lifecycle().lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Joins the workers that have already finished (never waits for one that has not).
fn reap(lifecycle: &mut Lifecycle) {
    let mut i = 0;
    while i < lifecycle.workers.len() {
        if lifecycle.workers[i].1.is_finished() {
            let (_, worker) = lifecycle.workers.swap_remove(i);
            let _ = worker.join();
        } else {
            i += 1;
        }
    }
}

/// Whether the worker of this generation is still the one wanted.
fn still_wanted(generation: u64) -> bool {
    ENABLED.load(Ordering::Acquire) && GENERATION.load(Ordering::Acquire) == generation
}

/// A worker that could not come up: listening is off again (unless a newer worker has already taken over), so the next start
/// tries afresh rather than finding it already "on" with nothing running.
fn give_up(generation: u64) {
    let lifecycle = lock_lifecycle();
    if lifecycle.sink.is_none() && GENERATION.load(Ordering::Acquire) == generation {
        ENABLED.store(false, Ordering::Release);
    }
}

/// Registers the callback for gestures. It runs on the touchpad's worker thread, so it must hand the event to another thread at once
/// (the add-on sends it down a channel to its own thread) and never wait there.
pub fn set_handler(handler: Option<Box<dyn Fn(GestureEvent) + Send + Sync>>) {
    let slot = HANDLER.get_or_init(|| Mutex::new(None));
    *slot.lock().unwrap_or_else(|poison| poison.into_inner()) = handler;
}

/// Starts or stops listening for touchpad gestures. Returns at once: a worker that was asked to stop ends on its own thread, and a
/// start right after a stop is served by a new worker while the old one finishes leaving.
pub fn set_enabled(enabled: bool) {
    if ENABLED.swap(enabled, Ordering::AcqRel) == enabled {
        return;
    }
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let mut lifecycle = lock_lifecycle();
    reap(&mut lifecycle);
    if !enabled {
        // (the sink stays in place: the worker clears it, and unregisters raw input only if no newer worker has replaced it)
        let Some(sink) = lifecycle.sink.as_ref() else {
            crate::note!("touchpad: raw input worker stopped");
            return;
        };
        let posted = unsafe { PostThreadMessageW(sink.tid, WM_APP_QUIT, WPARAM(0), LPARAM(0)) };
        if let Err(error) = posted {
            crate::note!("touchpad: the worker could not be told to stop: {error}");
        }
        crate::note!("touchpad: raw input worker stopping");
        return;
    }
    match std::thread::Builder::new().name("rustytouchpad-hid".into()).spawn(move || input_thread(generation)) {
        Ok(worker) => {
            lifecycle.workers.push((generation, worker));
            crate::note!("touchpad: raw input worker starting");
        }
        Err(error) => {
            ENABLED.store(false, Ordering::Release);
            crate::note!("touchpad: the worker thread did not start: {error}");
        }
    }
}

/// The worker: a message-only window that receives raw touchpad input and decodes it for the add-on.
fn input_thread(generation: u64) {
    if !still_wanted(generation) {
        return;
    }
    let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let class = w!("RustyTouchpad.RawInput");
    let window_class = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
    unsafe {
        RegisterClassW(&window_class);
    }
    let hwnd = match unsafe {
        CreateWindowExW(Default::default(), class, w!(""), Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(instance.into()), None)
    } {
        Ok(hwnd) => hwnd,
        Err(error) => {
            crate::note!("touchpad: the input window could not be created: {error}");
            give_up(generation);
            return;
        }
    };
    let mut state = Box::new(State {
        devices: HashMap::new(),
        failed_devices: HashSet::new(),
        current_device: None,
        recognizer: SwipeRecognizer::default(),
        raw_buffer: Vec::new(),
        started: std::time::Instant::now(),
    });
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut State) as isize);
    }

    // Registering and publishing the sink happen under the lifecycle lock, so a stop either sees the sink here and posts the quit
    // message to this thread, or runs first and is seen by the check below.
    let device = RAWINPUTDEVICE {
        usUsagePage: HID_USAGE_PAGE_DIGITIZERS,
        usUsage: HID_USAGE_TOUCH_PAD,
        dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
        hwndTarget: hwnd,
    };
    {
        let mut lifecycle = lock_lifecycle();
        if !still_wanted(generation) {
            drop(lifecycle);
            cleanup_window(hwnd);
            return;
        }
        if let Err(error) = unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) } {
            drop(lifecycle);
            crate::note!("touchpad: Windows refused the raw input registration: {error}");
            give_up(generation);
            cleanup_window(hwnd);
            return;
        }
        lifecycle.sink = Some(Sink { tid: unsafe { GetCurrentThreadId() }, generation });
        crate::note!("touchpad: raw input registered (generation {generation})");
    }

    let mut message = MSG::default();
    loop {
        // (0: WM_QUIT; -1: an error, which leaves the loop as well rather than spinning)
        let got = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if got.0 <= 0 {
            break;
        }
        if message.hwnd.0.is_null() && message.message == WM_APP_QUIT {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    // Unregister only while this worker is still the one the sink names: registering raw input is per process, so a worker that
    // was replaced by a newer one must not remove the newer one's registration.
    let was_current = {
        let mut lifecycle = lock_lifecycle();
        let current = lifecycle.sink.as_ref().is_some_and(|sink| sink.generation == generation);
        if current {
            lifecycle.sink = None;
            let remove = RAWINPUTDEVICE {
                usUsagePage: HID_USAGE_PAGE_DIGITIZERS,
                usUsage: HID_USAGE_TOUCH_PAD,
                dwFlags: RIDEV_REMOVE,
                hwndTarget: HWND::default(),
            };
            unsafe {
                let _ = RegisterRawInputDevices(&[remove], size_of::<RAWINPUTDEVICE>() as u32);
            }
        }
        current
    };
    if was_current {
        crate::note!("touchpad: raw input worker stopped");
    }
    cleanup_window(hwnd);
}

/// Takes the state off a window that is going away and destroys it.
fn cleanup_window(hwnd: HWND) {
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let state = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State };
    match message {
        WM_INPUT if !state.is_null() => {
            unsafe { (*state).raw(HRAWINPUT(lparam.0 as *mut _)) };
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_INPUT_DEVICE_CHANGE if !state.is_null() && wparam.0 as u32 == GIDC_REMOVAL => {
            let device = lparam.0 as usize;
            unsafe {
                (*state).devices.remove(&device);
                (*state).failed_devices.remove(&device);
                if (*state).current_device == Some(device) {
                    (*state).recognizer = SwipeRecognizer::default();
                    (*state).current_device = None;
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

// ---------------------------------------------------------------- HID decoding

/// One HID collection of the touchpad, from its pre-parsed report descriptor to the contacts of its last report.
struct Device {
    preparsed: Vec<u64>,
    /// A synthetic injection device (see `load`): its reports are ignored.
    synthetic: bool,
    scale_x: f64,
    scale_y: f64,
    min_x: f64,
    min_y: f64,
    /// Each finger collection: its link collection and the report id its values come in.
    fingers: Vec<(u16, u8)>,
    pending: Vec<Contact>,
    expected: usize,
    button: bool,
}

impl Device {
    /// Reads a HID device's descriptor. Fails for anything that is not a touchpad (a mouse, a pen, a keyboard), which is how the
    /// caller learns to leave it alone.
    unsafe fn load(handle: HANDLE) -> std::io::Result<Self> {
        let mut name = vec![0u16; 1024];
        let mut name_size = name.len() as u32;
        if unsafe { GetRawInputDeviceInfoW(Some(handle), RIDI_DEVICENAME, Some(name.as_mut_ptr().cast()), &mut name_size) } == u32::MAX {
            return Err(std::io::Error::last_os_error());
        }
        let synthetic = String::from_utf16_lossy(&name[..(name_size as usize).min(name.len())])
            .to_ascii_lowercase()
            .starts_with(r"\\?\microsoft hid rid");
        let mut device = Self {
            preparsed: Vec::new(),
            synthetic,
            scale_x: 1.0,
            scale_y: 1.0,
            min_x: 0.0,
            min_y: 0.0,
            fingers: Vec::new(),
            pending: Vec::new(),
            expected: 0,
            button: false,
        };
        if synthetic {
            return Ok(device);
        }

        let mut size = 0u32;
        if unsafe { GetRawInputDeviceInfoW(Some(handle), RIDI_PREPARSEDDATA, None, &mut size) } == u32::MAX {
            return Err(std::io::Error::last_os_error());
        }
        if size == 0 {
            return Err(std::io::Error::other("no HID descriptor"));
        }
        device.preparsed = vec![0u64; (size as usize).div_ceil(8)];
        if unsafe { GetRawInputDeviceInfoW(Some(handle), RIDI_PREPARSEDDATA, Some(device.preparsed.as_mut_ptr().cast()), &mut size) } == u32::MAX {
            return Err(std::io::Error::last_os_error());
        }

        let x_caps = unsafe { device.value_caps(0x30)? };
        // (finger collections are the ones a touchpad's contacts live in; a pad that names none falls back to its X axes)
        let is_finger = |cap: &&HIDP_VALUE_CAPS| cap.LinkUsagePage == 0x0d && cap.LinkUsage == 0x22;
        let mut fingers: Vec<&HIDP_VALUE_CAPS> = x_caps.iter().filter(is_finger).collect();
        if fingers.is_empty() {
            fingers = x_caps.iter().collect();
        }
        fingers.sort_by_key(|cap| cap.LinkCollection);
        fingers.dedup_by_key(|cap| cap.LinkCollection);
        let first = fingers.first().copied().ok_or_else(|| std::io::Error::other("no touchpad X axis"))?;
        device.fingers = fingers.iter().map(|cap| (cap.LinkCollection, cap.ReportID)).collect();
        let y_caps = unsafe { device.value_caps(0x31)? };
        let y = y_caps
            .iter()
            .find(|cap| cap.LinkCollection == first.LinkCollection)
            .or_else(|| y_caps.first())
            .ok_or_else(|| std::io::Error::other("no touchpad Y axis"))?;
        let (_, scale_x, min_x) = Self::axis(first)?;
        let (_, scale_y, min_y) = Self::axis(y)?;
        device.scale_x = scale_x;
        device.min_x = min_x;
        device.scale_y = scale_y;
        device.min_y = min_y;
        Ok(device)
    }

    fn preparsed(&self) -> PHIDP_PREPARSED_DATA {
        PHIDP_PREPARSED_DATA(self.preparsed.as_ptr() as isize)
    }

    /// The descriptor's capabilities for one usage: every X (0x30) or Y (0x31) axis.
    unsafe fn value_caps(&self, usage: u16) -> std::io::Result<Vec<HIDP_VALUE_CAPS>> {
        let mut caps: HIDP_CAPS = unsafe { zeroed() };
        if unsafe { HidP_GetCaps(self.preparsed(), &mut caps) } != HIDP_STATUS_SUCCESS {
            return Err(std::io::Error::other("invalid HID descriptor"));
        }
        let mut count = caps.NumberInputValueCaps.max(1);
        let mut values: Vec<HIDP_VALUE_CAPS> = (0..count).map(|_| unsafe { zeroed() }).collect();
        if unsafe {
            HidP_GetSpecificValueCaps(HidP_Input, Some(1), Some(0), Some(usage), values.as_mut_ptr(), &mut count, self.preparsed())
        } != HIDP_STATUS_SUCCESS
            || count == 0
        {
            return Err(std::io::Error::other("no such HID axis"));
        }
        values.truncate(count as usize);
        Ok(values)
    }

    /// An axis's range in millimetres: (size in mm, mm per logical unit, logical minimum).
    fn axis(cap: &HIDP_VALUE_CAPS) -> std::io::Result<(f64, f64, f64)> {
        let logical = (cap.LogicalMax - cap.LogicalMin) as f64;
        let physical = (cap.PhysicalMax - cap.PhysicalMin) as f64;
        if logical <= 0.0 {
            return Err(std::io::Error::other("invalid HID logical extent"));
        }
        let mut exponent = (cap.UnitsExp & 15) as i32;
        if exponent > 7 {
            exponent -= 16;
        }
        let mm = if physical > 0.0 {
            // (unit 3 is inches; everything else the pad reports is centimetres)
            physical * 10f64.powi(exponent) * if cap.Units & 15 == 3 { 25.4 } else { 10.0 }
        } else {
            // (no physical range in the descriptor: a typical 100 mm pad)
            100.0
        };
        Ok((mm, mm / logical, cap.LogicalMin as f64))
    }

    unsafe fn value(&self, page: u16, link: u16, usage: u16, report: &[u8]) -> Option<u32> {
        let mut value = 0u32;
        if unsafe { HidP_GetUsageValue(HidP_Input, page, Some(link), usage, &mut value, self.preparsed(), report) } != HIDP_STATUS_SUCCESS {
            return None;
        }
        Some(value)
    }

    unsafe fn usages(&self, page: u16, link: u16, report: &mut [u8]) -> ([u16; 32], usize) {
        let mut usages = [0u16; 32];
        let mut count = usages.len() as u32;
        if unsafe {
            HidP_GetUsages(HidP_Input, page, Some(link), usages.as_mut_ptr(), &mut count, self.preparsed(), report)
        } != HIDP_STATUS_SUCCESS
        {
            return (usages, 0);
        }
        (usages, (count as usize).min(usages.len()))
    }

    fn abort_frame(&mut self) {
        self.pending.clear();
        self.expected = 0;
        self.button = false;
    }

    /// Decodes one report into the touching fingers and the button. `None` while a multi-report frame is incomplete.
    unsafe fn report(&mut self, report: &mut [u8]) -> Option<Frame> {
        // (contact count, Digitizers page; a hybrid pad sends the contacts over several reports, each with its own count)
        let count = unsafe { self.value(13, 0, 0x54, report) }? as usize;
        if count > 0 {
            if count > 32 {
                self.abort_frame();
                return None;
            }
            self.pending.clear();
            self.expected = count;
            self.button = false;
        } else if self.expected == 0 {
            return Some(Frame { touching: Vec::new(), button: false });
        }
        // (Button page: the pad's own button)
        self.button |= unsafe { self.usages(9, 0, report) }.1 != 0;
        let report_id = report.first().copied().unwrap_or(0);
        for &(link, finger_report) in &self.fingers {
            if self.pending.len() >= self.expected {
                break;
            }
            if finger_report != report_id {
                continue;
            }
            let (usages, count) = unsafe { self.usages(13, link, report) };
            // (Tip Switch: the finger is on the pad)
            let touching = usages[..count].contains(&0x42);
            let (Some(id), Some(x), Some(y)) = (
                if touching { unsafe { self.value(13, link, 0x51, report) } } else { Some(u32::MAX) },
                unsafe { self.value(1, link, 0x30, report) },
                unsafe { self.value(1, link, 0x31, report) },
            ) else {
                // (a partial report must not leave half a frame for the next one to finish)
                self.abort_frame();
                return None;
            };
            self.pending.push(Contact {
                id,
                x: (x as f64 - self.min_x) * self.scale_x,
                y: (y as f64 - self.min_y) * self.scale_y,
            });
        }
        if self.pending.len() < self.expected {
            return None;
        }
        self.expected = 0;
        self.pending.retain(|contact| contact.id != u32::MAX);
        Some(Frame { touching: std::mem::take(&mut self.pending), button: self.button })
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, Contact, Dir, Frame, GestureEvent, SwipeRecognizer};

    /// A frame with `count` fingers touching at the common centre (x, y) in mm.
    fn frame(count: usize, x: f64, y: f64) -> Frame {
        Frame { touching: (0..count).map(|id| Contact { id: id as u32, x, y }).collect(), button: false }
    }
    fn c() -> Config {
        Config::default()
    }
    fn swipe(fingers: u8, dir: Dir, first: bool) -> GestureEvent {
        GestureEvent::Swipe { fingers, dir, first }
    }
    fn tap(fingers: u8) -> GestureEvent {
        GestureEvent::Tap { fingers }
    }

    #[test]
    fn three_finger_swipes_go_in_every_direction_with_a_first_step_and_steps_after() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        // down
        assert_eq!(r.on_frame(&frame(3, 10.0, 10.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 10.0, 18.0), 10, &cfg), None, "8 mm is no three-finger swipe");
        assert_eq!(r.on_frame(&frame(3, 10.0, 22.0), 20, &cfg), Some(swipe(3, Dir::Down, true)));
        assert_eq!(r.on_frame(&frame(3, 10.0, 23.0), 30, &cfg), None, "1 mm more is no step");
        assert_eq!(r.on_frame(&frame(3, 10.0, 23.5), 40, &cfg), Some(swipe(3, Dir::Down, false)), "1.5 mm after the first step");
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 50, &cfg), None, "lifting after a swipe is no tap");
        // up
        assert_eq!(r.on_frame(&frame(3, 10.0, 40.0), 100, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 10.0, 28.0), 110, &cfg), Some(swipe(3, Dir::Up, true)));
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 120, &cfg), None);
        // right
        assert_eq!(r.on_frame(&frame(3, 10.0, 10.0), 200, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 22.0, 10.0), 210, &cfg), Some(swipe(3, Dir::Right, true)));
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 220, &cfg), None);
        // left
        assert_eq!(r.on_frame(&frame(3, 30.0, 10.0), 300, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 18.0, 10.0), 310, &cfg), Some(swipe(3, Dir::Left, true)));
    }

    #[test]
    fn three_fingers_diagonally_do_nothing_and_a_clean_swipe_afterwards_still_works() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        assert_eq!(r.on_frame(&frame(3, 10.0, 10.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 22.0, 22.0), 10, &cfg), None, "a diagonal is nobody's swipe");
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 20, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 10.0, 10.0), 100, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 10.0, 26.0), 110, &cfg), Some(swipe(3, Dir::Down, true)));
    }

    #[test]
    fn four_fingers_up_is_up_and_down_is_down_sooner_and_in_fine_steps() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        let f = |r: &mut SwipeRecognizer, y: f64, t: u64| r.on_frame(&frame(4, 10.0, y), t, &cfg);
        assert_eq!(f(&mut r, 50.0, 0), None);
        assert_eq!(f(&mut r, 46.0, 10), None, "4 mm is not yet a step");
        assert_eq!(f(&mut r, 45.0, 20), Some(swipe(4, Dir::Up, true)), "5 mm up fires the first step");
        assert_eq!(f(&mut r, 44.0, 30), None, "1 mm more is not the next step");
        assert_eq!(f(&mut r, 43.5, 40), Some(swipe(4, Dir::Up, false)), "1.5 mm after the first step fires the next");
        assert_eq!(f(&mut r, 45.0, 50), Some(swipe(4, Dir::Down, false)), "turning back steps the other way");
        assert_eq!(f(&mut r, 46.5, 60), Some(swipe(4, Dir::Down, false)));
        assert_eq!(f(&mut r, 47.5, 70), None, "1 mm is not the next step");
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 80, &cfg), None, "lifting ends the gesture");
        assert_eq!(f(&mut r, 10.0, 90), None);
        assert_eq!(f(&mut r, 15.0, 100), Some(swipe(4, Dir::Down, true)), "a fresh gesture fires from its own start");
    }

    #[test]
    fn four_fingers_right_is_right_and_left_is_left_in_fine_steps() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        let f = |r: &mut SwipeRecognizer, x: f64, t: u64| r.on_frame(&frame(4, x, 10.0), t, &cfg);
        assert_eq!(f(&mut r, 20.0, 0), None);
        assert_eq!(f(&mut r, 24.0, 10), None, "4 mm is not yet a step");
        assert_eq!(f(&mut r, 25.0, 20), Some(swipe(4, Dir::Right, true)), "5 mm right fires the first step");
        assert_eq!(f(&mut r, 26.0, 30), None, "1 mm more is not the next step");
        assert_eq!(f(&mut r, 26.5, 40), Some(swipe(4, Dir::Right, false)), "1.5 mm after the first step fires the next");
        assert_eq!(f(&mut r, 25.0, 50), Some(swipe(4, Dir::Left, false)), "back to the left, the other way");
        assert_eq!(f(&mut r, 23.5, 60), Some(swipe(4, Dir::Left, false)));
        assert_eq!(f(&mut r, 22.5, 70), None, "1 mm is not the next step");
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 80, &cfg), None, "lifting ends the gesture");
        assert_eq!(f(&mut r, 60.0, 90), None);
        assert_eq!(f(&mut r, 55.0, 100), Some(swipe(4, Dir::Left, true)), "a fresh gesture fires from its own start");
    }

    #[test]
    fn the_first_four_finger_step_locks_the_axis_and_a_drift_does_not_change_it() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        assert_eq!(r.on_frame(&frame(4, 10.0, 10.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 18.0, 17.0), 10, &cfg), None, "a diagonal is ignored");
        assert_eq!(r.on_frame(&frame(4, 16.0, 22.0), 20, &cfg), Some(swipe(4, Dir::Down, true)), "12 mm down, mostly vertical, locks the vertical axis");
        // (sideways drift on the locked vertical axis does not fire horizontal steps, however far it goes)
        assert_eq!(r.on_frame(&frame(4, 36.0, 22.0), 30, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 36.0, 23.5), 40, &cfg), Some(swipe(4, Dir::Down, false)));
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 50, &cfg), None);
        // (and the other way round: 6 mm sideways and a little down already locks the horizontal axis)
        assert_eq!(r.on_frame(&frame(4, 10.0, 10.0), 100, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 16.0, 12.0), 110, &cfg), Some(swipe(4, Dir::Right, true)));
        assert_eq!(r.on_frame(&frame(4, 16.0, 32.0), 120, &cfg), None, "vertical drift on the locked horizontal axis does nothing");
        assert_eq!(r.on_frame(&frame(4, 17.5, 32.0), 130, &cfg), Some(swipe(4, Dir::Right, false)));
        // (a mostly vertical move of 4 mm is not yet a step)
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 140, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 10.0, 10.0), 200, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 11.0, 14.0), 210, &cfg), None, "4 mm down with 1 mm sideways is no step yet");
        assert_eq!(r.on_frame(&frame(4, 11.0, 15.0), 220, &cfg), Some(swipe(4, Dir::Down, true)), "5 mm down fires it");
    }

    #[test]
    fn the_button_and_a_change_of_finger_count_end_the_gesture() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        assert_eq!(r.on_frame(&frame(4, 10.0, 10.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 22.0, 10.0), 20, &cfg), Some(swipe(4, Dir::Right, true)));
        let mut pressed = frame(4, 34.0, 10.0);
        pressed.button = true;
        assert_eq!(r.on_frame(&pressed, 40, &cfg), None, "clicking resets instead of stepping");
        assert_eq!(r.on_frame(&frame(4, 34.0, 10.0), 60, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 46.0, 10.0), 80, &cfg), Some(swipe(4, Dir::Right, true)), "a new gesture after the click");
        // (a finger landing mid-gesture starts over with the new count)
        assert_eq!(r.on_frame(&frame(3, 46.0, 10.0), 100, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 46.0, 24.0), 120, &cfg), Some(swipe(3, Dir::Down, true)));
        assert_eq!(r.on_frame(&frame(2, 46.0, 24.0), 140, &cfg), None, "lifting a finger starts a new two-finger gesture from here");
        assert_eq!(r.on_frame(&frame(2, 46.0, 36.0), 150, &cfg), Some(swipe(2, Dir::Down, true)));
        assert_eq!(r.on_frame(&frame(4, 10.0, 10.0), 200, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 22.0, 10.0), 220, &cfg), Some(swipe(4, Dir::Right, true)));
    }

    #[test]
    fn two_finger_swipes_go_in_every_direction_from_the_shared_fine_start_distance() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        // up: 5 mm fires, then 1.5 mm steps
        assert_eq!(r.on_frame(&frame(2, 10.0, 50.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(2, 10.0, 46.0), 10, &cfg), None, "4 mm is not yet a two-finger swipe");
        assert_eq!(r.on_frame(&frame(2, 10.0, 45.0), 20, &cfg), Some(swipe(2, Dir::Up, true)), "5 mm up fires the first step");
        assert_eq!(r.on_frame(&frame(2, 10.0, 44.0), 30, &cfg), None, "1 mm more is no step");
        assert_eq!(r.on_frame(&frame(2, 10.0, 43.5), 40, &cfg), Some(swipe(2, Dir::Up, false)), "1.5 mm after the first step");
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 50, &cfg), None, "lifting after a swipe is no tap");
        // down
        assert_eq!(r.on_frame(&frame(2, 10.0, 10.0), 100, &cfg), None);
        assert_eq!(r.on_frame(&frame(2, 10.0, 15.0), 110, &cfg), Some(swipe(2, Dir::Down, true)));
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 120, &cfg), None);
        // right and left
        assert_eq!(r.on_frame(&frame(2, 10.0, 10.0), 200, &cfg), None);
        assert_eq!(r.on_frame(&frame(2, 15.0, 10.0), 210, &cfg), Some(swipe(2, Dir::Right, true)));
        assert_eq!(r.on_frame(&frame(2, 16.5, 10.0), 220, &cfg), Some(swipe(2, Dir::Right, false)));
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 230, &cfg), None);
        assert_eq!(r.on_frame(&frame(2, 30.0, 10.0), 300, &cfg), None);
        assert_eq!(r.on_frame(&frame(2, 25.0, 10.0), 310, &cfg), Some(swipe(2, Dir::Left, true)));
        // (the shared start distance tunes two-finger swipes as well as four-finger ones)
        let far = Config { four_start_mm: 10.0, ..cfg };
        let mut r = SwipeRecognizer::default();
        assert_eq!(r.on_frame(&frame(2, 10.0, 10.0), 0, &far), None);
        assert_eq!(r.on_frame(&frame(2, 10.0, 19.0), 10, &far), None, "9 mm is not yet a step with a 10 mm start");
        assert_eq!(r.on_frame(&frame(2, 10.0, 20.0), 20, &far), Some(swipe(2, Dir::Down, true)));
    }

    #[test]
    fn a_two_finger_tap_is_recognised_and_a_scroll_or_a_long_hold_is_not_a_tap() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        // tap: two fingers down, a tiny jitter, up within 100 ms
        assert_eq!(r.on_frame(&frame(2, 20.0, 20.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(2, 20.4, 20.2), 40, &cfg), None);
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 90, &cfg), Some(tap(2)), "a quick two-finger tap");
        // scrolling: fingers travel further than the tap slop (and 5 mm sideways is a two-finger swipe: a scroll, either way no tap)
        assert_eq!(r.on_frame(&frame(2, 20.0, 20.0), 200, &cfg), None);
        assert_eq!(r.on_frame(&frame(2, 22.5, 20.0), 230, &cfg), None, "2.5 mm: still could be a tap");
        assert_eq!(r.on_frame(&frame(2, 24.5, 20.0), 245, &cfg), None, "4.5 mm: still could be a tap");
        assert_eq!(r.on_frame(&frame(2, 26.0, 20.0), 260, &cfg), Some(swipe(2, Dir::Right, true)), "6 mm sideways is a swipe, not a tap");
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 280, &cfg), None, "a two-finger scroll is not a tap");
        // held too long
        assert_eq!(r.on_frame(&frame(2, 20.0, 20.0), 400, &cfg), None);
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 800, &cfg), None, "a long two-finger hold is not a tap");
        // a tap again after that still works
        assert_eq!(r.on_frame(&frame(2, 20.0, 20.0), 900, &cfg), None);
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 960, &cfg), Some(tap(2)));
    }

    #[test]
    fn a_three_finger_tap_is_recognised_even_when_the_fingers_land_and_lift_one_by_one() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        assert_eq!(r.on_frame(&frame(1, 20.0, 20.0), 0, &cfg), None, "one finger lands");
        assert_eq!(r.on_frame(&frame(2, 20.5, 20.0), 12, &cfg), None, "a second follows");
        assert_eq!(r.on_frame(&frame(3, 20.6, 20.1), 25, &cfg), None, "then the third");
        assert_eq!(r.on_frame(&frame(2, 20.4, 20.1), 70, &cfg), None, "lifting starts");
        assert_eq!(r.on_frame(&frame(1, 20.0, 20.0), 80, &cfg), None);
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 100, &cfg), Some(tap(3)));
        // three fingers that travel are a swipe, not a tap
        assert_eq!(r.on_frame(&frame(3, 10.0, 10.0), 200, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 10.0, 13.0), 230, &cfg), None, "3 mm: still could be a tap");
        assert_eq!(r.on_frame(&frame(3, 10.0, 25.0), 250, &cfg), Some(swipe(3, Dir::Down, true)));
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 270, &cfg), None, "the swipe was not a tap");
        // three fingers with the pad button: not a tap
        let mut pressed = frame(3, 10.0, 10.0);
        pressed.button = true;
        assert_eq!(r.on_frame(&pressed, 400, &cfg), None);
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 430, &cfg), None, "a click is not a tap");
    }

    #[test]
    fn a_four_finger_tap_is_recognised_and_five_fingers_or_moving_ones_are_not_a_tap() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        assert_eq!(r.on_frame(&frame(4, 20.0, 20.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 20.4, 20.2), 40, &cfg), None);
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 90, &cfg), Some(tap(4)), "a quick four-finger tap");
        // five fingers are never a tap
        assert_eq!(r.on_frame(&frame(5, 20.0, 20.0), 200, &cfg), None);
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 240, &cfg), None, "five fingers are no tap");
        // four fingers that travel are a swipe, not a tap
        assert_eq!(r.on_frame(&frame(4, 10.0, 10.0), 300, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 16.0, 10.0), 340, &cfg), Some(swipe(4, Dir::Right, true)));
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 360, &cfg), None, "the swipe was not a tap");
    }

    #[test]
    fn moving_three_fingers_sideways_six_millimetres_is_no_swipe_and_no_tap() {
        let mut r = SwipeRecognizer::default();
        let cfg = c();
        assert_eq!(r.on_frame(&frame(3, 10.0, 10.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 16.0, 10.0), 40, &cfg), None, "6 mm is under the three-finger start distance");
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 90, &cfg), None, "moving fingers are no tap");
    }

    #[test]
    fn the_tuning_changes_distances_and_tap_time() {
        let cfg = Config { four_start_mm: 10.0, step_mm: 4.0, three_start_mm: 20.0, tap_ms: 500 };
        let mut r = SwipeRecognizer::default();
        // four fingers: 10 mm to start, 4 mm a step
        assert_eq!(r.on_frame(&frame(4, 10.0, 50.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(4, 10.0, 41.0), 10, &cfg), None, "9 mm is not yet a step with a 10 mm start");
        assert_eq!(r.on_frame(&frame(4, 10.0, 40.0), 20, &cfg), Some(swipe(4, Dir::Up, true)));
        assert_eq!(r.on_frame(&frame(4, 10.0, 36.5), 30, &cfg), None, "3.5 mm is not the next step with a 4 mm step");
        assert_eq!(r.on_frame(&frame(4, 10.0, 36.0), 40, &cfg), Some(swipe(4, Dir::Up, false)));
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 50, &cfg), None);
        // three fingers: 20 mm to start
        assert_eq!(r.on_frame(&frame(3, 10.0, 10.0), 60, &cfg), None);
        assert_eq!(r.on_frame(&frame(3, 10.0, 29.0), 70, &cfg), None, "19 mm is not yet a three-finger swipe with a 20 mm start");
        assert_eq!(r.on_frame(&frame(3, 10.0, 30.0), 80, &cfg), Some(swipe(3, Dir::Down, true)));
        // a 450 ms hold counts as a tap only when the tap time is long enough
        let mut r = SwipeRecognizer::default();
        assert_eq!(r.on_frame(&frame(2, 20.0, 20.0), 0, &cfg), None);
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 450, &cfg), Some(tap(2)), "450 ms is under the 500 ms setting");
        assert_eq!(r.on_frame(&frame(2, 20.0, 20.0), 600, &c()), None);
        assert_eq!(r.on_frame(&frame(0, 0.0, 0.0), 1050, &c()), None, "450 ms is over the default 320 ms tap time");
    }
}
