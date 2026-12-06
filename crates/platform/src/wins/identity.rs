use windows::core::GUID;
use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};

const FMT_AUMID: GUID = GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3);
const PKEY_RELAUNCH_CMD: PROPERTYKEY = PROPERTYKEY { fmtid: FMT_AUMID, pid: 2 };
const PKEY_RELAUNCH_ICON: PROPERTYKEY = PROPERTYKEY { fmtid: FMT_AUMID, pid: 3 };
const PKEY_RELAUNCH_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: FMT_AUMID, pid: 4 };
const PKEY_ID: PROPERTYKEY = PROPERTYKEY { fmtid: FMT_AUMID, pid: 5 };

pub struct WindowIdentity {
    pub aumid: Option<String>,
    pub relaunch_cmd: Option<String>,
    pub relaunch_icon: Option<String>,
    pub relaunch_name: Option<String>,
}

unsafe fn read_prop(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let mut pv = store.GetValue(key).ok()?;
    let s = PropVariantToStringAlloc(&pv).ok().and_then(|p| {
        let text = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        text
    });
    let _ = PropVariantClear(&mut pv);
    s.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

pub fn window_identity(hwnd: isize) -> Option<WindowIdentity> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(HWND(hwnd as *mut _)).ok()?;
        let aumid = read_prop(&store, &PKEY_AppUserModel_ID).or_else(|| read_prop(&store, &PKEY_ID));
        let relaunch_cmd = read_prop(&store, &PKEY_RELAUNCH_CMD);
        let relaunch_icon = read_prop(&store, &PKEY_RELAUNCH_ICON);
        let relaunch_name = read_prop(&store, &PKEY_RELAUNCH_NAME);
        Some(WindowIdentity { aumid, relaunch_cmd, relaunch_icon, relaunch_name })
    }
}

pub fn parse_profile_dir(cmd: &str) -> Option<String> {
    let lower = cmd.to_ascii_lowercase();
    let idx = lower.find("--profile-directory=")?;
    let rest = cmd[idx + "--profile-directory=".len()..].trim_start();
    let dir = if let Some(after) = rest.strip_prefix('"') {
        after.split('"').next().unwrap_or("")
    } else {
        rest.split_whitespace().next().unwrap_or("")
    };
    let dir = dir.trim();
    (!dir.is_empty()).then(|| dir.to_string())
}

pub fn aumid(hwnd: isize) -> Option<String> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(HWND(hwnd as *mut _)).ok()?;
        read_prop(&store, &PKEY_AppUserModel_ID)
    }
}

pub fn shell_path(aumid: &str) -> String {
    format!("shell:AppsFolder\\{aumid}")
}
