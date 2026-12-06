use crate::prefs;
use nacre_core::dock::ring::{next_in_ring, prev_in_ring};
use nacre_platform::log;
use nacre_platform::wins::{enumerate, focus, tracker};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU16, AtomicU32, Ordering};
use std::sync::Mutex;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, SendInput, UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const VK_BACKTICK: u32 = 0xC0;
const ID_NEXT: i32 = 0xAB20;
const ID_PREV: i32 = 0xAB21;
const ID_HIDE: i32 = 0xAB22;
const ID_MIN: i32 = 0xAB23;
const ID_QUIT: i32 = 0xAB24;
const WM_WIN_START: u32 = WM_APP + 29;
const WM_WIN_LOCK: u32 = WM_APP + 30;
const WIN_EXTRA: usize = 0x5749_4E53;

static CTL: AtomicIsize = AtomicIsize::new(0);
static REGISTERED: AtomicBool = AtomicBool::new(false);
static WIN_HOOK: Mutex<Option<nacre_platform::hookthread::HookThread>> = Mutex::new(None);
static WIN_START_ON: AtomicBool = AtomicBool::new(true);
static WIN_HELD_VK: AtomicU16 = AtomicU16::new(0);
static WIN_PASSTHROUGH: AtomicBool = AtomicBool::new(false);
static WIN_NONMOD: AtomicBool = AtomicBool::new(false);
static WIN_TIME: AtomicU32 = AtomicU32::new(0);

fn vk_input(vk: u16, scan: u16, extended: bool, up: bool) -> INPUT {
    let flags = (if extended { KEYEVENTF_EXTENDEDKEY.0 } else { 0 }) | (if up { KEYEVENTF_KEYUP.0 } else { 0 });
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: KEYBD_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: WIN_EXTRA,
            },
        },
    }
}

fn release_stuck_win() {
    let held = WIN_HELD_VK.swap(0, Ordering::SeqCst);
    let pass = WIN_PASSTHROUGH.swap(false, Ordering::SeqCst);
    WIN_NONMOD.store(false, Ordering::SeqCst);
    if held != 0 && pass {
        let scan = if held == 0x5B { 0x5B } else { 0x5C };
        let up = [vk_input(held, scan, true, true)];
        unsafe {
            SendInput(&up, std::mem::size_of::<INPUT>() as i32);
        }
    }
}

