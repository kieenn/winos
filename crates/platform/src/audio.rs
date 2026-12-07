use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eConsole, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};

const EVENT_CTX: windows::core::GUID = windows::core::GUID::from_u128(0x6d616377_696e_4f53_9a7c_57696e4f5356);

fn is_our_context(ctx: &windows::core::GUID) -> bool {
    *ctx == EVENT_CTX
}

static LEVEL: AtomicU32 = AtomicU32::new(0);
static MUTED: AtomicBool = AtomicBool::new(false);
static AVAILABLE: AtomicBool = AtomicBool::new(false);
static NAME: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static DEVICES: std::sync::Mutex<Vec<OutputDevice>> = std::sync::Mutex::new(Vec::new());

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputDevice {
    pub id: String,
    pub name: String,
    pub active: bool,
}

pub fn outputs() -> Vec<OutputDevice> {
    DEVICES.lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn output_name() -> String {
    NAME.lock().map(|g| g.clone()).unwrap_or_default()
}

fn read_id(device: &windows::Win32::Media::Audio::IMMDevice) -> Option<String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    unsafe {
        let p = device.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|t| !t.is_empty())
    }
}

fn refresh_outputs(enumerator: &IMMDeviceEnumerator, default_id: Option<&str>) {
    let mut out = Vec::new();
    unsafe {
        if let Ok(col) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE(1)) {
            let count = col.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = col.Item(i) else { continue };
                let Some(id) = read_id(&dev) else { continue };
                let name = read_name(&dev).unwrap_or_else(|| "Audio Output".to_string());
                let active = default_id.is_some_and(|d| d.eq_ignore_ascii_case(&id));
                out.push(OutputDevice { id, name, active });
            }
        }
    }
    out.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    if let Ok(mut g) = DEVICES.lock() {
        *g = out;
    }
}

unsafe fn set_default_endpoint(id: &str) -> bool {
    use std::ffi::c_void;
    use windows::core::{GUID, HRESULT, Interface, IUnknown};
    const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    #[repr(C)]
    struct PolicyConfigVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        _pad: [usize; 10],
        set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, u32) -> HRESULT,
    }
    let Ok(unk) = CoCreateInstance::<_, IUnknown>(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL) else {
        return false;
    };
    let raw = unk.as_raw();
    let mut pc: *mut c_void = std::ptr::null_mut();
    let vtbl = *(raw as *const *const PolicyConfigVtbl);
    if ((*vtbl).query_interface)(raw, &IID_POLICY_CONFIG, &mut pc).is_err() || pc.is_null() {
        return false;
    }
    let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    let pc_vtbl = *(pc as *const *const PolicyConfigVtbl);
    let mut ok = true;
    for role in [0u32, 1, 2] {
        if ((*pc_vtbl).set_default_endpoint)(pc, PCWSTR(wide.as_ptr()), role).is_err() {
            ok = false;
        }
    }
    ((*pc_vtbl).release)(pc);
    ok
}

