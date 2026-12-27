//! Show Desktop for the add-on: three fingers down minimizes the windows of every program, and the next one brings them back.
//!
//! The decisions (which windows, what to remember, in which order to restore) are the pure [`State`] below, carried out through
//! [`WindowOps`] by [`Driver`]; the real system is [`SystemOps`]. The rules are RustyFiles' own Show Desktop
//! (`rf-core`/`rf-win`'s `showdesktop`, MIT): taking a window even without a minimize box, restoring bottom-up and leaving alone
//! anything the user brought back by hand. RustyFiles' own desktop windows (covers, dock, tray host) are left alone: they are tool
//! windows or shell windows, which are never candidates here.

use std::mem::size_of;
use std::sync::{Arc, Mutex, mpsc::{Sender, channel}};
use std::time::Duration;

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GW_OWNER, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_TOP, IsIconic, IsWindow, IsWindowVisible,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, SW_RESTORE, SetForegroundWindow, SetWindowPos, ShowWindowAsync, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW,
};

pub type Hwnd = isize;

/// The shell's own window classes: the desktop, the taskbar and the shell's overlays. Never minimized.
const SHELL_CLASSES: [&str; 12] = [
    "#32769",
    "Shell_LightDismissOverlay",
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "MultitaskingViewFrame",
    "VirtualDesktopHotkeySwitcher",
    "LivePreview",
    "TaskListThumbnailWnd",
];

pub fn is_shell_class(class: &str) -> bool {
    SHELL_CLASSES.iter().any(|c| c.eq_ignore_ascii_case(class))
}

/// One top-level window, as the Win32 layer reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Win {
    pub hwnd: Hwnd,
    pub visible: bool,
    /// Hidden by the shell (a window on another virtual desktop, a suspended app): `IsWindowVisible` still says yes.
    pub cloaked: bool,
    /// A tool window with no taskbar button: palettes, popups, the dock and the tray host.
    pub tool_window: bool,
    pub minimized: bool,
    /// One of the add-on's own windows.
    pub ours: bool,
    /// The desktop, the taskbar or another piece of the shell.
    pub shell: bool,
    /// Too small to see or click (a few px a side): a helper window a program keeps shown for its own use.
    pub speck: bool,
}

/// Whether Show Desktop minimizes the window: visible, not cloaked, not a tool window, not already minimized, not ours, not the
/// shell, not a speck. A window without a minimize box is taken too, as Explorer's Show Desktop does (a borderless full-screen
/// game, a launcher drawing its own frame).
pub fn is_candidate(w: &Win) -> bool {
    w.visible && !w.cloaked && !w.tool_window && !w.minimized && !w.ours && !w.shell && !w.speck
}

/// What is true of a remembered window now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub hwnd: Hwnd,
    pub exists: bool,
    pub minimized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Minimize these, topmost first.
    Minimize(Vec<Hwnd>),
    /// Bring these back, bottom first.
    Restore(Vec<Hwnd>),
    Nothing,
}

/// The Show Desktop cycle: the windows minimized since the desktop was shown, top of the z-order first.
#[derive(Clone, Debug, Default)]
pub struct State {
    current: Option<Vec<Hwnd>>,
}

impl State {
    #[allow(dead_code)] // (read by the tests; the worker keeps its own state)
    pub fn showing(&self) -> bool {
        self.current.is_some()
    }

    pub fn remembered(&self) -> &[Hwnd] {
        self.current.as_deref().unwrap_or(&[])
    }

    fn minimize(&mut self, z: &[Win]) -> Action {
        let fresh: Vec<Hwnd> = z.iter().filter(|w| is_candidate(w)).map(|w| w.hwnd).collect();
        match &mut self.current {
            Some(r) => {
                // (windows already remembered stay in the list even when they are not minimized now: undo asks the system again)
                let mut all = fresh.clone();
                all.extend(r.iter().copied().filter(|h| !fresh.contains(h)));
                *r = all;
            }
            None => self.current = Some(fresh.clone()),
        }
        Action::Minimize(fresh)
    }

    fn undo(&mut self, now: &[Now]) -> Action {
        let Some(r) = self.current.take() else { return Action::Nothing };
        let windows: Vec<Hwnd> = r
            .iter()
            .rev()
            .copied()
            .filter(|h| now.iter().any(|n| n.hwnd == *h && n.exists && n.minimized))
            .collect();
        Action::Restore(windows)
    }

