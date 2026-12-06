//! The chart editor's model: song data, selection, undo/redo and the editing
//! operations, with no rendering or audio.
//!
//! Ported from `funkin/ui/debug/charting/ChartEditorState.hx` (its data
//! accessors, `performCommand` / `undoLastCommand` / `redoLastCommand`,
//! difficulty management and time conversions), `commands/*.hx` and
//! `funkin/data/song/SongDataUtils.hx` / `SongNoteDataUtils.hx`.
//!
//! Notes and events are plain values here: a selection holds copies, and an
//! item is found in the chart by equality (`SongNoteData.op_equals`), as the
//! original's `subtractNotes` does.

pub mod commands;
pub mod util;

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::conductor::Conductor;
use crate::constants::*;
use crate::song::fnfc::{editor_instrumental_id, sorted_variations, ChartFile};
use crate::song::*;

pub use commands::Command;

/// `ChartEditorState.GRID_SIZE`: pixels per step and per column.
pub const GRID_SIZE: f64 = 40.0;
/// `STRUMLINE_SIZE`.
pub const STRUMLINE_SIZE: i32 = 4;
/// The event column (after the 8 note columns).
pub const EVENT_COLUMN: i32 = STRUMLINE_SIZE * 2;
/// `SNAP_QUANTS`.
pub const SNAP_QUANTS: [i32; 11] = [4, 8, 12, 16, 20, 24, 32, 48, 64, 96, 192];
/// `BASE_QUANT`, `BASE_QUANT_INDEX`.
pub const BASE_QUANT: i32 = 16;
pub const BASE_QUANT_INDEX: usize = 3;

/// A sound effect the editor asks the frontend to play (`chartingSounds/<name>`).
pub type Sfx = &'static str;

/// `ChartEditorNotificationHandler` levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLevel {
    Success,
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct Notice {
    pub level: NoticeLevel,
    pub title: String,
    pub body: String,
}

/// `SongClipboardItems`: what the editor puts on the clipboard (as JSON).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipboardItems {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid: Option<bool>,
    pub notes: Vec<SongNoteData>,
    pub events: Vec<SongEventData>,
}

