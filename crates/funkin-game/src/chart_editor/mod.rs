//! The chart editor (`funkin.ui.debug.charting.ChartEditorState`).
//!
//! The model (chart data, commands, undo/redo, .fnfc files) lives in
//! `funkin_core::editor`; this is the frontend: the grid, the playhead and
//! playback, mouse and keyboard handling ([`ChartEditor::update`]), drawing
//! ([`draw`]) and an immediate-mode stand-in for the HaxeUI menus, toolboxes
//! and dialogs ([`ui`], [`panels`]).

mod dialogs;
mod draw;
mod panels;
mod toolboxes;
pub mod schemas;
pub mod ui;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use funkin_core::editor::util::{self, swap_column};
use funkin_core::editor::{ClipboardItems, Command, EditorState, NoticeLevel, EVENT_COLUMN, GRID_SIZE, SNAP_QUANTS, STRUMLINE_SIZE};
use funkin_core::song::fnfc::{vocal_key, ChartFile};
use funkin_core::song::{SongEventData, SongMetadata, SongNoteData, SongRegistry};
use winit::keyboard::KeyCode;

use crate::assets::Assets;
use crate::audio::{Audio, Pcm, Track};
use crate::gfx::atlas::Atlas;
use crate::gfx::ttf::TtfFont;
use crate::gfx::{Gfx, TexId};
use crate::health_icon::HealthIcon;
use schemas::{EventSchema, FieldType};
use ui::{inside, Cmd, Input, Mods, UiState, Window};

// Layout (`ChartEditorState`'s constants).
pub const MENU_BAR_HEIGHT: f32 = 32.0;
pub const PLAYBAR_HEIGHT: f32 = 48.0;
pub const NOTE_SELECT_BUTTON_HEIGHT: f32 = 32.0;
pub const GRID_INITIAL_Y_POS: f32 = 68.0;
pub const GRID_TOP_PAD: f32 = 36.0;
pub const GRID_X_POS: f32 = 1280.0 / 2.0 - GRID_SIZE as f32 * 4.0;
pub const NOTE_PREVIEW_X_POS: f32 = 320.0;
pub const NOTE_PREVIEW_Y_POS: f32 = GRID_INITIAL_Y_POS - NOTE_SELECT_BUTTON_HEIGHT + 4.0;
pub const PLAYHEAD_SCROLL_AREA_WIDTH: f32 = 40.0;
pub const PLAYHEAD_HEIGHT: f32 = 5.0;
pub const GRID_SELECTION_BORDER_WIDTH: f32 = 6.0;
pub const DRAG_THRESHOLD: f32 = 16.0;
/// `playbarHeadLayout.y`.
pub const PLAYBAR_HEAD_Y: f32 = 720.0 - PLAYBAR_HEIGHT - 8.0;
pub(crate) const G: f32 = GRID_SIZE as f32;
pub(crate) const COLUMNS: i32 = STRUMLINE_SIZE * 2 + 1;
pub(crate) const GRID_W: f32 = G * COLUMNS as f32;
/// `NOTE_PREVIEW_WIDTH` (`ChartEditorNotePreview`: 5 px a column).
pub(crate) const NOTE_PREVIEW_W: f32 = 5.0 * 9.0;
pub(crate) const NOTE_PREVIEW_H: f32 = 720.0 - NOTE_PREVIEW_Y_POS - (PLAYBAR_HEIGHT + 10.0);
/// `ChartEditorNotificationHandler`: notifications last this long.
const NOTIFICATION_DISMISS_TIME: f32 = 3.0;

/// `LIVE_INPUT_KEYS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveInput {
    None,
    NumberKeys,
    Wasd,
}

impl LiveInput {
    /// The keys for columns 0-7 (player 0-3, opponent 4-7).
    fn keys(self) -> &'static [KeyCode; 8] {
        use KeyCode::*;
        match self {
            LiveInput::NumberKeys => &[Digit5, Digit6, Digit7, Digit8, Digit1, Digit2, Digit3, Digit4],
            LiveInput::Wasd => &[ArrowLeft, ArrowDown, ArrowUp, ArrowRight, KeyA, KeyS, KeyW, KeyD],
            LiveInput::None => &[Digit5, Digit6, Digit7, Digit8, Digit1, Digit2, Digit3, Digit4],
        }
    }
}

/// What the app should do after an editor frame.
pub enum EditorOutcome {
    /// Leave for the main menu.
    Quit,
    /// `testSongInPlayState`.
    Playtest(Box<PlaytestRequest>),
}

pub struct PlaytestRequest {
    pub request: funkin_core::state::PlayRequest,
    pub playtest: crate::play::Playtest,
    pub practice: bool,
    pub botplay: bool,
    pub start_ms: f64,
    /// `playtestShowResults`: finishing the song shows the results screen.
    pub show_results: bool,
}

struct Tracks {
    inst: Option<Arc<Track>>,
    player: Option<Arc<Track>>,
    opponent: Option<Arc<Track>>,
}

/// Frames per [`Wave`] bucket.
const WAVE_BUCKET: usize = 64;

/// `WaveformData` of a vocal track: min/max of channel 0 per bucket.
pub(crate) struct Wave {
    rate: f64,
    buckets: Vec<(f32, f32)>,
}

impl Wave {
    fn new(pcm: &Pcm) -> Self {
        let frames = pcm.frames();
        let mut buckets = Vec::with_capacity(frames / WAVE_BUCKET + 1);
        let mut i = 0;
        while i < frames {
            let end = (i + WAVE_BUCKET).min(frames);
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for f in i..end {
                let v = pcm.samples[f * 2];
                lo = lo.min(v);
                hi = hi.max(v);
            }
            buckets.push((lo, hi));
            i = end;
        }
        Self { rate: pcm.rate as f64 / WAVE_BUCKET as f64, buckets }
    }

    /// Min and max over `[a, b)` seconds.
    pub(crate) fn range(&self, a: f64, b: f64) -> Option<(f32, f32)> {
        let i0 = (a * self.rate).floor().max(0.0) as usize;
        let i1 = ((b * self.rate).floor() as usize).max(i0 + 1).min(self.buckets.len());
        if i0 >= i1 {
            return None;
        }
        Some(self.buckets[i0..i1].iter().fold((0.0f32, 0.0f32), |(lo, hi), &(l, h)| (lo.min(l), hi.max(h))))
    }
}

/// `CharacterPlayer`: a character in a preview toolbox.
pub(crate) struct Preview {
    pub(crate) ch: crate::world::Character,
    id: String,
}

/// `ChartEditorImportExportHandler.BACKUPS_PATH`.
pub(crate) fn backups_dir() -> PathBuf {
    crate::settings::data_dir().join("backups").join("charts")
}

/// `getLatestBackupPath`: the newest file in the backups folder.
pub(crate) fn latest_backup() -> Option<PathBuf> {
    let dir = backups_dir();
    let _ = std::fs::create_dir_all(&dir);
    std::fs::read_dir(&dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// `getLatestBackupInfo`.
pub(crate) fn backup_info(p: &std::path::Path) -> String {
    let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let meta = std::fs::metadata(p).ok();
    let modified = meta
        .and_then(|m| m.modified().ok())
        .map(|t| {
            let secs = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            crate::overlay::format_local_time(secs)
        })
        .unwrap_or_default();
    let size = std::fs::metadata(p).map(|m| m.len() as f64 / 1_000_000.0).unwrap_or(0.0);
    let size = format!("{:.3}", (size * 1000.0).round() / 1000.0);
    let size = size.trim_end_matches('0').trim_end_matches('.');
    format!("Full Name: {name}\nLast Modified: {modified}\nSize: {size} MB")
}

/// `FileUtil.openFolder`.
pub(crate) fn open_folder(p: &std::path::Path) {
    let _ = std::fs::create_dir_all(p);
    #[cfg(windows)]
    let r = std::process::Command::new("explorer").arg(p).spawn();
    #[cfg(not(windows))]
    let r = std::process::Command::new("xdg-open").arg(p).spawn();
    if let Err(e) = r {
        log::warn!("open {}: {e}", p.display());
    }
}

/// `WELCOME_MUSIC_FADE_IN_DELAY` / `WELCOME_MUSIC_FADE_IN_DURATION`.
const WELCOME_MUSIC_FADE_IN_DELAY: f32 = 30.0;
const WELCOME_MUSIC_FADE_IN_DURATION: f32 = 10.0;
/// `Constants.AUTOSAVE_TIMER_DELAY_SEC`.
const AUTOSAVE_TIMER_DELAY_SEC: f32 = 5.0 * 60.0;

/// The toolboxes (`ChartEditorToolboxHandler`): collapsible, non-modal windows.
pub(crate) struct Windows {
    pub difficulty: Window,
    pub metadata: Window,
    pub offsets: Window,
    pub note_data: Window,
    pub event_data: Window,
    pub freeplay: Window,
    pub playtest: Window,
    pub player_preview: Window,
    pub opponent_preview: Window,
}

/// The toolbox ids (`CHART_EDITOR_TOOLBOX_*_LAYOUT`), in Window menu order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Toolbox {
    Difficulty,
    Metadata,
    Offsets,
    NoteData,
    EventData,
    Freeplay,
    Playtest,
    PlayerPreview,
    OpponentPreview,
}

impl Windows {
    pub(crate) fn get(&mut self, t: Toolbox) -> &mut Window {
        match t {
            Toolbox::Difficulty => &mut self.difficulty,
            Toolbox::Metadata => &mut self.metadata,
            Toolbox::Offsets => &mut self.offsets,
            Toolbox::NoteData => &mut self.note_data,
            Toolbox::EventData => &mut self.event_data,
            Toolbox::Freeplay => &mut self.freeplay,
            Toolbox::Playtest => &mut self.playtest,
            Toolbox::PlayerPreview => &mut self.player_preview,
            Toolbox::OpponentPreview => &mut self.opponent_preview,
        }
    }
}

/// A HaxeUI dialog (`ChartEditorDialogHandler`); one is up at a time.
#[derive(Debug, Clone)]
pub(crate) enum DialogKind {
    Welcome,
    /// `openUploadChartDialog` (Ctrl+O, Browse for Chart).
    UploadChart,
    /// `openImportChartDialog`: `legacy`, `osumania` or `stepmania`.
    ImportChart(String),
    UploadInst,
    /// `ChartEditorUploadVocalsDialog`: per character, the label text; whether vocals were cleared.
    UploadVocals { labels: [String; 2], cleared: bool, loaded: bool },
    /// `openSongMetadataDialog`.
    SongMetadata { variation: String, clear: bool, meta: Box<SongMetadata> },
    AddVariation,
    AddDifficulty,
    CloneDifficulty,
    MoveDifficulty,
    Backup,
    /// `openUserGuideDialog`: the selected tab.
    UserGuide(usize),
    About,
    /// A `Dialogs.messageBox` (Yes / No).
    Message(MessageKind),
}

#[derive(Debug, Clone)]
pub(crate) enum MessageKind {
    /// "Leave Editor".
    Leave,
    /// "Remove Difficulty".
    RemoveDifficulty(String, String),
}

pub(crate) struct OpenDialog {
    pub kind: DialogKind,
    pub closable: bool,
    pub win: Window,
}

/// The new-chart wizards (`openCreateSongWizard*`, `openImportChartWizard`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WizardKind {
    BasicOnly,
    ErectOnly,
    BasicErect,
    Import(String),
}

#[derive(Debug, Clone)]
pub(crate) struct Wizard {
    pub kind: WizardKind,
    pub step: u8,
    pub closable: bool,
}

/// The character slots of the icon selector (`CharacterType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CharSlot {
    Player,
    Girlfriend,
    Opponent,
}

/// `ChartEditorCharacterIconSelectorMenu`.
pub(crate) struct IconSelector {
    pub slot: CharSlot,
    pub x: f32,
    pub y: f32,
    pub age: f32,
}

/// A context menu (`ChartEditorContextMenuHandler`) and where it opened.
///
/// (`ChartEditorDefaultContextMenu`, a "Test" placeholder, is never opened
/// by the original, so it isn't here.)
#[derive(Debug, Clone)]
pub(crate) enum ContextTarget {
    Selection,
    Note(SongNoteData),
    HoldNote(SongNoteData),
    Event(SongEventData),
}

/// What the mouse is over on the grid (`handleCursor`'s highlights).
#[derive(Debug, Clone, Default)]
pub(crate) struct Hover {
    pub note: Option<SongNoteData>,
    pub event: Option<SongEventData>,
    pub hold: Option<SongNoteData>,
}

/// The ghost under the cursor (`gridGhostNote` / `gridGhostEvent`).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Ghost {
    Note { data: i32, step: f64 },
    Event { step: f64 },
}

/// A key repeating while held (`TurboKeyHandler`: 0.4 s, then every 0.1 s).
#[derive(Default)]
struct Turbo {
    held: f32,
    last_fire: f32,
}

pub struct ChartEditor {
    pub s: EditorState,
    pub(crate) assets: Assets,
    pub(crate) input: Input,
    pub(crate) ui: UiState,
    pick: Option<(String, usize)>,
    pub(crate) cmds: Vec<Cmd>,
    pub(crate) win: Windows,
    pub(crate) dialog: Option<OpenDialog>,
    pub(crate) wizard: Option<Wizard>,
    /// `Preferences.debugDisplay` is on (the menu bar leaves room for it).
    pub debug_display: bool,