    /// Show Desktop, or bring the windows back when the desktop is shown. When the user has brought every window back by hand,
    /// the next call shows the desktop again rather than "undoing" nothing; a window restored by hand starts a fresh cycle.
    pub fn toggle_show_desktop(&mut self, z: &[Win], now: &[Now]) -> Action {
        match &self.current {
            Some(r) => {
                let restored = r.iter().any(|h| now.iter().any(|n| n.hwnd == *h && n.exists && !n.minimized));
                if restored {
                    self.current = None;
                    return self.minimize(z);
                }
                let any_minimized = r.iter().any(|h| now.iter().any(|n| n.hwnd == *h && n.exists && n.minimized));
                if any_minimized || r.is_empty() {
                    return self.undo(now);
                }
                self.current = None;
                self.minimize(z)
            }
            None => self.minimize(z),
        }
    }
}

/// What the driver needs of the system.
pub trait WindowOps {
    /// The top-level windows from the top of the z-order to the bottom.
    fn z_order(&self) -> Vec<Win>;
    /// What is true of these windows now.
    fn now(&self, windows: &[Hwnd]) -> Vec<Now>;
    /// Waits for the asynchronous window requests to settle before the next toggle.
    fn wait_for(&self, windows: &[Hwnd], minimized: bool);
    /// Minimizes without activating anything.
    fn minimize(&self, hwnd: Hwnd);
    /// Brings a minimized window back, without activating it.
    fn restore(&self, hwnd: Hwnd);
    /// Puts windows that were brought back in this order, the first on top and active.
    fn order(&self, top_to_bottom: &[Hwnd]);
}

pub struct Driver<O: WindowOps> {
    pub ops: O,
    state: State,
}

impl<O: WindowOps> Driver<O> {
    pub fn new(ops: O) -> Driver<O> {
        Driver { ops, state: State::default() }
    }

    #[allow(dead_code)]
    pub fn showing(&self) -> bool {
        self.state.showing()
    }

    fn run(&self, action: Action) {
        match action {
            Action::Minimize(windows) => {
                for &h in &windows {
                    self.ops.minimize(h);
                }
                self.ops.wait_for(&windows, true);
            }
            Action::Restore(windows) => {
                for &h in &windows {
                    self.ops.restore(h);
                }
                self.ops.wait_for(&windows, false);
                // (restored from the bottom up: the order they had is that list read backwards)
                let top_to_bottom: Vec<Hwnd> = windows.iter().rev().copied().collect();
                if !top_to_bottom.is_empty() {
                    self.ops.order(&top_to_bottom);
                }
            }
            Action::Nothing => {}
        }
    }

    /// Three fingers down.
    pub fn toggle_show_desktop(&mut self) {
        let z = self.ops.z_order();
        let now = self.ops.now(self.state.remembered());
        let action = self.state.toggle_show_desktop(&z, &now);
        self.run(action);
    }
}

fn visible_order() -> Vec<Hwnd> {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: `lp` is the address of the Vec the caller passed
        let out = unsafe { &mut *(lp.0 as *mut Vec<Hwnd>) };
        if unsafe { IsWindowVisible(h) }.as_bool() {
            let mut cloaked = 0u32;
            let hr = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, size_of::<u32>() as u32) };
            if hr.is_err() || cloaked == 0 {
                out.push(h.0 as isize);
            }
        }
        BOOL(1)
    }
    let mut v: Vec<Hwnd> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut Vec<Hwnd> as isize));
    }
    v
}

/// The real system.
pub struct SystemOps;

