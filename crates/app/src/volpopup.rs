use crate::popup::Popup;
use crate::{prefs, services};
use nacre_core::hud::slider;
use nacre_core::symbols::{self, Sym};
use nacre_platform::icons::Bitmap;
use nacre_platform::text::{measure, render, render_face, Style, ICON_FACE};
use nacre_platform::{audio, input, launch, log};
use nacre_ui::gfx::Gfx;
use nacre_ui::glass::{GlassParams, Tier};
use std::cell::RefCell;
use windows::core::w;
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionRoundedRectangleGeometry, CompositionStretch, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::Interface;
use windows_numerics::{Vector2, Vector3};

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_VOL_DISMISS: u32 = WM_APP + 25;
type Rect = (f32, f32, f32, f32);

#[derive(Clone)]
enum RowAct {
    Device(String),
    Settings,
}

struct VolPopup {
    popup: Popup,
    comp: Compositor,
    gfx: Gfx,
    dpi: f32,
    anchor_right: i32,
    anchor_top: i32,
    w: f32,
    h: f32,
    track: Rect,
    mute_btn: Rect,
    rows: Vec<(Rect, RowAct)>,
    hover: Option<usize>,
    tracking: bool,
    card_bg_layer: ContainerVisual,
    hover_bg: SpriteVisual,
    hover_geo: CompositionRoundedRectangleGeometry,
    fill: Option<SpriteVisual>,
    thumb: Vec<SpriteVisual>,
    badge_layer: ContainerVisual,
    dragging: bool,
    fg: [u8; 3],
    dark: bool,
}

thread_local! {
    static VOL: RefCell<Option<Box<VolPopup>>> = const { RefCell::new(None) };
}

fn with_vol<R>(f: impl FnOnce(&mut VolPopup) -> R) -> Option<R> {
    VOL.with(|c| c.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(|v| f(v))))
}

fn xy(lp: LPARAM) -> (f32, f32) {
    ((lp.0 as i16) as f32, ((lp.0 >> 16) as i16) as f32)
}

