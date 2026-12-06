//! The gameplay screen (port of the visual side of `PlayState` / `Strumline`):
//! strumlines, scrolling notes and holds, countdown, rating popups, health bar.

use std::sync::Arc;
use std::time::Instant;

use funkin_core::constants::*;
use funkin_core::play::*;
use funkin_core::scoring::Judgement;
use funkin_core::song::SongRegistry;
use funkin_core::state::PlayRequest;

use crate::assets::Assets;
use crate::audio::{Audio, Pcm, Track};
use crate::gfx::text::Font;
use crate::gfx::atlas::Anim;
use crate::notestyle::SplashSkin;
use crate::gfx::{Affine, Gfx, TexId, VIEW_H, VIEW_W, WHITE};
use crate::gfx::ttf::TtfFont;
use crate::health_icon::{HealthIcon, IconData};
use funkin_script::Value;
use crate::world::{CharType, World};

// Layout constants from Strumline.hx / Constants.hx.
const STRUMLINE_SIZE: f32 = 104.0;
const NOTE_SPACING: f32 = STRUMLINE_SIZE + 8.0;
/// Forever Engine's receptor frame widths (`arrowLEFT0000`, DOWN, UP, RIGHT).
const FOREVER_ARROW_W: [f32; 4] = [153.0, 156.0, 157.0, 152.0];
const STRUMLINE_X_OFFSET: f32 = 48.0;
const STRUMLINE_Y_OFFSET: f32 = 24.0;
/// `Strumline.NUDGE`: notes sit 2 px left of the lane centre.
const NOTE_NUDGE: f32 = 2.0;
const ANIM_FPS: f32 = 24.0;
/// `Strumline.INITIAL_OFFSET`.
const RECEPTOR_INITIAL_OFFSET: f32 = -0.275 * STRUMLINE_SIZE;

pub use crate::notestyle::NoteSkin;

/// Display preferences that shape the gameplay HUD.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlayPrefs {
    pub downscroll: bool,
    pub middlescroll: bool,
    pub hide_opponent: bool,
    /// Key presses with no note to hit aren't penalized.
    pub ghost_tapping: bool,
    /// Psych Engine's time bar.
    pub psych_time_bar: bool,
    /// Psych Engine's health bar.
    pub psych_health_bar: bool,
    /// Leather Engine's time bar (song name, difficulty and time left), with
    /// its strumline placement.
    pub leather_time_bar: bool,
    /// Leather Engine's health bar colours, score line and side ratings.
    pub leather_health_bar: bool,
    /// The rest of Psych Engine's HUD (popup placement, icon bop), which no
    /// script detection turns off.
    pub psych_hud: bool,
    /// Forever Engine's popups and icon bop (no script detection turns these off).
    pub forever_hud: bool,
    /// Forever Engine's health bar spot, score line, song title, engine mark
    /// and "[AUTOPLAY]".
    pub forever_health_bar: bool,
    /// Forever Engine's strumline placement.
    pub forever_strums: bool,
    /// Strumline background opacity, 0..1.
    pub strumline_bg: f32,
    /// `Strumline.showNotesplash`.
    pub note_splashes: bool,
    pub zoom_camera: bool,
    pub subtitles: bool,
    /// `Preferences.naughtyness` (uncensored cutscenes).
    pub naughty: bool,
    /// Start this far into the song (ms), with no countdown or starting cutscene.
    pub skip_ms: f64,
    /// The first CUTSCENE_ADVANCE key, as the controls menu names it.
    pub advance_key: &'static str,
    /// A restart of the song being played (pause menu, difficulty change, retry):
    /// `resetPlayState` instead of a fresh `PlayState`.
    pub restart: bool,
    /// `cameraFollowPoint` carried over from the previous song of a week.
    pub camera_follow: Option<[f64; 2]>,
}

/// One SRT subtitle (`SubtitleEntry`).
pub(crate) struct Subtitle {
    pub(crate) start: f64,
    pub(crate) end: f64,
    pub(crate) text: String,
}

/// `SRTParser.parseFromString`, with markup tags dropped.
pub(crate) fn parse_srt(s: &str) -> Vec<Subtitle> {
    let s = s.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let time = |t: &str| -> Option<f64> {
        let t = t.trim().replace(',', ".");
        let mut parts = t.split(':');
        let h: f64 = parts.next()?.trim().parse().ok()?;
        let m: f64 = parts.next()?.trim().parse().ok()?;
        let sec: f64 = parts.next()?.trim().parse().ok()?;
        Some(((h * 60.0 + m) * 60.0 + sec) * 1000.0)
    };
    let strip = |l: &str| {
        let mut out = String::new();
        let mut depth = 0;
        for c in l.chars() {
            match c {
                '<' | '{' => depth += 1,
                '>' | '}' if depth > 0 => depth -= 1,
                _ if depth == 0 => out.push(c),
                _ => {}
            }
        }
        out
    };
    let mut out = Vec::new();
    for block in s.split("\n\n") {
        let lines: Vec<&str> = block.trim().lines().collect();
        let Some(ti) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let Some((a, b)) = lines[ti].split_once("-->") else { continue };
        let (Some(start), Some(end)) = (time(a), time(b)) else { continue };
        let text = lines[ti + 1..].iter().map(|l| strip(l)).collect::<Vec<_>>().join("\n");
        out.push(Subtitle { start, end, text });
    }
    out
}

/// Receptor animation state (`StrumlineNote`).
#[derive(Clone, Copy, PartialEq)]
enum StrumAnim {
    Static,
    Press,
    Confirm { since: f64 },
    /// `confirm-hold`: the confirm frames replayed once, then held, while sustaining.
    ConfirmHold { since: f64 },
}

/// `PlayState.resetPlayState`'s `vwooshDelay`, in ms.
const VWOOSH_DELAY_MS: f64 = 500.0;

/// `Strumline.fadeInArrow` for lane `i`, `t` s into the song: (alpha, y offset).
/// `y - 10 → y` and alpha `0 → 1` over 1 s (`circOut`) after `0.5 + 0.2 i` s.
fn arrow_fade(t: f32, i: usize) -> (f32, f32) {
    let k = ((t - 0.5 - 0.2 * i as f32) / 1.0).clamp(0.0, 1.0);
    let e = (1.0 - (k - 1.0) * (k - 1.0)).max(0.0).sqrt();
    (e, -10.0 * (1.0 - e))
}

/// `Strumline.vwooshInNotes`: `yOffset` 200 → 0 over 0.5 s (`expoOut`), `t` s after it began.
fn vwoosh_in(t: f32) -> f32 {
    let k = (t / 0.5).clamp(0.0, 1.0);
    let e = if k >= 1.0 { 1.0 } else { 1.0 - 2f32.powf(-10.0 * k) };
    200.0 * (1.0 - e)
}

/// `Strumline.vwooshNotes`: notes go a screen height away over 0.5 s (`expoIn`).
fn vwoosh_out(t: f32) -> f32 {
    let k = (t / 0.5).clamp(0.0, 1.0);
    let e = if k <= 0.0 { 0.0 } else { 2f32.powf(10.0 * (k - 1.0)) };
    VIEW_H * e
}

/// `StrumlineNote.CONFIRM_HOLD_TIME`, in ms.
const CONFIRM_HOLD_MS: f64 = 150.0;

#[derive(Clone, Copy, PartialEq)]
enum CoverPhase {
    Start,
    Hold,
    End,
}

/// A `NoteSplash` playing over a receptor.
#[derive(Clone)]
struct Splash {
    lane: usize,
    variant: usize,
    fps: f32,
    since: f64,
    /// A splash a script built and placed (`constructNoteSplash`).
    art: Option<SplashArt>,
}

#[derive(Clone)]
struct SplashArt {
    anim: Anim,
    /// Top-left, `offset` and scale, as the script left them.
    x: f32,
    y: f32,
    off: [f32; 2],
    scale: f32,
}

impl Splash {
    fn anim<'a>(&'a self, sp: &'a SplashSkin) -> Option<&'a Anim> {
        match &self.art {
            Some(a) => Some(&a.anim),
            None => sp.anims[self.lane % 4].get(self.variant),
        }
    }
}

/// Each lane's note graphics and spot for the song's key count: the note
/// style's own four, or what a note style / strumline script builds (the
/// multikey addon's six or nine lanes).
struct Lanes {
    note_frames: Vec<usize>,
    note_h: Vec<f32>,
    note_scale: f32,
    statics: Vec<Anim>,
    presses: Vec<Anim>,
    confirms: Vec<Anim>,
    strum_scale: f32,
    strum_off: [f32; 2],
    strum_size: (f32, f32),
    hold_scale: f32,
    hold_off: [f32; 2],
    /// The hold graphic's columns (0..1): body start, end; end cap start, end.
    hold_u: Vec<[f32; 4]>,
    /// `Strumline.getXPos` per side and lane.
    xpos: [Vec<f32>; 2],
}

/// A chart note for scripts building a lane's sprites.
fn lane_note(lane: usize, length: f64) -> Value {
    Value::object(vec![
        ("time", Value::Float(0.0)),
        ("data", Value::Int(lane as i64)),
        ("length", Value::Float(length)),
        ("kind", Value::Null),
        ("getDirection", Value::native(move |_, _, _, _| Ok(Value::Int((lane % 4) as i64)))),
        ("getMustHitNote", Value::native(|_, _, _, _| Ok(Value::Bool(true)))),
    ])
}

/// `Strumline.NOTE_SPLASH_CAP`.
const NOTE_SPLASH_CAP: usize = 6;

/// A `NoteHoldCover` glowing over a receptor while a sustain is held.
#[derive(Clone, Copy)]
struct Cover {
    phase: CoverPhase,
    since: f64,
}

/// One `PopUpStuff` sprite (a rating or a combo digit): Flixel motion, then
/// an alpha tween to 0 over 0.2 s after `delay`.
struct Popup {
    tex: TexId,
    scale: f32,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    ay: f32,
    age: f32,
    delay: f32,
    /// Pixel styles: a two-step fade (`EaseUtil.stepped(2)`) and whole-pixel positions.
    pixel: bool,
}

/// `EaseUtil.stepped(steps)`.
fn stepped(t: f32, steps: f32) -> f32 {
    (t * steps).floor() / steps
}

impl Popup {
    fn alpha(&self) -> f32 {
        let k = ((self.age - self.delay) / 0.2).clamp(0.0, 1.0);
        1.0 - if self.pixel { stepped(k, 2.0) } else { k }
    }

    /// `FlxObject.updateMotion` (half the acceleration before and after the move).
    fn update(&mut self, dt: f32) {
        self.age += dt;
        let dv = 0.5 * self.ay * dt;
        self.vy += dv;
        self.x += self.vx * dt;
        self.y += self.vy * dt;
        self.vy += dv;
    }
}

/// How a play session ended.
pub enum PlayOutcome {
    Running,
    Finished,
    Died,
}

/// A `tweenScrollSpeed` in progress (song ms).
#[derive(Clone)]
struct ScrollTween {
    from: f64,
    to: f64,
    start: f64,
    dur: f64,
    ease: String,
}

impl ScrollTween {
    fn hold(v: f64) -> Self {
        Self { from: v, to: v, start: 0.0, dur: 0.0, ease: "linear".into() }
    }
    fn at(&self, pos: f64) -> f64 {
        if self.dur <= 0.0 || pos >= self.start + self.dur {
            return self.to;
        }
        let k = funkin_core::camera::ease(&self.ease, ((pos - self.start) / self.dur).clamp(0.0, 1.0));
        self.from + (self.to - self.from) * k
    }
}

/// A chart being playtested from the chart editor (`ChartEditorState.testSongInPlayState`):
/// PlayScene plays this instead of the registry's song.
pub struct Playtest {
    pub song: funkin_core::song::Song,
    pub inst: Option<Pcm>,
    pub player_voices: Vec<Pcm>,
    pub opponent_voices: Vec<Pcm>,
    /// `minimalMode`: no stage, characters or scripts' visuals.
    pub minimal: bool,
    /// `playtestSongScripts`: run the song's own script.
    pub song_scripts: bool,
    /// `playtestAudioSettings`: the editor's volumes (inst, player, opponent), 0-1.
    pub volumes: Option<[f32; 3]>,
}

thread_local! {
    static PLAYTEST: std::cell::RefCell<Option<Playtest>> = const { std::cell::RefCell::new(None) };
}

/// Play `p` instead of registry songs until cleared with `None`.
pub fn set_playtest(p: Option<Playtest>) {
    PLAYTEST.with(|t| *t.borrow_mut() = p);
}

