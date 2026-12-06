//! The launcher: shown before the game (after first-run setup, and on every
//! start until it's skipped). Switch mods on or off and reorder them, change
//! settings, open the mods and data folders, erase saved data, then play.
//! "Skip the launcher" turns it off; the in-game Mods menu turns it back on.

use std::path::PathBuf;

use winit::keyboard::KeyCode;

use crate::assets::Assets;
use crate::gfx::ttf::TtfFont;
use crate::gfx::{Color, Gfx, MaskOp, TexId, VIEW_H, VIEW_W};
use crate::logo;
use crate::menus::mods::{self, ModInfo, ModKind};
use crate::menus::options::{pref_blocked, prefs, Pref, PrefKind};
use crate::settings::Settings;

const RUST: Color = [0.78, 0.36, 0.12, 1.0];
const RUST_HI: Color = [0.93, 0.50, 0.20, 1.0];
const STEEL: Color = [0.86, 0.86, 0.89, 1.0];
const DIM: Color = [0.62, 0.58, 0.55, 1.0];
const FAINT: Color = [0.45, 0.42, 0.40, 1.0];
const PANEL: Color = [0.07, 0.06, 0.06, 0.82];
const ROW_HOT: Color = [1.0, 1.0, 1.0, 0.06];
const BUTTON: Color = [0.20, 0.17, 0.16, 1.0];
const BUTTON_HOT: Color = [0.32, 0.27, 0.25, 1.0];
const ON: Color = [0.25, 0.70, 0.36, 1.0];
const OFF: Color = [0.30, 0.28, 0.27, 1.0];
const DANGER: Color = [0.62, 0.16, 0.14, 1.0];
const DANGER_HI: Color = [0.80, 0.24, 0.20, 1.0];

/// What "Erase saved data" removes from the data folder: scores, unlocks and
/// favourites, settings and controls, the mod list and mod options, and the
/// chart editor's preferences and backups. The game files (`install.json`,
/// the packed and extracted assets, fonts) are kept, so setup isn't redone.
const SAVED_DATA: [&str; 7] = ["save.json", "settings.json", "mods.json", "mods.json.bak", "mod_options.json", "chart_editor.json", "backups"];

/// Erase [`SAVED_DATA`]; the names that couldn't be removed.
fn erase_saved_data() -> Vec<String> {
    let dir = crate::settings::data_dir();
    let mut failed = vec![];
    for name in SAVED_DATA {
        let p = dir.join(name);
        let r = if p.is_dir() {
            std::fs::remove_dir_all(&p)
        } else if p.exists() {
            std::fs::remove_file(&p)
        } else {
            Ok(())
        };
        if let Err(e) = r {
            log::warn!("erase {}: {e}", p.display());
            failed.push(name.to_owned());
        }
    }
    log::info!("launcher: saved data erased from {}", dir.display());
    failed
}

const TOP: f32 = 128.0;
const PANEL_H: f32 = 492.0;
const HEAD: f32 = 52.0;
const MODS_X: f32 = 32.0;
const MODS_W: f32 = 588.0;
const SET_X: f32 = 652.0;
const SET_W: f32 = 596.0;
const MOD_ROW: f32 = 58.0;
const SET_ROW: f32 = 40.0;
/// Room under the settings list for the hovered setting's description.
const DESC_H: f32 = 64.0;
/// Room under the mod list for a note.
const NOTE_H: f32 = 34.0;

/// What the app should do after an event.
pub enum LauncherAction {
    None,
    Play,
    Quit,
    /// Saved data was erased: drop what was loaded from it.
    Erased,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    ModToggle(usize),
    ModUp(usize),
    ModDown(usize),
    ModRow(usize),
    PrefRow(usize),
    PrefLess(usize),
    PrefMore(usize),
    AllOn,
    AllOff,
    OpenMods,
    OpenData,
    Skip,
    Play,
    Quit,
    Erase,
    EraseYes,
    EraseNo,
}

/// A UI font: the system's, else the game's VCR.
fn system_font(assets: &Assets, bold: bool) -> Option<TtfFont> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let win = std::env::var_os("WINDIR").map(|w| PathBuf::from(w).join("Fonts")).unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));
    let names: &[&str] = if bold { &["segoeuib.ttf", "arialbd.ttf", "tahomabd.ttf"] } else { &["segoeui.ttf", "arial.ttf", "tahoma.ttf"] };
    paths.extend(names.iter().map(|n| win.join(n)));
    let linux: &[&str] = if bold {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ]
    };
    paths.extend(linux.iter().map(PathBuf::from));
    paths
        .iter()
        .find_map(|p| TtfFont::load(p).ok())
        .or_else(|| assets.ttf_path("VCR_OSD_Mono.ttf").and_then(|p| TtfFont::load(&p).ok()))
}

