use nacre_core::dock::items::Win;
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::{w, BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

const HIDDEN_EXES: &[&str] = &[
    "conhost.exe",
    "shellexperiencehost.exe",
    "searchhost.exe",
    "textinputhost.exe",
    "startmenuexperiencehost.exe",
    "systemsettingsbroker.exe",
];

const TRAY_SKIP_EXES: &[&str] = &[
    "explorer.exe",
    "svchost.exe",
    "dwm.exe",
    "csrss.exe",
    "sihost.exe",
    "ctfmon.exe",
    "taskhostw.exe",
    "runtimebroker.exe",
    "applicationframehost.exe",
    "systemsettings.exe",
    "msedgewebview2.exe",
    "crashpad_handler.exe",
    "widgets.exe",
    "widgetservice.exe",
    "winos.exe",
    "winos-guard.exe",
    "abra.exe",
    "abra-guard.exe",
];

fn reg_string(hkey: HKEY, value: &HSTRING) -> Option<String> {
    let mut bytes = 1024u32;
    let mut buf = vec![0u16; 512];
    let err = unsafe {
        RegGetValueW(
            hkey,
            None,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut bytes),
        )
    };
    if !err.is_ok() || bytes < 2 {
        return None;
    }
    let chars = (bytes as usize / 2).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..chars]).trim_end_matches('\0').trim().to_string())
}

struct TrayReg {
    by_exe: HashMap<String, String>,
    aumids: Vec<(String, String)>,
}

fn registered_tray_apps() -> TrayReg {
    let mut reg = TrayReg { by_exe: HashMap::new(), aumids: Vec::new() };
    let mut root = HKEY::default();
    if !unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!("Control Panel\\NotifyIconSettings"), Some(0), KEY_READ, &mut root) }.is_ok() {
        return reg;
    }
    for idx in 0..256u32 {
        let mut name_buf = [0u16; 256];
        let mut name_len = name_buf.len() as u32;
        if !unsafe { RegEnumKeyExW(root, idx, Some(PWSTR(name_buf.as_mut_ptr())), &mut name_len, None, None, None, None) }.is_ok() {
            break;
        }
        let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let mut sub = HKEY::default();
        if !unsafe { RegOpenKeyExW(root, &HSTRING::from(sub_name), Some(0), KEY_READ, &mut sub) }.is_ok() {
            continue;
        }
        if let Some(exe) = reg_string(sub, &HSTRING::from("ExecutablePath")) {
            let tip = reg_string(sub, &HSTRING::from("InitialTooltip")).unwrap_or_default();
            let clean_tip = tip.lines().next().unwrap_or("").trim().to_string();
            let file = exe.rsplit(['\\', '/']).next().unwrap_or("").trim().trim_matches('"').to_ascii_lowercase();
            if file.ends_with(".exe") {
                if !HIDDEN_EXES.contains(&file.as_str()) && !TRAY_SKIP_EXES.contains(&file.as_str()) {
                    let entry = reg.by_exe.entry(file).or_insert_with(String::new);
                    if entry.is_empty() && !clean_tip.is_empty() {
                        *entry = clean_tip;
                    }
                }
            } else if !exe.is_empty() {
                if let Some((pkg, _)) = exe.split_once('!') {
                    let pkg = pkg.to_ascii_lowercase();
                    if !pkg.is_empty() {
                        reg.aumids.push((pkg, clean_tip));
                    }
                }
            }
        }
        unsafe {
            let _ = RegCloseKey(sub);
        }
    }
    unsafe {
        let _ = RegCloseKey(root);
    }
    reg
}

fn pid_hwnd_map(own_pid: u32) -> HashMap<u32, isize> {
    struct MapState {
        own_pid: u32,
        map: HashMap<u32, (bool, isize)>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let st = &mut *(lp.0 as *mut MapState);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == st.own_pid {
            return BOOL(1);
        }
        let vis = IsWindowVisible(hwnd).as_bool();
        st.map
            .entry(pid)
            .and_modify(|e| {
                if vis && !e.0 {
                    *e = (true, hwnd.0 as isize);
                }
            })
            .or_insert((vis, hwnd.0 as isize));
        BOOL(1)
    }
    let mut st = MapState { own_pid, map: HashMap::new() };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut st as *mut MapState as isize));
    }
    st.map.into_iter().map(|(pid, (_, h))| (pid, h)).collect()
}