pub struct PlayScene {
    pub request: PlayRequest,
    pub session: PlaySession,
    events: Vec<PlayEvent>,
    player_voices: Vec<Arc<Track>>,
    /// The player vocals' full volume (the chart editor's, when playtesting with its audio settings).
    player_vocal_volume: f32,
    song_length_ms: f64,
    offset_ms: f64,
    scroll_speed: f64,
    /// Per strumline (player, opponent): `ScrollSpeed` events tween these.
    scroll: [ScrollTween; 2],
    /// Icons for `SetHealthIcon` events, loaded with the song (by event index).
    icon_swaps: std::collections::HashMap<usize, (usize, HealthIcon)>,
    /// `ChangeCharacter` events: (slot, the character), loaded with the song.
    char_swaps: std::collections::HashMap<usize, (usize, crate::world::Character)>,
    beat_ms: f64,
    song_pos: f64,
    strums: [[StrumAnim; MAX_KEY_COUNT]; 2],
    /// `confirmHoldTimer` start (song ms), per receptor.
    strum_timer: [[Option<f64>; MAX_KEY_COUNT]; 2],
    covers: [[Option<Cover>; MAX_KEY_COUNT]; 2],
    /// `Strumline.KEY_COUNT` (a multikey script may change it), and each lane's look.
    keys: usize,
    lanes: Option<Lanes>,
    /// Key presses / releases for scripts' precise input signals.
    precise: Vec<(i64, bool, Instant)>,
    /// `doesNotesplash` for the next `onNoteHit`.
    /// The next note event's own fields (`healthChange`, `score`, `isComboBreak`, ...).
    event_extra: Vec<(&'static str, Value)>,
    /// `Strumline.noteSplashes` per side.
    splashes: [Vec<Splash>; 2],
    keys_held: [bool; MAX_KEY_COUNT],
    world: Option<World>,
    /// Instrumental, sampled for the A-Bot visualizer.
    inst: Arc<Track>,
    /// Textures loaded after this belong to the song (stage, characters).
    pub tex_mark: usize,
    /// [`Audio::play`]'s id for this song, and the time it starts from.
    audio_id: u64,
    /// The song's tracks, to restart them (`Countdown.skipCountdown`).
    song_tracks: Vec<Arc<Track>>,
    start_ms: f64,
    last_step: i64,
    /// `iconP1` / `iconP2`.
    icons: [Option<HealthIcon>; 2],
    /// The health bar's displayed value (`PlayState.healthLerp`).
    health_lerp: f64,
    icon_step: i64,
    /// The next note per side to send `onNoteIncoming` for.
    incoming: [usize; 2],
    last_frame: Option<Instant>,
    /// Live rating/combo popups, oldest first.
    popups: Vec<Popup>,
    /// The combo before this frame's events (for the combo-break \"000\").
    popup_combo: u32,
    last_countdown_beat: i64,
    /// A script cancelled a countdown step: no more steps show or sound.
    countdown_paused: bool,
    /// Boyfriend's `tempVocals`: the forced animation keeping his voice on.
    temp_vocals: Option<String>,
    /// `toggleOldIcon` (the 9 key): the other player icon, swapped in and out.
    old_icon: Option<HealthIcon>,
    countdown_shown: Option<(usize, f64)>,
    /// The game over screen, once the player has died.
    death: Option<crate::game_over::GameOver>,
    /// `getDeathPreTransitionDelay()`: seconds left before the game over opens.
    death_wait: Option<f64>,
    /// Retrying after a game over: the game camera fades in from black
    /// (elapsed seconds, and whether in RetroCameraFade's 10 steps).
    intro_fade: Option<(f32, bool)>,
    /// Seconds of play since the scene opened (stops while paused).
    scene_time: f32,
    /// Psych Engine's score text bop: when the last note was hit.
    score_bop: Option<f32>,
    /// Forever Engine's rank, which sticks when the accuracy drops under all.
    forever_rank: std::cell::Cell<&'static str>,
    /// `resetPlayState`: notes vwoosh in, the arrows don't fade in again.
    restart: bool,
    /// The vwoosh-in started: notes up to this time (ms) were on screen.
    vwoosh_cut: Option<f64>,
    /// `vwooshNotes`: this is the song being restarted, kept only to draw its
    /// notes falling away; seconds since that began.
    ghost: Option<f32>,
    rng: u64,
    pub title: String,
    pub song_name: String,
    pub artist: String,
    pub charter: Option<String>,
    /// The song's note style (`playData.noteStyle`).
    pub note_style: String,
    /// The chart's `stickerPack`, if any.
    pub sticker_pack: Option<String>,
    /// The player character id.
    pub player: String,
    /// Difficulties of this variation (pause menu).
    pub difficulties: Vec<String>,
    inst_offset_ms: f64,
    prefs: PlayPrefs,
    subtitles: Vec<Subtitle>,
    /// RESET was pressed: die on the next update.
    reset: bool,
    /// The song's stage, song and character scripts (`.hxc`).
    scripts: crate::scripting::Scripts,
    /// `onCountdownStart` / `onSongStart` have been sent.
    script_started: [bool; 2],
    /// A cutscene video a script started (`VideoCutscene.play`).
    video: Option<crate::video::Video>,
    /// The cutscene video's key, for "Restart Cutscene".
    video_key: Option<String>,
    /// `VideoCutscene.finishVideo`'s 0.5 s fade out of the black screen: (time, cutscene type).
    video_fade: Option<(f64, u8)>,
    /// A script cancelled `onSongEnd` (an ending cutscene): the song waits for `endSong`.
    song_end_held: bool,
    /// A script cancelled the countdown: the song holds (audio paused) until
    /// `startCountdown` (or the cutscene video ending).
    held: bool,
    /// The accept key was pressed during a conversation.
    advance_dialogue: bool,
    /// From the pause menu: skip (false) or restart (true) the conversation.
    dialogue_cmd: Option<bool>,
    /// A camera flash a script asked for: colour, duration (s), start (song ms).
    script_flash: Option<([f32; 4], f32, f64)>,
}

/// The note direction for a lane (0 = left .. 3 = right).
pub fn lane_direction(lane: usize) -> NoteDirection {
    [NoteDirection::Left, NoteDirection::Down, NoteDirection::Up, NoteDirection::Right][lane.min(3)]
}

impl PlayScene {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        gfx: &mut Gfx,
        assets: &Assets,
        registry: &SongRegistry,
        audio: &Audio,
        request: PlayRequest,
        global_offset_ms: f64,
        botplay: bool,
        mut prefs: PlayPrefs,
        practice: bool,
    ) -> Result<Self, String> {
        let playtest = PLAYTEST.with(|p| p.borrow().as_ref().map(|p| (p.song.clone(), p.inst.clone(), p.player_voices.clone(), p.opponent_voices.clone(), p.minimal)));
        let (song_scripts, volumes) = PLAYTEST.with(|p| p.borrow().as_ref().map(|p| (p.song_scripts, p.volumes)).unwrap_or((true, None)));
        let song = match &playtest {
            Some((song, ..)) => song.clone(),
            None => registry.load_song(&request.song_id).map_err(|e| e.to_string())?,
        };
        let var = song
            .variation_for_difficulty(&request.difficulty, Some(&request.variation))
            .ok_or_else(|| format!("{} has no {} chart", request.song_id, request.difficulty))?;
        let meta = &var.metadata;
        let notes = var
            .chart
            .notes(&request.difficulty)
            .ok_or("no notes for difficulty")?;
        let scroll_speed = var.chart.scroll_speed(&request.difficulty);

        let config = PlayConfig {
            scroll_speed,
            botplay,
            practice,
            ghost_tapping: prefs.ghost_tapping,
            ..Default::default()
        };
        let session =
            PlaySession::new(config, &meta.time_changes, notes, &var.chart.events, |_| {
                NoteKindFlags::default()
            });

        let inst_id = request.instrumental.as_ref().filter(|i| !i.is_empty()).unwrap_or(&meta.play_data.characters.instrumental);
        let inst = Track::new(match &playtest {
            Some((_, Some(pcm), ..)) => pcm.clone(),
            Some((_, None, ..)) => Pcm { samples: vec![0.0; 2], rate: 44100 },
            None => Pcm::load_ogg(&registry.inst_path(&request.song_id, inst_id))?,
        });
        let song_length_ms = inst.pcm.duration_ms();
        let inst_track = inst.clone();
        let load = |paths: Vec<std::path::PathBuf>| -> Result<Vec<Arc<Track>>, String> {
            paths
                .iter()
                .map(|p| Pcm::load_ogg(p).map(Track::new))
                .collect()
        };
        let (mut player_voices, opponent_voices) = match &playtest {
            Some((_, _, p, o, _)) => (p.iter().cloned().map(Track::new).collect(), o.iter().cloned().map(Track::new).collect()),
            None => (load(registry.player_voices(&request.song_id, meta))?, load(registry.opponent_voices(&request.song_id, meta))?),
        };
        if playtest.is_none() && player_voices.is_empty() && opponent_voices.is_empty() {
            // No per-character vocals: one shared `Voices.ogg` (older charts), as the player's.
            let shared: Vec<_> = registry.voice_list(&request.song_id, meta).into_iter().filter(|p| funkin_core::vfs::is_file(p)).collect();
            player_voices = load(shared)?;
        }

        // Stage and characters (art only; failures leave a plain background).
        let tex_mark = gfx.texture_mark();
        let chars = &meta.play_data.characters;
        let icons = [
            HealthIcon::load(gfx, assets, &chars.player, true),
            HealthIcon::load(gfx, assets, &chars.opponent, false),
        ];
        // SetHealthIcon: load the icons now, since nothing loads mid-song.
        let mut icon_swaps = std::collections::HashMap::new();
        for (i, ev) in var.chart.events.iter().enumerate() {
            if ev.event_kind == "SetHealthIcon" {
                let v = ev.value_as_struct("id");
                let side = v.get("char").and_then(|c| c.as_i64()).unwrap_or(0);
                if side == 0 || side == 1 {
                    if let Some(icon) = HealthIcon::load_data(gfx, assets, IconData::from_event(&v), side == 0) {
                        icon_swaps.insert(i, (side as usize, icon));
                    }
                }
            }
        }
        let minimal = playtest.as_ref().is_some_and(|p| p.4);
        // A minimal playtest has no stage or characters.
        let mut world = if minimal { None } else { match World::load(
            gfx,
            assets,
            &meta.play_data.stage,
            &chars.player,
            &chars.opponent,
            &chars.girlfriend,
        ) {
            Ok(w) => Some(w),
            Err(e) => {
                log::warn!("stage {}: {e}", meta.play_data.stage);
                None
            }
        } };

        // ChangeCharacter (from converted Psych charts): load each now, as Psych
        // preloads them, so the swap mid-song doesn't stall.
        let mut char_swaps = std::collections::HashMap::new();
        if let Some(w) = &world {
            for (i, ev) in var.chart.events.iter().enumerate() {
                if ev.event_kind == "ChangeCharacter" {
                    let v = ev.value_as_struct("id");
                    let slot = v.get("char").and_then(|c| c.as_i64().or_else(|| c.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0).clamp(0, 2) as usize;
                    let Some(id) = v.get("id").and_then(|c| c.as_str()).filter(|s| !s.is_empty()) else { continue };
                    match w.load_for_slot(gfx, assets, slot, id) {
                        Ok(c) => {
                            char_swaps.insert(i, (slot, c));
                        }
                        Err(e) => log::warn!("ChangeCharacter {id}: {e}"),
                    }
                }
            }
        }
        if let Some(w) = &mut world {
            w.zoom_camera = prefs.zoom_camera;
            // `previousCameraFollowPoint`, before the stage's scripts run;
            // `resetCamera` then snaps to it.
            if let Some(p) = prefs.camera_follow {
                w.camera.follow_point = p;
                w.camera.snap();
            }
        }
        let scripts = {
            let st = crate::scripting::HostState {
                song_id: request.song_id.clone(),
                no_song_script: !song_scripts,
                stage_id: meta.play_data.stage.clone(),
                chart_meta: Some(meta.clone()),
                is_story: request.is_story,
                naughty: prefs.naughty,
                difficulty: request.difficulty.clone(),
                variation: request.variation.clone(),
                beat_ms: session.conductor.beat_length_ms(),
                step_ms: session.conductor.step_length_ms(),
                bpm: 60_000.0 / session.conductor.beat_length_ms(),
                advance_key: prefs.advance_key.to_owned(),
                song_event_kinds: session.events.iter().map(|e| e.event_kind.clone()).collect(),
                note_style_id: if meta.play_data.note_style.is_empty() { "funkin".into() } else { meta.play_data.note_style.clone() },
                chart_notes: std::rc::Rc::new(notes.to_vec()),
                scroll_speed,
                ..Default::default()
            };
            let mut s = crate::scripting::Scripts::load(gfx, assets, audio, world.as_mut(), st, tex_mark);
            // The switch into PlayState (multikey sets its key count and strumlines here).
            s.state_change(gfx, world.as_mut(), audio, true);
            // Before any script event runs: a level whose scripts draw their own
            // health bar, or move the strumlines, plays without the Psych
            // Engine health bar / time bar (which would fight them).
            let hud = s.hud_takeover();
            if hud.health_bar && prefs.psych_health_bar {
                log::info!("scripts take over the health bar: Psych Engine health bar off for this song");
                prefs.psych_health_bar = false;
            }
            if hud.strumlines && prefs.psych_time_bar {
                log::info!("scripts move the strumlines: Psych Engine time bar off for this song");
                prefs.psych_time_bar = false;
            }
            if hud.health_bar && prefs.leather_health_bar {
                log::info!("scripts take over the health bar: Leather Engine health bar and score line off for this song");
                prefs.leather_health_bar = false;
            }
            if hud.strumlines && prefs.leather_time_bar {
                log::info!("scripts move the strumlines: Leather Engine time bar off for this song");
                prefs.leather_time_bar = false;
            }
            if hud.health_bar && prefs.forever_health_bar {
                log::info!("scripts take over the health bar: Forever Engine health bar and score line off for this song");
                prefs.forever_health_bar = false;
            }
            if hud.strumlines && prefs.forever_strums {
                log::info!("scripts move the strumlines: Forever Engine strumline placement off for this song");
                prefs.forever_strums = false;
            }
            // Stage scripts lay out around `healthBarBG` in `create`, so give
            // the HUD its spots first.
            if let Ok(bar) = assets.texture(gfx, "shared:healthBar") {
                seed_hud(&s.state.hud, gfx, bar, prefs.psych_health_bar, prefs.leather_health_bar, prefs.forever_health_bar, prefs.downscroll, &icons, HEALTH_STARTING);
            }
            s.create(gfx, world.as_mut(), audio);
            s.state_change(gfx, world.as_mut(), audio, false);
            s
        };
        let keys = scripts.key_count();
        // Subtitles: `songs/<id>/subtitles/song-lyrics[-<variation>].srt`.
        let subtitles = if prefs.subtitles {
            let suffix = if request.variation.is_empty() || request.variation == "default" { String::new() } else { format!("-{}", request.variation) };
            let p = assets.root().join("data").join("songs").join(&request.song_id).join("subtitles").join(format!("song-lyrics{suffix}.srt"));
            funkin_core::vfs::read_to_string(&p).map(|s| parse_srt(&s)).unwrap_or_default()
        } else {
            Vec::new()
        };
        let difficulties = meta.play_data.difficulties.clone();
        let inst_offset_ms = meta.instrumental_offset(Some(inst_id).filter(|s| !s.is_empty()).map(|s| s.as_str()));

        let beat_ms = session.conductor.beat_length_ms();
        let [inst_vol, player_vol, opponent_vol] = volumes.unwrap_or([1.0; 3]);
        inst.set_volume(inst_vol);
        for t in &player_voices {
            t.set_volume(player_vol);
        }
        for t in &opponent_voices {
            t.set_volume(opponent_vol);
        }
        let mut tracks = vec![inst];
        tracks.extend(player_voices.iter().cloned());
        tracks.extend(opponent_voices);
        // Five beats of lead-in for the countdown, as in `PlayState.startCountdown`.
        // `--start`: notes before the skip point are dropped; chart events
        // before it all fire on the first update, so the stage catches up.
        let skip_ms = prefs.skip_ms.max(0.0);
        let mut session = session;
        if skip_ms > 0.0 {
            session.player.skip_to(skip_ms);
            session.opponent.skip_to(skip_ms);
        }
        // resetPlayState holds the song back another `vwooshDelay` (0.5 s).
        let start_ms = if skip_ms > 0.0 {
            skip_ms
        } else if prefs.restart {
            -beat_ms * 5.0 - VWOOSH_DELAY_MS
        } else {
            -beat_ms * 5.0
        };
        let song_tracks = tracks.clone();
        let audio_id = audio.play(tracks, start_ms);

        let title = format!(
            "{} ({}) - {}",
            meta.song_name, request.difficulty, meta.artist
        );
        Ok(Self {
            request,
            session,
            events: Vec::new(),
            player_voices,
            player_vocal_volume: player_vol,
            song_length_ms,
            offset_ms: inst_offset_ms + global_offset_ms,
            scroll_speed,
            scroll: [ScrollTween::hold(scroll_speed), ScrollTween::hold(scroll_speed)],
            icon_swaps,
            char_swaps,
            beat_ms,
            song_pos: start_ms,
            strums: [[StrumAnim::Static; MAX_KEY_COUNT]; 2],
            strum_timer: [[None; MAX_KEY_COUNT]; 2],
            covers: [[None; MAX_KEY_COUNT]; 2],
            keys,
            lanes: None,
            precise: Vec::new(),
            event_extra: Vec::new(),
            splashes: [vec![], vec![]],
            keys_held: [false; MAX_KEY_COUNT],
            world,
            inst: inst_track,
            tex_mark,
            audio_id,
            song_tracks,
            start_ms,
            last_step: i64::MIN,
            icons,
            health_lerp: HEALTH_STARTING,
            icon_step: i64::MIN,
            incoming: [0; 2],
            last_frame: None,
            popups: Vec::new(),
            popup_combo: 0,
            last_countdown_beat: i64::MIN,
            countdown_paused: false,
            temp_vocals: None,
            old_icon: HealthIcon::load_data(gfx, assets, IconData::old_bf(), true),
            countdown_shown: None,
            death: None,
            death_wait: None,
            intro_fade: None,
            scene_time: 0.0,
            score_bop: None,
            forever_rank: std::cell::Cell::new("N/A"),
            restart: prefs.restart,
            vwoosh_cut: None,
            ghost: None,
            rng: 0x9E37_79B9_7F4A_7C15,
            title,
            song_name: meta.song_name.clone(),
            artist: meta.artist.clone(),
            charter: meta.charter.clone(),
            note_style: if meta.play_data.note_style.is_empty() { "funkin".into() } else { meta.play_data.note_style.clone() },
            sticker_pack: meta.play_data.sticker_pack.clone(),
            player: chars.player.clone(),
            difficulties,
            inst_offset_ms,
            prefs,
            subtitles,
            reset: false,
            scripts,
            script_started: [false; 2],
            video: None,
            video_key: None,
            video_fade: None,
            song_end_held: false,
            held: false,
            advance_dialogue: false,
            dialogue_cmd: None,
            script_flash: None,
        })
    }

    /// The player died: open the game over screen. False if there's no stage
    /// to show it on (the plain game over screen is used then).
    pub fn start_death(&mut self, gfx: &mut Gfx, assets: &Assets, audio: &Audio, naughty: bool) -> bool {
        let _ = (assets, naughty);
        if self.world.is_none() {
            return false;
        }
        self.popups.clear();
        let st = |s: &crate::scripting::Scripts, f: &str| s.class_static_str("GameOverSubState", f).unwrap_or_default();
        let has_bf = self.world.as_ref().is_some_and(|w| w.chars[0].is_some());
        let mut cfg = crate::game_over::DeathCfg {
            music_suffix: st(&self.scripts, "musicSuffix"),
            blue_ball_suffix: st(&self.scripts, "blueBallSuffix"),
            anim_suffix: st(&self.scripts, "animationSuffix"),
            ..Default::default()
        };
        self.scripts.go_begin([0.0; 2]);
        if has_bf {
            let o = self.scripts.char_call(gfx, self.world.as_mut(), audio, 0, "getDeathCameraOffsets", vec![]);
            if let Value::Array(a) = &o {
                let a = a.borrow();
                cfg.cam_offsets = Some([a.first().map(|v| v.f()).unwrap_or(0.0), a.get(1).map(|v| v.f()).unwrap_or(0.0)]);
            }
            let z = self.scripts.char_call(gfx, self.world.as_mut(), audio, 0, "getDeathCameraZoom", vec![]);
            cfg.cam_zoom = (!z.is_null()).then(|| z.f());
            cfg.has_quote = !self.scripts.char_call(gfx, self.world.as_mut(), audio, 0, "getDeathQuote", vec![]).is_null();
        }
        let Some(w) = &mut self.world else { return false };
        let d = crate::game_over::GameOver::new(w, cfg);
        self.scripts.go_set_follow(d.follow);
        self.death = Some(d);
        true
    }

    /// Run what the game over and its scripts asked of each other.
    fn death_pump(&mut self, gfx: &mut Gfx, audio: &Audio, assets: &Assets, mut reqs: Vec<crate::game_over::Req>) {
        use crate::game_over::Req;
        use crate::scripting::GoCmd;
        for _ in 0..16 {
            let (cmds, follow) = self.scripts.go_take();
            if reqs.is_empty() && cmds.is_empty() && follow.is_none() {
                break;
            }
            let Some(d) = self.death.as_mut() else { return };
            if let Some(p) = follow {
                d.follow = p;
            }
            let mut quote = false;
            for c in cmds {
                match c {
                    GoCmd::Music(v, force) => d.start_music(audio, assets, v, force, false),
                    GoCmd::Quote => quote = true,
                    GoCmd::ResetZoom => {
                        if let Some(w) = self.world.as_mut() {
                            d.reset_zoom(w);
                        }
                    }
                    GoCmd::BlueBall => d.blue_balled(audio, assets),
                }
            }
            let mut next = Vec::new();
            for r in std::mem::take(&mut reqs).into_iter().chain(quote.then_some(Req::Quote)) {
                match r {
                    Req::Play(name, restart, ignore) => self.scripts.char_play(gfx, self.world.as_mut(), audio, 0, &name, restart, ignore),
                    Req::Quote => {
                        let key = self.scripts.char_call(gfx, self.world.as_mut(), audio, 0, "getDeathQuote", vec![]);
                        if key.is_null() {
                            continue;
                        }
                        let ctl = self.scripts.go_ctl();
                        if let (Some(pcm), Some(d)) = (self.scripts.load_sound(self.world.as_mut(), audio, &key.to_string()), self.death.as_mut()) {
                            d.play_quote(audio, assets, &ctl, pcm, &mut next);
                        }
                    }
                }
            }
            reqs = next;
        }
    }

    pub fn death_update(&mut self, gfx: &mut Gfx, dt: f32, audio: &Audio, assets: &Assets) -> crate::game_over::DeathAction {
        let (Some(d), Some(w)) = (&mut self.death, &mut self.world) else { return crate::game_over::DeathAction::None };
        let mut ctl = self.scripts.go_ctl();
        let added = self.scripts.go_added().to_vec();
        let mut reqs = Vec::new();
        let action = d.update(dt, w, audio, assets, &mut ctl, &added, &mut reqs);
        self.scripts.set_go_ctl(ctl);
        self.death_pump(gfx, audio, assets, reqs);
        self.scripts.death_tick(gfx, self.world.as_mut(), audio, dt as f64);
        self.death_pump(gfx, audio, assets, Vec::new());
        action
    }

    pub fn death_confirm(&mut self) {
        if let Some(d) = &mut self.death {
            d.confirm();
        }
    }

    /// Whether Back may leave the game over screen (`goBack`'s checks).
    pub fn death_can_go_back(&self) -> bool {
        let ctl = self.scripts.go_ctl();
        self.death.as_ref().is_none_or(|d| d.can_go_back(&ctl))
    }

    pub fn death_stop(&mut self, audio: &Audio) {
        if let Some(d) = &mut self.death {
            d.stop(audio);
        }
    }

    pub fn has_death(&self) -> bool {
        self.death.is_some()
    }

    pub fn draw_death(&self, gfx: &mut Gfx) {
        if let (Some(d), Some(w)) = (&self.death, &self.world) {
            d.draw(gfx, w, self.scripts.go_added());
        }
    }

    /// `vwooshNotes`: from now on this scene only draws its notes leaving.
    pub fn into_ghost(&mut self) {
        self.ghost = Some(0.0);
    }

    /// Advance the vwoosh; false once the notes are gone.
    pub fn ghost_tick(&mut self, dt: f32) -> bool {
        match &mut self.ghost {
            Some(t) => {
                *t += dt;
                *t < 0.5
            }
            None => false,
        }
    }

    /// The leaving notes (both strumlines, on the HUD camera).
    pub fn draw_ghost(&self, gfx: &mut Gfx, skin: &NoteSkin) {
        for side in [1, 0] {
            if self.scripts.state.strum[side].cam < 3 {
                self.draw_strumline(gfx, skin, side);
            }
        }
    }

    /// Where the camera is headed (`cameraFollowPoint`).
    pub fn camera_follow(&self) -> Option<[f64; 2]> {
        self.world.as_ref().map(|w| w.camera.follow_point)
    }

    /// `iconP1.toggleOldIcon()` (the 9 key): Boyfriend's old icon, or back.
    pub fn toggle_old_icon(&mut self) {
        if let Some(old) = self.old_icon.take() {
            self.old_icon = self.icons[0].replace(old);
        }
    }

    /// Fade the game camera in from black (after a retry).
    pub fn fade_in(&mut self, pixel: bool) {
        self.intro_fade = Some((0.0, pixel));
    }

    /// The global offset changed (pause menu): applies immediately.
    pub fn set_global_offset(&mut self, ms: f64) {
        self.offset_ms = self.inst_offset_ms + ms;
    }

    /// Botplay switched on or off mid-song (the - and = shortcut).
    pub fn set_botplay(&mut self, on: bool) {
        self.session.config.botplay = on;
    }

    /// Practice mode from the pause menu: no more deaths.
    pub fn set_practice(&mut self, on: bool) {
        self.session.config.practice = on;
    }

    pub fn practice(&self) -> bool {
        self.session.config.practice
    }

    /// RESET: die straight away (`PlayState`: health = HEALTH_MIN).
    pub fn reset_death(&mut self) {
        self.reset = true;
    }

    /// Strumline layout: the centre x of each lane per side (None = hidden)
    /// and each side's alpha.
    /// The receptors' style offsets, scaled hitbox and scale (this song's
    /// lanes, else the note style's).
    fn receptor_geom(&self, skin: &NoteSkin) -> ([f32; 2], (f32, f32), f32) {
        self.lanes.as_ref().map_or((skin.strum_off, skin.strum_size, skin.strum_scale), |l| (l.strum_off, l.strum_size, l.strum_scale))
    }

    fn layout(&self, skin: &NoteSkin) -> ([[Option<f32>; MAX_KEY_COUNT]; 2], [f32; 2]) {
        let p = &self.prefs;
        let xpos = |side: usize, i: usize| self.lanes.as_ref().and_then(|l| l.xpos[side].get(i).copied()).unwrap_or(i as f32 * NOTE_SPACING);
        let lane = |base: f32, i: usize| base + i as f32 * NOTE_SPACING + STRUMLINE_SIZE / 2.0;
        let mut xs = [[None; MAX_KEY_COUNT]; 2];
        let mut alpha = [1.0, 1.0];
        if self.keys != 4 {
            for i in 0..self.keys {
                xs[0][i] = Some(VIEW_W / 2.0 + STRUMLINE_X_OFFSET + xpos(0, i) + STRUMLINE_SIZE / 2.0);
                xs[1][i] = Some(STRUMLINE_X_OFFSET + xpos(1, i) + STRUMLINE_SIZE / 2.0);
            }
        } else if p.middlescroll {
            let base = (VIEW_W - 4.0 * NOTE_SPACING) / 2.0;
            for i in 0..4 {
                xs[0][i] = Some(lane(base, i));
                // The opponent's lanes split to either side.
                xs[1][i] = Some(if i < 2 {
                    lane(STRUMLINE_X_OFFSET, i)
                } else {
                    lane(VIEW_W - STRUMLINE_X_OFFSET - 4.0 * NOTE_SPACING, i)
                });
            }
            alpha[1] = 0.35;
        } else {
            // Psych Engine: `STRUM_X` 42 + 50, 44 px right of the base game's.
            // Forever Engine: `Strumline`s centred on 25% and 75% across (each
            // lane's x 25 px left of that, less two lanes, + 112 a lane), and
            // each receptor drawn centred on its full-size `arrowLEFT` etc.
            // frame (scaled 0.7 with its offset back at 0), not on the scaled
            // hitbox. Here: the x that puts our receptor's middle there.
            if p.forever_strums {
                let (off, (rw, _), _) = self.receptor_geom(skin);
                let ours = -STRUMLINE_SIZE / 2.0 + RECEPTOR_INITIAL_OFFSET + off[0] + rw / 2.0;
                for i in 0..4 {
                    let mid = -25.0 - 2.0 * NOTE_SPACING + NOTE_SPACING * i as f32 + FOREVER_ARROW_W[i] / 2.0;
                    xs[0][i] = Some(VIEW_W * 0.75 + mid - ours);
                    xs[1][i] = Some(VIEW_W * 0.25 + mid - ours);
                }
                if p.hide_opponent {
                    xs[1] = [None; MAX_KEY_COUNT];
                }
                return (xs, alpha);
            }
            let dx = if p.psych_time_bar { 44.0 } else { 0.0 };
            for i in 0..4 {
                xs[0][i] = Some(VIEW_W / 2.0 + STRUMLINE_X_OFFSET + dx + xpos(0, i) + STRUMLINE_SIZE / 2.0);
                xs[1][i] = Some(STRUMLINE_X_OFFSET + dx + xpos(1, i) + STRUMLINE_SIZE / 2.0);
            }
        }
        if p.hide_opponent {
            xs[1] = [None; MAX_KEY_COUNT];
        }
        (xs, alpha)
    }

    /// The strumlines' y (`PlayState`): `STRUMLINE_Y_OFFSET` from the top, or
    /// in downscroll `height - strumline.height - STRUMLINE_Y_OFFSET - offsets[1]`,
    /// where the strumline's height is its receptors' hitbox height.
    ///
    /// With the Psych Engine time bar on, Psych's placement is used instead:
    /// the receptors' top at 50, or `height - 150` in downscroll.
    fn strum_y(&self, skin: &NoteSkin) -> f32 {
        if self.prefs.psych_time_bar {
            let top = if self.prefs.downscroll { VIEW_H - 150.0 } else { 50.0 };
            return top - self.lanes.as_ref().map_or(skin.strum_off, |l| l.strum_off)[1];
        }
        // Forever Engine: the receptors' y 25 (or `height - 175` in
        // downscroll), drawn centred on their full-size frames (about 155 px).
        if self.prefs.forever_strums && self.keys == 4 && !self.prefs.middlescroll {
            let (off, (_, rh), _) = self.receptor_geom(skin);
            let top = if self.prefs.downscroll { VIEW_H - 175.0 } else { 25.0 };
            return top + 155.0 / 2.0 - rh / 2.0 - off[1];
        }
        // Leather Engine: the receptors centred on its `strumLine` (y 100, or
        // `height - 100` in downscroll).
        if self.prefs.leather_time_bar {
            let (off, size) = self.lanes.as_ref().map_or((skin.strum_off, skin.strum_size), |l| (l.strum_off, l.strum_size));
            let centre = if self.prefs.downscroll { VIEW_H - 100.0 } else { 100.0 };
            return centre - size.1 / 2.0 - off[1];
        }
        let (off, size) = self.lanes.as_ref().map_or((skin.strum_off, skin.strum_size), |l| (l.strum_off, l.strum_size));
        if self.prefs.downscroll {
            VIEW_H - size.1 - STRUMLINE_Y_OFFSET - off[1]
        } else {
            STRUMLINE_Y_OFFSET
        }
    }

    fn song_time(&self, audio: &Audio, at: Instant) -> f64 {
        // Until the audio thread picks the song up, hold at the start.
        if !audio.started(self.audio_id) {
            return self.start_ms + self.offset_ms;
        }
        audio.song_time_at(at) + self.offset_ms
    }

    pub fn key_down(&mut self, audio: &Audio, dir: NoteDirection, at: Instant) {
        if self.keys != 4 {
            return;
        }
        let t = self.song_time(audio, at);
        self.session.press(dir, t);
        self.keys_held[dir.index()] = true;
        self.strums[0][dir.index()] = StrumAnim::Press;
        self.strum_timer[0][dir.index()] = None;
    }

    pub fn key_up(&mut self, dir: NoteDirection) {
        if self.keys != 4 {
            return;
        }
        self.session.release(dir);
        self.keys_held[dir.index()] = false;
        self.strums[0][dir.index()] = StrumAnim::Static;
        self.strum_timer[0][dir.index()] = None;
    }

    /// Is a sustain currently being held in `lane` on `side` (0 = player)?
    fn hold_active(&self, side: usize, lane: usize, pos: f64) -> bool {
        let line = if side == 0 { &self.session.player } else { &self.session.opponent };
        line.notes[line.cursor()..]
            .iter()
            .take_while(|n| n.strum_time() <= pos)
            .any(|n| {
                n.direction.index() == lane
                    && n.hold.as_ref().is_some_and(|h| h.alive && h.hit_note && !h.missed_note)
            })
    }

    /// `Strumline.playNoteSplash` + `NoteSplash.play`: a random variant at a
    /// slightly varied framerate; at the cap, a random splash is reused.
    fn play_note_splash(&mut self, skin: &NoteSkin, lane: usize, pos: f64) {
        if !self.prefs.note_splashes {
            return;
        }
        let Some(sp) = &skin.splash else { return };
        let (n, fps0, var) = (sp.anims[lane % 4].len(), sp.framerate, sp.variance);
        if n == 0 {
            return;
        }
        let variant = (self.rand() % n as u64) as usize;
        let fps = (fps0 + self.rand_int(-var, var)).max(1.0);
        self.add_splash(sp, 0, Splash { lane, variant, fps, since: pos, art: None });
    }

    fn add_splash(&mut self, sp: &SplashSkin, side: usize, new: Splash) {
        let pos = self.song_pos;
        // Finished splashes are killed (`onAnimationFinished`).
        self.splashes[side].retain(|s| s.anim(sp).is_some_and(|a| ((pos - s.since) / 1000.0) as f32 <= a.duration(s.fps)));
        if self.splashes[side].len() < NOTE_SPLASH_CAP {
            self.splashes[side].push(new);
        } else {
            let i = (self.rand() % NOTE_SPLASH_CAP as u64) as usize;
            self.splashes[side][i] = new;
        }
    }

    /// Splashes scripts built (`constructNoteSplash` + `playAnimation`).
    fn take_script_splashes(&mut self, skin: &NoteSkin) {
        let new = std::mem::take(&mut self.scripts.state.new_splashes);
        let Some(sp) = &skin.splash else { return };
        if !self.prefs.note_splashes {
            return;
        }
        for (side, id) in new {
            let Some(p) = self.scripts.state.proxies.get(id) else { continue };
            let Some(ra) = p.played_anim() else { continue };
            let anim = if ra.indices.is_empty() {
                sp.atlas.prefix(&ra.prefix)
            } else {
                sp.atlas.indices(&ra.prefix, &ra.indices.iter().map(|&i| i as i32).collect::<Vec<_>>())
            };
            if anim.frames.is_empty() {
                continue;
            }
            let fps = (p.fps.unwrap_or(ra.fps) as f32).max(1.0);
            let art = SplashArt {
                anim,
                x: p.num("x").unwrap_or(0.0) as f32,
                y: p.num("y").unwrap_or(0.0) as f32,
                off: [p.offset[0] as f32, p.offset[1] as f32],
                scale: p.scale as f32,
            };
            let since = self.song_pos;
            self.add_splash(sp, side & 1, Splash { lane: 0, variant: 0, fps, since, art: Some(art) });
        }
    }

    /// What strumline scripts asked for since last frame (multikey's input
    /// handler: key presses, receptor animations, hits and ghost misses).
    fn apply_strum_actions(&mut self, skin: &NoteSkin, events: &mut Vec<PlayEvent>) {
        use crate::scripting::StrumAction;
        let pos = self.song_pos;
        for a in std::mem::take(&mut self.scripts.state.strum_actions) {
            match a {
                StrumAction::Key(side, lane, down) => {
                    let Some(d) = NoteDirection::from_index(lane) else { continue };
                    if side == 0 {
                        if down {
                            self.session.player.press_key(d);
                        } else {
                            self.session.player.release_key(d);
                        }
                        self.keys_held[lane] = down;
                    }
                }
                StrumAction::Anim(side, lane, k) => {
                    if lane < MAX_KEY_COUNT {
                        self.strums[side & 1][lane] = match k {
                            0 => StrumAnim::Static,
                            1 => StrumAnim::Press,
                            _ => StrumAnim::Confirm { since: pos },
                        };
                        self.strum_timer[side & 1][lane] = None;
                    }
                }
                StrumAction::Splash(side, lane) => {
                    if side == 0 {
                        self.play_note_splash(skin, lane, pos);
                    }
                }
                StrumAction::Hit(idx, t) => self.session.script_note_hit(idx, t, events),
                StrumAction::GhostMiss(lane, has) => {
                    if let Some(d) = NoteDirection::from_index(lane) {
                        self.session.script_ghost_miss(d, has, events);
                    }
                }
                StrumAction::ApplyNotes(side, notes) => {
                    let keys = self.keys;
                    self.session.apply_note_data(side == 0, notes.into_iter().map(|n| (n, NoteKindFlags::default())).collect(), keys);
                    self.incoming[side & 1] = 0;
                }
            }
        }
        if std::mem::take(&mut self.scripts.state.input_taken) {
            self.session.clear_inputs();
        }
    }

    /// The lanes' look: the note style's own, then whatever its script and the
    /// strumline scripts change (scales, offsets, animations, hold columns, x).
    fn build_lanes(&mut self, gfx: &mut Gfx, audio: &Audio, skin: &NoteSkin) -> Lanes {
        let keys = self.keys;
        let mut ln = Lanes {
            note_frames: (0..keys).map(|l| skin.note_frames[l % 4]).collect(),
            note_h: vec![],
            note_scale: skin.note_scale,
            statics: (0..keys).map(|l| skin.statics[l % 4].clone()).collect(),
            presses: (0..keys).map(|l| skin.presses[l % 4].clone()).collect(),
            confirms: (0..keys).map(|l| skin.confirms[l % 4].clone()).collect(),
            strum_scale: skin.strum_scale,
            strum_off: skin.strum_off,
            strum_size: skin.strum_size,
            hold_scale: skin.hold_scale,
            hold_off: skin.hold_off,
            hold_u: (0..keys).map(|l| {
                let c = (l % 4) as f32 * 0.25;
                [c, c + 0.125, c + 0.125, c + 0.25]
            }).collect(),
            xpos: [0, 1].map(|s| (0..keys).map(|l| l as f32 * NOTE_SPACING * self.scripts.state.strum[s].spacing).collect()),
        };
        self.scripts.state.hold_tex = Some(skin.hold);
        let splash_size = skin.splash.as_ref().and_then(|sp| sp.atlas.frames.first()).map_or((0.0, 0.0), |f| (f.frame_w, f.frame_h));
        let look = |sp: &SplashSkin, s: f32| crate::scripting::SplashLook { fps: sp.framerate, variance: sp.variance, size: [splash_size.0 * s, splash_size.1 * s], scale: s };
        self.scripts.state.splash_look = skin.splash.as_ref().map(|sp| look(sp, sp.scale));
        if self.scripts.lanes_scripted() {
            macro_rules! ns {
                ($m:expr, $a:expr) => {
                    self.scripts.note_style_override(gfx, self.world.as_mut(), audio, $m, $a)
                };
            }
            macro_rules! st {
                ($side:expr, $m:expr, $a:expr) => {
                    self.scripts.strum_override(gfx, self.world.as_mut(), audio, $side, $m, $a)
                };
            }
            let num = |v: Option<Value>| v.map(|v| v.f() as f32).filter(|f| f.is_finite());
            let pair = |v: Option<Value>| match v {
                Some(Value::Array(a)) => {
                    let a = a.borrow();
                    (a.len() >= 2).then(|| [a[0].f() as f32, a[1].f() as f32])
                }
                _ => None,
            };
            if let Some(v) = num(ns!("getNoteScale", vec![])) {
                ln.note_scale = v;
            }
            if let Some(v) = num(ns!("getStrumlineScale", vec![])) {
                ln.strum_scale = v;
            }
            if let Some(v) = num(ns!("fetchHoldNoteScale", vec![])) {
                ln.hold_scale = v;
            }
            if let Some(v) = pair(ns!("getStrumlineOffsets", vec![])) {
                ln.strum_off = v;
            }
            if let Some(v) = pair(ns!("getHoldNoteOffsets", vec![])) {
                ln.hold_off = v;
            }
            if let (Some(sp), Some(s)) = (&skin.splash, num(ns!("getSplashScale", vec![]))) {
                self.scripts.state.splash_look = Some(look(sp, s));
            }
            if let Some(f) = skin.strum.frames.first() {
                ln.strum_size = (f.frame_w * ln.strum_scale, f.frame_h * ln.strum_scale);
            }
            // Receptor animations (`getStrumlineAnimationData`: static, press, confirm).
            for lane in 0..keys {
                let Some(Value::Array(a)) = ns!("getStrumlineAnimationData", vec![Value::Int(lane as i64)]) else { continue };
                for d in a.borrow().iter() {
                    let name = d.field("name").map(|v| v.to_string()).unwrap_or_default();
                    let Some(prefix) = d.field("prefix").and_then(|v| v.as_str().map(str::to_owned)) else { continue };
                    let an = skin.strum.prefix(&prefix);
                    if an.frames.is_empty() {
                        continue;
                    }
                    match name.as_str() {
                        "static" => ln.statics[lane] = an,
                        "press" => ln.presses[lane] = an,
                        "confirm" => ln.confirms[lane] = an,
                        _ => {}
                    }
                }
            }
            // Notes: the style's `buildNoteAnimations`, then the animation the
            // strumline's `buildNoteSprite` plays for each lane.
            let rec = self.scripts.new_proxy();
            ns!("buildNoteAnimations", vec![rec.clone()]);
            let named: Vec<(String, String)> = self.scripts.proxy_of(&rec).map(|p| p.anims.iter().map(|a| (a.name.clone(), a.prefix.clone())).collect()).unwrap_or_default();
            if !named.is_empty() {
                for lane in 0..keys {
                    let Some(sprite) = st!(0, "buildNoteSprite", vec![lane_note(lane, 0.0)]) else { break };
                    let played = self.scripts.proxy_of(&sprite).and_then(|p| p.played.clone());
                    let Some(prefix) = played.and_then(|n| named.iter().rev().find(|(a, _)| *a == n).map(|(_, p)| p.clone())) else { continue };
                    if let Some(&f) = skin.notes.prefix(&prefix).frames.first() {
                        ln.note_frames[lane] = f;
                    }
                }
            }
            // Hold trails: the columns `buildHoldNoteSprite` maps (`setUVTData`).
            for lane in 0..keys {
                let Some(sprite) = st!(0, "buildHoldNoteSprite", vec![lane_note(lane, 1000.0)]) else { break };
                if let Some(uv) = self.scripts.proxy_of(&sprite).and_then(|p| p.uvs.clone()) {
                    if uv.len() >= 12 {
                        ln.hold_u[lane] = [uv[0] as f32, uv[2] as f32, uv[8] as f32, uv[10] as f32];
                    }
                }
            }
            for side in 0..2 {
                for lane in 0..keys {
                    if let Some(v) = num(st!(side, "getXPos", vec![Value::Int(lane as i64)])) {
                        ln.xpos[side][lane] = v;
                    }
                }
            }
            log::info!("{keys} lanes from scripts: note scale {}, notes {:?}", ln.note_scale, ln.note_frames);
        }
        ln.note_h = ln.note_frames.iter().map(|&f| skin.notes.frames.get(f).map_or(0.0, |fr| fr.frame_h) * ln.note_scale).collect();
        ln
    }

    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn rand_int(&mut self, lo: i32, hi: i32) -> f32 {
        (lo + (self.rand() % (hi - lo + 1) as u64) as i32) as f32
    }

    fn rand_float(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (self.rand() >> 40) as f32 / (1u64 << 24) as f32 * (hi - lo)
    }

    /// `applyScore` with `isComboBreak`: a broken combo of 10+ shows "000".
    fn combo_break(&mut self, skin: &NoteSkin) {
        if self.popup_combo >= 10 {
            self.display_combo(skin, 0);
        }
        self.popup_combo = 0;
    }

    /// `PopUpStuff.displayRating`.
    fn icon_bop(&self) -> crate::health_icon::EngineBop {
        use crate::health_icon::EngineBop;
        if self.prefs.psych_hud {
            EngineBop::Psych
        } else if self.prefs.forever_hud {
            EngineBop::Forever
        } else {
            EngineBop::Base
        }
    }

    fn display_rating(&mut self, skin: &NoteSkin, j: Judgement) {
        let idx = match j {
            Judgement::Sick => 0,
            Judgement::Good => 1,
            Judgement::Bad => 2,
            Judgement::Shit | Judgement::Miss => 3,
        };
        let tex = skin.ratings[idx];
        let (w, h) = skin.rating_sizes[idx];
        let scale = skin.rating_scale;
        let (w, h) = ((w * scale).abs(), (h * scale).abs());
        let vy = -self.rand_int(140, 175);
        let vx = -self.rand_int(0, 10);
        let off = self.scripts.state.popup_offsets;
        let so = skin.rating_off[idx];
        // Psych Engine (`popUpScore`): on the HUD at `placement` (35% across)
        // - 40, 60 px above the centre, at 0.7 scale.
        let psych = self.prefs.psych_hud && !skin.popup_pixel;
        // screenCenter() comes before the 0.7 scale, so on the full height.
        // Forever Engine (`generateRating`): a 500x163 frame centred, then at
        // 55% across - 40 and 60 px up, drawn at 0.7 around its middle.
        let forever = self.prefs.forever_hud && !skin.popup_pixel;
        let (scale, x, y) = if psych {
            (0.7, VIEW_W * 0.35 - 40.0 + off[0], (VIEW_H - skin.rating_sizes[idx].1) / 2.0 - 60.0 + off[1])
        } else if forever {
            let (sw, sh) = skin.rating_sizes[idx];
            let (cx, cy) = (VIEW_W * 0.55 - 40.0 + 250.0, (VIEW_H - 163.0) / 2.0 - 60.0 + 81.5);
            (0.7, cx - sw * 0.35 + off[0], cy - sh * 0.35 + off[1])
        } else {
            (scale, VIEW_W * 0.474 - w / 2.0 + off[0] + so[0], VIEW_H * 0.45 - 60.0 - h / 2.0 + off[1] + so[1])
        };
        self.popups.push(Popup {
            tex,
            scale,
            x,
            y,
            vx,
            vy,
            ay: 550.0,
            age: 0.0,
            delay: (self.beat_ms * if forever { 0.00125 } else { 0.001 }) as f32,
            pixel: skin.popup_pixel,
        });
    }

    /// `PopUpStuff.displayCombo`: at least three digits, ones digit rightmost.
    fn display_combo(&mut self, skin: &NoteSkin, combo: u32) {
        let mut digits = Vec::new();
        let mut c = combo;
        while c != 0 {
            digits.push((c % 10) as usize);
            c /= 10;
        }
        let psych = self.prefs.psych_hud && !skin.popup_pixel;
        // Forever Engine: just the combo's digits.
        let forever = !psych && self.prefs.forever_hud && !skin.popup_pixel;
        while digits.len() < if forever { 1 } else { 3 } {
            digits.push(0);
        }
        let off = self.scripts.state.popup_offsets;
        let n = digits.len();
        for (i, d) in digits.into_iter().enumerate() {
            let ay = self.rand_int(if psych { 200 } else { 250 }, 300);
            let vy = if psych { -self.rand_int(140, 160) } else { -self.rand_int(130, 150) };
            let vx = self.rand_float(-5.0, 5.0);
            // Psych Engine: left to right from `placement` - 90, 43 px apart,
            // 80 px below the centre, at 0.5 scale.
            let (scale, x, y) = if forever {
                // A 100x140 frame centred, + 43 px a digit + 20, 60 down, then
                // halved from its top-left.
                (0.5, VIEW_W / 2.0 - 50.0 + 43.0 * (n - 1 - i) as f32 + 20.0 + off[0], VIEW_H / 2.0 - 70.0 + 60.0 + off[1])
            } else if psych {
                // screenCenter() before the 0.5 scale, so on the full height.
                let dh = skin.digit_sizes[d].1;
                (0.5, VIEW_W * 0.35 + 43.0 * (n - 1 - i) as f32 - 90.0 + off[0], (VIEW_H - dh) / 2.0 + 80.0 + off[1])
            } else {
                (skin.digit_scale, VIEW_W * 0.507 - 36.0 * (i + 1) as f32 - 65.0 + off[0] + skin.digit_off[d][0], VIEW_H * 0.44 + off[1] + skin.digit_off[d][1])
            };
            self.popups.push(Popup {
                tex: skin.digits[d],
                scale,
                x,
                y,
                vx,
                vy,
                ay,
                age: 0.0,
                delay: (self.beat_ms * 0.002) as f32,
                pixel: skin.popup_pixel,
            });
        }
    }

    fn miss_sound(&mut self, skin: &NoteSkin, audio: &Audio, lo: f32, hi: f32) {
        if skin.miss_sfx.is_empty() {
            return;
        }
        let r = self.rand();
        let pcm = skin.miss_sfx[(r % skin.miss_sfx.len() as u64) as usize].clone();
        let vol = lo + (hi - lo) * ((r >> 32) % 1000) as f32 / 1000.0;
        audio.play_sfx(pcm, vol);
    }

    /// `PlayAnimation` with `force` sets the character's `tempVocals`: a muted
    /// player voice comes back for that animation, and goes quiet again when
    /// it finishes (another animation starting first leaves it on).
    fn start_temp_vocals(&mut self, i: usize) {
        let m = self.session.events[i].value_as_struct("anim");
        let force = m.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
        let target = m.get("target").and_then(|v| v.as_str()).unwrap_or("boyfriend");
        // Only the player's voice is ever muted (the opponent's stays at 1).
        if !force || crate::world::char_slot(target) != Some(0) {
            return;
        }
        if self.player_voices.first().is_some_and(|t| t.volume() == 0.0) {
            self.set_player_vocals(1.0);
            self.temp_vocals = self.world.as_ref().and_then(|w| w.char_anim(0)).map(|(a, _)| a);
            log::debug!("tempVocals: player voice on for {:?}", self.temp_vocals);
        }
    }

    fn update_temp_vocals(&mut self) {
        let Some(anim) = &self.temp_vocals else { return };
        match self.world.as_ref().and_then(|w| w.char_anim(0)) {
            Some((cur, done)) if cur == *anim && !done => {}
            Some((cur, true)) if cur == *anim => {
                if self.player_voices.first().is_some_and(|t| t.volume() == self.player_vocal_volume) {
                    log::debug!("tempVocals: {anim} finished, player voice off");
                    self.set_player_vocals(0.0);
                }
                self.temp_vocals = None;
            }
            _ => self.temp_vocals = None,
        }
    }

    fn set_player_vocals(&self, v: f32) {
        for t in &self.player_voices {
            t.set_volume(v * self.player_vocal_volume);
        }
    }

    pub fn update(&mut self, gfx: &mut Gfx, audio: &Audio, skin: &NoteSkin) -> PlayOutcome {
        self.seed_hud_rects(gfx, skin);
        let now = Instant::now();
        self.song_pos = self.song_time(audio, now);
        let pos = self.song_pos;

        // Countdown (beats -4..-1 before the song starts).
        if pos < 0.0 {
            let beat = (pos / self.beat_ms).floor() as i64;
            if beat != self.last_countdown_beat && (-4..=-1).contains(&beat) {
                self.last_countdown_beat = beat;
                let step = (beat + 4) as usize;
                // A script cancelling a step (`pauseCountdown`) stops the rest.
                if !self.countdown_paused {
                    if let Some(s) = &skin.countdown_sfx[step] {
                        audio.play_sfx(s.clone(), 0.6);
                    }
                    self.countdown_shown = (step > 0).then_some((step - 1, pos));
                    let name = ["THREE", "TWO", "ONE", "GO"][step];
                    let ev = crate::scripting::event(vec![("step", Value::str(name))]);
                    self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onCountdownStep", ev.clone());
                    if ev.field("eventCanceled").is_some_and(|v| v.truthy()) {
                        self.countdown_paused = true;
                    }
                }
            }
        } else if (-4..=-1).contains(&self.last_countdown_beat) && !self.countdown_paused {
            // countdownStep == AFTER.
            self.last_countdown_beat = 0;
            let ev = crate::scripting::event(vec![("step", Value::str("AFTER"))]);
            self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onCountdownEnd", ev);
        }

        self.update_temp_vocals();
        let mut events = std::mem::take(&mut self.events);
        if self.lanes.is_none() {
            self.lanes = Some(self.build_lanes(gfx, audio, skin));
        }
        self.apply_strum_actions(skin, &mut events);
        self.session.update(pos, &mut events);
        let mut outcome = PlayOutcome::Running;
        if std::mem::take(&mut self.reset) {
            outcome = PlayOutcome::Died;
        }
        let botplay = self.session.config.botplay;
        let step_ms = self.session.conductor.step_length_ms();
        for e in events.drain(..) {
            match e {
                PlayEvent::NoteHit { side, index, direction, judgement, combo_count, score, health_change, combo_break, scoreable, timing_ms } => {
                    let s = if side == Side::Player { 0 } else { 1 };
                    let lane = direction.index();
                    self.strums[s][lane] = StrumAnim::Confirm { since: pos };
                    // playConfirm: the opponent (and botplay) release after a timer.
                    self.strum_timer[s][lane] = (s == 1 || botplay).then_some(pos);
                    let line = if s == 0 { &self.session.player } else { &self.session.opponent };
                    if self.keys == 4 && line.notes[index].hold.as_ref().is_some_and(|h| h.full_sustain_length > 0.0) {
                        self.covers[s][lane] = Some(Cover { phase: CoverPhase::Start, since: pos });
                    }
                    let line = if s == 0 { &self.session.player } else { &self.session.opponent };
                    let kind = line.notes[index].data.kind.clone().unwrap_or_default();
                    // Opponent and botplay hits are a 'perfect' with nothing to score.
                    let jname = judgement.map_or("perfect", |j| ["sick", "good", "bad", "shit", "miss"][j as usize]);
                    let params = line.notes[index].data.params.clone();
                    // goodNoteHit's HitNoteScriptEvent: `doesNotesplash` only on a sick.
                    self.event_extra = vec![
                        ("healthChange", Value::Float(health_change)),
                        ("score", Value::Float(score as f64)),
                        ("isComboBreak", Value::Bool(combo_break)),
                        ("comboCount", Value::Int(combo_count as i64)),
                        ("hitDiff", Value::Float(timing_ms as f64)),
                        ("doesNotesplash", Value::Bool(judgement == Some(Judgement::Sick))),
                        ("playSound", Value::Bool(true)),
                    ];
                    let ev = self.note_script(gfx, audio, "onNoteHit", Some((s, index)), &kind, direction, s == 0, Some(jname), &params);
                    let cancelled = ev.field("eventCanceled").is_some_and(|v| v.truthy());
                    if s == 0 && !cancelled && ev.field("doesNotesplash").is_some_and(|v| v.truthy()) {
                        let lane_v = vec![Value::Int((lane % 4) as i64)];
                        if self.scripts.strum_override(gfx, self.world.as_mut(), audio, 0, "playNoteSplash", lane_v).is_none() {
                            self.play_note_splash(skin, lane, pos);
                        }
                    }
                    // BaseCharacter.onNoteHit: GF cheers a sick/good combo, or
                    // reacts to a bad/shit dropping one.
                    let ev_judgement = ev.field("judgement").map(|v| v.to_string()).unwrap_or_default();
                    let ev_combo = ev.field("comboCount").map_or(combo_count as i64, |v| v.i()).max(0) as u32;
                    if let (Some(w), true) = (&mut self.world, judgement.is_some()) {
                        if s == 0 && !cancelled {
                            if let Some(gf) = w.char_mut(CharType::Gf) {
                                match ev_judgement.as_str() {
                                    "sick" | "good" => gf.combo(ev_combo),
                                    _ => gf.combo_drop(ev_combo),
                                }
                            }
                        }
                    }
                    if s == 0 && !cancelled {
                        self.set_player_vocals(1.0);
                        if judgement.is_some() && scoreable {
                            // goodNoteHit: applyScore and popUpScore with the event's values.
                            let j = match ev_judgement.as_str() {
                                "sick" => Some(Judgement::Sick),
                                "good" => Some(Judgement::Good),
                                "bad" => Some(Judgement::Bad),
                                "shit" => Some(Judgement::Shit),
                                "miss" => Some(Judgement::Miss),
                                _ => None,
                            };
                            let f = |k: &str, d: f64| ev.field(k).map_or(d, |v| v.f());
                            let brk = ev.field("isComboBreak").map_or(combo_break, |v| v.truthy());
                            self.session.tallies.total_notes_hit += 1;
                            self.session.apply_score(f("score", score as f64), j, f("healthChange", health_change), brk);
                            if brk {
                                self.combo_break(skin);
                            }
                            let combo = self.session.tallies.combo;
                            if let Some(j) = j.filter(|j| *j != Judgement::Miss) {
                                self.display_rating(skin, j);
                                // Psych Engine shows the combo (3+ digits) on every hit.
                                if combo >= 10 || ((self.prefs.psych_hud || self.prefs.forever_hud) && !skin.popup_pixel) {
                                    self.display_combo(skin, combo);
                                }
                                if !self.session.config.botplay {
                                    self.score_bop = Some(self.scene_time);
                                }
                            }
                            self.popup_combo = combo;
                        }
                    }
                }
                PlayEvent::NoteMiss { index, direction, combo_count, health_change } => {
                    let kind = self.session.player.notes[index].data.kind.clone().unwrap_or_default();
                    let params = self.session.player.notes[index].data.params.clone();
                    self.event_extra = vec![
                        ("healthChange", Value::Float(health_change)),
                        ("comboCount", Value::Int(combo_count as i64)),
                        ("playSound", Value::Bool(true)),
                    ];
                    let ev = self.note_script(gfx, audio, "onNoteMiss", Some((0, index)), &kind, direction, true, None, &params);
                    if !ev.field("eventCanceled").is_some_and(|v| v.truthy()) {
                        self.gf_drop(combo_count);
                        // onNoteMiss (not in botplay): applyScore, then the sound.
                        if !botplay {
                            self.session.score_miss(ev.field("healthChange").map_or(health_change, |v| v.f()));
                            self.combo_break(skin);
                            if ev.field("playSound").map_or(true, |v| v.truthy()) {
                                self.set_player_vocals(0.0);
                                self.miss_sound(skin, audio, 0.5, 0.6);
                            }
                        }
                    }
                }
                PlayEvent::GhostMiss { direction, penalized: true, has_possible_notes, health_change, score_change } => {
                    self.event_extra = vec![
                        ("healthChange", Value::Float(health_change)),
                        ("scoreChange", Value::Float(score_change)),
                        ("hasPossibleNotes", Value::Bool(has_possible_notes)),
                        ("playSound", Value::Bool(true)),
                        ("playAnim", Value::Bool(true)),
                    ];
                    let ev = self.note_script(gfx, audio, "onNoteGhostMiss", None, "", direction, true, None, &[]);
                    // ghostNoteMiss: no combo break, just the penalty and the sound.
                    if !ev.field("eventCanceled").is_some_and(|v| v.truthy()) {
                        self.session.health += ev.field("healthChange").map_or(health_change, |v| v.f());
                        self.session.song_score += ev.field("scoreChange").map_or(score_change, |v| v.f());
                        if ev.field("playSound").map_or(true, |v| v.truthy()) {
                            self.set_player_vocals(0.0);
                            self.miss_sound(skin, audio, 0.1, 0.2);
                        }
                    }
                }
                PlayEvent::HoldDropped { index, direction, penalized, combo_count, health_change, score_change, .. } => {
                    self.covers[0][direction.index()] = None;
                    if penalized {
                        // onNoteHoldDrop: BF's miss animation, GF's drop; then the penalty.
                        let kind = self.session.player.notes[index].data.kind.clone().unwrap_or_default();
                        let params = self.session.player.notes[index].data.params.clone();
                        self.event_extra = vec![
                            ("healthChange", Value::Float(health_change)),
                            ("score", Value::Float(score_change)),
                            ("isComboBreak", Value::Bool(true)),
                            ("comboCount", Value::Int(combo_count as i64)),
                            ("playSound", Value::Bool(true)),
                        ];
                        let ev = self.note_script(gfx, audio, "onNoteHoldDrop", Some((0, index)), &kind, direction, true, None, &params);
                        if !ev.field("eventCanceled").is_some_and(|v| v.truthy()) {
                            if ev.field("isComboBreak").is_none_or(|v| v.truthy()) {
                                self.gf_drop(combo_count);
                            }
                            let f = |k: &str, d: f64| ev.field(k).map_or(d, |v| v.f());
                            let brk = ev.field("isComboBreak").is_none_or(|v| v.truthy());
                            self.session.apply_score(f("score", score_change), None, f("healthChange", health_change), brk);
                            if brk {
                                self.combo_break(skin);
                            }
                            if ev.field("playSound").map_or(true, |v| v.truthy()) {
                                self.set_player_vocals(0.0);
                                self.miss_sound(skin, audio, 0.5, 0.6);
                            }
                        }
                    }
                }
                PlayEvent::HoldFinished { side, direction, .. } => {
                    let lane = direction.index();
                    let s = if side == Side::Player { 0 } else { 1 };
                    self.strums[s][lane] = if s == 0 && !botplay && self.keys_held[lane] {
                        StrumAnim::Press
                    } else {
                        StrumAnim::Static
                    };
                    self.strum_timer[s][lane] = None;
                    // The player cover plays its end animation; the CPU one just vanishes.
                    if s == 0 {
                        if let Some(c) = &mut self.covers[0][lane] {
                            *c = Cover { phase: CoverPhase::End, since: pos };
                        }
                    } else {
                        self.covers[1][lane] = None;
                    }
                }
                PlayEvent::ChartEvent(i) => {
                    // `PlayState.processSongEvents`.
                    let ev = &self.session.events[i];
                    let kind = ev.event_kind.clone();
                    let scripted = self.scripts.song_event_handler(&kind);
                    // An event over a second late is dropped, unless its handler
                    // sets `processOldEvents` (or there is no handler at all).
                    let old_ok = scripted.unwrap_or_else(|| BUILTIN_EVENTS.iter().any(|(k, old)| *k == kind && *old));
                    let known = scripted.is_some() || BUILTIN_EVENTS.iter().any(|(k, _)| *k == kind);
                    if pos - ev.time > 1000.0 && (!known || !old_ok) {
                        continue;
                    }
                    let data = crate::scripting::song_event_data(&kind, ev.time, &ev.value);
                    let sev = crate::scripting::event(vec![("eventData", data.clone())]);
                    self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onSongEvent", sev.clone());
                    // `event.cancelEvent()` skips it.
                    if sev.field("eventCanceled").is_some_and(|v| v.truthy()) {
                        continue;
                    }
                    // A scripted event of the same id replaces the built-in one.
                    if self.scripts.song_event(gfx, self.world.as_mut(), audio, &kind, data) {
                        continue;
                    }
                    self.handle_event(i, step_ms);
                    if let Some(w) = &mut self.world {
                        if let Some((slot, c)) = self.char_swaps.remove(&i) {
                            w.put_character(slot, c);
                        }
                        w.handle_event(&self.session.events[i], step_ms);
                    }
                    if kind == "PlayAnimation" {
                        self.start_temp_vocals(i);
                    }
                }
                PlayEvent::Died => outcome = PlayOutcome::Died,
                _ => {}
            }
        }
        self.events = events;

        // Receptors (`Strumline.holdConfirm` / `StrumlineNote.update`).
        let confirm_len = self.lanes.as_ref().map_or(&skin.confirms[0], |l| &l.confirms[0]).duration(ANIM_FPS) as f64 * 1000.0;
        for side in 0..2 {
            for lane in 0..self.keys {
                if self.hold_active(side, lane, pos) {
                    match self.strums[side][lane] {
                        StrumAnim::ConfirmHold { .. } => {}
                        StrumAnim::Confirm { since } => {
                            if pos - since >= confirm_len {
                                self.strums[side][lane] = StrumAnim::ConfirmHold { since: pos };
                                self.strum_timer[side][lane] = None;
                            }
                        }
                        _ => self.strums[side][lane] = StrumAnim::Confirm { since: pos },
                    }
                } else if let StrumAnim::Confirm { since } = self.strums[side][lane] {
                    // onAnimationFinished starts the player release timer.
                    if side == 0 && self.strum_timer[0][lane].is_none() && pos - since >= confirm_len {
                        self.strum_timer[0][lane] = Some(since + confirm_len);
                    }
                }
                if let Some(t) = self.strum_timer[side][lane] {
                    if pos - t >= CONFIRM_HOLD_MS {
                        self.strum_timer[side][lane] = None;
                        self.strums[side][lane] = StrumAnim::Static;
                    }
                }
                // Hold covers advance start -> hold, and vanish after the end animation.
                if let (Some(c), Some((_, anims))) = (self.covers[side][lane], skin.covers.get(lane)) {
                    let age = ((pos - c.since) / 1000.0) as f32;
                    match c.phase {
                        CoverPhase::Start if age >= anims[0].duration(ANIM_FPS) => {
                            self.covers[side][lane] = Some(Cover { phase: CoverPhase::Hold, since: pos });
                        }
                        CoverPhase::End if age >= anims[2].duration(ANIM_FPS) => {
                            self.covers[side][lane] = None;
                        }
                        _ => {}
                    }
                }
            }
        }

        // World: characters dance on every step, camera bops, animations advance.
        let elapsed = self
            .last_frame
            .map(|t| now.duration_since(t).as_secs_f64().min(0.1))
            .unwrap_or(0.0);
        self.last_frame = Some(now);
        self.scene_time += elapsed as f32;
        if self.restart && self.vwoosh_cut.is_none() && self.scene_time >= (VWOOSH_DELAY_MS / 1000.0) as f32 {
            // vwooshTimer: the notes now on screen come in from 200 px out.
            let px_per_ms = PIXELS_PER_MS * self.scroll[0].at(pos).max(self.scroll[1].at(pos));
            self.vwoosh_cut = Some(pos + 720.0 / px_per_ms);
        }
        if let Some((t, _)) = &mut self.intro_fade {
            *t += elapsed as f32;
            if *t >= 1.0 {
                self.intro_fade = None;
            }
        }
        for p in &mut self.popups {
            p.update(elapsed as f32);
        }
        self.popups.retain(|p| p.age < p.delay + 0.2);
        self.popup_combo = self.session.tallies.combo;
        let step = self.session.conductor.current_step;
        let holding = [
            (0..self.keys).any(|l| self.hold_active(0, l, pos)),
            (0..self.keys).any(|l| self.hold_active(1, l, pos)),
        ];
        if let Some(w) = &mut self.world {
            if self.last_step == i64::MIN {
                self.last_step = step - 1;
            }
            let from = (self.last_step + 1).max(step - 16);
            for s in from..=step {
                w.on_step(s);
                let st = &mut self.scripts.state;
                st.step = s;
                st.beat = s.div_euclid(4);
                let ev = |s: i64| crate::scripting::event(vec![("step", Value::Int(s)), ("beat", Value::Int(s.div_euclid(4)))]);
                self.scripts.dispatch(gfx, Some(&mut *w), audio, "onStepHit", ev(s));
                if s.rem_euclid(4) == 0 {
                    self.scripts.dispatch(gfx, Some(&mut *w), audio, "onBeatHit", ev(s));
                }
            }
            w.update(elapsed, step_ms, holding, self.keys_held.iter().any(|&k| k));
            self.scripts.update_vis(w, &self.inst.pcm, pos);
        }
        // Scripts: the countdown and song start, then tweens, timers and `onUpdate`.
        self.scripts.state.song_pos = pos;
        self.scripts.state.song_length = Some(self.song_length_ms);
        // Health icons scripts asked for (`initHealthIcon` on a fetched character).
        if let Some(w) = self.world.as_mut() {
            for (slot, id) in std::mem::take(&mut w.swapped) {
                if slot < 2 {
                    let assets = self.scripts.assets();
                    if let Some(icon) = gfx.with_scope(self.tex_mark, |g| HealthIcon::load(g, assets, &id, slot == 0)) {
                        self.icons[slot] = Some(icon);
                    }
                }
            }
        }
        self.scripts.state.botplay = self.session.config.botplay;
        self.scripts.state.practice = self.session.config.practice;
        self.take_script_health();
        self.scripts.state.health = self.session.health;
        // Before `onCountdownStart`, so `playerStrumline.x` reads its real spot.
        let incoming = self.publish_strums(gfx, skin);
        if !self.script_started[0] {
            self.script_started[0] = true;
            self.build_strum_note_data();
            if self.start_ms < 0.0 {
                self.start_countdown(gfx, audio);
            } else {
                // Starting part-way in (`--start`): scripts still get `onCountdownStart`,
                // where many set up their HUD, as in V-Slice's playtest from a time.
                let ev = crate::scripting::event(vec![]);
                self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onCountdownStart", ev);
                self.scripts.state.hud_hidden = false;
            }
        }
        if !self.script_started[1] && pos >= 0.0 {
            self.script_started[1] = true;
            self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onSongStart", crate::scripting::event(vec![]));
        }
        for (side, idx) in incoming {
            let ev = self.note_event_ref(side, idx, None);
            self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onNoteIncoming", ev);
        }
        // `onKeyDownPrecise` / `onKeyUpPrecise`: (key code, modifier, timestamp in ns).
        for (code, down, at) in std::mem::take(&mut self.precise) {
            let t = self.song_time(audio, at);
            let which = if down { crate::scripting::SIG_KEY_DOWN } else { crate::scripting::SIG_KEY_UP };
            self.scripts.fire_signal(gfx, self.world.as_mut(), audio, which, vec![Value::Int(code), Value::Int(0), Value::Int((t * 1e6) as i64)]);
        }
        self.scripts.update(gfx, self.world.as_mut(), audio, elapsed);
        self.update_script_sub_state(gfx, audio, elapsed);
        self.take_script_splashes(skin);
        // Only meaningful inside a cancelled `onCountdownStart`.
        self.scripts.state.in_countdown_set = false;
        if std::mem::take(&mut self.scripts.state.stop_countdown) {
            self.countdown_paused = true;
            self.countdown_shown = None;
        }
        // `Countdown.skipCountdown()`: the song starts now.
        if std::mem::take(&mut self.scripts.state.skip_countdown) && self.song_pos < 0.0 {
            // Until the audio thread switches over, the clock holds at the new start.
            self.start_ms = 0.0;
            self.audio_id = audio.play(self.song_tracks.clone(), 0.0);
            // A script that cancelled the countdown and started the song itself
            // (`PlayState.instance.startSong()`): nothing holds it any more.
            if self.held {
                self.held = false;
                audio.set_paused(false);
            }
            self.scripts.state.hud_hidden = false;
        }
        self.take_script_health();
        self.scripts.state.cutscene_advance = false;
        self.scripts.state.keys_pressed.clear();
        self.scripts.state.keys_released.clear();
        if std::mem::take(&mut self.advance_dialogue) {
            self.scripts.advance_dialogue(gfx, self.world.as_mut(), audio);
        }
        if let Some(restart) = self.dialogue_cmd.take() {
            self.scripts.dialogue_command(gfx, self.world.as_mut(), audio, restart);
        }
        self.update_cutscene(gfx, audio, elapsed);
        if let Some((c, d)) = self.scripts.camera_flash() {
            self.script_flash = Some((c, d, pos));
        }
        self.last_step = self.last_step.max(step);
        // Health bar: `updateHealthBar` (a per-frame lerp, as in the original) and the icons.
        self.health_lerp = if botplay { HEALTH_MAX } else { self.health_lerp + (self.session.health - self.health_lerp) * 0.15 };
        if self.icon_step == i64::MIN {
            self.icon_step = step - 1;
        }
        let from = (self.icon_step + 1).max(step - 16);
        let bop = self.icon_bop();
        let st = &mut self.scripts.state;
        st.hud_health = self.health_lerp;
        st.score_text = if self.session.config.botplay { "Bot Play Enabled".to_owned() } else { format!("Score: {}", format_thousands(self.session.score())) };
        for (k, slot) in self.icons.iter_mut().enumerate() {
            let e = &mut st.hud[crate::scripting::HUD_ICON_P1 + k];
            // A script swapped the icon's frames.
            if std::mem::take(&mut e.frames_dirty) {
                if let (Some(base), Some(old)) = (&e.frames, slot.as_ref()) {
                    if let Some(new) = old.from_sparrow(gfx, base, &e.prefixes) {
                        *slot = Some(new);
                    }
                }
            }
            let Some(icon) = slot else { continue };
            if let Some(o) = e.offset {
                icon.set_offset(o);
            }
            e.face = icon.face().to_owned();
            icon.bop_every = e.bop_every;
            icon.bop_angle = e.bop_angle;
            for s in from..=step {
                icon.on_step(s, step_ms, st.icon_bop_scale, bop);
            }
            if let Some(face) = e.anim.take() {
                icon.set_face(&face);
            }
            icon.update(elapsed as f32, self.session.health, e.auto_update, bop);
        }
        self.icon_step = self.icon_step.max(step);
        // `onSongEnd`: a script may cancel it (an ending cutscene) and call `endSong` later.
        if let Some(t) = &mut self.death_wait {
            // Dying: the song is held until the delay is over.
            *t -= elapsed;
            outcome = if *t <= 0.0 { PlayOutcome::Died } else { PlayOutcome::Running };
            if *t <= 0.0 {
                self.death_wait = None;
            }
        } else if matches!(outcome, PlayOutcome::Died) {
            // `GAME_OVER`: a script may cancel the death.
            let ev = crate::scripting::event(vec![("cancelable", Value::Bool(true))]);
            self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onGameOver", ev.clone());
            if ev.field("eventCanceled").is_some_and(|v| v.truthy()) {
                outcome = PlayOutcome::Running;
            } else if self.world.as_ref().is_some_and(|w| w.chars[0].is_some()) {
                let delay = self.scripts.char_call(gfx, self.world.as_mut(), audio, 0, "getDeathPreTransitionDelay", vec![]).f();
                if delay > 0.0 {
                    audio.set_paused(true);
                    self.death_wait = Some(delay);
                    outcome = PlayOutcome::Running;
                }
            }
        }
        if matches!(outcome, PlayOutcome::Running) && pos > self.song_length_ms && !self.song_end_held {
            if self.song_end(gfx, audio) {
                outcome = PlayOutcome::Finished;
            } else {
                self.song_end_held = true;
            }
        }
        if std::mem::take(&mut self.scripts.state.end_song) && matches!(outcome, PlayOutcome::Running) && self.song_end(gfx, audio) {
            outcome = PlayOutcome::Finished;
        }
        outcome
    }

    /// A script sub state (`FlxG.state.openSubState(ScriptedMusicBeatSubState.init(...))`,
    /// e.g. a mod's credits roll): `create()` when it opens, `update(elapsed)`
    /// each frame, drawn over everything until it `close()`s.
    fn update_script_sub_state(&mut self, gfx: &mut Gfx, audio: &Audio, elapsed: f64) {
        if let Some(sub) = self.scripts.state.open_sub.take() {
            if matches!(sub, Value::Instance(_)) {
                self.scripts.state.close_sub = false;
                self.scripts.state.sub_state = Some(sub.clone());
                self.scripts.call_in(Some(&mut *gfx), self.world.as_mut(), audio, &sub, "create", vec![]);
            }
        }
        if let Some(sub) = self.scripts.state.sub_state.clone() {
            self.scripts.call_in(Some(&mut *gfx), self.world.as_mut(), audio, &sub, "update", vec![Value::Float(elapsed)]);
        }
        if std::mem::take(&mut self.scripts.state.close_sub) {
            if let Some(sub) = self.scripts.state.sub_state.take() {
                self.scripts.call_in(Some(&mut *gfx), self.world.as_mut(), audio, &sub, "destroy", vec![]);
            }
        }
    }

    /// Note hooks: scripts first, then the engine's sing for characters
    /// without a script that handles it.
    #[allow(clippy::too_many_arguments)]
    fn note_script(
        &mut self,
        gfx: &mut Gfx,
        audio: &Audio,
        name: &str,
        at: Option<(usize, usize)>,
        kind: &str,
        dir: NoteDirection,
        must_hit: bool,
        judgement: Option<&str>,
        params: &[funkin_core::song::NoteParamData],
    ) -> Value {
        self.take_script_health();
        self.scripts.state.health = self.session.health;
        let ev = match at {
            Some((side, idx)) => self.note_event_ref(side, idx, judgement),
            None => crate::scripting::note_event_params(kind, dir.index(), must_hit, judgement, params),
        };
        for (k, v) in std::mem::take(&mut self.event_extra) {
            ev.set_field(k, v);
        }
        let handled = self.scripts.dispatch_note(gfx, self.world.as_mut(), audio, name, ev.clone());
        // A `noAnim` note kind's script plays the characters' animations itself.
        if ev.field("eventCanceled").is_some_and(|v| v.truthy()) || self.scripts.note_kind_no_anim(kind) {
            return ev;
        }
        if let Some(w) = &mut self.world {
            for (slot, ct) in [(1, CharType::Dad), (0, CharType::Bf)] {
                if !handled[slot] {
                    if let Some(c) = w.char_mut(ct) {
                        c.on_note(name == "onNoteHit", must_hit, dir, kind);
                    }
                }
            }
            w.singers_note(name == "onNoteHit", must_hit, dir, kind);
        }
        ev
    }

    /// `BaseCharacter.playComboDropAnimation` for GF.
    fn gf_drop(&mut self, combo_count: u32) {
        if let Some(gf) = self.world.as_mut().and_then(|w| w.char_mut(CharType::Gf)) {
            gf.combo_drop(combo_count);
        }
    }

    pub fn draw(&self, gfx: &mut Gfx, skin: &NoteSkin, font: &Font, vcr: Option<&TtfFont>) {
        match &self.world {
            Some(w) => {
                gfx.begin([0.0, 0.0, 0.0, 1.0]);
                // Script cameras listed before camGame draw under it.
                for c in w.extra_cams_around_game(true) {
                    self.draw_cam(gfx, w, c, skin);
                }
                if !self.scripts.state.game_hidden {
                    w.draw(gfx);
                }
                if let Some((c, d, at)) = self.script_flash {
                    let k = 1.0 - ((self.song_pos - at) / 1000.0) as f32 / d.max(1e-3);
                    if k > 0.0 {
                        gfx.set_transform(Affine::IDENTITY);
                        gfx.rect(0.0, 0.0, 1280.0, 720.0, [c[0], c[1], c[2], k]);
                    }
                }
                if let Some((t, pixel)) = self.intro_fade {
                    // FlxG.camera.fade(BLACK, 1, true) after a retry.
                    let k = if pixel { (t * 10.0).floor() / 10.0 } else { t };
                    gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.0, 0.0, 0.0, 1.0 - k.clamp(0.0, 1.0)]);
                }
                // `FlxG.camera.filters = [new ShaderFilter(shader)]`.
                if !self.scripts.state.filters_off[0] {
                    with_filters(gfx, &self.scripts.state.cam_filters, |gfx, chain| gfx.post_filters(chain));
                }
                self.scripts.draw_fade(gfx, 0);
                self.scripts.draw_flx_fade(gfx, 0);
                gfx.set_transform(Affine::IDENTITY);
                for c in w.extra_cams_around_game(false) {
                    self.draw_cam(gfx, w, c, skin);
                }
                let z = w.camera.hud_zoom as f32;
                let [sx, sy] = w.camera.hud_shake_offset;
                gfx.set_transform(Affine::translate(sx as f32, sy as f32).then(&Affine::zoom_about(z, VIEW_W / 2.0, VIEW_H / 2.0)));
            }
            None => gfx.begin([0.1, 0.1, 0.12, 1.0]),
        }
        if !self.scripts.state.hud_hidden && self.scripts.state.hud_fade < 1.0 {
            // `camHUD.filters`: the HUD is filtered as a layer of its own.
            let hud_filtered = !self.scripts.state.filters_off[1] && !self.scripts.state.hud_filters.is_empty();
            if hud_filtered {
                gfx.begin_layer();
            }
            gfx.alpha_mul = 1.0 - self.scripts.state.hud_fade;
            self.draw_hud_layer(gfx, skin, font, vcr);
            gfx.alpha_mul = 1.0;
            if hud_filtered {
                with_filters(gfx, &self.scripts.state.hud_filters, |gfx, chain| gfx.end_layer(chain));
            }
        }
        self.scripts.draw_flx_fade(gfx, 1);
        gfx.set_transform(Affine::IDENTITY);
        if let Some(w) = &self.world {
            for c in w.extra_cams_above_hud() {
                self.draw_cam(gfx, w, c, skin);
            }
        }
        // camCutscene: script sprites, the conversation, the cutscene fade, then videos.
        if let Some(w) = &self.world {
            w.draw_screen(gfx);
        }
        self.scripts.draw_texts(gfx);
        self.scripts.draw_dialogue(gfx);
        self.scripts.draw_fade(gfx, 1);
        self.scripts.draw_flx_fade(gfx, 2);
        gfx.set_transform(Affine::IDENTITY);
        // VideoCutscene: the black screen, then the video.
        let st = &self.scripts.state;
        if let Some(v) = &self.video {
            if st.video_black {
                gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.0, 0.0, 0.0, 1.0]);
            }
            if !st.video_hidden {
                v.draw(gfx);
            }
        } else if let Some((t, _)) = self.video_fade {
            if st.video_black {
                let a = 1.0 - funkin_core::camera::ease("quadInOut", (t / 0.5).min(1.0)) as f32;
                gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.0, 0.0, 0.0, a]);
            }
        }
        // A script sub state (Sonic Jam's credits) draws over the whole play
        // state, which stops drawing under it (`persistentDraw = false`).
        if let (Some(sub), Some(w)) = (&self.scripts.state.sub_state, &self.world) {
            self.scripts.draw_group(gfx, w, sub);
        }
        // `FlxG.game.setFilters(...)`: over everything.
        with_filters(gfx, &self.scripts.state.game_filters, |gfx, chain| gfx.post_filters(chain));
    }

    /// A script FlxCamera: strumlines moved onto it (in world space), then its sprites.
    fn draw_cam(&self, gfx: &mut Gfx, w: &World, cam: u64, skin: &NoteSkin) {
        if let Some((m, alpha)) = w.extra_cam_view(cam) {
            for side in [1, 0] {
                if self.scripts.state.strum[side].cam == cam {
                    gfx.set_transform(m);
                    let prev = gfx.alpha_mul;
                    gfx.alpha_mul *= alpha;
                    self.draw_strumline(gfx, skin, side);
                    gfx.alpha_mul = prev;
                    gfx.set_transform(Affine::IDENTITY);
                }
            }
        }
        w.draw_extra_cam(gfx, cam);
    }

    fn draw_hud_layer(&self, gfx: &mut Gfx, skin: &NoteSkin, font: &Font, vcr: Option<&TtfFont>) {
        // camHUD in zIndex order: health bar 800, icons 850, combo popups 900,
        // strumlines 1000 (opponent) and 1001 (player), and the scripts' sprites.
        enum Item {
            Health,
            Icon(usize),
            Popup,
            Strum(usize),
            Prop(usize),
        }
        let hud = &self.scripts.state.hud;
        let z = |i: usize, d: i32| hud[i].z.unwrap_or(d);
        let mut items = vec![
            (z(crate::scripting::HUD_BAR_BG, 800), Item::Health),
            (z(crate::scripting::HUD_ICON_P1, 850), Item::Icon(0)),
            (z(crate::scripting::HUD_ICON_P2, 850), Item::Icon(1)),
            (900, Item::Popup),
            (1000, Item::Strum(1)),
            (1001, Item::Strum(0)),
        ];
        if let Some(w) = &self.world {
            items.extend(w.props_on(1).into_iter().map(|(z, i)| (z, Item::Prop(i))));
        }
        items.sort_by_key(|(z, _)| *z);
        for (_, it) in items {
            match it {
                Item::Health => self.draw_hud(gfx, skin, font, vcr),
                Item::Icon(k) => self.draw_icon(gfx, k),
                Item::Popup => self.draw_popup(gfx, skin),
                Item::Strum(side) if self.scripts.state.strum[side].cam < 3 => self.draw_strumline(gfx, skin, side),
                Item::Strum(_) => {}
                Item::Prop(i) => {
                    if let Some(w) = &self.world {
                        w.draw_screen_prop(gfx, i);
                    }
                }
            }
        }
        self.draw_countdown(gfx, skin);
    }

    /// One strumline: its background, receptors, notes and hold covers.
    fn draw_strumline(&self, gfx: &mut Gfx, skin: &NoteSkin, side: usize) {
        let mut kept_params = crate::gfx::shader::ShaderParams::default();
        kept_params.set("hue", vec![0.0]);
        kept_params.set("sat", vec![0.2]);
        kept_params.set("val", vec![1.0]);
        let pos = self.song_pos;
        let Some(ln) = self.lanes.as_ref() else { return };
        let (xs, side_alpha) = self.layout(skin);
        let ss = &self.scripts.state.strum[side];
        if !ss.visible || ss.alpha <= 0.0 {
            return;
        }
        let side_alpha = {
            let mut a = side_alpha;
            a[side] *= ss.alpha;
            a
        };
        let [ox, oy] = ss.off;
        let sign = if self.prefs.downscroll { -1.0 } else { 1.0 };
        let ghost = self.ghost.is_some();
        let ghost_dy = self.ghost.map_or(0.0, |t| sign * vwoosh_out(t));
        let sy = self.strum_y(skin) + oy;
        // `Strumline.getXPos` + the strumline's x: each lane's left edge.
        let lane_x = |cx: f32| cx - STRUMLINE_SIZE / 2.0;
        let xs = xs.map(|l| l.map(|c| c.map(|c| c + ox)));

        // Strumline backgrounds (`Strumline.background`, 16 px padding).
        if self.prefs.strumline_bg > 0.0 && ss.part_visible[crate::scripting::SG_BG] && !ghost {
            {
                let k = self.keys.max(1);
                let (Some(first), Some(last)) = (xs[side][0], xs[side][k - 1]) else { return };
                if last - first > k as f32 * NOTE_SPACING {
                    return; // split middlescroll lanes
                }
                let x = first - STRUMLINE_SIZE / 2.0 - 16.0;
                let w = ss.bg_w.unwrap_or(last - first + NOTE_SPACING + 32.0);
                let a = self.prefs.strumline_bg * side_alpha[side] * ss.part_alpha[crate::scripting::SG_BG];
                gfx.rect(x, 0.0, w, VIEW_H, [0.0, 0.0, 0.0, a]);
            }
        }

        // StrumlineNote: placed at INITIAL_OFFSET + the style's offsets; every
        // animation is centred on the hitbox (`centerOffsets`).
        let (rw, rh) = ln.strum_size;
        let receptor_cy = sy + ln.strum_off[1] + rh / 2.0;
        let receptor_dx = RECEPTOR_INITIAL_OFFSET + ln.strum_off[0] + rw / 2.0;

        {
            let line = if side == 0 {
                &self.session.player
            } else {
                &self.session.opponent
            };
            let sa = side_alpha[side];

            // Receptors.
            let strums_on = ss.part_visible[crate::scripting::SG_STRUMS];
            let strum_scale = ss.scale.unwrap_or([ln.strum_scale; 2]);
            for lane in 0..self.keys {
                let Some(cx) = xs[side][lane] else { continue };
                if !strums_on || !ss.lane_visible[lane] || ghost {
                    continue;
                }
                let mut lo = ss.lane_off[lane];
                let mut la = sa * ss.lane_alpha[lane] * ss.part_alpha[crate::scripting::SG_STRUMS];
                if !self.restart {
                    let (fa, fy) = arrow_fade(self.scene_time, lane);
                    la *= fa;
                    // Psych Engine fades the arrows in without the drop.
                    if !self.prefs.psych_time_bar {
                        lo[1] += fy;
                    }
                }
                // Forever Engine: receptors at 0.8 alpha (`setAlpha`) but when confirming.
                if self.prefs.forever_strums && matches!(self.strums[side][lane], StrumAnim::Static | StrumAnim::Press) {
                    la *= 0.8;
                }
                let (anim, t) = match self.strums[side][lane] {
                    StrumAnim::Static => (&ln.statics[lane], 0.0),
                    StrumAnim::Press => (&ln.presses[lane], 0.0),
                    StrumAnim::Confirm { since } | StrumAnim::ConfirmHold { since } => {
                        (&ln.confirms[lane], ((pos - since) / 1000.0) as f32)
                    }
                };
                if let Some(f) = anim.frame_at(t, ANIM_FPS, false) {
                    let [scx, scy] = ss.lane_scale[lane].unwrap_or(strum_scale);
                    skin.strum.draw_centered_xf(gfx, f, lane_x(cx) + receptor_dx + lo[0], receptor_cy + lo[1], scx, scy, ss.lane_angle[lane], [1.0, 1.0, 1.0, la]);
                }
            }

            // Notes and hold trails within the visible window.
            let px_per_ms = (PIXELS_PER_MS * self.scroll[side].at(pos)) as f32;
            let horizon = pos + (720.0 / px_per_ms as f64);
            let start = line.cursor().min(
                line.notes
                    .partition_point(|n| n.strum_time() < pos - 1000.0),
            );
            let hold_tex_w = gfx.texture_size(skin.hold).0;
            for (i, n) in line.notes[start..].iter().enumerate().take_while(|(_, n)| n.strum_time() <= horizon) {
                let idx = start + i;
                let lane = n.direction.index();
                if lane >= ln.note_frames.len() {
                    continue;
                }
                let hold_w = hold_tex_w * (ln.hold_u[lane][1] - ln.hold_u[lane][0]) * ln.hold_scale;
                let Some(cx) = xs[side][lane] else { continue };
                let dist = |t: f64| ((t - pos) as f32) * px_per_ms;
                let vw = match self.vwoosh_cut {
                    Some(cut) if n.strum_time() <= cut => sign * vwoosh_in(self.scene_time - (VWOOSH_DELAY_MS / 1000.0) as f32),
                    _ => 0.0,
                } + ghost_dy;

                if let Some(h) = &n.hold {
                    // A dropped hold is hidden completely (`holdNote.alpha = 0`).
                    let dropped = h.hit_note && h.missed_note;
                    if h.alive && !dropped && ss.part_visible[crate::scripting::SG_HOLDS] && ss.hold_visible.get(&idx).copied().unwrap_or(true) {
                        let end_t = n.strum_time() + h.full_sustain_length;
                        let near = if h.hit_note { dist(n.strum_time()).max(0.0) } else { dist(n.strum_time()) };
                        let far = dist(end_t);
                        if far > near {
                            // Strumline: y = strum.y - INITIAL_OFFSET + noteY + STRUMLINE_SIZE / 2
                            // (the trail's near end), drawn at minus the style's offsets.
                            let near_y = sy - RECEPTOR_INITIAL_OFFSET + sign * near + STRUMLINE_SIZE / 2.0 - ln.hold_off[1] + ss.hold_dy.get(&idx).copied().unwrap_or(0.0) + vw;
                            let x = match ss.hold_x.get(&idx) {
                                Some(&x) => x + hold_w / 2.0,
                                None => cx - ln.hold_off[0],
                            };
                            let a = sa * ss.hold_alpha.get(&idx).copied().unwrap_or(1.0) * ss.part_alpha[crate::scripting::SG_HOLDS];
                            draw_hold(gfx, skin, ln, lane, x, near_y, far - near, sign, a);
                        }
                    }
                }
                if (!n.has_been_hit || n.kept) && ss.part_visible[crate::scripting::SG_NOTES] && ss.note_visible.get(&idx).copied().unwrap_or(true) {
                    // NoteSprite: centred on the lane minus NUDGE, top at strum.y - INITIAL_OFFSET + noteY.
                    let y = sy - RECEPTOR_INITIAL_OFFSET + sign * dist(n.strum_time()) + ln.note_h[lane] / 2.0 + ss.dy.get(&idx).copied().unwrap_or(0.0) + vw;
                    let x = match ss.note_x.get(&idx) {
                        // A script's x is the sprite's left edge (hitbox at the skin's scale).
                        Some(&x) => x + skin.notes.frames[ln.note_frames[lane]].frame_w * ln.note_scale / 2.0,
                        None => cx - NOTE_NUDGE,
                    };
                    let [nsx, nsy] = ss.note_scale.get(&idx).copied().unwrap_or([ln.note_scale; 2]);
                    let angle = ss.note_angle.get(&idx).copied().unwrap_or(0.0);
                    let a = sa * ss.note_alpha.get(&idx).copied().unwrap_or(1.0) * ss.part_alpha[crate::scripting::SG_NOTES];
                    if y > -400.0 && y < VIEW_H + 400.0 {
                        if n.has_been_hit {
                            // A combo-break hit stays: `alpha = 0.5`, `desaturate()` (saturation 0.2).
                            let shader = gfx.shader_program(crate::gfx::builtin_shaders::HSV_SHADER, false).ok();
                            if let Some(id) = shader {
                                gfx.set_shader(Some((id, &kept_params, Default::default())));
                            }
                            skin.notes.draw_centered_xf(gfx, ln.note_frames[lane], x, y, nsx, nsy, angle, [1.0, 1.0, 1.0, a * 0.5]);
                            if shader.is_some() {
                                gfx.set_shader(None);
                            }
                        } else {
                            skin.notes.draw_centered_xf(gfx, ln.note_frames[lane], x, y, nsx, nsy, angle, [1.0, 1.0, 1.0, a]);
                        }
                    }
                }
            }
        }

        // Hold covers above the strumlines (`noteHoldCovers.zIndex = 40`).
        if ss.part_visible[crate::scripting::SG_COVERS] && !ghost {
            #[allow(clippy::needless_range_loop)]
            for lane in 0..self.keys {
                let (Some(c), Some((atlas, anims)), Some(cx)) = (self.covers[side][lane], skin.covers.get(lane), xs[side][lane]) else {
                    continue;
                };
                let (anim, looped) = match c.phase {
                    CoverPhase::Start => (&anims[0], false),
                    CoverPhase::Hold => (&anims[1], true),
                    CoverPhase::End => (&anims[2], false),
                };
                let t = ((pos - c.since) / 1000.0) as f32;
                let Some(f) = anim.frame_at(t, ANIM_FPS, looped) else { continue };
                // Strumline.playNoteHoldCover (the cover's top-left).
                let s = skin.cover_scale;
                let w = atlas.frames[0].frame_w * s;
                let x = lane_x(cx) + STRUMLINE_SIZE / 2.0 - w / 2.0 + skin.cover_off[0] * s - 12.0;
                let y = sy + RECEPTOR_INITIAL_OFFSET + STRUMLINE_SIZE / 2.0 + skin.cover_off[1] * s - 96.0;
                atlas.draw(gfx, f, x, y, s, [1.0, 1.0, 1.0, side_alpha[side]]);
            }
        }

        // Note splashes above the hold covers (`noteSplashes.zIndex = 50`).
        if let Some(sp) = skin.splash.as_ref().filter(|_| ss.part_visible[crate::scripting::SG_SPLASHES] && !ghost) {
            let s = sp.scale;
            let (fw, fh) = sp.atlas.frames.first().map_or((0.0, 0.0), |f| (f.frame_w, f.frame_h));
            gfx.set_blend(sp.blend);
            for p in &self.splashes[side] {
                if let Some(a) = &p.art {
                    let t = ((pos - p.since) / 1000.0) as f32;
                    let Some(f) = a.anim.frame_at(t, p.fps, false).filter(|_| t <= a.anim.duration(p.fps)) else { continue };
                    let s = a.scale;
                    let dx = a.x - a.off[0] + fw / 2.0 * (1.0 - s);
                    let dy = a.y - a.off[1] + fh / 2.0 * (1.0 - s);
                    sp.atlas.draw(gfx, f, dx, dy, s, [1.0, 1.0, 1.0, sp.alpha * side_alpha[side]]);
                    continue;
                }
                let (Some(anim), Some(cx)) = (sp.anims[p.lane % 4].get(p.variant), xs[side][p.lane]) else { continue };
                let t = ((pos - p.since) / 1000.0) as f32;
                if t > anim.duration(p.fps) {
                    continue;
                }
                let Some(f) = anim.frame_at(t, p.fps, false) else { continue };
                // x/y as playNoteSplash sets them; drawn less `offset` (30% of the
                // hitbox), scaled about the frame's centre.
                let x = lane_x(cx) + RECEPTOR_INITIAL_OFFSET + sp.offsets[0] * s;
                let y = sy - RECEPTOR_INITIAL_OFFSET + sp.offsets[1] * s;
                let dx = x - fw * s * 0.3 + fw / 2.0 * (1.0 - s);
                let dy = y - fh * s * 0.3 + fh / 2.0 * (1.0 - s);
                sp.atlas.draw(gfx, f, dx, dy, s, [1.0, 1.0, 1.0, sp.alpha * side_alpha[side]]);
            }
            gfx.set_blend(crate::gfx::Blend::Normal);
        }

    }

    /// `PauseSubState.musicSuffix`, if the player's script set it.
    pub fn pause_music_suffix(&self) -> Option<String> {
        self.scripts.class_static_str("PauseSubState", "musicSuffix")
    }

    pub fn in_conversation(&self) -> bool {
        self.scripts.in_dialogue()
    }

    /// A CUTSCENE_ADVANCE press, for scripts (`controls.CUTSCENE_ADVANCE`).
    /// `PlayState.instance.health = x` from a script.
    fn take_script_health(&mut self) {
        if std::mem::take(&mut self.scripts.state.health_set) {
            self.session.health = self.scripts.state.health.min(HEALTH_MAX);
        }
        // `PlayState.instance.songScore += ...` (Sonic Jam's taunt bonus).
        if std::mem::take(&mut self.scripts.state.score_set) {
            self.session.song_score = self.scripts.state.song_score;
        }
        self.scripts.state.song_score = self.session.song_score;
        self.scripts.state.tallies = self.session.tallies;
    }

    /// The song script's `getStickerPackId` override, if any (the results screen's pack).
    pub fn song_sticker_pack(&mut self, audio: &Audio) -> Option<Option<String>> {
        let (d, v) = (self.request.difficulty.clone(), self.request.variation.clone());
        self.scripts.song_sticker_pack(audio, &d, &v)
    }

    /// `currentConversation.pause()` / `resume()` (the pause menu opening/closing).
    pub fn pause_conversation(&mut self, audio: &Audio, paused: bool) {
        if self.scripts.in_dialogue() {
            self.scripts.pause_dialogue(self.world.as_mut(), audio, paused);
        }
    }

    /// "Skip Dialogue" / "Restart Dialogue" (done on the next update).
    pub fn conversation_command(&mut self, restart: bool) {
        if self.scripts.in_dialogue() {
            self.dialogue_cmd = Some(restart);
        }
    }

    /// A key for `FlxG.keys` (Flixel code).
    pub fn script_key(&mut self, code: i64, pressed: bool) {
        let st = &mut self.scripts.state;
        if pressed {
            if st.keys_down.insert(code) {
                st.keys_pressed.insert(code);
                self.precise.push((code, true, Instant::now()));
            }
        } else if st.keys_down.remove(&code) {
            st.keys_released.insert(code);
            self.precise.push((code, false, Instant::now()));
        }
    }

    /// A script cancelled the countdown (a cutscene): the song's audio stays paused.
    pub fn song_held(&self) -> bool {
        self.held
    }

    /// A `VideoCutscene` is up (the pause menu then offers Skip / Restart Cutscene).
    pub fn video_playing(&self) -> bool {
        self.video.is_some()
    }

    /// Hold the cutscene video's sound while the game is paused.
    pub fn pause_video(&mut self, audio: &Audio, paused: bool) {
        if let Some(v) = &mut self.video {
            v.set_paused(audio, paused);
        }
    }

    /// "Skip Cutscene": `VideoCutscene.finishVideo()`, as if it had ended.
    pub fn skip_video(&mut self) {
        if self.video.is_some() {
            self.scripts.state.video_finish = true;
        }
    }

    /// "Restart Cutscene": open the same video again from the start.
    pub fn restart_video(&mut self) {
        if self.video.is_some() {
            self.video = None;
            self.scripts.state.video_request = self.video_key.clone();
        }
    }

    pub fn cutscene_advance(&mut self) {
        self.scripts.state.cutscene_advance = true;
    }

    /// `PlayState.mayPauseGame` (a script's cutscene may forbid pausing).
    pub fn may_pause(&self) -> bool {
        !self.scripts.state.no_pause
    }

    /// `CUTSCENE_ADVANCE` during a conversation.
    pub fn advance_conversation(&mut self) {
        self.advance_dialogue = true;
    }

    /// `PlayState.startCountdown`: tell the scripts; one may cancel it (for a
    /// cutscene), which holds the song until it calls `startCountdown` again.
    /// A note event whose `note` is the live note (`side` 0 = player), so scripts
    /// can move it (`event.note.x = ...`) as well as read its chart data.
    fn note_event_ref(&mut self, side: usize, idx: usize, judgement: Option<&str>) -> funkin_script::Value {
        let line = if side == 0 { &self.session.player } else { &self.session.opponent };
        let n = &line.notes[idx];
        let kind = n.data.kind.clone().unwrap_or_default();
        let ev = crate::scripting::note_event_params(&kind, n.direction.index(), side == 0, judgement, &n.data.params);
        let r = crate::scripting::note_ref(side, idx);
        if let (Some(plain), funkin_script::Value::Host(h)) = (ev.field("note"), &r) {
            // The strumline's own `SongNoteData` (so `noteData.indexOf(note.noteData)` finds it).
            let shared = match &self.scripts.state.strum_note_data[side] {
                funkin_script::Value::Array(a) => a.borrow().get(idx).cloned(),
                _ => None,
            };
            match shared {
                Some(d) => {
                    plain.set_field("noteData", d);
                }
                None => {
                    if let Some(d) = plain.field("noteData") {
                        fill_note_data(&d, n);
                    }
                }
            }
            self.scripts.state.note_info.insert(h.id, plain);
        }
        ev.set_field("note", r);
        ev
    }

    /// Each strumline's notes as `SongNoteData`, for `strumline.noteData`.
    fn build_strum_note_data(&mut self) {
        for side in 0..2 {
            let line = if side == 0 { &self.session.player } else { &self.session.opponent };
            let list: Vec<funkin_script::Value> = line
                .notes
                .iter()
                .map(|n| {
                    let kind = n.data.kind.clone().unwrap_or_default();
                    let ev = crate::scripting::note_event_params(&kind, n.direction.index(), side == 0, None, &n.data.params);
                    let d = ev.field("note").and_then(|p| p.field("noteData")).unwrap_or(funkin_script::Value::Null);
                    fill_note_data(&d, n);
                    d
                })
                .collect();
            self.scripts.state.strum_note_data[side] = funkin_script::Value::array(list);
        }
    }

    /// Tell scripts where the strumlines and their notes are this frame
    /// (`strumline.x`, `strumlineNotes.members`, `notes`, `holdNotes`), and drop
    /// last frame's note `y` changes. Returns the notes that just came into view.
    fn publish_strums(&mut self, gfx: &Gfx, skin: &NoteSkin) -> Vec<(usize, usize)> {
        use crate::scripting::NoteView;
        let pos = self.song_pos;
        let (xs, _) = self.layout(skin);
        let sign = if self.prefs.downscroll { -1.0 } else { 1.0 };
        let sy = self.strum_y(skin);
        let Some(ln) = self.lanes.take() else { return vec![] };
        let keys = self.keys.min(ln.note_frames.len()).max(1);
        self.scripts.state.may_hit = self.session.player.notes_may_hit(pos);
        self.scripts.state.may_ghost_tap = self.session.player.may_ghost_tap(pos);
        let (rw, rh) = ln.strum_size;
        let lane_x = |cx: f32| cx - STRUMLINE_SIZE / 2.0;
        let hold_tex_w = gfx.texture_size(skin.hold).0;
        let mut incoming = vec![];
        for side in 0..2 {
            let line = if side == 0 { &self.session.player } else { &self.session.opponent };
            let st = &mut self.scripts.state.strum[side];
            let fallback = if side == 0 { VIEW_W / 2.0 + STRUMLINE_X_OFFSET } else { STRUMLINE_X_OFFSET };
            let cxs: [f32; MAX_KEY_COUNT] = std::array::from_fn(|l| xs[side][l].unwrap_or(fallback + ln.xpos[side].get(l).copied().unwrap_or(l as f32 * NOTE_SPACING) + STRUMLINE_SIZE / 2.0));
            st.keys = keys;
            st.base = [lane_x(cxs[0]), sy];
            st.width = cxs[keys - 1] - cxs[0] + STRUMLINE_SIZE;
            st.height = rh;
            st.skin_scale = [ln.strum_scale, ln.note_scale];
            st.downscroll = self.prefs.downscroll;
            st.speed = self.scroll[side].at(pos) as f32;
            for lane in 0..keys {
                st.receptors[lane] = [lane_x(cxs[lane]) + RECEPTOR_INITIAL_OFFSET + ln.strum_off[0], sy + ln.strum_off[1], rw, rh];
                st.anims[lane] = match self.strums[side][lane] {
                    StrumAnim::Static => "static",
                    StrumAnim::Press => "press",
                    StrumAnim::Confirm { .. } => "confirm",
                    StrumAnim::ConfirmHold { .. } => "confirm-hold",
                };
                st.key_held[lane] = NoteDirection::from_index(lane).is_some_and(|d| line.is_key_held(d));
            }
            st.dy.clear();
            st.hold_dy.clear();
            st.notes.clear();
            st.holds.clear();
            let px_per_ms = (PIXELS_PER_MS * self.scroll[side].at(pos)) as f32;
            let horizon = pos + (720.0 / px_per_ms.max(1e-3) as f64);
            let start = line.cursor().min(line.notes.partition_point(|n| n.strum_time() < pos - 1000.0));
            let (ox, oy) = (st.off[0], st.off[1]);
            for (idx, n) in line.notes.iter().enumerate().skip(start).take_while(|(_, n)| n.strum_time() <= horizon) {
                let lane = n.direction.index();
                if lane >= ln.note_frames.len() {
                    continue;
                }
                let hold_w = hold_tex_w * (ln.hold_u[lane][1] - ln.hold_u[lane][0]) * ln.hold_scale;
                let cx = cxs[lane];
                let dist = ((n.strum_time() - pos) as f32) * px_per_ms;
                let f = &skin.notes.frames[ln.note_frames[lane]];
                let (w, h) = (f.frame_w * ln.note_scale, f.frame_h * ln.note_scale);
                let mut v = NoteView {
                    idx,
                    dir: lane,
                    x: cx - NOTE_NUDGE - w / 2.0 + ox,
                    y: sy - RECEPTOR_INITIAL_OFFSET + sign * dist + oy,
                    w,
                    h,
                    hit: n.has_been_hit,
                    missed: n.has_missed,
                    strum_time: n.strum_time(),
                    ..Default::default()
                };
                if let Some(hd) = &n.hold {
                    let near = if hd.hit_note { dist.max(0.0) } else { dist };
                    v.has_hold = hd.full_sustain_length > 0.0;
                    v.hold_x = cx - ln.hold_off[0] - hold_w / 2.0 + ox;
                    v.hold_y = sy - RECEPTOR_INITIAL_OFFSET + sign * near + STRUMLINE_SIZE / 2.0 - ln.hold_off[1] + oy;
                    v.sustain = hd.sustain_length;
                    v.full_sustain = hd.full_sustain_length;
                    v.hit = hd.hit_note || n.has_been_hit;
                    v.missed = hd.missed_note || n.has_missed;
                    if v.has_hold && hd.alive {
                        st.holds.push(v.clone());
                    }
                }
                if !n.has_been_hit {
                    st.notes.push(v);
                }
                if idx >= self.incoming[side] {
                    self.incoming[side] = idx + 1;
                    if !n.has_been_hit {
                        incoming.push((side, idx));
                    }
                }
            }
        }
        self.lanes = Some(ln);
        incoming
    }

    /// Before the HUD's first draw, give `healthBarBG.y` etc. their spots so
