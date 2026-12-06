//! The toolboxes (`ChartEditorToolboxHandler`, `toolboxes/*.hx`,
//! `data/ui/chart-editor/toolbox/*.xml`): collapsible, non-modal windows.

use std::sync::Arc;
use std::time::Instant;

use funkin_core::editor::util::title_case;
use funkin_core::editor::{Command, NoticeLevel};
use funkin_core::song::NoteParamData;
use serde_json::Value;

use super::panels::{act, names, pixel_icon, scroll_icon_selector, short_name, Act};
use super::schemas::{Field, FieldType};
use super::ui::{rgb, Ui, Window, BUTTON_SIZE, PAD, ROW, TITLE_H};
use super::{CharSlot, ChartEditor, DialogKind, IconSelector, MessageKind, Toolbox, Wave};
use crate::audio::{Audio, Track};

/// `waveformScale`'s base and floor (`BASE_SCALE`, `MIN_SCALE`), and the zoom step.
const BASE_SCALE: f64 = 64.0;
const MIN_SCALE: f64 = 4.0;
const WAVEFORM_ZOOM_MULT: f64 = 1.5;
/// `ChartEditorFreeplayToolbox`'s starting scale.
const FREEPLAY_STARTING_SCALE: f64 = 1024.0;
/// At `BASE_SCALE`, one 640 px tick tile is 5 s: 8192 / scale px a second.
const PX_PER_SEC_AT_SCALE_1: f64 = 8192.0;
/// `offsetTickBitmap`: GRID_SIZE x 16.
const TICK_TILE: f32 = 640.0;
/// `FreeplayState.FADE_IN_DURATION` / `FADE_IN_START_VOLUME` / `FADE_OUT_DURATION`.
const FADE_IN_DURATION: f32 = 0.5;
const FADE_IN_START_VOLUME: f32 = 0.25;
const FADE_OUT_DURATION: f64 = 0.25;

/// The audio preview of the Offsets (0) and Freeplay (1) toolboxes
/// (`audioPreviewTracks`, the waveform scroll view and its playhead).
pub(crate) struct AudioPreview {
    /// `waveformScale`.
    pub scale: f64,
    /// `playheadAbsolutePos` (content px).
    pub playhead: f64,
    /// `waveformScrollview.hscrollPos`.
    pub hscroll: f64,
    /// `audioPreviewTracks.time` (ms).
    pub time_ms: f64,
    pub playing: bool,
    /// The volume sliders (0-100, 50 = full): instrumental, player, opponent.
    pub vol: [f64; 3],
    /// The Freeplay toolbox's Mute.
    pub mute: bool,
    /// A waveform being dragged: (track, last mouse x, `dragOffsetMs`).
    drag_wave: Option<(usize, f32, f64)>,
    drag_playhead: bool,
    /// The scroll bar's thumb being dragged: (mouse x, scroll) at the start.
    drag_bar: Option<(f32, f64)>,
    /// `waveformDragStartPos` (screen x) and the preview box being dragged (view x).
    drag_select: Option<(f32, Option<(f32, f32)>)>,
    /// `isPerformingPreview` (Test Preview): seconds since it started, and the fade out's.
    performing: Option<(f32, Option<f32>)>,
}

impl AudioPreview {
    pub(crate) fn new(freeplay: bool) -> Self {
        Self {
            scale: if freeplay { FREEPLAY_STARTING_SCALE } else { BASE_SCALE },
            playhead: 0.0,
            hscroll: 0.0,
            time_ms: 0.0,
            playing: false,
            vol: [50.0; 3],
            mute: false,
            drag_wave: None,
            drag_playhead: false,
            drag_bar: None,
            drag_select: None,
            performing: None,
        }
    }

    /// Seconds a content pixel.
    fn spp(&self) -> f64 {
        self.scale / PX_PER_SEC_AT_SCALE_1
    }
}

/// Lay out the open toolboxes.
pub(super) fn run(ed: &mut ChartEditor, ui: &mut Ui, dt: f32, audio: &Audio, acts: &mut Vec<Act>) {
    update_preview(ed, 0, audio, dt);
    update_preview(ed, 1, audio, dt);
    difficulty(ed, ui, dt, acts);
    metadata(ed, ui, dt);
    offsets(ed, ui, dt, audio);
    freeplay(ed, ui, dt, audio);
    note_data(ed, ui, dt);
    event_data(ed, ui, dt);
    playtest(ed, ui, dt);
    preview(ed, ui, dt, 0);
    preview(ed, ui, dt, 1);
}

/// `begin_window` for a toolbox, with the `exitWindow` sound when its X closes it.
fn begin(ed: &mut ChartEditor, ui: &mut Ui, t: Toolbox, id: &str, title: &str, dt: f32) -> Option<Window> {
    let mut w = ed.win.get(t).clone();
    let was_open = w.open;
    let shown = ui.begin_window(id, title, &mut w, true, true, dt);
    if was_open && !w.open {
        ed.s.sfx.push("exitWindow");
    }
    if shown {
        Some(w)
    } else {
        *ed.win.get(t) = w;
        None
    }
}

fn end(ed: &mut ChartEditor, ui: &mut Ui, t: Toolbox, mut w: Window) {
    ui.end_window(&mut w);
    *ed.win.get(t) = w;
}

/// Size a window to its content (`height` unset in the layout).
fn fit_height(ui: &Ui, w: &mut Window, min: f32) {
    w.rect[3] = (ui.y + w.scroll - w.rect[1] + PAD).max(min).round();
}

// ----------------------------------------------------------------------
// Shared rows
// ----------------------------------------------------------------------

/// A grid row with a text field: the new text on an edit.
fn text_row(ui: &mut Ui, id: &str, label: &str, value: &str, placeholder: &str, tip: &str) -> Option<String> {
    let r = ui.field_row(label)?;
    ui.tooltip(r, tip);
    ui.edit_box(id, r, value, placeholder).0
}

/// A grid row with a dropdown of `(id, name)` entries: the picked id.
fn id_row(ui: &mut Ui, id: &str, label: &str, list: &[(String, String)], cur: &str, tip: &str) -> Option<String> {
    let r = ui.field_row(label)?;
    ui.tooltip(r, tip);
    let items = names(list);
    let sel = list.iter().position(|x| x.0 == cur);
    let text = sel.map(|i| items[i].clone()).unwrap_or_else(|| cur.to_owned());
    ui.dropdown_text_at(id, r, &text, &items, sel, 200.0).map(|i| list[i].0.clone())
}

/// A grid row with a number stepper.
#[allow(clippy::too_many_arguments)]
fn number_row(ui: &mut Ui, id: &str, label: &str, v: &mut f64, min: f64, max: f64, step: f64, precision: usize, tip: &str) -> bool {
    let Some(r) = ui.field_row(label) else { return false };
    ui.tooltip(r, tip);
    ui.stepper_at(id, r, v, min, max, step, precision)
}

/// `formatTime` of the offset / freeplay toolboxes.
fn format_time(seconds: f64) -> String {
    if seconds <= 0.0 {
        return "0.0".into();
    }
    let s = seconds.floor() as i64;
    let d = ((seconds - seconds.floor()) * 10.0).floor() as i64;
    if seconds < 60.0 {
        format!("{s}.{d}")
    } else {
        let (m, ss) = (s / 60, s % 60);
        if d > 0 {
            format!("{m}:{ss:02}.{d}")
        } else {
            format!("{m}:{ss:02}")
        }
    }
}

// ----------------------------------------------------------------------
// Difficulty (`ChartEditorDifficultyToolbox`, `difficulty.xml`)
// ----------------------------------------------------------------------

