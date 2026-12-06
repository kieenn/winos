use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::HSTRING;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

#[derive(Clone)]
pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

pub fn fit(b: Bitmap, px: u32) -> Bitmap {
    if b.w <= px && b.h <= px {
        return b;
    }
    let k = (px as f32 / b.w.max(b.h) as f32).min(1.0);
    let (ow, oh) = (((b.w as f32 * k).round() as u32).max(1), ((b.h as f32 * k).round() as u32).max(1));
    let (sx, sy) = (b.w as f32 / ow as f32, b.h as f32 / oh as f32);
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    for y in 0..oh {
        let (y0, y1) = (y as f32 * sy, (y + 1) as f32 * sy);
        for x in 0..ow {
            let (x0, x1) = (x as f32 * sx, (x + 1) as f32 * sx);
            let mut acc = [0f32; 4];
            let mut wsum = 0f32;
            let mut yy = y0.floor() as u32;
            while (yy as f32) < y1 && yy < b.h {
                let wy = ((yy + 1) as f32).min(y1) - (yy as f32).max(y0);
                let mut xx = x0.floor() as u32;
                while (xx as f32) < x1 && xx < b.w {
                    let wx = ((xx + 1) as f32).min(x1) - (xx as f32).max(x0);
                    let w = wx * wy;
                    let i = ((yy * b.w + xx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += b.bgra[i + c] as f32 * w;
                    }
                    wsum += w;
                    xx += 1;
                }
                yy += 1;
            }
            let o = ((y * ow + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / wsum.max(1e-6)).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Bitmap { w: ow, h: oh, bgra: out }
}

static OVERRIDES: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);

fn key(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

pub fn set_override(path: &str, image: Option<String>) {
    let mut g = OVERRIDES.lock().unwrap();
    let m = g.get_or_insert_with(Default::default);
    match image {
        Some(i) => {
            m.insert(key(path), i);
        }
        None => {
            m.remove(&key(path));
        }
    }
}

pub fn override_for(path: &str) -> Option<String> {
    OVERRIDES.lock().unwrap().as_ref().and_then(|m| m.get(&key(path)).cloned())
}

pub fn is_themed(path: &str) -> bool {
    override_for(path).is_some() || crate::iconpack::lookup(path).is_some()
}

pub fn load(path: &str, px: i32) -> Option<Bitmap> {
    if let Some(img) = override_for(path) {
        if let Some(b) = crate::wic::decode_file_fit(&img, px as u32) {
            return Some(b);
        }
    }
    if let Some(img) = crate::iconpack::lookup(path) {
        if let Some(b) = crate::wic::decode_file_fit(&img, px as u32) {
            return Some(b);
        }
    }
    load_shell(path, px)
}

unsafe fn hbitmap_to_bitmap(hbmp: HBITMAP, fit_px: Option<i32>) -> Option<Bitmap> {
    let mut bm = BITMAP::default();
    let got = GetObjectW(HGDIOBJ(hbmp.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        return None;
    }
    let (w, h) = (bm.bmWidth as u32, bm.bmHeight as u32);
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let dc = GetDC(None);
    let lines = GetDIBits(dc, hbmp, 0, h, Some(buf.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    let _ = DeleteObject(HGDIOBJ(hbmp.0));
    if lines == 0 {
        return None;
    }
    if buf.chunks_exact(4).all(|p| p[3] == 0) {
        for p in buf.chunks_exact_mut(4) {
            p[3] = 255;
        }
    } else if buf.chunks_exact(4).any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]) {
        for p in buf.chunks_exact_mut(4) {
            let a = p[3] as u32;
            p[0] = (p[0] as u32 * a / 255) as u8;
            p[1] = (p[1] as u32 * a / 255) as u8;
            p[2] = (p[2] as u32 * a / 255) as u8;
        }
    }
    let bmp = Bitmap { w, h, bgra: buf };
    Some(match fit_px {
        Some(px) => fit(bmp, px.max(1) as u32),
        None => bmp,
    })
}

pub fn thumbnail(path: &str, px: i32) -> Option<Bitmap> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let hbmp = factory.GetImage(SIZE { cx: px, cy: px }, SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK).ok()?;
        hbitmap_to_bitmap(hbmp, None)
    }
}

unsafe fn load_hicon_fallback(path: &str, px: i32) -> Option<Bitmap> {
    let mut info = SHFILEINFOW::default();
    let res = SHGetFileInfoW(
        &HSTRING::from(path),
        FILE_ATTRIBUTE_NORMAL,
        Some(&mut info),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_LARGEICON,
    );
    if res == 0 || info.hIcon.is_invalid() {
        return None;
    }
    let mut ii = ICONINFO::default();
    let ok = GetIconInfo(info.hIcon, &mut ii).is_ok();
    let _ = DestroyIcon(info.hIcon);
    if !ok {
        return None;
    }
    if !ii.hbmMask.is_invalid() && ii.hbmMask != ii.hbmColor {
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
    }
    if ii.hbmColor.is_invalid() {
        return None;
    }
    hbitmap_to_bitmap(ii.hbmColor, Some(px))
}

fn browser_profile_ico(raw_path: &str) -> Option<String> {
    let (exe_part, args_part) = raw_path.split_once('?').unwrap_or((raw_path, ""));
    let exe = exe_part.trim().trim_matches('"');
    let file = exe.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
    let (rel_root, ico_name) = match file.as_str() {
        "chrome.exe" => ("Google\\Chrome\\User Data", "Google Profile.ico"),
        "msedge.exe" => ("Microsoft\\Edge\\User Data", "Edge Profile.ico"),
        "brave.exe" => ("BraveSoftware\\Brave-Browser\\User Data", "Brave Profile.ico"),
        _ => return None,
    };
    let mut dir = crate::wins::identity::parse_profile_dir(args_part);
    if dir.is_none() && crate::wins::enumerate::browser_profiles(exe).len() >= 2 {
        dir = Some("Default".to_string());
    }
    let dir = dir?;
    let local = std::env::var("LOCALAPPDATA").ok()?;
    let p = std::path::Path::new(&local).join(rel_root).join(dir).join(ico_name);
    p.is_file().then(|| p.to_string_lossy().to_string())
}

fn load_shell(raw_path: &str, px: i32) -> Option<Bitmap> {
    let req = (px * 2).clamp(128, 256);
    if let Some(ico) = browser_profile_ico(raw_path) {
        unsafe {
            if let Ok(factory) = SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&HSTRING::from(ico.as_str()), None) {
                if let Ok(hbmp) = factory.GetImage(SIZE { cx: req, cy: req }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) {
                    if let Some(bmp) = hbitmap_to_bitmap(hbmp, Some(px)) {
                        return Some(bmp);
                    }
                }
            }
        }
        if let Some(bmp) = crate::wic::decode_file_fit(&ico, px as u32).filter(|b| b.w >= 32) {
            return Some(bmp);
        }
    }
    let path = raw_path.split('?').next().unwrap_or(raw_path).trim().trim_matches('"');
    unsafe {
        if let Ok(factory) = SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(&HSTRING::from(path), None) {
            if let Ok(hbmp) = factory
                .GetImage(SIZE { cx: req, cy: req }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
                .or_else(|_| factory.GetImage(SIZE { cx: req, cy: req }, SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK))
                .or_else(|_| factory.GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_ICONONLY))
                .or_else(|_| factory.GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_RESIZETOFIT))
            {
                if let Some(bmp) = hbitmap_to_bitmap(hbmp, Some(px)) {
                    return Some(bmp);
                }
            }
        }
        load_hicon_fallback(path, px)
    }
}

pub struct Worker {
    pub requests: Sender<String>,
    pub results: Receiver<(String, Option<Bitmap>)>,
}

pub fn spawn_worker(px: i32, notify: impl Fn() + Send + 'static) -> Worker {
    spawn_worker_with(px, false, notify)
}

pub fn spawn_thumb_worker(px: i32, notify: impl Fn() + Send + 'static) -> Worker {
    spawn_worker_with(px, true, notify)
}

fn spawn_worker_with(px: i32, thumbs: bool, notify: impl Fn() + Send + 'static) -> Worker {
    let (req_tx, req_rx) = channel::<String>();
    let (res_tx, res_rx) = channel();
    std::thread::spawn(move || {
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        while let Ok(path) = req_rx.recv() {
            let bmp = if thumbs { thumbnail(&path, px).or_else(|| load(&path, px)) } else { load(&path, px) };
            if res_tx.send((path, bmp)).is_err() {
                break;
            }
            notify();
        }
        if com {
            unsafe { CoUninitialize() };
        }
    });
    Worker { requests: req_tx, results: res_rx }
}