/// scripts that lay out around them in `onCountdownStart` read real values.
fn seed_hud_rects(&self, gfx: &Gfx, skin: &NoteSkin) {
    seed_hud(&self.scripts.state.hud, gfx, skin.health_bar, self.prefs.psych_health_bar, self.prefs.leather_health_bar, self.prefs.forever_health_bar, self.prefs.downscroll, &self.icons, self.health_lerp);
}

fn start_countdown(&mut self, gfx: &mut Gfx, audio: &Audio) {
    let ev = crate::scripting::event(vec![]);
    self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onCountdownStart", ev.clone());
    let mut cancelled = ev.field("eventCanceled").is_some_and(|v| v.truthy());
    // Cancelled, but the script set `isInCountdown = true` (and the Conductor to
    // the song's start): PlayState runs the clock on and starts the song with
    // no countdown shown. QT Rewired's Go Go Go does this after its intro.
    if std::mem::take(&mut self.scripts.state.in_countdown_set) && cancelled {
        cancelled = false;
        self.countdown_paused = true;
        self.countdown_shown = None;
        self.scripts.state.skip_countdown = true;
    }
    if !cancelled {
        self.scripts.state.hud_hidden = false;
    }
    if cancelled != self.held {
        self.held = cancelled;
        audio.set_paused(cancelled);
    }
}