impl ClipboardItems {
    /// `writeItemsToClipboard`'s text.
    pub fn to_json(&self) -> String {
        to_json_pretty(self)
    }
    /// `readItemsFromClipboard`: `None` if the text isn't editor clipboard data.
    pub fn from_json(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

pub struct EditorState {
    /// Every variation's metadata and chart, plus the audio (`songMetadata`,
    /// `songChartData`, `audioInstTrackData`, `audioVocalTrackData`).
    pub song: ChartFile,
    pub selected_variation: String,
    pub selected_difficulty: String,
    pub note_selection: Vec<SongNoteData>,
    pub event_selection: Vec<SongEventData>,
    pub undo_history: Vec<Command>,
    pub redo_history: Vec<Command>,
    pub conductor: Conductor,
    /// `songLengthInMs` (the instrumental's length plus its offset).
    song_length_ms: f64,
    pub snap_index: usize,
    pub note_kind_to_place: Option<String>,
    pub note_params_to_place: Vec<NoteParamData>,
    pub event_kind_to_place: String,
    pub event_data_to_place: Map<String, Value>,
    /// `stackedNoteThreshold` (steps; 0 means exact).
    pub stacked_note_threshold: f64,
    /// `saveDataDirty`.
    pub dirty: bool,
    /// Sounds and notifications for the frontend.
    pub sfx: Vec<Sfx>,
    pub notices: Vec<Notice>,
    /// The first schema field of each event kind (`getSchema().getFirstField().name`),
    /// for `valueAsStruct` when an event is selected.
    pub event_default_keys: BTreeMap<String, String>,
    /// Something the frontend caches (note display, minimap) changed.
    pub display_version: u64,
    /// The variation (and so the audio) changed.
    pub audio_version: u64,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new(ChartFile::default())
    }
}

pub fn new_metadata(variation: &str) -> SongMetadata {
    // `new SongMetadata('Default Song Name', DEFAULT_ARTIST, DEFAULT_CHARTER, variation)`.
    SongMetadata {
        version: SONG_METADATA_VERSION.to_owned(),
        song_name: "Default Song Name".into(),
        artist: "Unknown".into(),
        charter: None,
        divisions: Some(DEFAULT_DIVISIONS),
        looped: false,
        offsets: Some(SongOffsets::default()),
        play_data: SongPlayData {
            song_variations: vec![],
            difficulties: vec![],
            characters: SongCharacterData {
                player: String::new(),
                girlfriend: String::new(),
                opponent: String::new(),
                instrumental: String::new(),
                alt_instrumentals: vec![],
                opponent_vocals: None,
                player_vocals: None,
            },
            stage: DEFAULT_STAGE.into(),
            note_style: DEFAULT_NOTE_STYLE.into(),
            ratings: [(DEFAULT_DIFFICULTY.to_owned(), 0)].into_iter().collect(),
            album: None,
            discord_rpc_image: None,
            sticker_pack: None,
            preview_start: DEFAULT_PREVIEW_START_TIME,
            preview_end: DEFAULT_PREVIEW_END_TIME,
        },
        generated_by: default_generated_by(),
        time_format: SongTimeFormat::Milliseconds,
        time_changes: vec![SongTimeChange::new(0.0, DEFAULT_BPM)],
        variation: variation.to_owned(),
    }
}

fn new_chart(variation: &str) -> SongChartData {
    SongChartData {
        version: SONG_CHART_DATA_VERSION.to_owned(),
        scroll_speed: [(DEFAULT_DIFFICULTY.to_owned(), 1.0)].into_iter().collect(),
        events: vec![],
        notes: [(DEFAULT_DIFFICULTY.to_owned(), vec![])].into_iter().collect(),
        generated_by: default_generated_by(),
        variation: variation.to_owned(),
    }
}

impl EditorState {
    pub fn new(song: ChartFile) -> Self {
        let mut s = Self {
            song,
            selected_variation: DEFAULT_VARIATION.into(),
            selected_difficulty: DEFAULT_DIFFICULTY.into(),
            note_selection: vec![],
            event_selection: vec![],
            undo_history: vec![],
            redo_history: vec![],
            conductor: Conductor::new(),
            song_length_ms: 0.0,
            snap_index: BASE_QUANT_INDEX,
            note_kind_to_place: None,
            note_params_to_place: vec![],
            event_kind_to_place: "FocusCamera".into(),
            event_data_to_place: Map::new(),
            stacked_note_threshold: 0.0,
            dirty: false,
            sfx: vec![],
            notices: vec![],
            event_default_keys: BTreeMap::new(),
            display_version: 0,
            audio_version: 0,
        };
        s.after_load();
        s
    }

    /// A brand new song (`New Chart`): one variation, one difficulty.
    pub fn new_song(song_id: &str) -> Self {
        let mut file = ChartFile { song_id: song_id.to_owned(), ..Default::default() };
        let mut meta = new_metadata(DEFAULT_VARIATION);
        meta.play_data.difficulties = vec![DEFAULT_DIFFICULTY.into()];
        meta.play_data.characters.player = DEFAULT_CHARACTER.into();
        meta.play_data.characters.opponent = "dad".into();
        meta.play_data.characters.girlfriend = "gf".into();
        file.metadata.insert(DEFAULT_VARIATION.into(), meta);
        file.charts.insert(DEFAULT_VARIATION.into(), new_chart(DEFAULT_VARIATION));
        Self::new(file)
    }

