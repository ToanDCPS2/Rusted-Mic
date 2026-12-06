//! The HaxeUI parts of the chart editor that are not toolboxes or dialogs:
//! the menu bar (`ChartEditorState.menubar*`, `menubar.xml`), the playbar
//! and its head (`playbar.xml`, `playbar-head.xml`), the note selection
//! buttons (`buttonSelectOpponent` / `buttonSelectPlayer` /
//! `buttonSelectEvent`), the health icon clicks, the character icon selector
//! (`ChartEditorCharacterIconSelectorMenu`), notifications
//! (`ChartEditorNotificationHandler`) and the context menus
//! (`ChartEditorContextMenuHandler`, `contextmenus/*`).
//!
//! [`run`] lays all of it (and [`super::toolboxes`] and [`super::dialogs`])
//! out once a frame. While it runs, `ed.input` and `ed.ui` are moved into
//! the [`Ui`], so anything that needs them (opening a dialog, copying, which
//! places its text at the mouse) is queued as an [`Act`] and applied after.

use std::path::{Path, PathBuf};

use funkin_core::editor::util::title_case;
use funkin_core::editor::{Command, NoticeLevel, BASE_QUANT, BASE_QUANT_INDEX, SNAP_QUANTS};
use funkin_core::song::fnfc::ChartFile;
use funkin_core::song::{importer, SongRegistry};
use winit::keyboard::KeyCode;

use super::ui::{self, inside, rgb, Cmd, Ui, BUTTON_SIZE};
use super::{
    file_name, CharSlot, ChartEditor, ContextTarget, DialogKind, IconSelector, LiveInput, Toolbox, G, GRID_INITIAL_Y_POS, GRID_X_POS, MENU_BAR_HEIGHT,
    NOTE_SELECT_BUTTON_HEIGHT, PLAYBAR_HEAD_Y, PLAYBAR_HEIGHT,
};
use crate::audio::Audio;

/// Something to do once the UI pass is over (it holds `ed.input` / `ed.ui`).
pub(super) type Act = Box<dyn FnOnce(&mut ChartEditor, &SongRegistry, &Audio)>;

pub(super) fn act(f: impl FnOnce(&mut ChartEditor, &SongRegistry, &Audio) + 'static) -> Act {
    Box::new(f)
}

/// The UI pass: returns (the mouse is over the UI, a click landed on it).
pub(super) fn run(ed: &mut ChartEditor, dt: f32, registry: &SongRegistry, audio: &Audio) -> (bool, bool) {
    ed.custom_tex.clear();
    ed.custom_events.clear();
    let mut input = std::mem::take(&mut ed.input);
    let mut st = std::mem::take(&mut ed.ui);
    if st.focus.is_some() && input.mods.ctrl && input.key_once(KeyCode::KeyV) {
        st.paste = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok());
        input.text.clear();
    }
    st.theme = ui::Theme::new(ed.theme_dark);
    let font = ed.ui_font.clone().or_else(|| ed.font.clone());
    let mut acts: Vec<Act> = vec![];
    let mut pick = None;
    let (cmds, used, clicked) = {
        let mut ui = Ui::new(&mut input, &mut st, font.as_deref(), dt);
        ui.set_pick(ed.pick.take());
        // Bottom to top: what is drawn later is hit first.
        note_select_buttons(ed, &mut ui);
        health_icons(ed, &mut ui);
        super::toolboxes::run(ed, &mut ui, dt, audio, &mut acts);
        playbar(ed, &mut ui, audio);
        playbar_head(ed, &mut ui, audio);
        context_menu(ed, &mut ui, &mut acts);
        icon_selector(ed, &mut ui, dt);
        menubar(ed, &mut ui, audio, &mut acts);
        super::dialogs::run(ed, &mut ui, dt, &mut acts);
        notifications(ed, &mut ui);
        ui.finish(&mut pick)
    };
    ed.pick = pick;
    ed.cmds = cmds;
    ed.input = input;
    ed.ui = st;
    for a in acts {
        a(ed, registry, audio);
    }
    (used, clicked)
}

/// `showToolbox` / `hideToolbox`: with the `openWindow` / `exitWindow` sounds.
pub(super) fn set_toolbox(ed: &mut ChartEditor, t: Toolbox, open: bool) {
    let w = ed.win.get(t);
    if w.open == open {
        return;
    }
    if open {
        w.show();
    } else {
        w.open = false;
    }
    ed.s.sfx.push(if open { "openWindow" } else { "exitWindow" });
}

/// Multiply the alpha of the commands from `start` on (a fading layer).
fn fade_cmds(ui: &mut Ui, start: usize, alpha: f32) {
    if alpha >= 1.0 {
        return;
    }
    for c in &mut ui.cmds[start..] {
        match c {
            Cmd::Rect(_, col) | Cmd::Text(_, _, _, col, _) => col[3] *= alpha,
            Cmd::Custom(..) => {}
        }
    }
}

/// `FlxEase.quartOut`.
fn quart_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

/// Push a pixel icon for `Cmd::Custom` (or ask for it to be loaded); its custom id.
pub(super) fn pixel_icon(ed: &mut ChartEditor, id: &str) -> Option<u32> {
    match ed.pixel_icons.get(id) {
        Some(Some(t)) => {
            ed.custom_tex.push(*t);
            Some(super::draw::CUSTOM_TEX_BASE + ed.custom_tex.len() as u32 - 1)
        }
        Some(None) => None,
        None => {
            if !ed.pixel_icon_wanted.iter().any(|w| w == id) {
                ed.pixel_icon_wanted.push(id.to_owned());
            }
            None
        }
    }
}

/// A character button's text (`ChartEditorCharacterIconSelectorMenu` / metadata toolbox):
/// the name cut to 6 characters and a ".", or "None".
pub(super) fn short_name(name: &str) -> String {
    if name.is_empty() {
        return "None".into();
    }
    if name.chars().count() > 6 {
        format!("{}.", name.chars().take(6).collect::<String>())
    } else {
        name.to_owned()
    }
}

// ----------------------------------------------------------------------
// Note selection buttons and health icons
// ----------------------------------------------------------------------

/// `buttonSelectOpponent` / `buttonSelectPlayer` / `buttonSelectEvent` (and the blank one over the ticks).
fn note_select_buttons(ed: &mut ChartEditor, ui: &mut Ui) {
    let y = GRID_INITIAL_Y_POS - NOTE_SELECT_BUTTON_HEIGHT;
    let h = NOTE_SELECT_BUTTON_HEIGHT;
    let meta = ed.s.metadata_or_default();
    let name = |id: &str, d: &str| if id.is_empty() { d.to_owned() } else { ed.character_name(id) };
    let opp = name(&meta.play_data.characters.opponent, "Opponent");
    let player = name(&meta.play_data.characters.player, "Player");
    let shift = ui.input.mods.shift;
    // The dummy over the measure ticks.
    ui.button_at([GRID_X_POS - G, y, G, h], "", true);
    let note_tip = "Click to set selection to all notes on this side.\nShift-click to add all notes on this side to selection.";
    for (r, label, lo) in [([GRID_X_POS, y, G * 4.0, h], opp, 4), ([GRID_X_POS + G * 4.0, y, G * 4.0, h], player, 0)] {
        let label = ui.fit_head(&label, r[2] - 8.0, BUTTON_SIZE);
        ui.tooltip(r, note_tip);
        if ui.button_at(r, &label, true) {
            let notes: Vec<_> = ed.s.notes().iter().filter(|n| n.data >= lo && n.data < lo + 4).cloned().collect();
            let c = if shift { Command::SelectItems { notes, events: vec![] } } else { Command::set_selection(notes, vec![]) };
            ed.s.perform(c);
        }
    }
    let r = [GRID_X_POS + G * 8.0, y, G, h];
    ui.tooltip(r, "Click to set selection to all events.\nShift-click to add all events to selection.");
    let clicked = ui.button_at(r, "", true);
    ui.custom(super::draw::CUSTOM_EVENT_DEFAULT, [r[0] + 4.0, r[1] + 4.0, r[2] - 8.0, r[3] - 8.0]);
    if clicked {
        let events = ed.s.events().to_vec();
        let c = if shift { Command::SelectItems { notes: vec![], events } } else { Command::set_selection(vec![], events) };
        ed.s.perform(c);
    }
}

/// Clicking a health icon opens the icon selector under it; Ctrl opens the preview toolbox.
fn health_icons(ed: &mut ChartEditor, ui: &mut Ui) {
    for (i, r) in ed.health_icon_rects().into_iter().enumerate() {
        let Some(r) = r else { continue };
        if ui.click(r) {
            if ui.input.mods.ctrl {
                set_toolbox(ed, if i == 0 { Toolbox::PlayerPreview } else { Toolbox::OpponentPreview }, true);
            } else {
                // `lockPosition`: centred under the icon.
                let slot = if i == 0 { CharSlot::Player } else { CharSlot::Opponent };
                ed.icon_selector = Some(IconSelector { slot, x: r[0] + r[2] / 2.0 - ICON_MENU_W / 2.0, y: r[1] + r[3], age: 0.0 });
                scroll_icon_selector(ed, ui, slot);
            }
        }
    }
}

// ----------------------------------------------------------------------
// Icon selector (`ChartEditorCharacterIconSelectorMenu`, `character-icon-selector.xml`)
// ----------------------------------------------------------------------

const ICON_MENU_W: f32 = 410.0;
const ICON_MENU_H: f32 = 185.0;
const ICON_VIEW: [f32; 2] = [390.0, 150.0];
const ICON_PITCH: f32 = 80.0;
const ICON_COLS: usize = 5;

/// "" (none), then the character ids, sorted.
fn icon_entries(ed: &ChartEditor) -> Vec<String> {
    let mut ids: Vec<String> = ed.characters.iter().map(|c| c.0.clone()).collect();
    ids.sort();
    ids.insert(0, String::new());
    ids
}