/// Returns `(hwnd, display_name, exe_path)` for all currently running Windows System Tray apps
/// by scanning running processes (including message-only processes) against HKCU NotifyIconSettings.
pub fn tray_apps(own_pid: u32) -> Vec<(isize, String, String)> {
    let reg = registered_tray_apps();
    let hwnds = pid_hwnd_map(own_pid);
    let mut out: Vec<(isize, String, String)> = Vec::new();
    let mut seen_exes: Vec<String> = Vec::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return out;
    };
    let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut ok = unsafe { Process32FirstW(snap, &mut pe).is_ok() };
    while ok {
        let pid = pe.th32ProcessID;
        if pid > 4 && pid != own_pid {
            let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
            let file = String::from_utf16_lossy(&pe.szExeFile[..end]).to_ascii_lowercase();
            if !file.is_empty() && !HIDDEN_EXES.contains(&file.as_str()) && !TRAY_SKIP_EXES.contains(&file.as_str()) {
                let direct_tip = reg.by_exe.get(&file);
                if direct_tip.is_some() || !reg.aumids.is_empty() || reg.by_exe.is_empty() {
                    if let Some(path) = exe_path_of_pid(pid) {
                        let lower = path.to_ascii_lowercase();
                        let aumid_tip = if direct_tip.is_none() {
                            reg.aumids
                                .iter()
                                .find(|(pkg, _)| {
                                    let prefix = pkg.split('_').next().unwrap_or(pkg.as_str());
                                    !prefix.is_empty() && lower.contains(prefix)
                                })
                                .map(|(_, t)| t)
                        } else {
                            None
                        };
                        let matched = direct_tip.is_some()
                            || aumid_tip.is_some()
                            || (reg.by_exe.is_empty() && reg.aumids.is_empty() && !lower.contains("\\windows\\system32\\"));
                        if matched && !seen_exes.iter().any(|p| p == &lower) {
                            seen_exes.push(lower);
                            let tip = direct_tip.or(aumid_tip).filter(|s| !s.is_empty()).cloned();
                            let stem = path.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe").trim_end_matches(".EXE");
                            let name = tip.unwrap_or_else(|| if stem.is_empty() { file } else { stem.to_string() });
                            let hwnd = hwnds.get(&pid).copied().unwrap_or(0);
                            out.push((hwnd, name, path));
                        }
                    }
                }
            }
        }
        ok = unsafe { Process32NextW(snap, &mut pe).is_ok() };
    }
    unsafe {
        let _ = CloseHandle(snap);
    }
    out.sort_by(|a, b| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()));
    out.truncate(24);
    out
}

fn text_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn exe_path_of_pid(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

pub fn exe_path_of_running(name: &str) -> Option<String> {
    struct Find {
        name: String,
        found: Option<String>,
        seen: Vec<u32>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let f = &mut *(lp.0 as *mut Find);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || f.seen.contains(&pid) {
            return BOOL(1);
        }
        f.seen.push(pid);
        if let Some(path) = exe_path_of_pid(pid) {
            let file = path.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
            if file == f.name {
                f.found = Some(path);
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut f = Find { name: name.to_ascii_lowercase(), found: None, seen: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut f as *mut Find as isize));
    }
    f.found
}

pub fn cloaked(hwnd: isize) -> bool {
    is_cloaked(HWND(hwnd as *mut _))
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4).is_ok() && cloaked != 0
    }
}

struct Ctx {
    own_pid: u32,
    out: Vec<Win>,
}

unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut Ctx);
    if !IsWindowVisible(hwnd).as_bool() || is_cloaked(hwnd) {
        return BOOL(1);
    }
    let title = text_of(hwnd);
    if title.is_empty() || title == "Program Manager" {
        return BOOL(1);
    }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let app_window = ex & WS_EX_APPWINDOW.0 != 0;
    if ex & WS_EX_TOOLWINDOW.0 != 0 && !app_window {
        return BOOL(1);
    }
    if !app_window {
        if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
            if !owner.0.is_null() && IsWindowVisible(owner).as_bool() {
                return BOOL(1);
            }
        }
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == ctx.own_pid {
        return BOOL(1);
    }
    let Some(path) = exe_path_of_pid(pid) else { return BOOL(1) };
    let lower = path.to_lowercase();
    let file = lower.rsplit('\\').next().unwrap_or("");
    if HIDDEN_EXES.contains(&file) {
        return BOOL(1);
    }
    let class = class_of(hwnd);
    if file == "explorer.exe" && class != "CabinetWClass" && class != "ExploreWClass" {
        return BOOL(1);
    }
    let mut path = path;
    let mut custom_name: Option<String> = None;
    if file == "applicationframehost.exe" {
        if class != "ApplicationFrameWindow" {
            return BOOL(1);
        }
        path = match super::identity::aumid(hwnd.0 as isize) {
            Some(id) => super::identity::shell_path(&id),
            None => format!("{path}?{title}"),
        };
    } else if matches!(file, "chrome.exe" | "msedge.exe" | "brave.exe") {
        if let Some((dir, disp)) = browser_profile_for_hwnd(hwnd.0 as isize, &path) {
            let browser_short = match file {
                "chrome.exe" => "Chrome",
                "msedge.exe" => "Edge",
                _ => "Brave",
            };
            let prof_label = disp.or_else(|| {
                browser_profiles(&path)
                    .into_iter()
                    .find(|(d, _)| d.eq_ignore_ascii_case(&dir))
                    .map(|(_, n)| format!("{n} - {browser_short}"))
            });
            if !dir.eq_ignore_ascii_case("Default") {
                path = format!("{path}?--profile-directory=\"{dir}\"");
                custom_name = Some(prof_label.unwrap_or_else(|| format!("{dir} - {browser_short}")));
            } else {
                custom_name = prof_label;
            }
        }
    }
    let name = custom_name.unwrap_or_else(|| super::names::friendly(&path));
    ctx.out.push(Win { hwnd: hwnd.0 as isize, path, title, name });
    BOOL(1)
}