unsafe extern "system" fn ll_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && WIN_START_ON.load(Ordering::Relaxed) {
        let kb = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if kb.dwExtraInfo != WIN_EXTRA && (kb.flags.0 & 0x10) == 0 {
            let msg = wp.0 as u32;
            let vk = kb.vkCode as u16;
            let is_win = vk == 0x5B || vk == 0x5C;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            if is_win && is_down {
                let held = WIN_HELD_VK.load(Ordering::SeqCst);
                let other_mod = unsafe {
                    GetAsyncKeyState(0x10) < 0 || GetAsyncKeyState(0x11) < 0 || GetAsyncKeyState(0x12) < 0
                };
                if held == 0 && other_mod {
                    return unsafe { CallNextHookEx(None, code, wp, lp) };
                }
                if held != 0 && WIN_PASSTHROUGH.load(Ordering::SeqCst) {
                    let prev = WIN_TIME.swap(kb.time, Ordering::Relaxed);
                    if held == vk && kb.time.wrapping_sub(prev) <= 1200 {
                        return unsafe { CallNextHookEx(None, code, wp, lp) };
                    }
                    WIN_PASSTHROUGH.store(false, Ordering::SeqCst);
                }
                WIN_HELD_VK.store(vk, Ordering::SeqCst);
                WIN_PASSTHROUGH.store(false, Ordering::SeqCst);
                WIN_NONMOD.store(false, Ordering::SeqCst);
                WIN_TIME.store(kb.time, Ordering::Relaxed);
                return LRESULT(1);
            } else if is_win && is_up {
                let held = WIN_HELD_VK.load(Ordering::SeqCst);
                if held != vk {
                    return unsafe { CallNextHookEx(None, code, wp, lp) };
                }
                WIN_HELD_VK.store(0, Ordering::SeqCst);
                let pass = WIN_PASSTHROUGH.swap(false, Ordering::SeqCst);
                let nonmod = WIN_NONMOD.swap(false, Ordering::SeqCst);
                if !pass {
                    let h = CTL.load(Ordering::Relaxed);
                    if h != 0 {
                        unsafe {
                            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_WIN_START, WPARAM(0), LPARAM(0));
                        }
                    }
                    return LRESULT(1);
                }
                if !nonmod {
                    let dummy = [vk_input(0xE8, 0, false, false), vk_input(0xE8, 0, false, true)];
                    unsafe {
                        SendInput(&dummy, std::mem::size_of::<INPUT>() as i32);
                    }
                }
            } else if !is_win && is_down {
                let mut held = WIN_HELD_VK.load(Ordering::SeqCst);
                if held != 0 && (GetAsyncKeyState(held as i32) as u16 & 0x8000) == 0 {
                    WIN_HELD_VK.store(0, Ordering::SeqCst);
                    WIN_NONMOD.store(false, Ordering::SeqCst);
                    held = 0;
                }
                if held != 0 {
                    let is_mod = matches!(vk, 0x10 | 0x11 | 0x12 | 0xA0..=0xA5);
                    if !is_mod {
                        WIN_NONMOD.store(true, Ordering::SeqCst);
                    }
                    if !WIN_PASSTHROUGH.swap(true, Ordering::SeqCst) {
                        if vk == 0x4C {
                            WIN_HELD_VK.store(0, Ordering::SeqCst);
                            WIN_PASSTHROUGH.store(false, Ordering::SeqCst);
                            WIN_NONMOD.store(false, Ordering::SeqCst);
                            let h = CTL.load(Ordering::Relaxed);
                            if h != 0 {
                                unsafe {
                                    let _ = PostMessageW(Some(HWND(h as *mut _)), WM_WIN_LOCK, WPARAM(0), LPARAM(0));
                                }
                            }
                            return LRESULT(1);
                        }
                        let win_scan = if held == 0x5B { 0x5B } else { 0x5C };
                        let ext = (kb.flags.0 & 0x01) != 0;
                        let seq = [
                            vk_input(held, win_scan, true, false),
                            vk_input(vk, kb.scanCode as u16, ext, false),
                        ];
                        unsafe {
                            SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
                        }
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

fn sync_win_hook() {
    let want = prefs::get().win_start;
    WIN_START_ON.store(want, Ordering::Relaxed);
    let mut g = WIN_HOOK.lock().unwrap_or_else(|e| e.into_inner());
    if want && g.is_none() {
        *g = nacre_platform::hookthread::HookThread::start(nacre_platform::hookthread::Kind::Keyboard, Some(ll_key));
    } else if !want && g.is_some() {
        *g = None;
        release_stuck_win();
    }
}

fn exe_of(wins: &[nacre_core::dock::items::Win], hwnd: isize) -> Option<String> {
    wins.iter().find(|w| w.hwnd == hwnd).map(|w| w.path.to_lowercase()).filter(|p| !p.is_empty())
}

pub fn cycle(back: bool) {
    let fg = focus::foreground();
    let wins = enumerate::list(std::process::id());
    let Some(cur) = exe_of(&wins, fg) else { return };
    let mut group: Vec<isize> = wins.iter().filter(|w| w.path.to_lowercase() == cur).map(|w| w.hwnd).collect();
    if group.len() < 2 {
        return;
    }
    group.sort_by_key(|h| std::cmp::Reverse(tracker::recent(*h)));
    let target = if back { prev_in_ring(&group, fg) } else { next_in_ring(&group, fg) };
    if let Some(t) = target {
        focus::force_foreground(t);
    }
}

pub fn hide_foreground_app() {
    let fg = focus::foreground();
    let wins = enumerate::list(std::process::id());
    let Some(cur) = exe_of(&wins, fg) else { return };
    for w in wins.iter().filter(|w| w.path.to_lowercase() == cur && !focus::is_minimized(w.hwnd)) {
        unsafe {
            let _ = ShowWindow(HWND(w.hwnd as *mut _), SW_MINIMIZE);
        }
    }
}

pub fn minimize_foreground() {
    let fg = focus::foreground();
    if fg != 0 && !crate::topmost::is_own_window(fg) {
        unsafe {
            let _ = ShowWindow(HWND(fg as *mut _), SW_MINIMIZE);
        }
    }
}

pub fn quit_foreground_app() {
    let fg = focus::foreground();
    let wins = enumerate::list(std::process::id());
    let Some(cur) = exe_of(&wins, fg) else { return };
    let name = cur.rsplit(['\\', '/']).next().unwrap_or("");
    if matches!(name, "explorer.exe" | "dwm.exe" | "winlogon.exe" | "csrss.exe" | "searchhost.exe" | "shellexperiencehost.exe") && !wins.iter().any(|w| w.hwnd == fg && w.path.to_lowercase().ends_with("explorer.exe") && wins.len() > 1) {
        unsafe {
            let _ = PostMessageW(Some(HWND(fg as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        return;
    }
    for w in wins.iter().filter(|w| w.path.to_lowercase() == cur) {
        unsafe {
            let _ = PostMessageW(Some(HWND(w.hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn register(hwnd: HWND) {
    unsafe {
        let want = prefs::get().mac_shortcuts;
        let have = REGISTERED.load(std::sync::atomic::Ordering::Relaxed);
        if want && !have {
            let mut ok = 0;
            for (id, mods, vk) in [
                (ID_NEXT, MOD_ALT, VK_BACKTICK),
                (ID_PREV, MOD_ALT | MOD_SHIFT, VK_BACKTICK),
                (ID_HIDE, MOD_CONTROL | MOD_ALT, 0x48),
                (ID_MIN, MOD_CONTROL | MOD_ALT, 0x4D),
                (ID_QUIT, MOD_CONTROL | MOD_ALT, 0x51),
            ] {
                if RegisterHotKey(Some(hwnd), id, mods | MOD_NOREPEAT, vk).is_ok() {
                    ok += 1;
                } else {
                    log::line("macshortcuts", &format!("pintasan {id:#x} sudah dipakai program lain"));
                }
            }
            REGISTERED.store(ok > 0, std::sync::atomic::Ordering::Relaxed);
        } else if !want && have {
            for id in [ID_NEXT, ID_PREV, ID_HIDE, ID_MIN, ID_QUIT] {
                let _ = UnregisterHotKey(Some(hwnd), id);
            }
            REGISTERED.store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

pub fn init() -> windows_core::Result<()> {
    unsafe {
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("AbraMacKeys");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: class, ..Default::default() });
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("abra-mackeys"), WS_POPUP, 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(hi), None)?;
        CTL.store(hwnd.0 as isize, std::sync::atomic::Ordering::Relaxed);
        prefs::listen(hwnd);
        register(hwnd);
        sync_win_hook();
    }
    Ok(())
}

pub fn shutdown() {
    *WIN_HOOK.lock().unwrap_or_else(|e| e.into_inner()) = None;
    release_stuck_win();
    let h = CTL.load(Ordering::Relaxed);
    if h != 0 && REGISTERED.load(Ordering::Relaxed) {
        unsafe {
            for id in [ID_NEXT, ID_PREV, ID_HIDE, ID_MIN, ID_QUIT] {
                let _ = UnregisterHotKey(Some(HWND(h as *mut _)), id);
            }
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            match wp.0 as i32 {
                ID_NEXT => cycle(false),
                ID_PREV => cycle(true),
                ID_HIDE => hide_foreground_app(),
                ID_MIN => minimize_foreground(),
                ID_QUIT => quit_foreground_app(),
                _ => {}
            }
            LRESULT(0)
        }
        m if m == WM_WIN_START => {
            crate::launchpad::toggle();
            LRESULT(0)
        }
        m if m == WM_WIN_LOCK => {
            nacre_platform::launch::run("rundll32.exe", "user32.dll,LockWorkStation");
            LRESULT(0)
        }
        m if m == prefs::WM_PREFS => {
            register(hwnd);
            sync_win_hook();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