fn slot_character(ed: &ChartEditor, slot: CharSlot) -> String {
    let c = ed.s.metadata_or_default().play_data.characters;
    match slot {
        CharSlot::Player => c.player,
        CharSlot::Girlfriend => c.girlfriend,
        CharSlot::Opponent => c.opponent,
    }
}

/// Scroll to the current character's row (`charSelectScroll.vscrollPos`).
pub(super) fn scroll_icon_selector(ed: &ChartEditor, ui: &mut Ui, slot: CharSlot) {
    let cur = slot_character(ed, slot);
    let idx = icon_entries(ed).iter().position(|c| *c == cur).unwrap_or(0);
    ui.st.scrolls.insert("iconSelector".into(), (idx / ICON_COLS) as f32 * ICON_PITCH);
}

fn icon_selector(ed: &mut ChartEditor, ui: &mut Ui, dt: f32) {
    let Some(sel) = &mut ed.icon_selector else { return };
    sel.age += dt;
    let (slot, age) = (sel.slot, sel.age);
    let x = sel.x.clamp(0.0, 1280.0 - ICON_MENU_W);
    let y = sel.y.clamp(MENU_BAR_HEIGHT, 720.0 - ICON_MENU_H);
    // Fade in, sliding down 10 px (0.2 s, quartOut).
    let k = quart_out(age / 0.2);
    let y = y - 10.0 * (1.0 - k);
    let r = [x, y, ICON_MENU_W, ICON_MENU_H];
    // A click off the menu closes it.
    if (ui.input.pressed[0] || ui.input.pressed[1]) && !inside(r, ui.input.mouse) {
        ed.icon_selector = None;
        return;
    }
    let start = ui.cmds.len();
    let th = ui.th;
    ui.begin_area("popup:iconSelector", r);
    ui.rect([x + 2.0, y + 2.0, r[2], r[3]], [0.0, 0.0, 0.0, 0.25]);
    ui.rect(r, th.body);
    ui.border(r, 1.0, th.border);
    let view = [x + 10.0, y + 8.0, ICON_VIEW[0], ICON_VIEW[1]];
    ui.rect(view, th.solid);
    ui.border(view, 1.0, th.field_border);
    let ids = icon_entries(ed);
    let rows = ids.len().div_ceil(ICON_COLS);
    let max_scroll = ((rows as f32) * ICON_PITCH - ICON_PITCH * 2.0).max(0.0);
    let mut scroll = ui.st.scrolls.get("iconSelector").copied().unwrap_or(0.0).clamp(0.0, max_scroll);
    if ui.hot(view) && ui.input.wheel != 0.0 {
        scroll = (scroll - ui.input.wheel.signum() * ICON_PITCH).clamp(0.0, max_scroll);
        ui.input.wheel = 0.0;
    }
    // Whole rows only (there is no clipping).
    scroll = (scroll / ICON_PITCH).round() * ICON_PITCH;
    ui.st.scrolls.insert("iconSelector".into(), scroll);
    let cur = slot_character(ed, slot);
    let mut hovered: Option<String> = None;
    let first_row = (scroll / ICON_PITCH) as usize;
    for (i, id) in ids.iter().enumerate() {
        let row = i / ICON_COLS;
        if row < first_row || row >= first_row + 2 {
            continue;
        }
        let bx = view[0] + 4.0 + (i % ICON_COLS) as f32 * 77.0;
        let by = view[1] + 2.0 + (row - first_row) as f32 * ICON_PITCH;
        let br = [bx, by, 70.0, 70.0];
        let name = if id.is_empty() { String::new() } else { ed.character_name(id) };
        if ui.hot(br) {
            hovered = Some(id.clone());
        }
        let clicked = ui.button_at_sized(br, "", true, BUTTON_SIZE);
        if *id == cur {
            ui.border(br, 2.0, th.accent);
        }
        if !id.is_empty() {
            if let Some(cid) = pixel_icon(ed, id) {
                ui.custom(cid, [bx + 15.0, by + 4.0, 40.0, 40.0]);
            }
        }
        let label = short_name(&name);
        let tw = ui.measure_sized(&label, BUTTON_SIZE);
        ui.text_sized(bx + (70.0 - tw) / 2.0, by + 50.0, BUTTON_SIZE, &label, th.text);
        if clicked {
            // `setCharacter`: the menu stays open.
            let m = ed.s.metadata_mut();
            match slot {
                CharSlot::Player => m.play_data.characters.player = id.clone(),
                CharSlot::Girlfriend => m.play_data.characters.girlfriend = id.clone(),
                CharSlot::Opponent => m.play_data.characters.opponent = id.clone(),
            }
            ed.s.dirty = true;
            ed.s.audio_version += 1;
        }
    }
    // `charSelectLabel`: the hovered character, else the current one.
    let text = match hovered.as_deref() {
        Some("") => "None".to_owned(),
        Some(id) => format!("{} [{id}]", ed.character_name(id)),
        None if cur.is_empty() => "(choose a character)".to_owned(),
        None => format!("{} [{cur}]", ed.character_name(&cur)),
    };
    let tw = ui.measure_sized(&text, 14.0);
    ui.text_sized(x + (ICON_MENU_W - tw) / 2.0, view[1] + view[3] + 5.0, 14.0, &text, th.text);
    ui.end_area();
    fade_cmds(ui, start, k);
}

// ----------------------------------------------------------------------
// Notifications (`ChartEditorNotificationHandler`, `NotificationManager`)
// ----------------------------------------------------------------------

/// `GUTTER` / the baseline the stack grows up from.
const NOTIFY_GUTTER: f32 = 45.0;
const NOTIFY_BASELINE: f32 = 720.0 - 65.0;
const NOTIFY_W: f32 = 300.0;

pub(super) fn wrap_lines(ui: &Ui, text: &str, w: f32, size: f32) -> Vec<String> {
    let mut out = vec![];
    for line in text.lines() {
        let mut cur = String::new();
        for word in line.split(' ') {
            let next = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
            if ui.measure_sized(&next, size) > w && !cur.is_empty() {
                out.push(std::mem::replace(&mut cur, word.to_owned()));
            } else {
                cur = next;
            }
        }
        out.push(cur);
    }
    out
}

fn notifications(ed: &mut ChartEditor, ui: &mut Ui) {
    let th = ui.th;
    let mut bottom = NOTIFY_BASELINE;
    for (n, remaining) in ed.notifications.iter().rev() {
        let age = super::NOTIFICATION_DISMISS_TIME - remaining;
        let alpha = (age / 0.25).min(remaining / 0.25).clamp(0.0, 1.0);
        let lines = if n.body.is_empty() { vec![] } else { wrap_lines(ui, &n.body, NOTIFY_W - 24.0, 12.0) };
        let h = 30.0 + lines.len() as f32 * 15.0 + if lines.is_empty() { 0.0 } else { 6.0 };
        // Fade in from below.
        let slide = 20.0 * (1.0 - quart_out(age / 0.25));
        let r = [NOTIFY_GUTTER, bottom - h + slide, NOTIFY_W, h];
        let start = ui.cmds.len();
        let col = match n.level {
            NoticeLevel::Success => rgb(0x4CAF50, 1.0),
            NoticeLevel::Info => rgb(0x2196F3, 1.0),
            NoticeLevel::Warning => rgb(0xFFC107, 1.0),
            NoticeLevel::Error => rgb(0xF44336, 1.0),
        };
        ui.rect([r[0] + 2.0, r[1] + 2.0, r[2], r[3]], [0.0, 0.0, 0.0, 0.25]);
        ui.rect(r, th.body);
        ui.rect([r[0], r[1], 4.0, r[3]], col);
        ui.border(r, 1.0, th.border);
        ui.disc(r[0] + 18.0, r[1] + 15.0, 6.0, col);
        ui.text_sized(r[0] + 30.0, r[1] + 7.0, 14.0, &n.title, th.text);
        for (i, l) in lines.iter().enumerate() {
            ui.text_sized(r[0] + 12.0, r[1] + 30.0 + i as f32 * 15.0, 12.0, l, th.text);
        }
        fade_cmds(ui, start, alpha);
        bottom -= h + 10.0;
    }
}

// ----------------------------------------------------------------------
// Menus (`MenuBar`, `Menu`, `MenuItem`, `MenuCheckBox`, `MenuOptionBox`)
// ----------------------------------------------------------------------

/// A setter for a menu slider (applied as it moves).
type SliderSet = fn(&mut ChartEditor, f64, &Audio);