fn difficulty(ed: &mut ChartEditor, ui: &mut Ui, dt: f32, acts: &mut Vec<Act>) {
    let Some(w) = begin(ed, ui, Toolbox::Difficulty, "tb:difficulty", "Difficulty", dt) else { return };
    let th = ui.th;
    ui.begin_frame("Select Difficulty");
    // `difficultyToolboxTree`: S: song > V: variation > D: difficulty.
    let tree = [ui.x, ui.y, 260.0_f32.min(ui.w), 200.0];
    ui.rect(tree, th.field);
    ui.border(tree, 1.0, th.field_border);
    let name = ed.s.metadata_or_default().song_name;
    // (depth, text, the (variation, difficulty) a difficulty row selects).
    type Row = (u32, String, Option<(String, String)>);
    let mut rows: Vec<Row> = vec![(0, format!("S: {name}"), None)];
    for v in ed.s.available_variations() {
        rows.push((1, format!("V: {}", title_case(&v)), None));
        for d in ed.s.difficulties_of(&v) {
            rows.push((2, format!("D: {}", title_case(&d)), Some((v.clone(), d))));
        }
    }
    let row_h = 22.0;
    let max_scroll = (rows.len() as f32 * row_h - tree[3] + 4.0).max(0.0);
    let mut scroll = ui.st.scrolls.get("tb:difficultyTree").copied().unwrap_or(0.0).clamp(0.0, max_scroll);
    if ui.hot(tree) && ui.input.wheel != 0.0 {
        scroll = (scroll - ui.input.wheel * row_h).clamp(0.0, max_scroll);
        ui.input.wheel = 0.0;
    }
    scroll = (scroll / row_h).round() * row_h;
    ui.st.scrolls.insert("tb:difficultyTree".into(), scroll);
    let mut y = tree[1] + 2.0 - scroll;
    for (depth, label, target) in &rows {
        if y >= tree[1] && y + row_h <= tree[1] + tree[3] {
            let rr = [tree[0] + 1.0, y, tree[2] - 2.0, row_h];
            let selected = target.as_ref().is_some_and(|(v, d)| *v == ed.s.selected_variation && *d == ed.s.selected_difficulty);
            if selected {
                ui.rect(rr, th.select);
            } else if target.is_some() && ui.hot(rr) {
                ui.gradient(rr, th.hover_top, th.hover_bottom);
            }
            let c = if selected { th.select_text } else { th.text };
            ui.text_sized(rr[0] + 6.0 + *depth as f32 * 16.0, y + (row_h - BUTTON_SIZE * 1.2) / 2.0, BUTTON_SIZE, label, c);
            if let Some((v, d)) = target {
                if ui.click(rr) && !selected {
                    ed.s.perform(Command::SwitchDifficulty {
                        prev_difficulty: ed.s.selected_difficulty.clone(),
                        new_difficulty: d.clone(),
                        prev_variation: ed.s.selected_variation.clone(),
                        new_variation: v.clone(),
                    });
                }
            }
        }
        y += row_h;
    }
    ui.y += tree[3];
    ui.end_frame();
    if let Some(i) = ui.hbox_buttons(&[("Add Variation", true), ("Add Difficulty", true)], &["Add a new variation to the song.", "Add a new difficulty to a given variation."]) {
        let k = if i == 0 { DialogKind::AddVariation } else { DialogKind::AddDifficulty };
        acts.push(act(move |ed, _, _| ed.open_dialog_kind(k, true)));
    }
    if let Some(i) = ui.hbox_buttons(
        &[("Move Difficulty", true), ("Clone Difficulty", true)],
        &["Rename the selected difficulty, or move it to a different variation.", "Make a new difficulty with all notes and events of the current difficulty."],
    ) {
        let k = if i == 0 { DialogKind::MoveDifficulty } else { DialogKind::CloneDifficulty };
        acts.push(act(move |ed, _, _| ed.open_dialog_kind(k, true)));
    }
    if ui.hbox_buttons(&[("Remove Difficulty", true)], &["Delete the selected difficulty."]).is_some() {
        let (v, d) = (ed.s.selected_variation.clone(), ed.s.selected_difficulty.clone());
        acts.push(act(move |ed, _, _| ed.open_dialog_kind(DialogKind::Message(MessageKind::RemoveDifficulty(v, d)), true)));
    }
    ui.rule();
    if let Some(i) = ui.hbox_buttons(&[("Save Metadata File", true), ("Save Chart File", true)], &["Save just the JSON metadata for the current variation.", "Save just the JSON chart data for the current variation."]) {
        acts.push(act(move |ed, _, _| save_json(ed, i == 0)));
    }
    if let Some(i) = ui.hbox_buttons(&[("Load Metadata File", true), ("Load Chart File", true)], &["Load a variation's metadata directly from a JSON file.", "Load a variation's chart data directly from a JSON file."]) {
        acts.push(act(move |ed, _, _| load_json(ed, i == 0)));
    }
    end(ed, ui, Toolbox::Difficulty, w);
}

/// Save Metadata File / Save Chart File.
fn save_json(ed: &mut ChartEditor, metadata: bool) {
    ed.s.prepare_save();
    let id = if ed.s.song_id().is_empty() { ed.s.default_song_id() } else { ed.s.song_id().to_owned() };
    let var = ed.s.selected_variation.clone();
    let suffix = if var == "default" { String::new() } else { format!("-{var}") };
    let (name, text, what) = if metadata {
        let mut m = ed.s.metadata_or_default();
        m.version = funkin_core::song::SONG_METADATA_VERSION.into();
        m.generated_by = funkin_core::song::default_generated_by();
        (format!("{id}-metadata{suffix}.json"), m.serialize_json(), "Metadata")
    } else {
        let Some(mut c) = ed.s.chart().cloned() else { return };
        c.version = funkin_core::song::SONG_CHART_DATA_VERSION.into();
        c.generated_by = funkin_core::song::default_generated_by();
        (format!("{id}-chart{suffix}.json"), c.serialize_json(), "Chart Data")
    };
    match super::save_dialog(&name, "JSON", &["json"]) {
        Some(p) => match std::fs::write(&p, text) {
            Ok(()) => ed.notify(NoticeLevel::Success, &format!("Saved {what}"), &format!("Successfully wrote file ({name}).")),
            Err(_) => ed.notify(NoticeLevel::Error, "Failure", &format!("Failed to write file ({name}).")),
        },
        None => ed.notify(NoticeLevel::Info, &format!("Canceled Save {what}"), &format!("({name})")),
    }
}

/// Load Metadata File / Load Chart File.
fn load_json(ed: &mut ChartEditor, metadata: bool) {
    let Some(p) = super::open_dialog("JSON", &["json"]) else { return };
    let name = super::file_name(&p);
    let text = std::fs::read_to_string(&p).unwrap_or_default();
    let var = ed.s.selected_variation.clone();
    let id = ed.s.song_id().to_owned();
    if metadata {
        match funkin_core::song::SongMetadata::parse_json(&text, &id, &var) {
            Ok(m) => {
                ed.s.song.metadata.insert(var, m);
                ed.s.remap();
                ed.s.audio_version += 1;
                ed.s.display_version += 1;
                ed.s.dirty = true;
                ed.notify(NoticeLevel::Success, "Replaced Metadata", &format!("Replaced metadata with file ({name})"));
            }
            Err(_) => ed.notify(NoticeLevel::Error, "Failure", &format!("Failed to load metadata file ({name})")),
        }
    } else {
        match funkin_core::song::SongChartData::parse_json(&text, &id, &var) {
            Ok(c) => {
                ed.s.song.charts.insert(var, c);
                ed.s.note_selection.clear();
                ed.s.event_selection.clear();
                ed.s.dirty = true;
                ed.s.display_version += 1;
                ed.notify(NoticeLevel::Success, "Loaded Chart Data", &format!("Loaded chart data file ({name})"));
            }
            Err(_) => ed.notify(NoticeLevel::Error, "Failure", &format!("Failed to load chart data file ({name})")),
        }
    }
}

// ----------------------------------------------------------------------
// Metadata (`ChartEditorMetadataToolbox`, `metadata.xml`)
// ----------------------------------------------------------------------

