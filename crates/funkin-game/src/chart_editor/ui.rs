//! A small immediate-mode stand-in for HaxeUI, styled after the HaxeUI
//! themes the chart editor uses (`default` in the Light theme, `dark` in the
//! Dark one) and its `style.xml` (bold Inconsolata, 14 px labels, 12 px
//! buttons and menus, 10 px text fields).
//!
//! The UI runs during `update` and records draw commands, which `draw`
//! replays over the grid. Windows stack; only the topmost one under the
//! mouse (as of last frame) takes clicks. A modal dialog takes every click.

use std::collections::HashMap;
use std::path::PathBuf;

use winit::keyboard::KeyCode;

use crate::gfx::ttf::TtfFont;
use crate::gfx::{Color, Gfx};

/// `body, .label` font size.
pub const TEXT_SIZE: f32 = 14.0;
/// `.button, .menu, .menuitem` font size.
pub const BUTTON_SIZE: f32 = 12.0;
/// `.textfield` font size.
pub const FIELD_SIZE: f32 = 10.0;
pub const ROW: f32 = 26.0;
pub const PAD: f32 = 10.0;
pub const TITLE_H: f32 = 30.0;

pub const fn rgb(c: u32, a: f32) -> Color {
    [((c >> 16) & 0xFF) as f32 / 255.0, ((c >> 8) & 0xFF) as f32 / 255.0, (c & 0xFF) as f32 / 255.0, a]
}

/// `0xAARRGGBB`.
pub const fn argb(c: u32) -> Color {
    rgb(c & 0xFFFFFF, ((c >> 24) & 0xFF) as f32 / 255.0)
}

/// The HaxeUI theme colours (`default` / `dark`).
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Window body (`$normal-background-color`).
    pub body: Color,
    /// `$solid-background-color` (the playbar).
    pub solid: Color,
    /// Dialog title bar.
    pub title: Color,
    pub border: Color,
    pub text: Color,
    pub dim: Color,
    pub field: Color,
    pub field_border: Color,
    pub button_top: Color,
    pub button_bottom: Color,
    pub hover_top: Color,
    pub hover_bottom: Color,
    pub down: Color,
    /// `$selection-background-color`.
    pub select: Color,
    pub select_text: Color,
    pub accent: Color,
    pub menubar_top: Color,
    pub menubar_bottom: Color,
    pub menu: Color,
    pub tooltip: Color,
    pub link: Color,
    pub rule: Color,
}

impl Theme {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                body: rgb(0x2C2F30, 1.0),
                solid: rgb(0x2C2F30, 1.0),
                title: rgb(0x282B2C, 1.0),
                border: rgb(0x181A1B, 1.0),
                text: rgb(0xB4B4B4, 1.0),
                dim: rgb(0x6F7173, 1.0),
                field: rgb(0x1E2122, 1.0),
                field_border: rgb(0x181A1B, 1.0),
                button_top: rgb(0x3D4144, 1.0),
                button_bottom: rgb(0x34383A, 1.0),
                hover_top: rgb(0x45494C, 1.0),
                hover_bottom: rgb(0x3C4042, 1.0),
                down: rgb(0x2A2D2F, 1.0),
                select: rgb(0x3A5570, 1.0),
                select_text: rgb(0xE0E0E0, 1.0),
                accent: rgb(0x4F9EDB, 1.0),
                menubar_top: rgb(0x34383A, 1.0),
                menubar_bottom: rgb(0x2C2F30, 1.0),
                menu: rgb(0x2C2F30, 1.0),
                tooltip: rgb(0x1E2122, 1.0),
                link: rgb(0x6FB3E8, 1.0),
                rule: rgb(0x46494B, 1.0),
            }
        } else {
            Self {
                body: rgb(0xFFFFFF, 1.0),
                solid: rgb(0xF5F5F5, 1.0),
                title: rgb(0xF2F2F2, 1.0),
                border: rgb(0xABABAB, 1.0),
                text: rgb(0x444444, 1.0),
                dim: rgb(0xA3A3A3, 1.0),
                field: rgb(0xFFFFFF, 1.0),
                field_border: rgb(0xABABAB, 1.0),
                button_top: rgb(0xF6F6F6, 1.0),
                button_bottom: rgb(0xE3E3E3, 1.0),
                hover_top: rgb(0xFBFBFB, 1.0),
                hover_bottom: rgb(0xECECEC, 1.0),
                down: rgb(0xD4D4D4, 1.0),
                select: rgb(0xD2E5F7, 1.0),
                select_text: rgb(0x444444, 1.0),
                accent: rgb(0x4F9EDB, 1.0),
                menubar_top: rgb(0xF9F9F9, 1.0),
                menubar_bottom: rgb(0xEAEAEA, 1.0),
                menu: rgb(0xFFFFFF, 1.0),
                tooltip: rgb(0xFFFFE8, 1.0),
                link: rgb(0x2D7CC4, 1.0),
                rule: rgb(0xD2D2D2, 1.0),
            }
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::new(false)
    }
}

