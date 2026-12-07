use crate::dock::menu::{Item, Menu, MENU_CLOSE, MENU_PICK};
use crate::popup::Popup;
use crate::prefs;
use nacre_core::symbols::Sym;
use nacre_platform::icons::Bitmap;
use nacre_platform::text::{measure, render, Style};
use nacre_platform::wins::{enumerate, focus};
use nacre_platform::{icons, input, launch, log, shell};
use nacre_ui::gfx::Gfx;
use nacre_ui::glass::Tier;
use std::cell::RefCell;
use windows::core::w;
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionRoundedRectangleGeometry, CompositionStretch, Compositor, SpriteVisual,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::{Vector2, Vector3};

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_TRAY_DISMISS: u32 = WM_APP + 21;
const CMD_OPEN: usize = 1;
const CMD_REVEAL: usize = 2;
const CMD_NATIVE: usize = 3;
const CMD_QUIT: usize = 4;
const CMD_FORCE_QUIT: usize = 5;
const CMD_EXTRA: usize = 100;

#[derive(Clone)]
enum TrayExtra {
    OpenPath(String),
    OpenArgs(String, String),
    NvidiaApp,
    NvidiaCpl,
}

struct CellItem {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    hwnd: isize,
    name: String,
    path: String,
}

struct TrayPopup {
    popup: Popup,
    comp: Compositor,
    gfx: Gfx,
    dpi: f32,
    cells: Vec<CellItem>,
    hover: Option<usize>,
    hl: SpriteVisual,
    label: SpriteVisual,
    foot_y: f32,
    w: f32,
    fg: [u8; 3],
    rect: (i32, i32, i32, i32),
    above: bool,
    menu: Option<Menu>,
    menu_app: Option<(isize, String, String)>,
    menu_extras: Vec<TrayExtra>,
    menu_open: bool,
}

fn recolor(b: &Bitmap, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = b.bgra.clone();
    for px in out.chunks_exact_mut(4) {
        let a = px[3] as u32;
        px[0] = (rgb[2] as u32 * a / 255) as u8;
        px[1] = (rgb[1] as u32 * a / 255) as u8;
        px[2] = (rgb[0] as u32 * a / 255) as u8;
    }
    out
}

thread_local! {
    static POP: RefCell<Option<Box<TrayPopup>>> = const { RefCell::new(None) };
}