fn metadata(ed: &mut ChartEditor, ui: &mut Ui, dt: f32) {
    let Some(mut w) = begin(ed, ui, Toolbox::Metadata, "tb:metadata", "Song Metadata", dt) else { return };
    let th = ui.th;
    let (x0, y0, full) = (ui.x, ui.y, ui.w);
    let col = (full - 5.0) / 2.0;
    let meta = ed.s.metadata_or_default();
    let var = ed.s.selected_variation.clone();
    let diff = ed.s.selected_difficulty.clone();

    // Left column.
    ui.w = col;
    ui.label_w = 90.0;
    ui.label_right = true;
    ui.begin_frame(&format!("Variation: {}", title_case(&var)));
    let song_id = ed.s.song_id().to_owned();
    if let Some(v) = text_row(ui, "md:songId", "Song ID:", &song_id, "", "The unique identifier for the song. This is used to refer to the song in code/assets and should only contain filename-safe characters.") {
        ed.s.song.song_id = v;
        ed.s.dirty = true;
    }
    if let Some(v) = text_row(ui, "md:songName", "Song Name:", &meta.song_name, "", "The readable name of the song.") {
        ed.s.metadata_mut().song_name = v;
        ed.s.dirty = true;
    }
    if let Some(v) = text_row(ui, "md:songArtist", "Song Artist:", &meta.artist, "", "The artist who composed the song.") {
        ed.s.metadata_mut().artist = v;
        ed.s.dirty = true;
    }
    let charter = meta.charter.clone().unwrap_or_default();
    if let Some(v) = text_row(ui, "md:charter", "Charter:", &charter, "", "The person who charted the song. That's you!") {
        ed.s.metadata_mut().charter = (!v.is_empty()).then_some(v);
        ed.s.dirty = true;
    }
    let stages = ed.stages.clone();
    if let Some(v) = id_row(ui, "md:stage", "Stage:", &stages, &meta.play_data.stage, "Which stage the level takes place on.") {
        ed.s.metadata_mut().play_data.stage = v;
        ed.s.dirty = true;
    }
    let styles = ed.note_styles.clone();
    if let Some(v) = id_row(ui, "md:noteStyle", "Note Style:", &styles, &meta.play_data.note_style, "Which graphical style of notes to use.") {
        ed.s.metadata_mut().play_data.note_style = v;
        ed.s.dirty = true;
        ed.s.display_version += 1;
    }
    let albums = ed.albums.clone();
    if let Some(v) = id_row(ui, "md:album", "Album:", &albums, meta.play_data.album.as_deref().unwrap_or(""), "Which album art cover to use.") {
        ed.s.metadata_mut().play_data.album = Some(v);
        ed.s.dirty = true;
    }
    let packs = ed.sticker_packs.clone();
    if let Some(v) = id_row(ui, "md:stickerPack", "Sticker Pack:", &packs, meta.play_data.sticker_pack.as_deref().unwrap_or(""), "Which sticker pack to use.") {
        ed.s.metadata_mut().play_data.sticker_pack = Some(v);
        ed.s.dirty = true;
    }
    // `buttonCharacterOpponent` / `Girlfriend` / `Player`: 70x70, icon on top.
    let chars = &meta.play_data.characters;
    let mut bx = ui.x;
    for (slot, id) in [(CharSlot::Opponent, chars.opponent.clone()), (CharSlot::Girlfriend, chars.girlfriend.clone()), (CharSlot::Player, chars.player.clone())] {
        let br = [bx, ui.y, 70.0, 70.0];
        let clicked = ui.button_at(br, "", true);
        if !id.is_empty() {
            if let Some(cid) = pixel_icon(ed, &id) {
                ui.custom(cid, [bx + 17.0, ui.y + 8.0, 36.0, 36.0]);
            }
        }
        let name = if id.is_empty() { String::new() } else { ed.character_name(&id) };
        let label = short_name(&name);
        let tw = ui.measure_sized(&label, BUTTON_SIZE);
        ui.text_sized(bx + (70.0 - tw) / 2.0, ui.y + 50.0, BUTTON_SIZE, &label, th.text);
        if clicked {
            let (mx, my) = ui.input.mouse;
            ed.icon_selector = Some(IconSelector { slot, x: mx, y: my, age: 0.0 });
            scroll_icon_selector(ed, ui, slot);
        }
        bx += 75.0;
    }
    ui.y += 75.0;
    ui.end_frame();
    ui.begin_frame(&format!("Difficulty: {}", title_case(&diff)));
    let mut speed = ed.s.scroll_speed();
    ui.label(&format!("Scroll Speed: {}x", (speed * 10.0).round() / 10.0));
    let r = [ui.x, ui.y, ui.w * 0.6, ROW];
    ui.tooltip(r, "Adjust the relative speed at which the notes move.");
    if ui.slider_at("md:scrollSpeed", r, &mut speed, 0.5, 5.0, 0.1, None) {
        ed.s.set_scroll_speed((speed * 10.0).round() / 10.0);
    }
    ui.y += ROW + 2.0;
    ui.label_w = 110.0;
    let mut rank = ed.s.difficulty_rating() as f64;
    if number_row(ui, "md:rating", "Difficulty Rank:", &mut rank, 0.0, 15.0, 1.0, 0, "Set the rating for this difficulty as shown in the Freeplay menu.") {
        ed.s.set_difficulty_rating(rank as i32);
    }
    ui.end_frame();
    let left_bottom = ui.y;

    // Right column.
    ui.x = x0 + col + 5.0;
    ui.y = y0;
    ui.w = col;
    let tcs = meta.time_changes.clone();
    let idx = ed.selected_time_change.min(tcs.len().saturating_sub(1));
    let entries: Vec<String> = tcs.iter().map(|t| format!("{} ms : BPM: {} in {}/{}", t.time_stamp, t.bpm, t.time_signature_num, t.time_signature_den)).collect();
    let dr = [ui.x, ui.y, ui.w, ROW - 2.0];
    ui.tooltip(dr, "The currently selected time change.");
    if let Some(i) = ui.dropdown_at("md:timeChange", dr, &entries, Some(idx), 300.0) {
        ed.selected_time_change = i;
    }
    ui.y += ROW + 2.0;
    ui.begin_frame("Timing Data");
    ui.label_w = 100.0;
    if let Some(tc) = tcs.get(idx).cloned() {
        let mut bpm = tc.bpm;
        if number_row(ui, "md:bpm", "BPM:", &mut bpm, 10.0, 500.0, 1.0, 3, "Adjust the BPM of the song, which helps align the grid and character animations to the music.") {
            ed.s.perform(Command::modify_time_change(idx, tc.time_stamp, bpm, tc.time_signature_num, tc.time_signature_den));
        }
        if idx > 0 {
            // A beat of the previous time change; between its neighbours.
            let prev = &tcs[idx - 1];
            let step = (60.0 / prev.bpm * 1000.0) * (4.0 / prev.time_signature_den as f64) / 4.0;
            let min = prev.time_stamp + 1.0;
            let max = tcs.get(idx + 1).map(|n| n.time_stamp).unwrap_or_else(|| ed.s.song_length_ms()) - 1.0;
            let mut ts = tc.time_stamp;
            if number_row(ui, "md:timeStamp", "Timestamp:", &mut ts, min, max.max(min), step, 4, "Adjust the timestamp of when the currently selected time change will start occurring in the song.") {
                ed.s.perform(Command::modify_time_change(idx, ts, tc.bpm, tc.time_signature_num, tc.time_signature_den));
            }
        }
        ui.label("Time Signature");
        let nums: Vec<String> = (1..=32).map(|n| n.to_string()).collect();
        if let Some(r) = ui.field_row("Numerator:") {
            let r = [r[0], r[1], 50.0, r[3]];
            ui.tooltip(r, "Adjust the time signature numerator of the currently selected time change, which helps align the grid.");
            if let Some(i) = ui.dropdown_at("md:tsNum", r, &nums, Some((tc.time_signature_num as usize).saturating_sub(1)), 50.0) {
                ed.s.perform(Command::modify_time_change(idx, tc.time_stamp, tc.bpm, i as u32 + 1, tc.time_signature_den));
            }
        }
        let dens = [2u32, 4, 8, 16];
        let den_items: Vec<String> = dens.iter().map(|d| d.to_string()).collect();
        if let Some(r) = ui.field_row("Denominator:") {
            let r = [r[0], r[1], 50.0, r[3]];
            ui.tooltip(r, "Adjust the time signature denominator of the currently selected time change, which helps align the grid.");
            if let Some(i) = ui.dropdown_at("md:tsDen", r, &den_items, dens.iter().position(|d| *d == tc.time_signature_den), 50.0) {
                ed.s.perform(Command::modify_time_change(idx, tc.time_stamp, tc.bpm, tc.time_signature_num, dens[i]));
            }
        }
    }
    ui.end_frame();
    let (c, r) = ui.button_auto("Create New Time Change", true);
    ui.tooltip(r, "Create a new time change at the playhead.");
    ui.y += ROW + 3.0;
    if c {
        let t = ed.playhead_ms();
        ed.s.perform(Command::add_time_change(idx, t));
        let tcs = ed.s.metadata_or_default().time_changes;
        ed.selected_time_change = tcs.iter().rposition(|tc| tc.time_stamp <= t.ceil() + 0.001).unwrap_or(0);
    }
    ui.space(6.0);
    let (c, r) = ui.button_auto("Remove Current Time Change", idx > 0);
    ui.tooltip(r, "Remove the currently selected time change.");
    ui.y += ROW + 3.0;
    if c {
        ed.s.perform(Command::RemoveTimeChange { index: idx, previous: vec![] });
        ed.selected_time_change = idx.saturating_sub(1);
    }
    ui.x = x0;
    ui.w = full;
    ui.y = ui.y.max(left_bottom);
    fit_height(ui, &mut w, 100.0);
    end(ed, ui, Toolbox::Metadata, w);
}

// ----------------------------------------------------------------------
// Offsets and Freeplay (`ChartEditorOffsetsToolbox`, `ChartEditorFreeplayToolbox`)
// ----------------------------------------------------------------------

/// The decoded tracks: instrumental, player vocals, opponent vocals.
fn tracks(ed: &ChartEditor) -> [Option<Arc<Track>>; 3] {
    match &ed.tracks {
        Some(t) => [t.inst.clone(), t.player.clone(), t.opponent.clone()],
        None => [None, None, None],
    }
}

/// The instrumental's waveform (made when the audio changes).
fn inst_wave(ed: &mut ChartEditor) -> Option<&Wave> {
    if ed.inst_wave.as_ref().map(|w| w.0) != Some(ed.tracks_version) {
        let w = tracks(ed)[0].as_ref().map(|t| Wave::new(&t.pcm));
        ed.inst_wave = w.map(|w| (ed.tracks_version, w));
    }
    ed.inst_wave.as_ref().map(|w| &w.1)
}

