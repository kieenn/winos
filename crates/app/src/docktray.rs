use crate::popup::Popup;
use crate::prefs::{self, Role};
use nacre_core::display::{Area, Monitor, Screen};
use nacre_core::settings::Behavior;
use nacre_platform::icons::Bitmap;
use nacre_platform::text::{measure, render, render_face, Style, ICON_FACE};
use nacre_platform::wins::{overlap, tracker};
use nacre_platform::{audio, launch, log, monitors, radio, shell, sys, time, wifi};
use nacre_ui::gfx::Gfx;
use nacre_ui::glass::{GlassParams, Tier};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::{w, Interface, HSTRING};
use windows::Foundation::TimeSpan;
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionRoundedRectangleGeometry, CompositionStretch, Compositor,
    SpringScalarNaturalMotionAnimation, SpriteVisual,
};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::{Vector2, Vector3};

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_RADIO: u32 = WM_APP + 22;
const WM_RECONF: u32 = WM_APP + 23;
const WM_SYS_REBUILD: u32 = WM_APP + 24;
const WM_WINCHG: u32 = WM_APP + 160;
const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_DPICHANGED: u32 = 0x02E0;
const T_CLOCK: usize = 1;
const T_SIG: usize = 2;
const T_RECONF: usize = 3;
const T_TRAY_HIDE: usize = 10;

static DT_CTL: AtomicIsize = AtomicIsize::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemKind {
    Tray,
    Wifi,
    Bluetooth,
    Control,
    Battery,
    Clock,
}

#[derive(Clone, Copy)]
struct HitItem {
    x: f32,
    w: f32,
    kind: ItemKind,
}

struct Ctl {
    _hwnd: HWND,
    comp: Compositor,
    radios: Option<radio::Radios>,
    wifi_on: Option<bool>,
    bt_on: Option<bool>,
    wifi_bars: Option<u8>,
    toggled: bool,
    sig_ticks: u8,
}

struct DockTray {
    popup: Popup,
    comp: Compositor,
    gfx: Gfx,
    dpi: f32,
    area: Area,
    rect: (i32, i32, i32, i32),
    radius: f32,
    tier: Tier,
    shown: bool,
    tracking: bool,
    hover: Option<usize>,
    stage_anim: SpringScalarNaturalMotionAnimation,
    slide_y: f32,
    hl: SpriteVisual,
    hl_geo: CompositionRoundedRectangleGeometry,
    items: Vec<HitItem>,
    cache: HashMap<String, (CompositionDrawingSurface, i32, i32)>,
    clock_surf: Option<(String, CompositionDrawingSurface, i32, i32)>,
    date_surf: Option<(String, CompositionDrawingSurface, i32, i32)>,
}

thread_local! {
    static CTL: RefCell<Option<Ctl>> = const { RefCell::new(None) };
    static TRAYS: RefCell<Vec<Box<DockTray>>> = const { RefCell::new(Vec::new()) };
}

fn with_tray_hwnd<R>(hwnd: HWND, f: impl FnOnce(&mut DockTray) -> R) -> Option<R> {
    TRAYS.with(|c| {
        c.try_borrow_mut()
            .ok()
            .and_then(|mut list| list.iter_mut().find(|t| t.popup.hwnd == hwnd).map(|t| f(t)))
    })
}

fn ctl_state() -> Option<(Compositor, Option<bool>, Option<bool>, Option<u8>)> {
    CTL.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|ctl| (ctl.comp.clone(), ctl.wifi_on, ctl.bt_on, ctl.wifi_bars)))
    })
}

pub fn refresh_radios() {
    CTL.with(|c| {
        if let Ok(g) = c.try_borrow() {
            if let Some(ctl) = g.as_ref() {
                if let Some(r) = &ctl.radios {
                    let _ = r.commands.send(radio::Cmd::Refresh);
                }
            }
        }
    });
}

fn toggle_bluetooth() {
    CTL.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(ctl) = g.as_mut() {
                if let (Some(r), Some(cur)) = (&ctl.radios, ctl.bt_on) {
                    ctl.toggled = true;
                    let _ = r.commands.send(radio::Cmd::Set(radio::Kind::Bluetooth, !cur));
                }
            }
        }
    });
}

fn target_monitors() -> Vec<Monitor> {
    let s = prefs::get();
    if s.deck_screen == Screen::All {
        let list = monitors::list();
        if !list.is_empty() {
            return list;
        }
    }
    vec![monitors::target(s.deck_screen)]
}

fn destroy_trays() {
    let old = TRAYS.with(|c| std::mem::take(&mut *c.borrow_mut()));
    for t in old {
        t.popup.hide();
        unsafe {
            let _ = DestroyWindow(t.popup.hwnd);
        }
    }
}

