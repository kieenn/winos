use crate::popup::Popup;
use nacre_platform::text::{render, Style};
use nacre_platform::wins::thumbnail;
use nacre_ui::gfx::Gfx;
use nacre_ui::glass::GlassParams;
use std::cell::{Cell as FlagCell, RefCell};
use windows::core::w;
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionColorBrush, CompositionDrawingSurface, CompositionRoundedRectangleGeometry,
    CompositionStretch, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::Result;
use windows_numerics::{Vector2, Vector3};

pub const PREVIEW_CLICK: u32 = WM_APP + 7;
pub const PREVIEW_ENTER: u32 = WM_APP + 8;
pub const PREVIEW_LEAVE: u32 = WM_APP + 9;
pub const PREVIEW_CLOSE: u32 = WM_APP + 10;
pub const PREVIEW_MIN: u32 = WM_APP + 11;
const WM_MOUSELEAVE: u32 = 0x02A3;

struct PreviewState {
    target: isize,
    inside: FlagCell<bool>,
    hover: FlagCell<Option<usize>>,
    hover_btn: FlagCell<u8>,
    boxes: RefCell<Vec<(i32, i32, f32, isize)>>,
    highlight: SpriteVisual,
    clip_geo: CompositionRoundedRectangleGeometry,
    btns: ContainerVisual,
    close_btn: SpriteVisual,
    close_bg: CompositionColorBrush,
    card_w: FlagCell<f32>,
    card_y: FlagCell<f32>,
    btn_sz: i32,
    btn_pad: i32,
}

const CLOSE_IDLE: Color = Color { A: 150, R: 32, G: 36, B: 44 };
const CLOSE_HOVER: Color = Color { A: 230, R: 222, G: 66, B: 74 };

fn update_btn_hover(st: &PreviewState, b: u8) {
    if st.hover_btn.get() == b {
        return;
    }
    st.hover_btn.set(b);
    let s = if b == 1 { Vector3 { X: 1.12, Y: 1.12, Z: 1.0 } } else { Vector3 { X: 1.0, Y: 1.0, Z: 1.0 } };
    let _ = st.close_btn.SetScale(s);
    let _ = st.close_bg.SetColor(if b == 1 { CLOSE_HOVER } else { CLOSE_IDLE });
}

fn close_icon_bgra(sz: i32, dpi: f32) -> Vec<u8> {
    let mut buf = vec![0u8; (sz * sz * 4) as usize];
    let c = (sz as f32 - 1.0) * 0.5;
    let r = sz as f32 * 0.5 - 0.7;
    let arm = sz as f32 * 0.21;
    let stroke = (0.48 * dpi).max(0.45);
    let seg_dist = |px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32| -> f32 {
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((px - ax - t * dx).powi(2) + (py - ay - t * dy).powi(2)).sqrt()
    };
    for y in 0..sz {
        for x in 0..sz {
            let (fx, fy) = (x as f32, y as f32);
            let d_rim = (((fx - c).powi(2) + (fy - c).powi(2)).sqrt() - r).abs();
            let rim_a = (1.0 - d_rim).clamp(0.0, 1.0) * 0.24;
            let d_x = seg_dist(fx, fy, c - arm, c - arm, c + arm, c + arm)
                .min(seg_dist(fx, fy, c + arm, c - arm, c - arm, c + arm));
            let x_a = (stroke + 0.55 - d_x).clamp(0.0, 1.0) * 0.92;
            let a = (x_a.max(rim_a) * 255.0).round() as u8;
            let i = ((y * sz + x) * 4) as usize;
            buf[i] = a;
            buf[i + 1] = a;
            buf[i + 2] = a;
            buf[i + 3] = a;
        }
    }
    buf
}

fn close_rect(st: &PreviewState, hx: f32) -> (i32, i32, i32, i32) {
    let right = hx as i32 + st.card_w.get() as i32 - st.btn_pad;
    let top = st.card_y.get() as i32 + st.btn_pad;
    let bs = st.btn_sz;
    let cx = right - bs;
    (cx, top, cx + bs, top + bs)
}

fn in_rect(x: i32, y: i32, r: (i32, i32, i32, i32)) -> bool {
    x >= r.0 && x < r.2 && y >= r.1 && y < r.3
}