/// The current offsets: instrumental, player vocals, opponent vocals (ms).
fn current_offsets(ed: &ChartEditor) -> [f64; 3] {
    let m = ed.s.metadata_or_default();
    let ch = &m.play_data.characters;
    let o = m.offsets.clone().unwrap_or_default();
    [o.instrumental, o.vocal_offset(&ch.player, None), o.vocal_offset(&ch.opponent, None)]
}

/// The preview's track volumes (`setTrackVolume`, mute and solo).
fn preview_volumes(ed: &ChartEditor, which: usize, fade: f32) {
    let p = &ed.audio_previews[which];
    let tr = tracks(ed);
    if which == 0 {
        let any_solo = ed.track_solo.iter().any(|s| *s);
        for (i, t) in tr.iter().enumerate() {
            let audible = !ed.track_mute[i] && (!any_solo || ed.track_solo[i]);
            if let Some(t) = t {
                t.set_volume(if audible { (p.vol[i] * 2.0 / 100.0) as f32 } else { 0.0 });
            }
        }
    } else {
        // `freeplayPreviewVolume`: one slider for the merged track.
        let v = if p.mute { 0.0 } else { (p.vol[0] * 2.0 / 100.0) as f32 * fade };
        for t in tr.iter().flatten() {
            t.set_volume(v);
        }
    }
}

/// `playAudioPreview`.
fn preview_play(ed: &mut ChartEditor, which: usize, audio: &Audio) {
    ed.stop_playback(audio);
    ed.stop_welcome_music(audio);
    let other = 1 - which;
    if ed.audio_previews[other].playing {
        preview_pause(ed, other, audio);
    }
    let list: Vec<Arc<Track>> = tracks(ed).into_iter().flatten().collect();
    if list.is_empty() {
        return;
    }
    let len = list[0].pcm.duration_ms();
    let p = &mut ed.audio_previews[which];
    if p.time_ms >= len {
        p.time_ms = 0.0;
    }
    let start = p.time_ms;
    p.playing = true;
    preview_volumes(ed, which, 1.0);
    audio.set_paused(false);
    audio.play(list, start);
    audio.set_pitch(1.0);
}

/// `pauseAudioPreview`.
fn preview_pause(ed: &mut ChartEditor, which: usize, audio: &Audio) {
    let p = &mut ed.audio_previews[which];
    p.performing = None;
    if p.playing {
        p.playing = false;
        audio.stop();
        ed.apply_volumes();
        ed.fade_in_welcome_music(super::WELCOME_MUSIC_FADE_IN_DELAY, super::WELCOME_MUSIC_FADE_IN_DURATION);
    }
}

/// `stopAudioPreview`: back to the start.
fn preview_stop(ed: &mut ChartEditor, which: usize, audio: &Audio) {
    preview_pause(ed, which, audio);
    let p = &mut ed.audio_previews[which];
    p.time_ms = 0.0;
    p.hscroll = 0.0;
    p.playhead = 2.0;
}

/// The preview follows the audio: the playhead, the Audacity-style scroll
/// jumps and the Test Preview fades.
fn update_preview(ed: &mut ChartEditor, which: usize, audio: &Audio, dt: f32) {
    if !ed.audio_previews[which].playing {
        return;
    }
    // The editor took the audio over.
    if ed.playing {
        let p = &mut ed.audio_previews[which];
        p.playing = false;
        p.performing = None;
        return;
    }
    let open = if which == 0 { ed.win.offsets.open } else { ed.win.freeplay.open };
    if !open {
        // `onClose`.
        return preview_stop(ed, which, audio);
    }
    let len = tracks(ed)[0].as_ref().map(|t| t.pcm.duration_ms()).unwrap_or(0.0);
    let t = audio.song_time_at(Instant::now());
    let preview_end = ed.s.metadata_or_default().play_data.preview_end;
    let p = &mut ed.audio_previews[which];
    p.time_ms = t;
    if t >= len {
        return preview_pause(ed, which, audio);
    }
    let view_w = 400.0;
    p.playhead = t / 1000.0 / p.spp();
    // Copy Audacity: jump by a view width when the playhead leaves the view.
    if p.playhead < p.hscroll {
        p.hscroll = (p.hscroll - view_w).max(0.0);
    }
    if p.playhead > p.hscroll + view_w {
        p.hscroll += view_w;
    }
    // Test Preview: fade in from 25 %, fade out 250 ms before the end, then stop.
    if let Some((age, out)) = p.performing {
        let age = age + dt;
        let mut fade = FADE_IN_START_VOLUME + (1.0 - FADE_IN_START_VOLUME) * (age / FADE_IN_DURATION).min(1.0);
        let mut out = out;
        if out.is_none() && t >= preview_end - FADE_OUT_DURATION * 1000.0 {
            out = Some(0.0);
        }
        if let Some(o) = out {
            let o = o + dt;
            fade *= (1.0 - o / FADE_OUT_DURATION as f32).max(0.0);
            if o >= FADE_OUT_DURATION as f32 {
                p.performing = None;
                return preview_pause(ed, which, audio);
            }
            out = Some(o);
        }
        p.performing = Some((age, out));
        preview_volumes(ed, which, fade);
    }
}

/// Clip a rect to the view horizontally; None if it is outside.
fn clip(r: [f32; 4], view: [f32; 4]) -> Option<[f32; 4]> {
    let x0 = r[0].max(view[0]);
    let x1 = (r[0] + r[2]).min(view[0] + view[2]);
    (x1 > x0).then_some([x0, r[1], x1 - x0, r[3]])
}

/// The tick strip (`offsetTickBitmap` tiled, with `formatTime` labels every 320 px).
fn draw_ticks(ui: &mut Ui, view: [f32; 4], hscroll: f64, spp: f64, content_w: f64) {
    let dark = rgb(0x111111, 1.0);
    let y = view[1];
    let h = 40.0;
    ui.rect([view[0], y, view[2], h], dark);
    let first = (hscroll / TICK_TILE as f64).floor() as i64;
    let last = ((hscroll + view[2] as f64) / TICK_TILE as f64).floor() as i64;
    for k in first..=last {
        let tx = view[0] + (k as f64 * TICK_TILE as f64 - hscroll) as f32;
        if (k as f64) * TICK_TILE as f64 > content_w {
            break;
        }
        if let Some(r) = clip([tx, y, TICK_TILE, h], view) {
            ui.rect(r, rgb(0xC4C4C4, 1.0));
        }
        // Major ticks: left 3 px, middle 6 px, right 3 px; minor ticks every 64 px, a third high.
        for (x, w, hh) in [(0.0, 3.0, h), (TICK_TILE / 2.0 - 3.0, 6.0, h), (TICK_TILE - 3.0, 3.0, h)] {
            if let Some(r) = clip([tx + x, y, w, hh], view) {
                ui.rect(r, dark);
            }
        }
        for i in 1..10 {
            if i == 5 {
                continue;
            }
            let x = TICK_TILE * i as f32 / 10.0;
            if let Some(r) = clip([tx + x - 1.0, y, 3.0, h / 3.0], view) {
                ui.rect(r, dark);
            }
        }
        for half in 0..2 {
            let lx = tx + half as f32 * TICK_TILE / 2.0 + 4.0;
            if lx >= view[0] && lx + 30.0 <= view[0] + view[2] {
                let secs = (k as f64 * TICK_TILE as f64 + half as f64 * TICK_TILE as f64 / 2.0) * spp;
                ui.text_sized(lx, y + 20.0, 12.0, &format_time(secs), rgb(0xFFFFFF, 1.0));
            }
        }
    }
}

/// A waveform row: min/max of each pixel column. `t0`: seconds at content x 0.
fn draw_wave(ui: &mut Ui, waves: &[&Wave], view: [f32; 4], row: [f32; 2], hscroll: f64, spp: f64, t0: f64) {
    let white = rgb(0xFFFFFF, 1.0);
    let mid = row[0] + row[1] / 2.0;
    let half = row[1] / 2.0;
    for col in 0..view[2] as i32 {
        let a = (hscroll + col as f64) * spp + t0;
        let b = a + spp;
        if b <= 0.0 {
            continue;
        }
        let mut range: Option<(f32, f32)> = None;
        for w in waves {
            if let Some((lo, hi)) = w.range(a.max(0.0), b) {
                range = Some(range.map_or((lo, hi), |(l, h)| (l.min(lo), h.max(hi))));
            }
        }
        if let Some((lo, hi)) = range {
            let y0 = mid - hi.clamp(-1.0, 1.0) * half;
            let y1 = mid - lo.clamp(-1.0, 1.0) * half;
            ui.rect([view[0] + col as f32, y0, 1.0, (y1 - y0).max(1.0)], white);
        }
    }
}