    // View
    pub(crate) scroll_px: f64,
    pub(crate) playhead_px: f64,
    /// `currentScrollEase`: where the view eases to.
    pub(crate) scroll_ease: f64,
    /// `selectionBoxStartPos` (screen).
    selection_box_start: Option<(f32, f32)>,
    /// `dragTargetNote` / `dragTargetEvent`, and the drag so far (steps, columns).
    pub(crate) drag_note: Option<SongNoteData>,
    pub(crate) drag_event: Option<SongEventData>,
    pub(crate) drag_step: f64,
    pub(crate) drag_col: i32,
    /// `currentPlaceNoteData`: the note whose hold is being dragged out.
    pub(crate) place_note: Option<SongNoteData>,
    pub(crate) drag_len: f64,
    /// `scrollAnchorScreenPos`.
    scroll_anchor: Option<(f32, f32)>,
    playhead_area_pressed: bool,
    preview_drag_start: Option<(f32, f32)>,
    /// `playbarHeadDraggingWasPlaying`.
    pub(crate) was_playing: bool,
    pub(crate) playbar_head_dragging: bool,
    /// `playbarButtonPressed`.
    pub(crate) playbar_pressed: Option<&'static str>,
    pub(crate) hover: Hover,
    pub(crate) ghost: Option<Ghost>,
    pub(crate) mouse_over_ui: bool,
    was_over_ui: bool,
    cursor_icon: winit::window::CursorIcon,
    turbo: HashMap<&'static str, Turbo>,
    turbo_fired: Vec<&'static str>,
    /// `currentLiveInputPlaceNoteData`, by column.
    pub(crate) live_held: [Option<SongNoteData>; 8],
    live_len: [f64; 8],
    pub(crate) theme_dark: bool,
    pub(crate) indicators: bool,
    pub(crate) live_input: LiveInput,
    pub(crate) mirror_within_strumline: bool,
    /// `isViewDownscroll`.
    pub(crate) downscroll: bool,
    /// `showSubtitles`.
    pub(crate) show_subtitles: bool,
    /// `audioWaveforms.visible`.
    pub(crate) show_waveforms: bool,
    pub(crate) subtitles: Vec<crate::play::Subtitle>,
    subtitles_key: (String, String),
    /// `currentOverlappingNotes`, and what they were listed for.
    pub(crate) overlapping: Vec<SongNoteData>,
    overlap_key: (u64, u64, String, String),
    /// `txtCopyNotif`: text, x, y, age.
    pub(crate) copy_notif: Option<(String, f32, f32, f32)>,
    /// Items bouncing after a copy (`CopyItemsCommand`), and their age.
    pub(crate) copy_bounce: Option<(Vec<SongNoteData>, Vec<SongEventData>, f32)>,

    // Audio
    tracks: Option<Tracks>,
    tracks_version: u64,
    pub(crate) playing: bool,
    last_pos: f64,
    /// Menu slider values, 0-100: metronome, hitsounds player / opponent,
    /// instrumental, vocals player / opponent.
    pub(crate) vol: [f64; 6],
    /// `previousAudioVolumes` (the mute keys).
    prev_vol: [f64; 6],
    /// `menubarItemPlaybackSpeed.value`, 0-100 (50 = 1x).
    pub(crate) speed_slider: f64,
    welcome_music: bool,
    /// Stop the welcome music next update (Theme Music turned off).
    welcome_music_off: bool,
    /// `shouldPlayWelcomeMusic` (Audio > Play Theme Music).
    pub(crate) theme_music: bool,
    welcome_track: Option<Arc<Track>>,
    /// A pending fade in: (delay, duration, elapsed).
    welcome_fade: Option<(f32, f32, f32)>,
    pub(crate) waves: [Option<Wave>; 2],
    pub(crate) previews: [Option<Preview>; 2],
    preview_failed: [String; 2],
    /// `autoSaveTimer`.
    autosave_timer: Option<f32>,
    /// `Save.chartEditorHasBackup`.
    has_backup: bool,
    sfx: HashMap<&'static str, Arc<Pcm>>,

    // Art
    pub(crate) bg: Option<TexId>,
    pub(crate) event_icons: HashMap<String, Option<Atlas>>,
    /// Player, opponent.
    pub(crate) icons: [Option<HealthIcon>; 2],
    icon_chars: [String; 2],
    /// Pixel icons (`freeplay/icons/<id>pixel`) by character, for the icon selector and metadata toolbox.
    pub(crate) pixel_icons: HashMap<String, Option<TexId>>,
    pub(crate) pixel_icon_wanted: Vec<String>,
    pub(crate) ui_font: Option<std::rc::Rc<TtfFont>>,
    /// Textures and event icons the UI draws this frame (`Cmd::Custom` ids).
    pub(crate) custom_tex: Vec<TexId>,
    pub(crate) custom_events: Vec<String>,

    // Data from the game
    pub(crate) schemas: Vec<EventSchema>,
    pub(crate) note_kinds: Vec<(String, String, serde_json::Value)>,
    pub(crate) song_list: Vec<(String, String)>,
    /// (id, display name), sorted by name.
    pub(crate) stages: Vec<(String, String)>,
    pub(crate) characters: Vec<(String, String)>,
    pub(crate) note_styles: Vec<(String, String)>,
    pub(crate) albums: Vec<(String, String)>,
    pub(crate) sticker_packs: Vec<(String, String)>,
    /// The user guide's hotkey table (`user-guide.xml`).
    pub(crate) guide_rows: Vec<(String, String)>,

    // Files
    pub(crate) current_file: Option<PathBuf>,
    pub(crate) recent: Vec<PathBuf>,
    pub(crate) clipboard_fallback: String,

    // Playtest properties
    pub(crate) pt_practice: bool,
    pub(crate) pt_botplay: bool,
    pub(crate) pt_results: bool,
    pub(crate) pt_start_time: bool,
    pub(crate) pt_scripts: bool,
    pub(crate) pt_audio: bool,

    // Dialog and toolbox fields
    pub(crate) form: HashMap<&'static str, String>,
    pub(crate) form_num: HashMap<&'static str, f64>,
    pub(crate) custom_kind: String,
    pub(crate) selected_time_change: usize,
    /// Offsets / freeplay toolbox unit dropdowns and the context menus' units (ms or steps).
    pub(crate) units: HashMap<&'static str, usize>,
    /// The Offsets toolbox's Mute / Solo state: inst, player, opponent.
    pub(crate) track_mute: [bool; 3],
    pub(crate) track_solo: [bool; 3],
    /// Freeplay preview test playback: end time (ms).
    pub(crate) freeplay_test: Option<f64>,
    /// The Offsets (0) and Freeplay (1) toolboxes' waveform views.
    pub(crate) audio_previews: [toolboxes::AudioPreview; 2],
    /// The instrumental's waveform, and the `tracks_version` it was made for.
    pub(crate) inst_wave: Option<(u64, Wave)>,

    pub(crate) notifications: Vec<(funkin_core::editor::Notice, f32)>,
    pub(crate) font: Option<std::rc::Rc<TtfFont>>,
    pub(crate) context: Option<(ContextTarget, f32, f32)>,
    pub(crate) icon_selector: Option<IconSelector>,
    outcome: Option<EditorOutcome>,
    pub(crate) clock: f32,
}

fn prefs_path() -> PathBuf {
    crate::settings::data_dir().join("chart_editor.json")
}