fn auto_tier(game: bool) -> Tier {
    if game {
        return Tier::Solid;
    }
    let c = sys::conditions();
    if !c.transparency || c.battery_saver || c.remote_session {
        Tier::Solid
    } else {
        Tier::Full
    }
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

fn crop_recolor(b: &Bitmap, rgb: [u8; 3]) -> Option<(Vec<u8>, u32, u32)> {
    let (w, h) = (b.w as usize, b.h as usize);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if b.bgra[(y * w + x) * 4 + 3] > 8 {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    if x0 > x1 {
        return None;
    }
    let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
    let rec = recolor(b, rgb);
    let mut out = vec![0u8; cw * ch * 4];
    for y in 0..ch {
        for x in 0..cw {
            let s = ((y0 + y) * w + x0 + x) * 4;
            let d = (y * cw + x) * 4;
            out[d..d + 4].copy_from_slice(&rec[s..s + 4]);
        }
    }
    Some((out, cw as u32, ch as u32))
}

fn on_win_event(ev: u32, _hwnd: isize) {
    if matches!(ev, tracker::EV_FOREGROUND | tracker::EV_MOVESIZE_END | tracker::EV_SHOW | tracker::EV_MINIMIZE_END) {
        let h = DT_CTL.load(Ordering::Relaxed);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_WINCHG, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn noop() {}

impl DockTray {
    fn glyph_surf(&mut self, g: &str, px: i32, rgb: [u8; 3]) -> Option<(CompositionDrawingSurface, i32, i32)> {
        let key = format!("g|{px}|{rgb:?}|{g}");
        if let Some(v) = self.cache.get(&key) {
            return Some(v.clone());
        }
        let b = (px as f32 * 1.7) as i32;
        let bmp = render_face(g, &Style { px, weight: 400 }, ICON_FACE, b, b)?;
        let (data, w, h) = crop_recolor(&bmp, rgb)?;
        let surf = self.gfx.surface_from_bgra(w, h, &data).ok()?;
        let v = (surf, w as i32, h as i32);
        if self.cache.len() >= 32 {
            self.cache.clear();
        }
        self.cache.insert(key, v.clone());
        Some(v)
    }

    fn text_surf(&mut self, text: &str, px: i32, weight: i32, rgb: [u8; 3]) -> Option<(CompositionDrawingSurface, i32, i32)> {
        let key = format!("t|{px}|{weight}|{rgb:?}|{text}");
        if let Some(v) = self.cache.get(&key) {
            return Some(v.clone());
        }
        let style = Style { px, weight };
        let (tw, th) = measure(text, &style);
        let bmp = render(text, &style, tw.max(2) + 2, th.max(2))?;
        let surf = self.gfx.surface_from_bgra(bmp.w, bmp.h, &recolor(&bmp, rgb)).ok()?;
        let v = (surf, bmp.w as i32, bmp.h as i32);
        if self.cache.len() >= 32 {
            self.cache.clear();
        }
        self.cache.insert(key, v.clone());
        Some(v)
    }

    fn put_sprite(&self, s: &CompositionDrawingSurface, x: f32, y: f32, w: f32, h: f32, op: f32) {
        let go = || -> windows_core::Result<()> {
            let br = self.comp.CreateSurfaceBrushWithSurface(s)?;
            br.SetStretch(CompositionStretch::None)?;
            let sp = self.comp.CreateSpriteVisual()?;
            sp.SetBrush(&br)?;
            sp.SetSize(Vector2 { X: w, Y: h })?;
            sp.SetOffset(Vector3 { X: x.round(), Y: y.round(), Z: 0.0 })?;
            sp.SetOpacity(op)?;
            self.popup.content.Children()?.InsertAtTop(&sp)
        };
        let _ = go();
    }

    fn put_rect(&self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let go = || -> windows_core::Result<()> {
            let sp = self.comp.CreateSpriteVisual()?;
            sp.SetBrush(&self.comp.CreateColorBrushWithColor(c)?)?;
            sp.SetSize(Vector2 { X: w, Y: h })?;
            sp.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })?;
            self.popup.content.Children()?.InsertAtTop(&sp)
        };
        let _ = go();
    }

    fn animate_y(&self, y: f32) {
        if let Ok(v) = windows::Foundation::PropertyValue::CreateSingle(y)
            .and_then(|pv| pv.cast::<windows::Foundation::IReference<f32>>())
        {
            if self.stage_anim.SetFinalValue(&v).is_ok() {
                let _ = self.popup.root().StartAnimation(&HSTRING::from("Offset.Y"), &self.stage_anim);
            }
        }
    }

    fn rebuild(&mut self, wifi_on: Option<bool>, bt_on: Option<bool>, wifi_bars: Option<u8>) {
        let s = prefs::get();
        let d = self.dpi;
        let dock_h = (7.0 + s.dock_size as f32 + 10.0) * d;
        let h = dock_h.clamp(42.0 * d, 58.0 * d).round();
        let dock_r = 22.0 * d * prefs::round(Role::Dock);
        let radius = (dock_r * (h / dock_h)).min(h / 2.0);
        self.radius = radius;

        let pad_x = (8.0 * d).round();
        let item_w = (34.0 * d).round();
        let tray_w = (34.0 * d).round();
        let sep_w = (8.0 * d).round();
        let bt_w = if bt_on.is_some() { item_w } else { 0.0 };
        let bat = sys::battery();
        let bat_w = if bat.is_some() { (52.0 * d).round() } else { 0.0 };

        let now = time::local_now();
        let time_str = if s.clock_24h {
            format!("{:02}:{:02}", now.hour, now.minute)
        } else {
            let h12 = if now.hour % 12 == 0 { 12 } else { now.hour % 12 };
            format!("{h12}:{:02} {}", now.minute, if now.hour < 12 { "AM" } else { "PM" })
        };
        let date_str = format!("{:02}/{:02}/{}", now.day, now.month, now.year);
        let time_px = (13.0 * d).round() as i32;
        let date_px = (12.0 * d).round() as i32;
        let (tw_m, _) = measure(&time_str, &Style { px: time_px, weight: 600 });
        let (dw_m, _) = measure(&date_str, &Style { px: date_px, weight: 500 });
        let clock_w = (tw_m.max(dw_m) as f32 + 16.0 * d)
            .max(if s.clock_24h { 74.0 * d } else { 78.0 * d })
            .round();

        let w = pad_x * 2.0 + tray_w + sep_w + item_w + bt_w + item_w + bat_w + sep_w + clock_w;
        let margin_b = s.dock_margin as f32 * d;
        let margin_r = s.dock_margin as f32 * d;
        let wi = w.ceil() as i32;
        let hi = h.ceil() as i32;
        let win_h = hi + margin_b.round() as i32;
        let x = self.area.right() - wi - margin_r.round() as i32;
        let y = self.area.bottom() - hi - margin_b.round() as i32;
        self.rect = (x, y, x + wi, y + hi);
        let headroom = (s.dock_size as f32 * ((s.dock_zoom as f32 / 100.0) - 1.0) + 6.0) * d;
        self.slide_y = (margin_b + dock_h + headroom).ceil() + 8.0;

        let look = prefs::look(Role::Dock);
        let base = GlassParams::dark((w, h), radius);
        let _ = self.popup.set_rect(x, y, wi, win_h);
        let _ = self.popup.panel.set_rect(0.0, 0.0, w, h);
        let _ = self.popup.panel.set_params(prefs::apply(base, &look));
        let _ = self.popup.panel.set_radius(radius);
        let (a_top, a_bot) = if look.dark { (48u8, 16u8) } else { (26u8, 12u8) };
        let hrgb = if look.dark { [255u8, 255, 255] } else { [0u8, 0, 0] };
        if let Ok(gb) = self.comp.CreateLinearGradientBrush() {
            let _ = gb.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 });
            let _ = gb.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 });
            if let (Ok(s0), Ok(s1), Ok(stops)) = (
                self.comp.CreateColorGradientStopWithOffsetAndColor(
                    0.0,
                    Color { A: a_top, R: hrgb[0], G: hrgb[1], B: hrgb[2] },
                ),
                self.comp.CreateColorGradientStopWithOffsetAndColor(
                    1.0,
                    Color { A: a_bot, R: hrgb[0], G: hrgb[1], B: hrgb[2] },
                ),
                gb.ColorStops(),
            ) {
                let _ = stops.Append(&s0);
                let _ = stops.Append(&s1);
                let _ = self.hl.SetBrush(&gb);
            }
        }

        if let Ok(kids) = self.popup.content.Children() {
            let _ = kids.RemoveAll();
        }
        let _ = self.popup.content.Children().and_then(|k| k.InsertAtTop(&self.hl));
        self.items.clear();

        let fg = look.fg;
        let accent = prefs::accent();
        let cy = h / 2.0;
        let mut cx = pad_x;
        let sep_h = (h * 0.44).round();
        let sep_y = ((h - sep_h) / 2.0).round();

        let push_icon = |this: &mut Self, x0: f32, w0: f32, glyph: &str, px: f32, rgb: [u8; 3], op: f32, kind: ItemKind| {
            if let Some((surf, sw, sh)) = this.glyph_surf(glyph, (px * d).round() as i32, rgb) {
                this.put_sprite(&surf, x0 + (w0 - sw as f32) / 2.0, cy - sh as f32 / 2.0, sw as f32, sh as f32, op);
            }
            this.items.push(HitItem { x: x0, w: w0, kind });
        };

        push_icon(self, cx, tray_w, "\u{E70E}", 12.0, fg, 0.88, ItemKind::Tray);
        cx += tray_w;

        self.put_rect(cx + (sep_w / 2.0).round(), sep_y, 1.0, sep_h, Color { A: 28, R: fg[0], G: fg[1], B: fg[2] });
        cx += sep_w;

        let wifi_glyph = if wifi_on == Some(false) {
            "\u{F384}"
        } else {
            match wifi_bars {
                Some(0) => "\u{E871}",
                Some(1) => "\u{E872}",
                Some(2) => "\u{E873}",
                Some(3) => "\u{E874}",
                _ => "\u{E701}",
            }
        };
        let wifi_col = if look.dark && wifi_on != Some(false) && wifi_bars.is_some() { accent } else { fg };
        let wifi_op = if wifi_on == Some(false) { 0.45 } else { 0.96 };
        push_icon(self, cx, item_w, wifi_glyph, 14.5, wifi_col, wifi_op, ItemKind::Wifi);
        cx += item_w;

        if let Some(bt_enabled) = bt_on {
            let bt_op = if bt_enabled { 0.94 } else { 0.42 };
            push_icon(self, cx, item_w, "\u{E702}", 14.0, fg, bt_op, ItemKind::Bluetooth);
            cx += item_w;
        }

        let muted = audio::latest().muted;
        let vol_glyph = if muted { "\u{E74F}" } else { "\u{E767}" };
        let vol_col = if muted {
            if look.dark { [255, 110, 100] } else { [215, 45, 40] }
        } else {
            fg
        };
        push_icon(self, cx, item_w, vol_glyph, 14.5, vol_col, 0.92, ItemKind::Control);
        cx += item_w;

        if let Some((pct, charging)) = bat {
            let icon_g = if charging { "\u{EBB5}" } else { "\u{EBAA}" };
            let bat_col = if charging {
                if look.dark { [72, 214, 120] } else { [28, 158, 68] }
            } else if pct <= 20 {
                if look.dark { [255, 159, 67] } else { [210, 108, 12] }
            } else {
                fg
            };
            let txt = format!("{pct}%");
            let tw = self.text_surf(&txt, (11.5 * d).round() as i32, 600, fg);
            let ic = self.glyph_surf(icon_g, (14.0 * d).round() as i32, bat_col);
            match (ic, tw) {
                (Some((is, iw, ih)), Some((ts, tsw, tsh))) => {
                    let gap = 3.0 * d;
                    let total = iw as f32 + gap + tsw as f32;
                    let sx = cx + (bat_w - total) / 2.0;
                    self.put_sprite(&is, sx, cy - ih as f32 / 2.0, iw as f32, ih as f32, 0.95);
                    self.put_sprite(&ts, sx + iw as f32 + gap, cy - tsh as f32 / 2.0, tsw as f32, tsh as f32, 0.9);
                }
                (Some((is, iw, ih)), None) => {
                    self.put_sprite(&is, cx + (bat_w - iw as f32) / 2.0, cy - ih as f32 / 2.0, iw as f32, ih as f32, 0.95);
                }
                _ => {}
            }
            self.items.push(HitItem { x: cx, w: bat_w, kind: ItemKind::Battery });
            cx += bat_w;
        }

        self.put_rect(cx + (sep_w / 2.0).round(), sep_y, 1.0, sep_h, Color { A: 32, R: fg[0], G: fg[1], B: fg[2] });
        cx += sep_w;

        let t_surf = render_text_slot(&self.gfx, &mut self.clock_surf, &time_str, time_px, 600, fg);
        let d_surf = render_text_slot(&self.gfx, &mut self.date_surf, &date_str, date_px, 500, fg);
        let line_gap = (1.0 * d).round();
        let th = t_surf.as_ref().map(|v| v.2 as f32).unwrap_or(0.0);
        let dh = d_surf.as_ref().map(|v| v.2 as f32).unwrap_or(0.0);
        let total_h = th + line_gap + dh;
        let top_y = (h - total_h) / 2.0;
        if let Some((ts, tw, th)) = t_surf {
            self.put_sprite(&ts, cx + (clock_w - tw as f32) / 2.0, top_y, tw as f32, th as f32, 0.98);
        }
        if let Some((ds, dw, dh)) = d_surf {
            self.put_sprite(&ds, cx + (clock_w - dw as f32) / 2.0, top_y + th + line_gap, dw as f32, dh as f32, 0.90);
        }
        self.items.push(HitItem { x: cx, w: clock_w, kind: ItemKind::Clock });

        self.set_hover(self.hover);
        self.sync_visibility();
    }

    fn set_hover(&mut self, idx: Option<usize>) {
        let prev = self.hover;
        let animate = prev != idx;
        let old_off = self.hl.Offset().ok();
        let old_sz = self.hl.Size().ok();
        self.hover = idx;
        let d = self.dpi;
        let h = (self.rect.3 - self.rect.1) as f32;
        match idx.and_then(|i| self.items.get(i)) {
            Some(it) => {
                let (hx, hy, hw, hh, r_hl) = match it.kind {
                    ItemKind::Tray | ItemKind::Wifi | ItemKind::Bluetooth | ItemKind::Control => {
                        let sz = (h - 15.0 * d).clamp(28.0 * d, 36.0 * d).min(it.w - 2.0 * d).round();
                        ((it.x + (it.w - sz) / 2.0).round(), ((h - sz) / 2.0).round(), sz, sz, sz / 2.0)
                    }
                    ItemKind::Battery => {
                        let hh = (h - 15.0 * d).clamp(28.0 * d, 36.0 * d).round();
                        let hw = (it.w - 2.0 * d).max(hh).round();
                        ((it.x + (it.w - hw) / 2.0).round(), ((h - hh) / 2.0).round(), hw, hh, hh / 2.0)
                    }
                    ItemKind::Clock => {
                        let hh = (h - 11.0 * d).clamp(32.0 * d, 42.0 * d).round();
                        let hw = (it.w - 2.0 * d).max(hh).round();
                        let hy = ((h - hh) / 2.0).round();
                        let r = (hh / 2.0).min((self.radius - hy).max(10.0 * d));
                        ((it.x + (it.w - hw) / 2.0).round(), hy, hw, hh, r)
                    }
                };
                let to = Vector3 { X: hx, Y: hy, Z: 0.0 };
                let _ = self.hl.SetSize(Vector2 { X: hw, Y: hh });
                let _ = self.hl.SetCenterPoint(Vector3 { X: hw / 2.0, Y: hh / 2.0, Z: 0.0 });
                let _ = self.hl.SetOffset(to);
                let _ = self.hl_geo.SetSize(Vector2 { X: hw, Y: hh });
                let _ = self.hl_geo.SetCornerRadius(Vector2 { X: r_hl, Y: r_hl });
                let _ = self.hl.SetScale(Vector3 { X: 1.0, Y: 1.0, Z: 1.0 });
                let _ = self.hl.SetOpacity(1.0);
                if animate {
                    let same_shape = prev.is_some()
                        && old_sz.is_some_and(|s| (s.X - hw).abs() < 0.5 && (s.Y - hh).abs() < 0.5);
                    if same_shape {
                        if let Some(from) = old_off {
                            let _ = crate::motion::vec3(&self.comp, &self.hl, "Offset", from, to, 75);
                        }
                    } else {
                        let _ = crate::motion::scalar(&self.comp, &self.hl, "Opacity", 0.0, 1.0, 70);
                        let _ = crate::motion::vec3(
                            &self.comp,
                            &self.hl,
                            "Scale",
                            Vector3 { X: 0.90, Y: 0.90, Z: 1.0 },
                            Vector3 { X: 1.0, Y: 1.0, Z: 1.0 },
                            80,
                        );
                    }
                }
            }
            None => {
                let _ = self.hl.SetOpacity(0.0);
                if animate && prev.is_some() {
                    let _ = crate::motion::scalar(&self.comp, &self.hl, "Opacity", 1.0, 0.0, 60);
                }
            }
        }
    }

    fn sync_visibility(&mut self) {
        let s = prefs::get();
        let mut ov = overlap::evaluate(nacre_platform::wins::tracker::external_foreground(), std::process::id(), self.rect, self.area);
        let game_on = s.game_mode && ov.fullscreen;
        let want_tier = auto_tier(game_on);
        if want_tier != self.tier {
            self.tier = want_tier;
            let _ = self.popup.panel.set_tier(want_tier);
        }
        if ov.fullscreen && s.above_fullscreen {
            ov.fullscreen = false;
            ov.overlapped = false;
        }
        let dock_shown = crate::dock::is_shown_on(self.area);
        let popup_open = any_popup_open();
        let smart_hide = s.dock == Behavior::Smart && ov.overlapped && !dock_shown && !self.tracking && !popup_open;
        let show = s.dock_enabled && s.tray_pos != 1 && !ov.fullscreen && !smart_hide;
        if show != self.shown {
            self.shown = show;
            if show {
                unsafe {
                    let _ = KillTimer(Some(self.popup.hwnd), T_TRAY_HIDE);
                }
                if !self.popup.is_visible() {
                    let _ = self.popup.root().SetOffset(Vector3 { X: 0.0, Y: self.slide_y, Z: 0.0 });
                    self.popup.show();
                }
                crate::topmost::request_raise();
                self.animate_y(0.0);
            } else {
                self.animate_y(self.slide_y);
                unsafe {
                    SetTimer(Some(self.popup.hwnd), T_TRAY_HIDE, 300, None);
                }
            }
        }
    }

    fn item_at(&self, x: f32) -> Option<usize> {
        self.items.iter().position(|it| x >= it.x && x < it.x + it.w)
    }

    fn click_info(&self, idx: usize) -> Option<(ItemKind, Compositor, i32, i32, i32, f32)> {
        let it = self.items.get(idx)?;
        let anchor_x = self.rect.0 + (it.x + it.w / 2.0) as i32;
        Some((it.kind, self.comp.clone(), anchor_x, self.rect.2, self.rect.1, self.dpi))
    }
}