/// The scroll view's horizontal bar (`horizontalScrollPolicy="always"`).
fn scroll_bar(ui: &mut Ui, p: &mut AudioPreview, bar: [f32; 4], content_w: f64) {
    let th = ui.th;
    ui.rect(bar, th.solid);
    ui.border(bar, 1.0, th.field_border);
    let view_w = bar[2] as f64;
    let max = (content_w - view_w).max(0.0);
    p.hscroll = p.hscroll.clamp(0.0, max);
    let tw = ((view_w / content_w.max(view_w)) * bar[2] as f64).max(20.0) as f32;
    let tx = bar[0] + if max > 0.0 { ((p.hscroll / max) as f32) * (bar[2] - tw) } else { 0.0 };
    let thumb = [tx, bar[1] + 2.0, tw, bar[3] - 4.0];
    if ui.hot(thumb) || p.drag_bar.is_some() {
        ui.gradient(thumb, th.hover_top, th.hover_bottom);
    } else {
        ui.gradient(thumb, th.button_top, th.button_bottom);
    }
    ui.border(thumb, 1.0, th.border);
    if ui.click(bar) {
        if !super::ui::inside(thumb, ui.input.mouse) {
            // Page toward the click.
            p.hscroll = if ui.input.mouse.0 < tx { p.hscroll - view_w } else { p.hscroll + view_w }.clamp(0.0, max);
        }
        p.drag_bar = Some((ui.input.mouse.0, p.hscroll));
    }
    if let Some((mx, s0)) = p.drag_bar {
        if ui.input.down[0] && max > 0.0 {
            let dx = (ui.input.mouse.0 - mx) as f64;
            p.hscroll = (s0 + dx / (bar[2] - tw) as f64 * max).clamp(0.0, max);
        } else {
            p.drag_bar = None;
        }
    }
}

/// The transport row: Pause, Play, Stop, the time, then Zoom In / Zoom Out.
fn transport(ed: &mut ChartEditor, ui: &mut Ui, which: usize, audio: &Audio) {
    let x0 = ui.x;
    let mut clicked = None;
    for (i, l) in ["Pause", "Play", "Stop"].iter().enumerate() {
        let (c, r) = ui.button_auto(l, true);
        if c {
            clicked = Some(i);
        }
        ui.x += r[2] + 5.0;
    }
    let th = ui.th;
    let t = format_time(ed.audio_previews[which].time_ms / 1000.0);
    ui.text_sized(ui.x + 4.0, ui.y + (ROW - 2.0 - 14.0 * 1.2) / 2.0, 14.0, &t, th.text);
    let zw = ui.measure_sized("Zoom Out", BUTTON_SIZE) + 24.0;
    let ziw = ui.measure_sized("Zoom In", BUTTON_SIZE) + 24.0;
    ui.x = x0 + ui.w - zw - ziw - 5.0;
    let (zin, r) = ui.button_auto("Zoom In", true);
    ui.x += r[2] + 5.0;
    let (zout, _) = ui.button_auto("Zoom Out", true);
    ui.x = x0;
    ui.y += ROW + 3.0;
    match clicked {
        Some(0) => preview_pause(ed, which, audio),
        Some(1) => {
            if which == 1 {
                ed.audio_previews[1].performing = None;
            }
            preview_play(ed, which, audio);
        }
        Some(2) => preview_stop(ed, which, audio),
        _ => {}
    }
    let p = &mut ed.audio_previews[which];
    let center = 400.0 / 8.0;
    if zin && p.scale > MIN_SCALE {
        p.scale = (p.scale / WAVEFORM_ZOOM_MULT).max(MIN_SCALE);
        p.playhead *= WAVEFORM_ZOOM_MULT;
        p.hscroll = (p.playhead - center).max(0.0);
    }
    if zout {
        p.scale *= WAVEFORM_ZOOM_MULT;
        p.playhead /= WAVEFORM_ZOOM_MULT;
        p.hscroll = (p.playhead - center).max(0.0);
    }
}

/// A volume frame (`<frame>` with a compact slider and Mute / Solo buttons).
/// Returns (mute clicked, solo clicked).
#[allow(clippy::too_many_arguments)]
fn volume_frame(ui: &mut Ui, title: &str, id: &str, v: &mut f64, muted: bool, solo: Option<bool>, tips: [&str; 3]) -> (bool, bool, bool) {
    ui.begin_frame(title);
    let r = [ui.x, ui.y, ui.w, 22.0];
    ui.tooltip(r, tips[0]);
    let changed = ui.slider_at(id, r, v, 0.0, 100.0, 1.0, Some((10, 5)));
    ui.y += 24.0;
    let bw = if solo.is_some() { (ui.w - 4.0) / 2.0 } else { ui.w };
    let mr = [ui.x, ui.y, bw, 20.0];
    ui.tooltip(mr, tips[1]);
    let mute = ui.button_at_sized(mr, if muted { "Unmute" } else { "Mute" }, true, 10.0);
    let mut solo_c = false;
    if let Some(s) = solo {
        let sr = [ui.x + bw + 4.0, ui.y, bw, 20.0];
        ui.tooltip(sr, tips[2]);
        solo_c = ui.button_at_sized(sr, if s { "Unsolo" } else { "Solo" }, true, 10.0);
    }
    ui.y += 22.0;
    ui.end_frame();
    (changed, mute, solo_c)
}