fn xy(lp: LPARAM) -> (f32, f32) {
    ((lp.0 as i16) as f32, ((lp.0 >> 16) as i16) as f32)
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let (x, y) = xy(l);
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut t);
            POP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(p) = b.as_mut() {
                        let hit = p.cells.iter().position(|it| x >= it.x && x < it.x + it.w && y >= it.y && y < it.y + it.h);
                        p.set_hover(hit);
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            POP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(p) = b.as_mut() {
                        p.set_hover(None);
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = xy(l);
            let picked = POP.with(|c| {
                c.try_borrow().ok().and_then(|b| {
                    b.as_ref().and_then(|p| {
                        p.cells
                            .iter()
                            .find(|it| x >= it.x && x < it.x + it.w && y >= it.y && y < it.y + it.h)
                            .map(|it| (it.hwnd, it.path.clone()))
                    })
                })
            });
            if let Some((_, path)) = picked {
                close();
                let visible = enumerate::list(std::process::id())
                    .into_iter()
                    .find(|w| w.path.eq_ignore_ascii_case(&path))
                    .map(|w| w.hwnd);
                match visible {
                    Some(h) => {
                        let _ = focus::force_foreground(h);
                    }
                    None => launch::open(&path),
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            let (x, y) = xy(l);
            let mut empty_click = false;
            POP.with(|c| {
                let Ok(mut b) = c.try_borrow_mut() else { return };
                if let Some(p) = b.as_mut() {
                    let picked = p
                        .cells
                        .iter()
                        .find(|it| x >= it.x && x < it.x + it.w && y >= it.y && y < it.y + it.h)
                        .map(|it| (it.hwnd, it.name.clone(), it.path.clone()));
                    let Some((win_hwnd, name, path)) = picked else {
                        empty_click = true;
                        return;
                    };
                    p.menu_app = Some((win_hwnd, name.clone(), path.clone()));
                    p.menu_open = true;
                    p.menu_extras.clear();
                    if p.menu.is_none() {
                        p.menu = Menu::new(&p.comp, h, p.dpi, Tier::Full).ok();
                    }
                    let mut extra = |label: &str, sym: Sym, act: TrayExtra| -> Item {
                        let id = CMD_EXTRA + p.menu_extras.len();
                        p.menu_extras.push(act);
                        Item::action(id, label, true).with_sym(Some(sym))
                    };
                    let file = path.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
                    let name_l = name.to_ascii_lowercase();
                    let items = if file.contains("nvcontainer")
                        || file.contains("nvtray")
                        || file.contains("nvidia")
                        || file.contains("nvsphelper")
                        || file.contains("nvbackend")
                        || name_l.contains("nvidia")
                    {
                        vec![
                            extra("NVIDIA App", Sym::Grid, TrayExtra::NvidiaApp),
                            extra("NVIDIA Control Panel", Sym::Gear, TrayExtra::NvidiaCpl),
                            Item::separator(),
                            Item::action(CMD_NATIVE, "Windows Native Menu…", true).with_sym(Some(Sym::Windows)),
                            Item::separator(),
                            Item::action(CMD_QUIT, "Exit", true).with_sym(Some(Sym::Power)),
                            Item::action(CMD_FORCE_QUIT, "Force Quit", true).with_sym(Some(Sym::XCircle)),
                        ]
                    } else if file.contains("securityhealth") || name_l.contains("windows security") {
                        vec![
                            extra("Security Dashboard", Sym::Windows, TrayExtra::OpenPath("windowsdefender:".into())),
                            extra("Quick Scan", Sym::Search, TrayExtra::OpenPath("windowsdefender://threat/".into())),
                            extra("Protection Settings", Sym::Gear, TrayExtra::OpenPath("windowsdefender://threatsettings/".into())),
                            Item::separator(),
                            Item::action(CMD_NATIVE, "Windows Native Menu…", true).with_sym(Some(Sym::Tray)),
                            Item::separator(),
                            Item::action(CMD_QUIT, "Exit", true).with_sym(Some(Sym::Power)),
                        ]
                    } else if file == "onedrive.exe" || name_l.contains("onedrive") {
                        let mut v = Vec::new();
                        let od = std::env::var("OneDrive").ok().filter(|s| std::path::Path::new(s).is_dir()).or_else(|| {
                            std::env::var("USERPROFILE").ok().map(|u| format!("{u}\\OneDrive")).filter(|s| std::path::Path::new(s).is_dir())
                        });
                        if let Some(dir) = od {
                            v.push(extra("Open OneDrive Folder", Sym::Folder, TrayExtra::OpenPath(dir)));
                        }
                        v.push(Item::action(CMD_OPEN, "Open OneDrive", true).with_sym(Some(Sym::Grid)));
                        v.push(Item::separator());
                        v.push(Item::action(CMD_NATIVE, "Windows Native Menu…", true).with_sym(Some(Sym::Tray)));
                        v.push(Item::separator());
                        v.push(Item::action(CMD_QUIT, "Exit", true).with_sym(Some(Sym::Power)));
                        v.push(Item::action(CMD_FORCE_QUIT, "Force Quit", true).with_sym(Some(Sym::XCircle)));
                        v
                    } else if file.contains("xampp") || name_l.contains("xampp") {
                        let mut v = vec![Item::action(CMD_OPEN, "Open Control Panel", true).with_sym(Some(Sym::Control))];
                        if let Some(dir) = std::path::Path::new(&path).parent() {
                            let htdocs = dir.join("htdocs");
                            if htdocs.is_dir() {
                                v.push(extra("Open htdocs Folder", Sym::Folder, TrayExtra::OpenPath(htdocs.to_string_lossy().to_string())));
                            }
                        }
                        v.push(extra("Open Localhost", Sym::Wifi, TrayExtra::OpenPath("http://localhost".into())));
                        v.push(Item::separator());
                        v.push(Item::action(CMD_NATIVE, "Windows Native Menu…", true).with_sym(Some(Sym::Tray)));
                        v.push(Item::separator());
                        v.push(Item::action(CMD_QUIT, "Exit", true).with_sym(Some(Sym::Power)));
                        v.push(Item::action(CMD_FORCE_QUIT, "Force Quit", true).with_sym(Some(Sym::XCircle)));
                        v
                    } else if matches!(file.as_str(), "chrome.exe" | "msedge.exe" | "brave.exe") {
                        let inc_flag = if file == "msedge.exe" { "--inprivate" } else { "--incognito" };
                        vec![
                            Item::action(CMD_OPEN, "New Window", true).with_sym(Some(Sym::Windows)),
                            extra("New Incognito Window", Sym::EyeSlash, TrayExtra::OpenArgs(path.clone(), inc_flag.into())),
                            Item::action(CMD_REVEAL, "Show in Explorer", true).with_sym(Some(Sym::Folder)),
                            Item::action(CMD_NATIVE, "Windows Native Menu…", true).with_sym(Some(Sym::Tray)),
                            Item::separator(),
                            Item::action(CMD_QUIT, "Exit", true).with_sym(Some(Sym::Power)),
                            Item::action(CMD_FORCE_QUIT, "Force Quit", true).with_sym(Some(Sym::XCircle)),
                        ]
                    } else {
                        let mut v = vec![
                            Item::heading(&name),
                            Item::action(CMD_OPEN, "Open", true).with_sym(Some(Sym::Windows)),
                        ];
                        if !path.is_empty() && !path.to_ascii_lowercase().starts_with("shell:") {
                            v.push(Item::action(CMD_REVEAL, "Show in Explorer", true).with_sym(Some(Sym::Folder)));
                        }
                        v.push(Item::action(CMD_NATIVE, "Windows Native Menu…", true).with_sym(Some(Sym::Tray)));
                        v.push(Item::separator());
                        v.push(Item::action(CMD_QUIT, "Exit", true).with_sym(Some(Sym::Power)));
                        v.push(Item::action(CMD_FORCE_QUIT, "Force Quit", true).with_sym(Some(Sym::XCircle)));
                        v
                    };
                    let mut pt = POINT::default();
                    let _ = unsafe { GetCursorPos(&mut pt) };
                    let shown = if let Some(m) = p.menu.as_mut() {
                        let res = if p.above {
                            m.show(&p.comp, &p.gfx, items, pt.x, pt.y)
                        } else {
                            m.show_below(&p.comp, &p.gfx, items, pt.x, pt.y)
                        };
                        res.is_ok()
                    } else {
                        false
                    };
                    if !shown {
                        p.menu_open = false;
                        p.menu_app = None;
                        p.menu_extras.clear();
                    }
                }
            });
            if empty_click {
                close();
                shell::taskbar::peek_tray();
            }
            LRESULT(0)
        }
        MENU_PICK => {
            let cmd = w.0;
            let (picked, extra_act) = POP.with(|c| {
                c.try_borrow_mut()
                    .ok()
                    .and_then(|mut b| {
                        b.as_mut().map(|p| {
                            if let Some(m) = &p.menu {
                                m.hide();
                            }
                            p.menu_open = false;
                            let act = cmd.checked_sub(CMD_EXTRA).and_then(|i| p.menu_extras.get(i).cloned());
                            p.menu_extras.clear();
                            (p.menu_app.take(), act)
                        })
                    })
                    .unwrap_or((None, None))
            });
            close();
            if let Some((win_hwnd, _, path)) = picked {
                if let Some(act) = extra_act {
                    match act {
                        TrayExtra::OpenPath(target) => launch::open(&target),
                        TrayExtra::OpenArgs(exe, args) => launch::show(&exe, &args),
                        TrayExtra::NvidiaApp => {
                            let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
                            let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
                            let candidates = [
                                format!(r"{pf}\NVIDIA Corporation\NVIDIA app\CEF\NVIDIA app.exe"),
                                format!(r"{pf}\NVIDIA Corporation\NVIDIA GeForce Experience\NVIDIA GeForce Experience.exe"),
                                format!(r"{pf86}\NVIDIA Corporation\NVIDIA GeForce Experience\NVIDIA GeForce Experience.exe"),
                            ];
                            if let Some(exe) = candidates.into_iter().find(|p| std::path::Path::new(p).is_file()) {
                                launch::open(&exe);
                            } else {
                                launch::open(&path);
                            }
                        }
                        TrayExtra::NvidiaCpl => {
                            let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
                            let cpl = format!(r"{pf}\NVIDIA Corporation\Control Panel Client\nvcplui.exe");
                            if std::path::Path::new(&cpl).is_file() {
                                launch::open(&cpl);
                            } else {
                                launch::open(r"shell:AppsFolder\NVIDIACorp.NVIDIAControlPanel_56jybvy8sckqj!NVIDIACorp.NVIDIAControlPanel");
                            }
                        }
                    }
                    return LRESULT(0);
                }
                match cmd {
                    CMD_OPEN => {
                        let visible = enumerate::list(std::process::id())
                            .into_iter()
                            .find(|w| w.path.eq_ignore_ascii_case(&path))
                            .map(|w| w.hwnd)
                            .or((win_hwnd != 0).then_some(win_hwnd));
                        match visible {
                            Some(target) => {
                                focus::restore(target);
                                if !focus::force_foreground(target) {
                                    launch::open(&path);
                                }
                            }
                            None => launch::open(&path),
                        }
                    }
                    CMD_REVEAL => launch::show("explorer.exe", &format!("/select,\"{path}\"")),
                    CMD_NATIVE => shell::taskbar::peek_tray(),
                    CMD_QUIT => {
                        let wins = enumerate::list(std::process::id());
                        let mut any = false;
                        for w in wins.into_iter().filter(|w| w.path.eq_ignore_ascii_case(&path)) {
                            focus::request_close(w.hwnd);
                            any = true;
                        }
                        if !any && win_hwnd != 0 {
                            focus::request_close(win_hwnd);
                        }
                    }
                    CMD_FORCE_QUIT => {
                        focus::force_quit_by_path(&path);
                        if win_hwnd != 0 {
                            focus::force_quit(win_hwnd);
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        MENU_CLOSE => {
            POP.with(|c| {
                if let Ok(mut b) = c.try_borrow_mut() {
                    if let Some(p) = b.as_mut() {
                        if let Some(m) = &p.menu {
                            m.hide();
                        }
                        p.menu_open = false;
                        p.menu_app = None;
                        p.menu_extras.clear();
                        input::begin_dismiss(p.rect, h.0 as isize, WM_TRAY_DISMISS);
                    }
                }
            });
            LRESULT(0)
        }
        WM_TRAY_DISMISS => {
            let menu_open = POP.with(|c| c.try_borrow().ok().is_some_and(|b| b.as_ref().is_some_and(|p| p.menu_open)));
            if !menu_open {
                close();
                let (sl, sr) = if prefs::get().native_tray {
                    (None, Some(crate::docktray::ItemKind::Tray))
                } else {
                    (Some(crate::docktray::ItemKind::Tray), None)
                };
                if !crate::docktray::forward_dismiss(w, l, sl, sr) {
                    crate::menubar::forward_dismiss(w, l, Some(crate::menubar::DISMISS_TRAY));
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

impl TrayPopup {
    fn set_hover(&mut self, idx: Option<usize>) {
        if self.hover == idx {
            return;
        }
        self.hover = idx;
        match idx.and_then(|i| self.cells.get(i)) {
            Some(it) => {
                let _ = self.hl.SetOffset(Vector3 { X: it.x, Y: it.y, Z: 0.0 });
                let _ = self.hl.SetOpacity(1.0);
                let name = it.name.clone();
                self.set_label(&name);
            }
            None => {
                let _ = self.hl.SetOpacity(0.0);
                let text = if self.cells.is_empty() { "No background apps" } else { "System Tray" };
                self.set_label(text);
            }
        }
    }

    fn set_label(&self, text: &str) {
        let style = Style { px: (11.5 * self.dpi).round() as i32, weight: 500 };
        let (tw, th) = measure(text, &style);
        let max_w = (self.w - 16.0 * self.dpi).max(20.0) as i32;
        if let Some(bmp) = render(text, &style, tw.min(max_w).max(1), th.max(1)) {
            if let Ok(surf) = self.gfx.surface_from_bgra(bmp.w, bmp.h, &recolor(&bmp, self.fg)) {
                if let Ok(br) = self.comp.CreateSurfaceBrushWithSurface(&surf) {
                    let _ = br.SetStretch(CompositionStretch::None);
                    let _ = self.label.SetBrush(&br);
                    let _ = self.label.SetSize(Vector2 { X: bmp.w as f32, Y: bmp.h as f32 });
                    let _ = self.label.SetOffset(Vector3 {
                        X: ((self.w - bmp.w as f32) / 2.0).round(),
                        Y: self.foot_y.round(),
                        Z: 0.0,
                    });
                    let _ = self.label.SetOpacity(0.78);
                }
            }
        }
    }
}

pub fn is_open() -> bool {
    POP.with(|c| c.try_borrow().ok().is_some_and(|b| b.is_some()))
}

pub fn close() {
    let taken = POP.with(|c| c.try_borrow_mut().ok().and_then(|mut b| b.take()));
    if let Some(mut p) = taken {
        if let Some(m) = p.menu.take() {
            m.hide();
            drop(m);
        }
        input::end_dismiss();
        p.popup.hide();
        drop(p);
        crate::docktray::sync_now();
        nacre_platform::sys::trim_later(8_000);
    }
}

pub fn toggle(comp: &Compositor, anchor_x: i32, top: i32, dpi: f32) {
    toggle_at(comp, anchor_x, top, false, dpi);
}

pub fn toggle_at(comp: &Compositor, anchor_x: i32, anchor_y: i32, above: bool, dpi: f32) {
    let was_open = POP.with(|c| c.borrow().is_some());
    close();
    if was_open {
        return;
    }
    if let Err(e) = open(comp, anchor_x, anchor_y, above, dpi) {
        log::line("traypopup", &format!("gagal: {e}"));
    }
}

fn open(comp: &Compositor, anchor_x: i32, anchor_y: i32, above: bool, dpi: f32) -> windows_core::Result<()> {
    let radius = 14.0 * dpi;
    let look = prefs::look(prefs::Role::Themed);
    let fg = look.fg;
    let mut popup = Popup::new(
        comp,
        w!("WinOSTrayPopup"),
        Some(proc),
        WINDOW_EX_STYLE(0),
        prefs::glass((10.0, 10.0), radius, prefs::Role::Themed),
    )?;
    let _ = popup.panel.set_tier(Tier::Full);
    let gfx = Gfx::shared(comp)?;

    let apps = enumerate::tray_apps(std::process::id());
    let cols = if apps.is_empty() { 3 } else { apps.len().min(4) };
    let rows = apps.len().max(1).div_ceil(cols);
    let cell = (40.0 * dpi).round();
    let pad = (10.0 * dpi).round();
    let icon_sz = (22.0 * dpi).round();
    let foot_h = (22.0 * dpi).round();
    let w = pad * 2.0 + cols as f32 * cell;
    let h = pad * 2.0 + rows as f32 * cell + foot_h;

    let hl = comp.CreateSpriteVisual()?;
    hl.SetBrush(&comp.CreateColorBrushWithColor(Color { A: if look.dark { 42 } else { 26 }, R: fg[0], G: fg[1], B: fg[2] })?)?;
    hl.SetSize(Vector2 { X: cell, Y: cell })?;
    hl.SetOpacity(0.0)?;
    let hl_geo: CompositionRoundedRectangleGeometry = comp.CreateRoundedRectangleGeometry()?;
    hl_geo.SetSize(Vector2 { X: cell, Y: cell })?;
    hl_geo.SetCornerRadius(Vector2 { X: 9.0 * dpi, Y: 9.0 * dpi })?;
    hl.SetClip(&comp.CreateGeometricClipWithGeometry(&hl_geo)?)?;
    popup.content.Children()?.InsertAtTop(&hl)?;

    let mut cells = Vec::new();
    let px_load = (28.0 * dpi).round() as i32;
    for (i, (win_hwnd, name, path)) in apps.into_iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let cx = pad + col as f32 * cell;
        let cy = pad + row as f32 * cell;
        if let Some(bmp) = icons::load(&path, px_load) {
            if let Ok(surf) = gfx.surface_from_bgra(bmp.w, bmp.h, &bmp.bgra) {
                if let Ok(br) = comp.CreateSurfaceBrushWithSurface(&surf) {
                    let _ = br.SetStretch(CompositionStretch::Uniform);
                    if let Ok(sp) = comp.CreateSpriteVisual() {
                        let _ = sp.SetBrush(&br);
                        let _ = sp.SetSize(Vector2 { X: icon_sz, Y: icon_sz });
                        let _ = sp.SetOffset(Vector3 {
                            X: (cx + (cell - icon_sz) / 2.0).round(),
                            Y: (cy + (cell - icon_sz) / 2.0).round(),
                            Z: 0.0,
                        });
                        let _ = popup.content.Children()?.InsertAtTop(&sp);
                    }
                }
            }
        }
        cells.push(CellItem { x: cx, y: cy, w: cell, h: cell, hwnd: win_hwnd, name, path });
    }

    let label = comp.CreateSpriteVisual()?;
    popup.content.Children()?.InsertAtTop(&label)?;

    let (wi, hi) = (w.ceil() as i32, h.ceil() as i32);
    let mon = nacre_platform::monitors::at(anchor_x, anchor_y).area;
    let px = mon.clamp_x(anchor_x - wi / 2, wi, 6);
    let raw_y = if above { anchor_y - hi - 6 } else { anchor_y + 4 };
    let py = raw_y.clamp(mon.y + 6, (mon.bottom() - hi - 6).max(mon.y + 6));
    popup.set_rect(px, py, wi, hi)?;
    popup.panel.set_radius(radius)?;
    popup.show();
    popup.fade_in(comp, !above);

    let foot_y = pad + rows as f32 * cell + 3.0 * dpi;
    let empty = cells.is_empty();
    let tp = Box::new(TrayPopup {
        popup,
        comp: comp.clone(),
        gfx,
        dpi,
        cells,
        hover: None,
        hl,
        label,
        foot_y,
        w,
        fg,
        rect: (px, py, px + wi, py + hi),
        above,
        menu: None,
        menu_app: None,
        menu_extras: Vec::new(),
        menu_open: false,
    });
    tp.set_label(if empty { "No background apps" } else { "System Tray" });
    let hwnd = tp.popup.hwnd;
    POP.with(|c| *c.borrow_mut() = Some(tp));
    input::begin_dismiss((px, py, px + wi, py + hi), hwnd.0 as isize, WM_TRAY_DISMISS);
    Ok(())
}