/// `font-family: 'Inconsolata'; font-bold: true`: the font extracted from the
/// game, else a close system monospace.
pub fn load_ui_font(assets: &crate::assets::Assets) -> Option<TtfFont> {
    for f in ["Inconsolata_Bold.ttf", "Inconsolata.ttf"] {
        if let Some(p) = assets.ttf_path(f) {
            if let Ok(font) = TtfFont::load(&p) {
                return Some(font);
            }
        }
    }
    let mut candidates: Vec<PathBuf> = vec![];
    if let Some(w) = std::env::var_os("WINDIR") {
        let fonts = PathBuf::from(w).join("Fonts");
        for f in ["consolab.ttf", "consola.ttf", "lucon.ttf", "arialbd.ttf"] {
            candidates.push(fonts.join(f));
        }
    }
    for p in [
        "/usr/share/fonts/truetype/inconsolata/Inconsolata-Bold.ttf",
        "/usr/share/fonts/TTF/Inconsolata-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/dejavu/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf",
        "/usr/share/fonts/liberation-mono/LiberationMono-Bold.ttf",
    ] {
        candidates.push(PathBuf::from(p));
    }
    candidates.into_iter().filter(|p| p.is_file()).find_map(|p| TtfFont::load(&p).ok())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// One frame's input.
#[derive(Debug, Clone, Default)]
pub struct Input {
    pub mouse: (f32, f32),
    /// Last frame's mouse position.
    pub prev_mouse: (f32, f32),
    /// Left, right, middle.
    pub down: [bool; 3],
    pub pressed: [bool; 3],
    pub released: [bool; 3],
    /// Wheel notches (positive = up).
    pub wheel: f32,
    /// Keys pressed this frame (with repeats), and whether it was a repeat.
    pub keys: Vec<(KeyCode, bool)>,
    /// Keys released this frame.
    pub up: Vec<KeyCode>,
    /// Keys held.
    pub held: Vec<KeyCode>,
    pub text: String,
    pub mods: Mods,
}

impl Input {
    /// `justPressed`.
    pub fn key_once(&self, k: KeyCode) -> bool {
        self.keys.iter().any(|(c, r)| *c == k && !r)
    }
    /// `justReleased`.
    pub fn key_up(&self, k: KeyCode) -> bool {
        self.up.contains(&k)
    }
    /// `pressed`.
    pub fn held(&self, k: KeyCode) -> bool {
        self.held.contains(&k)
    }
    /// Start a new frame: drop the one-shot events.
    pub fn next_frame(&mut self) {
        self.pressed = [false; 3];
        self.released = [false; 3];
        self.wheel = 0.0;
        self.keys.clear();
        self.up.clear();
        self.text.clear();
        self.prev_mouse = self.mouse;
    }
}

#[derive(Debug, Clone)]
pub enum Cmd {
    Rect([f32; 4], Color),
    /// x, y (top), size, colour, text.
    Text(f32, f32, f32, Color, String),
    /// Something the editor draws itself in this rect.
    Custom(u32, [f32; 4]),
}

pub fn inside(r: [f32; 4], p: (f32, f32)) -> bool {
    p.0 >= r[0] && p.1 >= r[1] && p.0 < r[0] + r[2] && p.1 < r[1] + r[3]
}

/// A movable window (toolbox or dialog).
#[derive(Debug, Clone)]
pub struct Window {
    pub rect: [f32; 4],
    pub open: bool,
    pub scroll: f32,
    /// `CollapsibleDialog.collapsed`.
    pub collapsed: bool,
    /// Seconds since it opened (the dialog fade in).
    pub age: f32,
}

impl Window {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { rect: [x, y, w, h], open: false, scroll: 0.0, collapsed: false, age: 0.0 }
    }
    /// Centre on the screen (`Dialog.showDialog`).
    pub fn centered(w: f32, h: f32) -> Self {
        Self::new(((1280.0 - w) / 2.0).round(), ((720.0 - h) / 2.0).round(), w, h)
    }
    pub fn show(&mut self) {
        if !self.open {
            self.open = true;
            self.age = 0.0;
            self.collapsed = false;
        }
    }
}

impl Default for Window {
    fn default() -> Self {
        Window::new(0.0, 0.0, 320.0, 300.0)
    }
}

/// What persists between frames.
#[derive(Default)]
pub struct UiState {
    /// The focused text field and its edit buffer.
    pub focus: Option<(String, String)>,
    /// The open dropdown (or menu).
    pub popup: Option<String>,
    /// A window being dragged by its title, and the grab offset.
    drag: Option<(String, f32, f32)>,
    /// A slider being dragged.
    slider: Option<String>,
    /// Last frame's layers (window rects, in draw order) for hit testing.
    layers: Vec<(String, [f32; 4])>,
    /// Time, for the caret blink.
    pub time: f32,
    /// A clipboard read requested by a focused field (Ctrl+V).
    pub paste: Option<String>,
    /// The open submenu path of the open menu.
    pub submenu: Option<String>,
    /// The hovered tooltip and since when.
    tip: Option<(String, f32)>,
    /// Scroll offsets of popup lists and scroll views.
    pub scrolls: HashMap<String, f32>,
    pub theme: Theme,
}

/// A deferred popup list (dropdown).
struct Popup {
    id: String,
    rect: [f32; 4],
    items: Vec<PopupItem>,
    scroll: f32,
}

#[derive(Clone)]
pub struct PopupItem {
    pub label: String,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub separator: bool,
}

impl PopupItem {
    pub fn new(label: &str) -> Self {
        Self { label: label.into(), enabled: true, checked: None, separator: false }
    }
    pub fn checked(mut self, c: bool) -> Self {
        self.checked = Some(c);
        self
    }
}

pub struct Ui<'a> {
    pub input: &'a mut Input,
    pub st: &'a mut UiState,
    font: Option<&'a TtfFont>,
    pub cmds: Vec<Cmd>,
    overlay: Vec<Cmd>,
    layers: Vec<(String, [f32; 4])>,
    /// The window being laid out: id, rect, is a window.
    win: Option<(String, [f32; 4], bool)>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// Label column width of form rows (`<grid columns="2">`), and whether labels align right.
    pub label_w: f32,
    pub label_right: bool,
    popups: Vec<Popup>,
    /// Popup results from last frame: (popup id, item index).
    picked: Option<(String, usize)>,
    /// The mouse is over the UI (the grid must ignore it).
    pub mouse_used: bool,
    /// A click landed on the UI this frame.
    pub clicked_ui: bool,
    /// The open popup is drawn as an area of its own (a menu), not a deferred list.
    pub keep_popup: bool,
    pub th: Theme,
    tip_now: Option<String>,
    /// Frames (stacked `begin_frame`s): x, y, w, title.
    frames: Vec<(f32, f32, f32, String)>,
}

impl<'a> Ui<'a> {
    pub fn new(input: &'a mut Input, st: &'a mut UiState, font: Option<&'a TtfFont>, dt: f32) -> Self {
        st.time += dt;
        let th = st.theme;
        Self {
            input,
            st,
            font,
            cmds: vec![],
            overlay: vec![],
            layers: vec![],
            win: None,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            label_w: 120.0,
            label_right: true,
            popups: vec![],
            picked: None,
            mouse_used: false,
            clicked_ui: false,
            keep_popup: false,
            th,
            tip_now: None,
            frames: vec![],
        }
    }

    pub fn measure_sized(&self, text: &str, size: f32) -> f32 {
        self.font.map(|f| f.measure(text, size)).unwrap_or(text.len() as f32 * size * 0.55)
    }

    pub fn measure(&self, text: &str) -> f32 {
        self.measure_sized(text, TEXT_SIZE)
    }

    pub fn rect(&mut self, r: [f32; 4], c: Color) {
        self.cmds.push(Cmd::Rect(r, c));
    }