/// The rows of the settings panel: volume and offset, then the preferences.
fn rows() -> Vec<Pref> {
    use PrefKind::*;
    let mut out = vec![
        Pref { name: "Volume", desc: "The game's master volume.", kind: Num { get: |s| s.volume * 10, set: |s, v| s.volume = v / 10, min: 0, max: 100, step: 10, pct: true } },
        Pref { name: "Mute", desc: "When enabled, the game makes no sound.", kind: Check(|s| s.muted, |s, v| s.muted = v) },
        Pref {
            name: "Global Offset",
            desc: "Shifts notes later (positive) or earlier (negative), in milliseconds, to make up for audio lag.\nThe in-game Lag Adjustment page can measure it for you.",
            kind: Num { get: |s| s.global_offset, set: |s, v| s.global_offset = v, min: -1500, max: 1500, step: 5, pct: false },
        },
    ];
    out.extend(prefs());
    out
}

fn inside(r: [f32; 4], (x, y): (f32, f32)) -> bool {
    x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]
}

pub struct Launcher {
    logo: TexId,
    backdrop: TexId,
    font: Option<TtfFont>,
    bold: Option<TtfFont>,
    /// The texture scopes to free when it closes.
    pub tex_marks: [usize; 2],
    mods: Vec<ModInfo>,
    on: Vec<bool>,
    icons: Vec<Option<mods::Icon>>,
    rows: Vec<Pref>,
    /// The settings being edited (saved as they change).
    pub settings: Settings,
    assets_root: PathBuf,
    mouse: (f32, f32),
    time: f32,
    mod_scroll: f32,
    set_scroll: f32,
    /// The last hovered setting, for its description.
    described: Option<usize>,
    /// "Erase saved data" is asking to confirm.
    confirm_erase: bool,
    /// A note in the footer, and when it was shown.
    notice: Option<(String, f32)>,
}

impl Launcher {
    pub fn new(gfx: &mut Gfx, assets: &Assets, settings: Settings) -> Self {
        let tex_mark = gfx.texture_mark();
        let logo = gfx.upload_rgba(logo::LOGO_W, logo::LOGO_H, &logo::render_logo());
        let backdrop = gfx.upload_rgba(320, 180, &logo::render_backdrop(320, 180));
        gfx.end_scope();
        let mods = mods::list_in_order();
        let disabled = mods::disabled_mods();
        let on = mods.iter().map(|m| m.kind == ModKind::VSlice && !disabled.iter().any(|d| d.eq_ignore_ascii_case(&m.folder))).collect();
        let (icons, icon_mark) = mods::load_icons(gfx, &mods);
        Self {
            logo,
            backdrop,
            font: system_font(assets, false),
            bold: system_font(assets, true),
            tex_marks: [tex_mark, icon_mark],
            mods,
            on,
            icons,
            rows: rows(),
            settings,
            assets_root: assets.root.clone(),
            mouse: (-1.0, -1.0),
            time: 0.0,
            mod_scroll: 0.0,
            set_scroll: 0.0,
            described: None,
            confirm_erase: false,
            notice: None,
        }
    }

    fn erase_dialog() -> ([f32; 4], [f32; 4], [f32; 4]) {
        let (w, h) = (620.0, 300.0);
        let (x, y) = ((VIEW_W - w) / 2.0, (VIEW_H - h) / 2.0);
        ([x, y, w, h], [x + w - 352.0, y + h - 66.0, 180.0, 44.0], [x + w - 156.0, y + h - 66.0, 132.0, 44.0])
    }

    /// Erase, then start over with defaults: settings, every mod on.
    fn erase(&mut self) {
        let failed = erase_saved_data();
        self.settings = Settings::default();
        let disabled = mods::disabled_mods();
        self.on = self.mods.iter().map(|m| m.kind == ModKind::VSlice && !disabled.iter().any(|d| d.eq_ignore_ascii_case(&m.folder))).collect();
        let text = if failed.is_empty() { "Saved data erased".to_owned() } else { format!("Couldn't erase {}", failed.join(", ")) };
        self.notice = Some((text, self.time));
    }

    /// How many mods can load (V-Slice ones, listed first).
    fn loadable(&self) -> usize {
        self.mods.iter().take_while(|m| m.kind == ModKind::VSlice).count()
    }

    fn mod_list_rect() -> [f32; 4] {
        [MODS_X, TOP + HEAD, MODS_W, PANEL_H - HEAD - NOTE_H]
    }

    fn set_list_rect() -> [f32; 4] {
        [SET_X, TOP + HEAD, SET_W, PANEL_H - HEAD - DESC_H]
    }

    fn mod_row_y(&self, i: usize) -> f32 {
        TOP + HEAD + i as f32 * MOD_ROW - self.mod_scroll
    }