/// Script cutscene requests: videos and restarting the countdown.
/// Dispatch `onSongEnd`; `false` if a script cancelled it.
fn song_end(&mut self, gfx: &mut Gfx, audio: &Audio) -> bool {
    let ev = crate::scripting::event(vec![]);
    self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onSongEnd", ev.clone());
    !ev.field("eventCanceled").is_some_and(|v| v.truthy())
}

/// `VideoCutscene`: open requested videos, play them, then fade out and run
/// the cutscene's follow-up (`onCutsceneFinish`).
fn update_cutscene(&mut self, gfx: &mut Gfx, audio: &Audio, elapsed: f64) {
    if let Some(i) = self.scripts.state.video_signal_fire.take() {
        self.scripts.video_signal(gfx, self.world.as_mut(), audio, i);
    }
    // A script's pauseVideo / resumeVideo / restartVideo (and its signal).
    let mut restarted = false;
    if let Some(ctl) = self.scripts.state.video_ctl.take() {
        if let Some(v) = &mut self.video {
            match ctl {
                0 | 1 => {
                    v.set_paused(audio, ctl == 0);
                    self.scripts.video_signal(gfx, self.world.as_mut(), audio, 1 + ctl as usize);
                }
                _ => {
                    self.video = None;
                    self.scripts.state.video_request = self.video_key.clone();
                    restarted = true;
                }
            }
        }
    }
    if let Some(key) = self.scripts.state.video_request.take() {
        self.video_key = Some(key.clone());
        let file = if key.contains('.') { key.clone() } else { format!("{key}.mp4") };
        let file = file.rsplit(':').next().unwrap_or(&file).trim_start_matches("videos/").to_owned();
        let path = self.scripts.assets().root().join("videos").join("videos").join(&file);
        self.video = None;
        self.video_fade = None;
        match funkin_core::vfs::read(&path).map_err(|e| e.to_string()).and_then(crate::video::Video::open) {
            Ok(v) => {
                self.video = Some(v);
                self.scripts.state.video_playing = true;
                self.scripts.video_signal(gfx, self.world.as_mut(), audio, if restarted { 3 } else { 0 });
            }
            Err(e) => {
                // As when a video can't play in the original: finish at once.
                log::warn!("cutscene {file}: {e}");
                self.scripts.state.video_finish = true;
            }
        }
    }
    if std::mem::take(&mut self.scripts.state.video_destroy) {
        self.video = None;
        self.video_fade = None;
        self.scripts.state.video_playing = false;
        self.scripts.state.video_finish = false;
    }
    let ended = self.video.as_mut().is_some_and(|v| v.update(elapsed as f32, gfx, audio));
    if ended || std::mem::take(&mut self.scripts.state.video_finish) {
        // `finishVideo`: drop the video, show the HUD, fade the black screen out.
        self.video = None;
        self.scripts.state.video_playing = false;
        self.scripts.state.hud_hidden = false;
        self.video_fade = Some((0.0, self.scripts.state.video_type));
    }
    if let Some((t, kind)) = &mut self.video_fade {
        *t += elapsed;
        if *t >= 0.5 {
            let kind = *kind;
            self.video_fade = None;
            self.scripts.dispatch(gfx, self.world.as_mut(), audio, "onVideoEnd", crate::scripting::event(vec![]));
            self.scripts.video_signal(gfx, self.world.as_mut(), audio, 4);
            match kind {
                0 => self.scripts.state.start_countdown = true,
                1 => self.scripts.state.end_song = true,
                _ => {}
            }
        }
    }
    if std::mem::take(&mut self.scripts.state.start_countdown) && self.held {
        self.start_countdown(gfx, audio);
    }
}

