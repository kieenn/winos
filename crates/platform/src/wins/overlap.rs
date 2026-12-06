use std::ffi::c_void;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, IsZoomed, GWL_EXSTYLE, GWL_STYLE, WS_CAPTION, WS_EX_TOOLWINDOW,
};

const EDGE_SLACK: i32 = 2;

pub fn covers(r: (i32, i32, i32, i32), screen: (i32, i32)) -> bool {
    r.0 <= EDGE_SLACK && r.1 <= EDGE_SLACK && r.2 >= screen.0 - EDGE_SLACK && r.3 >= screen.1 - EDGE_SLACK
}

pub fn exceeds(r: (i32, i32, i32, i32), work: (i32, i32, i32, i32)) -> bool {
    r.0 < work.0 - EDGE_SLACK || r.1 < work.1 - EDGE_SLACK || r.2 > work.2 + EDGE_SLACK || r.3 > work.3 + EDGE_SLACK
}

pub fn is_fullscreen(frame: (i32, i32, i32, i32), screen: (i32, i32), work: (i32, i32, i32, i32), zoomed: bool, caption: bool) -> bool {
    covers(frame, screen) && (!zoomed || !caption || exceeds(frame, work))
}

fn work_area(h: HWND) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(m, &mut mi).as_bool().then(|| (mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Overlap {
    pub overlapped: bool,
    pub fullscreen: bool,
}

fn class_of(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

fn is_shell_class(c: &str) -> bool {
    matches!(
        c,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow" | "SimpleWindow"
    )
}

fn frame_rect(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut c_void, std::mem::size_of::<RECT>() as u32)
            .is_ok()
        {
            return Some(r);
        }
        GetWindowRect(h, &mut r).ok()?;
    }
    Some(r)
}

fn window_overlaps_dock(h: HWND, own_pid: u32, dock: (i32, i32, i32, i32), area: nacre_core::display::Area) -> Option<(bool, bool)> {
    let screen = area.size();
    unsafe {
        if h.0.is_null() || !IsWindow(Some(h)).as_bool() || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return None;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4).is_ok() && cloaked != 0 {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == 0 || pid == own_pid || is_shell_class(&class_of(h)) || super::focus::is_capture_tool(h.0 as isize) {
            return None;
        }
        if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        let mut r = frame_rect(h)?;
        r.left -= area.x;
        r.right -= area.x;
        r.top -= area.y;
        r.bottom -= area.y;
        let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        if cx < 0 || cy < 0 || cx >= screen.0 || cy >= screen.1 {
            return None;
        }
        let frame = (r.left, r.top, r.right, r.bottom);
        let zoomed = IsZoomed(h).as_bool();
        let caption = GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        let work = work_area(h).map(|w| (w.0 - area.x, w.1 - area.y, w.2 - area.x, w.3 - area.y)).unwrap_or((0, 0, screen.0, screen.1));
        let fullscreen = is_fullscreen(frame, screen, work, zoomed, caption);
        let hit = zoomed || (r.bottom > dock.1 && r.top < dock.3 && r.right > dock.0 && r.left < dock.2);
        Some((hit, fullscreen))
    }
}

pub fn evaluate(fg: isize, own_pid: u32, dock: (i32, i32, i32, i32), area: nacre_core::display::Area) -> Overlap {
    let dock_rel = (dock.0 - area.x, dock.1 - area.y, dock.2 - area.x, dock.3 - area.y);
    let fg_res = window_overlaps_dock(HWND(fg as *mut _), own_pid, dock_rel, area);
    let fullscreen = fg_res.is_some_and(|(_, fs)| fs || exclusive_fullscreen());
    if fullscreen {
        return Overlap { overlapped: true, fullscreen: true };
    }
    if fg_res.is_some_and(|(hit, _)| hit) {
        return Overlap { overlapped: true, fullscreen: false };
    }
    struct AnyCtx {
        own_pid: u32,
        dock_rel: (i32, i32, i32, i32),
        area: nacre_core::display::Area,
        hit: bool,
        fs: bool,
    }
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut AnyCtx);
        if let Some((hit, fs)) = window_overlaps_dock(h, ctx.own_pid, ctx.dock_rel, ctx.area) {
            ctx.hit |= hit;
            if fs {
                ctx.fs = true;
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut ctx = AnyCtx { own_pid, dock_rel, area, hit: false, fs: false };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut AnyCtx as isize));
    }
    Overlap { overlapped: ctx.hit || ctx.fs, fullscreen: ctx.fs }
}

fn exclusive_fullscreen() -> bool {
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
    unsafe { SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (i32, i32) = (1920, 1080);
    const FULL_WORK: (i32, i32, i32, i32) = (0, 0, 1920, 1080);
    const RESERVED_WORK: (i32, i32, i32, i32) = (0, 30, 1920, 1000);

    #[test]
    fn browser_fullscreen_one_pixel_short_counts() {
        assert!(is_fullscreen((0, 0, 1920, 1079), SCREEN, FULL_WORK, false, false));
    }

    #[test]
    fn fullscreen_from_maximized_without_title_bar_counts() {
        assert!(is_fullscreen((0, 0, 1920, 1080), SCREEN, FULL_WORK, true, false));
    }

    #[test]
    fn maximized_window_beyond_reserved_work_area_counts() {
        assert!(is_fullscreen((0, 0, 1920, 1080), SCREEN, RESERVED_WORK, true, true));
    }

    #[test]
    fn plain_maximized_window_is_not_fullscreen() {
        assert!(!is_fullscreen((0, 0, 1920, 1080), SCREEN, FULL_WORK, true, true));
        assert!(!is_fullscreen((0, 30, 1920, 1000), SCREEN, RESERVED_WORK, true, true));
    }

    #[test]
    fn small_window_is_not_fullscreen() {
        assert!(!is_fullscreen((100, 100, 900, 700), SCREEN, FULL_WORK, false, true));
    }
}