    /// A vertical two-colour gradient, as horizontal bands.
    pub fn gradient(&mut self, r: [f32; 4], top: Color, bottom: Color) {
        let bands = (r[3] / 3.0).ceil().clamp(1.0, 12.0) as i32;
        let bh = r[3] / bands as f32;
        for i in 0..bands {
            let k = (i as f32 + 0.5) / bands as f32;
            let c = [top[0] + (bottom[0] - top[0]) * k, top[1] + (bottom[1] - top[1]) * k, top[2] + (bottom[2] - top[2]) * k, top[3] + (bottom[3] - top[3]) * k];
            self.rect([r[0], r[1] + i as f32 * bh, r[2], bh + 0.5_f32.min(r[3] - (i as f32 + 1.0) * bh).max(0.0)], c);
        }
    }

    pub fn custom(&mut self, id: u32, r: [f32; 4]) {
        self.cmds.push(Cmd::Custom(id, r));
    }

    pub fn border(&mut self, r: [f32; 4], t: f32, c: Color) {
        self.rect([r[0], r[1], r[2], t], c);
        self.rect([r[0], r[1] + r[3] - t, r[2], t], c);
        self.rect([r[0], r[1] + t, t, r[3] - t * 2.0], c);
        self.rect([r[0] + r[2] - t, r[1] + t, t, r[3] - t * 2.0], c);
    }

    /// A dotted border (`border: 2px dotted`).
    pub fn dotted(&mut self, r: [f32; 4], t: f32, c: Color) {
        let mut x = r[0];
        while x < r[0] + r[2] {
            let w = (t * 2.0).min(r[0] + r[2] - x);
            self.rect([x, r[1], w, t], c);
            self.rect([x, r[1] + r[3] - t, w, t], c);
            x += t * 4.0;
        }
        let mut y = r[1];
        while y < r[1] + r[3] {
            let h = (t * 2.0).min(r[1] + r[3] - y);
            self.rect([r[0], y, t, h], c);
            self.rect([r[0] + r[2] - t, y, t, h], c);
            y += t * 4.0;
        }
    }

    /// A filled circle.
    pub fn disc(&mut self, cx: f32, cy: f32, rad: f32, c: Color) {
        let n = (rad * 2.0).ceil() as i32;
        for i in 0..n {
            let y = -rad + i as f32 + 0.5;
            let hw = (rad * rad - y * y).max(0.0).sqrt();
            self.rect([cx - hw, cy - rad + i as f32, hw * 2.0, 1.0], c);
        }
    }

    pub fn text_sized(&mut self, x: f32, y: f32, size: f32, s: &str, c: Color) {
        self.cmds.push(Cmd::Text(x, y, size, c, s.to_owned()));
    }

    pub fn text(&mut self, x: f32, y: f32, s: &str, c: Color) {
        self.text_sized(x, y, TEXT_SIZE, s, c);
    }

    /// Text centred vertically in `r`, at `x`.
    fn text_mid(&mut self, x: f32, r: [f32; 4], size: f32, s: &str, c: Color) {
        self.text_sized(x, r[1] + (r[3] - size * 1.2) / 2.0, size, s, c);
    }

    /// Whether the mouse may interact with something in the current layer.
    fn layer_hot(&self, r: [f32; 4]) -> bool {
        let own_popup = self.win.as_ref().is_some_and(|w| w.0.starts_with("popup:"));
        if self.st.popup.is_some() && self.win.is_some() && !own_popup && self.popup_rect_contains_mouse() {
            return false;
        }
        if !inside(r, self.input.mouse) {
            return false;
        }
        let me = self.win.as_ref().map(|w| w.0.as_str()).unwrap_or("");
        // The topmost layer under the mouse last frame (a modal backdrop covers everything).
        let top = self.st.layers.iter().rev().find(|(_, lr)| inside(*lr, self.input.mouse)).map(|(id, _)| id.as_str());
        match top {
            Some(t) => t == me,
            None => me.is_empty(),
        }
    }

    fn popup_rect_contains_mouse(&self) -> bool {
        self.st.layers.iter().any(|(id, r)| id.starts_with("popup:") && inside(*r, self.input.mouse))
    }

    pub fn hot(&self, r: [f32; 4]) -> bool {
        self.layer_hot(r)
    }

    /// A click on `r` in the current layer.
    pub fn click(&mut self, r: [f32; 4]) -> bool {
        self.click_button(r, 0)
    }

    pub fn click_button(&mut self, r: [f32; 4], b: usize) -> bool {
        if self.input.pressed[b] && self.layer_hot(r) {
            self.input.pressed[b] = false;
            self.clicked_ui = true;
            true
        } else {
            false
        }
    }

    /// Hover text for `r` (HaxeUI tooltips).
    pub fn tooltip(&mut self, r: [f32; 4], text: &str) {
        if !text.is_empty() && self.layer_hot(r) && !self.input.down[0] {
            self.tip_now = Some(text.to_owned());
        }
    }

    /// A non-window UI area (menu bar, playbar): a layer of its own.
    pub fn begin_area(&mut self, id: &str, r: [f32; 4]) {
        self.layers.push((id.to_owned(), r));
        self.win = Some((id.to_owned(), r, false));
        if self.layer_hot(r) {
            self.mouse_used = true;
        }
        self.x = r[0];
        self.y = r[1];
        self.w = r[2];
    }

    pub fn end_area(&mut self) {
        if let Some((_, r, _)) = self.win.clone() {
            if self.layer_hot(r) {
                if self.input.pressed.iter().any(|p| *p) {
                    self.clicked_ui = true;
                }
                self.input.pressed = [false; 3];
                self.input.wheel = 0.0;
            }
        }
        self.win = None;
    }

    /// A modal dialog's backdrop: dims the screen and takes every click under it.
    pub fn modal_backdrop(&mut self, id: &str, fade: f32) {
        let r = [0.0, 0.0, 1280.0, 720.0];
        self.layers.push((format!("modal:{id}"), r));
        self.rect(r, [0.0, 0.0, 0.0, 0.5 * fade.clamp(0.0, 1.0)]);
        self.mouse_used = true;
        let prev = self.win.take();
        self.win = Some((format!("modal:{id}"), r, false));
        if self.layer_hot(r) {
            if self.input.pressed.iter().any(|p| *p) {
                self.clicked_ui = true;
            }
            self.input.pressed = [false; 3];
            self.input.wheel = 0.0;
        }
        self.win = prev;
    }