/// `Subtitles`: lines active at the instrumental's time, VCR 30 on a
/// half-transparent box, 139 px from the bottom (or the top in downscroll).
pub fn draw_subtitles(&self, gfx: &mut Gfx, vcr: Option<&crate::gfx::ttf::TtfFont>) {
    let Some(vcr) = vcr else { return };
    let t = self.song_pos - self.offset_ms;
    let script = if self.prefs.subtitles { self.scripts.state.script_subtitles() } else { None };
    let mut lines: Vec<&str> = Vec::new();
    if let Some(s) = &script {
        lines = s.iter().map(String::as_str).collect();
    } else {
        for s in self.subtitles.iter().filter(|s| t >= s.start && t <= s.end) {
            for (i, l) in s.text.lines().enumerate() {
                lines.insert(i, l);
            }
        }
    }
    if lines.is_empty() {
        return;
    }
    let line_h = 34.0;
    let h = lines.len() as f32 * line_h + 4.0;
    let w = lines.iter().map(|l| vcr.width(gfx, l, 30.0)).fold(0.0, f32::max) + 4.0;
    let y = if self.prefs.downscroll { 139.0 } else { VIEW_H - h - 139.0 };
    let x = (VIEW_W - w) / 2.0;
    gfx.rect(x, y, w, h, [0.0, 0.0, 0.0, 0.5]);
    for (i, l) in lines.iter().enumerate() {
        let lw = vcr.width(gfx, l, 30.0);
        vcr.draw(gfx, l, (VIEW_W - lw) / 2.0 - 2.0, y + i as f32 * line_h, 30.0, WHITE);
    }
}