impl WindowOps for SystemOps {
    fn z_order(&self) -> Vec<Win> {
        let own_pid = unsafe { GetCurrentProcessId() };
        visible_order()
            .into_iter()
            .map(|raw| {
                let w = HWND(raw as *mut _);
                let ex = unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 };
                let mut cloaked = 0u32;
                let _ = unsafe { DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, size_of::<u32>() as u32) };
                let mut pid = 0u32;
                unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
                let mut class = [0u16; 128];
                let n = unsafe { GetClassNameW(w, &mut class) };
                let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
                let owned = unsafe { GetWindow(w, GW_OWNER) }.is_ok_and(|o| !o.0.is_null());
                let app = ex & WS_EX_APPWINDOW.0 != 0;
                let mut rect = RECT::default();
                let has_rect = unsafe { GetWindowRect(w, &mut rect) }.is_ok();
                let (rw, rh) = (rect.right - rect.left, rect.bottom - rect.top);
                Win {
                    hwnd: raw,
                    visible: unsafe { IsWindowVisible(w) }.as_bool(),
                    cloaked: cloaked != 0,
                    tool_window: !app && (ex & WS_EX_TOOLWINDOW.0 != 0 || owned),
                    minimized: unsafe { IsIconic(w) }.as_bool(),
                    ours: pid == own_pid,
                    shell: is_shell_class(&class),
                    speck: has_rect && (1..=8).contains(&rw) && (1..=8).contains(&rh),
                }
            })
            .collect()
    }

    fn now(&self, windows: &[Hwnd]) -> Vec<Now> {
        windows
            .iter()
            .map(|&h| {
                let w = HWND(h as *mut _);
                let exists = unsafe { IsWindow(Some(w)) }.as_bool();
                Now { hwnd: h, exists, minimized: exists && unsafe { IsIconic(w) }.as_bool() }
            })
            .collect()
    }

    fn wait_for(&self, windows: &[Hwnd], minimized: bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(750);
        loop {
            let settled = windows.iter().all(|&h| {
                let w = HWND(h as *mut _);
                !unsafe { IsWindow(Some(w)) }.as_bool() || unsafe { IsIconic(w) }.as_bool() == minimized
            });
            if settled || std::time::Instant::now() >= deadline {
                if !settled {
                    crate::note!("show desktop: some windows did not settle after the state change");
                }
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn minimize(&self, hwnd: Hwnd) {
        // (asynchronous: a window that does not answer must not hold the others up)
        let _ = unsafe { ShowWindowAsync(HWND(hwnd as *mut _), SW_SHOWMINNOACTIVE) };
    }

    fn restore(&self, hwnd: Hwnd) {
        // (not SW_RESTORE: it activates, and the windows then come up in whatever order their threads answer; `order` sets it afterwards)
        let _ = unsafe { ShowWindowAsync(HWND(hwnd as *mut _), SW_SHOWNOACTIVATE) };
    }

    fn order(&self, top_to_bottom: &[Hwnd]) {
        order_now(top_to_bottom);
    }
}

/// Puts `top_to_bottom` in that order, each right under the one before it, and activates the first. Windows that are gone or hung
/// are passed over (`SWP_ASYNCWINDOWPOS`: a window that does not answer holds nothing up).
fn order_now(top_to_bottom: &[Hwnd]) {
    let hwnds: Vec<HWND> = top_to_bottom.iter().map(|&h| HWND(h as *mut _)).filter(|&h| unsafe { IsWindow(Some(h)) }.as_bool()).collect();
    let Some(&top) = hwnds.first() else { return };
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    unsafe {
        let _ = SetWindowPos(top, Some(HWND_TOP), 0, 0, 0, 0, flags);
        for pair in hwnds.windows(2) {
            let _ = SetWindowPos(pair[1], Some(pair[0]), 0, 0, 0, 0, flags);
        }
        let _ = SetForegroundWindow(top);
    }
}

/// What the Show Desktop worker is asked for: three fingers down, or three fingers up while on the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopCmd {
    Toggle,
    /// Back to the last window (tab) that was in front, when the desktop is what is shown now.
    ReturnToLast,
}

pub(crate) fn class_of(hwnd: HWND) -> String {
    let mut class = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut class) };
    String::from_utf16_lossy(&class[..n.max(0) as usize])
}

pub(crate) fn cloaked(hwnd: HWND) -> bool {
    let mut value = 0u32;
    let hr = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut value as *mut u32 as *mut _, size_of::<u32>() as u32) };
    hr.is_ok() && value != 0
}

fn own_pid() -> u32 {
    unsafe { GetCurrentProcessId() }
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Whether a foreground window that is not a normal application window means the desktop is what the user is looking at: the
/// shell's desktop and taskbar windows, tool windows (RustyFiles' cover desktop, dock, tray host, other add-ons' islands) and the
/// add-on's own windows. Pure, so the rule can be tested.
fn desktop_foreground(class: &str, tool_window: bool, own: bool) -> bool {
    own || tool_window || is_shell_class(class)
}

fn foreground_is_desktop() -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() || !unsafe { IsWindowVisible(fg) }.as_bool() {
        return true;
    }
    let ex = unsafe { GetWindowLongPtrW(fg, GWL_EXSTYLE) } as u32;
    let app = ex & WS_EX_APPWINDOW.0 != 0;
    let tool = !app && (ex & WS_EX_TOOLWINDOW.0 != 0 || unsafe { GetWindow(fg, GW_OWNER) }.is_ok_and(|o| !o.0.is_null()));
    desktop_foreground(&class_of(fg), tool, pid_of(fg) == own_pid())
}