fn update_hover(st: &PreviewState, idx: Option<usize>) {
    if st.hover.get() == idx {
        return;
    }
    st.hover.set(idx);
    match idx {
        Some(i) => {
            if let Some(&(_, _, hx, _)) = st.boxes.borrow().get(i) {
                let cy = st.card_y.get();
                let _ = st.highlight.SetOffset(Vector3 { X: hx, Y: cy, Z: 0.0 });
                let _ = st.highlight.SetOpacity(1.0);
                let bx = hx + st.card_w.get() - (st.btn_sz + st.btn_pad) as f32;
                let _ = st.btns.SetOffset(Vector3 { X: bx, Y: cy + st.btn_pad as f32, Z: 0.0 });
                let _ = st.btns.SetOpacity(1.0);
            }
        }
        None => {
            let _ = st.highlight.SetOpacity(0.0);
            let _ = st.btns.SetOpacity(0.0);
            update_btn_hover(st, 0);
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *const PreviewState;
    if ptr.is_null() {
        return DefWindowProcW(h, m, w, l);
    }
    let st = &*ptr;
    let target = HWND(st.target as *mut _);
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if !st.inside.replace(true) {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
                let _ = PostMessageW(Some(target), PREVIEW_ENTER, WPARAM(0), LPARAM(0));
            }
            let x = (l.0 as i16) as i32;
            let y = ((l.0 >> 16) as i16) as i32;
            let hit = st.boxes.borrow().iter().position(|&(left, right, _, _)| x >= left && x < right);
            update_hover(st, hit);
            let b = if let Some(i) = hit {
                if let Some(&(_, _, hx, _)) = st.boxes.borrow().get(i) {
                    if in_rect(x, y, close_rect(st, hx)) { 1 } else { 0 }
                } else {
                    0
                }
            } else {
                0
            };
            update_btn_hover(st, b);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            st.inside.set(false);
            update_hover(st, None);
            let _ = PostMessageW(Some(target), PREVIEW_LEAVE, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (l.0 as i16) as i32;
            let y = ((l.0 >> 16) as i16) as i32;
            if let Some(i) = st.hover.get() {
                if let Some(&(_, _, hx, win_hwnd)) = st.boxes.borrow().get(i) {
                    if in_rect(x, y, close_rect(st, hx)) {
                        let _ = PostMessageW(Some(target), PREVIEW_CLOSE, WPARAM(win_hwnd as usize), LPARAM(0));
                        return LRESULT(0);
                    }
                }
            }
            let _ = PostMessageW(Some(target), PREVIEW_CLICK, WPARAM(x as isize as usize), LPARAM(0));
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

struct Cell {
    left: i32,
    right: i32,
    hwnd: isize,
    thumb: Option<isize>,
}

pub struct Preview {
    popup: Popup,
    cells: Vec<Cell>,
    dpi: f32,
}

impl Preview {
    pub fn new(comp: &Compositor, dock_hwnd: HWND, dpi: f32) -> Result<Preview> {
        let popup = Popup::new(
            comp,
            w!("NacrePreview"),
            Some(proc),
            WINDOW_EX_STYLE(0),
            crate::prefs::glass((10.0, 10.0), 18.0 * dpi, crate::prefs::Role::Dark),
        )?;
        let highlight = comp.CreateSpriteVisual()?;
        highlight.SetBrush(&comp.CreateColorBrushWithColor(Color { A: 38, R: 255, G: 255, B: 255 })?)?;
        highlight.SetOpacity(0.0)?;
        let clip_geo = comp.CreateRoundedRectangleGeometry()?;
        clip_geo.SetCornerRadius(Vector2 { X: 12.0 * dpi, Y: 12.0 * dpi })?;
        let clip = comp.CreateGeometricClipWithGeometry(&clip_geo)?;
        highlight.SetClip(&clip)?;
        let btn_sz = (18.0 * dpi).round() as i32;
        let btn_pad = (6.0 * dpi).round() as i32;
        let btns = comp.CreateContainerVisual()?;
        btns.SetOpacity(0.0)?;
        let close_bg = comp.CreateColorBrushWithColor(CLOSE_IDLE)?;
        let close_btn = comp.CreateSpriteVisual()?;
        close_btn.SetBrush(&close_bg)?;
        close_btn.SetSize(Vector2 { X: btn_sz as f32, Y: btn_sz as f32 })?;
        close_btn.SetCenterPoint(Vector3 { X: btn_sz as f32 / 2.0, Y: btn_sz as f32 / 2.0, Z: 0.0 })?;
        let g = comp.CreateRoundedRectangleGeometry()?;
        g.SetSize(Vector2 { X: btn_sz as f32, Y: btn_sz as f32 })?;
        g.SetCornerRadius(Vector2 { X: btn_sz as f32 / 2.0, Y: btn_sz as f32 / 2.0 })?;
        close_btn.SetClip(&comp.CreateGeometricClipWithGeometry(&g)?)?;
        if let Ok(gfx) = Gfx::shared(comp) {
            let bgra = close_icon_bgra(btn_sz, dpi);
            if let Ok(surf) = gfx.surface_from_bgra(btn_sz as u32, btn_sz as u32, &bgra) {
                let br = comp.CreateSurfaceBrushWithSurface(&surf)?;
                br.SetStretch(CompositionStretch::None)?;
                let lbl = comp.CreateSpriteVisual()?;
                lbl.SetBrush(&br)?;
                lbl.SetSize(Vector2 { X: btn_sz as f32, Y: btn_sz as f32 })?;
                close_btn.Children()?.InsertAtTop(&lbl)?;
            }
        }
        btns.Children()?.InsertAtTop(&close_btn)?;

        let st = Box::into_raw(Box::new(PreviewState {
            target: dock_hwnd.0 as isize,
            inside: FlagCell::new(false),
            hover: FlagCell::new(None),
            hover_btn: FlagCell::new(0),
            boxes: RefCell::new(Vec::new()),
            highlight,
            clip_geo,
            btns,
            close_btn,
            close_bg,
            card_w: FlagCell::new(0.0),
            card_y: FlagCell::new(0.0),
            btn_sz,
            btn_pad,
        }));
        unsafe {
            SetWindowLongPtrW(popup.hwnd, GWLP_USERDATA, st as isize);
        }
        Ok(Preview { popup, cells: vec![], dpi })
    }

    pub fn panel_mut(&mut self) -> &mut nacre_ui::glass::GlassPanel {
        &mut self.popup.panel
    }

    pub fn is_visible(&self) -> bool {
        self.popup.is_visible()
    }

    pub fn show(
        &mut self,
        comp: &Compositor,
        gfx: &Gfx,
        windows: &[(isize, String, bool)],
        icon: Option<&CompositionDrawingSurface>,
        cx: i32,
        bottom: i32,
    ) -> Result<()> {
        self.clear();
        let d = self.dpi;
        let n = windows.len().min(6);
        if n == 0 {
            return Ok(());
        }
        let (tw, th) = ((200.0 * d) as i32, (125.0 * d) as i32);
        let (pad, top_pad, gap, title_h) = ((12.0 * d) as i32, (32.0 * d) as i32, (6.0 * d) as i32, (20.0 * d) as i32);
        let w = pad + n as i32 * (tw + pad);
        let h = top_pad + th + gap + title_h + pad;
        let x = nacre_platform::monitors::at(cx, bottom - 1).area.clamp_x(cx - w / 2, w, 4);
        self.popup.set_rect(x, bottom - h, w, h)?;
        self.popup.panel.set_radius(18.0 * d)?;
        self.popup.show();

        let style = Style { px: (12.0 * d).round() as i32, weight: 500 };
        let hpad = (pad / 2).max(4);
        let hw = (tw + 2 * hpad) as f32;
        let hh = (h - 2 * (4.0 * d) as i32) as f32;
        unsafe {
            let ptr = GetWindowLongPtrW(self.popup.hwnd, GWLP_USERDATA) as *const PreviewState;
            if !ptr.is_null() {
                let st = &*ptr;
                st.hover.set(None);
                st.boxes.borrow_mut().clear();
                st.card_w.set(hw);
                st.card_y.set((4.0 * d).round());
                let _ = st.highlight.SetSize(Vector2 { X: hw, Y: hh });
                let _ = st.clip_geo.SetSize(Vector2 { X: hw, Y: hh });
                let _ = st.highlight.SetOpacity(0.0);
                let _ = st.btns.SetOpacity(0.0);
                let _ = self.popup.content.Children()?.InsertAtBottom(&st.highlight);
            }
        }
        for (i, (hwnd, title, minimized)) in windows.iter().take(n).enumerate() {
            let x0 = pad + i as i32 * (tw + pad);
            let thumb = if *minimized { None } else { thumbnail::register(self.popup.hwnd.0 as isize, *hwnd) };
            if *minimized {
                if let Some(s) = icon {
                    let sz = (64.0 * d) as i32;
                    let brush = comp.CreateSurfaceBrushWithSurface(s)?;
                    brush.SetStretch(CompositionStretch::Uniform)?;
                    let sprite = comp.CreateSpriteVisual()?;
                    sprite.SetBrush(&brush)?;
                    sprite.SetSize(Vector2 { X: sz as f32, Y: sz as f32 })?;
                    sprite.SetOffset(Vector3 { X: (x0 + (tw - sz) / 2) as f32, Y: (top_pad + (th - sz) / 2) as f32, Z: 0.0 })?;
                    sprite.SetOpacity(0.55)?;
                    self.popup.content.Children()?.InsertAtTop(&sprite)?;
                }
            }
            if let Some(t) = thumb {
                let (sw, sh) = thumbnail::source_size(t).filter(|s| s.0 > 0 && s.1 > 0).unwrap_or((tw, th));
                let k = (tw as f32 / sw as f32).min(th as f32 / sh as f32).min(1.0);
                let (dw, dh) = (((sw as f32 * k) as i32).max(1), ((sh as f32 * k) as i32).max(1));
                let (dx, dy) = (x0 + (tw - dw) / 2, top_pad + (th - dh) / 2);
                thumbnail::place(t, (dx, dy, dx + dw, dy + dh), 255);
            }
            if let Some(bmp) = render(title, &style, tw, title_h) {
                let surface = gfx.surface_from_bgra(bmp.w, bmp.h, &bmp.bgra)?;
                let brush = comp.CreateSurfaceBrushWithSurface(&surface)?;
                brush.SetStretch(CompositionStretch::None)?;
                let sprite = comp.CreateSpriteVisual()?;
                sprite.SetBrush(&brush)?;
                sprite.SetSize(Vector2 { X: tw as f32, Y: title_h as f32 })?;
                sprite.SetOffset(Vector3 { X: x0 as f32, Y: (top_pad + th + gap) as f32, Z: 0.0 })?;
                self.popup.content.Children()?.InsertAtTop(&sprite)?;
            }
            self.cells.push(Cell { left: x0 - pad / 2, right: x0 + tw + pad / 2, hwnd: *hwnd, thumb });
            unsafe {
                let ptr = GetWindowLongPtrW(self.popup.hwnd, GWLP_USERDATA) as *const PreviewState;
                if !ptr.is_null() {
                    (*ptr).boxes.borrow_mut().push((x0 - pad / 2, x0 + tw + pad / 2, (x0 - hpad) as f32, *hwnd));
                }
            }
        }
        unsafe {
            let ptr = GetWindowLongPtrW(self.popup.hwnd, GWLP_USERDATA) as *const PreviewState;
            if !ptr.is_null() {
                let _ = self.popup.content.Children()?.InsertAtTop(&(*ptr).btns);
            }
        }
        Ok(())
    }

    pub fn hit(&self, x: i32) -> Option<isize> {
        self.cells.iter().find(|c| x >= c.left && x < c.right).map(|c| c.hwnd)
    }

    fn clear(&mut self) {
        for c in self.cells.drain(..) {
            if let Some(t) = c.thumb {
                thumbnail::unregister(t);
            }
        }
        if let Ok(kids) = self.popup.content.Children() {
            let _ = kids.RemoveAll();
        }
    }

    pub fn hide(&mut self) {
        if self.popup.is_visible() || !self.cells.is_empty() {
            self.clear();
            self.popup.hide();
        }
        unsafe {
            let ptr = GetWindowLongPtrW(self.popup.hwnd, GWLP_USERDATA) as *const PreviewState;
            if !ptr.is_null() {
                (*ptr).inside.set(false);
                update_hover(&*ptr, None);
            }
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.clear();
        unsafe {
            let ptr = SetWindowLongPtrW(self.popup.hwnd, GWLP_USERDATA, 0) as *mut PreviewState;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
        }
    }
}