fn dispatch_click(kind: ItemKind, comp: &Compositor, anchor_x: i32, right_x: i32, top: i32, dpi: f32, right: bool) {
    match kind {
        ItemKind::Tray => {
            crate::volpopup::close();
            crate::controlcenter::close();
            crate::netmenu::close();
            let want_native = if prefs::get().native_tray { !right } else { right };
            if want_native {
                crate::traypopup::close();
                shell::taskbar::peek_tray();
            } else {
                crate::traypopup::toggle_at(comp, anchor_x, top, true, dpi);
            }
        }
        ItemKind::Wifi => {
            crate::traypopup::close();
            crate::volpopup::close();
            crate::controlcenter::close();
            let which = if right { crate::netmenu::Which::Bluetooth } else { crate::netmenu::Which::Wifi };
            crate::netmenu::show(comp, which, crate::netmenu::Anchor::AboveCorner(right_x, top), dpi);
        }
        ItemKind::Bluetooth => {
            crate::traypopup::close();
            crate::volpopup::close();
            crate::controlcenter::close();
            if right {
                crate::netmenu::close();
                toggle_bluetooth();
            } else {
                crate::netmenu::show(comp, crate::netmenu::Which::Bluetooth, crate::netmenu::Anchor::AboveCorner(right_x, top), dpi);
            }
        }
        ItemKind::Control => {
            crate::traypopup::close();
            crate::netmenu::close();
            if right {
                crate::volpopup::close();
                crate::controlcenter::toggle_above(top);
            } else {
                crate::controlcenter::close();
                crate::volpopup::toggle(comp, right_x, top, dpi);
            }
        }
        ItemKind::Battery => {
            crate::traypopup::close();
            crate::volpopup::close();
            crate::controlcenter::close();
            crate::netmenu::close();
            launch::open("ms-settings:batterysaver");
        }
        ItemKind::Clock => {
            crate::traypopup::close();
            crate::volpopup::close();
            crate::controlcenter::close();
            crate::netmenu::close();
            shell::taskbar::peek_notifications();
        }
    }
}