    // ------------------------------------------------------------------
    // Windows
    // ------------------------------------------------------------------

    /// Start a window. `closable`: a close button; `collapsible`: a minimize
    /// button (`CollapsibleDialog`). Returns false (draw nothing more) when it
    /// is closed or collapsed.
    pub fn begin_window(&mut self, id: &str, title: &str, w: &mut Window, closable: bool, collapsible: bool, dt: f32) -> bool {
        if !w.open {
            return false;
        }
        w.age += dt;
        let full = w.rect;
        let r = if w.collapsed { [full[0], full[1], full[2], TITLE_H] } else { full };
        self.layers.push((id.to_owned(), r));
        self.win = Some((id.to_owned(), r, true));
        // Drag by the title bar.
        if let Some((d, ox, oy)) = self.st.drag.clone() {
            if d == id {
                if self.input.down[0] {
                    w.rect[0] = (self.input.mouse.0 - ox).round();
                    w.rect[1] = (self.input.mouse.1 - oy).round();
                } else {
                    self.st.drag = None;
                }
            }
        }
        let r = if w.collapsed { [w.rect[0], w.rect[1], w.rect[2], TITLE_H] } else { w.rect };
        self.win = Some((id.to_owned(), r, true));
        let th = self.th;
        self.rect([r[0] + 2.0, r[1] + 2.0, r[2], r[3]], [0.0, 0.0, 0.0, 0.25]);
        self.rect(r, th.body);
        self.rect([r[0], r[1], r[2], TITLE_H], th.title);
        self.rect([r[0], r[1] + TITLE_H - 1.0, r[2], 1.0], th.rule);
        self.border(r, 1.0, th.border);
        let title_size = 14.0;
        self.text_mid(r[0] + 8.0, [r[0], r[1], r[2], TITLE_H], title_size, title, th.text);
        let mut bx = r[0] + r[2] - 6.0;
        if closable {
            bx -= 20.0;
            let br = [bx, r[1] + 5.0, 20.0, 20.0];
            let hot = self.layer_hot(br);
            if hot {
                self.rect(br, th.select);
            }
            // `close.png`: an X.
            for i in 0..8 {
                let f = i as f32;
                self.rect([br[0] + 6.0 + f, br[1] + 6.0 + f, 2.0, 1.5], th.text);
                self.rect([br[0] + 13.0 - f, br[1] + 6.0 + f, 2.0, 1.5], th.text);
            }
            if self.click(br) {
                w.open = false;
                self.st.focus = None;
            }
        }
        if collapsible {
            bx -= 22.0;
            let br = [bx, r[1] + 5.0, 20.0, 20.0];
            let hot = self.layer_hot(br);
            if hot {
                self.rect(br, th.select);
            }
            if w.collapsed {
                self.border([br[0] + 5.0, br[1] + 5.0, 10.0, 10.0], 1.5, th.text);
            } else {
                self.rect([br[0] + 5.0, br[1] + 13.0, 10.0, 2.0], th.text);
            }
            if self.click(br) {
                w.collapsed = !w.collapsed;
            }
        }
        let title_r = [r[0], r[1], bx - r[0], TITLE_H];
        if self.input.pressed[0] && self.layer_hot(title_r) {
            self.input.pressed[0] = false;
            self.clicked_ui = true;
            self.st.drag = Some((id.to_owned(), self.input.mouse.0 - r[0], self.input.mouse.1 - r[1]));
        }
        if self.layer_hot(r) {
            self.mouse_used = true;
        }
        if w.collapsed || !w.open {
            self.end_window(w);
            return false;
        }
        self.x = r[0] + PAD;
        self.y = r[1] + TITLE_H + PAD - w.scroll;
        self.w = r[2] - PAD * 2.0;
        self.label_w = 120.0;
        self.label_right = true;
        true
    }

    /// Finish a window: swallow leftover clicks on it, scroll long content.
    pub fn end_window(&mut self, w: &mut Window) {
        let r = if w.collapsed { [w.rect[0], w.rect[1], w.rect[2], TITLE_H] } else { w.rect };
        let content_h = self.y + w.scroll - (r[1] + TITLE_H + PAD);
        if self.layer_hot(r) {
            if self.input.pressed.iter().any(|p| *p) {
                self.clicked_ui = true;
            }
            self.input.pressed = [false; 3];
            let max = (content_h - (r[3] - TITLE_H - PAD * 2.0)).max(0.0);
            if self.input.wheel != 0.0 {
                w.scroll = (w.scroll - self.input.wheel * 30.0).clamp(0.0, max);
                self.input.wheel = 0.0;
            }
        }
        self.win = None;
    }

    /// Content rows past the window's bottom are clipped by skipping them.
    fn visible(&self, y: f32, h: f32) -> bool {
        match &self.win {
            Some((_, r, true)) => y >= r[1] + TITLE_H - 1.0 && y + h <= r[1] + r[3] + 1.0,
            _ => true,
        }
    }

    pub fn space(&mut self, h: f32) {
        self.y += h;
    }

    // ------------------------------------------------------------------
    // Layout helpers
    // ------------------------------------------------------------------

    /// `<frame text="...">`: a titled border around what follows.
    pub fn begin_frame(&mut self, title: &str) {
        self.y += 8.0;
        self.frames.push((self.x, self.y, self.w, title.to_owned()));
        self.x += 8.0;
        self.w -= 16.0;
        self.y += 12.0;
    }

    pub fn end_frame(&mut self) {
        let Some((x, y, w, title)) = self.frames.pop() else { return };
        self.y += 4.0;
        let r = [x, y, w, self.y - y];
        let th = self.th;
        if self.visible(r[1], 1.0) {
            self.border(r, 1.0, th.rule);
            let tw = self.measure_sized(&title, 12.0);
            self.rect([x + 8.0, y - 1.0, tw + 8.0, 3.0], th.body);
            self.text_sized(x + 12.0, y - 8.0, 12.0, &title, th.text);
        }
        self.x = x;
        self.w = w;
        self.y += 6.0;
    }

    /// `<rule />`.
    pub fn rule(&mut self) {
        let th = self.th;
        if self.visible(self.y, 8.0) {
            self.rect([self.x, self.y + 4.0, self.w, 1.0], th.rule);
        }
        self.y += 9.0;
    }