enum MItem {
    Item { label: String, hint: &'static str, tip: &'static str, enabled: bool, act: Option<Act> },
    Check { label: String, tip: &'static str, value: bool, enabled: bool, act: Option<Act> },
    Opt { label: String, value: bool, act: Option<Act> },
    Sep,
    /// `menuHeader` labels (16 px).
    Header(String),
    /// A label over a slider (0-100) with `(major, minor)` ticks.
    Slider { id: &'static str, label: String, value: f64, ticks: (u32, u32), set: SliderSet },
    /// Two labelled sliders side by side (an `<hbox>` of two `<vbox>`es).
    Pair([(&'static str, String, f64, SliderSet); 2]),
    Sub { label: String, items: Vec<MItem>, min_w: f32 },
    /// A label and a dropdown that opens its items under it.
    Drop { label: String, value: String, items: Vec<MItem> },
}

fn item(label: impl Into<String>, hint: &'static str, act: Act) -> MItem {
    MItem::Item { label: label.into(), hint, tip: "", enabled: true, act: Some(act) }
}

fn check(label: &str, tip: &'static str, value: bool, act: Act) -> MItem {
    MItem::Check { label: label.into(), tip, value, enabled: true, act: Some(act) }
}

impl MItem {
    fn enabled(mut self, e: bool) -> Self {
        match &mut self {
            MItem::Item { enabled, .. } | MItem::Check { enabled, .. } => *enabled = e,
            _ => {}
        }
        self
    }
    fn tip(mut self, t: &'static str) -> Self {
        if let MItem::Item { tip, .. } = &mut self {
            *tip = t;
        }
        self
    }
}

const ITEM_H: f32 = 24.0;
const SEP_H: f32 = 9.0;
const MENU_TEXT: f32 = 12.0;
const HEADER_TEXT: f32 = 16.0;

fn item_h(it: &MItem) -> f32 {
    match it {
        MItem::Sep => SEP_H,
        MItem::Header(_) => 26.0,
        MItem::Slider { .. } | MItem::Pair(_) => 46.0,
        MItem::Drop { .. } => 30.0,
        _ => ITEM_H,
    }
}

fn menu_size(ui: &Ui, items: &[MItem], min_w: f32) -> (f32, f32) {
    let m = |s: &str| ui.measure_sized(s, MENU_TEXT);
    let mut w = min_w;
    for it in items {
        let iw = match it {
            MItem::Item { label, hint, .. } => 12.0 + m(label) + if hint.is_empty() { 0.0 } else { 30.0 + m(hint) } + 12.0,
            MItem::Check { label, .. } | MItem::Opt { label, .. } => 30.0 + m(label) + 12.0,
            MItem::Sub { label, .. } => 12.0 + m(label) + 30.0,
            MItem::Header(l) => 20.0 + ui.measure_sized(l, HEADER_TEXT),
            MItem::Drop { label, .. } => 20.0 + m(label) + 90.0,
            _ => 0.0,
        };
        w = w.max(iw);
    }
    (w, items.iter().map(item_h).sum::<f32>() + 4.0)
}

/// One open menu panel, and its open submenu. A click on an item queues its
/// act and sets `close`.
#[allow(clippy::too_many_arguments)]
fn menu_panel(ed: &mut ChartEditor, ui: &mut Ui, audio: &Audio, id: &str, x: f32, y: f32, min_w: f32, items: &mut [MItem], acts: &mut Vec<Act>, close: &mut bool) {
    let th = ui.th;
    let (w, h) = menu_size(ui, items, min_w);
    let x = x.min(1280.0 - w - 2.0).max(0.0);
    let y = if y + h > 718.0 { (718.0 - h).max(MENU_BAR_HEIGHT) } else { y };
    let r = [x, y, w, h];
    ui.begin_area(id, r);
    ui.rect([x + 2.0, y + 2.0, w, h], [0.0, 0.0, 0.0, 0.25]);
    ui.rect(r, th.menu);
    ui.border(r, 1.0, th.border);
    let mut cy = y + 2.0;
    let mut open_sub: Option<(String, f32, f32, usize)> = None;
    // Hovering a plain item closes deeper submenus.
    let own = if id.matches('/').count() > 0 { Some(id.to_owned()) } else { None };
    for (i, it) in items.iter_mut().enumerate() {
        let ih = item_h(it);
        let ir = [x + 1.0, cy, w - 2.0, ih];
        match it {
            MItem::Sep => ui.rect([x + 6.0, cy + 4.0, w - 12.0, 1.0], th.rule),
            MItem::Header(l) => ui.text_sized(x + 10.0, cy + 3.0, HEADER_TEXT, l, th.text),
            MItem::Item { label, hint, tip, enabled, act } => {
                let hot = ui.hot(ir);
                if hot {
                    ui.st.submenu = own.clone();
                    if *enabled {
                        ui.rect(ir, th.select);
                    }
                }
                let c = if !*enabled { th.dim } else if hot { th.select_text } else { th.text };
                ui.text_sized(x + 12.0, cy + (ih - MENU_TEXT * 1.2) / 2.0, MENU_TEXT, label, c);
                if !hint.is_empty() {
                    let hw = ui.measure_sized(hint, MENU_TEXT);
                    ui.text_sized(x + w - hw - 12.0, cy + (ih - MENU_TEXT * 1.2) / 2.0, MENU_TEXT, hint, if hot && *enabled { th.select_text } else { th.dim });
                }
                ui.tooltip(ir, tip);
                if ui.click(ir) && *enabled {
                    if let Some(a) = act.take() {
                        acts.push(a);
                    }
                    *close = true;
                }
            }
            MItem::Check { label, tip, value, enabled, act } => {
                let hot = ui.hot(ir);
                if hot {
                    ui.st.submenu = own.clone();
                    if *enabled {
                        ui.rect(ir, th.select);
                    }
                }
                let mut v = *value;
                ui.checkbox_at([x + 8.0, cy, w - 16.0, ih], label, &mut v, *enabled);
                ui.tooltip(ir, tip);
                if v != *value || (ui.click(ir) && *enabled) {
                    if let Some(a) = act.take() {
                        acts.push(a);
                    }
                    *close = true;
                }
            }
            MItem::Opt { label, value, act } => {
                let hot = ui.hot(ir);
                if hot {
                    ui.st.submenu = own.clone();
                    ui.rect(ir, th.select);
                }
                if ui.option_at([x + 8.0, cy, w - 16.0, ih], label, *value, true) {
                    if let Some(a) = act.take() {
                        acts.push(a);
                    }
                    *close = true;
                }
            }
            MItem::Slider { id: sid, label, value, ticks, set } => {
                ui.text_sized(x + 10.0, cy + 3.0, MENU_TEXT, label, th.text);
                let mut v = *value;
                if ui.slider_at(sid, [x + 6.0, cy + 18.0, w - 12.0, 26.0], &mut v, 0.0, 100.0, 1.0, Some(*ticks)) {
                    set(ed, v, audio);
                }
                if ui.hot(ir) {
                    ui.st.submenu = own.clone();
                }
            }
            MItem::Pair(pair) => {
                let hw = (w - 12.0) / 2.0;
                for (k, (sid, label, value, set)) in pair.iter().enumerate() {
                    let px = x + 6.0 + hw * k as f32;
                    ui.text_sized(px + 4.0, cy + 3.0, MENU_TEXT, label, th.text);
                    let mut v = *value;
                    if ui.slider_at(sid, [px, cy + 18.0, hw, 26.0], &mut v, 0.0, 100.0, 1.0, Some((20, 10))) {
                        set(ed, v, audio);
                    }
                }
                if ui.hot(ir) {
                    ui.st.submenu = own.clone();
                }
            }
            MItem::Sub { label, .. } => {
                let cid = format!("{id}/{i}");
                if ui.hot(ir) || ui.click(ir) {
                    ui.st.submenu = Some(cid.clone());
                }
                let open = ui.st.submenu.as_deref().is_some_and(|s| s == cid || s.starts_with(&format!("{cid}/")));
                if open {
                    ui.rect(ir, th.select);
                }
                let c = if open { th.select_text } else { th.text };
                ui.text_sized(x + 12.0, cy + (ih - MENU_TEXT * 1.2) / 2.0, MENU_TEXT, label, c);
                // The arrow.
                let (ax, ay) = (x + w - 14.0, cy + ih / 2.0);
                for k in 0..4 {
                    let kf = k as f32;
                    ui.rect([ax + kf, ay - 3.5 + kf, 1.0, 7.0 - kf * 2.0], c);
                }
                if open {
                    open_sub = Some((cid, x + w - 4.0, cy - 2.0, i));
                }
            }
            MItem::Drop { label, value, .. } => {
                let cid = format!("{id}/{i}");
                ui.text_sized(x + 10.0, cy + (ih - MENU_TEXT * 1.2) / 2.0, MENU_TEXT, label, th.text);
                let lw = ui.measure_sized(label, MENU_TEXT);
                let dr = [x + 18.0 + lw, cy + 3.0, w - lw - 26.0, ih - 6.0];
                let open = ui.st.submenu.as_deref().is_some_and(|s| s == cid);
                let hot = ui.hot(dr);
                if hot || open {
                    ui.gradient(dr, th.hover_top, th.hover_bottom);
                } else {
                    ui.gradient(dr, th.button_top, th.button_bottom);
                }
                ui.border(dr, 1.0, th.border);
                ui.text_sized(dr[0] + 6.0, dr[1] + (dr[3] - BUTTON_SIZE * 1.2) / 2.0, BUTTON_SIZE, value, th.text);
                let (ax, ay) = (dr[0] + dr[2] - 12.0, dr[1] + dr[3] / 2.0 - 1.0);
                for k in 0..4 {
                    let kf = k as f32;
                    ui.rect([ax - 3.5 + kf, ay - 1.5 + kf, 7.0 - kf * 2.0, 1.0], th.text);
                }
                if ui.click(dr) {
                    ui.st.submenu = if open { own.clone() } else { Some(cid.clone()) };
                }
                if ui.st.submenu.as_deref() == Some(cid.as_str()) {
                    open_sub = Some((cid, dr[0], dr[1] + dr[3], i));
                }
            }
        }
        cy += ih;
    }
    ui.end_area();
    if let Some((cid, sx, sy, i)) = open_sub {
        match &mut items[i] {
            MItem::Sub { items: children, min_w, .. } => {
                let mw = *min_w;
                menu_panel(ed, ui, audio, &cid, sx, sy, mw, children, acts, close);
            }
            MItem::Drop { items: children, .. } => {
                let dw = w - 26.0;
                menu_panel(ed, ui, audio, &cid, sx, sy, dw.min(140.0), children, acts, close);
            }
            _ => {}
        }
    }
}

fn pct(label: &str, v: f64) -> String {
    format!("{label} - {}%", v as i32)
}

/// `menubarItemPlaybackSpeed`'s label: `Playback Speed - {pitch}x`.
fn speed_label(ed: &ChartEditor) -> String {
    let pitch = ed.playback_speed();
    let shown = (pitch * 100.0).floor() / 100.0;
    format!("Playback Speed - {shown}x")
}

fn set_volume(ed: &mut ChartEditor, i: usize, v: f64) {
    ed.vol[i] = v;
    ed.apply_volumes();
    ed.save_prefs();
}

/// `Note Stack Threshold`: "Exact", then `1/q` for each quant from the finest.
fn stack_threshold_items(ed: &ChartEditor) -> (String, Vec<MItem>) {
    let mut quants: Vec<i32> = SNAP_QUANTS.to_vec();
    quants.reverse();
    let mut labels = vec!["Exact".to_owned()];
    labels.extend(quants.iter().map(|q| format!("1/{q}")));
    let value_of = |i: usize| if i == 0 { 0.0 } else { BASE_QUANT as f64 / quants[i - 1] as f64 };
    let cur = (0..labels.len()).find(|i| (value_of(*i) - ed.s.stacked_note_threshold).abs() < 1e-9).unwrap_or(0);
    let items = labels
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let v = value_of(i);
            MItem::Opt { label: l.clone(), value: i == cur, act: Some(act(move |ed, _, _| ed.s.stacked_note_threshold = v)) }
        })
        .collect();
    (labels[cur].clone(), items)
}

fn menus(ed: &ChartEditor) -> Vec<(&'static str, f32, Vec<MItem>)> {
    let s = &ed.s;
    let has_sel = !s.note_selection.is_empty() || !s.event_selection.is_empty();
    let has_notes = !s.note_selection.is_empty();
    let can_paste = !ed.clipboard_fallback.is_empty();
    let recent: Vec<MItem> = ed
        .recent
        .iter()
        .map(|p| {
            let path = p.clone();
            let exists = p.is_file();
            item(p.display().to_string(), "", act(move |ed, _, _| open_recent(ed, &path))).enabled(exists)
        })
        .collect();
    let file = vec![
        item("New Chart", "Ctrl+N", act(|ed, _, _| ed.open_welcome(true))),
        MItem::Sep,
        item("Open Chart...", "Ctrl+O", act(|ed, _, _| ed.open_dialog_kind(DialogKind::UploadChart, true))),
        MItem::Sub { label: "Open Recent".into(), items: recent, min_w: 160.0 },
        MItem::Sep,
        item("Save Chart", "Ctrl+S", act(|ed, _, _| ed.save())),
        item("Save Chart As...", "Ctrl+Shift+S", act(|ed, _, _| ed.save_as())),
        MItem::Sep,
        item("Preferences", "", act(|_, _, _| {})).enabled(false),
        MItem::Sep,
        item("Exit", "Ctrl+Q", act(|ed, _, a| ed.request_quit(a))),
    ];
    let undo = s.undo_history.last().map(|c| format!("Undo {}", c.label())).unwrap_or_else(|| "Undo".into());
    let redo = s.redo_history.last().map(|c| format!("Redo {}", c.label())).unwrap_or_else(|| "Redo".into());
    let mirror_items = |within: bool| {
        vec![
            item("X Axis", "Ctrl+Shift+M", act(|ed, _, _| ed.mirror(true, false))),
            item("Y Axis", "Ctrl+Alt+M", act(|ed, _, _| ed.mirror(false, true))),
            item("XY Axis", "Ctrl+Shift+Alt+M", act(|ed, _, _| ed.mirror(true, true))),
            check("Flip Within Strumline", "Mirror note selections within their strumlines or across both.", within, act(|ed, _, _| ed.mirror_within_strumline = !ed.mirror_within_strumline)),
        ]
    };
    let (stack_value, stack_items) = stack_threshold_items(ed);
    let live = |l: LiveInput, label: &str| MItem::Opt {
        label: label.into(),
        value: ed.live_input == l,
        act: Some(act(move |ed, _, _| {
            ed.live_input = l;
            ed.save_prefs();
        })),
    };
    let edit = vec![
        item(undo, "Ctrl+Z", act(|ed, _, _| ed.s.undo())).enabled(!s.undo_history.is_empty()),
        item(redo, "Ctrl+Y", act(|ed, _, _| ed.s.redo())).enabled(!s.redo_history.is_empty()),
        MItem::Sep,
        item("Cut", "Ctrl+X", act(|ed, _, _| ed.cut())).enabled(has_sel),
        item("Copy", "Ctrl+C", act(|ed, _, _| ed.copy())).enabled(has_sel),
        item("Paste", "Ctrl+V", act(|ed, _, _| ed.paste(false))).enabled(can_paste),
        item("Paste (Unsnapped)", "Ctrl+Shift+V", act(|ed, _, _| ed.paste(true))).enabled(can_paste),
        item("Delete", "Delete", act(|ed, _, _| ed.delete_selection())).enabled(has_sel),
        item("Delete Stacked Notes", "Shift + Delete", act(|ed, _, _| ed.delete_stacked())),
        MItem::Sep,
        item("Flip Selected Notes", "Ctrl+F", act(|ed, _, _| ed.flip())).enabled(has_notes),
        MItem::Sub { label: "Mirror Notes".into(), items: mirror_items(ed.mirror_within_strumline), min_w: 160.0 },
        MItem::Sep,
        item("Select All Notes", "Ctrl+A", act(|ed, _, _| ed.s.perform(Command::select_all(true, false)))),
        item("Select All Events", "Ctrl+Alt+A", act(|ed, _, _| ed.s.perform(Command::select_all(false, true)))),
        item("Invert Selection", "Ctrl+I", act(|ed, _, _| ed.s.perform(Command::invert_selection()))),
        item("Deselect All", "Ctrl+D", act(|ed, _, _| ed.s.perform(Command::deselect_all()))).enabled(has_sel),
        item("Select Region", "Tab", act(|_, _, _| {})).enabled(false),
        item("Select Before Playhead", "Shift+Home", act(|ed, _, _| {
            let t = ed.playhead_ms();
            ed.s.perform(Command::select_between(t, true, true));
        })),
        item("Select After Playhead", "Shift+End", act(|ed, _, _| {
            let t = ed.playhead_ms();
            ed.s.perform(Command::select_between(t, false, true));
        })),
        MItem::Sep,
        MItem::Drop { label: "Note Stack Threshold".into(), value: stack_value, items: stack_items },
        MItem::Sep,
        MItem::Sub {
            label: "Note Snapping".into(),
            items: vec![
                item("Decrease Note Snap Precision", "Left Arrow", act(|ed, _, _| ed.s.change_snap(-1))),
                item("Increase Note Snap Precision", "Right Arrow", act(|ed, _, _| ed.s.change_snap(1))),
            ],
            min_w: 160.0,
        },
        MItem::Sub { label: "Live Input Mode".into(), items: vec![live(LiveInput::None, "None"), live(LiveInput::NumberKeys, "Number Keys"), live(LiveInput::Wasd, "WASD + Arrows")], min_w: 160.0 },
    ];
    let theme = |dark: bool, label: &str| MItem::Opt {
        label: label.into(),
        value: ed.theme_dark == dark,
        act: Some(act(move |ed, _, _| {
            ed.theme_dark = dark;
            ed.save_prefs();
        })),
    };
    let diff_tip = "Manage Difficulties with the Difficulty Toolbox";
    let view = vec![
        MItem::Check { label: "Downscroll".into(), tip: "", value: ed.downscroll, enabled: false, act: None },
        MItem::Sub { label: "Theme".into(), items: vec![theme(false, "Light"), theme(true, "Dark")], min_w: 160.0 },
        MItem::Sep,
        check("Note Kind Indicator", "Show an indicator if a note is of a non-default kind.", ed.indicators, act(|ed, _, _| {
            ed.indicators = !ed.indicators;
            ed.save_prefs();
        })),
        check("Subtitles", "Show subtitles.", ed.show_subtitles, act(|ed, _, _| {
            ed.show_subtitles = !ed.show_subtitles;
            ed.save_prefs();
        })),
        check("Waveforms", "", ed.show_waveforms, act(|ed, _, _| ed.show_waveforms = !ed.show_waveforms)),
        MItem::Sep,
        item("Increase Difficulty", "Ctrl+Left", act(|ed, _, a| ed.increment_difficulty(1, a))).tip(diff_tip),
        item("Decrease Difficulty", "Ctrl+Right", act(|ed, _, a| ed.increment_difficulty(-1, a))).tip(diff_tip),
    ];
    let audio_menu = vec![
        item("Play/Pause", "Space", act(|ed, _, a| ed.toggle_playback(a))),
        MItem::Sep,
        item("Load Instrumental", "", act(|ed, _, _| ed.open_dialog_kind(DialogKind::UploadInst, true))),
        item("Load Vocals", "", act(|ed, _, _| ed.open_upload_vocals(true))),
        MItem::Sep,
        MItem::Slider { id: "menu:volMetronome", label: pct("Metronome", ed.vol[0]), value: ed.vol[0], ticks: (10, 5), set: |ed, v, _| set_volume(ed, 0, v) },
        MItem::Sep,
        MItem::Header("HITSOUNDS".into()),
        MItem::Pair([
            ("menu:volHitPlayer", pct("Player", ed.vol[1]), ed.vol[1], |ed, v, _| set_volume(ed, 1, v)),
            ("menu:volHitOpponent", pct("Enemy", ed.vol[2]), ed.vol[2], |ed, v, _| set_volume(ed, 2, v)),
        ]),
        MItem::Sep,
        MItem::Header("SONG".into()),
        MItem::Slider { id: "menu:volInst", label: pct("Instrumental", ed.vol[3]), value: ed.vol[3], ticks: (10, 5), set: |ed, v, _| set_volume(ed, 3, v) },
        MItem::Pair([
            ("menu:volVocalsPlayer", pct("Player", ed.vol[4]), ed.vol[4], |ed, v, _| set_volume(ed, 4, v)),
            ("menu:volVocalsOpponent", pct("Enemy", ed.vol[5]), ed.vol[5], |ed, v, _| set_volume(ed, 5, v)),
        ]),
        MItem::Sep,
        MItem::Slider {
            id: "menu:speed",
            label: speed_label(ed),
            value: ed.speed_slider,
            ticks: (10, 5),
            set: |ed, v, a| {
                ed.speed_slider = v;
                if ed.playing {
                    a.set_pitch(ed.playback_speed() as f32);
                }
                ed.save_prefs();
            },
        },
        MItem::Sep,
        check("Play Theme Music", "", ed.theme_music, act(|ed, _, _| {
            ed.theme_music = !ed.theme_music;
            ed.save_prefs();
            ed.fade_in_welcome_music(super::WELCOME_MUSIC_FADE_IN_DELAY, super::WELCOME_MUSIC_FADE_IN_DURATION);
        })),
    ];
    let test = vec![
        item("Playtest Chart", "Enter", act(|ed, _, a| ed.build_playtest(false, a))),
        item("Playtest Chart (Minimal Mode)", "Shift-Enter", act(|ed, _, a| ed.build_playtest(true, a))),
    ];
    let win = |t: Toolbox, label: &str| {
        let open = match t {
            Toolbox::Difficulty => ed.win.difficulty.open,
            Toolbox::Metadata => ed.win.metadata.open,
            Toolbox::Offsets => ed.win.offsets.open,
            Toolbox::NoteData => ed.win.note_data.open,
            Toolbox::EventData => ed.win.event_data.open,
            Toolbox::Freeplay => ed.win.freeplay.open,
            Toolbox::Playtest => ed.win.playtest.open,
            Toolbox::PlayerPreview => ed.win.player_preview.open,
            Toolbox::OpponentPreview => ed.win.opponent_preview.open,
        };
        check(label, "", open, act(move |ed, _, _| set_toolbox(ed, t, !open)))
    };
    let window = vec![
        win(Toolbox::Difficulty, "Difficulty"),
        win(Toolbox::Metadata, "Metadata"),
        win(Toolbox::Offsets, "Offsets"),
        win(Toolbox::NoteData, "Notes"),
        win(Toolbox::EventData, "Events"),
        win(Toolbox::Freeplay, "Freeplay Properties"),
        win(Toolbox::Playtest, "Playtest Properties"),
        win(Toolbox::PlayerPreview, "Player Preview"),
        win(Toolbox::OpponentPreview, "Opponent Preview"),
    ];
    let help = vec![
        item("Welcome Dialog", "", act(|ed, _, _| ed.open_welcome(true))),
        item("User Guide", "F1", act(|ed, _, _| ed.open_dialog_kind(DialogKind::UserGuide(0), true))),
        item("Go to Backups Folder", "", act(|_, _, _| super::open_folder(&super::backups_dir()))),
        item("About...", "", act(|ed, _, _| ed.open_dialog_kind(DialogKind::About, true))),
    ];
    vec![("File", 160.0, file), ("Edit", 208.0, edit), ("View", 160.0, view), ("Audio", 160.0, audio_menu), ("Test", 160.0, test), ("Window", 160.0, window), ("Help", 160.0, help)]
}

/// File > Open Recent > (a path).
fn open_recent(ed: &mut ChartEditor, path: &Path) {
    let shown = path.display().to_string();
    match ed.load_fnfc_path(path) {
        Some(w) if w.is_empty() => ed.notify(NoticeLevel::Success, "Loaded Chart", &format!("Loaded chart ({shown})")),
        Some(w) => ed.notify(NoticeLevel::Warning, "Loaded Chart", &format!("Loaded chart with issues ({shown})\n{}", w.join("\n"))),
        None => ed.notify(NoticeLevel::Error, "Failure", &format!("Failed to load chart ({shown})")),
    }
}

/// `menubar.xml`.
fn menubar(ed: &mut ChartEditor, ui: &mut Ui, audio: &Audio, acts: &mut Vec<Act>) {
    let th = ui.th;
    let bar = [0.0, 0.0, 1280.0, MENU_BAR_HEIGHT];
    let mut menus = menus(ed);
    ui.begin_area("menubar", bar);
    ui.gradient(bar, th.menubar_top, th.menubar_bottom);
    ui.rect([0.0, MENU_BAR_HEIGHT - 1.0, 1280.0, 1.0], th.border);
    // `paddingLeft="256"`, dropped when the debug display is off.
    let mut x = if ed.debug_display { 256.0 } else { 4.0 };
    let open = ui.st.popup.as_deref().and_then(|p| p.strip_prefix("popup:menu:")).map(str::to_owned);
    let mut headers = vec![];
    for (title, _, _) in &menus {
        let w = ui.measure_sized(title, HEADER_TEXT) + 20.0;
        let r = [x, 2.0, w, MENU_BAR_HEIGHT - 4.0];
        let is_open = open.as_deref() == Some(*title);
        let hot = ui.hot(r);
        if is_open {
            ui.rect(r, th.select);
        } else if hot {
            ui.gradient(r, th.hover_top, th.hover_bottom);
        }
        let c = if is_open { th.select_text } else { th.text };
        ui.text_sized(x + 10.0, r[1] + (r[3] - HEADER_TEXT * 1.2) / 2.0, HEADER_TEXT, title, c);
        if ui.click(r) {
            ui.st.popup = if is_open { None } else { Some(format!("popup:menu:{title}")) };
            ui.st.submenu = None;
        } else if hot && open.is_some() && !is_open {
            // Moving across the bar with a menu open switches menus.
            ui.st.popup = Some(format!("popup:menu:{title}"));
            ui.st.submenu = None;
        }
        headers.push((title.to_owned(), r));
        x += w;
    }
    let proto = "PROTOTYPE Functionality is subject to change.";
    let pw = ui.measure_sized(proto, 14.0);
    ui.text_sized(1280.0 - pw - 10.0, (MENU_BAR_HEIGHT - 14.0 * 1.2) / 2.0, 14.0, proto, th.text);
    ui.end_area();

    let Some(title) = ui.st.popup.as_deref().and_then(|p| p.strip_prefix("popup:menu:")).map(str::to_owned) else { return };
    let Some(hr) = headers.iter().find(|h| h.0 == title).map(|h| h.1) else { return };
    let Some((_, min_w, items)) = menus.iter_mut().find(|m| m.0 == title) else { return };
    ui.keep_popup = true;
    let mut close = false;
    let id = format!("popup:menu:{title}");
    let mw = *min_w;
    menu_panel(ed, ui, audio, &id, hr[0], MENU_BAR_HEIGHT, mw, items, acts, &mut close);
    if close {
        ui.st.popup = None;
        ui.st.submenu = None;
    }
}

// ----------------------------------------------------------------------
// Playbar (`playbar.xml`, `handlePlaybar`)
// ----------------------------------------------------------------------

/// "MM:SS.cc" (`playbarSongPos`).
fn fmt_pos(ms: f64) -> String {
    let a = ms.abs();
    let secs = ((a / 1000.0) % 60.0).floor() as i64;
    let mins = (a / 1000.0 / 60.0).floor() as i64;
    let millis = format!("{:03}", (a % 1000.0).floor() as i64);
    let sign = if ms < 0.0 { "-" } else { "" };
    format!("{sign}{mins:02}:{secs:02}.{}", &millis[..2])
}

/// The playbar status labels hover (`.playbarStatus:hover`).
fn status_label(ui: &mut Ui, x: f32, cy: f32, text: &str, tip: &str) -> [f32; 4] {
    let th = ui.th;
    let w = ui.measure_sized(text, 18.0);
    let r = [x - 2.0, cy - 13.0, w + 4.0, 26.0];
    if ui.hot(r) {
        ui.rect(r, rgb(0xCCCCCC, 1.0));
    }
    ui.text_sized(x, cy - 18.0 * 0.6, 18.0, text, th.text);
    ui.tooltip(r, tip);
    r
}

fn vrule(ui: &mut Ui, x: f32, cy: f32) {
    let th = ui.th;
    ui.rect([x, cy - 13.0, 1.0, 26.0], th.rule);
}

fn playbar(ed: &mut ChartEditor, ui: &mut Ui, audio: &Audio) {
    let th = ui.th;
    let bar = [0.0, 720.0 - PLAYBAR_HEIGHT, 1280.0, PLAYBAR_HEIGHT];
    ui.begin_area("playbar", bar);
    ui.rect(bar, th.solid);
    ui.rect([0.0, bar[1], 1280.0, 1.0], th.border);
    let cy = bar[1] + bar[3] / 2.0;
    let pos = ed.playhead_ms();
    let len = ed.s.song_length_ms();
    // Left: position, beat, step.
    let mut x = 8.0;
    let p = fmt_pos(pos);
    ui.text_sized(x, cy - 24.0 * 0.6, 24.0, &p, th.text);
    x += ui.measure_sized(&p, 24.0) + 5.0;
    vrule(ui, x, cy);
    x += 6.0;
    let beat = format!("Beat: {:.2}", ed.s.conductor.current_beat_time);
    let r = status_label(ui, x, cy, &beat, "The current position in the song in beats and fractions of a measure.");
    x += r[2] + 5.0;
    vrule(ui, x, cy);
    x += 6.0;
    let step = format!("Step: {}", ed.s.conductor.current_step);
    status_label(ui, x, cy, &step, "The current position in the song in steps.");

    // Centre: the transport buttons.
    let buttons: [(&str, &str, &'static str); 5] = [
        ("|<", "Skip to Start", "playbarStart"),
        ("<<", "Skip Back", "playbarBack"),
        (">", "Play/Pause", "playbarPlay"),
        (">>", "Skip Forward", "playbarForward"),
        (">|", "Skip to End", "playbarEnd"),
    ];
    let total = 56.0 * 5.0 + 5.0 * 4.0;
    let mut bx = 640.0 - total / 2.0;
    for (label, tip, id) in buttons {
        let r = [bx, bar[1] + 8.0, 56.0, bar[3] - 16.0];
        ui.tooltip(r, tip);
        if ui.button_at_sized(r, label, true, 16.0) {
            ed.playbar_pressed = Some(id);
        }
        bx += 61.0;
    }

    // Right, laid out from the right edge.
    let remaining = format!("-{}", fmt_pos((len - pos).max(0.0)));
    let mut rx = 1280.0 - 8.0 - ui.measure_sized(&remaining, 24.0);
    ui.text_sized(rx, cy - 24.0 * 0.6, 24.0, &remaining, th.text);
    rx -= 6.0;
    vrule(ui, rx, cy);
    let snap = format!("1/{}", ed.s.snap_quant());
    rx -= 6.0 + ui.measure_sized(&snap, 18.0);
    let snap_r = status_label(ui, rx, cy, &snap, "Note Snap Level\nLeft Click to Increase\nRight Click to Decrease\nShift+Click to set to default snapping (1/16)");
    rx -= 6.0;
    vrule(ui, rx, cy);
    let meta = ed.s.metadata_or_default();
    let tc = meta.time_changes.get(ed.current_time_change_index()).cloned();
    let (bpm, num, den) = tc.map(|t| (t.bpm, t.time_signature_num, t.time_signature_den)).unwrap_or((100.0, 4, 4));
    let mut bpm_text = format!("BPM: {bpm}");
    if num != 4 || den != 4 {
        bpm_text += &format!(" ({num}/{den})");
    }
    rx -= 6.0 + ui.measure_sized(&bpm_text, 18.0);
    let bpm_r = status_label(ui, rx, cy, &bpm_text, "Left Click to Increase BPM\nRight Click to Decrease BPM\nCtrl+Click to open Metadata Window");
    rx -= 6.0;
    vrule(ui, rx, cy);
    let mut diff = title_case(&ed.s.selected_difficulty);
    if ed.s.selected_variation != "default" {
        diff += &format!(" ({})", title_case(&ed.s.selected_variation));
    }
    if diff.chars().count() > 20 {
        diff = format!("{}...", diff.chars().take(19).collect::<String>());
    }
    rx -= 6.0 + ui.measure_sized(&diff, 18.0);
    let diff_r = status_label(
        ui,
        rx,
        cy,
        &diff,
        "Left Click/Ctrl+Left Arrow to Decrease Difficulty\nRight Click/Ctrl+Right Arrow to Increase Difficulty\nCtrl+Click to open Difficulty Window",
    );
    let (ctrl, shift) = (ui.input.mods.ctrl, ui.input.mods.shift);
    // Difficulty.
    if ui.click_button(diff_r, 0) {
        if ctrl {
            set_toolbox(ed, Toolbox::Difficulty, true);
        } else {
            ed.increment_difficulty(-1, audio);
        }
    }
    if ui.click_button(diff_r, 1) {
        ed.increment_difficulty(1, audio);
    }
    // BPM.
    let bump_bpm = |ed: &mut ChartEditor, d: f64| {
        let i = ed.current_time_change_index();
        let m = ed.s.metadata_mut();
        if let Some(tc) = m.time_changes.get_mut(i) {
            tc.bpm = (tc.bpm + d).max(1.0);
        }
        ed.s.remap();
        ed.s.dirty = true;
        ed.s.display_version += 1;
    };
    if ui.click_button(bpm_r, 0) {
        if ctrl {
            set_toolbox(ed, Toolbox::Metadata, true);
        } else {
            bump_bpm(ed, 1.0);
        }
    }
    if ui.click_button(bpm_r, 1) {
        bump_bpm(ed, -1.0);
    }
    // Snap.
    if ui.click_button(snap_r, 0) {
        if shift {
            ed.s.snap_index = BASE_QUANT_INDEX;
        } else {
            ed.s.change_snap(1);
        }
    }
    if ui.click_button(snap_r, 1) {
        ed.s.change_snap(-1);
    }
    ui.end_area();
}

/// `playbarHead`: a slider over the song (`playbar-head.xml`).
fn playbar_head(ed: &mut ChartEditor, ui: &mut Ui, audio: &Audio) {
    let track = [4.0, PLAYBAR_HEAD_Y, 1272.0, 10.0];
    let len = ed.song_px().max(1.0);
    let t = (ed.scroll_ease / len).clamp(0.0, 1.0) as f32;
    let kx = track[0] + 8.0 + (track[2] - 16.0) * t;
    let knob = [kx - 8.0, track[1] + track[3] / 2.0 - 8.0, 16.0, 16.0];
    let hit = [track[0], knob[1], track[2], knob[3]];
    ui.begin_area("playbarHead", hit);
    // Track, filled part, knob.
    ui.gradient(track, rgb(0x442277, 1.0), rgb(0x220055, 1.0));
    ui.gradient([track[0], track[1], kx - track[0], track[3]], rgb(0x8844DD, 1.0), rgb(0x6622BB, 1.0));
    let cy = knob[1] + 8.0;
    for i in 0..16 {
        let f = i as f32 / 15.0;
        let c = [0x88 as f32 / 255.0 + (0x66 - 0x88) as f32 / 255.0 * f, 0x44 as f32 / 255.0 + (0x22 - 0x44) as f32 / 255.0 * f, 0xDD as f32 / 255.0 + (0xBB - 0xDD) as f32 / 255.0 * f, 1.0];
        let y = -8.0 + i as f32 + 0.5;
        let hw = (64.0 - y * y).max(0.0).sqrt();
        ui.rect([kx - hw, cy - 8.0 + i as f32, hw * 2.0, 1.0], c);
    }
    if ui.click(hit) {
        // `playbarHeadDragging`: pause while dragging.
        ed.playbar_head_dragging = true;
        ed.was_playing = ed.playing;
        if ed.playing {
            ed.stop_playback(audio);
        }
    }
    if ed.playbar_head_dragging {
        if ui.input.down[0] {
            let f = ((ui.input.mouse.0 - track[0] - 8.0) / (track[2] - 16.0)).clamp(0.0, 1.0) as f64;
            ed.scroll_ease = f * len;
        } else {
            ed.playbar_head_dragging = false;
            let target = ed.scroll_ease;
            ed.jump_to(target);
            if ed.was_playing {
                ed.start_playback(audio);
            }
        }
    }
    ui.end_area();
}

// ----------------------------------------------------------------------
// Context menus (`ChartEditorContextMenuHandler`, `contextmenus/*.xml`)
// ----------------------------------------------------------------------

/// A row of a context menu.
enum CRow {
    Label(String),
    /// A unit dropdown (`ed.units[key]`) and a stepper.
    Unit { key: &'static str, labels: [&'static str; 2], value: f64, step: f64 },
    Item { label: &'static str, hint: &'static str, enabled: bool },
    Sub(&'static str),
    Sep,
}

fn crow_h(r: &CRow) -> f32 {
    match r {
        CRow::Label(_) => 30.0,
        CRow::Unit { .. } => 28.0,
        CRow::Sep => SEP_H,
        _ => ITEM_H,
    }
}

/// A step time to the nearest snap (`Math.round(stepTime / noteSnapRatio) * noteSnapRatio`).
fn snapped_steps(ed: &ChartEditor, steps: f64) -> f64 {
    let r = ed.s.snap_ratio();
    (steps / r).round() * r
}

fn context_menu(ed: &mut ChartEditor, ui: &mut Ui, acts: &mut Vec<Act>) {
    let Some((target, mx, my)) = ed.context.clone() else { return };
    let unit = |ed: &ChartEditor, k: &str| ed.units.get(k).copied().unwrap_or(0);
    let (width, rows): (f32, Vec<CRow>) = match &target {
        ContextTarget::Note(n) => {
            let pos = if unit(ed, "ctx_pos") == 1 { snapped_steps(ed, ed.s.note_step_time(n)) } else { n.time };
            (
                220.0,
                vec![
                    CRow::Label(format!("Note Kind: {}", n.kind.clone().filter(|k| !k.is_empty()).unwrap_or_else(|| "Default".into()))),
                    CRow::Unit { key: "ctx_pos", labels: ["Time (MS)", "Time (Steps)"], value: pos, step: 1.0 },
                    CRow::Item { label: "Edit Note", hint: "", enabled: true },
                    CRow::Item { label: "Flip Note", hint: "Ctrl+F", enabled: true },
                    CRow::Item { label: "Mirror Note X Axis", hint: "Ctrl+Shift+M", enabled: true },
                    CRow::Item { label: "Add Hold", hint: "", enabled: true },
                    CRow::Item { label: "Delete Note", hint: "Delete", enabled: true },
                ],
            )
        }
        ContextTarget::HoldNote(n) => {
            let pos = if unit(ed, "ctx_pos") == 1 { snapped_steps(ed, ed.s.note_step_time(n)) } else { n.time };
            let len = if unit(ed, "ctx_len") == 1 { snapped_steps(ed, ed.s.note_step_length(n)) } else { n.length };
            (
                240.0,
                vec![
                    CRow::Label(format!("Hold Note Kind: {}", n.kind.clone().filter(|k| !k.is_empty()).unwrap_or_else(|| "Default".into()))),
                    CRow::Unit { key: "ctx_pos", labels: ["Time (MS)", "Time (Steps)"], value: pos, step: 1.0 },
                    CRow::Unit { key: "ctx_len", labels: ["Length (MS)", "Length (Steps)"], value: len, step: 1.0 },
                    CRow::Item { label: "Edit Note", hint: "", enabled: true },
                    CRow::Item { label: "Flip Note", hint: "Ctrl+F", enabled: true },
                    CRow::Item { label: "Remove Hold", hint: "Right Click", enabled: true },
                    CRow::Item { label: "Delete Note", hint: "Delete", enabled: true },
                ],
            )
        }
        ContextTarget::Event(e) => {
            let pos = if unit(ed, "ctx_pos") == 1 { snapped_steps(ed, ed.s.conductor.time_in_steps(e.time)) } else { e.time };
            (
                220.0,
                vec![
                    CRow::Label(format!("Event Kind: {}", e.event_kind)),
                    CRow::Unit { key: "ctx_pos", labels: ["Time (MS)", "Time (Steps)"], value: pos, step: 1.0 },
                    CRow::Item { label: "Edit Event", hint: "", enabled: true },
                    CRow::Item { label: "Delete Event", hint: "Delete", enabled: true },
                ],
            )
        }
        ContextTarget::Selection => {
            let off = ed.form_num.get("ctx_off").copied().unwrap_or(0.0);
            (
                240.0,
                vec![
                    CRow::Unit { key: "ctx_off", labels: ["Offset (MS)", "Offset (Steps)"], value: off, step: 1.0 },
                    CRow::Item { label: "Offset Selection", hint: "", enabled: true },
                    CRow::Sep,
                    CRow::Item { label: "Edit Notes", hint: "", enabled: true },
                    CRow::Item { label: "Cut Selection", hint: "Ctrl+X", enabled: true },
                    CRow::Item { label: "Copy Selection", hint: "Ctrl+C", enabled: true },
                    CRow::Item { label: "Delete Selection", hint: "Delete", enabled: true },
                    CRow::Sep,
                    CRow::Item { label: "Flip Selected Notes", hint: "Ctrl+F", enabled: true },
                    CRow::Sub("Mirror Notes"),
                    CRow::Sep,
                    CRow::Item { label: "Select All", hint: "Ctrl+A", enabled: true },
                    CRow::Item { label: "Select Inverse", hint: "Ctrl+I", enabled: true },
                    CRow::Item { label: "Select None", hint: "Ctrl+D", enabled: true },
                ],
            )
        }
    };
    let th = ui.th;
    let w = rows
        .iter()
        .map(|r| match r {
            CRow::Item { label, hint, .. } => 12.0 + ui.measure_sized(label, MENU_TEXT) + if hint.is_empty() { 0.0 } else { 30.0 + ui.measure_sized(hint, MENU_TEXT) } + 12.0,
            CRow::Label(l) => 24.0 + ui.measure_sized(l, MENU_TEXT),
            _ => 0.0,
        })
        .fold(width, f32::max);
    let h: f32 = rows.iter().map(crow_h).sum::<f32>() + 4.0;
    let x = mx.min(1280.0 - w - 2.0).max(0.0);
    let y = if my + h > 718.0 { (my - h).max(MENU_BAR_HEIGHT) } else { my };
    let r = [x, y, w, h];
    // A click off the menu closes it (not while one of its dropdowns is open).
    let sub_open = ui.st.submenu.as_deref().is_some_and(|s| s.starts_with("popup:ctx/"));
    // The mirror submenu sits to the right of the menu.
    let over_sub = sub_open && inside([x + w - 4.0, y, 220.0, h.max(140.0)], ui.input.mouse);
    if (ui.input.pressed[0] || ui.input.pressed[1]) && !inside(r, ui.input.mouse) && !over_sub && !ui.st.popup.as_deref().is_some_and(|p| p.starts_with("popup:ctx")) {
        ed.context = None;
        ui.st.submenu = None;
        return;
    }
    ui.begin_area("popup:ctx", r);
    ui.rect([x + 2.0, y + 2.0, w, h], [0.0, 0.0, 0.0, 0.25]);
    ui.rect(r, th.menu);
    ui.border(r, 1.0, th.border);
    let mut cy = y + 2.0;
    let mut clicked: Option<&'static str> = None;
    let mut mirror_at: Option<f32> = None;
    for row in &rows {
        let ih = crow_h(row);
        let ir = [x + 1.0, cy, w - 2.0, ih];
        match row {
            CRow::Label(l) => ui.text_sized(x + 12.0, cy + 8.0, MENU_TEXT, l, th.text),
            CRow::Sep => ui.rect([x + 6.0, cy + 4.0, w - 12.0, 1.0], th.rule),
            CRow::Unit { key, labels, value, step } => {
                let half = (w - 12.0) / 2.0;
                let dr = [x + 4.0, cy + 2.0, half, ih - 4.0];
                let sr = [x + 8.0 + half, cy + 2.0, half, ih - 4.0];
                let u = unit(ed, key);
                let items: Vec<String> = labels.iter().map(|s| s.to_string()).collect();
                if let Some(i) = ui.dropdown_at(&format!("ctx:{key}"), dr, &items, Some(u), half) {
                    // `contextmenuUnit.onChange`: the selection offset converts.
                    if *key == "ctx_off" && i != u {
                        let c = &ed.s.conductor;
                        let v = if i == 1 { c.time_in_steps(*value) } else { c.step_time_in_ms(*value) };
                        ed.form_num.insert("ctx_off", v);
                    }
                    ed.units.insert(key, i);
                }
                let mut v = *value;
                if ui.stepper_at(&format!("ctx:{key}:v"), sr, &mut v, -1e9, 1e9, *step, 3) {
                    context_value(ed, &target, key, u, v);
                }
            }
            CRow::Item { label, hint, enabled } => {
                let hot = ui.hot(ir);
                if hot {
                    ui.st.submenu = None;
                    if *enabled {
                        ui.rect(ir, th.select);
                    }
                }
                let c = if !*enabled { th.dim } else if hot { th.select_text } else { th.text };
                ui.text_sized(x + 12.0, cy + (ih - MENU_TEXT * 1.2) / 2.0, MENU_TEXT, label, c);
                if !hint.is_empty() {
                    let hw = ui.measure_sized(hint, MENU_TEXT);
                    ui.text_sized(x + w - hw - 12.0, cy + (ih - MENU_TEXT * 1.2) / 2.0, MENU_TEXT, hint, if hot { th.select_text } else { th.dim });
                }
                if ui.click(ir) && *enabled {
                    clicked = Some(label);
                }
            }
            CRow::Sub(label) => {
                let cid = "popup:ctx/mirror".to_owned();
                if ui.hot(ir) || ui.click(ir) {
                    ui.st.submenu = Some(cid.clone());
                }
                let open = ui.st.submenu.as_deref() == Some(cid.as_str());
                if open {
                    ui.rect(ir, th.select);
                    mirror_at = Some(cy);
                }
                let c = if open { th.select_text } else { th.text };
                ui.text_sized(x + 12.0, cy + (ih - MENU_TEXT * 1.2) / 2.0, MENU_TEXT, label, c);
                let (ax, ay) = (x + w - 14.0, cy + ih / 2.0);
                for k in 0..4 {
                    let kf = k as f32;
                    ui.rect([ax + kf, ay - 3.5 + kf, 1.0, 7.0 - kf * 2.0], c);
                }
            }
        }
        cy += ih;
    }
    ui.end_area();
    if let Some(sy) = mirror_at {
        let mut items = vec![
            item("X Axis", "Ctrl+Shift+M", act(|ed, _, _| ed.mirror(true, false))),
            item("Y Axis", "Ctrl+Alt+M", act(|ed, _, _| ed.mirror(false, true))),
            item("XY Axis", "Ctrl+Shift+Alt+M", act(|ed, _, _| ed.mirror(true, true))),
            check("Flip Within Strumline", "", ed.mirror_within_strumline, act(|ed, _, _| ed.mirror_within_strumline = !ed.mirror_within_strumline)),
        ];
        let mut close = false;
        ctx_sub_panel(ui, x + w - 4.0, sy - 2.0, &mut items, acts, &mut close);
        if close {
            ed.context = None;
            ui.st.submenu = None;
        }
    }
    if let Some(label) = clicked {
        ed.context = None;
        ui.st.submenu = None;
        context_action(ed, &target, label, acts);
    }
}

/// The context menus' Mirror Notes submenu (items and checkboxes only).
fn ctx_sub_panel(ui: &mut Ui, x: f32, y: f32, items: &mut [MItem], acts: &mut Vec<Act>, close: &mut bool) {
    let th = ui.th;
    let (w, h) = menu_size(ui, items, 160.0);
    let x = x.min(1280.0 - w - 2.0).max(0.0);
    let y = if y + h > 718.0 { (718.0 - h).max(MENU_BAR_HEIGHT) } else { y };
    let r = [x, y, w, h];
    ui.begin_area("popup:ctx/mirror", r);
    ui.rect([x + 2.0, y + 2.0, w, h], [0.0, 0.0, 0.0, 0.25]);
    ui.rect(r, th.menu);
    ui.border(r, 1.0, th.border);
    let mut cy = y + 2.0;
    for it in items.iter_mut() {
        let ir = [x + 1.0, cy, w - 2.0, ITEM_H];
        let hot = ui.hot(ir);
        if hot {
            ui.rect(ir, th.select);
        }
        match it {
            MItem::Item { label, hint, act, .. } => {
                let c = if hot { th.select_text } else { th.text };
                ui.text_sized(x + 12.0, cy + (ITEM_H - MENU_TEXT * 1.2) / 2.0, MENU_TEXT, label, c);
                let hw = ui.measure_sized(hint, MENU_TEXT);
                ui.text_sized(x + w - hw - 12.0, cy + (ITEM_H - MENU_TEXT * 1.2) / 2.0, MENU_TEXT, hint, if hot { th.select_text } else { th.dim });
                if ui.click(ir) {
                    if let Some(a) = act.take() {
                        acts.push(a);
                    }
                    *close = true;
                }
            }
            MItem::Check { label, value, act, .. } => {
                let mut v = *value;
                ui.checkbox_at([x + 8.0, cy, w - 16.0, ITEM_H], label, &mut v, true);
                if v != *value || ui.click(ir) {
                    if let Some(a) = act.take() {
                        acts.push(a);
                    }
                }
            }
            _ => {}
        }
        cy += ITEM_H;
    }
    ui.end_area();
}

/// A context menu stepper changed (`contextmenuPosition.onChange` and friends).
fn context_value(ed: &mut ChartEditor, target: &ContextTarget, key: &str, unit: usize, v: f64) {
    let to_ms = |ed: &ChartEditor, v: f64| if unit == 1 { ed.s.conductor.step_time_in_ms(snapped_steps(ed, v)) } else { v };
    match (target, key) {
        (ContextTarget::Note(n) | ContextTarget::HoldNote(n), "ctx_pos") => {
            let new = to_ms(ed, v);
            if new != n.time {
                // `MoveNotesCommand(selection, newTime, 0, setPos)`.
                let notes = ed.s.note_selection.clone();
                let notes = if notes.is_empty() { vec![n.clone()] } else { notes };
                ed.s.perform(Command::move_items(notes, vec![], new - n.time, 0));
                let mut moved = n.clone();
                moved.time = new;
                ed.context = ed.context.take().map(|(t, x, y)| {
                    let t = match t {
                        ContextTarget::HoldNote(_) => ContextTarget::HoldNote(moved.clone()),
                        _ => ContextTarget::Note(moved.clone()),
                    };
                    (t, x, y)
                });
            }
        }
        (ContextTarget::HoldNote(n), "ctx_len") => {
            let new = if unit == 1 {
                let st = ed.s.note_step_time(n);
                ed.s.conductor.step_time_in_ms(st + snapped_steps(ed, v)) - n.time
            } else {
                v
            }
            .max(0.0);
            if new != n.length {
                ed.s.perform(Command::ExtendNoteLength { note: n.clone(), new_length: new });
                let mut ext = n.clone();
                ext.length = new;
                ed.context = ed.context.take().map(|(_, x, y)| (if new > 0.0 { ContextTarget::HoldNote(ext) } else { ContextTarget::Note(ext) }, x, y));
            }
        }
        (ContextTarget::Event(e), "ctx_pos") => {
            let new = to_ms(ed, v);
            if new != e.time {
                let events = ed.s.event_selection.clone();
                let events = if events.is_empty() { vec![e.clone()] } else { events };
                ed.s.perform(Command::move_items(vec![], events, new - e.time, 0));
                let mut moved = e.clone();
                moved.time = new;
                ed.context = ed.context.take().map(|(_, x, y)| (ContextTarget::Event(moved), x, y));
            }
        }
        (ContextTarget::Selection, "ctx_off") => {
            ed.form_num.insert("ctx_off", v);
        }
        _ => {}
    }
}

/// A context menu item was clicked.
fn context_action(ed: &mut ChartEditor, target: &ContextTarget, label: &str, acts: &mut Vec<Act>) {
    match (target, label) {
        (ContextTarget::Note(_) | ContextTarget::HoldNote(_), "Edit Note") | (ContextTarget::Selection, "Edit Notes") => set_toolbox(ed, Toolbox::NoteData, true),
        (ContextTarget::Note(n) | ContextTarget::HoldNote(n), "Flip Note") => ed.s.perform(Command::flip(vec![n.clone()])),
        (ContextTarget::Note(n), "Mirror Note X Axis") => ed.s.perform(Command::mirror(vec![n.clone()], true, false, true, true)),
        (ContextTarget::Note(n), "Add Hold") => {
            // `ExtendNoteLengthCommand(data, 4, STEPS)`.
            let st = ed.s.note_step_time(n);
            let len = ed.s.conductor.step_time_in_ms(st + 4.0) - n.time;
            ed.s.perform(Command::ExtendNoteLength { note: n.clone(), new_length: len });
        }
        (ContextTarget::HoldNote(n), "Remove Hold") => ed.s.perform(Command::ExtendNoteLength { note: n.clone(), new_length: 0.0 }),
        (ContextTarget::Note(n) | ContextTarget::HoldNote(n), "Delete Note") => ed.s.perform(Command::RemoveNotes { notes: vec![n.clone()] }),
        (ContextTarget::Event(_), "Edit Event") => set_toolbox(ed, Toolbox::EventData, true),
        (ContextTarget::Event(e), "Delete Event") => ed.s.perform(Command::RemoveEvents { events: vec![e.clone()] }),
        (ContextTarget::Selection, "Offset Selection") => {
            let v = ed.form_num.get("ctx_off").copied().unwrap_or(0.0);
            if v != 0.0 {
                let ms = if ed.units.get("ctx_off").copied().unwrap_or(0) == 1 { ed.s.conductor.step_time_in_ms(v) - ed.s.conductor.step_time_in_ms(0.0) } else { v };
                let (notes, events) = (ed.s.note_selection.clone(), ed.s.event_selection.clone());
                ed.s.perform(Command::move_items(notes, events, ms, 0));
            }
        }
        (ContextTarget::Selection, "Cut Selection") => acts.push(act(|ed, _, _| ed.cut())),
        (ContextTarget::Selection, "Copy Selection") => acts.push(act(|ed, _, _| ed.copy())),
        (ContextTarget::Selection, "Delete Selection") => ed.delete_selection(),
        (ContextTarget::Selection, "Flip Selected Notes") => ed.flip(),
        (ContextTarget::Selection, "Select All") => ed.s.perform(Command::select_all(true, false)),
        (ContextTarget::Selection, "Select Inverse") => ed.s.perform(Command::invert_selection()),
        (ContextTarget::Selection, "Select None") => ed.s.perform(Command::deselect_all()),
        _ => {}
    }
}

// ----------------------------------------------------------------------
// Files dropped on (or picked in) the upload dialogs
// ----------------------------------------------------------------------

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// `ChartEditorDialogHandler.openUploadChartDialog`'s drop / browse.
pub(super) fn upload_chart_file(ed: &mut ChartEditor, p: PathBuf, audio: &Audio) {
    if ed.open_path(p) {
        ed.dialog_closed(true, audio);
    }
}

/// `openUploadInstDialog`'s drop / browse.
pub(super) fn upload_inst_file(ed: &mut ChartEditor, p: PathBuf, audio: &Audio) {
    let var = ed.s.selected_variation.clone();
    let name = file_name(&p);
    let ext = ext_of(&p);
    if ext != "ogg" {
        ed.notify(NoticeLevel::Error, "Failed to Load Instrumental", &format!("File format ({ext}) not supported for instrumental track ({name})"));
        return;
    }
    if std::fs::read(&p).is_ok_and(|b| ed.load_inst_bytes(b)) {
        ed.notify(NoticeLevel::Success, "Loaded Instrumental", &format!("Loaded instrumental track ({name}) for variation ({var})"));
        // `switchToCurrentInstrumental`, then `DialogButton.APPLY`.
        ed.refresh_audio(audio);
        ed.dialog_closed(true, audio);
    } else {
        ed.notify(NoticeLevel::Error, "Failed to Load Instrumental", &format!("Failed to load instrumental track ({name}) for variation ({var})"));
    }
}

/// `openImportChartDialog`'s drop / browse: `legacy`, `osumania` or `stepmania`.
pub(super) fn import_chart_file(ed: &mut ChartEditor, format: &str, p: PathBuf, audio: &Audio) {
    let want = match format {
        "osumania" => "osu",
        "stepmania" => "sm",
        _ => "json",
    };
    let name = file_name(&p);
    let ext = ext_of(&p);
    if ext != want {
        ed.notify(NoticeLevel::Error, "Failure", &format!("Given file extension \".{ext}\" was not the requested extension \".{want}\""));
        return;
    }
    let text = std::fs::read(&p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let (meta, chart, what) = match format {
        "osumania" => {
            let d = importer::parse_osu(&text);
            if d.mode() != 3 {
                let mode = ["osu!", "osu!taiko", "osu!catch"].get(d.mode().clamp(0, 2) as usize).copied().unwrap_or("osu!");
                ed.notify(NoticeLevel::Error, "Failure", &format!("Not a osu!mania beatmap!\nGiven beatmap seems to be a {mode} beatmap ({name})"));
                return;
            }
            (importer::osu_metadata(&d), importer::osu_chart(&d), "Loaded beatmap file")
        }
        "stepmania" => {
            let d = importer::parse_stepmania(&text);
            (importer::stepmania_metadata(&d), importer::stepmania_chart(&d), "Loaded step file")
        }
        _ => match importer::parse_legacy(&text) {
            Ok(d) => (importer::legacy_metadata(&d), importer::legacy_chart(&d), "Loaded chart file"),
            Err(e) => {
                log::warn!("import {name}: {e}");
                ed.notify(NoticeLevel::Error, "Failure", &format!("Failed to parse FNF chart file ({name})"));
                return;
            }
        },
    };
    if meta.play_data.difficulties.is_empty() && chart.notes.is_empty() {
        let msg = if format == "stepmania" { format!("Failed to parse StepMania step file ({name})") } else { format!("Failed to parse osu!Mania beatmap file ({name})") };
        ed.notify(NoticeLevel::Error, "Failure", &msg);
        return;
    }
    // `loadSong([default => metadata], [default => chart])`.
    let mut file = ChartFile::default();
    file.metadata.insert("default".into(), meta);
    file.charts.insert("default".into(), chart);
    ed.replace_song(file);
    ed.current_file = None;
    let first = ed.s.difficulties_of("default").first().cloned().unwrap_or_else(|| "normal".into());
    ed.s.select("default", &first);
    ed.s.remap();
    ed.dialog_closed(true, audio);
    ed.notify(NoticeLevel::Success, "Success", &format!("{what} ({name})"));
}

/// `ChartEditorUploadVocalsDialog`: vocals for character `i` (0 player, 1 opponent).
pub(super) fn upload_vocals_file(ed: &mut ChartEditor, i: usize, p: PathBuf) {
    let meta = ed.s.metadata_or_default();
    let ch = if i == 0 { meta.play_data.characters.player.clone() } else { meta.play_data.characters.opponent.clone() };
    let char_name = ed.character_name(&ch);
    let var = ed.s.selected_variation.clone();
    let name = file_name(&p);
    let Some(super::OpenDialog { kind: DialogKind::UploadVocals { cleared, .. }, .. }) = &ed.dialog else { return };
    let clear = !*cleared;
    let ok = std::fs::read(&p).ok().is_some_and(|b| ed.load_vocals_bytes(b, &ch, clear));
    let Some(super::OpenDialog { kind: DialogKind::UploadVocals { labels, cleared, loaded }, .. }) = &mut ed.dialog else { return };
    if ok {
        *cleared = true;
        *loaded = true;
        labels[i] = format!("Voices for {char_name} (drag and drop, or click to browse)\nSelected file: {name}");
        ed.notify(NoticeLevel::Success, "Loaded Vocals", &format!("Loaded vocals for {char_name} ({name}), variation {var}"));
    } else {
        labels[i] = format!("Drag and drop vocals for {char_name} here, or click to browse.");
        ed.notify(NoticeLevel::Error, "Failed to Load Vocals", &format!("Failed to load vocal track ({name}) for variation ({var})"));
    }
}

/// The names of `(id, name)` pairs, for dropdowns.
pub(super) fn names(list: &[(String, String)]) -> Vec<String> {
    list.iter().map(|x| x.1.clone()).collect()
}