fn offsets(ed: &mut ChartEditor, ui: &mut Ui, dt: f32, audio: &Audio) {
    let Some(w) = begin(ed, ui, Toolbox::Offsets, "tb:offsets", "Offsets", dt) else {
        if !ed.win.offsets.open && ed.audio_previews[0].playing {
            preview_stop(ed, 0, audio);
        }
        return;
    };
    transport(ed, ui, 0, audio);
    let (x0, y0) = (ui.x, ui.y);
    // Left: the volume frames (from the bottom of a 295 tall column).
    ui.w = 125.0;
    ui.y = y0 + 295.0 - 3.0 * 88.0;
    let frames: [(&str, &str, usize, [&str; 3]); 3] = [
        ("Player Vocals", "tb:offsets:volPlayer", 1, ["Player Vocals Volume", "Mute the player vocals.", "Isolate the player vocals and mute other tracks."]),
        ("Opponent Vocals", "tb:offsets:volOpponent", 2, ["Opponent Vocals Volume", "Mute the opponent vocals.", "Isolate the opponent vocals and mute other tracks."]),
        ("Instrumental", "tb:offsets:volInst", 0, ["Instrumental Volume", "Mute the instrumental.", "Isolate the instrumental and mute other tracks."]),
    ];
    for (title, id, i, tips) in frames {
        let mut v = ed.audio_previews[0].vol[i];
        let (changed, mute, solo) = volume_frame(ui, title, id, &mut v, ed.track_mute[i], Some(ed.track_solo[i]), tips);
        if changed {
            ed.audio_previews[0].vol[i] = v;
        }
        if mute {
            ed.track_mute[i] = !ed.track_mute[i];
        }
        if solo {
            // `soloTrack`: only this one plays.
            let on = !ed.track_solo[i];
            ed.track_solo = [false; 3];
            ed.track_solo[i] = on;
        }
        if changed || mute || solo {
            if ed.audio_previews[0].playing {
                preview_volumes(ed, 0, 1.0);
            } else {
                ed.apply_volumes();
            }
        }
    }
    // Right: the waveform scroll view.
    let view = [x0 + 130.0, y0, 400.0_f32.min(w.rect[0] + w.rect[2] - PAD - x0 - 130.0), 310.0];
    let th = ui.th;
    ui.rect(view, rgb(0x2B2B2B, 1.0));
    ui.border(view, 1.0, th.field_border);
    let spp = ed.audio_previews[0].spp();
    let len_s = tracks(ed)[0].as_ref().map(|t| t.pcm.duration_ms() / 1000.0).unwrap_or(0.0);
    let content_w = (len_s / spp).max(view[2] as f64);
    let hscroll = ed.audio_previews[0].hscroll;
    draw_ticks(ui, view, hscroll, spp, content_w);
    let mut offs = current_offsets(ed);
    if let Some((i, _, d)) = ed.audio_previews[0].drag_wave {
        offs[i] += d;
    }
    // Rows: player, opponent, instrumental; 65 tall with 10 / 8 between.
    let rows = [(1usize, view[1] + 40.0), (2, view[1] + 40.0 + 65.0 + 10.0), (0, view[1] + 40.0 + 65.0 * 2.0 + 18.0)];
    inst_wave(ed);
    for (i, ry) in rows {
        let wave = match i {
            0 => ed.inst_wave.as_ref().map(|w| &w.1),
            1 => ed.waves[0].as_ref(),
            _ => ed.waves[1].as_ref(),
        };
        if let Some(wv) = wave {
            draw_wave(ui, &[wv], view, [ry, 65.0], hscroll, spp, -offs[i] / 1000.0);
        }
    }
    // The playhead.
    let p = &ed.audio_previews[0];
    let px = view[0] + (p.playhead - hscroll) as f32;
    if px >= view[0] && px <= view[0] + view[2] - 2.0 {
        ui.rect([px, view[1], 2.0, view[3] - 14.0], rgb(0xFF0000, 1.0));
    }
    let bar = [view[0], view[1] + view[3] - 14.0, view[2], 14.0];
    let mut p = std::mem::replace(&mut ed.audio_previews[0], AudioPreview::new(false));
    scroll_bar(ui, &mut p, bar, content_w);
    // The wheel scrolls sideways.
    if ui.hot(view) && ui.input.wheel != 0.0 {
        p.hscroll = (p.hscroll - ui.input.wheel as f64 * 40.0).clamp(0.0, (content_w - view[2] as f64).max(0.0));
        ui.input.wheel = 0.0;
    }
    // Click / drag the ticks to move the playhead; drag a waveform to change its offset.
    let ticks = [view[0], view[1], view[2], 40.0];
    if ui.click(ticks) {
        p.drag_playhead = true;
    }
    for (i, ry) in rows {
        if ui.click([view[0], ry, view[2], 65.0]) {
            p.drag_wave = Some((i, ui.input.mouse.0, 0.0));
        }
    }
    let mut commit: Option<(usize, f64)> = None;
    if p.drag_playhead {
        if ui.input.down[0] {
            let x = (ui.input.mouse.0 - view[0]).clamp(0.0, view[2]) as f64 + p.hscroll;
            p.playhead = x;
            p.time_ms = x * p.spp() * 1000.0;
        } else {
            p.drag_playhead = false;
            if p.playing {
                let t = p.time_ms;
                ed.audio_previews[0] = p;
                preview_pause(ed, 0, audio);
                ed.audio_previews[0].time_ms = t;
                preview_play(ed, 0, audio);
                p = std::mem::replace(&mut ed.audio_previews[0], AudioPreview::new(false));
            }
        }
    }
    if let Some((i, last, acc)) = p.drag_wave {
        if ui.input.down[0] {
            let dx = (ui.input.mouse.0 - last) as f64;
            p.drag_wave = Some((i, ui.input.mouse.0, acc + dx * p.spp() * 1000.0));
        } else {
            p.drag_wave = None;
            if acc != 0.0 {
                commit = Some((i, acc));
            }
        }
    }
    ed.audio_previews[0] = p;
    if let Some((i, acc)) = commit {
        set_offset(ed, i, current_offsets(ed)[i] + acc);
    }
    ui.x = x0;
    ui.y = y0 + 315.0;
    ui.w = w.rect[2] - PAD * 2.0;
    // The offset steppers.
    ui.label_w = ui.w - 160.0;
    ui.label_right = false;
    let rows: [(&str, usize, &str); 3] = [
        ("Player Offset (ms)", 1, "Adjust the start of the player vocal track by this many milliseconds, ON TOP OF the instrumental offset."),
        ("Opponent Offset (ms)", 2, "Adjust the start of the opponent vocal track by this many milliseconds, ON TOP OF the instrumental offset."),
        ("Instrumental Offset (ms)", 0, "Adjust the start of the instrumental track by this many milliseconds."),
    ];
    for (label, i, tip) in rows {
        let mut v = offs[i];
        if number_row(ui, &format!("tb:offsets:o{i}"), label, &mut v, -1e6, 1e6, 1.0, 3, tip) {
            set_offset(ed, i, v);
        }
    }
    end(ed, ui, Toolbox::Offsets, w);
}

/// `SetAudioOffsetCommand`: 0 instrumental, 1 player, 2 opponent.
fn set_offset(ed: &mut ChartEditor, i: usize, v: f64) {
    let m = ed.s.metadata_or_default();
    let vocals_char = match i {
        1 => Some(m.play_data.characters.player.clone()),
        2 => Some(m.play_data.characters.opponent.clone()),
        _ => None,
    };
    ed.s.perform(Command::SetAudioOffset { vocals_char, offset: v, prev: None });
}

fn freeplay(ed: &mut ChartEditor, ui: &mut Ui, dt: f32, audio: &Audio) {
    let Some(w) = begin(ed, ui, Toolbox::Freeplay, "tb:freeplay", "Freeplay", dt) else {
        if !ed.win.freeplay.open && ed.audio_previews[1].playing {
            preview_stop(ed, 1, audio);
        }
        return;
    };
    transport(ed, ui, 1, audio);
    let (x0, y0) = (ui.x, ui.y);
    ui.w = 125.0;
    ui.y = y0 + 135.0 - 88.0;
    let mut v = ed.audio_previews[1].vol[0];
    let (changed, mute, _) = volume_frame(ui, "Instrumental", "tb:freeplay:vol", &mut v, ed.audio_previews[1].mute, None, ["Music Volume", "Mute the music.", ""]);
    if changed {
        ed.audio_previews[1].vol[0] = v;
    }
    if mute {
        ed.audio_previews[1].mute = !ed.audio_previews[1].mute;
    }
    if (changed || mute) && ed.audio_previews[1].playing && ed.audio_previews[1].performing.is_none() {
        preview_volumes(ed, 1, 1.0);
    }
    let view = [x0 + 130.0, y0, 400.0_f32.min(w.rect[0] + w.rect[2] - PAD - x0 - 130.0), 180.0];
    let th = ui.th;
    ui.rect(view, rgb(0x2B2B2B, 1.0));
    ui.border(view, 1.0, th.field_border);
    let spp = ed.audio_previews[1].spp();
    let len_s = tracks(ed)[0].as_ref().map(|t| t.pcm.duration_ms() / 1000.0).unwrap_or(0.0);
    let content_w = (len_s / spp).max(view[2] as f64);
    let hscroll = ed.audio_previews[1].hscroll;
    draw_ticks(ui, view, hscroll, spp, content_w);
    let inst_off = ed.s.instrumental_offset();
    inst_wave(ed);
    {
        // `waveformMusic`: the instrumental and both vocals together.
        let mut waves: Vec<&Wave> = vec![];
        if let Some(wv) = ed.inst_wave.as_ref() {
            waves.push(&wv.1);
        }
        waves.extend(ed.waves.iter().flatten());
        draw_wave(ui, &waves, view, [view[1] + 40.0, 65.0], hscroll, spp, -inst_off / 1000.0);
    }
    // `previewSelectionSprite`: #3EE2F4 at 50 %, top 40, 100 tall.
    let meta = ed.s.metadata_or_default();
    let (ps, pe) = (meta.play_data.preview_start, meta.play_data.preview_end);
    let mut p = std::mem::replace(&mut ed.audio_previews[1], AudioPreview::new(true));
    let (bx0, bx1) = match p.drag_select {
        Some((_, Some((a, b)))) => (a, b),
        _ => ((ps / 1000.0 / spp - hscroll) as f32, (pe / 1000.0 / spp - hscroll) as f32),
    };
    if let Some(r) = clip([view[0] + bx0, view[1] + 40.0, bx1 - bx0, 100.0], view) {
        ui.rect(r, rgb(0x3EE2F4, 0.5));
    }
    let px = view[0] + (p.playhead - hscroll) as f32;
    if px >= view[0] && px <= view[0] + view[2] - 2.0 {
        ui.rect([px, view[1], 2.0, view[3] - 14.0], rgb(0xFF0000, 1.0));
    }
    let bar = [view[0], view[1] + view[3] - 14.0, view[2], 14.0];
    scroll_bar(ui, &mut p, bar, content_w);
    if ui.hot(view) && ui.input.wheel != 0.0 {
        p.hscroll = (p.hscroll - ui.input.wheel as f64 * 40.0).clamp(0.0, (content_w - view[2] as f64).max(0.0));
        ui.input.wheel = 0.0;
    }
    let ticks = [view[0], view[1], view[2], 40.0];
    if ui.click(ticks) {
        p.drag_playhead = true;
    }
    if ui.click([view[0], view[1] + 40.0, view[2], view[3] - 54.0]) {
        p.drag_select = Some((ui.input.mouse.0, None));
    }
    if p.drag_playhead {
        if ui.input.down[0] {
            let x = (ui.input.mouse.0 - view[0]).clamp(0.0, view[2]) as f64 + p.hscroll;
            p.playhead = x;
            p.time_ms = x * p.spp() * 1000.0;
        } else {
            p.drag_playhead = false;
        }
    }
    let mut set: Option<(f64, f64)> = None;
    if let Some((start, sel)) = p.drag_select {
        let mx = ui.input.mouse.0;
        if ui.input.down[0] {
            // `onDragWaveform`: more than 10 px makes a selection.
            let diff = mx - start;
            let sel = if diff.abs() > 10.0 {
                let (a, b) = (start - view[0], mx - view[0]);
                Some(if diff > 0.0 { (a, b) } else { (b, a) })
            } else {
                sel
            };
            p.drag_select = Some((start, sel));
        } else {
            p.drag_select = None;
            if let Some((a, b)) = sel {
                let to_ms = |x: f32| (((x as f64 + p.hscroll) * spp) * 1000.0).floor();
                set = Some((to_ms(a), to_ms(b)));
            }
        }
    }
    ed.audio_previews[1] = p;
    if let Some((a, b)) = set {
        ed.s.perform(Command::SetFreeplayPreview { start: a, end: b, prev: None });
    }
    ui.x = x0;
    ui.y = y0 + 185.0;
    ui.w = w.rect[2] - PAD * 2.0;
    ui.label_w = ui.w - 160.0;
    ui.label_right = false;
    let mut start = ps;
    if number_row(ui, "tb:freeplay:start", "Preview Start Time (ms)", &mut start, 0.0, 1e9, 100.0, 0, "Adjust the start of the Freeplay instrumental preview.") {
        ed.s.perform(Command::SetFreeplayPreview { start, end: pe, prev: None });
    }
    let mut end_ms = pe;
    if number_row(ui, "tb:freeplay:end", "Preview End Time (ms)", &mut end_ms, 0.0, 1e9, 100.0, 0, "Adjust the end of the Freeplay instrumental preview.") {
        ed.s.perform(Command::SetFreeplayPreview { start: ps, end: end_ms, prev: None });
    }
    let tw = ui.measure_sized("Test Preview", BUTTON_SIZE) + 24.0;
    let r = [ui.x + ui.w - tw, ui.y, tw, ROW - 2.0];
    if ui.button_at(r, "Test Preview", true) {
        // `performPreview`.
        let ps = ed.s.metadata_or_default().play_data.preview_start;
        ed.audio_previews[1].time_ms = ps;
        preview_play(ed, 1, audio);
        ed.audio_previews[1].performing = Some((0.0, None));
        preview_volumes(ed, 1, FADE_IN_START_VOLUME);
    }
    ui.y += ROW + 3.0;
    end(ed, ui, Toolbox::Freeplay, w);
}