    // ------------------------------------------------------------------
    // Widgets (laid out top to bottom at `self.x`, `self.y`, `self.w`)
    // ------------------------------------------------------------------

    pub fn label(&mut self, s: &str) {
        let th = self.th;
        if self.visible(self.y, ROW) {
            let r = [self.x, self.y, self.w, ROW];
            self.text_mid(self.x, r, TEXT_SIZE, s, th.text);
        }
        self.y += ROW;
    }

    pub fn label_centered(&mut self, s: &str) {
        let th = self.th;
        for line in s.lines() {
            if self.visible(self.y, ROW) {
                let w = self.measure(line);
                let r = [self.x, self.y, self.w, ROW - 4.0];
                self.text_mid(self.x + (self.w - w) / 2.0, r, TEXT_SIZE, line, th.text);
            }
            self.y += ROW - 4.0;
        }
    }


    /// Word-wrapped text.
    pub fn paragraph(&mut self, s: &str) {
        for line in s.lines() {
            let mut cur = String::new();
            for word in line.split(' ') {
                let next = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
                if self.measure(&next) > self.w && !cur.is_empty() {
                    self.label(&cur);
                    cur = word.to_owned();
                } else {
                    cur = next;
                }
            }
            self.label(&cur);
        }
    }

    /// A HaxeUI button at `r`.
    pub fn button_at(&mut self, r: [f32; 4], label: &str, enabled: bool) -> bool {
        self.button_at_sized(r, label, enabled, BUTTON_SIZE)
    }

    pub fn button_at_sized(&mut self, r: [f32; 4], label: &str, enabled: bool, size: f32) -> bool {
        let th = self.th;
        let hot = enabled && self.layer_hot(r);
        if !enabled {
            self.gradient(r, th.button_top, th.button_bottom);
        } else if hot && self.input.down[0] {
            self.rect(r, th.down);
        } else if hot {
            self.gradient(r, th.hover_top, th.hover_bottom);
        } else {
            self.gradient(r, th.button_top, th.button_bottom);
        }
        self.border(r, 1.0, th.border);
        let tw = self.measure_sized(label, size);
        let c = if enabled { th.text } else { th.dim };
        self.text_mid(r[0] + (r[2] - tw) / 2.0, r, size, label, c);
        enabled && self.click(r)
    }

    /// A button its text's width (`<button text>` in an `<hbox>`), at the cursor.
    pub fn button_auto(&mut self, label: &str, enabled: bool) -> (bool, [f32; 4]) {
        let w = self.measure_sized(label, BUTTON_SIZE) + 24.0;
        let r = [self.x, self.y, w, ROW - 2.0];
        let vis = self.visible(r[1], r[3]);
        (vis && self.button_at(r, label, enabled), r)
    }

    /// Buttons side by side at their own widths (an `<hbox>` of buttons);
    /// returns the clicked one. `tips`: their tooltips.
    pub fn hbox_buttons(&mut self, labels: &[(&str, bool)], tips: &[&str]) -> Option<usize> {
        let mut out = None;
        let x0 = self.x;
        for (i, (l, en)) in labels.iter().enumerate() {
            let (c, r) = self.button_auto(l, *en);
            if let Some(t) = tips.get(i) {
                self.tooltip(r, t);
            }
            if c {
                out = Some(i);
            }
            self.x += r[2] + 5.0;
        }
        self.x = x0;
        self.y += ROW + 3.0;
        out
    }



    /// A HaxeUI checkbox at `r` (row rect; the box is at its left).
    pub fn checkbox_at(&mut self, r: [f32; 4], label: &str, v: &mut bool, enabled: bool) -> bool {
        let th = self.th;
        let b = [r[0], r[1] + (r[3] - 15.0) / 2.0, 15.0, 15.0];
        let hot = enabled && self.layer_hot(r);
        self.rect(b, th.field);
        self.border(b, 1.0, if hot { th.accent } else { th.field_border });
        if *v {
            // A tick.
            let c = if enabled { th.text } else { th.dim };
            for i in 0..4 {
                self.rect([b[0] + 3.0 + i as f32, b[1] + 7.0 + i as f32, 2.0, 2.0], c);
            }
            for i in 0..6 {
                self.rect([b[0] + 6.0 + i as f32, b[1] + 9.0 - i as f32, 2.0, 2.0], c);
            }
        }
        self.text_mid(r[0] + 22.0, r, BUTTON_SIZE, label, if enabled { th.text } else { th.dim });
        if enabled && self.click(r) {
            *v = !*v;
            return true;
        }
        false
    }

    pub fn checkbox(&mut self, label: &str, v: &mut bool) -> bool {
        let r = [self.x, self.y, self.w, ROW];
        let vis = self.visible(self.y, ROW);
        self.y += ROW;
        vis && self.checkbox_at(r, label, v, true)
    }

    /// An option box (radio button) at `r`.
    pub fn option_at(&mut self, r: [f32; 4], label: &str, selected: bool, enabled: bool) -> bool {
        let th = self.th;
        let cy = r[1] + r[3] / 2.0;
        let hot = enabled && self.layer_hot(r);
        self.disc(r[0] + 7.5, cy, 7.5, if hot { th.accent } else { th.field_border });
        self.disc(r[0] + 7.5, cy, 6.5, th.field);
        if selected {
            self.disc(r[0] + 7.5, cy, 3.5, th.text);
        }
        self.text_mid(r[0] + 22.0, r, BUTTON_SIZE, label, if enabled { th.text } else { th.dim });
        enabled && self.click(r)
    }

    /// The label column of a two-column form row; returns the field rect.
    pub fn field_row(&mut self, label: &str) -> Option<[f32; 4]> {
        let th = self.th;
        let lw = self.label_w;
        let vis = self.visible(self.y, ROW);
        let row = [self.x, self.y, self.w, ROW - 2.0];
        if vis && !label.is_empty() {
            let tw = self.measure(label);
            let lx = if self.label_right { self.x + lw - 6.0 - tw } else { self.x };
            self.text_mid(lx, row, TEXT_SIZE, label, th.text);
        }
        let r = if label.is_empty() && lw <= 0.0 { row } else { [self.x + lw, self.y, self.w - lw, ROW - 2.0] };
        self.y += ROW + 2.0;
        vis.then_some(r)
    }