fn hit(r: Rect, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn split_device_name(name: &str) -> (&str, Option<&str>) {
    let t = name.trim();
    if let Some(without_end) = t.strip_suffix(')') {
        let mut depth = 1i32;
        for (i, ch) in without_end.char_indices().rev() {
            match ch {
                ')' => depth += 1,
                '(' => {
                    depth -= 1;
                    if depth == 0 {
                        let primary = t[..i].trim();
                        let sub = without_end[i + 1..].trim();
                        if !primary.is_empty() && !sub.is_empty() {
                            return (primary, Some(sub));
                        }
                        return (t, None);
                    }
                }
                _ => {}
            }
        }
    }
    (t, None)
}

fn device_glyph(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if ["headphone", "headset", "earbud", "earphone", "airpod", "buds", "tai nghe", "wireless"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "\u{E7F6}"
    } else if [
        "monitor", "hdmi", "displayport", "display", "nvidia high definition", "amd high definition",
        "intel", "tv", "lg", "asus", "gigabyte", "dell", "benq", "samsung", "aoc", "msi", "ultragear",
        "odyssey", "g25", "g27", "g32",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        "\u{E7F4}"
    } else if lower.contains("bluetooth") || lower.contains("hands-free") {
        "\u{E702}"
    } else {
        "\u{E7F5}"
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

fn set_rrect_size(v: &SpriteVisual, w: f32, h: f32) {
    let _ = v.SetSize(Vector2 { X: w, Y: h });
    if let Ok(clip) = v.Clip() {
        if let Ok(gc) = clip.cast::<windows::UI::Composition::CompositionGeometricClip>() {
            if let Ok(geo) = gc.Geometry() {
                if let Ok(rg) = geo.cast::<CompositionRoundedRectangleGeometry>() {
                    let _ = rg.SetSize(Vector2 { X: w, Y: h });
                }
            }
        }
    }
}

fn put_rrect(comp: &Compositor, parent: &ContainerVisual, r: Rect, rad: f32, c: Color) -> Option<SpriteVisual> {
    let go = || -> windows_core::Result<SpriteVisual> {
        let v = comp.CreateSpriteVisual()?;
        v.SetSize(Vector2 { X: r.2, Y: r.3 })?;
        v.SetOffset(Vector3 { X: r.0, Y: r.1, Z: 0.0 })?;
        v.SetBrush(&comp.CreateColorBrushWithColor(c)?)?;
        let g = comp.CreateRoundedRectangleGeometry()?;
        g.SetSize(Vector2 { X: r.2, Y: r.3 })?;
        g.SetCornerRadius(Vector2 { X: rad, Y: rad })?;
        let clip = comp.CreateGeometricClip()?;
        clip.SetGeometry(&g)?;
        v.SetClip(&clip)?;
        parent.Children()?.InsertAtTop(&v)?;
        Ok(v)
    };
    go().ok()
}

fn put_text(comp: &Compositor, gfx: &Gfx, parent: &ContainerVisual, text: &str, px: i32, weight: i32, rgb: [u8; 3], x: f32, y: f32, max_w: f32, op: f32) -> Option<SpriteVisual> {
    let style = Style { px, weight };
    let (tw, th) = measure(text, &style);
    let tw = (tw + 2).min(max_w.max(8.0) as i32);
    let bmp = render(text, &style, tw, th)?;
    let surf = gfx.surface_from_bgra(bmp.w, bmp.h, &recolor(&bmp, rgb)).ok()?;
    let br = comp.CreateSurfaceBrushWithSurface(&surf).ok()?;
    let _ = br.SetStretch(CompositionStretch::None);
    let sp = comp.CreateSpriteVisual().ok()?;
    let _ = sp.SetBrush(&br);
    let _ = sp.SetSize(Vector2 { X: bmp.w as f32, Y: bmp.h as f32 });
    let _ = sp.SetOffset(Vector3 { X: x.round(), Y: y.round(), Z: 0.0 });
    let _ = sp.SetOpacity(op);
    let _ = parent.Children().and_then(|k| k.InsertAtTop(&sp));
    Some(sp)
}

fn put_sym(comp: &Compositor, gfx: &Gfx, parent: &ContainerVisual, s: Sym, px: i32, rgb: [u8; 3], cx: f32, cy: f32, op: f32) {
    let n = px.max(8) as u32;
    let data = symbols::render(s, n, rgb);
    let Some((cd, cw, ch)) = symbols::crop_ink(&data, n, n) else { return };
    let Ok(surf) = gfx.surface_from_bgra(cw, ch, &cd) else { return };
    let Ok(br) = comp.CreateSurfaceBrushWithSurface(&surf) else { return };
    let _ = br.SetStretch(CompositionStretch::None);
    let Ok(sp) = comp.CreateSpriteVisual() else { return };
    let _ = sp.SetBrush(&br);
    let _ = sp.SetSize(Vector2 { X: cw as f32, Y: ch as f32 });
    let _ = sp.SetOffset(Vector3 { X: (cx - cw as f32 / 2.0).round(), Y: (cy - ch as f32 / 2.0).round(), Z: 0.0 });
    let _ = sp.SetOpacity(op);
    let _ = parent.Children().and_then(|k| k.InsertAtTop(&sp));
}

fn put_glyph(comp: &Compositor, gfx: &Gfx, parent: &ContainerVisual, g: &str, px: i32, rgb: [u8; 3], cx: f32, cy: f32, op: f32) {
    let b = (px as f32 * 1.7) as i32;
    let Some(bmp) = render_face(g, &Style { px, weight: 400 }, ICON_FACE, b, b) else { return };
    let Some((cd, cw, ch)) = crop_recolor(&bmp, rgb) else { return };
    let Ok(surf) = gfx.surface_from_bgra(cw, ch, &cd) else { return };
    let Ok(br) = comp.CreateSurfaceBrushWithSurface(&surf) else { return };
    let _ = br.SetStretch(CompositionStretch::None);
    let Ok(sp) = comp.CreateSpriteVisual() else { return };
    let _ = sp.SetBrush(&br);
    let _ = sp.SetSize(Vector2 { X: cw as f32, Y: ch as f32 });
    let _ = sp.SetOffset(Vector3 { X: (cx - cw as f32 / 2.0).round(), Y: (cy - ch as f32 / 2.0).round(), Z: 0.0 });
    let _ = sp.SetOpacity(op);
    let _ = parent.Children().and_then(|k| k.InsertAtTop(&sp));
}

fn rect_for(anchor_right: i32, anchor_top: i32, w: f32, h: f32) -> (i32, i32, i32, i32) {
    let (wi, hi) = (w.ceil() as i32, h.ceil() as i32);
    let mon = nacre_platform::monitors::at(anchor_right - 1, anchor_top - 1).area;
    let px = mon.clamp_x(anchor_right - wi, wi, 6);
    let py = (anchor_top - hi - 6).clamp(mon.y + 6, (mon.bottom() - hi - 6).max(mon.y + 6));
    (px, py, wi, hi)
}

impl VolPopup {
    fn knob_sz(&self) -> (f32, f32) {
        (24.0 * self.dpi, 17.0 * self.dpi)
    }

    fn slider_frac(&self, x: f32) -> f32 {
        let (kw, _) = self.knob_sz();
        slider::value_at(x, self.track.0 + kw / 2.0, (self.track.2 - kw).max(1.0), false)
    }

    fn set_hover(&mut self, idx: Option<usize>) {
        if self.hover == idx {
            return;
        }
        self.hover = idx;
        let d = self.dpi;
        match idx.and_then(|i| self.rows.get(i)) {
            Some((r, act)) => {
                let rad = match act {
                    RowAct::Device(_) => 11.0 * d,
                    RowAct::Settings => 10.0 * d,
                };
                let _ = self.hover_bg.SetSize(Vector2 { X: r.2, Y: r.3 });
                let _ = self.hover_bg.SetOffset(Vector3 { X: r.0, Y: r.1, Z: 0.0 });
                let _ = self.hover_geo.SetSize(Vector2 { X: r.2, Y: r.3 });
                let _ = self.hover_geo.SetCornerRadius(Vector2 { X: rad, Y: rad });
                let _ = self.hover_bg.SetOpacity(1.0);
            }
            None => {
                let _ = self.hover_bg.SetOpacity(0.0);
            }
        }
    }

    fn update_slider_visual(&mut self, frac: f32) {
        let d = self.dpi;
        let th = 9.0 * d;
        let (kw, kh) = self.knob_sz();
        let kx = slider::pos_of(frac, self.track.0 + kw / 2.0, (self.track.2 - kw).max(1.0), false);
        let cy = self.track.1 + self.track.3 / 2.0;
        if let Some(fill) = &self.fill {
            set_rrect_size(fill, (kx - self.track.0).max(th), th);
        }
        for (j, s) in self.thumb.iter().enumerate() {
            let inset = [-1.5, 0.0][j.min(1)] * d;
            let _ = s.SetOffset(Vector3 {
                X: kx - kw / 2.0 + inset,
                Y: cy - kh / 2.0 + inset,
                Z: 0.0,
            });
        }
        if let Ok(k) = self.badge_layer.Children() {
            let _ = k.RemoveAll();
        }
        let muted = audio::latest().muted;
        let text = if muted {
            prefs::tr("Mati").to_string()
        } else {
            format!("{}%", (frac * 100.0).round() as i32)
        };
        let style = Style { px: (11.5 * d).round() as i32, weight: 600 };
        let (tw, th_txt) = measure(&text, &style);
        let bw = (tw as f32 + 18.0 * d).max(40.0 * d);
        let bh = 24.0 * d;
        let bx = self.w - 16.0 * d - bw;
        let by = 12.0 * d;
        let rim = if muted {
            Color { A: 72, R: 255, G: 90, B: 82 }
        } else {
            Color { A: 28, R: self.fg[0], G: self.fg[1], B: self.fg[2] }
        };
        let bg = if muted {
            if self.dark { Color { A: 76, R: 255, G: 84, B: 76 } } else { Color { A: 36, R: 220, G: 48, B: 42 } }
        } else {
            Color { A: if self.dark { 22 } else { 16 }, R: self.fg[0], G: self.fg[1], B: self.fg[2] }
        };
        let txt_col = if muted {
            if self.dark { [255, 136, 130] } else { [195, 38, 34] }
        } else {
            self.fg
        };
        let _ = put_rrect(&self.comp, &self.badge_layer, (bx - 1.0, by - 1.0, bw + 2.0, bh + 2.0), bh / 2.0 + 1.0, rim);
        let _ = put_rrect(&self.comp, &self.badge_layer, (bx, by, bw, bh), bh / 2.0, bg);
        let _ = put_text(
            &self.comp,
            &self.gfx,
            &self.badge_layer,
            &text,
            style.px,
            style.weight,
            txt_col,
            bx + (bw - tw as f32) / 2.0,
            by + (bh - th_txt as f32) / 2.0,
            bw,
            if muted { 0.98 } else { 0.9 },
        );
    }

    fn rebuild(&mut self, rearm_dismiss: bool) {
        let d = self.dpi;
        let pad = 16.0 * d;
        let devs = audio::outputs();
        let shown: Vec<audio::OutputDevice> = devs.into_iter().take(6).collect();
        let row_h = 44.0 * d;
        let row_gap = 2.0 * d;
        let card_pad = 4.0 * d;
        let dev_inner_h = if shown.is_empty() {
            34.0 * d
        } else {
            shown.len() as f32 * row_h + (shown.len().saturating_sub(1)) as f32 * row_gap
        };
        let group_y = 124.0 * d;
        let group_h = card_pad * 2.0 + dev_inner_h;
        let foot_y = group_y + group_h + 10.0 * d;
        let foot_h = 32.0 * d;
        let h = (foot_y + foot_h + 10.0 * d).round();
        self.h = h;

        let (px, py, wi, hi) = rect_for(self.anchor_right, self.anchor_top, self.w, self.h);
        let size_changed = self.popup.rect != (px, py, wi, hi);
        let look = prefs::look(prefs::Role::Themed);
        self.fg = look.fg;
        self.dark = look.dark;
        let radius = 22.0 * d;
        let base = GlassParams::dark((self.w, self.h), radius);
        let mut gp = prefs::apply(base, &look);
        gp.tint.A = gp.tint.A.max(if look.dark { 158 } else { 188 });
        let _ = self.popup.set_rect(px, py, wi, hi);
        let _ = self.popup.panel.set_params(gp);
        let _ = self.popup.panel.set_radius(radius);
        if size_changed && rearm_dismiss {
            input::begin_dismiss((px, py, px + wi, py + hi), self.popup.hwnd.0 as isize, WM_VOL_DISMISS);
        }

        let hl_col = if look.dark { Color { A: 22, R: 255, G: 255, B: 255 } } else { Color { A: 14, R: 0, G: 0, B: 0 } };
        if let Ok(br) = self.comp.CreateColorBrushWithColor(hl_col) {
            let _ = self.hover_bg.SetBrush(&br);
        }
        let _ = self.hover_bg.SetOpacity(0.0);

        if let Ok(k) = self.card_bg_layer.Children() {
            let _ = k.RemoveAll();
        }
        if let Ok(k) = self.popup.content.Children() {
            let _ = k.RemoveAll();
        }
        let _ = self.popup.content.Children().and_then(|k| k.InsertAtTop(&self.card_bg_layer));
        let _ = self.popup.content.Children().and_then(|k| k.InsertAtTop(&self.hover_bg));
        let _ = self.popup.content.Children().and_then(|k| k.InsertAtTop(&self.badge_layer));
        self.fill = None;
        self.thumb.clear();
        self.rows.clear();
        self.hover = None;

        let vol = audio::latest();
        let fg = self.fg;
        let dark = self.dark;
        let accent = prefs::accent();
        let card_col = Color { A: if dark { 14 } else { 10 }, R: fg[0], G: fg[1], B: fg[2] };

        let _ = put_text(&self.comp, &self.gfx, &self.popup.content, prefs::tr("Suara"), (14.5 * d).round() as i32, 700, fg, pad, 14.0 * d, 140.0 * d, 0.98);

        let vol_card: Rect = (pad, 44.0 * d, self.w - 2.0 * pad, 48.0 * d);
        let _ = put_rrect(&self.comp, &self.card_bg_layer, vol_card, 15.0 * d, card_col);
        let cy = vol_card.1 + vol_card.3 / 2.0;

        let btn_d = 32.0 * d;
        let btn_r: Rect = (vol_card.0 + 8.0 * d, cy - btn_d / 2.0, btn_d, btn_d);
        self.mute_btn = btn_r;
        let btn_bg = if vol.muted {
            if dark { Color { A: 225, R: 255, G: 84, B: 76 } } else { Color { A: 235, R: 220, G: 48, B: 42 } }
        } else {
            Color { A: if dark { 28 } else { 18 }, R: fg[0], G: fg[1], B: fg[2] }
        };
        let _ = put_rrect(&self.comp, &self.popup.content, btn_r, btn_d / 2.0, btn_bg);
        let sym = if vol.muted { Sym::SpeakerMute } else if vol.level < 0.35 { Sym::Speaker } else { Sym::SpeakerWave };
        let sym_col = if vol.muted { [255, 255, 255] } else { fg };
        put_sym(&self.comp, &self.gfx, &self.popup.content, sym, (16.5 * d).round() as i32, sym_col, btn_r.0 + btn_d / 2.0, cy, 0.96);

        let hi_cx = vol_card.0 + vol_card.2 - 14.0 * d;
        put_sym(&self.comp, &self.gfx, &self.popup.content, Sym::SpeakerWave, (14.5 * d).round() as i32, fg, hi_cx, cy, 0.55);

        let tx = btn_r.0 + btn_d + 11.0 * d;
        let tw = (vol_card.0 + vol_card.2 - 28.0 * d - tx).max(40.0 * d);
        let th = 9.0 * d;
        let ty = cy - th / 2.0;
        let track_col = Color { A: if dark { 38 } else { 26 }, R: fg[0], G: fg[1], B: fg[2] };
        let _ = put_rrect(&self.comp, &self.popup.content, (tx, ty, tw, th), th / 2.0, track_col);

        let frac = if vol.muted { 0.0 } else { vol.level };
        let (kw, kh) = self.knob_sz();
        let kx = slider::pos_of(frac, tx + kw / 2.0, (tw - kw).max(1.0), false);
        let fill_col = if vol.muted {
            Color { A: 110, R: fg[0], G: fg[1], B: fg[2] }
        } else {
            prefs::accent_c(245)
        };
        self.fill = put_rrect(&self.comp, &self.popup.content, (tx, ty, (kx - tx).max(th), th), th / 2.0, fill_col);
        self.track = (tx, ty - 12.0 * d, tw, th + 24.0 * d);

        let sh = 1.5 * d;
        for (inset, col) in [(-sh, Color { A: 78, R: 0, G: 0, B: 0 }), (0.0, Color { A: 255, R: 255, G: 255, B: 255 })] {
            let (kw_i, kh_i) = (kw - 2.0 * inset, kh - 2.0 * inset);
            if let Some(v) = put_rrect(&self.comp, &self.popup.content, (kx - kw_i / 2.0, cy - kh_i / 2.0, kw_i, kh_i), kh_i / 2.0, col) {
                self.thumb.push(v);
            }
        }
        self.update_slider_visual(frac);

        let _ = put_text(&self.comp, &self.gfx, &self.popup.content, "Output", (11.5 * d).round() as i32, 600, fg, pad + 2.0 * d, 104.0 * d, 120.0 * d, 0.58);
        let count_lbl = match shown.len() {
            1 => "1 device".to_string(),
            n => format!("{n} devices"),
        };
        let cnt_style = Style { px: (10.5 * d).round() as i32, weight: 500 };
        let (cnt_w, _) = measure(&count_lbl, &cnt_style);
        let _ = put_text(&self.comp, &self.gfx, &self.popup.content, &count_lbl, cnt_style.px, cnt_style.weight, fg, self.w - pad - 2.0 * d - cnt_w as f32, 105.0 * d, 90.0 * d, 0.42);

        let group_r: Rect = (pad, group_y, self.w - 2.0 * pad, group_h);
        let _ = put_rrect(&self.comp, &self.card_bg_layer, group_r, 15.0 * d, card_col);

        if shown.is_empty() {
            let _ = put_text(&self.comp, &self.gfx, &self.popup.content, "No audio output devices", (12.0 * d).round() as i32, 400, fg, pad + 10.0 * d, group_y + card_pad + 8.0 * d, self.w - 2.0 * pad - 20.0 * d, 0.55);
        } else {
            let mut ry = group_y + card_pad;
            let disc_d = 30.0 * d;
            let count = shown.len();
            for (idx, dev) in shown.iter().enumerate() {
                let r_row: Rect = (group_r.0 + card_pad, ry, group_r.2 - 2.0 * card_pad, row_h);
                let rcy = ry + row_h / 2.0;
                if dev.active {
                    let active_tint = prefs::accent_c(if dark { 34 } else { 22 });
                    let _ = put_rrect(&self.comp, &self.card_bg_layer, r_row, 11.0 * d, active_tint);
                }
                let disc_r: Rect = (r_row.0 + 8.0 * d, rcy - disc_d / 2.0, disc_d, disc_d);
                let disc_bg = if dev.active {
                    prefs::accent_c(255)
                } else {
                    Color { A: if dark { 24 } else { 16 }, R: fg[0], G: fg[1], B: fg[2] }
                };
                let _ = put_rrect(&self.comp, &self.popup.content, disc_r, disc_d / 2.0, disc_bg);
                let ic_col = if dev.active { [255, 255, 255] } else { fg };
                put_glyph(&self.comp, &self.gfx, &self.popup.content, device_glyph(&dev.name), (14.5 * d).round() as i32, ic_col, disc_r.0 + disc_d / 2.0, rcy, 0.98);

                let tx_dev = disc_r.0 + disc_d + 10.0 * d;
                let max_nw = (r_row.0 + r_row.2 - 28.0 * d - tx_dev).max(40.0 * d);
                let (title, sub) = split_device_name(&dev.name);
                let t_style = Style { px: (12.5 * d).round() as i32, weight: if dev.active { 600 } else { 500 } };
                let (_, t_th) = measure(title, &t_style);
                if let Some(sub) = sub {
                    let s_style = Style { px: (10.5 * d).round() as i32, weight: 400 };
                    let (_, s_th) = measure(sub, &s_style);
                    let line_gap = (1.5 * d).round();
                    let total_th = t_th as f32 + line_gap + s_th as f32;
                    let top_ty = rcy - total_th / 2.0;
                    let _ = put_text(&self.comp, &self.gfx, &self.popup.content, title, t_style.px, t_style.weight, fg, tx_dev, top_ty, max_nw, if dev.active { 0.98 } else { 0.9 });
                    let _ = put_text(&self.comp, &self.gfx, &self.popup.content, sub, s_style.px, s_style.weight, fg, tx_dev, top_ty + t_th as f32 + line_gap, max_nw, 0.56);
                } else {
                    let _ = put_text(&self.comp, &self.gfx, &self.popup.content, title, t_style.px, t_style.weight, fg, tx_dev, rcy - t_th as f32 / 2.0, max_nw, if dev.active { 0.98 } else { 0.9 });
                }

                if dev.active {
                    put_sym(&self.comp, &self.gfx, &self.popup.content, Sym::Check, (13.0 * d).round() as i32, accent, r_row.0 + r_row.2 - 14.0 * d, rcy, 0.98);
                }
                if idx + 1 < count && !dev.active && !shown[idx + 1].active {
                    let div_x = tx_dev;
                    let div_w = (r_row.0 + r_row.2 - 10.0 * d - div_x).max(20.0 * d);
                    let _ = put_rrect(&self.comp, &self.popup.content, (div_x, ry + row_h + row_gap / 2.0, div_w, 1.0), 0.5, Color { A: 16, R: fg[0], G: fg[1], B: fg[2] });
                }
                self.rows.push((r_row, RowAct::Device(dev.id.clone())));
                ry += row_h + row_gap;
            }
        }

        let foot_r: Rect = (pad, foot_y, self.w - 2.0 * pad, foot_h);
        let _ = put_rrect(&self.comp, &self.card_bg_layer, foot_r, 10.0 * d, Color { A: if dark { 10 } else { 7 }, R: fg[0], G: fg[1], B: fg[2] });
        let foot_cy = foot_y + foot_h / 2.0;
        put_sym(&self.comp, &self.gfx, &self.popup.content, Sym::Gear, (13.0 * d).round() as i32, fg, foot_r.0 + 16.0 * d, foot_cy, 0.72);
        let f_style = Style { px: (12.5 * d).round() as i32, weight: 500 };
        let (_, f_th) = measure("Sound Settings…", &f_style);
        let _ = put_text(&self.comp, &self.gfx, &self.popup.content, "Sound Settings…", f_style.px, f_style.weight, fg, foot_r.0 + 32.0 * d, foot_cy - f_th as f32 / 2.0, foot_r.2 - 54.0 * d, 0.88);
        put_sym(&self.comp, &self.gfx, &self.popup.content, Sym::ChevronRight, (11.0 * d).round() as i32, fg, foot_r.0 + foot_r.2 - 14.0 * d, foot_cy, 0.52);
        self.rows.push((foot_r, RowAct::Settings));
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let (x, y) = xy(lp);
            let slide = with_vol(|v| {
                if v.dragging {
                    let f = v.slider_frac(x);
                    v.update_slider_visual(f);
                    return Some(f);
                }
                if !v.tracking {
                    let mut tr = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    v.tracking = unsafe { TrackMouseEvent(&mut tr) }.is_ok();
                }
                let hit_row = v.rows.iter().position(|(r, _)| hit(*r, x, y));
                v.set_hover(hit_row);
                None
            })
            .flatten();
            if let Some(f) = slide {
                services::set_volume(f);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_vol(|v| {
                v.tracking = false;
                v.set_hover(None);
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = xy(lp);
            enum Act {
                Mute,
                Slide(f32),
                Row(RowAct),
                None,
            }
            let act = with_vol(|v| {
                if hit(v.mute_btn, x, y) {
                    Act::Mute
                } else if hit(v.track, x, y) {
                    v.dragging = true;
                    let f = v.slider_frac(x);
                    v.update_slider_visual(f);
                    Act::Slide(f)
                } else if let Some((_, act)) = v.rows.iter().find(|(r, _)| hit(*r, x, y)) {
                    Act::Row(act.clone())
                } else {
                    Act::None
                }
            })
            .unwrap_or(Act::None);
            match act {
                Act::Mute => {
                    services::toggle_mute();
                    with_vol(|v| v.rebuild(true));
                }
                Act::Slide(f) => {
                    unsafe {
                        SetCapture(hwnd);
                    }
                    services::set_volume(f);
                }
                Act::Row(RowAct::Device(id)) => {
                    services::set_audio_output(id);
                }
                Act::Row(RowAct::Settings) => {
                    close();
                    launch::open("ms-settings:sound");
                }
                Act::None => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let was = with_vol(|v| {
                let d = v.dragging;
                v.dragging = false;
                d
            })
            .unwrap_or(false);
            if was {
                let _ = unsafe { ReleaseCapture() };
                with_vol(|v| v.rebuild(true));
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            with_vol(|v| {
                if v.dragging {
                    v.dragging = false;
                    v.rebuild(true);
                }
            });
            LRESULT(0)
        }
        m if m == services::WM_VOLUME => {
            with_vol(|v| {
                if !v.dragging {
                    v.rebuild(true);
                }
            });
            LRESULT(0)
        }
        m if m == prefs::WM_PREFS => {
            with_vol(|v| v.rebuild(true));
            LRESULT(0)
        }
        WM_VOL_DISMISS => {
            close();
            if !crate::docktray::forward_dismiss(wp, lp, Some(crate::docktray::ItemKind::Control), None) {
                crate::menubar::forward_dismiss(wp, lp, None);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub fn is_open() -> bool {
    VOL.with(|c| c.try_borrow().ok().is_some_and(|b| b.is_some()))
}

pub fn close() {
    let taken = VOL.with(|c| c.try_borrow_mut().ok().and_then(|mut b| b.take()));
    if let Some(v) = taken {
        services::register_volpopup(HWND::default());
        prefs::unlisten(v.popup.hwnd);
        input::end_dismiss();
        v.popup.hide();
        drop(v);
        crate::docktray::sync_now();
        nacre_platform::sys::trim_later(8_000);
    }
}

pub fn toggle(comp: &Compositor, anchor_right: i32, anchor_top: i32, dpi: f32) {
    let was_open = VOL.with(|c| c.borrow().is_some());
    close();
    if was_open {
        return;
    }
    if let Err(e) = open(comp, anchor_right, anchor_top, dpi) {
        log::line("volpopup", &format!("gagal: {e}"));
    }
}

fn open(comp: &Compositor, anchor_right: i32, anchor_top: i32, dpi: f32) -> windows_core::Result<()> {
    services::refresh_audio();
    let radius = 22.0 * dpi;
    let w = (332.0 * dpi).round();
    let h = (240.0 * dpi).round();
    let (px, py, wi, hi) = rect_for(anchor_right, anchor_top, w, h);

    let look = prefs::look(prefs::Role::Themed);
    let mut gp = prefs::apply(GlassParams::dark((w, h), radius), &look);
    gp.tint.A = gp.tint.A.max(if look.dark { 158 } else { 188 });

    let mut popup = Popup::new(comp, w!("WinOSVolPopup"), Some(proc), WINDOW_EX_STYLE(0), gp)?;
    let _ = popup.panel.set_tier(Tier::Full);
    let gfx = Gfx::shared(comp)?;
    popup.set_rect(px, py, wi, hi)?;
    popup.panel.set_radius(radius)?;

    let card_bg_layer = comp.CreateContainerVisual()?;
    let hover_bg = comp.CreateSpriteVisual()?;
    hover_bg.SetBrush(&comp.CreateColorBrushWithColor(Color { A: 22, R: 255, G: 255, B: 255 })?)?;
    hover_bg.SetOpacity(0.0)?;
    let hover_geo = comp.CreateRoundedRectangleGeometry()?;
    hover_bg.SetClip(&comp.CreateGeometricClipWithGeometry(&hover_geo)?)?;
    let badge_layer = comp.CreateContainerVisual()?;

    let hwnd = popup.hwnd;
    let mut vp = Box::new(VolPopup {
        popup,
        comp: comp.clone(),
        gfx,
        dpi,
        anchor_right,
        anchor_top,
        w,
        h,
        track: (0.0, 0.0, 0.0, 0.0),
        mute_btn: (0.0, 0.0, 0.0, 0.0),
        rows: Vec::new(),
        hover: None,
        tracking: false,
        card_bg_layer,
        hover_bg,
        hover_geo,
        fill: None,
        thumb: Vec::new(),
        badge_layer,
        dragging: false,
        fg: look.fg,
        dark: look.dark,
    });
    vp.rebuild(false);
    let (rx, ry, rw, rh) = vp.popup.rect;
    vp.popup.show();
    vp.popup.fade_in(comp, false);

    VOL.with(|c| *c.borrow_mut() = Some(vp));
    prefs::listen(hwnd);
    services::register_volpopup(hwnd);
    input::begin_dismiss((rx, ry, rx + rw, ry + rh), hwnd.0 as isize, WM_VOL_DISMISS);
    Ok(())
}