// ----------------------------------------------------------------------
// Notes (`ChartEditorNoteDataToolbox`, `note-data.xml`)
// ----------------------------------------------------------------------

/// The kind's params with their default values (`NoteKind.params`).
fn default_params(ed: &ChartEditor, kind: &str) -> Vec<NoteParamData> {
    let Some((_, _, Value::Array(params))) = ed.note_kinds.iter().find(|(id, _, _)| id == kind) else { return vec![] };
    params
        .iter()
        .filter_map(|p| {
            let name = p.get("name")?.as_str()?.to_owned();
            let value = p.get("data").and_then(|d| d.get("defaultValue")).cloned().unwrap_or(Value::Null);
            Some(NoteParamData { name, value })
        })
        .collect()
}

fn note_data(ed: &mut ChartEditor, ui: &mut Ui, dt: f32) {
    let Some(mut w) = begin(ed, ui, Toolbox::NoteData, "tb:noteData", "Notes", dt) else { return };
    ui.label_w = 100.0;
    ui.label_right = true;
    // '' Default, the kinds, then '~CUSTOM~' Custom.
    let mut ids: Vec<String> = vec![String::new()];
    let mut labels: Vec<String> = vec!["Default".into()];
    for (id, name, _) in &ed.note_kinds {
        ids.push(id.clone());
        labels.push(if name.is_empty() { id.clone() } else { name.clone() });
    }
    ids.push("~CUSTOM~".into());
    labels.push("Custom".into());
    let cur = ed.s.note_kind_to_place.clone().unwrap_or_default();
    let known = ids[..ids.len() - 1].contains(&cur);
    let sel = if known { ids.iter().position(|i| *i == cur) } else { Some(ids.len() - 1) };
    let mut changed = false;
    if let Some(r) = ui.field_row("Note Kind") {
        if let Some(i) = ui.dropdown_at("tb:noteData:kind", r, &labels, sel, 300.0) {
            let id = ids[i].clone();
            if id == "~CUSTOM~" {
                ed.s.note_kind_to_place = Some(ed.custom_kind.clone()).filter(|c| !c.is_empty());
                ed.s.note_params_to_place.clear();
            } else {
                ed.s.note_kind_to_place = (!id.is_empty()).then_some(id.clone());
                ed.s.note_params_to_place = default_params(ed, &id);
            }
            changed = true;
        }
    }
    let custom = !known || sel == Some(ids.len() - 1);
    if custom && !ed.s.note_kind_to_place.as_ref().is_some_and(|k| ids.contains(k)) {
        let k = ed.s.note_kind_to_place.clone().unwrap_or_default();
        if let Some(v) = text_row(ui, "tb:noteData:custom", "Custom Note Type", &k, "Kind...", "") {
            ed.custom_kind = v.clone();
            ed.s.note_kind_to_place = (!v.is_empty()).then_some(v);
            changed = true;
        }
    }
    // The kind's params.
    let schema = ed.note_kinds.iter().find(|(id, _, _)| Some(id.as_str()) == ed.s.note_kind_to_place.as_deref()).map(|(_, _, p)| p.clone());
    if let Some(Value::Array(params)) = schema {
        for (pi, p) in params.iter().enumerate() {
            let name = p.get("name").and_then(|n| n.as_str()).unwrap_or("").to_owned();
            let desc = p.get("description").and_then(|n| n.as_str()).unwrap_or(&name).to_owned();
            let ty = p.get("type").and_then(|n| n.as_str()).unwrap_or("String").to_lowercase();
            let data = p.get("data").cloned().unwrap_or(Value::Null);
            let slot = match ed.s.note_params_to_place.iter().position(|x| x.name == name) {
                Some(i) => i,
                None => {
                    ed.s.note_params_to_place.push(NoteParamData { name: name.clone(), value: data.get("defaultValue").cloned().unwrap_or(Value::Null) });
                    ed.s.note_params_to_place.len() - 1
                }
            };
            let val = ed.s.note_params_to_place[slot].value.clone();
            let id = format!("tb:noteData:p{pi}");
            let n = |k: &str, d: f64| data.get(k).and_then(|x| x.as_f64()).unwrap_or(d);
            let new = match ty.as_str() {
                "int" | "float" => {
                    let mut v = val.as_f64().unwrap_or(0.0);
                    let prec = if ty == "int" { 0 } else { n("precision", 2.0) as usize };
                    number_row(ui, &id, &desc, &mut v, n("min", -1e9), n("max", 1e9), n("step", 1.0), prec, "").then(|| if ty == "int" { Value::from(v as i64) } else { Value::from(v) })
                }
                _ => {
                    let s = val.as_str().map(str::to_owned).unwrap_or_else(|| if val.is_null() { String::new() } else { val.to_string() });
                    text_row(ui, &id, &desc, &s, "", "").map(Value::from)
                }
            };
            if let Some(v) = new {
                ed.s.note_params_to_place[slot].value = v;
                changed = true;
            }
        }
    }
    if changed {
        ed.s.apply_note_kind_to_selection();
    }
    fit_height(ui, &mut w, 100.0);
    end(ed, ui, Toolbox::NoteData, w);
}

// ----------------------------------------------------------------------
// Events (`ChartEditorEventDataToolbox`, `event-data.xml`)
// ----------------------------------------------------------------------

fn event_data(ed: &mut ChartEditor, ui: &mut Ui, dt: f32) {
    let Some(mut w) = begin(ed, ui, Toolbox::EventData, "tb:eventData", "Events", dt) else { return };
    ui.label_w = 100.0;
    ui.label_right = false;
    let ids: Vec<String> = ed.schemas.iter().map(|s| s.id.clone()).collect();
    let labels: Vec<String> = ed.schemas.iter().map(|s| s.title.clone()).collect();
    let cur = ed.s.event_kind_to_place.clone();
    let sel = ids.iter().position(|i| *i == cur);
    let mut changed = false;
    if let Some(r) = ui.field_row("Event Type") {
        let text = sel.map(|i| labels[i].clone()).unwrap_or_else(|| cur.clone());
        if let Some(i) = ui.dropdown_text_at("tb:eventData:kind", r, &text, &labels, sel, 300.0) {
            if ids[i] != cur {
                ed.s.event_kind_to_place = ids[i].clone();
                ed.s.event_data_to_place = ed.schema_defaults(&ids[i]);
                changed = true;
            }
        }
    }
    ui.begin_frame("Event Data");
    let kind = ed.s.event_kind_to_place.clone();
    let mut has_ease = false;
    if let Some(schema) = ed.schema(&kind).cloned() {
        for f in &schema.fields {
            changed |= event_field(ed, ui, f);
        }
        has_ease = schema.flat().iter().any(|f| f.ty == FieldType::Enum && (f.name == "ease" || f.name == "easeDir"));
    }
    if has_ease {
        ease_preview(ed, ui);
    }
    ui.end_frame();
    if changed {
        ed.s.apply_event_data_to_selection();
    }
    fit_height(ui, &mut w, 200.0);
    end(ed, ui, Toolbox::EventData, w);
}