fn draw_popup(&self, gfx: &mut Gfx, _skin: &NoteSkin) {
    for p in &self.popups {
        let a = p.alpha();
        if a > 0.0 {
            let (x, y) = if p.pixel { (p.x.round(), p.y.round()) } else { (p.x, p.y) };
            gfx.sprite(p.tex, x, y, p.scale, [1.0, 1.0, 1.0, a]);
        }
    }
}

fn draw_countdown(&self, gfx: &mut Gfx, skin: &NoteSkin) {
    let Some((i, shown_at)) = self.countdown_shown else {
        return;
    };
    let age = (self.song_pos - shown_at) / self.beat_ms;
    if !(0.0..1.0).contains(&age) {
        return;
    }
    if let Some(t) = skin.countdown[i] {
        // screenCenter() on the scaled sprite; pixel styles fade in 8 steps.
        let (w, h) = gfx.texture_size(t);
        let s = skin.countdown_scale;
        let fade = if skin.countdown_pixel { stepped(age as f32, 8.0) } else { cube_in_out(age as f32) };
        let o = skin.countdown_off[i];
        gfx.sprite(t, (VIEW_W - w * s) / 2.0 + o[0], (VIEW_H - h * s) / 2.0 + o[1], s, [1.0, 1.0, 1.0, 1.0 - fade]);
    }
}