pub fn list(own_pid: u32) -> Vec<Win> {
    let mut ctx = Ctx { own_pid, out: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.out
}

fn json_str_at(s: &str, mut i: usize) -> Option<(String, usize)> {
    let b = s.as_bytes();
    if b.get(i).copied() != Some(b'"') {
        return None;
    }
    i += 1;
    let mut out = String::new();
    while i < b.len() {
        let c = b[i];
        if c == b'\\' && i + 1 < b.len() {
            match b[i + 1] {
                b'n' => {
                    out.push('\n');
                    i += 2;
                }
                b't' => {
                    out.push('\t');
                    i += 2;
                }
                b'u' => {
                    if let Some(hex) = s.get(i + 2..i + 6) {
                        if let Ok(cp) = u16::from_str_radix(hex, 16) {
                            if let Some(ch) = char::from_u32(cp as u32) {
                                out.push(ch);
                            }
                        }
                        i += 6;
                    } else {
                        i += 2;
                    }
                }
                _ => {
                    if let Some(ch) = s[i + 1..].chars().next() {
                        out.push(ch);
                        i += 1 + ch.len_utf8();
                    } else {
                        i += 1;
                    }
                }
            }
        } else if c == b'"' {
            return Some((out, i + 1));
        } else {
            let ch = s[i..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    None
}

fn json_obj_end(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = open;
    let mut depth = 0i32;
    while i < b.len() {
        match b[i] {
            b'"' => {
                let (_, next) = json_str_at(s, i)?;
                i = next;
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn json_field_str(obj: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let mut pos = 0usize;
    while let Some(hit) = obj[pos..].find(&pat) {
        let mut i = pos + hit + pat.len();
        let b = obj.as_bytes();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i).copied() == Some(b':') {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if let Some((val, _)) = json_str_at(obj, i) {
                return Some(val);
            }
        }
        pos += hit + pat.len();
    }
    None
}

pub fn browser_exe(exe_path: &str, app_name: &str) -> Option<String> {
    let clean = exe_path.split('?').next().unwrap_or(exe_path).trim();
    let lower = clean.to_ascii_lowercase();
    if lower.ends_with("chrome.exe") || lower.ends_with("msedge.exe") || lower.ends_with("brave.exe") {
        return Some(clean.to_string());
    }
    let name_l = app_name.to_ascii_lowercase();
    let target = if lower.contains("chrome") || name_l.contains("chrome") {
        ("chrome.exe", &[
            r"Google\Chrome\Application\chrome.exe",
        ][..])
    } else if lower.contains("msedge") || name_l == "microsoft edge" {
        ("msedge.exe", &[
            r"Microsoft\Edge\Application\msedge.exe",
        ][..])
    } else if lower.contains("brave") || name_l.contains("brave") {
        ("brave.exe", &[
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
        ][..])
    } else {
        return None;
    };
    if let Some(p) = exe_path_of_running(target.0) {
        return Some(p);
    }
    for var in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
        if let Ok(base) = std::env::var(var) {
            for rel in target.1 {
                let p = std::path::Path::new(&base).join(rel);
                if p.is_file() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
    }
    None
}

fn browser_profile_for_hwnd(hwnd: isize, exe: &str) -> Option<(String, Option<String>)> {
    let id = super::identity::window_identity(hwnd)?;
    let display = id.relaunch_name.filter(|s| !s.is_empty() && !s.starts_with('@'));
    if let Some(dir) = id.relaunch_cmd.as_deref().and_then(super::identity::parse_profile_dir) {
        return Some((dir, display));
    }
    if let Some(aumid) = id.aumid.as_deref() {
        let lower = aumid.to_ascii_lowercase();
        if let Some(at) = lower.find(".userdata.") {
            let seg = aumid[at + ".userdata.".len()..].trim().trim_end_matches('.');
            if !seg.is_empty() {
                let norm = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
                let seg_n = norm(seg);
                let matched = browser_profiles(exe)
                    .into_iter()
                    .find(|(d, _)| norm(d) == seg_n)
                    .map(|(d, _)| d);
                return Some((matched.unwrap_or_else(|| seg.to_string()), display));
            }
        }
    }
    None
}

/// Reads browser profiles (`(profile_directory, display_name)`) from Chrome / Edge / Brave `Local State`.
pub fn browser_profiles(exe_path: &str) -> Vec<(String, String)> {
    let clean = exe_path.split('?').next().unwrap_or(exe_path).trim();
    let file = clean.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
    let rel = if file == "chrome.exe" || file.contains("chrome") {
        "Google\\Chrome\\User Data\\Local State"
    } else if file == "msedge.exe" || file.contains("msedge") {
        "Microsoft\\Edge\\User Data\\Local State"
    } else if file == "brave.exe" || file.contains("brave") {
        "BraveSoftware\\Brave-Browser\\User Data\\Local State"
    } else {
        return Vec::new();
    };
    let Ok(local) = std::env::var("LOCALAPPDATA") else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(std::path::Path::new(&local).join(rel)) else { return Vec::new() };
    let Some(pos) = text.find("\"info_cache\"") else { return Vec::new() };
    let Some(rel_open) = text[pos..].find('{') else { return Vec::new() };
    let open = pos + rel_open;
    let Some(end) = json_obj_end(&text, open) else { return Vec::new() };
    let block = &text[open + 1..end - 1];

    let mut out = Vec::new();
    let b = block.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
        if i >= b.len() || b[i] != b'"' {
            break;
        }
        let Some((dir, next)) = json_str_at(block, i) else { break };
        i = next;
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b':') {
            i += 1;
        }
        if b.get(i).copied() != Some(b'{') {
            break;
        }
        let Some(obj_end) = json_obj_end(block, i) else { break };
        let obj = &block[i..obj_end];
        let name = json_field_str(obj, "name")
            .filter(|s| !s.trim().is_empty())
            .or_else(|| json_field_str(obj, "gaia_name").filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| dir.clone());
        out.push((dir, name));
        i = obj_end;
    }
    out.sort_by(|a, b| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()));
    out
}