fn rebuild_all() {
    let Some((_, wifi_on, bt_on, wifi_bars)) = ctl_state() else { return };
    TRAYS.with(|c| {
        if let Ok(mut list) = c.try_borrow_mut() {
            for t in list.iter_mut() {
                t.rebuild(wifi_on, bt_on, wifi_bars);
            }
        }
    });
}

fn create_tray(
    comp: &Compositor,
    mon: Monitor,
    wifi_on: Option<bool>,
    bt_on: Option<bool>,
    wifi_bars: Option<u8>,
) -> windows_core::Result<Box<DockTray>> {
    let dpi = mon.scale() * prefs::ui_scale();
    let radius = 22.0 * dpi * prefs::round(Role::Dock);
    let mut popup = Popup::new(
        comp,
        w!("WinOSDockTray"),
        Some(proc),
        WINDOW_EX_STYLE(0),
        prefs::glass((10.0, 10.0), radius, Role::Dock),
    )?;
    let tier = auto_tier(false);
    popup.panel.set_tier(tier)?;
    let stage_anim = comp.CreateSpringScalarAnimation()?;
    stage_anim.SetDampingRatio(0.78)?;
    stage_anim.SetPeriod(TimeSpan { Duration: 150 * 10_000 })?;
    let _ = popup.root().SetOffset(Vector3 { X: 0.0, Y: 100.0, Z: 0.0 });
    let gfx = Gfx::shared(comp)?;
    let hl = comp.CreateSpriteVisual()?;
    hl.SetBrush(&comp.CreateColorBrushWithColor(Color { A: 36, R: 255, G: 255, B: 255 })?)?;
    hl.SetOpacity(0.0)?;
    let hl_geo = comp.CreateRoundedRectangleGeometry()?;
    hl.SetClip(&comp.CreateGeometricClipWithGeometry(&hl_geo)?)?;

    let mut dt = Box::new(DockTray {
        popup,
        comp: comp.clone(),
        gfx,
        dpi,
        area: mon.area,
        rect: (0, 0, 10, 10),
        radius,
        tier,
        shown: false,
        tracking: false,
        hover: None,
        stage_anim,
        slide_y: 100.0,
        hl,
        hl_geo,
        items: Vec::new(),
        cache: HashMap::new(),
        clock_surf: None,
        date_surf: None,
    });
    dt.rebuild(wifi_on, bt_on, wifi_bars);
    Ok(dt)
}