/// Psych Engine's time bar (`timeBar` + `timeTxt`, "Time Left" mode): a
/// 400x19 bar filling white with the song's progress, with the time left in
/// VCR 32 over it. It fades in over 0.5 s (`circOut`) when the song starts.
fn draw_psych_time_bar(&self, gfx: &mut Gfx, vcr: Option<&TtfFont>) {
    let pos = self.song_pos;
    if pos < 0.0 || self.song_length_ms <= 0.0 {
        return;
    }
    let t = (pos / 500.0).min(1.0) as f32;
    let alpha = (1.0 - (t - 1.0) * (t - 1.0)).sqrt();
    // timeTxt: x = STRUM_X + width / 2 - 248, y = 19 (height - 44 in downscroll).
    let txt_y = if self.prefs.downscroll { VIEW_H - 44.0 } else { 19.0 };
    let txt_h = vcr.map(|v| v.text_height(32.0, 1)).unwrap_or(40.0);
    let (bw, bh) = (400.0, 19.0);
    let bx = ((VIEW_W - bw) / 2.0).floor();
    let by = (txt_y + txt_h / 4.0).floor();
    let k = (pos / self.song_length_ms).clamp(0.0, 1.0) as f32;
    let (ix, iy, iw, ih) = (bx + 3.0, by + 3.0, bw - 6.0, bh - 6.0);
    gfx.rect(bx, by, bw, bh, [0.0, 0.0, 0.0, alpha]);
    gfx.rect(ix, iy, (iw * k).round(), ih, [1.0, 1.0, 1.0, alpha]);
    let Some(v) = vcr else { return };
    // FlxStringUtil.formatTime(seconds left, false): "m:ss".
    let left = ((self.song_length_ms - pos) / 1000.0).floor().max(0.0) as u64;
    let text = format!("{}:{:02}", left / 60, left % 60);
    let w = v.width(gfx, &text, 32.0);
    let x = 42.0 + VIEW_W / 2.0 - 248.0 + (400.0 - w) / 2.0 - 2.0;
    crate::menus::options::draw_outlined_alpha(gfx, v, &text, x, txt_y, 32.0, 2.0, alpha);
}

/// Leather Engine's time bar (`timeBarBG` + `infoTxt`, the "leather engine"
/// style): the health bar's graphic at the top of the screen (1 px down, or
/// at the bottom in downscroll), filling left to right in the colour of the
/// character the camera follows, with "Song ~ DIFFICULTY (m:ss left)" in VCR 16
/// over its top edge.
fn draw_leather_time_bar(&self, gfx: &mut Gfx, skin: &NoteSkin, vcr: Option<&TtfFont>) {
    let (bw, bh) = gfx.texture_size(skin.health_bar);
    let bx = ((VIEW_W - bw) / 2.0).floor();
    let by = if self.prefs.downscroll { VIEW_H - (bh + 1.0) } else { 1.0 };
    gfx.sprite(skin.health_bar, bx, by, 1.0, WHITE);
    let (ix, iy, iw, ih) = (bx + 4.0, by + 4.0, bw - 8.0, bh - 8.0);
    gfx.rect(ix, iy, iw, ih, [0.0, 0.0, 0.0, 1.0]);
    let k = if self.song_length_ms > 0.0 { (self.song_pos / self.song_length_ms).clamp(0.0, 1.0) as f32 } else { 0.0 };
    // `timeBar.color` on each beat: the player's colour on their sections.
    let focus = self.world.as_ref().map_or(0, |w| w.focus_char);
    let c = self.icons[if focus == 1 { 1 } else { 0 }].as_ref().map(|c| c.color).unwrap_or([1.0; 3]);
    gfx.rect(ix, iy, ((iw * k * 400.0).floor() / 400.0).round(), ih, [c[0], c[1], c[2], 1.0]);
    let Some(v) = vcr else { return };
    let diff = self.request.difficulty.to_uppercase();
    let bot = if self.session.config.botplay { " (BOT)" } else { "" };
    let text = if self.song_pos < 0.0 || self.song_length_ms <= 0.0 {
        format!("{} - {diff}{bot}", self.song_name)
    } else {
        let left = ((self.song_length_ms - self.song_pos) / 1000.0).floor().max(0.0) as u64;
        format!("{} ~ {diff} ({}:{:02})", self.song_name, left / 60, left % 60)
    };
    let w = text_w(gfx, v, &text);
    draw_score_text(gfx, v, &text, (VIEW_W - w) / 2.0, by, 1.0);
}

/// Psych Engine's `scoreTxt` ("Score: N | Misses: N | Rating: Name (pct%) -
/// FC", VCR 20, centred, 40 px below the bar's top, bopping to 1.075x on each
/// hit) and the flashing "BOTPLAY" over the bar.
fn draw_psych_score(&self, gfx: &mut Gfx, vcr: Option<&TtfFont>, by: f32) {
    let Some(v) = vcr else { return };
    let t = &self.session.tallies;
    let text = format!("Score: {} | Misses: {} | Rating: {}", self.session.score(), t.missed, psych_rating(t));
    let hud = &self.scripts.state.hud;
    let se = &hud[crate::scripting::HUD_SCORE];
    // doScoreBop: 1.075 back to 1 over 0.2 s.
    let k = self.score_bop.map_or(1.0, |at| ((self.scene_time - at) / 0.2).clamp(0.0, 1.0));
    let s = 1.075 - 0.075 * k;
    let size = 20.0 * s;
    let w = v.width(gfx, &text, size);
    let lh = v.line_height(20.0);
    let (sx, sy) = (se.pos[0].unwrap_or(0.0), se.pos[1].unwrap_or(by + 40.0));
    se.rect.set([sx, sy, VIEW_W, lh]);
    if se.visible && !se.removed && se.alpha > 0.0 {
        let x = sx + (VIEW_W - w) / 2.0;
        let y = sy + lh * (1.0 - s) / 2.0;
        crate::menus::options::draw_outlined_alpha(gfx, v, &text, x, y, size, 1.25, se.alpha);
    }
    if self.session.config.botplay {
        // botplaySine: alpha = 1 - sin(pi * t), clamped.
        let a = (1.0 - (std::f32::consts::PI * self.scene_time).sin()).clamp(0.0, 1.0);
        let label = "BOTPLAY";
        let w = v.width(gfx, label, 32.0);
        let y = if self.prefs.downscroll { by + 70.0 } else { by - 90.0 };
        crate::menus::options::draw_outlined_alpha(gfx, v, label, 400.0 + (VIEW_W - 800.0 - w) / 2.0, y, 32.0, 1.25, a);
    }
}

/// Forever Engine's `ClassHUD` text: the score line ("Score: N • Accuracy:
/// N% [FC] • Combo Breaks: N • Rank: X", VCR 16, centred 40 px under the
/// bar's top), "- Song [DIFFICULTY] -" (VCR 20) at the top (bottom in
/// downscroll), "RUSTED MIC v<ours>" (a parody of "FOREVER ENGINE v0.3.2h") top-right, and the
/// pulsing "[AUTOPLAY]" under the title.
fn draw_forever_hud(&self, gfx: &mut Gfx, vcr: Option<&TtfFont>, by: f32) {
    use crate::menus::options::draw_outlined_alpha;
    let Some(v) = vcr else { return };
    let t = &self.session.tallies;
    let judged = t.sick + t.good + t.bad + t.shit + t.missed;
    let mut text = format!("Score: {}", self.session.score());
    // Timings: sick 100, good 75, bad 25, shit and miss 0 a note (from 0.001).
    let acc = if judged == 0 { 0.0 } else { (0.001 + t.sick as f64 * 100.0 + t.good as f64 * 75.0 + t.bad as f64 * 25.0) / judged as f64 };
    // The best rank reached so far that the accuracy still clears; it keeps
    // the last one when it drops under all of them.
    const RANKS: [(f64, &str); 8] = [(100.0, "S+"), (95.0, "S"), (90.0, "A"), (85.0, "B"), (80.0, "C"), (75.0, "D"), (70.0, "E"), (65.0, "F")];
    if judged > 0 {
        if let Some((_, r)) = RANKS.iter().find(|(min, _)| acc >= *min) {
            self.forever_rank.set(r);
        }
    }
    // The worst judgement so far's label: SFC, GFC, FC, else SDCB under 10 misses.
    let fc = if judged == 0 {
        ""
    } else if t.missed == 0 && t.shit == 0 {
        if t.bad > 0 {
            "FC"
        } else if t.good > 0 {
            "GFC"
        } else {
            "SFC"
        }
    } else if t.missed < 10 {
        "SDCB"
    } else {
        ""
    };
    let fc = if fc.is_empty() { String::new() } else { format!(" [{fc}] ") };
    text += &format!(" • Accuracy: {}%{fc}", fmt_haxe_float((acc * 100.0).floor() / 100.0));
    text += &format!(" • Combo Breaks: {}", t.missed);
    text += &format!(" • Rank: {}", self.forever_rank.get());
    let se = &self.scripts.state.hud[crate::scripting::HUD_SCORE];
    let w = v.width(gfx, &text, 16.0);
    let (sx, sy) = (se.pos[0].unwrap_or(0.0), se.pos[1].unwrap_or((by + 40.0).floor()));
    se.rect.set([sx, sy, VIEW_W, v.line_height(16.0)]);
    if se.visible && !se.removed && se.alpha > 0.0 {
        draw_outlined_alpha(gfx, v, &text, sx + (VIEW_W - w) / 2.0, sy, 16.0, 1.5, se.alpha);
    }
    let mark = concat!("RUSTED MIC v", env!("CARGO_PKG_VERSION"));
    let w = v.width(gfx, mark, 16.0);
    draw_outlined_alpha(gfx, v, mark, VIEW_W - (w + 5.0), 5.0, 16.0, 2.0, 1.0);
    let title = format!("- {} [{}] -", self.song_name.replace('-', " "), self.request.difficulty.to_uppercase());
    let w = v.width(gfx, &title, 20.0);
    let ty = if self.prefs.downscroll { VIEW_H - 40.0 } else { 10.0 };
    draw_outlined_alpha(gfx, v, &title, (VIEW_W - w) / 2.0, ty, 20.0, 2.0, 1.0);
    if self.session.config.botplay {
        // autoplaySine += 45 a second; alpha = 1 - sin(pi * sine / 80).
        let a = (1.0 - (std::f32::consts::PI * 45.0 * self.scene_time / 80.0).sin()).clamp(0.0, 1.0);
        let label = "[AUTOPLAY]";
        let w = v.width(gfx, label, 32.0);
        let y = if self.prefs.downscroll { ty - 60.0 } else { ty + 60.0 };
        draw_outlined_alpha(gfx, v, label, (VIEW_W - w) / 2.0, y, 32.0, 2.0, a);
    }
}

/// Leather Engine's score line under the health bar, "<  Score:N ~ Misses:N ~
/// Accuracy:N% ~ RANK  >" (VCR 16, centred, 45 px below the bar), and its
/// ratings count down the left side.
fn draw_leather_score(&self, gfx: &mut Gfx, vcr: Option<&TtfFont>, bx: f32, by: f32, bw: f32) {
    let Some(v) = vcr else { return };
    let t = &self.session.tallies;
    let acc = leather_accuracy(t);
    let text = format!("<  Score:{} ~ Misses:{} ~ Accuracy:{}% ~ {}  >", self.session.score(), t.missed, fmt_haxe_float(acc), leather_rank(acc, t));
    let hud = &self.scripts.state.hud;
    let se = &hud[crate::scripting::HUD_SCORE];
    let w = text_w(gfx, v, &text);
    let (sx, sy) = (se.pos[0].unwrap_or((VIEW_W - w) / 2.0), se.pos[1].unwrap_or(by + 45.0));
    se.rect.set([sx, sy, w.max(bw), 20.0]);
    let _ = bx;
    if se.visible && !se.removed && se.alpha > 0.0 {
        draw_score_text(gfx, v, &text, sx, sy, se.alpha);
    }
    // `ratingText`: x 4, centred vertically.
    let mut lines = vec![format!("Sick: {}", t.sick), format!("Good: {}", t.good), format!("Bad: {}", t.bad), format!("Shit: {}", t.shit), format!("Misses: {}", t.missed)];
    let rest = t.good + t.bad + t.shit;
    if t.sick > 0 && rest > 0 {
        lines.push(format!("PA: {}", fmt_haxe_float(((t.sick as f64 / rest as f64) * 100.0).round() / 100.0)));
    }
    let lh = v.line_height(16.0);
    let top = ((VIEW_H - lh * lines.len() as f32) / 2.0).floor();
    for (i, l) in lines.iter().enumerate() {
        draw_score_text(gfx, v, l, 4.0, top + i as f32 * lh, 1.0);
    }
}

