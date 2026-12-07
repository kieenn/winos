#![windows_subsystem = "windows"]

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, MessageBoxW, ShowWindow, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION,
    MB_OK, MB_YESNO, SW_SHOW,
};

mod payload {
    include!(concat!(env!("OUT_DIR"), "/payload.rs"));
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const UNINSTALL_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\WinOS");
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

fn msg_box(text: &str, title: &str, flags: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE) -> i32 {
    let t = HSTRING::from(text);
    let cap = HSTRING::from(title);
    unsafe { MessageBoxW(None, &t, &cap, flags).0 }
}

fn install_dir() -> Result<PathBuf, String> {
    let local = std::env::var("LOCALAPPDATA").map_err(|_| "LOCALAPPDATA not found".to_string())?;
    Ok(PathBuf::from(local).join("Programs").join("WinOS"))
}

fn stop_running() {
    let _ = Command::new("taskkill.exe")
        .args(["/F", "/IM", "winos-guard.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    std::thread::sleep(std::time::Duration::from_millis(150));
    let _ = Command::new("taskkill.exe")
        .args(["/F", "/IM", "winos.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    std::thread::sleep(std::time::Duration::from_millis(500));
}

fn config_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("WinOS"))
}

fn restore_taskbar() {
    if let Some(cfg) = config_dir() {
        let _ = nacre_platform::shell::taskbar::recover_leftover(&cfg.join("taskbar_hidden.flag"));
        let _ = nacre_platform::cursors::recover_leftover(&cfg.join("cursors_replaced.flag"));
    }
    unsafe {
        for cls in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            if let Ok(h) = FindWindowW(cls, None) {
                if !h.0.is_null() {
                    let _ = ShowWindow(h, SW_SHOW);
                }
            }
        }
    }
}

fn create_shortcuts(target_exe: &Path, work_dir: &Path) {
    let target = target_exe.display().to_string().replace('\'', "''");
    let work = work_dir.display().to_string().replace('\'', "''");
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         foreach ($dir in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {{ \
           if ($dir) {{ \
             $s = $ws.CreateShortcut((Join-Path $dir 'WinOS.lnk')); \
             $s.TargetPath = '{target}'; \
             $s.WorkingDirectory = '{work}'; \
             $s.IconLocation = '{target},0'; \
             $s.Save(); \
           }} \
         }}"
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

fn remove_shortcuts() {
    let script = "foreach ($dir in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) { \
                  if ($dir) { $p = Join-Path $dir 'WinOS.lnk'; if (Test-Path $p) { Remove-Item $p -Force } } }";
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

fn reg_set_sz(hkey: HKEY, name: PCWSTR, val: &str) -> Result<(), String> {
    let wide: Vec<u16> = val.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    let rc = unsafe { RegSetValueExW(hkey, name, Some(0), REG_SZ, Some(bytes)) };
    if rc.is_err() { Err(format!("RegSetValueExW failed: {rc:?}")) } else { Ok(()) }
}

fn reg_set_dword(hkey: HKEY, name: PCWSTR, val: u32) -> Result<(), String> {
    let bytes = val.to_le_bytes();
    let rc = unsafe { RegSetValueExW(hkey, name, Some(0), REG_DWORD, Some(&bytes)) };
    if rc.is_err() { Err(format!("RegSetValueExW failed: {rc:?}")) } else { Ok(()) }
}

fn register_uninstall(dir: &Path, app_exe: &Path, uninst_exe: &Path, size_kb: u32) -> Result<(), String> {
    let mut hkey = HKEY::default();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            UNINSTALL_KEY,
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if rc.is_err() {
        return Err(format!("Cannot create Uninstall key: {rc:?}"));
    }
    let res = (|| {
        reg_set_sz(hkey, w!("DisplayName"), "WinOS")?;
        reg_set_sz(hkey, w!("DisplayVersion"), env!("CARGO_PKG_VERSION"))?;
        reg_set_sz(hkey, w!("Publisher"), "Mai Nguyen Trung Kien")?;
        reg_set_sz(hkey, w!("Contact"), "kien.mai@oppo-aed.vn")?;
        reg_set_sz(hkey, w!("DisplayIcon"), &format!("{},0", app_exe.display()))?;
        reg_set_sz(hkey, w!("InstallLocation"), &dir.display().to_string())?;
        reg_set_sz(hkey, w!("UninstallString"), &format!("\"{}\" --uninstall", uninst_exe.display()))?;
        reg_set_sz(hkey, w!("QuietUninstallString"), &format!("\"{}\" --uninstall --quiet", uninst_exe.display()))?;
        reg_set_dword(hkey, w!("NoModify"), 1)?;
        reg_set_dword(hkey, w!("NoRepair"), 1)?;
        reg_set_dword(hkey, w!("EstimatedSize"), size_kb)?;
        Ok(())
    })();
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    res
}

fn write_retry(path: &Path, bytes: &[u8]) -> Result<(), String> {
    for i in 0..10 {
        match std::fs::write(path, bytes) {
            Ok(()) => return Ok(()),
            Err(e) if i < 9 => {
                let _ = e;
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            Err(e) => return Err(format!("Failed writing {}: {e}", path.display())),
        }
    }
    unreachable!()
}

fn copy_retry(src: &Path, dst: &Path) -> Result<(), String> {
    for i in 0..10 {
        match std::fs::copy(src, dst) {
            Ok(_) => return Ok(()),
            Err(e) if i < 9 => {
                let _ = e;
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            Err(e) => return Err(format!("Failed writing {}: {e}", dst.display())),
        }
    }
    unreachable!()
}

fn install() -> Result<(), String> {
    if payload::APP_BYTES.is_empty() || payload::GUARD_BYTES.is_empty() {
        return Err("Installer payload is empty. Build winos and winos-guard in release mode first.".into());
    }
    let dir = install_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;

    stop_running();

    let app_exe = dir.join("winos.exe");
    let guard_exe = dir.join("winos-guard.exe");
    let uninst_exe = dir.join("uninstall.exe");

    write_retry(&app_exe, payload::APP_BYTES)?;
    write_retry(&guard_exe, payload::GUARD_BYTES)?;

    let fonts_dir = dir.join("fonts");
    std::fs::create_dir_all(&fonts_dir).map_err(|e| format!("Cannot create {}: {e}", fonts_dir.display()))?;
    let mut font_bytes = 0usize;
    for (name, bytes) in payload::FONTS {
        write_retry(&fonts_dir.join(name), bytes)?;
        font_bytes += bytes.len();
    }

    let self_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let same_path = self_exe.to_string_lossy().eq_ignore_ascii_case(&uninst_exe.to_string_lossy());
    if !same_path {
        copy_retry(&self_exe, &uninst_exe)?;
    }

    create_shortcuts(&app_exe, &dir);
    let size_kb = ((payload::APP_BYTES.len() + payload::GUARD_BYTES.len() + font_bytes) / 1024) as u32;
    register_uninstall(&dir, &app_exe, &uninst_exe, size_kb)?;

    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let base_flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
    let spawn_app = |flags: u32| {
        Command::new(&app_exe)
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    spawn_app(base_flags | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| spawn_app(base_flags))
        .map_err(|e| format!("Installed, but failed to launch WinOS: {e}"))?;

    Ok(())
}

fn uninstall(quiet: bool) -> Result<(), String> {
    if !quiet {
        let ans = msg_box(
            "Are you sure you want to uninstall WinOS?",
            "Uninstall WinOS",
            MB_YESNO | MB_ICONQUESTION,
        );
        if ans != IDYES.0 {
            return Ok(());
        }
    }

    stop_running();
    restore_taskbar();

    let _ = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", "WinOS Autostart", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, Some(0), KEY_SET_VALUE, &mut hkey).is_ok() {
            let _ = RegDeleteValueW(hkey, w!("WinOS"));
            let _ = RegCloseKey(hkey);
        }
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL_KEY);
    }

    remove_shortcuts();

    if !quiet {
        msg_box("WinOS has been uninstalled.", "Uninstall WinOS", MB_OK | MB_ICONINFORMATION);
    }

    if let Ok(dir) = install_dir() {
        let _ = std::fs::remove_file(dir.join("winos.exe"));
        let _ = std::fs::remove_file(dir.join("winos-guard.exe"));
        let _ = std::fs::remove_dir_all(dir.join("fonts"));
        let cmd = format!("ping 127.0.0.1 -n 2 > nul & rmdir /S /Q \"{}\"", dir.display());
        let _ = Command::new("cmd.exe")
            .args(["/C", &cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let is_uninst = args.iter().any(|a| a.eq_ignore_ascii_case("--uninstall"));
    let quiet = args.iter().any(|a| a.eq_ignore_ascii_case("--quiet") || a.eq_ignore_ascii_case("/silent"));
    let res = if is_uninst { uninstall(quiet) } else { install() };
    if let Err(e) = res {
        if !quiet {
            msg_box(&e, "WinOS Setup", MB_OK | MB_ICONERROR);
        }
        std::process::exit(1);
    }
}