    fn set_row_y(&self, i: usize) -> f32 {
        TOP + HEAD + i as f32 * SET_ROW - self.set_scroll
    }

    fn mod_toggle_rect(&self, i: usize) -> [f32; 4] {
        [MODS_X + 14.0, self.mod_row_y(i) + (MOD_ROW - 26.0) / 2.0, 26.0, 26.0]
    }

    fn mod_arrow_rects(&self, i: usize) -> [[f32; 4]; 2] {
        let y = self.mod_row_y(i) + (MOD_ROW - 30.0) / 2.0;
        [[MODS_X + MODS_W - 84.0, y, 32.0, 30.0], [MODS_X + MODS_W - 46.0, y, 32.0, 30.0]]
    }

    /// A setting's "<" and ">" buttons (numbers and choices).
    fn pref_arrow_rects(&self, i: usize) -> [[f32; 4]; 2] {
        let y = self.set_row_y(i) + (SET_ROW - 28.0) / 2.0;
        [[SET_X + SET_W - 226.0, y, 30.0, 28.0], [SET_X + SET_W - 46.0, y, 30.0, 28.0]]
    }

    fn switch_rect(&self, i: usize) -> [f32; 4] {
        [SET_X + SET_W - 82.0, self.set_row_y(i) + (SET_ROW - 26.0) / 2.0, 58.0, 26.0]
    }