/// `healthBarBG`, `healthBar` (an `FlxBar`, RIGHT_TO_LEFT, 100 divisions),
/// `scoreText` and the two health icons.
fn draw_hud(&self, gfx: &mut Gfx, skin: &NoteSkin, font: &Font, vcr: Option<&TtfFont>) {
    if self.prefs.psych_time_bar {
        self.draw_psych_time_bar(gfx, vcr);
    }
    if self.prefs.leather_time_bar {
        self.draw_leather_time_bar(gfx, skin, vcr);
    }
    let leather = self.prefs.leather_health_bar;
    let (bw, bh) = gfx.texture_size(skin.health_bar);
    let frac = (self.health_lerp / HEALTH_MAX).clamp(0.0, 1.0) as f32;
    let (bx, by, _, _, _) = if self.prefs.psych_health_bar {
        // Psych Engine's `Bar`: 601x19 at 89% of the height (11% in downscroll),
        // a 3 px black border, the opponent's colour on the left and the
        // player's on the right, from the icons' dominant colours.
        let (bw, bh): (f32, f32) = (601.0, 19.0);
        let by: f32 = (if self.prefs.downscroll { 720.0f32 * 0.11 } else { 720.0f32 * 0.89 }).floor();
        let bx = ((1280.0 - bw) / 2.0).floor();
        let (ix, iy, iw, ih) = (bx + 3.0, by + 3.0, bw - 6.0, bh - 6.0);
        gfx.rect(bx, by, bw, bh, [0.0, 0.0, 0.0, 1.0]);
        let color = |i: usize| self.icons[i].as_ref().map(|c| c.color).unwrap_or([161.0 / 255.0; 3]);
        let (p, o) = (color(0), color(1));
        let left = (iw * (1.0 - frac)).round();
        gfx.rect(ix, iy, left, ih, [o[0], o[1], o[2], 1.0]);
        gfx.rect(ix + left, iy, iw - left, ih, [p[0], p[1], p[2], 1.0]);
        self.scripts.state.hud[crate::scripting::HUD_BAR_BG].rect.set([bx, by, bw, bh]);
        self.scripts.state.hud[crate::scripting::HUD_BAR].rect.set([ix, iy, iw, ih]);
        (bx, by, ix, iy, iw)
    } else {
        let hud = &self.scripts.state.hud;
        let (bg, bar) = (&hud[crate::scripting::HUD_BAR_BG], &hud[crate::scripting::HUD_BAR]);
        // A script's `healthBarBG.loadGraphic(..)`, position and bar size win.
        let (tex, bw, bh) = match bg.graphic {
            Some(t) => {
                let (w, h) = gfx.texture_size(t);
                (t, w, h)
            }
            None => (skin.health_bar, bw, bh),
        };
        let by = bg.pos[1].unwrap_or(leather_bar_y(leather, self.prefs.forever_health_bar, self.prefs.downscroll));
        let bx = bg.pos[0].unwrap_or(((1280.0 - bw) / 2.0).floor());
        bg.rect.set([bx, by, bw, bh]);
        let ix = bar.pos[0].unwrap_or(bx + 4.0);
        let iy = bar.pos[1].unwrap_or(by + 4.0);
        let iw = bar.size[0].unwrap_or((bw - 8.0).floor());
        let ih = bar.size[1].unwrap_or((bh - 8.0).floor());
        bar.rect.set([ix, iy, iw, ih]);
        if bg.visible && !bg.removed {
            gfx.sprite(tex, bx, by, 1.0, [1.0, 1.0, 1.0, bg.alpha]);
        }
        if bar.visible && !bar.removed {
            // Leather Engine: `createFilledBar(dad.barColor, boyfriend.barColor)`.
            let (empty, fill) = if leather {
                let color = |i: usize| self.icons[i].as_ref().map(|c| c.color).unwrap_or([161.0 / 255.0; 3]);
                let (p, o) = (color(0), color(1));
                ([o[0], o[1], o[2]], [p[0], p[1], p[2]])
            } else {
                ([1.0, 0.0, 0.0], [0.4, 1.0, 0.2])
            };
            gfx.rect(ix, iy, iw, ih, [empty[0], empty[1], empty[2], bar.alpha]);
            let green = ((frac * 100.0).floor() * iw / 100.0).round();
            gfx.rect(ix + iw - green, iy, green, ih, [fill[0], fill[1], fill[2], bar.alpha]);
        }
        (bx, by, ix, iy, iw)
    };

    if leather {
        self.draw_leather_score(gfx, vcr, bx, by, bw);
        return;
    }
    if self.prefs.psych_health_bar {
        self.draw_psych_score(gfx, vcr, by);
        return;
    }
    if self.prefs.forever_health_bar {
        self.draw_forever_hud(gfx, vcr, by);
        return;
    }
    let score = if self.session.config.botplay {
        "Bot Play Enabled".to_owned()
    } else {
        format!("Score: {}", format_thousands(self.session.score()))
    };
    let hud = &self.scripts.state.hud;
    let se = &hud[crate::scripting::HUD_SCORE];
    let (sx, sy) = (se.pos[0].unwrap_or(bx + bw - 190.0), se.pos[1].unwrap_or(by + 30.0));
    se.rect.set([sx, sy, 380.0, 20.0]);
    if se.visible && !se.removed && se.alpha > 0.0 {
        match vcr {
            Some(v) => draw_score_text(gfx, v, &score, sx, sy, se.alpha),
            None => {
                font.draw(gfx, &score.to_uppercase(), sx, sy, 0.35, [1.0, 1.0, 1.0, se.alpha]);
            }
        }
    }
}

/// `iconP1` (k = 0) / `iconP2` on the health bar, or where a script put it.
fn draw_icon(&self, gfx: &mut Gfx, k: usize) {
    let Some(icon) = &self.icons[k] else { return };
    let hud = &self.scripts.state.hud;
    let [ix, iy, iw, _] = hud[crate::scripting::HUD_BAR].rect.get();
    let e = &hud[crate::scripting::HUD_ICON_P1 + k];
    let mut r = if self.prefs.psych_health_bar {
        icon.place_psych(ix, hud[crate::scripting::HUD_BAR_BG].rect.get()[1], iw, self.health_lerp)
    } else {
        icon.place(ix, iy, iw, self.health_lerp)
    };
    // A script's position sticks while `autoUpdate` is off.
    if !e.auto_update || e.pos.iter().any(Option::is_some) {
        r[0] = e.pos[0].unwrap_or(r[0]);
        r[1] = e.pos[1].unwrap_or(r[1]);
    }
    e.rect.set(r);
    if e.visible && !e.removed && e.alpha > 0.0 {
        icon.draw_at(gfx, r[0], r[1], e.alpha, e.flip);
    }
}
}

/// Port of `SustainTrail.updateClipping` + `draw`: a hold trail `len` px long
/// from `near_y` (the end at the note), extending down (`sign` 1, upscroll) or
/// up (-1, downscroll), centred on `cx`.
///
/// The graphic holds 8 columns, (body, end cap) per direction. The body tiles
/// along the trail ending flush with the cap; the cap starts `endOffset` of the
/// graphic's height before the trail's end and runs on to `bottomClip`. Pixel
/// styles use `endOffset = bottomClip = 1`, the others 0.5 and 0.9.
#[allow(clippy::too_many_arguments)]
fn draw_hold(gfx: &mut Gfx, skin: &NoteSkin, ln: &Lanes, lane: usize, cx: f32, near_y: f32, len: f32, sign: f32, alpha: f32) {
let (tw, th) = gfx.texture_size(skin.hold);
let zoom = ln.hold_scale;
let (end_offset, bottom_clip) = if skin.hold_pixel { (1.0, 1.0) } else { (0.5, 0.9) };
let [b0, b1, c0, c1] = ln.hold_u[lane];
let w = tw * (b1 - b0) * zoom;
let tile = th * zoom;
let color = [1.0, 1.0, 1.0, alpha];
let (x0, x1) = (cx - w / 2.0, cx + w / 2.0);
let (u_body, u_cap) = ((b0 * tw, (b1 - b0) * tw), (c0 * tw, (c1 - c0) * tw));
// From distance d0 to d1 along the trail, showing texture rows v0..v1 (0..1).
let mut seg = |(u, cw): (f32, f32), d0: f32, d1: f32, v0: f32, v1: f32| {
    let (y0, y1) = (near_y + sign * d0, near_y + sign * d1);
    gfx.quad(skin.hold, [u, v0 * th, cw, (v1 - v0) * th], [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], color);
};
let bottom_h = tile * end_offset;
let part = len - bottom_h;
if part > 0.0 {
    // v = -(part - d) / tile with wrapping: whole tiles counted back from the cap.
    let mut end = part;
    while end > 0.0 {
        let start = (end - tile).max(0.0);
        seg(u_body, start, end, 1.0 - (end - start) / tile, 1.0);
        end = start;
    }
}
let cap_v0 = if part > 0.0 { 0.0 } else { (bottom_h - len) / tile };
seg(u_cap, part.max(0.0), len + tile * (bottom_clip - end_offset), cap_v0, bottom_clip);
}

impl PlayScene {
/// Song events PlayState itself handles (`ScrollSpeed`, `SetHealthIcon`).
fn handle_event(&mut self, i: usize, step_ms: f64) {
    let ev = &self.session.events[i];
    match ev.event_kind.as_str() {
        "ScrollSpeed" => {
            let m = ev.value_as_struct("scroll");
            let num = |k: &str| m.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
            let text = |k: &str| m.get(k).and_then(|v| v.as_str()).map(str::to_owned);
            let mut scroll = num("scroll").unwrap_or(1.0);
            if !m.get("absolute").and_then(|v| v.as_bool()).unwrap_or(false) {
                scroll *= self.scroll_speed;
            }
            let ease = text("ease").unwrap_or_else(|| "linear".into());
            let has_dir = ["in", "out", "inout"].iter().any(|d| ease.to_lowercase().ends_with(d));
            let dir = if has_dir || ease == "linear" || ease == "INSTANT" { String::new() } else { text("easeDir").unwrap_or_else(|| "In".into()) };
            if ease != "INSTANT" && !funkin_core::camera::ease_exists(&format!("{ease}{dir}")) {
                log::warn!("ScrollSpeed: invalid ease {ease}{dir}");
                return;
            }
            let dur = if ease == "INSTANT" { 0.0 } else { step_ms * num("duration").unwrap_or(4.0) };
            let sides: &[usize] = match text("strumline").as_deref().unwrap_or("both") {
                "player" => &[0],
                "opponent" => &[1],
                _ => &[0, 1],
            };
            let pos = self.song_pos;
            // tweenScrollSpeed: the last event's tweens jump to their targets first.
            for t in &mut self.scroll {
                *t = ScrollTween::hold(t.to);
            }
            for &s in sides {
                let from = self.scroll[s].at(pos);
                self.scroll[s] = ScrollTween { from, to: scroll, start: pos, dur, ease: format!("{ease}{dir}") };
            }
        }
        "SetHealthIcon" => {
            if let Some((side, icon)) = self.icon_swaps.remove(&i) {
                self.icons[side] = Some(icon);
            }
        }
        _ => {}
    }
}
}

/// `scoreText`: an `FlxBitmapText` in `vcr-bmp` (VCR at 16 px, whole-pixel
/// advances) with `letterSpacing = -1` and a 1 px black outline. Drawn from
/// the TrueType VCR, which sits a pixel right of and below the bitmap glyphs.
/// Psych Engine's rating: `?` before any note, then the name for the hit
/// percentage (sick 1, good 0.67, bad 0.34, shit 0 of every note hit or
/// missed), the percentage floored to 2 decimals, and the combo label.
fn psych_rating(t: &funkin_core::scoring::Tallies) -> String {
    let played = t.sick + t.good + t.bad + t.shit + t.missed;
    if played == 0 {
        return "?".into();
    }
    let hit = t.sick as f64 + t.good as f64 * 0.67 + t.bad as f64 * 0.34;
    let pct = (hit / played as f64).clamp(0.0, 1.0);
    const NAMES: [(&str, f64); 9] = [("You Suck!", 0.2), ("Shit", 0.4), ("Bad", 0.5), ("Bruh", 0.6), ("Meh", 0.69), ("Nice", 0.7), ("Good", 0.8), ("Great", 0.9), ("Sick!", 1.0)];
    let name = if pct >= 1.0 { "Perfect!!" } else { NAMES.iter().find(|(_, max)| pct < *max).map_or("Perfect!!", |(n, _)| n) };
    let fc = if t.missed == 0 {
        if t.bad > 0 || t.shit > 0 {
            "FC"
        } else if t.good > 0 {
            "GFC"
        } else if t.sick > 0 {
            "SFC"
        } else {
            ""
        }
    } else if t.missed < 10 {
        "SDCB"
    } else {
        "Clear"
    };
    format!("{name} ({}%) - {fc}", fmt_haxe_float((pct * 10000.0).floor() / 100.0))
}

/// The health bar's y: 90% down (10% in downscroll; Leather Engine's is 60
/// px). Forever Engine's: 87.5% down, or 64 px in downscroll.
fn leather_bar_y(leather: bool, forever: bool, downscroll: bool) -> f32 {
    match (downscroll, leather, forever) {
        (true, true, _) => 60.0,
        (true, false, true) => 64.0,
        (false, false, true) => 720.0 * 0.875,
        (true, false, false) => 720.0 * 0.1,
        _ => 720.0 * 0.9,
    }
}

/// How wide `draw_score_text` draws `text`.
fn text_w(gfx: &mut Gfx, v: &TtfFont, text: &str) -> f32 {
    let mut buf = [0u8; 4];
    text.chars().map(|ch| v.width(gfx, ch.encode_utf8(&mut buf), 16.0).ceil() - 1.0).sum()
}

/// Leather Engine's accuracy: each hit counts 1 (sick), 0.8 (good), 0.3
/// (bad) or 0 (shit) out of every note hit or missed, to 2 decimals; 100
/// before the first.
fn leather_accuracy(t: &funkin_core::scoring::Tallies) -> f64 {
    let total = t.sick + t.good + t.bad + t.shit + t.missed;
    if total == 0 {
        return 100.0;
    }
    let hit = t.sick as f64 + t.good as f64 * 0.8 + t.bad as f64 * 0.3;
    (100.0 * hit / total as f64 * 100.0).round() / 100.0
}

/// `Ratings.getRank` with Leather Engine's default ("complex") rating type: a
/// combo label, then a letter grade.
fn leather_rank(acc: f64, t: &funkin_core::scoring::Tallies) -> String {
    let grade = [(100.0, "SSSS"), (98.0, "SSS"), (95.0, "SS"), (92.0, "S"), (89.0, "AA"), (85.0, "A"), (80.0, "B+"), (70.0, "B"), (65.0, "C"), (50.0, "D"), (10.0, "E"), (5.0, "F")]
        .iter()
        .find(|(min, _)| if *min == 100.0 { acc >= 100.0 } else { acc >= *min })
        .map_or("G", |(_, g)| g);
    let combo = match t.missed {
        0 if t.good == 0 && t.bad == 0 && t.shit == 0 => "PFC",
        0 if t.bad == 0 && t.shit == 0 && t.good < 10 => "SDG",
        0 if t.bad == 0 && t.shit == 0 => "GFC",
        0 if t.bad + t.shit < 10 => "SDB",
        0 => "FC",
        1..=9 => "SDCB",
        _ => "CLEAR",
    };
    format!("{combo} ~ {grade}")
}

/// A float as Haxe prints it: no trailing ".0" (100, 95.5, 87.25).
fn fmt_haxe_float(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn draw_score_text(gfx: &mut Gfx, v: &TtfFont, text: &str, x: f32, y: f32, alpha: f32) {
if alpha <= 0.0 {
    return;
}
let (x, y) = (x - 1.0, y - 1.0);
let mut xs = Vec::new();
let mut cx = x;
let mut buf = [0u8; 4];
for ch in text.chars() {
    let s: &str = ch.encode_utf8(&mut buf);
    xs.push((cx, ch));
    cx += v.width(gfx, s, 16.0).ceil() - 1.0;
}
// The outline first (all of it), then the white text over it.
for (dx, dy) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)] {
    for &(gx, ch) in &xs {
        v.draw(gfx, ch.encode_utf8(&mut buf), gx + dx, y + dy, 16.0, [0.0, 0.0, 0.0, alpha]);
    }
}
for &(gx, ch) in &xs {
    v.draw(gfx, ch.encode_utf8(&mut buf), gx, y, 16.0, [1.0, 1.0, 1.0, alpha]);
}
}

/// The base game's song events, and whether each sets `processOldEvents`.
const BUILTIN_EVENTS: [(&str, bool); 8] = [
("FocusCamera", true),
("ZoomCamera", true),
("SetCameraBop", true),
("ScrollSpeed", true),
("SetHealthIcon", true),
("PlayAnimation", false),
("SetTargetBopSpeed", false),
("ChangeCharacter", true),
];

/// `FlxStringUtil.formatMoney(n, false, true)`: 1234567 -> "1,234,567".
pub(crate) fn format_thousands(n: i64) -> String {
let digits = n.unsigned_abs().to_string();
let mut out = String::new();
for (i, c) in digits.chars().enumerate() {
    if i > 0 && (digits.len() - i) % 3 == 0 {
        out.push(',');
    }
    out.push(c);
}
if n < 0 {
    format!("-{out}")
} else {
    out
}
}

#[cfg(test)]
mod hud_tests {
use super::format_thousands;

#[test]
fn score_commas() {
    assert_eq!(format_thousands(0), "0");
    assert_eq!(format_thousands(999), "999");
    assert_eq!(format_thousands(1000), "1,000");
    assert_eq!(format_thousands(1234567), "1,234,567");
    assert_eq!(format_thousands(-12345), "-12,345");
}
}

/// `FlxEase.cubeInOut`.
fn cube_in_out(t: f32) -> f32 {
let t = t * 2.0;
if t < 1.0 {
    t * t * t / 2.0
} else {
    let t = t - 2.0;
    (t * t * t + 2.0) / 2.0
}
}

/// Compile `filters` and hand their (program, params) chain to `f`.
fn with_filters(gfx: &mut Gfx, filters: &[std::rc::Rc<std::cell::RefCell<crate::shaders::ShaderInst>>], f: impl FnOnce(&mut Gfx, &[(crate::gfx::shader::ShaderId, &crate::gfx::shader::ShaderParams)])) {
if filters.is_empty() {
    return;
}
// One at a time: a list may hold the same shader twice.
let ids: Vec<_> = filters.iter().map(|f| f.borrow_mut().program(gfx)).collect();
let held: Vec<_> = filters.iter().map(|f| f.borrow()).collect();
let chain: Vec<_> = held.iter().zip(ids).filter_map(|(f, id)| Some((id?, &f.params))).collect();
f(gfx, &chain);
}

/// Before the HUD's first draw, give `healthBarBG.y` etc. their spots so
/// scripts that lay out around them in `onCountdownStart` read real values.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn seed_hud(hud: &[crate::scripting::HudElem], gfx: &Gfx, bar_tex: TexId, psych: bool, leather: bool, forever: bool, downscroll: bool, icons: &[Option<HealthIcon>; 2], health: f64) {
    use crate::scripting::{HUD_BAR, HUD_BAR_BG, HUD_ICON_P1, HUD_SCORE};
    // Unplaced until it has a spot (`loadGraphic` may have set its size).
    if hud[HUD_BAR_BG].rect.get()[1] != 0.0 {
        return;
    }
    let (bg, bar) = if psych {
        let (bw, bh) = (601.0f32, 19.0f32);
        let by = (if downscroll { 720.0f32 * 0.11 } else { 720.0 * 0.89 }).floor();
        let bx = ((1280.0 - bw) / 2.0).floor();
        ([bx, by, bw, bh], [bx + 3.0, by + 3.0, bw - 6.0, bh - 6.0])
    } else {
        let (bw, bh) = gfx.texture_size(hud[HUD_BAR_BG].graphic.unwrap_or(bar_tex));
        let by = leather_bar_y(leather, forever, downscroll);
        let bx = ((1280.0 - bw) / 2.0).floor();
        ([bx, by, bw, bh], [bx + 4.0, by + 4.0, (bw - 8.0).floor(), (bh - 8.0).floor()])
    };
    hud[HUD_BAR_BG].rect.set(bg);
    hud[HUD_BAR].rect.set(bar);
    if leather {
        hud[HUD_SCORE].rect.set([bg[0], bg[1] + 45.0, bg[2], 20.0]);
    } else if forever {
        hud[HUD_SCORE].rect.set([0.0, (bg[1] + 40.0).floor(), VIEW_W, 20.0]);
    } else {
        hud[HUD_SCORE].rect.set([bg[0] + bg[2] - 190.0, bg[1] + 30.0, 380.0, 20.0]);
    }
    for (k, icon) in icons.iter().enumerate() {
        if let Some(icon) = icon {
            hud[HUD_ICON_P1 + k].rect.set(icon.place(bar[0], bar[1], bar[2], health));
        }
    }
}

/// A note's chart data as scripts read it (`noteData.time` / `length` / `data`).
fn fill_note_data(d: &funkin_script::Value, n: &funkin_core::play::PlayNote) {
    d.set_field("length", funkin_script::Value::Float(n.data.length));
    d.set_field("time", funkin_script::Value::Float(n.strum_time()));
    // The chart's own column: multikey scripts tell the sides apart by `data / KEY_COUNT`.
    d.set_field("data", funkin_script::Value::Int(n.data.data as i64));
}