/// One normal application window now in front: a window that may be the one to come back to. Pure over its facts.
fn rememberable(visible: bool, cloaked: bool, tool_window: bool, shell: bool, own: bool) -> bool {
    visible && !cloaked && !tool_window && !shell && !own
}

fn is_app_window(hwnd: HWND) -> bool {
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let app = ex & WS_EX_APPWINDOW.0 != 0;
    let tool = !app && (ex & WS_EX_TOOLWINDOW.0 != 0 || unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok_and(|o| !o.0.is_null()));
    rememberable(
        unsafe { IsWindowVisible(hwnd) }.as_bool(),
        cloaked(hwnd),
        tool,
        is_shell_class(&class_of(hwnd)),
        pid_of(hwnd) == own_pid(),
    )
}

/// Remembers the last normal application window that was in front, checked a few times a second on a thread of its own.
fn spawn_foreground_watcher(last: Arc<Mutex<Option<Hwnd>>>) {
    let spawned = std::thread::Builder::new().name("rustytouchpad-last-window".into()).spawn(move || loop {
        let fg = unsafe { GetForegroundWindow() };
        if !fg.0.is_null() && is_app_window(fg) {
            if let Ok(mut slot) = last.lock() {
                *slot = Some(fg.0 as isize);
            }
        }
        std::thread::sleep(Duration::from_millis(180));
    });
    if let Err(e) = spawned {
        crate::note!("last window: watcher thread did not start: {e}");
    }
}

/// Three fingers up: when the desktop is what is shown, back to the last window that was in front. If the add-on's own Show
/// Desktop is what put the windows away, its toggle brings them back (the one that was on top is activated); otherwise the last
/// window is restored if it was minimized and brought to the front.
fn return_to_last(driver: &mut Driver<SystemOps>, last: &Arc<Mutex<Option<Hwnd>>>) -> bool {
    if driver.showing() {
        driver.toggle_show_desktop();
        return true;
    }
    if !foreground_is_desktop() {
        crate::note!("last window: not on the desktop, ignored");
        return false;
    }
    let Some(h) = last.lock().ok().and_then(|slot| *slot) else {
        crate::note!("last window: nothing remembered yet");
        return false;
    };
    let w = HWND(h as *mut _);
    if !unsafe { IsWindow(Some(w)) }.as_bool() {
        return false;
    }
    if unsafe { IsIconic(w) }.as_bool() {
        let _ = unsafe { ShowWindowAsync(w, SW_RESTORE) };
    }
    let _ = unsafe { SetForegroundWindow(w) };
    crate::note!("last window: back to {h}");
    true
}