    fn header_buttons() -> [(Hit, [f32; 4], &'static str); 3] {
        let y = TOP + 12.0;
        [
            (Hit::AllOn, [MODS_X + MODS_W - 330.0, y, 82.0, 30.0], "All on"),
            (Hit::AllOff, [MODS_X + MODS_W - 240.0, y, 82.0, 30.0], "All off"),
            (Hit::OpenMods, [MODS_X + MODS_W - 150.0, y, 136.0, 30.0], "Open folder"),
        ]
    }

    fn bottom_buttons() -> [(Hit, [f32; 4], &'static str); 4] {
        let y = VIEW_H - 88.0;
        [
            (Hit::Erase, [VIEW_W - 686.0, y + 8.0, 174.0, 42.0], "Erase saved data"),
            (Hit::OpenData, [VIEW_W - 500.0, y + 8.0, 150.0, 42.0], "Data folder"),
            (Hit::Quit, [VIEW_W - 338.0, y + 8.0, 110.0, 42.0], "Quit"),
            (Hit::Play, [VIEW_W - 216.0, y, 184.0, 58.0], "PLAY"),
        ]
    }

    fn skip_rect() -> [f32; 4] {
        [MODS_X, VIEW_H - 74.0, 28.0, 28.0]
    }

    fn hit(&self) -> Option<Hit> {
        let m = self.mouse;
        if self.confirm_erase {
            let (_, yes, no) = Self::erase_dialog();
            return if inside(yes, m) {
                Some(Hit::EraseYes)
            } else if inside(no, m) {
                Some(Hit::EraseNo)
            } else {
                None
            };
        }
        for (h, r, _) in Self::header_buttons().into_iter().chain(Self::bottom_buttons()) {
            if inside(r, m) {
                return Some(h);
            }
        }
        // The checkbox and its label.
        let s = Self::skip_rect();
        if inside([s[0], s[1], 420.0, s[3]], m) {
            return Some(Hit::Skip);
        }
        if inside(Self::mod_list_rect(), m) {
            for i in 0..self.mods.len() {
                let y = self.mod_row_y(i);
                if m.1 < y || m.1 >= y + MOD_ROW {
                    continue;
                }
                if self.mods[i].kind == ModKind::VSlice {
                    let [up, down] = self.mod_arrow_rects(i);
                    if inside(up, m) {
                        return Some(Hit::ModUp(i));
                    }
                    if inside(down, m) {
                        return Some(Hit::ModDown(i));
                    }
                    if inside(self.mod_toggle_rect(i), m) {
                        return Some(Hit::ModToggle(i));
                    }
                }
                return Some(Hit::ModRow(i));
            }
        }
        if inside(Self::set_list_rect(), m) {
            for i in 0..self.rows.len() {
                let y = self.set_row_y(i);
                if m.1 < y || m.1 >= y + SET_ROW {
                    continue;
                }
                if !matches!(self.rows[i].kind, PrefKind::Check(..)) {
                    let [less, more] = self.pref_arrow_rects(i);
                    if inside(less, m) {
                        return Some(Hit::PrefLess(i));
                    }
                    if inside(more, m) {
                        return Some(Hit::PrefMore(i));
                    }
                }
                return Some(Hit::PrefRow(i));
            }
        }
        None
    }

    pub fn mouse_moved(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
        if let Some(Hit::PrefRow(i) | Hit::PrefLess(i) | Hit::PrefMore(i)) = self.hit() {
            self.described = Some(i);
        }
    }

    pub fn wheel(&mut self, notches: f32) {
        if self.confirm_erase {
            return;
        }
        if inside([MODS_X, TOP, MODS_W, PANEL_H], self.mouse) {
            let max = (self.mods.len() as f32 * MOD_ROW - Self::mod_list_rect()[3]).max(0.0);
            self.mod_scroll = (self.mod_scroll - notches * MOD_ROW).clamp(0.0, max);
        } else if inside([SET_X, TOP, SET_W, PANEL_H], self.mouse) {
            let max = (self.rows.len() as f32 * SET_ROW - Self::set_list_rect()[3]).max(0.0);
            self.set_scroll = (self.set_scroll - notches * SET_ROW).clamp(0.0, max);
        }
        // The row under the pointer changed.
        self.mouse_moved(self.mouse.0, self.mouse.1);
    }

    fn toggle_mod(&mut self, i: usize) {
        if self.mods[i].kind != ModKind::VSlice {
            return;
        }
        self.on[i] = !self.on[i];
        mods::set_enabled(&self.mods[i].folder, self.on[i]);
    }

    fn set_all(&mut self, on: bool) {
        for i in 0..self.loadable() {
            if self.on[i] != on {
                self.on[i] = on;
                mods::set_enabled(&self.mods[i].folder, on);
            }
        }
    }

    fn shift_mod(&mut self, i: usize, by: isize) {
        let n = self.loadable();
        let j = i as isize + by;
        if i >= n || j < 0 || j as usize >= n {
            return;
        }
        let j = j as usize;
        self.mods.swap(i, j);
        self.on.swap(i, j);
        self.icons.swap(i, j);
        mods::set_load_order(self.mods[..n].iter().map(|m| m.folder.clone()).collect());
    }

    /// Step a setting: `dir` -1 / +1 for numbers and choices; a switch flips.
    fn change(&mut self, i: usize, dir: i32) {
        if pref_blocked(self.rows[i].name, &self.settings) {
            return;
        }
        let s = &mut self.settings;
        match &self.rows[i].kind {
            PrefKind::Check(get, set) => {
                let v = get(s);
                set(s, !v);
            }
            PrefKind::Num { get, set, min, max, step, .. } => {
                let v = (get(s) + dir * step).clamp(*min, *max);
                set(s, v);
            }
            PrefKind::Enum { names, get, set } => {
                let n = names.len() as i32;
                let v = (get(s) as i32 + dir).rem_euclid(n);
                set(s, v as usize);
            }
        }
        self.settings.clamp();
        self.settings.save();
    }

    pub fn click(&mut self) -> LauncherAction {
        let Some(h) = self.hit() else { return LauncherAction::None };
        match h {
            Hit::ModToggle(i) | Hit::ModRow(i) => self.toggle_mod(i),
            Hit::ModUp(i) => self.shift_mod(i, -1),
            Hit::ModDown(i) => self.shift_mod(i, 1),
            Hit::PrefRow(i) => {
                if matches!(self.rows[i].kind, PrefKind::Check(..)) {
                    self.change(i, 1);
                }
            }
            Hit::PrefLess(i) => self.change(i, -1),
            Hit::PrefMore(i) => self.change(i, 1),
            Hit::AllOn => self.set_all(true),
            Hit::AllOff => self.set_all(false),
            Hit::OpenMods => crate::chart_editor::open_folder(&mods::mods_dir()),
            Hit::OpenData => crate::chart_editor::open_folder(&crate::settings::data_dir()),
            Hit::Skip => {
                self.settings.show_launcher = !self.settings.show_launcher;
                self.settings.save();
            }
            Hit::Play => return LauncherAction::Play,
            Hit::Quit => return LauncherAction::Quit,
            Hit::Erase => self.confirm_erase = true,
            Hit::EraseNo => self.confirm_erase = false,
            Hit::EraseYes => {
                self.confirm_erase = false;
                self.erase();
                return LauncherAction::Erased;
            }
        }
        LauncherAction::None
    }

    pub fn key(&mut self, code: KeyCode) -> LauncherAction {
        // The dialog only closes from the keyboard; erasing takes a click.
        if self.confirm_erase {
            if code == KeyCode::Escape {
                self.confirm_erase = false;
            }
            return LauncherAction::None;
        }
        match code {
            KeyCode::Enter | KeyCode::NumpadEnter => LauncherAction::Play,
            KeyCode::Escape => LauncherAction::Quit,
            _ => LauncherAction::None,
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.time += dt;
    }

    pub fn time(&self) -> f32 {
        self.time
    }

    fn font(&self, bold: bool) -> Option<&TtfFont> {
        if bold {
            self.bold.as_ref().or(self.font.as_ref())
        } else {
            self.font.as_ref()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&self, gfx: &mut Gfx, bold: bool, s: &str, x: f32, y: f32, size: f32, color: Color) -> f32 {
        match self.font(bold) {
            Some(f) => f.draw(gfx, s, x, y, size, color),
            None => 0.0,
        }
    }

    fn width(&self, gfx: &mut Gfx, bold: bool, s: &str, size: f32) -> f32 {
        self.font(bold).map_or(0.0, |f| f.width(gfx, s, size))
    }

    /// Text centred in a rectangle.
    #[allow(clippy::too_many_arguments)]
    fn label(&self, gfx: &mut Gfx, bold: bool, s: &str, r: [f32; 4], size: f32, color: Color) {
        let Some(f) = self.font(bold) else { return };
        let w = f.width(gfx, s, size);
        let h = f.line_height(size);
        f.draw(gfx, s, r[0] + (r[2] - w) / 2.0, r[1] + (r[3] - h) / 2.0, size, color);
    }

    fn fit(&self, gfx: &mut Gfx, bold: bool, s: &str, size: f32, width: f32) -> String {
        match self.font(bold) {
            Some(f) => mods::ellipsize(gfx, f, s, size, width),
            None => s.to_owned(),
        }
    }

    fn button(&self, gfx: &mut Gfx, r: [f32; 4], text: &str, size: f32, hot: bool, primary: bool) {
        let fill = match (primary, hot) {
            (true, true) => RUST_HI,
            (true, false) => RUST,
            (false, true) => BUTTON_HOT,
            (false, false) => BUTTON,
        };
        gfx.rect(r[0], r[1], r[2], r[3], fill);
        outline(gfx, r, 2.0, [0.0, 0.0, 0.0, 0.55]);
        self.label(gfx, true, text, r, size, if primary { [1.0, 0.97, 0.93, 1.0] } else { STEEL });
    }

    fn checkbox(gfx: &mut Gfx, r: [f32; 4], on: bool, enabled: bool) {
        gfx.rect(r[0], r[1], r[2], r[3], if on && enabled { ON } else { [0.12, 0.11, 0.10, 1.0] });
        outline(gfx, r, 2.0, if enabled { [0.55, 0.52, 0.50, 1.0] } else { [0.3, 0.28, 0.27, 1.0] });
        if on && enabled {
            // A tick, from two bars.
            let (x, y, s) = (r[0], r[1], r[2] / 26.0);
            for k in 0..6 {
                let k = k as f32;
                gfx.rect(x + (6.0 + k) * s, y + (12.0 + k) * s, 3.0 * s, 3.0 * s, [1.0; 4]);
            }
            for k in 0..10 {
                let k = k as f32;
                gfx.rect(x + (11.0 + k) * s, y + (17.0 - k * 1.1) * s, 3.0 * s, 3.0 * s, [1.0; 4]);
            }
        }
    }

    fn clip(gfx: &mut Gfx, r: [f32; 4], draw: impl FnOnce(&mut Gfx)) {
        gfx.mask(MaskOp::Begin);
        gfx.rect(r[0], r[1], r[2], r[3], [1.0; 4]);
        gfx.mask(MaskOp::Content);
        draw(gfx);
        gfx.mask(MaskOp::End);
        gfx.rect(r[0], r[1], r[2], r[3], [1.0; 4]);
        gfx.mask(MaskOp::Done);
    }

    pub fn draw(&self, gfx: &mut Gfx) {
        gfx.begin([0.03, 0.02, 0.02, 1.0]);
        gfx.image(self.backdrop, [0.0, 0.0, 320.0, 180.0], 0.0, 0.0, VIEW_W, VIEW_H, [1.0; 4]);
        gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.0, 0.0, 0.0, 0.35]);
        let hot = self.hit();

        // Header: the logo, the title, the version and where things are.
        let s = 0.24;
        let (lw, lh) = (logo::LOGO_W as f32 * s, logo::LOGO_H as f32 * s);
        let bob = (self.time * 1.6).sin() * 2.0;
        gfx.image(self.logo, [0.0, 0.0, logo::LOGO_W as f32, logo::LOGO_H as f32], 22.0, 8.0 + bob, lw, lh, [1.0; 4]);
        self.text(gfx, true, "Launcher", 22.0 + lw + 16.0, 26.0, 36.0, STEEL);
        let version = format!("Rusted Mic {}  ·  based on Funkin' v{}", env!("CARGO_PKG_VERSION"), crate::BASED_ON);
        self.text(gfx, false, &version, 22.0 + lw + 18.0, 76.0, 17.0, DIM);
        let assets = format!("Game files: {}", self.assets_root.display());
        let assets = self.fit(gfx, false, &assets, 15.0, 520.0);
        let w = self.width(gfx, false, &assets, 15.0);
        self.text(gfx, false, &assets, VIEW_W - 32.0 - w, 34.0, 15.0, FAINT);
        let enabled = self.on.iter().filter(|o| **o).count();
        let summary = format!("{enabled} of {} mods on", self.loadable());
        let w = self.width(gfx, false, &summary, 17.0);
        self.text(gfx, false, &summary, VIEW_W - 32.0 - w, 60.0, 17.0, DIM);

        self.draw_mods(gfx, hot);
        self.draw_settings(gfx, hot);

        // Footer.
        let r = Self::skip_rect();
        Self::checkbox(gfx, r, !self.settings.show_launcher, true);
        let lc = if hot == Some(Hit::Skip) { STEEL } else { [0.78, 0.76, 0.74, 1.0] };
        self.text(gfx, false, "Skip the launcher next time", r[0] + 40.0, r[1] + 1.0, 19.0, lc);
        self.text(gfx, false, "(turn it back on from the in-game Mods menu)", r[0] + 40.0, r[1] + 26.0, 14.0, FAINT);
        for (h, r, t) in Self::bottom_buttons() {
            let primary = h == Hit::Play;
            self.button(gfx, r, t, if primary { 28.0 } else { 18.0 }, hot == Some(h), primary);
        }
        let keys = "Enter: play    Esc: quit";
        let w = self.width(gfx, false, keys, 14.0);
        self.text(gfx, false, keys, VIEW_W - 32.0 - w, VIEW_H - 26.0, 14.0, FAINT);
        if let Some((n, at)) = &self.notice {
            let a = (1.0 - (self.time - at - 3.0) / 0.5).clamp(0.0, 1.0);
            if a > 0.0 {
                let w = self.width(gfx, false, n, 15.0);
                self.text(gfx, false, n, VIEW_W - 599.0 - w / 2.0, VIEW_H - 26.0, 15.0, [0.95, 0.62, 0.55, a]);
            }
        }
        if self.confirm_erase {
            self.draw_erase_dialog(gfx, hot);
        }
        // Fade in.
        let a = 1.0 - (self.time / 0.3).min(1.0);
        if a > 0.0 {
            gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.03, 0.02, 0.02, a]);
        }
    }