fn render_text_slot(
    gfx: &Gfx,
    slot: &mut Option<(String, CompositionDrawingSurface, i32, i32)>,
    text: &str,
    px: i32,
    weight: i32,
    rgb: [u8; 3],
) -> Option<(CompositionDrawingSurface, i32, i32)> {
    let key = format!("{px}|{weight}|{rgb:?}|{text}");
    if let Some((k, s, w, h)) = slot.as_ref() {
        if k == &key {
            return Some((s.clone(), *w, *h));
        }
    }
    let style = Style { px, weight };
    let (tw, th) = measure(text, &style);
    let bmp = render(text, &style, tw.max(2) + 2, th.max(2))?;
    let surf = gfx.surface_from_bgra(bmp.w, bmp.h, &recolor(&bmp, rgb)).ok()?;
    let (w, h) = (bmp.w as i32, bmp.h as i32);
    *slot = Some((key, surf.clone(), w, h));
    Some((surf, w, h))
}

fn sync_ctl_workers(want: bool) {
    CTL.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(ctl) = g.as_mut() {
                let hw = ctl._hwnd.0 as isize;
                if want {
                    if ctl.radios.is_none() {
                        ctl.radios = Some(radio::spawn(move || unsafe {
                            let _ = PostMessageW(Some(HWND(hw as *mut _)), WM_RADIO, WPARAM(0), LPARAM(0));
                        }));
                        ctl.wifi_bars = wifi::link().map(|l| l.1);
                        unsafe {
                            SetTimer(Some(ctl._hwnd), T_CLOCK, time::ms_to_next_minute().max(250), None);
                            SetTimer(Some(ctl._hwnd), T_SIG, 4000, None);
                        }
                    }
                } else if ctl.radios.is_some() {
                    ctl.radios = None;
                    ctl.wifi_bars = None;
                    unsafe {
                        let _ = KillTimer(Some(ctl._hwnd), T_CLOCK);
                        let _ = KillTimer(Some(ctl._hwnd), T_SIG);
                    }
                }
            }
        }
    });
}