    /// Port of `ChartEditorImportExportHandler.loadSong`'s state reset, run after
    /// replacing [`Self::song`].
    pub fn after_load(&mut self) {
        if !self.song.metadata.contains_key(&self.selected_variation) {
            self.selected_variation = DEFAULT_VARIATION.into();
        }
        if !self.available_difficulties().contains(&self.selected_difficulty) {
            self.selected_difficulty = self.available_difficulties().first().cloned().unwrap_or_else(|| DEFAULT_DIFFICULTY.into());
        }
        // Stacked notes are reported, not fixed.
        let mut warnings = vec![];
        for (variation, chart) in &self.song.charts {
            let Some(meta) = self.song.metadata.get(variation) else { continue };
            let mut count = 0;
            let mut diffs = vec![];
            for (diff, notes) in &chart.notes {
                if !meta.play_data.difficulties.contains(diff) {
                    continue;
                }
                let n = util::list_stacked_notes(notes, 0.0, false, None, &self.conductor).len();
                if n > 0 {
                    diffs.push(util::title_case(diff));
                    count += n;
                }
            }
            if count > 0 {
                diffs.sort();
                warnings.push(format!(
                        "Found {count} stacked note(s) in '{}' variation, on {} difficult{}.",
                        util::title_case(variation),
                        diffs.join(", "),
                        if diffs.len() > 1 { "ies" } else { "y" }
                ));
            }
        }
        for w in warnings {
            self.notice(NoticeLevel::Warning, "Stacked Notes Detected", &w);
        }
        self.sort_chart_data();
        self.note_selection.clear();
        self.event_selection.clear();
        self.undo_history.clear();
        self.redo_history.clear();
        self.remap();
        self.display_version += 1;
        self.audio_version += 1;
    }

    pub fn notice(&mut self, level: NoticeLevel, title: &str, body: &str) {
        self.notices.push(Notice { level, title: title.into(), body: body.into() });
    }

    // ------------------------------------------------------------------
    // Data accessors (`currentSongMetadata` & co.)
    // ------------------------------------------------------------------

    /// `availableVariations`: `default` first, then alphabetically.
    pub fn available_variations(&self) -> Vec<String> {
        sorted_variations(self.song.metadata.keys())
    }

    pub fn difficulties_of(&self, variation: &str) -> Vec<String> {
        self.song
            .metadata
            .get(variation)
            .map(|m| m.play_data.difficulties.clone())
            .unwrap_or_else(|| vec![DEFAULT_DIFFICULTY.into()])
    }

    /// `availableDifficulties`.
    pub fn available_difficulties(&self) -> Vec<String> {
        self.difficulties_of(&self.selected_variation)
    }

    /// `allDifficulties`: `<difficulty>-<variation>` for every variation.
    pub fn all_difficulties(&self) -> Vec<String> {
        self.available_variations()
            .iter()
            .flat_map(|v| self.difficulties_of(v).into_iter().map(move |d| format!("{d}-{v}")))
            .collect()
    }

    pub fn metadata(&self) -> Option<&SongMetadata> {
        self.song.metadata.get(&self.selected_variation)
    }

    /// `currentSongMetadata` (created if the variation has none).
    pub fn metadata_mut(&mut self) -> &mut SongMetadata {
        let v = self.selected_variation.clone();
        self.song.metadata.entry(v.clone()).or_insert_with(|| new_metadata(&v))
    }

    /// A copy of the current metadata (or a blank one).
    pub fn metadata_or_default(&self) -> SongMetadata {
        self.metadata().cloned().unwrap_or_else(|| new_metadata(&self.selected_variation))
    }

    pub fn chart(&self) -> Option<&SongChartData> {
        self.song.charts.get(&self.selected_variation)
    }

    /// `currentSongChartData` (created if the variation has none).
    pub fn chart_mut(&mut self) -> &mut SongChartData {
        let v = self.selected_variation.clone();
        self.song.charts.entry(v.clone()).or_insert_with(|| new_chart(&v))
    }

