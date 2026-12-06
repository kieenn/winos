use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FlashWindow, GetAncestor, GetForegroundWindow, IsIconic, IsWindow, IsWindowVisible,
    PostMessageW, SetForegroundWindow, ShowWindow, GA_ROOTOWNER, SW_MINIMIZE, SW_RESTORE, SW_SHOW, WM_CLOSE,
};

pub fn is_flyout_host(exe: &str) -> bool {
    exe.rsplit(['\\', '/']).next().is_some_and(|n| n.eq_ignore_ascii_case("ShellExperienceHost.exe"))
}

pub fn is_capture_tool(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let mut pid = 0u32;
    let mut cls = [0u16; 96];
    let n = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid));
        windows::Win32::UI::WindowsAndMessaging::GetClassNameW(HWND(hwnd as *mut _), &mut cls)
    };
    let class_name = String::from_utf16_lossy(&cls[..n.max(0) as usize]).to_ascii_lowercase();
    if class_name.contains("clipping")
        || class_name.contains("screencapture")
        || class_name.contains("lightshot")
        || class_name.contains("greenshot")
        || class_name.contains("snipaste")
    {
        return true;
    }
    if pid == 0 {
        return false;
    }
    let Some(path) = super::enumerate::exe_path_of_pid(pid) else {
        return false;
    };
    let name = path.rsplit(['\\', '/']).next().unwrap_or("");
    matches!(
        name.to_ascii_lowercase().as_str(),
        "screenclippinghost.exe"
            | "snippingtool.exe"
            | "sharex.exe"
            | "lightshot.exe"
            | "greenshot.exe"
            | "flameshot.exe"
            | "pixpin.exe"
            | "snipaste.exe"
            | "picpick.exe"
            | "fscapture.exe"
            | "faststonecapture.exe"
            | "screenpresso.exe"
    )
}

/// Returns true when `hwnd` belongs to an auto-dismissing launcher or system flyout
/// that should not be parked, animated, or covered by topmost Z-order raises.
pub fn is_external_launcher(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let mut pid = 0u32;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid));
    }
    if pid == 0 {
        return false;
    }
    let Some(path) = super::enumerate::exe_path_of_pid(pid) else {
        return false;
    };
    let name = path.rsplit(['\\', '/']).next().unwrap_or("");
    matches!(
        name.to_ascii_lowercase().as_str(),
        "flow.launcher.exe"
            | "powertoys.powerlauncher.exe"
            | "listary.exe"
            | "everything.exe"
            | "raycast.exe"
            | "utools.exe"
            | "wox.exe"
            | "keypirinha-x64.exe"
            | "shellexperiencehost.exe"
            | "searchhost.exe"
            | "startmenuexperiencehost.exe"
    )
}

pub fn shell_flyout_in_front() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(fg, Some(&mut pid));
        pid != 0 && super::enumerate::exe_path_of_pid(pid).is_some_and(|p| is_flyout_host(&p))
    }
}

pub fn dismiss_shell_flyout() -> bool {
    if shell_flyout_in_front() {
        crate::keys::chord(&[0x1B]);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_windows_flyout_host_counts() {
        assert!(is_flyout_host(r"C:\Windows\SystemApps\ShellExperienceHost_cw5n1h2txyewy\ShellExperienceHost.exe"));
        assert!(is_flyout_host("shellexperiencehost.exe"));
        assert!(!is_flyout_host(r"C:\Windows\explorer.exe"));
        assert!(!is_flyout_host(r"C:\Tools\NotShellExperienceHost.exe"));
        assert!(!is_flyout_host(""));
    }
}

fn h(x: isize) -> HWND {
    HWND(x as *mut _)
}

pub fn is_alive(hwnd: isize) -> bool {
    unsafe { IsWindow(Some(h(hwnd))).as_bool() }
}

pub fn title(hwnd: isize) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(h(hwnd), &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn is_minimized(hwnd: isize) -> bool {
    unsafe { IsIconic(h(hwnd)).as_bool() }
}

pub fn foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn activate(target: isize, dock: isize) -> bool {
    unsafe {
        let hwnd = h(target);
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }

        let mut fg = GetForegroundWindow();
        if fg.0 as isize == dock {
            if let Some(last) = super::tracker::last_focused_except(dock, is_alive) {
                fg = h(last);
            }
        }
        let is_front = fg == hwnd || GetAncestor(fg, GA_ROOTOWNER) == hwnd;
        if is_front && IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            return IsIconic(hwnd).as_bool();
        }

        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
            return true;
        }
        let _ = BringWindowToTop(hwnd);
        if GetForegroundWindow() == hwnd || (SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd) {
            return true;
        }
        let _ = FlashWindow(hwnd, true);
        false
    }
}

pub fn request_close(hwnd: isize) {
    unsafe {
        let _ = PostMessageW(Some(h(hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

pub fn minimize(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(h(hwnd), SW_MINIMIZE);
    }
}

pub fn restore(hwnd: isize) {
    unsafe {
        if IsIconic(h(hwnd)).as_bool() {
            let _ = ShowWindow(h(hwnd), SW_RESTORE);
        } else {
            let _ = ShowWindow(h(hwnd), SW_SHOW);
        }
    }
}

pub fn force_quit_by_path(path: &str) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    if path.is_empty() {
        return;
    }
    let clean_path = path.split('?').next().unwrap_or(path);
    if clean_path.is_empty() || clean_path.to_ascii_lowercase().starts_with("shell:") {
        return;
    }
    let self_pid = std::process::id();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return;
    };
    let mut pe = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut ok = unsafe { Process32FirstW(snap, &mut pe).is_ok() };
    while ok {
        let pid = pe.th32ProcessID;
        if pid != 0 && pid != self_pid {
            if super::enumerate::exe_path_of_pid(pid).is_some_and(|p| p.eq_ignore_ascii_case(clean_path)) {
                unsafe {
                    if let Ok(proc) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                        let _ = TerminateProcess(proc, 1);
                        let _ = CloseHandle(proc);
                    }
                }
            }
        }
        ok = unsafe { Process32NextW(snap, &mut pe).is_ok() };
    }
    unsafe {
        let _ = CloseHandle(snap);
    }
}

pub fn force_quit(hwnd: isize) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h(hwnd), Some(&mut pid));
        if pid != 0 && pid != std::process::id() {
            if let Ok(proc) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(proc, 1);
                let _ = CloseHandle(proc);
            }
        }
    }
}

pub fn force_foreground(target: isize) -> bool {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_MENU};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    unsafe {
        let hwnd = h(target);
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if GetForegroundWindow() == hwnd {
            return true;
        }
        let fg = GetForegroundWindow();
        let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(fg, None));
        let attached = other != 0 && other != me && AttachThreadInput(me, other, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let mut ok = SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd;
        if attached {
            let _ = AttachThreadInput(me, other, false);
        }
        if !ok {
            keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            let _ = BringWindowToTop(hwnd);
            ok = SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd;
        }
        if !ok {
            let _ = FlashWindow(hwnd, true);
        }
        ok
    }
}