/// One schema field: a label at 50 % and its input (`buildEventDataFormFromSchema`).
fn event_field(ed: &mut ChartEditor, ui: &mut Ui, f: &Field) -> bool {
    let id = format!("tb:eventData:f:{}", f.name);
    let cur = ed.s.event_data_to_place.get(&f.name).cloned().unwrap_or_else(|| f.default.clone());
    if f.ty == FieldType::Frame {
        ui.begin_frame(&f.title);
        let mut changed = false;
        for c in &f.children {
            changed |= event_field(ed, ui, c);
        }
        ui.end_frame();
        return changed;
    }
    let th = ui.th;
    let half = (ui.w / 2.0).floor();
    let saved = ui.label_w;
    ui.label_w = half;
    let Some(r) = ui.field_row(&f.title) else {
        ui.label_w = saved;
        return false;
    };
    ui.label_w = saved;
    let units_w = if f.units.is_empty() { 0.0 } else { ui.measure_sized(&f.units, BUTTON_SIZE) + 6.0 };
    let ir = [r[0], r[1], r[2] - units_w, r[3]];
    if !f.units.is_empty() {
        ui.text_sized(ir[0] + ir[2] + 4.0, r[1] + (r[3] - BUTTON_SIZE * 1.2) / 2.0, BUTTON_SIZE, &f.units, th.text);
    }
    let new: Option<Value> = match f.ty {
        FieldType::Integer | FieldType::Float => {
            let mut v = cur.as_f64().or_else(|| cur.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0);
            let int = f.ty == FieldType::Integer;
            let step = f.step.unwrap_or(if int { 1.0 } else { 0.1 });
            let prec = if int { 0 } else { 3 };
            ui.stepper_at(&id, ir, &mut v, f.min.unwrap_or(-1e9), f.max.unwrap_or(1e9), step, prec)
                .then(|| if int { Value::from(v.round() as i64) } else { Value::from(v) })
        }
        FieldType::Bool => {
            let mut b = cur.as_bool().unwrap_or(false);
            ui.checkbox_at(ir, "", &mut b, true).then(|| Value::from(b))
        }
        FieldType::Enum => {
            // Sorted by text.
            let mut keys = f.keys.clone();
            keys.sort_by(|a, b| a.0.cmp(&b.0));
            let items: Vec<String> = keys.iter().map(|k| k.0.clone()).collect();
            let sel = keys.iter().position(|k| values_eq(&k.1, &cur));
            let dr = [ir[0], ir[1], ir[2].min(150.0), ir[3]];
            ui.dropdown_at(&id, dr, &items, sel, 150.0).map(|i| keys[i].1.clone())
        }
        FieldType::String => {
            let s = cur.as_str().map(str::to_owned).unwrap_or_else(|| if cur.is_null() { String::new() } else { cur.to_string() });
            ui.edit_box(&id, ir, &s, "").0.map(Value::from)
        }
        FieldType::Frame => None,
    };
    match new {
        Some(v) => {
            ed.s.event_data_to_place.insert(f.name.clone(), v);
            true
        }
        None => false,
    }
}

/// Enum values compare loosely (`0` and `0.0`).
fn values_eq(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

/// `updateEasePreview`: the ease's graph (`SongEventHelper.getEaseBitmap`)
/// and a dot running along it (30 frames at 1/30 s, then 0.15 s still).
fn ease_preview(ed: &ChartEditor, ui: &mut Ui) {
    let get = |k: &str| ed.s.event_data_to_place.get(k).and_then(|v| v.as_str()).map(str::to_owned);
    let ease = get("ease").unwrap_or_else(|| "linear".into());
    let dir = get("easeDir").unwrap_or_else(|| "In".into());
    if ease.to_lowercase().contains("classic") {
        return;
    }
    let mut key = format!("{ease}{dir}");
    if matches!(key.as_str(), "linearIn" | "linearInOut" | "linearOut") {
        key = "linear".into();
    }
    let instant = ease.eq_ignore_ascii_case("instant");
    if !instant && !funkin_core::camera::ease_exists(&key) {
        return;
    }
    let f = |t: f64| if instant { 1.0 } else { funkin_core::camera::ease(&key, t) };
    // `getEaseRange` over the canvas.
    const N: usize = 100;
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for i in 0..N {
        let v = f(i as f64 / (N - 1) as f64);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let y_of = |v: f64| -> f32 {
        let span = hi - lo;
        let n = if span > 0.0 { (v - lo) / span } else { v };
        ((1.0 - n.clamp(0.0, 1.0)) * (N - 1) as f64) as f32
    };
    let bg = rgb(0x202223, 1.0);
    let g = [ui.x, ui.y + 4.0, 100.0, 100.0];
    ui.rect(g, bg);
    if !instant {
        for v in [1.0, 0.0] {
            ui.rect([g[0], g[1] + y_of(v) - 1.0, 100.0, 2.0], rgb(0x404040, 1.0));
        }
        let mut last: Option<f32> = None;
        for i in 0..N {
            let y = y_of(f(i as f64 / (N - 1) as f64));
            let (a, b) = match last {
                Some(l) => (y.min(l), y.max(l)),
                None => (y, y),
            };
            ui.rect([g[0] + i as f32 - 1.0, g[1] + a - 1.0, 2.0, b - a + 2.0], rgb(0xFFFFFF, 1.0));
            last = Some(y);
        }
    }
    // The dot strip.
    let d = [g[0] + 104.0, g[1], 16.0, 100.0];
    ui.rect(d, bg);
    // 30 frames at 30 fps, then a 0.15 s hold.
    let cycle = 1.0 + 0.15;
    let t = ui.st.time % cycle;
    let frame = ((t * 30.0).floor() as usize).min(29);
    let v = f(frame as f64 / 29.0);
    ui.disc(d[0] + 8.0, d[1] + y_of(v), 3.0, rgb(0xFFFFFF, 1.0));
    ui.y += 108.0;
}

// ----------------------------------------------------------------------
// Playtest Properties (`playtest-properties.xml`) and the previews
// ----------------------------------------------------------------------

fn playtest(ed: &mut ChartEditor, ui: &mut Ui, dt: f32) {
    let Some(mut w) = begin(ed, ui, Toolbox::Playtest, "tb:playtest", "Playtest Properties", dt) else { return };
    let rows: [(&str, &str, usize); 6] = [
        ("Practice mode", "Whether or not you die/game over when you lose all health", 0),
        ("Bot Play mode", "Whether or not the computer plays the chart for you", 1),
        ("Show Results", "Whether or not the results screen is shown after the song finishes", 2),
        ("Start at Current time", "Starts the song at current time from the chart editor when playtesting", 3),
        ("Enable Song Scripts", "Enable .hxc scripts tied to the given song", 4),
        ("Use Editor Audio Settings", "Makes the playtest audio use the same volumes as the audio settings", 5),
    ];
    let mut save = false;
    for (label, tip, i) in rows {
        let v = match i {
            0 => &mut ed.pt_practice,
            1 => &mut ed.pt_botplay,
            2 => &mut ed.pt_results,
            3 => &mut ed.pt_start_time,
            4 => &mut ed.pt_scripts,
            _ => &mut ed.pt_audio,
        };
        let r = [ui.x, ui.y, ui.w, ROW];
        ui.tooltip(r, tip);
        if ui.checkbox(label, v) && matches!(i, 2 | 3 | 5) {
            save = true;
        }
    }
    if save {
        ed.save_prefs();
    }
    fit_height(ui, &mut w, 200.0);
    end(ed, ui, Toolbox::Playtest, w);
}

/// Player / Opponent Preview: the character (`CharacterPlayer`), drawn by `draw.rs`.
fn preview(ed: &mut ChartEditor, ui: &mut Ui, dt: f32, i: usize) {
    let (t, id, title) = if i == 0 { (Toolbox::PlayerPreview, "tb:playerPreview", "Player Preview") } else { (Toolbox::OpponentPreview, "tb:opponentPreview", "Opponent Preview") };
    let Some(w) = begin(ed, ui, t, id, title, dt) else { return };
    let r = w.rect;
    let area = [r[0] + 10.0, r[1] + TITLE_H + 10.0, r[2] - 20.0, r[3] - TITLE_H - 20.0];
    ui.custom(if i == 0 { super::draw::CUSTOM_PREVIEW_PLAYER } else { super::draw::CUSTOM_PREVIEW_OPPONENT }, area);
    if ed.previews[i].is_none() {
        let th = ui.th;
        ui.text_sized(area[0], area[1], BUTTON_SIZE, "(no character)", th.dim);
    }
    end(ed, ui, t, w);
}