    /// A one-line text field. Returns (new text on each edit, committed).
    pub fn edit_box(&mut self, id: &str, r: [f32; 4], value: &str, placeholder: &str) -> (Option<String>, bool) {
        let th = self.th;
        let focused = self.st.focus.as_ref().is_some_and(|(f, _)| f == id);
        let mut changed = None;
        let mut committed = false;
        if self.click(r) && !focused {
            self.st.focus = Some((id.to_owned(), value.to_owned()));
        } else if focused && (self.input.pressed[0] || self.input.pressed[1]) && !inside(r, self.input.mouse) {
            // Clicking elsewhere commits.
            committed = true;
            self.st.focus = None;
        }
        let focused = self.st.focus.as_ref().is_some_and(|(f, _)| f == id);
        let ty = r[1] + (r[3] - FIELD_SIZE * 1.25) / 2.0;
        if focused {
            let mut buf = self.st.focus.as_ref().unwrap().1.clone();
            let mut edited = false;
            if let Some(p) = self.st.paste.take() {
                buf.push_str(p.lines().next().unwrap_or(""));
                edited = true;
            }
            for ch in self.input.text.chars() {
                if !ch.is_control() {
                    buf.push(ch);
                    edited = true;
                }
            }
            for (k, _) in self.input.keys.clone() {
                match k {
                    KeyCode::Backspace => {
                        if self.input.mods.ctrl {
                            let t = buf.trim_end().rfind(' ').map(|i| i + 1).unwrap_or(0);
                            buf.truncate(t);
                        } else {
                            buf.pop();
                        }
                        edited = true;
                    }
                    KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Tab => committed = true,
                    KeyCode::Escape => {
                        buf = value.to_owned();
                        committed = true;
                        edited = true;
                    }
                    _ => {}
                }
            }
            self.input.text.clear();
            if edited {
                changed = Some(buf.clone());
            }
            if committed {
                self.st.focus = None;
            } else if let Some(f) = self.st.focus.as_mut() {
                f.1 = buf.clone();
            }
            self.rect(r, th.field);
            self.border(r, 1.0, th.accent);
            let shown = self.fit_tail(&buf, r[2] - 10.0, FIELD_SIZE);
            let y = ty;
            self.text_sized(r[0] + 5.0, y, FIELD_SIZE, &shown, th.text);
            if (self.st.time * 2.0) as i32 % 2 == 0 {
                let cx = r[0] + 6.0 + self.measure_sized(&shown, FIELD_SIZE);
                self.rect([cx, r[1] + 5.0, 1.0, r[3] - 10.0], th.text);
            }
        } else {
            let hot = self.layer_hot(r);
            self.rect(r, th.field);
            self.border(r, 1.0, if hot { th.accent } else { th.field_border });
            let y = ty;
            if value.is_empty() && !placeholder.is_empty() {
                self.text_sized(r[0] + 5.0, y, FIELD_SIZE, placeholder, th.dim);
            } else {
                let shown = self.fit_head(value, r[2] - 10.0, FIELD_SIZE);
                self.text_sized(r[0] + 5.0, y, FIELD_SIZE, &shown, th.text);
            }
        }
        (changed, committed)
    }

    fn fit_tail(&self, s: &str, w: f32, size: f32) -> String {
        let mut chars: Vec<char> = s.chars().collect();
        while !chars.is_empty() && self.measure_sized(&chars.iter().collect::<String>(), size) > w {
            chars.remove(0);
        }
        chars.into_iter().collect()
    }

    pub fn fit_head(&self, s: &str, w: f32, size: f32) -> String {
        if self.measure_sized(s, size) <= w {
            return s.to_owned();
        }
        let mut out = String::new();
        for c in s.chars() {
            if self.measure_sized(&format!("{out}{c}..."), size) > w {
                break;
            }
            out.push(c);
        }
        out + "..."
    }



    /// A HaxeUI `NumberStepper` at `r`: a field with stacked up/down buttons.
    #[allow(clippy::too_many_arguments)]
    pub fn stepper_at(&mut self, id: &str, r: [f32; 4], v: &mut f64, min: f64, max: f64, step: f64, precision: usize) -> bool {
        let th = self.th;
        let bw = 16.0;
        let tr = [r[0], r[1], r[2] - bw, r[3]];
        let fmt = |x: f64| {
            let s = format!("{x:.precision$}");
            if precision > 0 && s.contains('.') {
                s.trim_end_matches('0').trim_end_matches('.').to_owned()
            } else {
                s
            }
        };
        let mut out = false;
        let focused = self.st.focus.as_ref().is_some_and(|(f, _)| f == id);
        let before = if focused { self.st.focus.as_ref().unwrap().1.clone() } else { fmt(*v) };
        let (changed, committed) = self.edit_box(id, tr, &fmt(*v), "");
        if committed {
            let text = changed.unwrap_or(before);
            if let Ok(n) = text.trim().parse::<f64>() {
                let n = n.clamp(min, max);
                if n != *v {
                    *v = n;
                    out = true;
                }
            }
        }
        let snap = |x: f64| {
            let p = 10f64.powi(precision as i32);
            ((x * p).round() / p).clamp(min, max)
        };
        let up = [r[0] + r[2] - bw, r[1], bw, (r[3] / 2.0).floor()];
        let down = [r[0] + r[2] - bw, up[1] + up[3], bw, r[3] - up[3]];
        for (i, b) in [up, down].into_iter().enumerate() {
            let hot = self.layer_hot(b);
            if hot && self.input.down[0] {
                self.rect(b, th.down);
            } else if hot {
                self.gradient(b, th.hover_top, th.hover_bottom);
            } else {
                self.gradient(b, th.button_top, th.button_bottom);
            }
            self.border(b, 1.0, th.border);
            // Arrow.
            let cx = b[0] + b[2] / 2.0;
            let cy = b[1] + b[3] / 2.0;
            for k in 0..3 {
                let kf = k as f32;
                let y = if i == 0 { cy - 1.5 + kf } else { cy + 1.5 - kf };
                self.rect([cx - 0.5 - kf, y - 0.5, 1.0 + kf * 2.0, 1.0], th.text);
            }
            if self.click(b) {
                *v = snap(if i == 0 { *v + step } else { *v - step });
                out = true;
            }
        }
        // The wheel over a stepper steps it.
        if self.layer_hot(r) && self.input.wheel != 0.0 {
            *v = snap(*v + step * self.input.wheel.signum() as f64);
            self.input.wheel = 0.0;
            out = true;
        }
        out
    }