/// `(id, name)` of each JSON in `data/<sub>` that passes `keep`, sorted by name.
fn named_entries(assets: &Assets, sub: &str, name_key: &str, keep: impl Fn(&serde_json::Value) -> bool) -> Vec<(String, String)> {
    let dir = assets.root().join("data").join(sub);
    let mut out: Vec<(String, String)> = funkin_core::vfs::read_dir(&dir)
        .map(|d| {
            d.into_iter()
                .filter(|e| !e.is_dir && e.name.ends_with(".json"))
                .filter_map(|e| {
                    let id = e.name.trim_end_matches(".json").to_owned();
                    let text = funkin_core::vfs::read_to_string(&dir.join(&e.name)).ok()?;
                    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
                    if !keep(&v) {
                        return None;
                    }
                    let name = v.get(name_key).and_then(|n| n.as_str()).map(str::to_owned).unwrap_or_else(|| id.clone());
                    Some((id, name))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|a, b| a.0 == b.0);
    // `dataSource.sort('text', ASCENDING)`.
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// The `<item action keybind>` rows of `user-guide.xml`.
fn guide_rows(assets: &Assets) -> Vec<(String, String)> {
    let p = assets.root().join("data").join("ui").join("chart-editor").join("dialogs").join("user-guide.xml");
    let Ok(text) = funkin_core::vfs::read_to_string(&p) else { return vec![] };
    let attr = |s: &str, k: &str| -> Option<String> {
        let i = s.find(&format!("{k}=\""))? + k.len() + 2;
        let j = s[i..].find('"')? + i;
        Some(s[i..j].replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\""))
    };
    text.split("<item").skip(1).filter_map(|s| Some((attr(s, "action")?, attr(s, "keybind")?))).collect()
}

impl ChartEditor {
    /// Open the editor. `song`: start on this song (from PlayState), else the welcome dialog.
    pub fn new(gfx: &mut Gfx, assets: &Assets, registry: &SongRegistry, audio: &Audio, song: Option<(&str, &str, &str, f64)>) -> Self {
        let mut s = EditorState::new_song("");
        let info = crate::scripting::Scripts::load_editor_info(assets, audio);
        let mut schemas = schemas::native();
        for (id, title, schema) in &info.events {
            schemas.retain(|x| &x.id != id);
            schemas.push(schemas::from_script(id, title, schema));
        }
        schemas.sort_by(|a, b| a.title.cmp(&b.title));
        for sc in &schemas {
            if let Some(k) = sc.first_key() {
                s.event_default_keys.insert(sc.id.clone(), k);
            }
        }
        let mut song_list = registry
            .list_song_ids()
            .into_iter()
            .filter_map(|id| {
                // `getDifficulty('normal')?.songName`, else the first difficulty's.
                let name = registry.load_metadata(&id, "default").ok().map(|m| m.song_name)?;
                Some((id, name))
            })
            .collect::<Vec<_>>();
        song_list.sort_by_key(|a| a.0.to_lowercase());
        let mut sfx = HashMap::new();
        for n in ["ClickDown", "ClickUp", "noteLay", "noteErase", "undo", "stretch1_UI", "stretch2_UI", "stretchSNAP_UI", "openWindow", "exitWindow", "metronome1", "metronome2", "hitNotePlayer", "hitNoteOpponent"] {
            if let Some(p) = assets.sound(&format!("chartingSounds/{n}")) {
                sfx.insert(n, p);
            }
        }
        let bg = assets.texture(gfx, "menuDesat").ok();
        let tb = |x: f32, y: f32, w: f32, h: f32| Window::new(x, y, w, h);
        let win = Windows {
            difficulty: tb(150.0, 250.0, 300.0, 460.0),
            metadata: tb(150.0, 250.0, 600.0, 420.0),
            offsets: tb(150.0, 250.0, 550.0, 490.0),
            note_data: Window::centered(250.0, 260.0),
            event_data: Window::centered(360.0, 420.0),
            freeplay: tb(150.0, 250.0, 550.0, 490.0),
            playtest: Window::centered(320.0, 230.0),
            player_preview: tb(700.0, 150.0, 320.0, 560.0),
            opponent_preview: tb(200.0, 150.0, 320.0, 560.0),
        };
        let has = |v: &serde_json::Value, path: &[&str]| path.iter().try_fold(v, |v, k| v.get(*k)).is_some_and(|x| !x.is_null());
        let mut ed = Self {
            s,
            assets: assets.clone(),
            input: Input::default(),
            ui: UiState::default(),
            pick: None,
            cmds: vec![],
            win,
            dialog: None,
            wizard: None,
            debug_display: false,
            scroll_px: 0.0,
            playhead_px: 0.0,
            scroll_ease: 0.0,
            selection_box_start: None,
            drag_note: None,
            drag_event: None,
            drag_step: 0.0,
            drag_col: 0,
            place_note: None,
            drag_len: 0.0,
            scroll_anchor: None,
            playhead_area_pressed: false,
            preview_drag_start: None,
            was_playing: false,
            playbar_head_dragging: false,
            playbar_pressed: None,
            hover: Hover::default(),
            ghost: None,
            mouse_over_ui: false,
            was_over_ui: false,
            cursor_icon: winit::window::CursorIcon::Default,
            turbo: HashMap::new(),
            turbo_fired: vec![],
            live_held: Default::default(),
            live_len: [0.0; 8],
            theme_dark: false,
            indicators: true,
            live_input: LiveInput::None,
            mirror_within_strumline: true,
            downscroll: false,
            show_subtitles: true,
            show_waveforms: true,
            subtitles: vec![],
            subtitles_key: (String::new(), String::from("\0")),
            overlapping: vec![],
            overlap_key: (u64::MAX, 0, String::new(), String::new()),
            custom_tex: vec![],
            custom_events: vec![],
            copy_notif: None,
            copy_bounce: None,
            tracks: None,
            tracks_version: u64::MAX,
            playing: false,
            last_pos: 0.0,
            vol: [100.0; 6],
            prev_vol: [100.0; 6],
            speed_slider: 50.0,
            welcome_music: false,
            welcome_music_off: false,
            theme_music: true,
            welcome_track: None,
            welcome_fade: None,
            waves: [None, None],
            previews: [None, None],
            preview_failed: [String::new(), String::new()],
            autosave_timer: None,
            has_backup: false,
            sfx,
            bg,
            event_icons: HashMap::new(),
            icons: [None, None],
            icon_chars: [String::new(), String::new()],
            pixel_icons: HashMap::new(),
            pixel_icon_wanted: vec![],
            ui_font: ui::load_ui_font(assets).map(std::rc::Rc::new),
            schemas,
            note_kinds: info.note_kinds,
            song_list,
            stages: named_entries(assets, "stages", "name", |_| true),
            characters: named_entries(assets, "characters", "name", |_| true),
            note_styles: named_entries(assets, "notestyles", "name", |v| has(v, &["assets", "note"]) && has(v, &["assets", "noteStrumline"]) && has(v, &["assets", "holdNote"])),
            albums: named_entries(assets, "ui/freeplay/albums", "name", |v| has(v, &["albumArtAsset"]) && has(v, &["albumTitleAsset"])),
            sticker_packs: named_entries(assets, "stickerpacks", "name", |v| has(v, &["stickers"])),
            guide_rows: guide_rows(assets),
            current_file: None,
            recent: vec![],
            clipboard_fallback: String::new(),
            pt_practice: false,
            pt_botplay: false,
            pt_results: false,
            pt_start_time: false,
            pt_scripts: true,
            pt_audio: false,
            form: HashMap::new(),
            form_num: HashMap::new(),
            custom_kind: String::new(),
            selected_time_change: 0,
            units: HashMap::new(),
            track_mute: [false; 3],
            track_solo: [false; 3],
            freeplay_test: None,
            audio_previews: [toolboxes::AudioPreview::new(false), toolboxes::AudioPreview::new(true)],
            inst_wave: None,
            notifications: vec![],
            font: assets.ttf_path("VCR_OSD_Mono.ttf").and_then(|p| TtfFont::load(&p).ok()).map(std::rc::Rc::new),
            context: None,
            icon_selector: None,
            outcome: None,
            clock: 0.0,
        };
        ed.load_prefs();
        ed.ui.theme = ui::Theme::new(ed.theme_dark);
        audio.stop();
        match song {
            Some((id, diff, var, pos)) => {
                ed.load_template(registry, id);
                if ed.s.difficulties_of(var).iter().any(|d| d == diff) {
                    ed.s.select(var, diff);
                }
                ed.refresh_audio(audio);
                let px = ed.s.conductor.time_in_steps(pos) * G as f64;
                ed.set_scroll(px);
                ed.scroll_ease = ed.scroll_px;
            }
            None => {
                // `openWelcomeDialog(false)`, then `openBackupAvailableDialog`.
                ed.open_welcome(false);
                if ed.has_backup && latest_backup().is_some() {
                    ed.open_dialog_kind(DialogKind::Backup, true);
                }
            }
        }
        ed
    }

    fn load_prefs(&mut self) {
        let Ok(text) = std::fs::read_to_string(prefs_path()) else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        let f = |k: &str, d: f64| v.get(k).and_then(|x| x.as_f64()).unwrap_or(d);
        let b = |k: &str, d: bool| v.get(k).and_then(|x| x.as_bool()).unwrap_or(d);
        // Saved as 0-1 (`Save.chartEditor*Volume`); the sliders run 0-100.
        self.vol = [
            f("metronomeVolume", 1.0) * 100.0,
            f("hitsoundVolumePlayer", 1.0) * 100.0,
            f("hitsoundVolumeOpponent", 1.0) * 100.0,
            (f("instVolume", 1.0) * 100.0).floor(),
            (f("playerVoiceVolume", 1.0) * 100.0).floor(),
            (f("opponentVoiceVolume", 1.0) * 100.0).floor(),
        ];
        self.prev_vol = self.vol;
        self.speed_slider = (f("playbackSpeed", 0.5) * 100.0).round().clamp(0.0, 100.0);
        self.s.snap_index = (f("noteQuant", 3.0) as usize).min(SNAP_QUANTS.len() - 1);
        self.downscroll = b("downscroll", false);
        self.show_subtitles = b("showSubtitles", true);
        self.theme_music = b("themeMusic", true);
        self.has_backup = b("hasBackup", false);
        self.pt_start_time = b("playtestStartTime", false);
        self.pt_audio = b("playtestAudioSettings", false);
        self.pt_results = b("playtestResultsSettings", false);
        self.theme_dark = v.get("theme").and_then(|x| x.as_str()) == Some("dark");
        self.indicators = b("showNoteKinds", true);
        self.live_input = match v.get("liveInputStyle").and_then(|x| x.as_str()) {
            Some("NumberKeys") => LiveInput::NumberKeys,
            Some("WASD") => LiveInput::Wasd,
            _ => LiveInput::None,
        };
        self.recent = v.get("previousFiles").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|p| p.as_str()).map(PathBuf::from).collect()).unwrap_or_default();
    }

    /// `writePreferences`.
    pub(crate) fn save_prefs(&self) {
        let v = serde_json::json!({
            "previousFiles": self.recent.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "hasBackup": self.has_backup,
            "noteQuant": self.s.snap_index,
            "liveInputStyle": match self.live_input { LiveInput::None => "None", LiveInput::NumberKeys => "NumberKeys", LiveInput::Wasd => "WASD" },
            "downscroll": self.downscroll,
            "showNoteKinds": self.indicators,
            "showSubtitles": self.show_subtitles,
            "playtestStartTime": self.pt_start_time,
            "playtestAudioSettings": self.pt_audio,
            "playtestResultsSettings": self.pt_results,
            "theme": if self.theme_dark { "dark" } else { "light" },
            "metronomeVolume": self.vol[0] / 100.0,
            "hitsoundVolumePlayer": self.vol[1] / 100.0,
            "hitsoundVolumeOpponent": self.vol[2] / 100.0,
            "themeMusic": self.theme_music,
            "instVolume": self.vol[3] / 100.0,
            "playerVoiceVolume": self.vol[4] / 100.0,
            "opponentVoiceVolume": self.vol[5] / 100.0,
            "playbackSpeed": self.speed_slider / 100.0,
        });
        let _ = std::fs::create_dir_all(crate::settings::data_dir());
        let _ = std::fs::write(prefs_path(), serde_json::to_string_pretty(&v).unwrap_or_default());
    }

    pub fn note_style(&self) -> String {
        self.s.note_style()
    }

    /// The window title (`updateWindowTitle`).
    pub fn window_title(&self) -> String {
        let path = match &self.current_file {
            Some(p) => p.display().to_string(),
            None => "New Chart".to_owned(),
        };
        let star = if self.current_file.is_none() || self.s.dirty { "*" } else { "" };
        format!("Friday Night Funkin' Chart Editor - {path}{star}")
    }

    /// The mouse cursor (`Cursor.cursorMode`).
    pub fn cursor_icon(&self) -> winit::window::CursorIcon {
        self.cursor_icon
    }

    // ------------------------------------------------------------------
    // Loading
    // ------------------------------------------------------------------

    /// `loadSongAsTemplate`.
    pub(crate) fn load_template(&mut self, registry: &SongRegistry, id: &str) {
        match ChartFile::from_registry(registry, id) {
            Ok(file) => {
                self.replace_song(file);
                self.current_file = None;
                let name = self.s.metadata().map(|m| m.song_name.clone()).unwrap_or_default();
                self.notify(NoticeLevel::Success, "Success", &format!("Loaded song ({name})"));
            }
            Err(e) => self.notify(NoticeLevel::Error, "Failure", &format!("Failed to load song ({id}): {e}")),
        }
    }

    pub(crate) fn replace_song(&mut self, file: ChartFile) {
        let notices = std::mem::take(&mut self.s.notices);
        let keys = std::mem::take(&mut self.s.event_default_keys);
        let snap = self.s.snap_index;
        self.s = EditorState::new(file);
        self.s.event_default_keys = keys;
        self.s.snap_index = snap;
        let mut n = notices;
        n.append(&mut self.s.notices);
        self.s.notices = n;
        self.s.dirty = false;
        self.scroll_px = 0.0;
        self.playhead_px = 0.0;
        self.scroll_ease = 0.0;
        self.tracks_version = u64::MAX;
        self.selected_time_change = 0;
    }

    /// `loadFromFNFCPath`: the warnings, or None on failure.
    pub(crate) fn load_fnfc_path(&mut self, path: &std::path::Path) -> Option<Vec<String>> {
        let bytes = std::fs::read(path).ok()?;
        match ChartFile::read_fnfc(&bytes) {
            Ok((file, warnings)) => {
                self.replace_song(file);
                self.add_recent(path.to_path_buf());
                self.current_file = Some(path.to_path_buf());
                Some(warnings)
            }
            Err(e) => {
                log::warn!("chart editor: {}: {e}", path.display());
                None
            }
        }
    }

    /// Open a `.fnfc` file with the original's notices.
    pub(crate) fn open_path(&mut self, path: PathBuf) -> bool {
        match self.load_fnfc_path(&path) {
            Some(w) => {
                let body = if w.is_empty() { format!("Loaded chart ({})", path.display()) } else { format!("Loaded chart ({})\n{}", path.display(), w.join("\n")) };
                self.notify(NoticeLevel::Success, "Loaded Chart", &body);
                true
            }
            None => {
                self.notify(NoticeLevel::Error, "Failed to Load Chart", &format!("Failed to load chart ({})", path.display()));
                false
            }
        }
    }

    fn add_recent(&mut self, p: PathBuf) {
        self.recent.retain(|x| *x != p);
        self.recent.insert(0, p);
        self.recent.truncate(10);
        self.save_prefs();
    }

    /// `exportAllSongData` to `path`.
    pub(crate) fn save_to(&mut self, path: PathBuf) {
        self.s.prepare_save();
        match self.s.song.write_fnfc() {
            Ok(bytes) => match std::fs::write(&path, bytes) {
                Ok(()) => {
                    self.s.dirty = false;
                    self.notify(NoticeLevel::Success, "Saved Chart", &format!("Chart saved successfully to {}.", path.display()));
                    self.add_recent(path.clone());
                    self.current_file = Some(path);
                }
                Err(e) => self.notify(NoticeLevel::Error, "Failed to Save Chart", &e.to_string()),
            },
            Err(e) => self.notify(NoticeLevel::Error, "Failed to Save Chart", &e.to_string()),
        }
    }

    /// Ctrl+S: to the working file, else as.
    pub(crate) fn save(&mut self) {
        match self.current_file.clone() {
            Some(p) => self.save_to(p),
            None => self.save_as(),
        }
    }

    pub(crate) fn save_as(&mut self) {
        let id = if self.s.song_id().is_empty() { self.s.default_song_id() } else { self.s.song_id().to_owned() };
        if let Some(p) = save_dialog(&format!("{id}.fnfc"), "Friday Night Funkin' Chart", &["fnfc"]) {
            self.save_to(p);
        }
    }

    /// Load an instrumental for the current variation (`loadInstFromBytes`).
    pub(crate) fn load_inst_bytes(&mut self, b: Vec<u8>) -> bool {
        if Pcm::from_ogg_bytes(b.clone()).is_err() {
            return false;
        }
        let id = self.s.instrumental_id();
        self.s.song.inst.insert(if id.is_empty() { "default".into() } else { id }, b);
        self.s.audio_version += 1;
        self.s.dirty = true;
        true
    }

    /// `loadVocalsFromBytes` for a character; `clear`: drop the variation's old vocals first.
    pub(crate) fn load_vocals_bytes(&mut self, b: Vec<u8>, ch: &str, clear: bool) -> bool {
        if Pcm::from_ogg_bytes(b.clone()).is_err() {
            return false;
        }
        let inst = self.s.instrumental_id();
        if clear {
            self.wipe_vocals();
        }
        self.s.song.vocals.insert(vocal_key(ch, &inst), b);
        self.s.audio_version += 1;
        self.s.dirty = true;
        true
    }

    /// `wipeVocalData`: the current instrumental's vocals.
    pub(crate) fn wipe_vocals(&mut self) {
        let meta = self.s.metadata_or_default();
        let inst = self.s.instrumental_id();
        for ch in [&meta.play_data.characters.player, &meta.play_data.characters.opponent] {
            self.s.song.vocals.remove(&vocal_key(ch, &inst));
        }
        self.s.audio_version += 1;
    }

    pub(crate) fn notify(&mut self, level: NoticeLevel, title: &str, body: &str) {
        self.s.notice(level, title, body);
    }

    // ------------------------------------------------------------------
    // Dialogs
    // ------------------------------------------------------------------

    /// `openDialog`: centred, modal.
    pub(crate) fn open_dialog_kind(&mut self, kind: DialogKind, closable: bool) {
        let (w, h) = match &kind {
            DialogKind::Welcome => (800.0, 500.0),
            DialogKind::UploadChart | DialogKind::ImportChart(_) | DialogKind::UploadInst | DialogKind::UploadVocals { .. } => (600.0, 400.0),
            DialogKind::SongMetadata { .. } => (325.0, 386.0),
            DialogKind::AddVariation => (300.0, 448.0),
            DialogKind::AddDifficulty => (300.0, 210.0),
            DialogKind::CloneDifficulty | DialogKind::MoveDifficulty => (300.0, 230.0),
            DialogKind::Backup => (475.0, 200.0),
            DialogKind::UserGuide(_) => (500.0, 600.0),
            DialogKind::About => (500.0, 150.0),
            DialogKind::Message(_) => (360.0, 150.0),
        };
        let mut win = Window::centered(w, h);
        win.show();
        self.ui.focus = None;
        self.ui.popup = None;
        self.dialog = Some(OpenDialog { kind, closable, win });
    }

    /// `openWelcomeDialog`.
    pub(crate) fn open_welcome(&mut self, closable: bool) {
        self.open_dialog_kind(DialogKind::Welcome, closable);
        self.fade_in_welcome_music(WELCOME_MUSIC_FADE_IN_DELAY, WELCOME_MUSIC_FADE_IN_DURATION);
    }

    /// `openSongMetadataDialog`.
    pub(crate) fn open_song_metadata(&mut self, erect: bool, variation: &str, clear: bool) {
        let mut m = funkin_core::editor::new_metadata(variation);
        m.song_name = String::new();
        m.artist = String::new();
        m.charter = Some(String::new());
        m.divisions = None;
        m.play_data.difficulties = if erect { vec!["erect".into(), "nightmare".into()] } else { vec!["easy".into(), "normal".into(), "hard".into()] };
        m.play_data.characters.player = "bf".into();
        m.play_data.characters.girlfriend = "gf".into();
        m.play_data.characters.opponent = "dad".into();
        m.play_data.stage = "mainStage".into();
        if let Some(tc) = m.time_changes.first_mut() {
            tc.bpm = 100.0;
        }
        self.open_dialog_kind(DialogKind::SongMetadata { variation: variation.to_owned(), clear, meta: Box::new(m) }, false);
    }

    /// `openUploadVocalsDialog`.
    pub(crate) fn open_upload_vocals(&mut self, closable: bool) {
        let meta = self.s.metadata_or_default();
        let names = [&meta.play_data.characters.player, &meta.play_data.characters.opponent].map(|c| self.character_name(c));
        let labels = names.map(|n| format!("Drag and drop vocals for {n} here, or click to browse."));
        self.open_dialog_kind(DialogKind::UploadVocals { labels, cleared: false, loaded: false }, closable);
    }

    /// A character's display name (`CharacterData.name`).
    pub(crate) fn character_name(&self, id: &str) -> String {
        self.characters.iter().find(|c| c.0 == id).map(|c| c.1.clone()).unwrap_or_else(|| id.to_owned())
    }

    /// Start a wizard at its first step.
    pub(crate) fn start_wizard(&mut self, kind: WizardKind, closable: bool) {
        self.wizard = Some(Wizard { kind: kind.clone(), step: 0, closable });
        match kind {
            WizardKind::BasicOnly | WizardKind::BasicErect => self.open_song_metadata(false, "default", true),
            WizardKind::ErectOnly => self.open_song_metadata(true, "default", true),
            WizardKind::Import(f) => self.open_dialog_kind(DialogKind::ImportChart(f), closable),
        }
    }

    /// A dialog closed: `apply` is `DialogButton.APPLY`. Moves any wizard along.
    pub(crate) fn dialog_closed(&mut self, apply: bool, audio: &Audio) {
        let kind = self.dialog.take().map(|d| d.kind);
        let Some(mut w) = self.wizard.clone() else {
            // `ChartEditorUploadVocalsDialog.onClose`.
            if let Some(DialogKind::UploadVocals { .. }) = kind {
                self.refresh_audio(audio);
            }
            return;
        };
        let closable = w.closable;
        let finish = |ed: &mut Self| {
            ed.wizard = None;
            ed.current_file = None;
            ed.tracks_version = u64::MAX;
            ed.refresh_audio(audio);
            ed.post_load_instrumental();
        };
        let to_welcome = |ed: &mut Self| {
            ed.wizard = None;
            ed.open_welcome(closable);
        };
        match (&w.kind, w.step) {
            // Metadata / import → instrumental.
            (_, 0) | (WizardKind::BasicErect, 3) => {
                if !apply {
                    return to_welcome(self);
                }
                if w.step == 3 {
                    self.s.select("erect", &self.s.difficulties_of("erect").first().cloned().unwrap_or_else(|| "erect".into()));
                }
                w.step += 1;
                self.wizard = Some(w);
                self.open_dialog_kind(DialogKind::UploadInst, closable);
            }
            // Instrumental → vocals.
            (_, 1) | (WizardKind::BasicErect, 4) => {
                if !apply {
                    return to_welcome(self);
                }
                w.step += 1;
                self.wizard = Some(w);
                self.open_upload_vocals(closable);
            }
            (WizardKind::BasicErect, 2) => {
                if !apply && !closable {
                    return to_welcome(self);
                }
                self.tracks_version = u64::MAX;
                self.refresh_audio(audio);
                w.step = 3;
                self.wizard = Some(w);
                self.open_song_metadata(true, "erect", false);
            }
            _ => {
                if !apply && !closable {
                    return to_welcome(self);
                }
                finish(self);
            }
        }
    }

    /// `postLoadInstrumental`: back to the top.
    fn post_load_instrumental(&mut self) {
        self.scroll_px = 0.0;
        self.playhead_px = 0.0;
        self.scroll_ease = 0.0;
        self.s.display_version += 1;
    }

    /// A file dropped on the window (`FEATURE_FILE_DROP`): the open dialog's drop target takes it.
    pub fn on_file_drop(&mut self, path: PathBuf, audio: &Audio) {
        let Some(d) = &self.dialog else { return };
        match d.kind.clone() {
            DialogKind::UploadChart => panels::upload_chart_file(self, path, audio),
            DialogKind::UploadInst => panels::upload_inst_file(self, path, audio),
            DialogKind::ImportChart(f) => panels::import_chart_file(self, &f, path, audio),
            DialogKind::UploadVocals { .. } => {
                // Over which entry? The left half is the player.
                let i = if self.input.mouse.0 < 640.0 { 0 } else { 1 };
                panels::upload_vocals_file(self, i, path);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // Audio
    // ------------------------------------------------------------------

    /// `fadeInWelcomeMusic`: after `delay` seconds, fade the loop in over `dur`.
    pub(crate) fn fade_in_welcome_music(&mut self, delay: f32, dur: f32) {
        if !self.theme_music {
            self.welcome_fade = None;
            self.welcome_music_off = true;
            return;
        }
        if self.playing || self.welcome_music {
            return;
        }
        self.welcome_fade = Some((delay, dur, 0.0));
    }

    fn update_welcome_music(&mut self, dt: f32, audio: &Audio) {
        if std::mem::take(&mut self.welcome_music_off) {
            self.stop_welcome_music(audio);
        }
        let Some((delay, dur, t)) = self.welcome_fade else { return };
        let t = t + dt;
        if t >= delay && !self.welcome_music {
            if self.playing {
                self.welcome_fade = None;
                return;
            }
            let p = self.assets.music_path("chartEditorLoop");
            if let Ok(pcm) = Pcm::load_ogg(&p) {
                let len = pcm.duration_ms();
                let track = Track::new(pcm);
                track.set_volume(0.0);
                audio.play_looped(vec![track.clone()], 0.0, 0.0, len);
                audio.set_pitch(1.0);
                self.welcome_track = Some(track);
                self.welcome_music = true;
            } else {
                self.welcome_fade = None;
                return;
            }
        }
        if self.welcome_music {
            let k = if dur > 0.0 { ((t - delay) / dur).clamp(0.0, 1.0) } else { 1.0 };
            if let Some(tr) = &self.welcome_track {
                tr.set_volume(k);
            }
            if k >= 1.0 {
                self.welcome_fade = None;
                return;
            }
        }
        self.welcome_fade = Some((delay, dur, t));
    }

    /// `stopWelcomeMusic`.
    pub(crate) fn stop_welcome_music(&mut self, audio: &Audio) {
        self.welcome_fade = None;
        if self.welcome_music {
            audio.stop();
            self.welcome_music = false;
            self.welcome_track = None;
        }
    }

    /// Decode the current variation's audio (`switchToCurrentInstrumental`).
    pub(crate) fn refresh_audio(&mut self, audio: &Audio) {
        if self.tracks_version == self.s.audio_version {
            return;
        }
        self.stop_playback(audio);
        self.tracks_version = self.s.audio_version;
        let inst_id = self.s.instrumental_id();
        let inst_key = if inst_id.is_empty() { "default".to_owned() } else { inst_id.clone() };
        let decode = |b: Option<&Vec<u8>>| b.and_then(|b| Pcm::from_ogg_bytes(b.clone()).ok()).map(Track::new);
        let inst = decode(self.s.song.inst.get(&inst_key).or_else(|| self.s.song.inst.get("default")));
        let meta = self.s.metadata_or_default();
        let ch = &meta.play_data.characters;
        let voice = |c: &str| {
            let k = vocal_key(c, &inst_id);
            decode(self.s.song.vocals.get(&k).or_else(|| self.s.song.vocals.get(c)))
        };
        let player = voice(&ch.player);
        let opponent = voice(&ch.opponent);
        // `songLengthInMs`: the instrumental's length (with its offset).
        match &inst {
            Some(t) => self.s.set_song_length_ms(t.pcm.duration_ms() + self.s.instrumental_offset()),
            None => {
                let end = self.s.notes().iter().map(|n| n.time + n.length).chain(self.s.events().iter().map(|e| e.time)).fold(0.0, f64::max);
                self.s.set_song_length_ms((end + 10_000.0).max(60_000.0));
            }
        }
        self.waves = [player.as_ref().map(|t| Wave::new(&t.pcm)), opponent.as_ref().map(|t| Wave::new(&t.pcm))];
        self.tracks = Some(Tracks { inst, player, opponent });
        self.apply_volumes();
        let px = self.scroll_px;
        self.set_scroll(px);
    }

    /// The menu volumes on the tracks (with the Offsets toolbox's mute / solo).
    pub(crate) fn apply_volumes(&self) {
        let any_solo = self.track_solo.iter().any(|s| *s);
        let audible = |i: usize| !self.track_mute[i] && (!any_solo || self.track_solo[i]);
        if let Some(t) = &self.tracks {
            for (i, (tr, v)) in [(&t.inst, self.vol[3]), (&t.player, self.vol[4]), (&t.opponent, self.vol[5])].into_iter().enumerate() {
                if let Some(tr) = tr {
                    tr.set_volume(if audible(i) { (v / 100.0) as f32 } else { 0.0 });
                }
            }
        }
    }

    /// The playback rate from the speed slider.
    pub(crate) fn playback_speed(&self) -> f64 {
        (((self.speed_slider / 100.0 * 2.0) / 0.05).round() * 0.05).clamp(0.05, 2.0)
    }

    pub(crate) fn playhead_ms(&self) -> f64 {
        self.s.conductor.step_time_in_ms((self.scroll_px + self.playhead_px) / G as f64)
    }

    pub(crate) fn scroll_ms(&self) -> f64 {
        self.s.conductor.step_time_in_ms(self.scroll_px / G as f64)
    }

    pub(crate) fn toggle_playback(&mut self, audio: &Audio) {
        if self.playing {
            self.stop_playback(audio);
        } else {
            self.start_playback(audio);
        }
    }

    /// `startAudioPlayback`.
    pub(crate) fn start_playback(&mut self, audio: &Audio) {
        self.stop_welcome_music(audio);
        let Some(t) = &self.tracks else { return };
        let tracks: Vec<Arc<Track>> = [&t.inst, &t.player, &t.opponent].into_iter().flatten().cloned().collect();
        if tracks.is_empty() {
            return;
        }
        // The instrumental's time: the playhead less its offset (never before 0).
        let start = (self.playhead_ms() - self.s.instrumental_offset()).max(0.0);
        audio.set_paused(false);
        audio.play(tracks, start);
        audio.set_pitch(self.playback_speed() as f32);
        self.playing = true;
        self.last_pos = self.playhead_ms();
        self.freeplay_test = None;
    }

    /// `stopAudioPlayback`.
    pub(crate) fn stop_playback(&mut self, audio: &Audio) {
        if self.playing {
            audio.stop();
            self.playing = false;
            self.freeplay_test = None;
            self.fade_in_welcome_music(WELCOME_MUSIC_FADE_IN_DELAY, WELCOME_MUSIC_FADE_IN_DURATION);
        }
    }

    fn play_sfx(&self, audio: &Audio, name: &str, vol: f64) {
        if vol <= 0.0 {
            return;
        }
        if let Some(p) = self.sfx.get(name) {
            audio.play_sfx(p.clone(), vol as f32);
        }
    }

    /// `playStretchySound`.
    fn stretchy(&mut self) {
        self.s.sfx.push(if self.clock.fract() < 0.5 { "stretch1_UI" } else { "stretch2_UI" });
    }

    /// `handleMusicPlayback` (playing): follow the song; hitsounds and events
    /// (`handleMusicPositionUpdate`), metronome (`beatHit`), icon bops (`stepHit`).
    fn update_playback(&mut self, audio: &Audio, dt: f32) {
        if !self.playing {
            // Ease to `currentScrollEase` (`easeSongToScrollPosition`).
            if self.scroll_ease != self.scroll_px {
                self.ease_to(self.scroll_ease, dt);
            }
            self.s.conductor.update(self.playhead_ms(), false);
            return;
        }
        self.scroll_ease = self.scroll_px;
        let pos = audio.song_time_at(Instant::now()) + self.s.instrumental_offset();
        let len = self.s.song_length_ms();
        if pos >= len {
            self.stop_playback(audio);
            let end = self.song_px();
            self.set_scroll(end - self.playhead_px);
            self.scroll_ease = self.scroll_px;
            return;
        }
        if let Some(end) = self.freeplay_test {
            if pos >= end {
                self.stop_playback(audio);
                return;
            }
        }
        let old_step = self.s.conductor.current_step_time;
        let hits = self.s.conductor.update(pos, false);
        let prev = self.last_pos;
        if pos > prev {
            self.position_update(prev, pos, audio);
        }
        self.last_pos = pos;
        if hits.beat && self.vol[0] > 0.0 {
            // `playMetronomeTick(high)`: on a measure.
            let c = &self.s.conductor;
            let mt = c.current_measure_time;
            let high = (mt - mt.round()).abs() * c.measure_length_ms() < 10.0;
            self.play_sfx(audio, if high { "metronome1" } else { "metronome2" }, self.vol[0] / 100.0);
        }
        if hits.step {
            let step = self.s.conductor.current_step;
            let step_ms = self.s.conductor.step_length_ms();
            for ic in self.icons.iter_mut().flatten() {
                ic.on_step(step, step_ms, None, crate::health_icon::EngineBop::Base);
            }
            for p in self.previews.iter_mut().flatten() {
                p.ch.on_step(step);
            }
        }
        let alt = self.input.mods.alt && !self.input.mods.ctrl;
        if alt {
            // The playhead moves; the grid stays.
            let d = self.s.conductor.current_step_time - old_step;
            self.set_playhead(self.playhead_px + d * G as f64);
        } else {
            let steps = self.s.conductor.time_in_steps(pos);
            self.set_scroll(steps * G as f64 - self.playhead_px);
        }
        self.scroll_ease = self.scroll_px;
    }

    /// `handleMusicPositionUpdate`.
    fn position_update(&mut self, prev: f64, pos: f64, audio: &Audio) {
        let mut sounds: Vec<(&'static str, f64)> = vec![];
        for n in self.s.notes() {
            if n.time < prev || n.time > pos {
                continue;
            }
            let player = n.data < STRUMLINE_SIZE;
            if player && self.vol[1] > 0.0 {
                sounds.push(("hitNotePlayer", self.vol[1] / 100.0));
            } else if !player && self.vol[2] > 0.0 {
                sounds.push(("hitNoteOpponent", self.vol[2] / 100.0));
            }
            // `CharacterPlayer.onNoteHit`.
            let dir = funkin_core::play::NoteDirection::from_index(n.data.rem_euclid(4) as usize);
            for (i, p) in self.previews.iter_mut().enumerate() {
                if let (Some(p), Some(dir)) = (p, dir) {
                    p.ch.on_note(true, player, dir, n.kind.as_deref().unwrap_or(""));
                    if player == (i == 0) {
                        p.ch.hold_timer = -n.length / 1000.0;
                    }
                }
            }
        }
        for (s, v) in sounds {
            self.play_sfx(audio, s, v);
        }
        // `PlayAnimation` events play on the previews.
        let events: Vec<SongEventData> = self.s.events().iter().filter(|e| e.time >= prev && e.time <= pos && e.event_kind == "PlayAnimation").cloned().collect();
        for e in events {
            let target = e.value.get("target").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
            let anim = e.value.get("anim").and_then(|v| v.as_str()).unwrap_or("").to_owned();
            let force = e.value.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            let i = match target.as_str() {
                "boyfriend" | "bf" | "player" => 0,
                "dad" | "opponent" => 1,
                _ => continue,
            };
            if let Some(p) = &mut self.previews[i] {
                p.ch.actor.play(&anim, force, false);
            }
        }
    }

    // ------------------------------------------------------------------
    // Scrolling (`scrollPositionInPixels` / `playheadPositionInPixels`)
    // ------------------------------------------------------------------

    pub(crate) fn song_px(&self) -> f64 {
        self.s.song_length_in_pixels()
    }

    /// `set_scrollPositionInPixels`.
    pub(crate) fn set_scroll(&mut self, v: f64) {
        let len = self.song_px();
        let mut v = v;
        if v < 0.0 {
            // If we're scrolling up, and we hit the top, move the playhead up.
            if self.playhead_px > 0.0 {
                self.playhead_px -= self.scroll_px - v;
                self.playhead_px = self.playhead_px.max(0.0);
            }
            v = 0.0;
        }
        if v + self.playhead_px < 0.0 {
            self.playhead_px = -v;
        }
        if v + self.playhead_px > len {
            self.playhead_px = len - v;
        }
        if v > len {
            v = len;
        }
        self.scroll_px = v;
    }

    /// `set_playheadPositionInPixels`.
    pub(crate) fn set_playhead(&mut self, v: f64) {
        let len = self.song_px();
        let mut v = v;
        if self.scroll_px + v < 0.0 {
            v = -self.scroll_px;
        }
        if self.scroll_px + v > len {
            v = len - self.scroll_px;
        }
        self.playhead_px = v;
    }

    /// `easeSongToScrollPosition`: smooth-lerp toward `target`.
    pub(crate) fn ease_to(&mut self, target: f64, dt: f32) {
        let target = target.clamp(0.0, self.song_px());
        self.scroll_ease = target;
        // `MathUtil.smoothLerpPrecision(current, target, elapsed, 0.4, 1/1000)`.
        let k = 1.0 - (1.0f64 / 1000.0).powf(dt as f64 / 0.4);
        let mut v = self.scroll_px + (target - self.scroll_px) * k;
        if (v - target).abs() < 1.0 / 1000.0 {
            v = target;
        }
        self.set_scroll(v);
    }

    /// Jump straight to `px` (`moveSongToScrollPosition`).
    pub(crate) fn jump_to(&mut self, px: f64) {
        self.set_scroll(px);
        self.scroll_ease = self.scroll_px;
    }

    // ------------------------------------------------------------------
    // Input
    // ------------------------------------------------------------------

    pub fn on_key(&mut self, code: KeyCode, pressed: bool, repeat: bool, text: Option<&str>) {
        if pressed {
            self.input.keys.push((code, repeat));
            if !self.input.held.contains(&code) {
                self.input.held.push(code);
            }
            if let Some(t) = text {
                self.input.text.push_str(t);
            }
        } else {
            self.input.held.retain(|k| *k != code);
            self.input.up.push(code);
            return;
        }
        self.update_mods();
    }

    fn update_mods(&mut self) {
        let held = &self.input.held;
        self.input.mods = Mods {
            ctrl: held.iter().any(|k| matches!(k, KeyCode::ControlLeft | KeyCode::ControlRight | KeyCode::SuperLeft | KeyCode::SuperRight)),
            shift: held.iter().any(|k| matches!(k, KeyCode::ShiftLeft | KeyCode::ShiftRight)),
            alt: held.iter().any(|k| matches!(k, KeyCode::AltLeft | KeyCode::AltRight)),
        };
    }

    pub fn on_mouse_move(&mut self, x: f32, y: f32) {
        self.input.mouse = (x, y);
    }

    /// 0 left, 1 right, 2 middle.
    pub fn on_mouse_button(&mut self, button: usize, pressed: bool) {
        if button > 2 {
            return;
        }
        if pressed {
            self.input.pressed[button] = true;
            self.input.down[button] = true;
        } else {
            self.input.released[button] = true;
            self.input.down[button] = false;
        }
    }

    pub fn on_wheel(&mut self, notches: f32) {
        self.input.wheel += notches;
    }

    /// Focus lost: release the mouse and keys.
    pub fn focus_lost(&mut self) {
        self.input.down = [false; 3];
        self.input.held.clear();
        self.input.mods = Mods::default();
    }

    /// `TurboKeyHandler.activated` for a key combination held this frame.
    fn turbo_update(&mut self, dt: f32) {
        let i = &self.input;
        let ctrl = i.mods.ctrl;
        let combos: [(&'static str, bool, bool); 8] = [
            ("undo", ctrl && i.held(KeyCode::KeyZ), i.key_once(KeyCode::KeyZ)),
            ("redo", ctrl && i.held(KeyCode::KeyY), i.key_once(KeyCode::KeyY)),
            ("up", i.held(KeyCode::ArrowUp), i.key_once(KeyCode::ArrowUp)),
            ("down", i.held(KeyCode::ArrowDown), i.key_once(KeyCode::ArrowDown)),
            ("w", i.held(KeyCode::KeyW), i.key_once(KeyCode::KeyW)),
            ("s", i.held(KeyCode::KeyS), i.key_once(KeyCode::KeyS)),
            ("pageup", i.held(KeyCode::PageUp), i.key_once(KeyCode::PageUp)),
            ("pagedown", i.held(KeyCode::PageDown), i.key_once(KeyCode::PageDown)),
        ];
        self.turbo_fired.clear();
        for (id, held, just) in combos {
            if !held {
                self.turbo.remove(id);
                continue;
            }
            let t = self.turbo.entry(id).or_default();
            if just || (t.held == 0.0 && t.last_fire == 0.0) {
                *t = Turbo { held: dt.max(1e-6), last_fire: 0.0 };
                self.turbo_fired.push(id);
                continue;
            }
            t.held += dt;
            if t.held >= 0.4 && t.held - t.last_fire >= 0.1 {
                t.last_fire = t.held;
                self.turbo_fired.push(id);
            }
        }
    }

    fn turbo(&self, id: &str) -> bool {
        self.turbo_fired.contains(&id)
    }

    pub fn update(&mut self, dt: f32, gfx: &mut Gfx, registry: &SongRegistry, audio: &Audio) -> Option<EditorOutcome> {
        self.clock += dt;
        self.update_mods();
        self.turbo_update(dt);
        if self.s.audio_version != self.tracks_version {
            self.refresh_audio(audio);
        }
        self.update_welcome_music(dt, audio);
        self.update_autosave(dt);
        self.refresh_subtitles();
        self.refresh_overlapping();
        self.refresh_previews(gfx, dt);
        self.ui.theme = ui::Theme::new(self.theme_dark);

        // F4 = Quit (`quitChartEditor`, no prompt).
        if self.input.key_once(KeyCode::F4) {
            self.quit(audio);
            return self.outcome.take();
        }

        // `handleMusicPlayback`, `handleScrollKeybinds`.
        self.update_playback(audio, dt);

        // The UI first: it takes the clicks and keys it is under.
        let (used, clicked) = panels::run(self, dt, registry, audio);
        self.was_over_ui = self.mouse_over_ui;
        self.mouse_over_ui = used || clicked;
        let focused = self.ui.focus.is_some() || self.ui.popup.is_some() || self.context.is_some() || self.icon_selector.is_some();
        let dialog_open = self.dialog.is_some();

        // A right click or the wheel off the UI drops the focus.
        if self.ui.focus.is_some() && !self.mouse_over_ui && (self.input.pressed[1] || self.input.wheel != 0.0) {
            self.ui.focus = None;
        }

        if !dialog_open {
            self.handle_scroll_keybinds(audio);
        }
        self.handle_cursor(audio, dialog_open || focused);
        let over_ui = self.mouse_over_ui;
        if !(focused || over_ui) && !dialog_open {
            self.handle_snap();
            self.handle_live_input(audio);
            self.handle_edit_keybinds(audio);
        }
        if !dialog_open {
            self.handle_other_keybinds(registry, audio);
        }

        // Sounds and notices from the model.
        for n in std::mem::take(&mut self.s.sfx) {
            self.play_sfx(audio, n, 1.0);
        }
        for n in std::mem::take(&mut self.s.notices) {
            self.notifications.push((n, NOTIFICATION_DISMISS_TIME));
        }
        for n in &mut self.notifications {
            n.1 -= dt;
        }
        self.notifications.retain(|n| n.1 > 0.0);
        if let Some(c) = &mut self.copy_notif {
            c.3 += dt;
            if c.3 >= 0.5 {
                self.copy_notif = None;
            }
        }
        if let Some(c) = &mut self.copy_bounce {
            c.2 += dt;
            if c.2 >= 0.8 {
                self.copy_bounce = None;
            }
        }
        for ic in self.icons.iter_mut().flatten() {
            ic.update(dt, 1.0, true, crate::health_icon::EngineBop::Base);
        }
        self.refresh_icons(gfx);
        self.load_pixel_icons(gfx);
        self.input.next_frame();
        self.outcome.take()
    }

    /// `autoSaveTimer`: back up the chart five minutes after it changed.
    fn update_autosave(&mut self, dt: f32) {
        if !self.s.dirty {
            self.autosave_timer = None;
            return;
        }
        let t = self.autosave_timer.get_or_insert(AUTOSAVE_TIMER_DELAY_SEC);
        *t -= dt;
        if *t <= 0.0 {
            self.autosave_timer = None;
            self.autosave();
        }
    }

    /// `autoSave`: write the preferences and, with unsaved changes, a backup.
    pub(crate) fn autosave(&mut self) {
        let needs = self.s.dirty;
        self.autosave_timer = None;
        self.has_backup = needs;
        self.save_prefs();
        if needs {
            match self.write_backup() {
                Ok(p) => {
                    self.s.dirty = false;
                    self.notify(NoticeLevel::Info, "Auto-Save", &format!("Chart auto-saved to {}.", p.display()));
                }
                Err(e) => log::warn!("chart editor auto-save: {e}"),
            }
        }
    }

    /// `exportAllSongData(true, null)`: `backups/charts/chart-editor-<id>-<timestamp>.fnfc`.
    fn write_backup(&mut self) -> Result<PathBuf, String> {
        let dir = backups_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stamp = crate::overlay::timestamp().replace(' ', "-");
        let path = dir.join(format!("chart-editor-{}-{stamp}.fnfc", self.s.song_id()));
        if path.exists() {
            // `FileWriteMode.Skip`.
            return Ok(path);
        }
        self.s.prepare_save();
        let bytes = self.s.song.write_fnfc().map_err(|e| e.to_string())?;
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// `onWindowClose`: back up unsaved changes.
    pub fn on_window_close(&mut self) {
        let needs = self.s.dirty;
        self.has_backup = needs;
        self.save_prefs();
        if needs {
            if let Err(e) = self.write_backup() {
                log::warn!("chart editor backup: {e}");
            }
        }
    }

    /// `quitChartEditor`.
    pub(crate) fn quit(&mut self, audio: &Audio) {
        self.autosave();
        self.stop_playback(audio);
        self.stop_welcome_music(audio);
        self.outcome = Some(EditorOutcome::Quit);
    }

    /// File > Exit / Ctrl+Q: ask first with unsaved changes.
    pub(crate) fn request_quit(&mut self, audio: &Audio) {
        if self.s.dirty {
            self.open_dialog_kind(DialogKind::Message(MessageKind::Leave), true);
        } else {
            self.quit(audio);
        }
    }

    /// `loadSubtitles`: `songs/<id>/subtitles/song-lyrics[-<variation>].srt`.
    fn refresh_subtitles(&mut self) {
        let key = (self.s.song_id().to_owned(), self.s.selected_variation.clone());
        if self.subtitles_key == key {
            return;
        }
        self.subtitles_key = key;
        self.subtitles.clear();
        let id = self.s.song_id();
        if id.is_empty() {
            return;
        }
        let var = &self.s.selected_variation;
        let suffix = if var.is_empty() || var == "default" { String::new() } else { format!("-{var}") };
        let p = self.assets.root().join("data").join("songs").join(id).join("subtitles").join(format!("song-lyrics{suffix}.srt"));
        if let Ok(text) = funkin_core::vfs::read_to_string(&p) {
            self.subtitles = crate::play::parse_srt(&text);
        }
    }

    /// `currentOverlappingNotes` (`listStackedNotes` with `stackedNoteThreshold`).
    fn refresh_overlapping(&mut self) {
        let key = (self.s.display_version, self.s.stacked_note_threshold.to_bits(), self.s.selected_variation.clone(), self.s.selected_difficulty.clone());
        if self.overlap_key == key {
            return;
        }
        self.overlap_key = key;
        self.overlapping = util::list_stacked_notes(self.s.notes(), self.s.stacked_note_threshold, false, None, &self.s.conductor);
    }

    /// Load (or swap) the characters in open preview toolboxes and animate them.
    fn refresh_previews(&mut self, gfx: &mut Gfx, dt: f32) {
        let meta = self.s.metadata_or_default();
        let chars = [meta.play_data.characters.player.clone(), meta.play_data.characters.opponent.clone()];
        for i in 0..2 {
            let open = if i == 0 { self.win.player_preview.open } else { self.win.opponent_preview.open };
            if !open {
                self.previews[i] = None;
                continue;
            }
            if self.previews[i].as_ref().map(|p| p.id.as_str()) != Some(chars[i].as_str()) && self.preview_failed[i] != chars[i] {
                let kind = if i == 0 { crate::world::CharType::Bf } else { crate::world::CharType::Dad };
                self.previews[i] = match crate::world::Character::preview(gfx, &self.assets, &chars[i], kind) {
                    Ok((ch, _)) => Some(Preview { ch, id: chars[i].clone() }),
                    Err(e) => {
                        log::warn!("preview character {}: {e}", chars[i]);
                        None
                    }
                };
                if self.previews[i].is_none() {
                    // Don't retry every frame.
                    self.preview_failed[i] = chars[i].clone();
                    continue;
                }
            }
            let step_ms = self.s.conductor.step_length_ms();
            if let Some(p) = &mut self.previews[i] {
                p.ch.update(dt as f64, step_ms, false, false);
                // `charPreviewToolbox.width = charPlayer.width + 32; height = charPlayer.height + 64`.
                let [w, h] = p.ch.actor.size();
                let win = if i == 0 { &mut self.win.player_preview } else { &mut self.win.opponent_preview };
                if !win.collapsed {
                    win.rect[2] = (w + 32.0).round();
                    win.rect[3] = (h + 64.0).round().max(200.0);
                }
            }
        }
    }

    fn refresh_icons(&mut self, gfx: &mut Gfx) {
        let meta = self.s.metadata_or_default();
        let chars = [meta.play_data.characters.player.clone(), meta.play_data.characters.opponent.clone()];
        for i in 0..2 {
            if self.icon_chars[i] != chars[i] {
                self.icon_chars[i] = chars[i].clone();
                self.icons[i] = HealthIcon::load(gfx, &self.assets, &chars[i], i == 0).map(|mut ic| {
                    ic.snap_size(0.5);
                    ic
                });
            }
        }
    }

    /// `freeplay/icons/<id>pixel` for the icon buttons: the longest prefix of the id that has one.
    fn load_pixel_icons(&mut self, gfx: &mut Gfx) {
        for id in std::mem::take(&mut self.pixel_icon_wanted) {
            if self.pixel_icons.contains_key(&id) {
                continue;
            }
            let mut tex = None;
            let mut key = id.clone();
            loop {
                let spec = format!("freeplay/icons/{key}pixel");
                if funkin_core::vfs::is_file(&self.assets.image_path(&spec)) {
                    tex = self.assets.texture(gfx, &spec).ok();
                    break;
                }
                match key.rfind('-') {
                    Some(i) => key.truncate(i),
                    None => break,
                }
            }
            self.pixel_icons.insert(id, tex);
        }
    }

    // ------------------------------------------------------------------
    // Editing helpers
    // ------------------------------------------------------------------

    /// `CopyItemsCommand`: the clipboard, the bounce and the "Copied" text.
    pub(crate) fn copy(&mut self) {
        let (notes, events) = (self.s.note_selection.clone(), self.s.event_selection.clone());
        let first = notes.iter().map(|n| n.time).chain(events.iter().map(|e| e.time)).fold(f64::INFINITY, f64::min);
        let first = if first.is_finite() { Some(first as i64) } else { None };
        let items = ClipboardItems { valid: Some(true), notes: util::build_note_clipboard(&notes, first), events: util::build_event_clipboard(&events, first) };
        let text = items.to_json();
        self.clipboard_fallback = text.clone();
        if let Ok(mut c) = arboard::Clipboard::new() {
            let _ = c.set_text(text);
        }
        if notes.is_empty() && events.is_empty() {
            return;
        }
        let mut s = String::new();
        if !notes.is_empty() {
            s += &format!("{} note{}", notes.len(), if notes.len() > 1 { "s" } else { "" });
            if !events.is_empty() {
                s += " and ";
            }
        }
        if !events.is_empty() {
            s += &format!("{} event{}", events.len(), if events.len() > 1 { "s" } else { "" });
        }
        let (mx, my) = self.input.mouse;
        self.copy_notif = Some((format!("Copied {s} to clipboard"), mx, my - 16.0, 0.0));
        self.copy_bounce = Some((notes, events, 0.0));
    }

    pub(crate) fn cut(&mut self) {
        let (notes, events) = (self.s.note_selection.clone(), self.s.event_selection.clone());
        self.copy();
        self.copy_notif = None;
        self.copy_bounce = None;
        self.s.perform(Command::CutItems { notes, events });
    }

    /// Ctrl+V: at the snapped playhead; unsnapped (Shift) exactly there.
    pub(crate) fn paste(&mut self, unsnapped: bool) {
        let text = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok()).unwrap_or_else(|| self.clipboard_fallback.clone());
        let items = ClipboardItems::from_json(&text);
        let target = if unsnapped {
            self.s.conductor.step_time_in_ms((self.scroll_px + self.playhead_px) / G as f64)
        } else {
            let step = (self.scroll_px + self.playhead_px) / G as f64;
            let r = self.s.snap_ratio();
            self.s.conductor.step_time_in_ms((step / r).floor() * r)
        };
        self.s.perform(Command::paste(target, items));
    }

    /// Delete: by what is selected.
    pub(crate) fn delete_selection(&mut self) {
        let (notes, events) = (self.s.note_selection.clone(), self.s.event_selection.clone());
        match (notes.is_empty(), events.is_empty()) {
            (false, false) => self.s.perform(Command::RemoveItems { notes, events }),
            (false, true) => self.s.perform(Command::RemoveNotes { notes }),
            (true, false) => self.s.perform(Command::RemoveEvents { events }),
            _ => {}
        }
    }

    /// Shift+Delete.
    pub(crate) fn delete_stacked(&mut self) {
        if self.s.note_selection.is_empty() && !self.s.event_selection.is_empty() {
            let events = self.s.event_selection.clone();
            self.s.perform(Command::RemoveEvents { events });
        } else {
            let notes = (!self.s.note_selection.is_empty()).then(|| self.s.note_selection.clone());
            self.s.perform(Command::RemoveStackedNotes { notes, overlapped: vec![], removed: vec![] });
        }
    }

    /// `MirrorNotesCommand(selection, within, !within, x, y)`.
    pub(crate) fn mirror(&mut self, x: bool, y: bool) {
        let notes = self.s.note_selection.clone();
        let w = self.mirror_within_strumline;
        self.s.perform(Command::mirror(notes, w, !w, x, y));
    }

    pub(crate) fn flip(&mut self) {
        let notes = self.s.note_selection.clone();
        self.s.perform(Command::flip(notes));
    }

    /// `incrementDifficulty`.
    pub(crate) fn increment_difficulty(&mut self, d: i32, audio: &Audio) {
        self.stop_playback(audio);
        self.s.increment_difficulty(d);
    }

    pub(crate) fn build_playtest(&mut self, minimal: bool, audio: &Audio) {
        self.stop_playback(audio);
        // `hideAllToolboxes`.
        for t in [Toolbox::Difficulty, Toolbox::Metadata, Toolbox::Offsets, Toolbox::NoteData, Toolbox::EventData, Toolbox::Freeplay, Toolbox::Playtest, Toolbox::PlayerPreview, Toolbox::OpponentPreview] {
            self.win.get(t).open = false;
        }
        self.autosave();
        let mut variations = std::collections::BTreeMap::new();
        for v in self.s.available_variations() {
            if let (Some(m), Some(c)) = (self.s.song.metadata.get(&v), self.s.song.charts.get(&v)) {
                variations.insert(v.clone(), funkin_core::song::SongVariation { metadata: m.clone(), chart: c.clone() });
            }
        }
        let id = if self.s.song_id().is_empty() { self.s.default_song_id() } else { self.s.song_id().to_owned() };
        let t = self.tracks.as_ref();
        let pcm = |x: Option<&Arc<Track>>| x.map(|t| t.pcm.clone());
        let playtest = crate::play::Playtest {
            song: funkin_core::song::Song { id: id.clone(), variations },
            inst: pcm(t.and_then(|t| t.inst.as_ref())),
            player_voices: pcm(t.and_then(|t| t.player.as_ref())).into_iter().collect(),
            opponent_voices: pcm(t.and_then(|t| t.opponent.as_ref())).into_iter().collect(),
            minimal,
            song_scripts: self.pt_scripts,
            volumes: self.pt_audio.then(|| [(self.vol[3] / 100.0) as f32, (self.vol[4] / 100.0) as f32, (self.vol[5] / 100.0) as f32]),
        };
        let request = funkin_core::state::PlayRequest {
            song_id: id,
            difficulty: self.s.selected_difficulty.clone(),
            variation: self.s.selected_variation.clone(),
            playlist: vec![],
            is_story: false,
            level_id: None,
            instrumental: None,
        };
        let start_ms = if self.pt_start_time { self.playhead_ms().max(0.0) } else { 0.0 };
        self.outcome = Some(EditorOutcome::Playtest(Box::new(PlaytestRequest {
            request,
            playtest,
            practice: self.pt_practice,
            botplay: self.pt_botplay,
            start_ms,
            show_results: self.pt_results,
        })));
    }

    /// Back from a playtest.
    pub fn resume(&mut self, audio: &Audio) {
        audio.stop();
        audio.set_paused(false);
        self.playing = false;
        self.welcome_music = false;
        self.welcome_track = None;
        self.input = Input::default();
        self.fade_in_welcome_music(WELCOME_MUSIC_FADE_IN_DELAY, WELCOME_MUSIC_FADE_IN_DURATION);
    }

    // ------------------------------------------------------------------
    // Keyboard
    // ------------------------------------------------------------------

    /// `handleScrollKeybinds`.
    fn handle_scroll_keybinds(&mut self, audio: &Audio) {
        if (self.ui.focus.is_some() || self.mouse_over_ui) && self.playbar_pressed.is_none() {
            return;
        }
        let i = self.input.clone();
        let mut scroll = 0.0f64;
        let mut playhead = 0.0f64;
        let mut pause = false;
        if let Some(a) = self.scroll_anchor {
            scroll = 0.2 * (i.mouse.1 - a.1) as f64;
            pause = true;
        }
        if i.wheel != 0.0 {
            scroll = -50.0 * i.wheel as f64;
            pause = true;
        }
        let none = self.live_input == LiveInput::None;
        if self.turbo("up") && none {
            scroll = -(G as f64) * 4.0;
            pause = true;
        }
        if self.turbo("down") && none {
            scroll = G as f64 * 4.0;
            pause = true;
        }
        if self.turbo("w") && none && !i.mods.ctrl {
            scroll = -(G as f64) * 4.0;
            pause = true;
        }
        if self.turbo("s") && none && !i.mods.ctrl {
            scroll = G as f64 * 4.0;
            pause = true;
        }
        let c = &self.s.conductor;
        let pos_ms = self.playhead_ms();
        let jump_up = || {
            let m = c.current_measure_time;
            let floored = c.measure_time_in_ms(m.floor());
            let step_len = c.step_length_ms();
            let target = if pos_ms >= floored - 1.0 && pos_ms <= floored + step_len { c.measure_time_in_ms((m - 1.0).floor()) } else { floored };
            (c.time_in_steps(target) - c.time_in_steps(pos_ms)) * G as f64
        };
        let jump_down = || {
            let target = c.measure_time_in_ms((c.current_measure_time + 1.0001).floor());
            (c.time_in_steps(target) - c.time_in_steps(pos_ms)) * G as f64
        };
        let pressed = self.playbar_pressed.take();
        if self.turbo("pageup") || pressed == Some("playbarBack") {
            scroll = jump_up();
            pause = true;
        }
        if self.turbo("pagedown") || pressed == Some("playbarForward") {
            scroll = jump_down();
            pause = true;
        }
        if i.mods.shift {
            scroll *= 2.0;
        }
        if i.mods.ctrl {
            scroll /= 4.0;
        }
        if i.mods.alt {
            playhead = scroll;
            scroll = 0.0;
            pause = false;
        }
        if (!i.mods.shift && i.key_once(KeyCode::Home)) || pressed == Some("playbarStart") {
            scroll = -self.scroll_px;
            playhead = -self.playhead_px;
            pause = true;
        }
        if (!i.mods.shift && i.key_once(KeyCode::End)) || pressed == Some("playbarEnd") {
            scroll = self.song_px() - self.scroll_px;
            pause = true;
        }
        if pressed == Some("playbarPlay") {
            self.toggle_playback(audio);
        }
        if pause && self.playing {
            self.stop_playback(audio);
        }
        if playhead != 0.0 {
            self.set_playhead(self.playhead_px + playhead);
        }
        if scroll != 0.0 {
            self.scroll_ease += scroll;
        }
    }

    /// `handleSnap`.
    fn handle_snap(&mut self) {
        if self.live_input != LiveInput::None || self.input.mods.ctrl {
            return;
        }
        let n = SNAP_QUANTS.len();
        if self.input.key_once(KeyCode::ArrowLeft) {
            self.s.snap_index = (self.s.snap_index + n - 1) % n;
        }
        if self.input.key_once(KeyCode::ArrowRight) {
            self.s.snap_index = (self.s.snap_index + 1) % n;
        }
    }

    /// `handleEditKeybinds`.
    fn handle_edit_keybinds(&mut self, audio: &Audio) {
        let i = self.input.clone();
        let m = i.mods;
        let once = |c: KeyCode| i.key_once(c);
        if self.turbo("undo") {
            self.stop_playback(audio);
            self.s.undo();
        }
        if self.turbo("redo") {
            self.stop_playback(audio);
            self.s.redo();
        }
        if m.ctrl && once(KeyCode::KeyC) {
            self.copy();
        }
        if m.ctrl && once(KeyCode::KeyX) {
            self.cut();
        }
        if m.ctrl && once(KeyCode::KeyV) {
            self.paste(m.shift);
        }
        if once(KeyCode::Delete) {
            if m.shift {
                self.delete_stacked();
            } else {
                self.delete_selection();
            }
        }
        if m.ctrl && once(KeyCode::KeyF) {
            self.flip();
        }
        if m.ctrl && once(KeyCode::KeyM) {
            match (m.shift, m.alt) {
                (true, true) => self.mirror(true, true),
                (true, false) => self.mirror(true, false),
                (false, true) => self.mirror(false, true),
                _ => {}
            }
        }
        if m.ctrl && once(KeyCode::KeyA) {
            match (m.alt, m.shift) {
                (false, false) => self.s.perform(Command::select_all(true, false)),
                (false, true) => {
                    let notes = self.s.notes().to_vec();
                    self.s.perform(Command::SelectItems { notes, events: vec![] });
                }
                (true, false) => self.s.perform(Command::select_all(false, true)),
                (true, true) => {
                    let events = self.s.events().to_vec();
                    self.s.perform(Command::SelectItems { notes: vec![], events });
                }
            }
        }
        if m.ctrl && once(KeyCode::KeyI) {
            self.s.perform(Command::invert_selection());
        }
        if m.ctrl && once(KeyCode::KeyD) {
            self.s.perform(Command::deselect_all());
        }
        if m.shift && once(KeyCode::Home) {
            let t = self.playhead_ms();
            self.s.perform(Command::select_between(t, true, !m.ctrl));
        }
        if m.shift && once(KeyCode::End) {
            let t = self.playhead_ms();
            self.s.perform(Command::select_between(t, false, !m.ctrl));
        }
    }

    /// File, view, test, help and audio keybinds.
    fn handle_other_keybinds(&mut self, registry: &SongRegistry, audio: &Audio) {
        let _ = registry;
        let i = self.input.clone();
        let m = i.mods;
        let once = |c: KeyCode| i.key_once(c);
        let typing = self.ui.focus.is_some();
        // File
        if m.ctrl && !m.shift && !m.alt && once(KeyCode::KeyN) {
            self.open_welcome(true);
        }
        if m.ctrl && once(KeyCode::KeyO) {
            self.open_dialog_kind(DialogKind::UploadChart, true);
        }
        if m.ctrl && once(KeyCode::KeyS) {
            if self.current_file.is_none() || m.shift {
                self.save_as();
            } else {
                self.save();
            }
        }
        if m.ctrl && once(KeyCode::KeyQ) {
            self.request_quit(audio);
        }
        if typing {
            return;
        }
        // View
        if m.ctrl && self.live_input == LiveInput::None {
            if once(KeyCode::ArrowLeft) {
                self.increment_difficulty(-1, audio);
            }
            if once(KeyCode::ArrowRight) {
                self.increment_difficulty(1, audio);
            }
        }
        // Test
        if (once(KeyCode::Enter) || once(KeyCode::NumpadEnter)) && !self.mouse_over_ui {
            self.build_playtest(m.shift, audio);
        }
        // Help
        if once(KeyCode::F1) {
            self.open_dialog_kind(DialogKind::UserGuide(0), true);
        }
        // Audio: Space plays / pauses.
        if once(KeyCode::Space) && !self.mouse_over_ui {
            self.toggle_playback(audio);
        }
        if m.shift && !m.ctrl {
            // `toggleAudioVolume`: off, else back to what it was (or 100).
            let toggle = |v: &mut f64, old: &mut f64| {
                if *v == 0.0 {
                    *v = if *old > 0.0 { *old } else { 100.0 };
                } else {
                    *old = *v;
                    *v = 0.0;
                }
            };
            let mut changed = false;
            for (key, idx) in [(KeyCode::KeyM, 0), (KeyCode::KeyI, 3), (KeyCode::KeyB, 4), (KeyCode::KeyD, 5)] {
                if once(key) {
                    let mut old = self.prev_vol[idx];
                    toggle(&mut self.vol[idx], &mut old);
                    self.prev_vol[idx] = old;
                    changed = true;
                }
            }
            if once(KeyCode::KeyV) {
                // Both vocals: on if either is off.
                let off = self.vol[4] == 0.0 || self.vol[5] == 0.0;
                for idx in [4, 5] {
                    if off {
                        if self.vol[idx] == 0.0 {
                            self.vol[idx] = if self.prev_vol[idx] > 0.0 { self.prev_vol[idx] } else { 100.0 };
                        }
                    } else {
                        self.prev_vol[idx] = self.vol[idx];
                        self.vol[idx] = 0.0;
                    }
                }
                changed = true;
            }
            if once(KeyCode::KeyH) {
                let off = self.vol[1] == 0.0 || self.vol[2] == 0.0;
                for idx in [1, 2] {
                    if off {
                        if self.vol[idx] == 0.0 {
                            self.vol[idx] = if self.prev_vol[idx] > 0.0 { self.prev_vol[idx] } else { 100.0 };
                        }
                    } else {
                        self.prev_vol[idx] = self.vol[idx];
                        self.vol[idx] = 0.0;
                    }
                }
                changed = true;
            }
            if changed {
                self.apply_volumes();
                self.save_prefs();
            }
        }
    }

    // ------------------------------------------------------------------
    // Live input (`handlePlayhead`)
    // ------------------------------------------------------------------

    fn handle_live_input(&mut self, audio: &Audio) {
        let _ = audio;
        let i = self.input.clone();
        let m = i.mods;
        // Comma / period: a FocusCamera event at the playhead (Shift removes it).
        for (key, ch) in [(KeyCode::Comma, 1i64), (KeyCode::Period, 0)] {
            if i.key_once(key) && !m.ctrl {
                self.place_focus_camera(ch, m.shift, m.ctrl);
            }
        }
        if self.live_input == LiveInput::None {
            return;
        }
        let keys = *self.live_input.keys();
        for (col, key) in keys.iter().enumerate() {
            if i.key_once(*key) && !m.ctrl && !m.alt {
                self.place_note_at_playhead(col as i32, m.shift, m.ctrl);
            }
            if i.key_up(*key) || (self.live_held[col].is_some() && !i.held(*key)) {
                self.finish_live_note(col);
            }
        }
        // Ghost holds grow with the playhead.
        for col in 0..8 {
            if let Some(n) = &self.live_held[col] {
                let steps = self.snapped_playhead_step() - self.s.conductor.time_in_steps(n.time);
                if steps.floor() > self.live_len[col].floor() && steps > 0.0 {
                    self.stretchy();
                }
                self.live_len[col] = steps.max(0.0);
            }
        }
    }

    fn snapped_playhead_step(&self) -> f64 {
        let r = self.s.snap_ratio();
        (((self.scroll_px + self.playhead_px) / G as f64) / r).floor() * r
    }

    /// `placeNoteAtPlayhead`.
    fn place_note_at_playhead(&mut self, col: i32, shift: bool, ctrl: bool) {
        let step = self.snapped_playhead_step();
        let c = &self.s.conductor;
        let t0 = c.step_time_in_ms(step);
        let t1 = c.step_time_in_ms(step + self.s.snap_ratio());
        let found: Vec<SongNoteData> = self.s.notes().iter().filter(|n| n.data == col && n.time >= t0 && n.time <= t1).cloned().collect();
        if shift {
            if !found.is_empty() {
                self.s.perform(Command::RemoveNotes { notes: found });
            }
        } else if found.is_empty() {
            let n = SongNoteData { time: t0, data: col, length: 0.0, kind: self.s.note_kind_to_place.clone(), params: self.s.note_params_to_place.clone() };
            self.s.perform(Command::add_notes(vec![n.clone()], ctrl));
            self.live_held[col as usize] = Some(n);
            self.live_len[col as usize] = 0.0;
        }
    }

    /// `finishPlaceNoteAtPlayhead`.
    fn finish_live_note(&mut self, col: usize) {
        let Some(n) = self.live_held[col].take() else { return };
        let step = self.snapped_playhead_step();
        let len = self.s.conductor.step_time_in_ms(step) - n.time;
        self.live_len[col] = 0.0;
        if len < self.s.conductor.step_length_ms() {
            return;
        }
        self.s.sfx.push("stretchSNAP_UI");
        self.s.perform(Command::ExtendNoteLength { note: n, new_length: len });
    }

    /// The ghost hold of a live note being held (steps).
    pub(crate) fn live_ghost(&self, col: usize) -> Option<(&SongNoteData, f64)> {
        self.live_held[col].as_ref().map(|n| (n, self.live_len[col]))
    }

    /// `placeEventAtPlayhead(isOpponent)`: FocusCamera on a character.
    fn place_focus_camera(&mut self, character: i64, shift: bool, ctrl: bool) {
        let step = self.snapped_playhead_step();
        let c = &self.s.conductor;
        let t0 = c.step_time_in_ms(step);
        let t1 = c.step_time_in_ms(step + self.s.snap_ratio());
        let found: Vec<SongEventData> = self
            .s
            .events()
            .iter()
            .filter(|e| e.time >= t0 && e.time <= t1 && e.event_kind == "FocusCamera" && e.value.get("char").and_then(|v| v.as_i64()) == Some(character))
            .cloned()
            .collect();
        if shift {
            if !found.is_empty() {
                self.s.perform(Command::RemoveEvents { events: found });
            }
        } else if found.is_empty() {
            let ev = SongEventData { time: t0, event_kind: "FocusCamera".into(), value: serde_json::json!({ "char": character }) };
            self.s.perform(Command::AddEvents { events: vec![ev], append: ctrl });
        }
    }

    // ------------------------------------------------------------------
    // Mouse (`handleCursor`)
    // ------------------------------------------------------------------

    pub(crate) fn grid_top(&self) -> f32 {
        GRID_INITIAL_Y_POS - self.scroll_px as f32
    }

    /// Screen y of a time.
    pub(crate) fn y_of_ms(&self, ms: f64) -> f32 {
        self.grid_top() + (self.s.conductor.time_in_steps(ms) * G as f64) as f32
    }

    /// The grid's visible rect (`gridTiledSprite`, clipped to the song).
    fn grid_rect(&self) -> [f32; 4] {
        [GRID_X_POS, self.grid_top(), GRID_W, self.song_px() as f32]
    }

    /// The note sprite under `p` (a 40×40 cell).
    fn note_at(&self, p: (f32, f32)) -> Option<SongNoteData> {
        let col = ((p.0 - GRID_X_POS) / G).floor() as i32;
        if !(0..EVENT_COLUMN).contains(&col) {
            return None;
        }
        let data = swap_column(col);
        self.s.notes().iter().find(|n| n.data == data && {
            let y = self.y_of_ms(n.time);
            p.1 >= y && p.1 < y + G
        }).cloned()
    }

    /// The hold trail under `p` (`ChartEditorHoldNoteSprite`).
    fn hold_at(&self, p: (f32, f32)) -> Option<SongNoteData> {
        let col = ((p.0 - GRID_X_POS) / G).floor() as i32;
        if !(0..EVENT_COLUMN).contains(&col) {
            return None;
        }
        let data = swap_column(col);
        let cx = GRID_X_POS + col as f32 * G + G / 2.0;
        if (p.0 - cx).abs() > G / 4.0 {
            return None;
        }
        self.s.notes().iter().find(|n| n.data == data && n.length > 0.0 && {
            let y0 = self.y_of_ms(n.time) + G / 2.0;
            let y1 = self.y_of_ms(n.time + n.length) + G / 2.0;
            p.1 >= y0 && p.1 < y1
        }).cloned()
    }

    fn event_at(&self, p: (f32, f32)) -> Option<SongEventData> {
        let col = ((p.0 - GRID_X_POS) / G).floor() as i32;
        if col != EVENT_COLUMN {
            return None;
        }
        self.s.events().iter().find(|e| {
            let y = self.y_of_ms(e.time);
            p.1 >= y && p.1 < y + G
        }).cloned()
    }

    fn over_selection_square(&self, p: (f32, f32)) -> bool {
        self.s.note_selection.iter().any(|n| {
            let x = GRID_X_POS + swap_column(n.data) as f32 * G;
            let y = self.y_of_ms(n.time);
            inside([x, y, G, G], p)
        }) || self.s.event_selection.iter().any(|e| {
            let y = self.y_of_ms(e.time);
            inside([GRID_X_POS + EVENT_COLUMN as f32 * G, y, G, G], p)
        })
    }

    /// The selection box on screen, if dragging one.
    pub(crate) fn selection_box(&self) -> Option<[f32; 4]> {
        let s = self.selection_box_start?;
        let (mx, my) = self.input.mouse;
        let grid = self.grid_rect();
        let (cx, cy) = (mx - grid[0], my - grid[1]);
        let (sx, sy) = (s.0 - grid[0], s.1 - grid[1]);
        if (cx - sx).abs() <= DRAG_THRESHOLD && (cy - sy).abs() <= DRAG_THRESHOLD {
            return None;
        }
        let y = s.1.max(0.0).min(my);
        Some([mx.min(s.0), y, (mx - s.0).abs(), (my - s.1.clamp(0.0, 720.0)).abs()])
    }

    fn handle_cursor(&mut self, audio: &Audio, ui_busy: bool) {
        use winit::window::CursorIcon;
        let i = self.input.clone();
        let p = i.mouse;
        let m = i.mods;
        if i.pressed[0] {
            self.s.sfx.push("ClickDown");
        }
        if i.released[0] {
            self.s.sfx.push("ClickUp");
        }
        let over_ui = self.mouse_over_ui;
        let should_handle = !(ui_busy || self.playbar_head_dragging) || self.selection_box_start.is_some() || self.drag_note.is_some() || self.drag_event.is_some();
        self.ghost = None;
        if !should_handle {
            self.cursor_icon = CursorIcon::Default;
            return;
        }
        let mut cursor: Option<CursorIcon> = None;
        let grid = self.grid_rect();
        let over_grid = inside(grid, p) && !over_ui;
        let note = if over_grid { self.note_at(p) } else { None };
        let event = if over_grid && note.is_none() { self.event_at(p) } else { None };
        let hold = if over_grid && note.is_none() && event.is_none() { self.hold_at(p) } else { None };
        let cx = p.0 - grid[0];
        let cy = p.1 - grid[1];
        let half = GRID_SELECTION_BORDER_WIDTH / 2.0;
        let over_border = over_grid && (cx % G < half || cx % G > G - half || cy % G < half || cy % G > G - half);
        let over_selection = over_grid && self.over_selection_square(p);
        let icon_rects = self.health_icon_rects();
        let over_icons = icon_rects.iter().flatten().any(|r| inside(*r, p));
        self.hover = Hover { note: note.clone(), event: event.clone(), hold: hold.clone(),  };

        if i.pressed[2] {
            if self.scroll_anchor.is_none() {
                self.scroll_anchor = Some(p);
                self.selection_box_start = None;
            } else {
                self.scroll_anchor = None;
            }
        }
        // Right click on the playhead: a new time change.
        let ph_y = GRID_INITIAL_Y_POS + self.playhead_px as f32;
        let playhead_r = [GRID_X_POS - PLAYHEAD_SCROLL_AREA_WIDTH, ph_y - 2.5, GRID_W + PLAYHEAD_SCROLL_AREA_WIDTH, PLAYHEAD_HEIGHT + 5.0];
        if i.pressed[1] && inside(playhead_r, p) && !over_ui {
            let idx = self.current_time_change_index();
            let t = self.playhead_ms();
            self.s.perform(Command::add_time_change(idx, t));
            let label = self.s.undo_history.last().map(|c| c.label()).unwrap_or_default();
            self.notify(NoticeLevel::Success, "New Time Change", &format!("{label} ms"));
        }
        let scroll_area = [GRID_X_POS - PLAYHEAD_SCROLL_AREA_WIDTH, MENU_BAR_HEIGHT + GRID_TOP_PAD, G, 597.0];
        let preview_r = [NOTE_PREVIEW_X_POS, NOTE_PREVIEW_Y_POS, NOTE_PREVIEW_W, NOTE_PREVIEW_H];
        if i.pressed[0] {
            if self.scroll_anchor.is_some() {
                self.scroll_anchor = None;
            } else if inside(scroll_area, p) && !over_ui {
                self.playhead_area_pressed = true;
                if self.playing {
                    self.was_playing = true;
                    self.stop_playback(audio);
                }
            } else if inside(preview_r, p) && !over_ui {
                self.preview_drag_start = Some(p);
            } else if !over_ui && (!over_grid || over_border) {
                self.selection_box_start = Some(p);
                cursor = Some(CursorIcon::Crosshair);
            }
        }
        if self.playhead_area_pressed && !i.down[0] {
            self.playhead_area_pressed = false;
            if std::mem::take(&mut self.was_playing) {
                self.start_playback(audio);
            }
        }
        if self.preview_drag_start.is_some() && !i.down[0] {
            self.preview_drag_start = None;
            if std::mem::take(&mut self.was_playing) {
                self.start_playback(audio);
            }
        }
        if self.playhead_area_pressed {
            self.set_playhead((p.1 - GRID_INITIAL_Y_POS) as f64);
            cursor.get_or_insert(CursorIcon::Grabbing);
        }

        let c = &self.s.conductor;
        let frac_step = (cy / G) as f64;
        let cursor_ms = c.step_time_in_ms(frac_step);
        let r = self.s.snap_ratio();
        let snapped_step = (frac_step / r).floor() * r;
        let snapped_ms = c.step_time_in_ms(snapped_step);
        let grid_pos = (cx / G).floor() as i32;
        let column = swap_column(grid_pos.clamp(0, EVENT_COLUMN));

        if let Some(start) = self.selection_box_start {
            let (sx, sy) = (start.0 - grid[0], start.1 - grid[1]);
            let dragged = (cx - sx).abs() > DRAG_THRESHOLD || (cy - sy).abs() > DRAG_THRESHOLD;
            if dragged {
                if i.released[0] || !i.down[0] {
                    let ms_start = c.step_time_in_ms((sy / G).floor() as f64);
                    let (c0, c1) = ((cx / G).floor() as i32, (sx / G).floor() as i32);
                    let cols: Vec<i32> = (c0.min(c1)..=c0.max(c1))
                        .map(|g| if g >= EVENT_COLUMN { EVENT_COLUMN } else if g >= STRUMLINE_SIZE { g - STRUMLINE_SIZE } else if g >= 0 { g + STRUMLINE_SIZE } else { -1 })
                        .collect();
                    let (t0, t1) = (ms_start.min(cursor_ms), ms_start.max(cursor_ms));
                    let notes: Vec<SongNoteData> = self.s.notes().iter().filter(|n| n.time >= t0 && n.time <= t1 && cols.contains(&n.data)).cloned().collect();
                    let events: Vec<SongEventData> = if cols.contains(&EVENT_COLUMN) { self.s.events().iter().filter(|e| e.time >= t0 && e.time <= t1).cloned().collect() } else { vec![] };
                    if !notes.is_empty() || !events.is_empty() {
                        if m.ctrl {
                            self.s.perform(Command::SelectItems { notes, events });
                        } else {
                            self.s.perform(Command::set_selection(notes, events));
                        }
                    } else if !m.ctrl && !self.was_over_ui && (!self.s.note_selection.is_empty() || !self.s.event_selection.is_empty()) {
                        self.s.perform(Command::deselect_all());
                    }
                    self.selection_box_start = None;
                } else {
                    if p.1 < MENU_BAR_HEIGHT {
                        self.scroll_ease -= (MENU_BAR_HEIGHT - p.1) as f64 * 0.5;
                    } else if p.1 > PLAYBAR_HEAD_Y {
                        self.scroll_ease += (p.1 - PLAYBAR_HEAD_Y) as f64 * 0.5;
                    }
                    cursor = Some(CursorIcon::Crosshair);
                }
            } else if i.released[0] || !i.down[0] {
                self.selection_box_start = None;
                if over_grid {
                    if m.ctrl {
                        self.toggle_item(note.or(hold), event);
                    } else if let Some(n) = note.clone().or(hold.clone()) {
                        self.s.perform(Command::set_selection(vec![n], vec![]));
                    } else if let Some(e) = event.clone() {
                        self.s.perform(Command::set_selection(vec![], vec![e]));
                    } else if !self.was_over_ui && (!self.s.note_selection.is_empty() || !self.s.event_selection.is_empty()) {
                        self.s.perform(Command::deselect_all());
                    }
                } else if !m.ctrl && !self.was_over_ui && (!self.s.note_selection.is_empty() || !self.s.event_selection.is_empty()) {
                    self.s.perform(Command::deselect_all());
                }
            }
        } else if self.preview_drag_start.is_some() {
            if self.playing {
                self.was_playing = true;
                self.stop_playback(audio);
            }
            cursor = Some(CursorIcon::Grabbing);
            let f = ((p.1 - NOTE_PREVIEW_Y_POS) / NOTE_PREVIEW_H) as f64;
            let target = f * self.song_px();
            self.scroll_ease = target;
        } else if self.scroll_anchor.is_some() {
            cursor = Some(CursorIcon::AllScroll);
        } else if self.drag_note.is_some() || self.drag_event.is_some() {
            let base_step = match (&self.drag_note, &self.drag_event) {
                (Some(n), _) => c.time_in_steps(n.time),
                (_, Some(e)) => c.time_in_steps(e.time),
                _ => 0.0,
            };
            if i.released[0] || !i.down[0] {
                let ms = match (&self.drag_note, &self.drag_event) {
                    (Some(n), _) => c.step_time_in_ms(base_step + self.drag_step) - n.time,
                    (_, Some(e)) => c.step_time_in_ms(base_step + self.drag_step) - e.time,
                    _ => 0.0,
                };
                let cols = self.drag_col;
                self.drag_note = None;
                self.drag_event = None;
                self.drag_step = 0.0;
                self.drag_col = 0;
                if ms != 0.0 || cols != 0 {
                    let (notes, events) = (self.s.note_selection.clone(), self.s.event_selection.clone());
                    let cols = if notes.is_empty() { 0 } else { cols };
                    self.s.perform(Command::move_items(notes, events, ms, cols));
                }
            } else {
                cursor = Some(CursorIcon::Grabbing);
                if p.1 < MENU_BAR_HEIGHT {
                    self.scroll_ease -= (MENU_BAR_HEIGHT - p.1) as f64 * 0.5;
                } else if p.1 > PLAYBAR_HEAD_Y {
                    self.scroll_ease += (p.1 - PLAYBAR_HEAD_Y) as f64 * 0.5;
                }
                let steps = (c.time_in_steps(snapped_ms).clamp(0.0, (self.s.song_length_in_steps() - r).max(0.0))) - base_step;
                let note_col = self.drag_note.as_ref().map(|n| swap_column(n.data)).unwrap_or(0);
                let cols = if self.drag_note.is_some() { grid_pos - note_col } else { 0 };
                if (self.drag_col != cols && over_grid) || self.drag_step != steps {
                    self.s.sfx.push("noteLay");
                    self.drag_step = steps;
                    if over_grid {
                        self.drag_col = cols;
                    }
                }
            }
        } else if let Some(n) = self.place_note.clone() {
            let steps = c.time_in_steps(snapped_ms) - c.time_in_steps(n.time);
            let ms = steps * c.step_length_ms();
            if steps > 0.0 && self.drag_len != steps {
                self.stretchy();
                self.drag_len = steps;
            } else if steps <= 0.0 {
                self.drag_len = 0.0;
            }
            if i.released[0] || !i.down[0] {
                if steps > 0.0 {
                    self.s.sfx.push("stretchSNAP_UI");
                    self.s.perform(Command::ExtendNoteLength { note: n, new_length: ms });
                } else if n.length > 0.0 {
                    self.s.sfx.push("stretchSNAP_UI");
                    self.s.perform(Command::ExtendNoteLength { note: n, new_length: 0.0 });
                }
                self.place_note = None;
                self.drag_len = 0.0;
            } else {
                cursor.get_or_insert(CursorIcon::Grabbing);
            }
        } else {
            if i.pressed[0] && !over_ui && over_grid && !over_border {
                if m.ctrl {
                    self.toggle_item(note.clone().or(hold.clone()), event.clone());
                } else if let Some(n) = note.clone() {
                    if self.s.is_note_selected(&n) {
                        self.drag_note = Some(n);
                    } else {
                        self.s.perform(Command::set_selection(vec![n], vec![]));
                    }
                } else if let Some(e) = event.clone() {
                    if self.s.is_event_selected(&e) {
                        self.drag_event = Some(e);
                    } else {
                        self.s.perform(Command::set_selection(vec![], vec![e]));
                    }
                } else if let Some(h) = hold.clone() {
                    self.place_note = Some(h);
                } else if grid_pos == EVENT_COLUMN {
                    let value = serde_json::Value::Object(self.s.event_data_to_place.clone());
                    let ev = SongEventData { time: snapped_ms, event_kind: self.s.event_kind_to_place.clone(), value };
                    self.s.perform(Command::AddEvents { events: vec![ev], append: m.ctrl });
                } else if (0..EVENT_COLUMN).contains(&grid_pos) {
                    let n = SongNoteData { time: snapped_ms, data: column, length: 0.0, kind: self.s.note_kind_to_place.clone(), params: self.s.note_params_to_place.clone() };
                    self.s.perform(Command::add_notes(vec![n.clone()], m.ctrl));
                    self.place_note = Some(n);
                    self.drag_len = 0.0;
                }
            }
            let moved = i.mouse.0 != i.prev_mouse.0 || i.mouse.1 != i.prev_mouse.1;
            let right = i.pressed[1] || (i.down[1] && moved);
            if right && over_grid && !over_ui {
                if let Some(n) = note.clone() {
                    if m.shift {
                        let sel = self.s.is_note_selected(&n);
                        if !sel || self.s.note_selection.len() == 1 {
                            self.context = Some((if n.length > 0.0 { ContextTarget::HoldNote(n) } else { ContextTarget::Note(n) }, p.0, p.1));
                        } else {
                            self.context = Some((ContextTarget::Selection, p.0, p.1));
                        }
                    } else {
                        self.s.perform(Command::RemoveNotes { notes: vec![n] });
                    }
                } else if let Some(e) = event.clone() {
                    if m.shift {
                        let sel = self.s.is_event_selected(&e);
                        if !sel || self.s.event_selection.len() == 1 {
                            self.context = Some((ContextTarget::Event(e), p.0, p.1));
                        } else {
                            self.context = Some((ContextTarget::Selection, p.0, p.1));
                        }
                    } else {
                        self.s.perform(Command::RemoveEvents { events: vec![e] });
                    }
                } else if let Some(h) = hold.clone() {
                    if m.shift {
                        let sel = self.s.is_note_selected(&h);
                        if !sel || self.s.note_selection.len() == 1 {
                            self.context = Some((ContextTarget::HoldNote(h), p.0, p.1));
                        } else {
                            self.context = Some((ContextTarget::Selection, p.0, p.1));
                        }
                    } else {
                        self.s.sfx.push("stretchSNAP_UI");
                        self.s.perform(Command::ExtendNoteLength { note: h, new_length: 0.0 });
                    }
                }
            }
            let will_select = over_selection || self.drag_note.is_some() || self.drag_event.is_some() || note.is_some() || hold.is_some() || event.is_some();
            if !over_ui && over_grid && !will_select && !over_border && !self.playhead_area_pressed && snapped_ms < self.s.song_length_ms() {
                self.ghost = Some(if grid_pos == EVENT_COLUMN { Ghost::Event { step: snapped_step } } else { Ghost::Note { data: column, step: snapped_step } });
                cursor = Some(CursorIcon::Cell);
            }
        }
        if cursor.is_none() {
            if i.down[0] {
                if over_selection {
                    cursor = Some(CursorIcon::Grabbing);
                }
                if over_border {
                    cursor = Some(CursorIcon::Crosshair);
                }
            } else if !over_ui {
                let ticks = [GRID_X_POS - G, self.grid_top(), G, self.song_px() as f32];
                cursor = if inside(preview_r, p) || inside(ticks, p) || over_selection {
                    Some(CursorIcon::Pointer)
                } else if over_border {
                    Some(CursorIcon::Crosshair)
                } else if self.hover.note.is_some() || self.hover.hold.is_some() || self.hover.event.is_some() {
                    Some(CursorIcon::Pointer)
                } else if over_grid {
                    Some(CursorIcon::Cell)
                } else if over_icons {
                    Some(CursorIcon::Pointer)
                } else {
                    None
                };
            }
        }
        self.cursor_icon = cursor.unwrap_or(CursorIcon::Default);
    }

    /// Ctrl+click: toggle a note or event in the selection.
    fn toggle_item(&mut self, note: Option<SongNoteData>, event: Option<SongEventData>) {
        if let Some(n) = note {
            let c = if self.s.is_note_selected(&n) { Command::DeselectItems { notes: vec![n], events: vec![] } } else { Command::SelectItems { notes: vec![n], events: vec![] } };
            self.s.perform(c);
        } else if let Some(e) = event {
            let c = if self.s.is_event_selected(&e) { Command::DeselectItems { notes: vec![], events: vec![e] } } else { Command::SelectItems { notes: vec![], events: vec![e] } };
            self.s.perform(c);
        }
    }

    /// The index of the conductor's current time change.
    pub(crate) fn current_time_change_index(&self) -> usize {
        let t = self.playhead_ms();
        let tcs = self.s.metadata_or_default().time_changes;
        tcs.iter().rposition(|tc| tc.time_stamp <= t).unwrap_or(0)
    }

    /// The health icons' rects (player, opponent).
    pub(crate) fn health_icon_rects(&self) -> [Option<[f32; 4]>; 2] {
        let y_base = GRID_INITIAL_Y_POS - NOTE_SELECT_BUTTON_HEIGHT + 8.0;
        let mut out = [None, None];
        for (i, ic) in self.icons.iter().enumerate() {
            if let Some(ic) = ic {
                let (w, h) = ic.size();
                let x = if i == 0 { GRID_X_POS + GRID_W } else { GRID_X_POS - PLAYHEAD_SCROLL_AREA_WIDTH - w };
                let y = y_base + 30.0 - h / 2.0;
                out[i] = Some([x, y, w, h]);
            }
        }
        out
    }

    pub(crate) fn schema(&self, kind: &str) -> Option<&EventSchema> {
        self.schemas.iter().find(|s| s.id == kind)
    }

    /// The default value of each field of `kind` (`buildEventDataFormFromSchema` defaults).
    pub(crate) fn schema_defaults(&self, kind: &str) -> serde_json::Map<String, serde_json::Value> {
        let mut m = serde_json::Map::new();
        if let Some(s) = self.schema(kind) {
            for f in s.flat() {
                if f.ty != FieldType::Frame && !f.default.is_null() {
                    m.insert(f.name.clone(), f.default.clone());
                }
            }
        }
        m
    }
}

pub(crate) fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(feature = "dialog")]
pub(crate) fn open_dialog(desc: &str, ext: &[&str]) -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter(desc, ext).pick_file()
}

#[cfg(feature = "dialog")]
pub(crate) fn save_dialog(name: &str, desc: &str, ext: &[&str]) -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter(desc, ext).set_file_name(name).save_file()
}

#[cfg(not(feature = "dialog"))]
pub(crate) fn open_dialog(_desc: &str, _ext: &[&str]) -> Option<PathBuf> {
    log::warn!("chart editor: built without file dialogs");
    None
}

#[cfg(not(feature = "dialog"))]
pub(crate) fn save_dialog(_name: &str, _desc: &str, _ext: &[&str]) -> Option<PathBuf> {
    log::warn!("chart editor: built without file dialogs");
    None
}