fn sync_trays() {
    let s = prefs::get();
    let want = s.dock_enabled && s.tray_pos != 1;
    sync_ctl_workers(want);
    if !want {
        destroy_trays();
        return;
    }
    let want_mons = target_monitors();
    let needs_rebuild = TRAYS.with(|c| {
        let Ok(v) = c.try_borrow() else { return false };
        if v.len() != want_mons.len() {
            return true;
        }
        v.iter().zip(&want_mons).any(|(t, mon)| {
            let want_dpi = mon.scale() * prefs::ui_scale();
            (want_dpi - t.dpi).abs() > 0.01 || mon.area != t.area
        })
    });
    let Some((comp, wifi_on, bt_on, wifi_bars)) = ctl_state() else { return };
    if needs_rebuild {
        destroy_trays();
        let mut created = Vec::new();
        for mon in want_mons {
            match create_tray(&comp, mon, wifi_on, bt_on, wifi_bars) {
                Ok(t) => created.push(t),
                Err(e) => log::line("docktray", &format!("gagal: {e}")),
            }
        }
        TRAYS.with(|c| *c.borrow_mut() = created);
    } else {
        rebuild_all();
    }
}

unsafe extern "system" fn ctl_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_RADIO => {
            let (changed, notify) = CTL.with(|c| {
                c.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        g.as_mut().map(|ctl| {
                            let before_wifi = ctl.wifi_on;
                            let before_bt = ctl.bt_on;
                            if let Some(r) = &ctl.radios {
                                while let Ok(s) = r.snapshots.try_recv() {
                                    ctl.wifi_on = s.wifi;
                                    ctl.bt_on = s.bluetooth;
                                }
                            }
                            let diff = ctl.wifi_on != before_wifi || ctl.bt_on != before_bt;
                            let notify = std::mem::take(&mut ctl.toggled);
                            (diff, notify)
                        })
                    })
                    .unwrap_or((false, false))
            });
            if changed {
                rebuild_all();
            }
            if notify {
                crate::menubar::refresh_radios();
                crate::controlcenter::refresh_radios();
            }
            LRESULT(0)
        }
        WM_WINCHG => {
            TRAYS.with(|c| {
                if let Ok(mut list) = c.try_borrow_mut() {
                    for t in list.iter_mut() {
                        t.sync_visibility();
                    }
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_CLOCK => {
            let _ = unsafe { SetTimer(Some(hwnd), T_CLOCK, time::ms_to_next_minute().max(250), None) };
            rebuild_all();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_SIG => {
            let bars = wifi::link().map(|l| l.1);
            let changed = CTL.with(|c| {
                c.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| {
                        g.as_mut().map(|ctl| {
                            let diff = bars != ctl.wifi_bars;
                            ctl.wifi_bars = bars;
                            ctl.sig_ticks = ctl.sig_ticks.wrapping_add(1);
                            if ctl.sig_ticks % 3 == 0 {
                                if let Some(r) = &ctl.radios {
                                    let _ = r.commands.send(radio::Cmd::Refresh);
                                }
                            }
                            diff
                        })
                    })
                    .unwrap_or(false)
            });
            if changed {
                rebuild_all();
            } else {
                TRAYS.with(|c| {
                    if let Ok(mut list) = c.try_borrow_mut() {
                        for t in list.iter_mut() {
                            t.sync_visibility();
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_RECONF => {
            let _ = unsafe { KillTimer(Some(hwnd), T_RECONF) };
            sync_trays();
            LRESULT(0)
        }
        WM_RECONF => {
            let _ = unsafe { SetTimer(Some(hwnd), T_RECONF, 400, None) };
            LRESULT(0)
        }
        WM_SYS_REBUILD => {
            rebuild_all();
            LRESULT(0)
        }
        m if m == prefs::WM_PREFS => {
            sync_trays();
            LRESULT(0)
        }
        m if m == crate::services::WM_VOLUME => {
            rebuild_all();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let x = (lp.0 as i16) as f32;
            with_tray_hwnd(hwnd, |t| {
                if !t.tracking {
                    let mut tr = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    t.tracking = unsafe { TrackMouseEvent(&mut tr) }.is_ok();
                }
                let hit = t.item_at(x);
                if hit != t.hover {
                    t.set_hover(hit);
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let left_area = with_tray_hwnd(hwnd, |t| {
                t.tracking = false;
                t.set_hover(None);
                t.sync_visibility();
                t.area
            });
            if let Some(area) = left_area {
                crate::dock::on_tray_leave(area);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 as i16) as f32;
            let info = with_tray_hwnd(hwnd, |t| t.item_at(x).and_then(|i| t.click_info(i))).flatten();
            if let Some((kind, comp, anchor_x, right_x, top, dpi)) = info {
                dispatch_click(kind, &comp, anchor_x, right_x, top, dpi, false);
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            let x = (lp.0 as i16) as f32;
            let info = with_tray_hwnd(hwnd, |t| t.item_at(x).and_then(|i| t.click_info(i))).flatten();
            if let Some((kind, comp, anchor_x, right_x, top, dpi)) = info {
                dispatch_click(kind, &comp, anchor_x, right_x, top, dpi, true);
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == T_TRAY_HIDE => {
            let _ = unsafe { KillTimer(Some(hwnd), T_TRAY_HIDE) };
            with_tray_hwnd(hwnd, |t| {
                if !t.shown {
                    t.popup.hide();
                }
            });
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            let h = DT_CTL.load(Ordering::Relaxed);
            if h != 0 {
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as *mut _)), WM_RECONF, WPARAM(0), LPARAM(0));
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_SETTINGCHANGE | WM_POWERBROADCAST => {
            let h = DT_CTL.load(Ordering::Relaxed);
            if h != 0 {
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as *mut _)), WM_SYS_REBUILD, WPARAM(0), LPARAM(0));
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub fn init(comp: &Compositor) -> windows_core::Result<()> {
    let ctl_hwnd = unsafe {
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("WinOSDockTrayCtl");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(ctl_proc),
            hInstance: hi,
            lpszClassName: class,
            ..Default::default()
        });
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("winos-docktray-ctl"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hi),
            None,
        )?
    };
    let hw = ctl_hwnd.0 as isize;
    DT_CTL.store(hw, Ordering::Relaxed);

    CTL.with(|c| {
        *c.borrow_mut() = Some(Ctl {
            _hwnd: ctl_hwnd,
            comp: comp.clone(),
            radios: None,
            wifi_on: None,
            bt_on: None,
            wifi_bars: None,
            toggled: false,
            sig_ticks: 0,
        });
    });

    prefs::listen(ctl_hwnd);
    crate::services::register_docktray(ctl_hwnd);
    tracker::install(noop);
    tracker::install_fx(on_win_event);
    sync_trays();
    log::line("docktray", "siap");
    Ok(())
}

pub fn any_popup_open() -> bool {
    crate::volpopup::is_open() || crate::traypopup::is_open() || crate::netmenu::is_open() || crate::controlcenter::is_open()
}

pub fn sync_now() {
    TRAYS.with(|c| {
        if let Ok(mut list) = c.try_borrow_mut() {
            for t in list.iter_mut() {
                t.sync_visibility();
            }
        }
    });
}

pub fn is_tracking_on(area: Area) -> bool {
    TRAYS.with(|c| {
        c.try_borrow()
            .ok()
            .is_some_and(|list| list.iter().any(|t| t.area == area && t.tracking))
    })
}

pub fn contains_point(area: Area, x: i32, y: i32) -> bool {
    TRAYS.with(|c| {
        c.try_borrow().ok().is_some_and(|list| {
            list.iter().any(|t| {
                t.area == area
                    && t.shown
                    && x >= t.rect.0
                    && x < t.rect.2
                    && y >= t.rect.1
                    && y <= t.area.bottom()
            })
        })
    })
}

pub(crate) fn forward_dismiss(
    wp: WPARAM,
    lp: LPARAM,
    skip_left: Option<ItemKind>,
    skip_right: Option<ItemKind>,
) -> bool {
    let msg = wp.0 as u32;
    if msg != WM_LBUTTONDOWN && msg != WM_RBUTTONDOWN {
        return false;
    }
    let right = msg == WM_RBUTTONDOWN;
    let sx = (lp.0 as u32 & 0xFFFF) as u16 as i16 as i32;
    let sy = ((lp.0 as u32 >> 16) & 0xFFFF) as u16 as i16 as i32;
    let info = TRAYS.with(|c| {
        let Ok(list) = c.try_borrow() else { return None };
        for t in list.iter() {
            if !t.popup.is_visible() {
                continue;
            }
            let (l, top, r, b) = t.rect;
            if sx >= l && sx < r && sy >= top && sy < b {
                return t.item_at((sx - l) as f32).and_then(|i| t.click_info(i));
            }
        }
        None
    });
    let Some((kind, comp, anchor_x, right_x, top, dpi)) = info else { return false };
    if (!right && skip_left == Some(kind)) || (right && skip_right == Some(kind)) {
        return true;
    }
    dispatch_click(kind, &comp, anchor_x, right_x, top, dpi, right);
    sync_now();
    true
}