/// Starts the Show Desktop worker (it lives as long as the process: the driver remembers the windows it minimized, and the
/// foreground watcher the last window that was in front) and returns the channel it is told things with.
pub fn spawn_worker() -> Sender<DesktopCmd> {
    let (tx, rx) = channel::<DesktopCmd>();
    let last: Arc<Mutex<Option<Hwnd>>> = Arc::new(Mutex::new(None));
    spawn_foreground_watcher(last.clone());
    let spawned = std::thread::Builder::new().name("rustytouchpad-desktop".into()).spawn(move || {
        let mut driver = Driver::new(SystemOps);
        while let Ok(cmd) = rx.recv() {
            match cmd {
                DesktopCmd::Toggle => driver.toggle_show_desktop(),
                DesktopCmd::ReturnToLast => {
                    let _ = return_to_last(&mut driver, &last);
                }
            }
        }
    });
    if let Err(e) = spawned {
        crate::note!("show desktop: worker thread did not start: {e}");
    }
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn win(h: Hwnd) -> Win {
        Win { hwnd: h, visible: true, cloaked: false, tool_window: false, minimized: false, ours: false, shell: false, speck: false }
    }
    fn now(list: &[(Hwnd, bool, bool)]) -> Vec<Now> {
        list.iter().map(|&(hwnd, exists, minimized)| Now { hwnd, exists, minimized }).collect()
    }

    #[test]
    fn only_windows_that_should_be_minimized_are() {
        let mut z = vec![win(1), win(2), win(3), win(4), win(5), win(6), win(7)];
        z[1].visible = false;
        z[2].cloaked = true;
        z[3].tool_window = true;
        z[4].minimized = true;
        z[5].ours = true;
        z[6].shell = true;
        let mut s = State::default();
        assert_eq!(s.toggle_show_desktop(&z, &[]), Action::Minimize(vec![1]));
        assert_eq!(s.remembered(), [1]);
        // a speck is left alone too, and a window without a minimize box is taken (Show Desktop takes those)
        let mut z2 = vec![win(10), win(11)];
        z2[1].speck = true;
        let mut s2 = State::default();
        assert_eq!(s2.toggle_show_desktop(&z2, &[]), Action::Minimize(vec![10]));
    }

    #[test]
    fn show_desktop_minimizes_and_the_second_press_restores_bottom_first() {
        let z = [win(10), win(20), win(30)];
        let mut s = State::default();
        assert_eq!(s.toggle_show_desktop(&z, &[]), Action::Minimize(vec![10, 20, 30]));
        assert!(s.showing());
        let n = now(&[(10, true, true), (20, true, true), (30, true, true)]);
        assert_eq!(s.toggle_show_desktop(&[], &n), Action::Restore(vec![30, 20, 10]));
        assert!(!s.showing());
        assert_eq!(s.undo(&n), Action::Nothing, "nothing left to undo");
    }

    #[test]
    fn a_window_the_user_brought_back_or_closed_meanwhile_is_left_alone() {
        let mut s = State::default();
        s.toggle_show_desktop(&[win(10), win(20), win(30), win(40)], &[]);
        // 20 was restored by hand, 30 was closed, 10 and 40 are still minimized
        let n = now(&[(10, true, true), (20, true, false), (30, false, false), (40, true, true)]);
        assert_eq!(s.undo(&n), Action::Restore(vec![40, 10]), "only the windows still minimized come back, bottom first");
    }

    #[test]
    fn show_desktop_with_every_window_already_brought_back_shows_the_desktop_again() {
        let mut s = State::default();
        s.toggle_show_desktop(&[win(10), win(20)], &[]);
        let n = now(&[(10, true, false), (20, true, false)]);
        assert_eq!(s.toggle_show_desktop(&[win(10), win(20)], &n), Action::Minimize(vec![10, 20]));
        assert!(s.showing());
    }

    #[test]
    fn a_window_that_appeared_between_toggles_is_left_alone_until_a_fresh_cycle() {
        let mut s = State::default();
        s.toggle_show_desktop(&[win(10), win(20)], &[]);
        let n = now(&[(10, true, true), (20, true, true)]);
        // 30 appeared meanwhile: the second press brings back only what this cycle minimized
        assert_eq!(s.toggle_show_desktop(&[win(30)], &n), Action::Restore(vec![20, 10]));
        // (and once the desktop is up again, 30 is in the way: a fresh cycle takes it)
        let n2 = now(&[(10, true, false), (20, true, false)]);
        assert_eq!(s.toggle_show_desktop(&[win(30)], &n2), Action::Minimize(vec![30]));
        assert_eq!(s.remembered(), [30]);
    }

    /// A fake desktop: windows with a state, and a log of what was done to them.
    struct Fake {
        z: RefCell<Vec<Win>>,
        log: RefCell<Vec<String>>,
        settles: RefCell<Vec<(Vec<Hwnd>, bool)>>,
    }

    impl Fake {
        fn new(handles: &[Hwnd]) -> Fake {
            Fake { z: RefCell::new(handles.iter().map(|&h| win(h)).collect()), log: RefCell::new(Vec::new()), settles: RefCell::new(Vec::new()) }
        }
        fn set(&self, h: Hwnd, f: impl FnOnce(&mut Win)) {
            if let Some(w) = self.z.borrow_mut().iter_mut().find(|w| w.hwnd == h) {
                f(w);
            }
        }
        fn log(&self) -> Vec<String> {
            self.log.borrow().clone()
        }
    }

    impl WindowOps for Fake {
        fn z_order(&self) -> Vec<Win> {
            self.z.borrow().clone()
        }
        fn now(&self, windows: &[Hwnd]) -> Vec<Now> {
            let z = self.z.borrow();
            windows
                .iter()
                .map(|&h| z.iter().find(|w| w.hwnd == h).map_or(Now { hwnd: h, exists: false, minimized: false }, |w| Now { hwnd: h, exists: true, minimized: w.minimized }))
                .collect()
        }
        fn wait_for(&self, windows: &[Hwnd], minimized: bool) {
            self.settles.borrow_mut().push((windows.to_vec(), minimized));
        }
        fn minimize(&self, hwnd: Hwnd) {
            self.log.borrow_mut().push(format!("min {hwnd}"));
            self.set(hwnd, |w| w.minimized = true);
        }
        fn restore(&self, hwnd: Hwnd) {
            self.log.borrow_mut().push(format!("restore {hwnd}"));
            self.set(hwnd, |w| w.minimized = false);
        }
        fn order(&self, top_to_bottom: &[Hwnd]) {
            self.log.borrow_mut().push(format!("order {top_to_bottom:?}"));
        }
    }

    #[test]
    fn asynchronous_window_changes_settle_before_the_next_toggle() {
        let mut d = Driver::new(Fake::new(&[10, 20]));
        d.toggle_show_desktop();
        d.toggle_show_desktop();
        assert_eq!(*d.ops.settles.borrow(), [(vec![10, 20], true), (vec![20, 10], false)]);
    }

    #[test]
    fn show_desktop_then_show_desktop_again_puts_everything_back_in_reverse_order() {
        let mut d = Driver::new(Fake::new(&[10, 20, 30]));
        d.toggle_show_desktop();
        assert_eq!(d.ops.log(), ["min 10", "min 20", "min 30"]);
        assert!(d.showing());
        d.toggle_show_desktop();
        assert_eq!(d.ops.log()[3..], ["restore 30", "restore 20", "restore 10", "order [10, 20, 30]"]);
        assert!(!d.showing());
        assert!(d.ops.z_order().iter().all(|w| !w.minimized));
    }

    #[test]
    fn a_window_brought_back_by_hand_starts_a_fresh_cycle() {
        let mut d = Driver::new(Fake::new(&[10, 20]));
        d.toggle_show_desktop();
        d.ops.set(20, |w| w.minimized = false);
        d.toggle_show_desktop();
        assert_eq!(d.ops.log(), ["min 10", "min 20", "min 20"]);
        assert!(d.showing());
    }

    #[test]
    fn windows_that_cannot_or_should_not_be_minimized_are_left_out() {
        let f = Fake::new(&[1, 2, 3, 4]);
        f.set(2, |w| w.tool_window = true);
        f.set(3, |w| w.ours = true);
        f.set(4, |w| w.shell = true);
        let mut d = Driver::new(f);
        d.toggle_show_desktop();
        assert_eq!(d.ops.log(), ["min 1"]);
    }

    #[test]
    fn shell_classes_are_recognised_case_insensitively() {
        assert!(is_shell_class("Progman"));
        assert!(is_shell_class("shell_traywnd"));
        assert!(!is_shell_class("RustyGroups.Zone"));
        assert!(!is_shell_class("Notepad"));
    }

    #[test]
    fn the_desktop_is_in_front_when_a_shell_or_tool_window_or_our_own_is() {
        assert!(desktop_foreground("Progman", false, false));
        assert!(desktop_foreground("WorkerW", false, false));
        // (RustyFiles' cover desktop, dock and tray host, and other add-ons' islands, are tool windows)
        assert!(desktop_foreground("GPUI::Window", true, false));
        assert!(desktop_foreground("Zed::Window", true, false));
        assert!(desktop_foreground("RustyTouchpad.Hud", false, true));
        assert!(!desktop_foreground("RuneWindow", false, false), "a normal application window is not the desktop");
        assert!(!desktop_foreground("CASCADIA_HOSTING_WINDOW_CLASS", false, false));
    }

    #[test]
    fn only_a_normal_visible_application_window_is_remembered_as_the_last_one() {
        assert!(rememberable(true, false, false, false, false));
        assert!(!rememberable(false, false, false, false, false), "hidden");
        assert!(!rememberable(true, true, false, false, false), "cloaked (another virtual desktop)");
        assert!(!rememberable(true, false, true, false, false), "a tool window: dock, tray host, island");
        assert!(!rememberable(true, false, false, true, false), "the shell's own desktop or taskbar");
        assert!(!rememberable(true, false, false, false, true), "one of our own windows");
    }
}