    fn draw_erase_dialog(&self, gfx: &mut Gfx, hot: Option<Hit>) {
        gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.0, 0.0, 0.0, 0.6]);
        let (r, yes, no) = Self::erase_dialog();
        gfx.rect(r[0], r[1], r[2], r[3], [0.09, 0.08, 0.08, 1.0]);
        outline(gfx, r, 2.0, DANGER);
        let (x, y) = (r[0] + 28.0, r[1] + 22.0);
        self.text(gfx, true, "Erase all saved data?", x, y, 28.0, STEEL);
        let lines = [
            "Scores, unlocks and favourites, settings and controls, the",
            "mod list and mod options, and chart editor backups are",
            "deleted for good. This can't be undone.",
            "Game files and the mods themselves are kept.",
        ];
        for (k, l) in lines.iter().enumerate() {
            let c = if k == 3 { DIM } else { [0.80, 0.78, 0.76, 1.0] };
            self.text(gfx, false, l, x, y + 52.0 + k as f32 * 26.0 + if k == 3 { 8.0 } else { 0.0 }, 18.0, c);
        }
        let fill = if hot == Some(Hit::EraseYes) { DANGER_HI } else { DANGER };
        gfx.rect(yes[0], yes[1], yes[2], yes[3], fill);
        outline(gfx, yes, 2.0, [0.0, 0.0, 0.0, 0.55]);
        self.label(gfx, true, "Erase everything", yes, 18.0, [1.0, 0.95, 0.93, 1.0]);
        self.button(gfx, no, "Cancel", 18.0, hot == Some(Hit::EraseNo), false);
    }

    fn draw_mods(&self, gfx: &mut Gfx, hot: Option<Hit>) {
        gfx.rect(MODS_X, TOP, MODS_W, PANEL_H, PANEL);
        outline(gfx, [MODS_X, TOP, MODS_W, PANEL_H], 1.0, [1.0, 1.0, 1.0, 0.08]);
        self.text(gfx, true, "Mods", MODS_X + 16.0, TOP + 10.0, 26.0, STEEL);
        for (h, r, t) in Self::header_buttons() {
            self.button(gfx, r, t, 15.0, hot == Some(h), false);
        }
        gfx.rect(MODS_X + 12.0, TOP + HEAD - 2.0, MODS_W - 24.0, 1.0, [1.0, 1.0, 1.0, 0.1]);
        let list = Self::mod_list_rect();
        if self.mods.is_empty() {
            self.text(gfx, false, "No mods yet. Put mod folders in the mods folder", MODS_X + 20.0, TOP + HEAD + 20.0, 18.0, DIM);
            self.text(gfx, false, "(\"Open folder\" above), then start the launcher again.", MODS_X + 20.0, TOP + HEAD + 46.0, 18.0, DIM);
        }
        Self::clip(gfx, list, |gfx| {
            let n = self.loadable();
            for i in 0..self.mods.len() {
                let y = self.mod_row_y(i);
                if y + MOD_ROW < list[1] || y > list[1] + list[3] {
                    continue;
                }
                let m = &self.mods[i];
                let vslice = m.kind == ModKind::VSlice;
                let row_hot = matches!(hot, Some(Hit::ModRow(j) | Hit::ModToggle(j) | Hit::ModUp(j) | Hit::ModDown(j)) if j == i);
                if row_hot && vslice {
                    gfx.rect(MODS_X + 4.0, y + 2.0, MODS_W - 8.0, MOD_ROW - 4.0, ROW_HOT);
                }
                Self::checkbox(gfx, self.mod_toggle_rect(i), self.on[i], vslice);
                // The icon (or the title's first letter).
                let (ix, iy, isz) = (MODS_X + 52.0, y + (MOD_ROW - 44.0) / 2.0, 44.0);
                let alpha = if self.on[i] { 1.0 } else { 0.4 };
                match &self.icons[i] {
                    Some(icon) => {
                        let [_, _, fw, fh] = icon.frame;
                        let sc = (isz / fw).min(isz / fh);
                        let (w, h) = (fw * sc, fh * sc);
                        gfx.image(icon.tex, icon.frame, ix + (isz - w) / 2.0, iy + (isz - h) / 2.0, w, h, [1.0, 1.0, 1.0, alpha]);
                    }
                    None => {
                        let c = m.color.unwrap_or([0.55, 0.36, 1.0, 1.0]);
                        gfx.rect(ix, iy, isz, isz, [c[0] * 0.4, c[1] * 0.4, c[2] * 0.4, alpha]);
                        let letter: String = m.title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
                        self.label(gfx, true, &letter, [ix, iy, isz, isz], 24.0, [1.0, 1.0, 1.0, 0.85 * alpha]);
                    }
                }
                let tx = ix + isz + 14.0;
                let room = if vslice { MODS_X + MODS_W - 96.0 - tx } else { MODS_X + MODS_W - 16.0 - tx };
                let title = self.fit(gfx, true, &m.title, 19.0, room);
                let tc = if vslice && self.on[i] { STEEL } else { DIM };
                self.text(gfx, true, &title, tx, y + 7.0, 19.0, tc);
                let sub = if vslice {
                    let mut parts = vec![format!("#{} in load order", i + 1)];
                    if let Some(v) = &m.version {
                        parts.push(format!("v{v}"));
                    }
                    if let Some(a) = &m.author {
                        parts.push(format!("by {a}"));
                    }
                    parts.join("  ·  ")
                } else if m.kind == ModKind::Psych {
                    "Psych Engine mod: convert it in the in-game Mods menu".to_owned()
                } else {
                    "Not a mod this game can load".to_owned()
                };
                let sub = self.fit(gfx, false, &sub, 14.0, room);
                self.text(gfx, false, &sub, tx, y + 32.0, 14.0, FAINT);
                if vslice {
                    let [up, down] = self.mod_arrow_rects(i);
                    self.button(gfx, up, "▲", 13.0, hot == Some(Hit::ModUp(i)) && i > 0, false);
                    self.button(gfx, down, "▼", 13.0, hot == Some(Hit::ModDown(i)) && i + 1 < n, false);
                }
                gfx.rect(MODS_X + 12.0, y + MOD_ROW - 1.0, MODS_W - 24.0, 1.0, [1.0, 1.0, 1.0, 0.05]);
            }
        });
        let note = "Later mods in the load order win when two change the same file.";
        self.text(gfx, false, note, MODS_X + 16.0, TOP + PANEL_H - NOTE_H + 8.0, 14.0, FAINT);
    }

    fn draw_settings(&self, gfx: &mut Gfx, hot: Option<Hit>) {
        gfx.rect(SET_X, TOP, SET_W, PANEL_H, PANEL);
        outline(gfx, [SET_X, TOP, SET_W, PANEL_H], 1.0, [1.0, 1.0, 1.0, 0.08]);
        self.text(gfx, true, "Settings", SET_X + 16.0, TOP + 10.0, 26.0, STEEL);
        let hint = "Scroll for more";
        let w = self.width(gfx, false, hint, 14.0);
        self.text(gfx, false, hint, SET_X + SET_W - 16.0 - w, TOP + 20.0, 14.0, FAINT);
        gfx.rect(SET_X + 12.0, TOP + HEAD - 2.0, SET_W - 24.0, 1.0, [1.0, 1.0, 1.0, 0.1]);
        let list = Self::set_list_rect();
        Self::clip(gfx, list, |gfx| {
            for (i, p) in self.rows.iter().enumerate() {
                let y = self.set_row_y(i);
                if y + SET_ROW < list[1] || y > list[1] + list[3] {
                    continue;
                }
                let blocked = pref_blocked(p.name, &self.settings);
                let row_hot = !blocked && matches!(hot, Some(Hit::PrefRow(j) | Hit::PrefLess(j) | Hit::PrefMore(j)) if j == i);
                if row_hot {
                    gfx.rect(SET_X + 4.0, y + 1.0, SET_W - 8.0, SET_ROW - 2.0, ROW_HOT);
                }
                let ly = y + (SET_ROW - self.font(false).map_or(18.0, |f| f.line_height(18.0))) / 2.0;
                self.text(gfx, false, p.name, SET_X + 18.0, ly, 18.0, if blocked { FAINT } else { STEEL });
                match &p.kind {
                    PrefKind::Check(get, _) => {
                        let on = get(&self.settings);
                        let r = self.switch_rect(i);
                        let fade = |c: Color| if blocked { [c[0], c[1], c[2], 0.3] } else { c };
                        gfx.rect(r[0], r[1], r[2], r[3], fade(if on { ON } else { OFF }));
                        let k = if on { r[0] + r[2] - 24.0 } else { r[0] + 2.0 };
                        gfx.rect(k, r[1] + 2.0, 22.0, r[3] - 4.0, fade([0.95, 0.94, 0.92, 1.0]));
                        let t = if blocked { "Unavailable" } else if on { "On" } else { "Off" };
                        let w = self.width(gfx, false, t, 15.0);
                        self.text(gfx, false, t, r[0] - 12.0 - w, ly + 1.0, 15.0, if on { STEEL } else { DIM });
                    }
                    PrefKind::Num { get, pct, .. } => {
                        let v = get(&self.settings);
                        let t = if *pct {
                            format!("{v}%")
                        } else if p.name == "Global Offset" {
                            format!("{v} ms")
                        } else {
                            v.to_string()
                        };
                        self.stepper(gfx, i, &t, hot);
                    }
                    PrefKind::Enum { names, get, .. } => {
                        let t = names.get(get(&self.settings)).copied().unwrap_or("?");
                        self.stepper(gfx, i, t, hot);
                    }
                }
            }
        });
        // The hovered setting's description.
        let dy = TOP + PANEL_H - DESC_H;
        gfx.rect(SET_X + 12.0, dy, SET_W - 24.0, 1.0, [1.0, 1.0, 1.0, 0.1]);
        if let Some(p) = self.described.and_then(|i| self.rows.get(i)) {
            let lines: Vec<String> = match self.font(false) {
                Some(f) => p.desc.lines().flat_map(|l| mods::wrap(gfx, f, l, 15.0, SET_W - 32.0)).collect(),
                None => p.desc.lines().map(str::to_owned).collect(),
            };
            for (k, line) in lines.iter().take(2).enumerate() {
                let line = if k == 1 && lines.len() > 2 { format!("{line}…") } else { line.clone() };
                let line = self.fit(gfx, false, &line, 15.0, SET_W - 32.0);
                self.text(gfx, false, &line, SET_X + 16.0, dy + 10.0 + k as f32 * 22.0, 15.0, DIM);
            }
        } else {
            self.text(gfx, false, "Point at a setting to see what it does.", SET_X + 16.0, dy + 10.0, 15.0, FAINT);
        }
    }

    /// "<  value  >" for a number or a choice.
    fn stepper(&self, gfx: &mut Gfx, i: usize, value: &str, hot: Option<Hit>) {
        let [less, more] = self.pref_arrow_rects(i);
        self.button(gfx, less, "<", 16.0, hot == Some(Hit::PrefLess(i)), false);
        self.button(gfx, more, ">", 16.0, hot == Some(Hit::PrefMore(i)), false);
        let mid = [less[0] + less[2], less[1], more[0] - less[0] - less[2], less[3]];
        self.label(gfx, false, value, mid, 17.0, STEEL);
    }
}

fn outline(gfx: &mut Gfx, r: [f32; 4], t: f32, c: Color) {
    gfx.rect(r[0], r[1], r[2], t, c);
    gfx.rect(r[0], r[1] + r[3] - t, r[2], t, c);
    gfx.rect(r[0], r[1] + t, t, r[3] - 2.0 * t, c);
    gfx.rect(r[0] + r[2] - t, r[1] + t, t, r[3] - 2.0 * t, c);
}