fn read_name(device: &windows::Win32::Media::Audio::IMMDevice) -> Option<String> {
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
    use windows::Win32::System::Com::{CoTaskMemFree, STGM_READ};
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    const KEY: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    unsafe {
        let store: IPropertyStore = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut pv = store.GetValue(&KEY).ok()?;
        let s = PropVariantToStringAlloc(&pv).ok().and_then(|p| {
            let t = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            t
        });
        let _ = PropVariantClear(&mut pv);
        s.filter(|t| !t.is_empty())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
    pub available: bool,
}

pub fn latest() -> Volume {
    Volume {
        level: f32::from_bits(LEVEL.load(Ordering::Relaxed)),
        muted: MUTED.load(Ordering::Relaxed),
        available: AVAILABLE.load(Ordering::Relaxed),
    }
}

pub enum Cmd {
    SetLevel(f32),
    SetMuted(bool),
    ToggleMute,
    SetDefault(String),
    Refresh,
}

pub struct Audio {
    pub commands: Sender<Cmd>,
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolCb {
    notify: Box<dyn Fn(bool) + Send + Sync>,
}

impl IAudioEndpointVolumeCallback_Impl for VolCb_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if !pnotify.is_null() {
            let d = unsafe { &*pnotify };
            LEVEL.store(d.fMasterVolume.to_bits(), Ordering::Relaxed);
            MUTED.store(d.bMuted.as_bool(), Ordering::Relaxed);
            (self.notify)(is_our_context(&d.guidEventContext));
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DevCb {
    tx: Sender<Cmd>,
}

impl IMMNotificationClient_Impl for DevCb_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        let _ = self.tx.send(Cmd::Refresh);
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.tx.send(Cmd::Refresh);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.tx.send(Cmd::Refresh);
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> windows::core::Result<()> {
        if flow == eRender && role == eConsole {
            let _ = self.tx.send(Cmd::Refresh);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

struct Attached {
    ep: IAudioEndpointVolume,
    cb: IAudioEndpointVolumeCallback,
}

impl Drop for Attached {
    fn drop(&mut self) {
        unsafe {
            let _ = self.ep.UnregisterControlChangeNotify(&self.cb);
        }
    }
}

fn attach(enumerator: &IMMDeviceEnumerator, notify: &std::sync::Arc<dyn Fn(bool) + Send + Sync>) -> Option<Attached> {
    unsafe {
        let default_dev = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok();
        let default_id = default_dev.as_ref().and_then(read_id);
        refresh_outputs(enumerator, default_id.as_deref());
        let Some(device) = default_dev else {
            if let Ok(mut g) = NAME.lock() {
                g.clear();
            }
            return None;
        };
        if let (Some(n), Ok(mut g)) = (read_name(&device), NAME.lock()) {
            *g = n;
        }
        let ep: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        let n = notify.clone();
        let cb: IAudioEndpointVolumeCallback = VolCb { notify: Box::new(move |ours| n(ours)) }.into();
        ep.RegisterControlChangeNotify(&cb).ok()?;
        if let Ok(v) = ep.GetMasterVolumeLevelScalar() {
            LEVEL.store(v.to_bits(), Ordering::Relaxed);
        }
        if let Ok(m) = ep.GetMute() {
            MUTED.store(m.as_bool(), Ordering::Relaxed);
        }
        Some(Attached { ep, cb })
    }
}

pub fn spawn(notify: impl Fn(bool) + Send + Sync + 'static) -> Audio {
    let (tx, rx) = channel::<Cmd>();
    let tx_dev = tx.clone();
    let notify: std::sync::Arc<dyn Fn(bool) + Send + Sync> = std::sync::Arc::new(notify);
    std::thread::spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            crate::log::line("audio", "enumerator gagal");
            if com {
                CoUninitialize();
            }
            return;
        };
        let dev_cb: IMMNotificationClient = DevCb { tx: tx_dev }.into();
        let _ = enumerator.RegisterEndpointNotificationCallback(&dev_cb);
        let mut at = attach(&enumerator, &notify);
        AVAILABLE.store(at.is_some(), Ordering::Relaxed);
        notify(false);
        while let Ok(cmd) = rx.recv() {
            match cmd {
                Cmd::Refresh => {
                    drop(at.take());
                    at = attach(&enumerator, &notify);
                    AVAILABLE.store(at.is_some(), Ordering::Relaxed);
                    notify(false);
                }
                Cmd::SetLevel(v) => {
                    if let Some(a) = &at {
                        let v = v.clamp(0.0, 1.0);
                        let _ = a.ep.SetMasterVolumeLevelScalar(v, &EVENT_CTX as *const windows::core::GUID);
                        if v > 0.0 && MUTED.load(Ordering::Relaxed) {
                            let _ = a.ep.SetMute(false, &EVENT_CTX as *const windows::core::GUID);
                        }
                    }
                }
                Cmd::SetMuted(m) => {
                    if let Some(a) = &at {
                        let _ = a.ep.SetMute(m, &EVENT_CTX as *const windows::core::GUID);
                    }
                }
                Cmd::ToggleMute => {
                    if let Some(a) = &at {
                        let now = a.ep.GetMute().map(|m| m.as_bool()).unwrap_or(false);
                        let _ = a.ep.SetMute(!now, &EVENT_CTX as *const windows::core::GUID);
                    }
                }
                Cmd::SetDefault(id) => {
                    set_default_endpoint(&id);
                    drop(at.take());
                    at = attach(&enumerator, &notify);
                    AVAILABLE.store(at.is_some(), Ordering::Relaxed);
                    notify(false);
                }
            }
        }
        let _ = enumerator.UnregisterEndpointNotificationCallback(&dev_cb);
        drop(at);
        if com {
            CoUninitialize();
        }
    });
    Audio { commands: tx }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_context_matches_only_winos_guid() {
        assert!(is_our_context(&EVENT_CTX));
        assert!(!is_our_context(&windows::core::GUID::zeroed()));
        assert!(!is_our_context(&windows::core::GUID::from_u128(1)));
    }
}