    /// A HaxeUI slider in `r`; `ticks`: (major, minor) tick counts.
    #[allow(clippy::too_many_arguments)]
    pub fn slider_at(&mut self, id: &str, r: [f32; 4], v: &mut f64, min: f64, max: f64, step: f64, ticks: Option<(u32, u32)>) -> bool {
        let th = self.th;
        let cy = r[1] + if ticks.is_some() { 8.0 } else { r[3] / 2.0 };
        let track = [r[0] + 7.0, cy - 2.0, r[2] - 14.0, 4.0];
        self.rect(track, th.field);
        self.border(track, 1.0, th.field_border);
        let t = if max > min { ((*v - min) / (max - min)).clamp(0.0, 1.0) as f32 } else { 0.0 };
        self.rect([track[0] + 1.0, track[1] + 1.0, (track[2] - 2.0) * t, 2.0], th.accent);
        if let Some((major, minor)) = ticks {
            for (n, h) in [(minor.max(1), 3.0), (major.max(1), 6.0)] {
                for i in 0..=n {
                    let x = track[0] + track[2] * i as f32 / n as f32;
                    self.rect([x.floor(), cy + 5.0, 1.0, h], th.dim);
                }
            }
        }
        let kx = track[0] + track[2] * t;
        let knob = [kx - 6.0, cy - 7.0, 12.0, 14.0];
        let hot = self.layer_hot(r) || self.st.slider.as_deref() == Some(id);
        if hot {
            self.gradient(knob, th.hover_top, th.hover_bottom);
        } else {
            self.gradient(knob, th.button_top, th.button_bottom);
        }
        self.border(knob, 1.0, th.border);
        if self.click(r) {
            self.st.slider = Some(id.to_owned());
        }
        if self.st.slider.as_deref() == Some(id) {
            if !self.input.down[0] {
                self.st.slider = None;
            } else {
                let f = ((self.input.mouse.0 - track[0]) / track[2]).clamp(0.0, 1.0) as f64;
                let n = min + (max - min) * f;
                let n = if step > 0.0 { ((n - min) / step).round() * step + min } else { n };
                let n = n.clamp(min, max);
                if n != *v {
                    *v = n;
                    return true;
                }
            }
        }
        false
    }




    pub fn dropdown_at(&mut self, id: &str, r: [f32; 4], items: &[String], sel: Option<usize>, list_w: f32) -> Option<usize> {
        let text = sel.and_then(|i| items.get(i)).cloned().unwrap_or_default();
        self.dropdown_text_at(id, r, &text, items, sel, list_w)
    }

    /// A dropdown showing `text` (which need not be an item).
    pub fn dropdown_text_at(&mut self, id: &str, r: [f32; 4], text: &str, items: &[String], sel: Option<usize>, list_w: f32) -> Option<usize> {
        let th = self.th;
        let hot = self.layer_hot(r);
        if hot {
            self.gradient(r, th.hover_top, th.hover_bottom);
        } else {
            self.gradient(r, th.button_top, th.button_bottom);
        }
        self.border(r, 1.0, th.border);
        let shown = self.fit_head(text, r[2] - 24.0, BUTTON_SIZE);
        self.text_mid(r[0] + 6.0, r, BUTTON_SIZE, &shown, th.text);
        // The arrow.
        let (ax, ay) = (r[0] + r[2] - 12.0, r[1] + r[3] / 2.0 - 1.0);
        for k in 0..4 {
            let kf = k as f32;
            self.rect([ax - 3.5 + kf, ay - 1.5 + kf, 7.0 - kf * 2.0, 1.0], th.text);
        }
        let pid = format!("popup:{id}");
        if self.click(r) {
            self.st.popup = if self.st.popup.as_deref() == Some(pid.as_str()) { None } else { Some(pid.clone()) };
            // Scroll so the selected item shows (`dropdownSize="10"`).
            let off = sel.map(|s| (s as f32 - 4.0).max(0.0) * (ROW - 2.0)).unwrap_or(0.0);
            self.st.scrolls.insert(pid.clone(), off);
        }
        let picked = self.take_pick(&pid);
        if self.st.popup.as_deref() == Some(pid.as_str()) {
            let list: Vec<PopupItem> = items.iter().enumerate().map(|(i, s)| PopupItem::new(s).checked(Some(i) == sel)).collect();
            self.popup(&pid, r[0], r[1] + r[3], list_w.max(r[2]), list);
        }
        picked
    }

    /// A link (`<link>`): underlined text. Returns true when clicked.
    pub fn link(&mut self, text: &str, enabled: bool, tip: &str) -> bool {
        let th = self.th;
        let w = self.measure(text);
        let r = [self.x, self.y, w.min(self.w), ROW - 4.0];
        let vis = self.visible(r[1], r[3]);
        self.y += ROW - 4.0;
        if !vis {
            return false;
        }
        let hot = enabled && self.layer_hot(r);
        let c = if !enabled { th.dim } else if hot { th.accent } else { th.link };
        let shown = self.fit_head(text, self.w, TEXT_SIZE);
        self.text_mid(r[0], r, TEXT_SIZE, &shown, c);
        if hot {
            self.rect([r[0], r[1] + r[3] - 3.0, self.measure(&shown), 1.0], c);
        }
        self.tooltip(r, tip);
        enabled && self.click(r)
    }

    // ------------------------------------------------------------------
    // Popups (dropdown lists), drawn last, over everything.
    // ------------------------------------------------------------------

    /// Queue popup `id` at (x, y); it is drawn and handled in [`Self::finish`].
    pub fn popup(&mut self, id: &str, x: f32, y: f32, min_w: f32, items: Vec<PopupItem>) {
        let w = items.iter().map(|i| self.measure_sized(&i.label, BUTTON_SIZE) + 30.0).fold(min_w, f32::max);
        let item_h = ROW - 2.0;
        let full_h: f32 = items.iter().map(|i| if i.separator { 9.0 } else { item_h }).sum::<f32>() + 2.0;
        // `dropdownSize="10"`.
        let h = full_h.min(item_h * 10.0 + 2.0);
        let (y, h) = if y + h > 716.0 { ((y - h - ROW).max(2.0), h) } else { (y, h) };
        let x = x.min(1280.0 - w - 2.0).max(0.0);
        let max_scroll = (full_h - h).max(0.0);
        let mut scroll = self.st.scrolls.get(id).copied().unwrap_or(0.0).clamp(0.0, max_scroll);
        if inside([x, y, w, h], self.input.mouse) && self.input.wheel != 0.0 {
            scroll = (scroll - self.input.wheel * item_h * 3.0).clamp(0.0, max_scroll);
            self.input.wheel = 0.0;
        }
        self.st.scrolls.insert(id.to_owned(), scroll);
        self.popups.push(Popup { id: id.to_owned(), rect: [x, y, w, h], items, scroll });
    }