    /// `currentSongChartNoteData`.
    pub fn notes(&self) -> &[SongNoteData] {
        self.chart().and_then(|c| c.notes.get(&self.selected_difficulty)).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn notes_mut(&mut self) -> &mut Vec<SongNoteData> {
        let d = self.selected_difficulty.clone();
        self.chart_mut().notes.entry(d).or_default()
    }

    /// `currentSongChartEventData` (shared by every difficulty of the variation).
    pub fn events(&self) -> &[SongEventData] {
        self.chart().map(|c| c.events.as_slice()).unwrap_or(&[])
    }

    pub fn events_mut(&mut self) -> &mut Vec<SongEventData> {
        &mut self.chart_mut().events
    }

    /// `currentSongChartScrollSpeed`.
    pub fn scroll_speed(&self) -> f64 {
        self.chart().and_then(|c| c.scroll_speed.get(&self.selected_difficulty).copied()).unwrap_or(1.0)
    }

    pub fn set_scroll_speed(&mut self, v: f64) {
        let d = self.selected_difficulty.clone();
        self.chart_mut().scroll_speed.insert(d, v);
        self.dirty = true;
    }

    /// `currentSongChartDifficultyRating`.
    pub fn difficulty_rating(&self) -> i32 {
        self.metadata().and_then(|m| m.play_data.ratings.get(&self.selected_difficulty).copied()).unwrap_or(0)
    }

    pub fn set_difficulty_rating(&mut self, v: i32) {
        let d = self.selected_difficulty.clone();
        self.metadata_mut().play_data.ratings.insert(d, v);
        self.dirty = true;
    }

    /// `currentSongNoteStyle` (`funkin` when unset).
    pub fn note_style(&self) -> String {
        match self.metadata().map(|m| m.play_data.note_style.as_str()) {
            None | Some("") | Some("item") => DEFAULT_NOTE_STYLE.into(),
            Some(s) => s.into(),
        }
    }

    /// `currentInstrumentalId`.
    pub fn instrumental_id(&self) -> String {
        self.metadata().map(|m| editor_instrumental_id(m, &self.selected_variation)).unwrap_or_default()
    }

    /// `currentInstrumentalOffset`.
    pub fn instrumental_offset(&self) -> f64 {
        self.metadata().and_then(|m| m.offsets.as_ref()).map(|o| o.instrumental).unwrap_or(0.0)
    }

    pub fn song_id(&self) -> &str {
        &self.song.song_id
    }

    /// `getDefaultSongId`: the song name in kebab case.
    pub fn default_song_id(&self) -> String {
        let name = self.metadata().map(|m| m.song_name.clone()).unwrap_or_default();
        let id = util::kebab_case(&name);
        if id.is_empty() {
            "new-song".into()
        } else {
            id
        }
    }

    // ------------------------------------------------------------------
    // Time
    // ------------------------------------------------------------------

    /// `Conductor.mapTimeChanges(currentSongMetadata.timeChanges)` plus the offset.
    pub fn remap(&mut self) {
        let tcs = self.metadata().map(|m| m.time_changes.clone()).unwrap_or_default();
        let tcs = if tcs.is_empty() { vec![SongTimeChange::new(0.0, DEFAULT_BPM)] } else { tcs };
        self.conductor.instrumental_offset = self.instrumental_offset();
        self.conductor.map_time_changes(&tcs);
    }

    /// `songLengthInMs` (1000 when no audio is loaded).
    pub fn song_length_ms(&self) -> f64 {
        if self.song_length_ms <= 0.0 {
            1000.0
        } else {
            self.song_length_ms
        }
    }

    /// `set_songLengthInMs` + `updateGridHeight`: notes and events past the end are dropped.
    pub fn set_song_length_ms(&mut self, ms: f64) {
        self.song_length_ms = ms;
        let cutoff = self.conductor.step_time_in_ms(self.song_length_in_steps() - 0.1);
        let notes_before = self.notes().len();
        let events_before = self.events().len();
        self.notes_mut().retain(|n| n.time >= 0.0 && n.time <= cutoff);
        self.events_mut().retain(|e| e.time >= 0.0 && e.time <= cutoff);
        if self.notes().len() != notes_before || self.events().len() != events_before {
            log::info!("chart editor: dropped items past the end of the song");
        }
        self.display_version += 1;
    }

    pub fn song_length_in_steps(&self) -> f64 {
        self.conductor.time_in_steps(self.song_length_ms())
    }

    pub fn song_length_in_pixels(&self) -> f64 {
        (self.song_length_in_steps() * GRID_SIZE).floor()
    }

    pub fn snap_quant(&self) -> i32 {
        SNAP_QUANTS[self.snap_index]
    }

    /// `noteSnapRatio`: the snap size in steps.
    pub fn snap_ratio(&self) -> f64 {
        BASE_QUANT as f64 / (self.snap_quant() as f64 * 4.0 / self.conductor.time_signature_denominator() as f64)
    }

    pub fn snap_step(&self, step: f64) -> f64 {
        let r = self.snap_ratio();
        (step / r).floor() * r
    }

    /// Snap a time in ms down to the grid.
    pub fn snap_ms(&self, ms: f64) -> f64 {
        self.conductor.step_time_in_ms(self.snap_step(self.conductor.time_in_steps(ms)))
    }

    pub fn change_snap(&mut self, delta: i32) {
        let n = SNAP_QUANTS.len() as i32;
        self.snap_index = (self.snap_index as i32 + delta).rem_euclid(n) as usize;
    }

    pub fn note_step_time(&self, n: &SongNoteData) -> f64 {
        self.conductor.time_in_steps(n.time)
    }

    /// `getStepLength`.
    pub fn note_step_length(&self, n: &SongNoteData) -> f64 {
        if n.length <= 0.0 {
            0.0
        } else {
            self.conductor.time_in_steps(n.time + n.length) - self.note_step_time(n)
        }
    }

    /// The latest time an item can be moved to (`getStepTimeInMs(songLengthInSteps - noteSnapRatio)`).
    pub fn max_item_time(&self) -> f64 {
        self.conductor.step_time_in_ms(self.song_length_in_steps() - self.snap_ratio())
    }

    // ------------------------------------------------------------------
    // Commands
    // ------------------------------------------------------------------

    /// Port of `performCommand`.
    pub fn perform(&mut self, mut command: Command) {
        self.perform_inner(&mut command, true);
    }

    fn perform_inner(&mut self, command: &mut Command, purge_redo: bool) {
        command.execute(self);
        if command.should_add_to_history(self) {
            self.undo_history.push(command.clone());
        }
        if purge_redo {
            self.redo_history.clear();
        }
        self.display_version += 1;
    }

    /// Port of `undoLastCommand`.
    pub fn undo(&mut self) {
        if let Some(mut c) = self.undo_history.pop() {
            c.undo(self);
            self.redo_history.push(c);
            self.display_version += 1;
        }
    }

    /// Port of `redoLastCommand`.
    pub fn redo(&mut self) {
        if let Some(mut c) = self.redo_history.pop() {
            self.perform_inner(&mut c, false);
        }
    }

    /// `sortChartData`.
    pub fn sort_chart_data(&mut self) {
        if self.chart().is_none() {
            return;
        }
        self.notes_mut().sort_by(|a, b| a.time.total_cmp(&b.time));
        self.events_mut().sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    pub fn is_note_selected(&self, n: &SongNoteData) -> bool {
        self.note_selection.iter().any(|s| util::note_eq(s, n))
    }

    pub fn is_event_selected(&self, e: &SongEventData) -> bool {
        self.event_selection.contains(e)
    }

    /// Selecting exactly one event or note makes it the thing to place
    /// (`SelectItemsCommand` / `SetItemSelectionCommand`).
    pub(crate) fn adopt_single_selection(&mut self, notes: &[SongNoteData], events: &[SongEventData]) {
        if notes.is_empty() && events.len() == 1 {
            let e = &events[0];
            self.event_kind_to_place = e.event_kind.clone();
            let key = self.event_default_keys.get(&e.event_kind).cloned().unwrap_or_default();
            self.event_data_to_place = e.value_as_struct(&key);
        }
        if events.is_empty() && notes.len() == 1 {
            self.note_kind_to_place = notes[0].kind.clone();
        }
    }

    /// Change the kind (and params) of the selected notes in place (the note data toolbox).
    pub fn apply_note_kind_to_selection(&mut self) {
        if self.note_selection.is_empty() {
            return;
        }
        let kind = self.note_kind_to_place.clone();
        let params = self.note_params_to_place.clone();
        let sel = std::mem::take(&mut self.note_selection);
        let mut new_sel = Vec::with_capacity(sel.len());
        for s in sel {
            let mut n = s.clone();
            n.kind = kind.clone();
            n.params = params.clone();
            if let Some(slot) = self.notes_mut().iter_mut().find(|x| util::note_eq(x, &s)) {
                *slot = n.clone();
            }
            new_sel.push(n);
        }
        self.note_selection = new_sel;
        self.dirty = true;
        self.display_version += 1;
    }

    /// Change the kind and value of the selected events in place (the event data toolbox).
    pub fn apply_event_data_to_selection(&mut self) {
        if self.event_selection.is_empty() {
            return;
        }
        let kind = self.event_kind_to_place.clone();
        let value = Value::Object(self.event_data_to_place.clone());
        let sel = std::mem::take(&mut self.event_selection);
        let mut new_sel = Vec::with_capacity(sel.len());
        for s in sel {
            let mut e = s.clone();
            e.event_kind = kind.clone();
            e.value = value.clone();
            if let Some(slot) = self.events_mut().iter_mut().find(|x| **x == s) {
                *slot = e.clone();
            }
            new_sel.push(e);
        }
        self.event_selection = new_sel;
        self.dirty = true;
        self.display_version += 1;
    }

    // ------------------------------------------------------------------
    // Difficulties and variations
    // ------------------------------------------------------------------

    /// Set the variation and difficulty directly (`set_selectedVariation` /
    /// `set_selectedDifficulty`), clearing the selection.
    pub fn select(&mut self, variation: &str, difficulty: &str) {
        if self.selected_variation != variation {
            self.selected_variation = variation.to_owned();
            self.audio_version += 1;
        }
        self.selected_difficulty = difficulty.to_owned();
        self.note_selection.clear();
        self.event_selection.clear();
        self.remap();
        self.display_version += 1;
    }

    /// Port of `incrementDifficulty`: through the variations' difficulties in order.
    pub fn increment_difficulty(&mut self, change: i32) {
        let all = self.all_difficulties();
        let cur = format!("{}-{}", self.selected_difficulty, self.selected_variation);
        let Some(i) = all.iter().position(|d| *d == cur) else { return };
        let j = i as i32 + change.signum();
        if j < 0 || j >= all.len() as i32 {
            return;
        }
        // Walk the (variation, difficulty) pairs rather than splitting the joined id.
        let pairs: Vec<(String, String)> = self
            .available_variations()
            .into_iter()
            .flat_map(|v| self.difficulties_of(&v).into_iter().map(move |d| (v.clone(), d)))
            .collect();
        let (v, d) = pairs[j as usize].clone();
        self.perform(Command::SwitchDifficulty {
            prev_difficulty: self.selected_difficulty.clone(),
            new_difficulty: d,
            prev_variation: self.selected_variation.clone(),
            new_variation: v,
        });
    }

    /// Port of `createDifficulty`.
    pub fn create_difficulty(&mut self, variation: &str, difficulty: &str, scroll_speed: f64) {
        let Some(meta) = self.song.metadata.get_mut(variation) else { return };
        if !meta.play_data.difficulties.iter().any(|d| d == difficulty) {
            meta.play_data.difficulties.push(difficulty.to_owned());
        }
        let chart = self.song.charts.entry(variation.to_owned()).or_insert_with(|| {
            let mut c = new_chart(variation);
            c.scroll_speed.clear();
            c.notes.clear();
            c
        });
        chart.scroll_speed.insert(difficulty.to_owned(), scroll_speed);
        chart.notes.insert(difficulty.to_owned(), vec![]);
        self.dirty = true;
    }

    /// Port of `cloneDifficulty`.
    pub fn clone_difficulty(&mut self, variation: &str, difficulty: &str, new_variation: &str, new_difficulty: &str, scroll_speed: f64) {
        if !self.song.metadata.contains_key(new_variation) {
            return;
        }
        let notes = self.song.charts.get(variation).and_then(|c| c.notes.get(difficulty)).cloned().unwrap_or_default();
        if notes.is_empty() {
            self.create_difficulty(new_variation, new_difficulty, scroll_speed);
            return;
        }
        self.create_difficulty(new_variation, new_difficulty, scroll_speed);
        if let Some(c) = self.song.charts.get_mut(new_variation) {
            c.notes.insert(new_difficulty.to_owned(), notes);
        }
    }

    /// Port of `removeDifficulty` (not undoable).
    pub fn remove_difficulty(&mut self, variation: &str, difficulty: &str) {
        let Some(meta) = self.song.metadata.get_mut(variation) else { return };
        meta.play_data.difficulties.retain(|d| d != difficulty);
        let empty = meta.play_data.difficulties.is_empty();
        if let Some(c) = self.song.charts.get_mut(variation) {
            c.scroll_speed.remove(difficulty);
            c.notes.remove(difficulty);
        }
        if self.song.metadata.len() > 1 {
            if variation != DEFAULT_VARIATION && empty {
                self.song.metadata.remove(variation);
                self.song.charts.remove(variation);
            }
            if variation == self.selected_variation {
                if let Some(first) = self.available_variations().first().cloned() {
                    self.selected_variation = first;
                    self.audio_version += 1;
                }
            }
        }
        let diffs = self.available_difficulties();
        if self.selected_difficulty == difficulty || !diffs.contains(&self.selected_difficulty) {
            self.selected_difficulty = diffs.first().cloned().unwrap_or_else(|| DEFAULT_DIFFICULTY.into());
        }
        self.refresh_play_data_variations();
        self.note_selection.clear();
        self.event_selection.clear();
        self.remap();
        self.dirty = true;
        self.display_version += 1;
    }

    /// Port of the add-variation dialog's `onSubmit`: a new variation with its own
    /// metadata (copied from the current one, as the dialog's defaults are) and a difficulty.
    pub fn add_variation(&mut self, variation: &str, difficulty: &str, scroll_speed: f64) {
        if variation.is_empty() || self.song.metadata.contains_key(variation) {
            return;
        }
        let mut meta = self.metadata_or_default();
        meta.variation = variation.to_owned();
        meta.play_data.song_variations.clear();
        meta.play_data.difficulties = vec![];
        meta.play_data.ratings = [(difficulty.to_owned(), 0)].into_iter().collect();
        self.song.metadata.insert(variation.to_owned(), meta);
        let mut chart = new_chart(variation);
        chart.scroll_speed.clear();
        chart.notes.clear();
        self.song.charts.insert(variation.to_owned(), chart);
        self.create_difficulty(variation, difficulty, scroll_speed);
        self.refresh_play_data_variations();
    }

    /// Port of the Add Variation dialog's `onSubmit`: new metadata only (no chart,
    /// no difficulties; the characters are `bf`/`gf`/`dad` whatever the dialog says).
    #[allow(clippy::too_many_arguments)]
    pub fn add_variation_metadata(&mut self, variation: &str, name: &str, artist: &str, charter: &str, stage: &str, note_style: &str, album: Option<String>, sticker_pack: Option<String>, bpm: f64) {
        let variation = variation.to_lowercase();
        let mut m = new_metadata(&variation);
        m.song_name = name.to_owned();
        m.artist = artist.to_owned();
        m.charter = Some(charter.to_owned());
        m.divisions = None;
        m.play_data.characters.player = "bf".into();
        m.play_data.characters.girlfriend = "gf".into();
        m.play_data.characters.opponent = "dad".into();
        m.play_data.stage = stage.to_owned();
        m.play_data.note_style = note_style.to_owned();
        m.play_data.album = album;
        m.play_data.sticker_pack = sticker_pack;
        if let Some(tc) = m.time_changes.first_mut() {
            tc.bpm = bpm;
        }
        self.song.metadata.insert(variation, m);
        self.refresh_play_data_variations();
        self.dirty = true;
    }

    /// Port of `refreshPlayDataVariations`: the default metadata lists the other variations.
    pub fn refresh_play_data_variations(&mut self) {
        let others: Vec<String> = self.available_variations().into_iter().filter(|v| v != DEFAULT_VARIATION).collect();
        if let Some(m) = self.song.metadata.get_mut(DEFAULT_VARIATION) {
            m.play_data.song_variations = others;
        }
    }

    /// Before saving (`exportAllSongData`): the selected difficulty is listed in its metadata.
    pub fn prepare_save(&mut self) {
        let d = self.selected_difficulty.clone();
        let m = self.metadata_mut();
        if !m.play_data.difficulties.contains(&d) {
            m.play_data.difficulties.push(d);
        }
    }
}

#[cfg(test)]
mod tests;