    /// The item picked in popup `id` (last frame).
    pub fn take_pick(&mut self, id: &str) -> Option<usize> {
        match &self.picked {
            Some((p, i)) if p == id => {
                let i = *i;
                self.picked = None;
                Some(i)
            }
            _ => None,
        }
    }

    /// Handle popups (picked items go to `pick` for next frame's widgets) and
    /// return the draw commands.
    pub fn finish(mut self, pick: &mut Option<(String, usize)>) -> (Vec<Cmd>, bool, bool) {
        let th = self.th;
        let mut overlay = std::mem::take(&mut self.overlay);
        let mut new_pick = None;
        let popups = std::mem::take(&mut self.popups);
        let item_h = ROW - 2.0;
        for p in &popups {
            let r = p.rect;
            self.layers.push((p.id.clone(), r));
            overlay.push(Cmd::Rect([r[0] + 2.0, r[1] + 2.0, r[2], r[3]], [0.0, 0.0, 0.0, 0.25]));
            overlay.push(Cmd::Rect(r, th.menu));
            let mut y = r[1] + 1.0 - p.scroll;
            for (i, it) in p.items.iter().enumerate() {
                let h = if it.separator { 9.0 } else { item_h };
                if y + h <= r[1] || y >= r[1] + r[3] - 1.0 {
                    y += h;
                    continue;
                }
                if it.separator {
                    overlay.push(Cmd::Rect([r[0] + 6.0, y + 4.0, r[2] - 12.0, 1.0], th.rule));
                    y += h;
                    continue;
                }
                let ir = [r[0] + 1.0, y, r[2] - 2.0, h];
                let hot = it.enabled && inside(ir, self.input.mouse) && inside(r, self.input.mouse);
                if hot || it.checked == Some(true) {
                    overlay.push(Cmd::Rect(ir, th.select));
                }
                let c = if !it.enabled { th.dim } else if hot || it.checked == Some(true) { th.select_text } else { th.text };
                overlay.push(Cmd::Text(r[0] + 8.0, y + (h - BUTTON_SIZE * 1.2) / 2.0, BUTTON_SIZE, c, it.label.clone()));
                if hot && self.input.pressed[0] {
                    new_pick = Some((p.id.clone(), i));
                }
                y += h;
            }
            overlay.push(Cmd::Rect([r[0], r[1], r[2], 1.0], th.border));
            overlay.push(Cmd::Rect([r[0], r[1] + r[3] - 1.0, r[2], 1.0], th.border));
            overlay.push(Cmd::Rect([r[0], r[1], 1.0, r[3]], th.border));
            overlay.push(Cmd::Rect([r[0] + r[2] - 1.0, r[1], 1.0, r[3]], th.border));
        }
        // Any click closes an open popup (a click on an item picks it).
        let mut used = self.mouse_used;
        let mut clicked = self.clicked_ui;
        let over_popup = popups.iter().any(|p| inside(p.rect, self.input.mouse));
        if over_popup {
            used = true;
        }
        if (self.input.pressed[0] || self.input.pressed[1]) && (!popups.is_empty() || self.st.popup.is_some()) {
            if new_pick.is_some() || over_popup {
                clicked = true;
            }
            if new_pick.is_some() || !over_popup {
                self.st.popup = None;
            }
            if over_popup {
                self.input.pressed = [false; 3];
            }
        }
        if self.st.popup.is_some() && popups.is_empty() && !self.keep_popup {
            // The widget that owned it is gone.
            self.st.popup = None;
        }
        // Tooltip.
        match self.tip_now.take() {
            Some(t) => {
                let since = match &self.st.tip {
                    Some((old, s)) if *old == t => *s,
                    _ => self.st.time,
                };
                self.st.tip = Some((t.clone(), since));
                if self.st.time - since > 0.6 {
                    let lines: Vec<&str> = t.lines().collect();
                    let w = lines.iter().map(|l| self.measure_sized(l, BUTTON_SIZE)).fold(0.0, f32::max) + 12.0;
                    let h = lines.len() as f32 * 15.0 + 8.0;
                    let (mx, my) = self.input.mouse;
                    let x = (mx + 12.0).min(1280.0 - w - 2.0);
                    let y = if my + 20.0 + h > 718.0 { my - h - 4.0 } else { my + 20.0 };
                    overlay.push(Cmd::Rect([x, y, w, h], th.tooltip));
                    overlay.push(Cmd::Rect([x, y, w, 1.0], th.border));
                    overlay.push(Cmd::Rect([x, y + h - 1.0, w, 1.0], th.border));
                    overlay.push(Cmd::Rect([x, y, 1.0, h], th.border));
                    overlay.push(Cmd::Rect([x + w - 1.0, y, 1.0, h], th.border));
                    for (i, l) in lines.iter().enumerate() {
                        overlay.push(Cmd::Text(x + 6.0, y + 4.0 + i as f32 * 15.0, BUTTON_SIZE, th.text, (*l).to_owned()));
                    }
                }
            }
            None => self.st.tip = None,
        }
        *pick = new_pick;
        self.st.layers = std::mem::take(&mut self.layers);
        let mut cmds = std::mem::take(&mut self.cmds);
        cmds.extend(overlay);
        (cmds, used, clicked)
    }

    /// Feed in last frame's popup pick.
    pub fn set_pick(&mut self, p: Option<(String, usize)>) {
        self.picked = p;
    }
}

/// Replay recorded commands.
pub fn draw_cmds(gfx: &mut Gfx, font: Option<&TtfFont>, cmds: &[Cmd], custom: &mut dyn FnMut(&mut Gfx, u32, [f32; 4])) {
    for c in cmds {
        match c {
            Cmd::Custom(id, r) => custom(gfx, *id, *r),
            Cmd::Rect(r, col) => gfx.rect(r[0], r[1], r[2], r[3], *col),
            Cmd::Text(x, y, size, col, s) => {
                if let Some(f) = font {
                    f.draw(gfx, s, *x, *y, *size, *col);
                }
            }
        }
    }
}
