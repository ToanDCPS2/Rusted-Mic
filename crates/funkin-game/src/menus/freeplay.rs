//! Port of the core of `FreeplayState` (with Boyfriend as the DJ): the backing
//! card, the DJ's intro/idle/confirm, the song capsules with their jump-in and
//! smooth scrolling, difficulty selection, song previews, and the score/clear
//! displays (from the saved song scores), the letter sort and favourites, rank
//! badges, difficulty dots, the DJ's idle easter eggs and the rank animation
//! after a better result.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use funkin_core::scoring::ScoringRank;
use funkin_core::song::SongRegistry;
use funkin_core::state::PlayRequest;
use funkin_script::Value;
use winit::keyboard::KeyCode;

use crate::assets::Assets;
use crate::audio::{Audio, Pcm, Track};
use crate::gfx::animate::{AnimRange, AnimateAtlas};
use crate::gfx::atlas::{Anim, Atlas};
use crate::gfx::{fill, Affine, Color, Gfx, MaskOp, TexId, VIEW_H, VIEW_W, WHITE};

use super::album_roll::AlbumRoll;
use super::backing_card::BackingCard;
use super::players::{parse_hex, DjFistPump, FreeplayStyle, PlayerData, Players};
use super::{random, smooth_lerp, Fonts, MenuAction, Music, Tween};

/// `SongRegistry.listAllDifficulties` for Boyfriend.
/// `Constants.DEFAULT_DIFFICULTY_LIST_FULL`: the order difficulties sort in.
const DIFFICULTIES: [&str; 5] = ["easy", "normal", "hard", "erect", "nightmare"];

/// `SortUtil.defaultsThenAlphabetically(DEFAULT_DIFFICULTY_LIST_FULL)`.
fn diff_order(d: &str) -> (usize, String) {
    (DIFFICULTIES.iter().position(|o| *o == d).unwrap_or(DIFFICULTIES.len()), d.to_owned())
}
/// `LevelRegistry.listBaseGameEntryIds`: freeplay lists songs week by week.
pub(crate) const BASE_LEVELS: [&str; 10] = ["tutorial", "week1", "week2", "week3", "week4", "week5", "week6", "week7", "weekend1", "sserafim"];
const REAL_SCALED: f32 = 0.8;
const X_FRAMES: [f32; 7] = [1.7, 1.8, 0.85, 0.85, 0.97, 0.97, 1.0];
const CAPSULE_W: f32 = 612.0;
const CAPSULE_H: f32 = 132.0;
const FADE_IN_DELAY: f32 = 0.25;
const PREVIEW_VOLUME: f32 = 0.7;
/// `generateSongList(.., force = true)`: capsules are opaque and show their
/// details as soon as they jump in (the 50%-alpha, delayed variant is unused).
const SHOW_AFTER: f32 = 0.0;
const GLOW: Color = [0.0, 0.8, 1.0, 1.0];
/// `FreeplayLetter.regexLetters`: the letter sort's filters, `ALL` first selected.
const LETTERS: [&str; 12] = ["#", "fav", "ALL", "A-B", "C-D", "E-H", "I-L", "M-N", "O-R", "S", "T", "U-Z"];
const LETTER_ALL: usize = 2;
/// `LetterSort` at `(400, 75)`.
const SORT_X: f32 = 400.0;
const SORT_Y: f32 = 75.0;
/// `DifficultyDot` colours: deselected, selected, and the pulse's two.
const DOT_NORMAL: [u32; 4] = [0x484848, 0xFAFAFA, 0x919191, 0xC9C9C9];
const DOT_NIGHT: [u32; 4] = [0x34296A, 0xC28AFF, 0x8A58D0, 0xFFB1DC];
/// `BaseFreeplayDJ.IDLE_EGG_PERIOD` / `IDLE_CARTOON_PERIOD`.
const IDLE_EGG_PERIOD: f32 = 60.0;
const IDLE_CARTOON_PERIOD: f32 = 120.0;
/// `Constants.DEFAULT_OST_NAME`.
const DEFAULT_OST_NAME: &str = "OFFICIAL OST";

/// Coming back from a better result (`FromResultsParams`).
#[derive(Clone, Debug)]
pub struct FromResults {
    pub old_rank: Option<ScoringRank>,
    pub new_rank: ScoringRank,
    pub song_id: String,
    pub difficulty: String,
}

/// `getRankingFreeplayColor`.
fn rank_color(r: ScoringRank) -> Color {
    hex(match r {
        ScoringRank::Shit => 0x6044FF,
        ScoringRank::Good => 0xEF8764,
        ScoringRank::Great => 0xEAF6FF,
        ScoringRank::Excellent => 0xFDCB42,
        ScoringRank::Perfect => 0xFF58B4,
        ScoringRank::PerfectGold => 0xFFB619,
    })
}

/// `getFreeplayRankIconAsset`: the badge's animation prefix.
fn rank_badge_prefix(r: ScoringRank) -> &'static str {
    match r {
        ScoringRank::PerfectGold => "PERFECT rank GOLD",
        ScoringRank::Perfect => "PERFECT rank0",
        ScoringRank::Excellent => "EXCELLENT rank0",
        ScoringRank::Great => "GREAT rank0",
        ScoringRank::Good => "GOOD rank0",
        ScoringRank::Shit => "LOSS rank0",
    }
}

/// A repeatable pseudo-random number in [-1, 1] (`IntervalShake`'s jitter).
fn jitter(seed: u64) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x % 20001) as f32 / 10000.0 - 1.0
}

/// `IntervalShake.shake`: a new offset every `interval` seconds, of up to
/// `intensity * width`, easing (quadOut) from `start` to `end` intensity.
fn interval_shake(e: f32, dur: f32, interval: f32, start: f32, end: f32, width: f32, seed: u64) -> (f32, f32) {
    if !(0.0..dur).contains(&e) {
        return (0.0, 0.0);
    }
    let step = (e / interval) as u64;
    let k = ease_k("quadOut", (step as f32 * interval) / dur);
    let i = start + (end - start) * k;
    (jitter(seed * 7919 + step * 2) * i * width, jitter(seed * 7919 + step * 2 + 1) * i * width)
}

/// One song in the list.
pub struct FreeplaySong {
    pub id: String,
    pub name: String,
    /// difficulty → variation
    pub charts: Vec<(String, String)>,
    pub bpm: f64,
    ratings: HashMap<String, i32>,
    /// variation → (instrumental path, preview start, preview end) as fractions
    previews: HashMap<String, (std::path::PathBuf, f64, f64)>,
    /// variation → opponent character id (the plaque's pixel icon)
    opponents: HashMap<String, String>,
    /// variation → album id
    albums: HashMap<String, String>,
    /// variation → (instrumental, alternate instrumentals)
    insts: HashMap<String, (String, Vec<String>)>,
    /// The first level the song is in.
    level: Option<String>,
}

impl FreeplaySong {
    fn variation(&self, diff: &str) -> Option<&str> {
        self.charts.iter().find(|(d, _)| d == diff).map(|(_, v)| v.as_str())
    }

    /// `FreeplaySongData.songCharacter`: the opponent on this difficulty.
    fn opponent(&self, diff: &str) -> Option<&str> {
        let v = self.variation(diff).unwrap_or("default");
        self.opponents.get(v).or_else(|| self.opponents.get("default")).map(String::as_str)
    }

    /// `Song.getAlbumId`: the album on this difficulty, `""` if none.
    fn album(&self, diff: &str) -> &str {
        self.variation(diff).and_then(|v| self.albums.get(v)).map(String::as_str).unwrap_or("")
    }
}

/// Every song `character` can play, in level order (`FreeplayState.generateSongList`
/// with `Song.getVariationsByCharacter`).
pub fn list_songs(registry: &SongRegistry, players: &Players, character: &str) -> Vec<FreeplaySong> {
    let mut levels = registry.load_levels();
    levels.sort_by_key(|l| (BASE_LEVELS.iter().position(|b| *b == l.id).unwrap_or(BASE_LEVELS.len()), l.id.clone()));
    let mut order: Vec<String> = Vec::new();
    for l in &levels {
        for s in &l.songs {
            if !order.contains(s) {
                order.push(s.clone());
            }
        }
    }
    let mut out = Vec::new();
    for id in order {
        let Ok(song) = registry.load_song(&id) else { continue };
        let shown = |v: &funkin_core::song::SongVariation| players.shows(character, &v.metadata.play_data.characters.player);
        let Some(default) = song.variations.get("default").filter(|v| shown(v)).or_else(|| song.variations.values().find(|v| shown(v))) else {
            continue;
        };
        let mut charts: Vec<(String, String)> = Vec::new();
        let mut ratings = HashMap::new();
        let mut previews = HashMap::new();
        let mut opponents = HashMap::new();
        let mut albums = HashMap::new();
        let mut insts = HashMap::new();
        let mut var_ids: Vec<&String> = song.variations.keys().collect();
        // Defaults first, then alphabetically (`SortUtil.defaultsThenAlphabetically`).
        var_ids.sort_by_key(|k| (k.as_str() != "default", (*k).clone()));
        for var_id in var_ids {
            let v = &song.variations[var_id];
            if !shown(v) {
                continue;
            }
            let pd = &v.metadata.play_data;
            for d in &pd.difficulties {
                if v.chart.notes(d).is_some() && !charts.iter().any(|(cd, _)| cd == d) {
                    charts.push((d.clone(), var_id.clone()));
                    ratings.insert(d.clone(), pd.ratings.get(d).copied().unwrap_or(0));
                }
            }
            let (mut a, b) = (pd.preview_start, pd.preview_end);
            let b = if b <= 0.0 { 0.2 } else { b };
            if a >= b || a > 1.0 {
                a = 0.0;
            }
            opponents.insert(var_id.clone(), pd.characters.opponent.clone());
            insts.insert(var_id.clone(), (pd.characters.instrumental.clone(), pd.characters.alt_instrumentals.clone()));
            if let Some(a) = &pd.album {
                albums.insert(var_id.clone(), a.clone());
            }
            previews.insert(var_id.clone(), (registry.inst_path(&id, &pd.characters.instrumental), a, b));
        }
        charts.sort_by_key(|(d, _)| diff_order(d));
        if charts.is_empty() {
            continue;
        }
        out.push(FreeplaySong {
            name: default.metadata.song_name.clone(),
            bpm: default.metadata.time_changes.first().map(|t| t.bpm).unwrap_or(100.0),
            level: levels.iter().find(|l| l.songs.contains(&id)).map(|l| l.id.clone()),
            id,
            charts,
            ratings,
            previews,
            opponents,
            albums,
            insts,
        });
    }
    out
}

/// A difficulty graphic: the PNG, plus its Sparrow animation if it has one.
type DiffSprite = (TexId, Option<(Atlas, Anim)>);

#[derive(Clone, Copy)]
struct Capsule {
    /// Index into `songs`; `None` is the "Random" capsule.
    song: Option<usize>,
    x: f32,
    y: f32,
    tx: f32,
    ty: f32,
    /// When the jump-in starts (scene time).
    jump_at: f32,
    /// `favIcon`: when its `fav` animation last started and whether it ran
    /// backwards (unfavouriting); `None` hides it.
    heart: Option<(f32, bool)>,
    /// The saved rank's badge, and when its animation started.
    rank: Option<ScoringRank>,
    rank_at: f32,
    /// `newText`'s starting frame (`45 - (i * 4) % 45`), and whether it shows.
    new_frame: usize,
    is_new: bool,
    /// `sparkle` (perfect gold ranks): when it last played, where, and when it plays next.
    sparkle: Option<(f32, f32, f32, f32)>,
}

#[derive(PartialEq, Clone, Copy)]
enum Dj {
    Intro,
    Idle,
    /// `IdleEasterEgg` (AFK) after a minute idle, `Cartoon` after two.
    IdleEasterEgg,
    Cartoon,
    Confirm,
    /// The fist pump after a better rank (`loss` for a loss).
    FistPumpIntro(bool),
    FistPump(bool),
    /// A character was unlocked that character select hasn't shown yet.
    NewUnlock,
    CharSelect,
}

/// `CapsuleOptionsMenu`: the instrumental picker for songs with alternates.
struct InstPicker {
    song: usize,
    /// Top-left (`targetPos + (175, 115)`).
    x: f32,
    y: f32,
    ids: Vec<String>,
    index: usize,
    opened_at: f32,
    closing_at: Option<f32>,
    /// When each arrow was last pressed.
    press: [f32; 2],
}

/// The rank animation after a better result (`rankAnimStart` and on).
struct RankAnim {
    /// When `rankAnimStart` ran (after the DJ's intro).
    at: f32,
    from: FromResults,
    capsule: usize,
}


/// `PixelatedIcon`: a character's freeplay pixel icon (idle / confirm / confirm-hold at 10 fps).
pub struct PixelIcon {
    atlas: Atlas,
    idle: Anim,
    confirm: Anim,
    hold: Anim,
    /// `origin.x` (y is the frame's centre); the icon is drawn at 2x about it.
    origin_x: f32,
}

impl PixelIcon {
    /// `setCharacter`: the longest `-`-separated prefix of `char` with a `<prefix>pixel` image.
    pub fn load(gfx: &mut Gfx, assets: &Assets, char: &str) -> Option<Self> {
        let parts: Vec<&str> = char.split('-').collect();
        let name = (1..=parts.len())
            .map(|n| parts[..n].join("-"))
            .rfind(|n| funkin_core::vfs::is_file(&assets.image_path(&format!("default:freeplay/icons/{n}pixel"))))?;
        let base = assets.image_path(&format!("default:freeplay/icons/{name}pixel")).with_extension("");
        let atlas = if funkin_core::vfs::is_file(&crate::gfx::atlas::with_ext(&base, "xml")) {
            Atlas::load_filtered(gfx, &base, false).ok()?
        } else {
            // A plain image: one frame covering the whole texture.
            let tex = gfx.load_texture_filtered(&crate::gfx::atlas::with_ext(&base, "png"), false).ok()?;
            let (w, h) = gfx.texture_size(tex);
            Atlas::single(tex, w, h)
        };
        let all = Anim { frames: vec![0] };
        let pick = |p: &str| Some(atlas.prefix(p)).filter(|a| !a.frames.is_empty());
        let idle = pick("idle0").unwrap_or(all.clone());
        let confirm = pick("confirm0").unwrap_or(idle.clone());
        let hold = pick("confirm-hold0").unwrap_or(confirm.clone());
        let origin_x = match char {
            "parents-christmas" => 140.0,
            "sserafim-kazuha" => 195.0,
            _ => 100.0,
        };
        Some(Self { atlas, idle, confirm, hold, origin_x })
    }

    fn frame(&self, t: f32, confirm: Option<f32>) -> Option<usize> {
        match confirm {
            Some(c) if c * 10.0 < self.confirm.frames.len() as f32 => self.confirm.frame_at(c, 10.0, false),
            Some(c) => self.hold.frame_at(c - self.confirm.duration(10.0), 10.0, true),
            None => self.idle.frame_at(t, 10.0, true),
        }
    }

    /// Draw with the frame's centre at `(cx, cy)`, scaled by `scale` (character select).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_centered(&self, gfx: &mut Gfx, cx: f32, cy: f32, scale: f32, t: f32, confirm: Option<f32>, color: Color) {
        let Some(f) = self.frame(t, confirm) else { return };
        let fr = &self.atlas.frames[f];
        let m = Affine::translate(cx, cy).then(&Affine::scale(scale, scale)).then(&Affine::translate(-fr.frame_w / 2.0, -fr.frame_h / 2.0));
        self.atlas.draw_xf(gfx, f, &m, false, color);
    }

    /// Draw at `(x, y)` (the sprite position); `confirm` = seconds since confirming.
    fn draw(&self, gfx: &mut Gfx, x: f32, y: f32, t: f32, confirm: Option<f32>) {
        let Some(f) = self.frame(t, confirm) else { return };
        let oy = self.atlas.frames[f].frame_h / 2.0;
        let m = Affine::translate(x + self.origin_x, y + oy)
            .then(&Affine::scale(2.0, 2.0))
            .then(&Affine::translate(-self.origin_x, -oy));
        self.atlas.draw_xf(gfx, f, &m, false, WHITE);
    }
}

/// Sparrow frames for a set of digits ("ZERO".."NINE").
struct Digits {
    atlas: Atlas,
    anims: Vec<Anim>,
}

impl Digits {
    fn load(gfx: &mut Gfx, assets: &Assets, spec: &str, suffix: &str) -> Result<Self, String> {
        let atlas = assets.atlas(gfx, spec)?;
        let names = ["ZERO", "ONE", "TWO", "THREE", "FOUR", "FIVE", "SIX", "SEVEN", "EIGHT", "NINE"];
        let anims = names.iter().map(|n| atlas.prefix(&format!("{n}{suffix}"))).collect();
        Ok(Self { atlas, anims })
    }

    /// Draw digit `d` scaled about its frame's top-left (after `updateHitbox`).
    fn draw(&self, gfx: &mut Gfx, d: usize, t: f32, x: f32, y: f32, scale: f32) {
        if let Some(f) = self.anims[d % 10].frame_at(t, 24.0, false) {
            self.atlas.draw(gfx, f, x, y, scale, WHITE);
        }
    }
}

pub struct Freeplay {
    /// `Preferences.flashingLights`: difficulty graphics animate only when on.
    pub flashing_lights: bool,
    /// The playable character (`currentCharacterId`).
    pub character: String,
    songs: Arc<Vec<FreeplaySong>>,
    /// Indices into `DIFFICULTIES` that this character has charts for.
    diffs: Vec<usize>,
    /// Every difficulty on offer, in order (`listAllDifficulties`).
    diff_ids: Vec<String>,
    capsules: Vec<Capsule>,
    selected: usize,
    /// When the selection last changed (`CapsuleText.initMove` restarts).
    selected_at: f32,
    diff: usize,
    time: f32,
    /// Saved bests, `song:difficulty:variation` → (score, completion).
    pub scores: HashMap<String, (i64, f64)>,
    /// `lerpScore` / `lerpCompletion`.
    lerp_score: f64,
    lerp_completion: f64,
    intro_done_at: Option<f32>,
    exit_at: Option<f32>,
    confirm_at: Option<f32>,
    pending_play: Option<PlayRequest>,

    pink_back: TexId,
    backing_image: TexId,
    dj: AnimateAtlas,
    dj_anims: HashMap<&'static str, AnimRange>,
    /// Animation key → prefix (the player data's, else the default label).
    dj_prefixes: Vec<(String, String)>,
    /// `freeplayDJ.scriptClass`, and the scripts running for this screen (its
    /// modules and that class).
    dj_script_class: String,
    scripts: Option<crate::scripting::Scripts>,
    dj_script: Option<Value>,
    /// The last DJ frame scripts heard about (`onFrameChange`), and whether
    /// the animation's finish went out.
    dj_seen_frame: i64,
    dj_finish_sent: bool,
    /// DJ methods to call on the script (`onConfirm`, `fistPump`, ...).
    dj_calls: Vec<&'static str>,
    /// `dj.getMusicPreviewMult()`.
    dj_preview_mult: f32,
    /// The step the conductor was last on (`onStepHit` / `onBeatHit`).
    script_step: i64,
    dj_state: Dj,
    dj_since: f32,
    capsule: Atlas,
    capsule_sel: Anim,
    capsule_unsel: Anim,
    bpm_text: TexId,
    diff_text: TexId,
    small_nums: Digits,
    big_nums: Digits,
    diff_sprites: Vec<Option<DiffSprite>>,
    diff_slide: Tween,
    selector: Atlas,
    selector_anim: Anim,
    selector_press: [f32; 2],
    highscore: Atlas,
    score_digits: Digits,
    clear_box: TexId,
    icons: HashMap<String, Option<PixelIcon>>,
    album: AlbumRoll,
    /// The character's backing card script.
    card: Option<BackingCard>,
    glow: Color,
    gradient: Option<TexId>,
    /// More than one character unlocked: Tab opens character select.
    can_char_select: bool,
    char_select_delay: f32,
    /// When Tab was pressed / when the slide to character select began.
    char_select_at: Option<f32>,
    to_char_select_at: Option<f32>,
    /// Coming back from character select: things slide back in.
    from_char_select: bool,

    sfx_scroll: Option<Arc<Pcm>>,
    sfx_confirm: Option<Arc<Pcm>>,
    sfx_cancel: Option<Arc<Pcm>>,
    sfx_fav: Option<Arc<Pcm>>,
    sfx_unfav: Option<Arc<Pcm>>,

    /// `LetterSort`: the sorted letters' atlas, the selected filter, each of
    /// the five letters' filter, and when / which way it last changed.
    letters: Option<AnimateAtlas>,
    letter_sel: usize,
    letter_cur: [usize; 5],
    letter_change: Option<(f32, f32)>,
    mini_arrow: Option<TexId>,
    separator: Option<TexId>,
    /// `Save.favoriteSongs` (`song:variation`); the app saves it when `favorites_changed`.
    pub favorites: HashSet<String>,
    pub favorites_changed: bool,
    fav_heart: Option<(Atlas, Anim)>,
    /// The favourite bump: (when, +1 favourite / -1 unfavourite).
    fav_bump: Option<(f32, f32)>,
    /// Saved best ranks, `song:difficulty:variation`.
    pub ranks: HashMap<String, ScoringRank>,
    /// `isSongNew` answers from song scripts, `song:variation:difficulty`.
    pub new_songs: HashSet<String>,
    badges: Option<Atlas>,
    sparkle: Option<(Atlas, Anim)>,
    new_text: Option<(Atlas, Anim)>,
    /// `DifficultyDot`s: the dot pulse, the previous selection (and when it
    /// changed), and when they faded in / out.
    dot_pulse: Option<(Atlas, Anim)>,
    dot_prev: usize,
    dot_changed_at: f32,
    dots_in_at: Option<f32>,
    /// `ostName` and when its stroke was last flashed.
    ost_name: String,
    ost_stroke_at: f32,
    /// `fnfHighscoreSpr`: when it next plays, and when it last did.
    highscore_anim: Anim,
    highscore_next: f32,
    highscore_at: Option<f32>,
    /// When the difficulty last changed (the sprite's 1-frame flicker).
    diff_changed_at: f32,
    /// Held Up / Down: direction, `spamTimer`, `spamming`.
    held: Option<(i32, f32, bool)>,
    /// The key bound to FREEPLAY_CHAR_SELECT, for the hint text.
    pub char_select_key: String,
    /// `PlayerRegistry.hasNewCharacter`.
    pub has_new_character: bool,
    /// The DJ: the frame its animation started at, idle time, easter egg seen.
    dj_start: u32,
    time_idling: f32,
    seen_egg: bool,
    fist_pump: DjFistPump,
    rank_anim: Option<RankAnim>,
    /// Set by the app before the intro ends: play the rank animation.
    pending_rank: Option<FromResults>,
    sparks: Option<(Atlas, Anim)>,
    sparks_add: Option<(Atlas, Anim)>,
    rank_vignette: Option<TexId>,
    inst_box: Option<(Atlas, Anim, Anim)>,
    inst_picker: Option<InstPicker>,

    /// Preview scheduled for (capsule index, at time).
    preview_due: Option<(usize, f32)>,
    preview_rx: Option<(String, Receiver<Result<Pcm, String>>)>,
    preview_cache: HashMap<String, Arc<Track>>,
}

fn load_tex(gfx: &mut Gfx, assets: &Assets, spec: &str) -> Result<TexId, String> {
    gfx.load_texture(&assets.image_path(spec))
}

impl Freeplay {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        gfx: &mut Gfx,
        assets: &Assets,
        audio: &Audio,
        songs: Arc<Vec<FreeplaySong>>,
        remembered: Option<(&str, &str)>,
        player: &PlayerData,
        style: &FreeplayStyle,
        can_char_select: bool,
        from_char_select: bool,
    ) -> Result<Self, String> {
        let dj_data = player.freeplay_dj.clone().unwrap_or_default();
        let dj_path = if dj_data.asset_path.is_empty() { "freeplay/freeplay-boyfriend".to_owned() } else { dj_data.asset_path.clone() };
        let dj = AnimateAtlas::load(gfx, &assets.level_image(&format!("default:{dj_path}"), None, ""), true)?;
        let mut dj_anims = HashMap::new();
        let mut dj_prefixes = Vec::new();
        for (k, fallback) in [
            ("intro", "Intro"),
            ("idle", "Idle"),
            ("confirm", "Confirm"),
            ("charSelect", "To Character Select"),
            ("idleEasterEgg", "AFK"),
            ("cartoon", "Watching TV"),
            ("fistPump", "Fist Pump"),
            ("loss", "Fist Pump Loss"),
            ("newUnlock", "New Unlock"),
        ] {
            let label = dj_data.animations.iter().find(|a| a.name == k).map(|a| a.prefix.as_str()).unwrap_or(fallback);
            if let Some(r) = dj.anim(label) {
                dj_anims.insert(k, r);
                dj_prefixes.push((k.to_owned(), label.to_owned()));
            }
        }
        let capsule = assets.atlas(gfx, &format!("default:{}", style.capsule_asset))?;
        let capsule_sel = capsule.prefix("mp3 capsule w backing0");
        let capsule_unsel = capsule.prefix("mp3 capsule w backing NOT SELECTED");
        // `listAllDifficulties`: every difficulty this character's songs have.
        let mut diff_ids: Vec<String> = Vec::new();
        for s in songs.iter() {
            for (d, _) in &s.charts {
                if !diff_ids.contains(d) {
                    diff_ids.push(d.clone());
                }
            }
        }
        diff_ids.sort_by_key(|d| diff_order(d));
        if diff_ids.is_empty() {
            diff_ids = ["easy", "normal", "hard"].map(String::from).to_vec();
        }
        let mut diff_sprites = Vec::new();
        for d in &diff_ids {
            // DifficultySprite: drop "-suffix"es until there's an image.
            let mut asset = d.clone();
            while !funkin_core::vfs::exists(&assets.image_path(&format!("default:freeplay/freeplay{asset}"))) {
                match asset.rfind('-') {
                    Some(i) => asset.truncate(i),
                    None => break,
                }
            }
            let spec = format!("default:freeplay/freeplay{asset}");
            let sprite = match load_tex(gfx, assets, &spec) {
                Ok(t) => {
                    let sparrow = assets.atlas(gfx, &spec).ok().map(|a| {
                        let an = a.prefix("idle0");
                        (a, an)
                    });
                    Some((t, sparrow))
                }
                Err(_) => None,
            };
            diff_sprites.push(sprite);
        }
        let selector = assets.atlas(gfx, &format!("default:{}", style.selector_asset))?;
        let selector_anim = selector.prefix("arrow pointer loop");

        let album_ids: Vec<String> = songs.iter().flat_map(|s| s.albums.values().cloned()).collect();
        let album = AlbumRoll::new(gfx, assets, &album_ids)?;
        let card = BackingCard::load(gfx, assets, audio, &player.id, from_char_select);
        let diffs: Vec<usize> = (0..diff_ids.len()).collect();
        let mut fp = Self {
            flashing_lights: true,
            character: player.id.clone(),
            diffs,
            diff_ids,
            songs,
            capsules: Vec::new(),
            selected: 0,
            selected_at: 0.0,
            diff: 0,
            time: 0.0,
            scores: HashMap::new(),
            lerp_score: 0.0,
            lerp_completion: 0.0,
            intro_done_at: None,
            exit_at: None,
            confirm_at: None,
            pending_play: None,
            pink_back: load_tex(gfx, assets, "default:freeplay/pinkBack")?,
            backing_image: load_tex(gfx, assets, &format!("default:{}", style.bg_asset)).or_else(|_| load_tex(gfx, assets, "default:freeplay/freeplayBGweek1-bf"))?,
            dj,
            dj_anims,
            dj_prefixes,
            dj_script_class: dj_data.script_class.trim().to_owned(),
            scripts: None,
            dj_script: None,
            dj_seen_frame: -1,
            dj_finish_sent: false,
            dj_calls: Vec::new(),
            dj_preview_mult: 1.0,
            script_step: -1,
            dj_state: Dj::Intro,
            dj_since: 0.0,
            capsule,
            capsule_sel,
            capsule_unsel,
            bpm_text: load_tex(gfx, assets, "default:freeplay/freeplayCapsule/bpmtext")?,
            diff_text: load_tex(gfx, assets, "default:freeplay/freeplayCapsule/difficultytext")?,
            small_nums: Digits::load(gfx, assets, "default:freeplay/freeplayCapsule/smallnumbers", "")?,
            big_nums: Digits::load(gfx, assets, "default:freeplay/freeplayCapsule/bignumbers", "")?,
            diff_sprites,
            diff_slide: Tween::new(-300.0, -300.0, 0.0, 0.0, "linear"),
            selector,
            selector_anim,
            selector_press: [-1.0; 2],
            highscore: assets.atlas(gfx, "default:freeplay/highscore")?,
            score_digits: Digits::load(gfx, assets, &format!("default:{}", style.numbers_asset), " DIGITAL")
                .or_else(|_| Digits::load(gfx, assets, "default:digital_numbers", " DIGITAL"))?,
            clear_box: load_tex(gfx, assets, "default:freeplay/clearBox")?,
            icons: HashMap::new(),
            album,
            card,
            glow: style.capsule_text_colors.first().and_then(|c| parse_hex(c)).unwrap_or(GLOW),
            gradient: load_tex(gfx, assets, "default:freeplay/transitionGradient").ok(),
            can_char_select,
            char_select_delay: dj_data.char_select.and_then(|c| c.transition_delay).unwrap_or(0.25),
            char_select_at: None,
            to_char_select_at: None,
            from_char_select,
            sfx_scroll: assets.sound("default:scrollMenu"),
            sfx_confirm: assets.sound("default:confirmMenu"),
            sfx_cancel: assets.sound("default:cancelMenu"),
            sfx_fav: assets.sound("default:fav"),
            sfx_unfav: assets.sound("default:unfav"),
            letters: AnimateAtlas::load(gfx, &assets.image_path("default:freeplay/sortedLetters").with_extension(""), true).ok(),
            letter_sel: LETTER_ALL,
            letter_cur: [0, 1, 2, 3, 4],
            letter_change: None,
            mini_arrow: load_tex(gfx, assets, "default:freeplay/miniArrow").ok(),
            separator: load_tex(gfx, assets, "default:freeplay/seperator").ok(),
            favorites: HashSet::new(),
            favorites_changed: false,
            fav_heart: assets.atlas(gfx, "default:freeplay/favHeart").ok().map(|a| {
                let an = a.prefix("favorite heart");
                (a, an)
            }),
            fav_bump: None,
            ranks: HashMap::new(),
            new_songs: HashSet::new(),
            badges: assets.atlas(gfx, "default:freeplay/rankbadges").ok(),
            sparkle: assets.atlas(gfx, "default:freeplay/sparkle").ok().map(|a| {
                let an = a.prefix("sparkle Export0");
                (a, an)
            }),
            new_text: assets.atlas(gfx, "default:freeplay/freeplayCapsule/new").ok().map(|a| {
                let an = a.prefix("NEW notif");
                (a, an)
            }),
            dot_pulse: assets.atlas(gfx, "default:freeplay/dotPulse").ok().map(|a| {
                let an = a.prefix("pulse");
                (a, an)
            }),
            dot_prev: 0,
            dot_changed_at: -10.0,
            dots_in_at: None,
            ost_name: DEFAULT_OST_NAME.to_owned(),
            ost_stroke_at: 0.0,
            highscore_anim: Anim { frames: vec![] },
            highscore_next: 12.0 + random() * 38.0,
            highscore_at: None,
            diff_changed_at: -10.0,
            held: None,
            char_select_key: "TAB".into(),
            has_new_character: false,
            dj_start: 0,
            time_idling: 0.0,
            seen_egg: false,
            fist_pump: dj_data.fist_pump.clone().unwrap_or_default(),
            rank_anim: None,
            pending_rank: None,
            sparks: assets.atlas(gfx, "default:freeplay/sparks").ok().map(|a| {
                let an = a.prefix("sparks");
                (a, an)
            }),
            sparks_add: assets.atlas(gfx, "default:freeplay/sparksadd").ok().map(|a| {
                let an = a.prefix("sparks add");
                (a, an)
            }),
            rank_vignette: load_tex(gfx, assets, "default:freeplay/rankVignette").ok(),
            inst_box: assets.atlas(gfx, "default:freeplay/instBox/instBox").ok().map(|a| {
                let (open, idle) = (a.prefix("open0"), a.prefix("idle0"));
                (a, open, idle)
            }),
            inst_picker: None,
            preview_due: None,
            preview_rx: None,
            preview_cache: HashMap::new(),
        };
        fp.highscore_anim = fp.highscore.prefix("highscore small instance 1");
        let chars: Vec<String> = fp.songs.iter().flat_map(|s| s.opponents.values().cloned()).collect();
        for c in chars {
            if let std::collections::hash_map::Entry::Vacant(e) = fp.icons.entry(c) {
                let icon = PixelIcon::load(gfx, assets, e.key());
                if icon.is_none() {
                    log::debug!("freeplay: no pixel icon for {}", e.key());
                }
                e.insert(icon);
            }
        }
        // Start on "normal" if this character has it.
        fp.diff = fp.diff_ids.iter().position(|d| d == "normal").unwrap_or(0);
        if let Some((song, diff)) = remembered {
            if let Some(d) = fp.diff_ids.iter().position(|x| *x == diff) {
                fp.diff = d;
            }
            fp.rebuild(Some(song));
        } else {
            fp.rebuild(None);
        }
        fp.dot_prev = fp.diff;
        if from_char_select {
            // forcePosition(): no jump-in, capsules already in place.
            for c in &mut fp.capsules {
                c.x = c.tx;
                c.y = c.ty;
                c.jump_at = -10.0;
            }
        }
        Ok(fp)
    }

    /// The app's save data: favourites, ranks, and which songs are new. Call
    /// after `new` (the capsules pick them up).
    pub fn set_save(&mut self, favorites: HashSet<String>, ranks: HashMap<String, ScoringRank>, new_songs: HashSet<String>) {
        self.favorites = favorites;
        self.ranks = ranks;
        self.new_songs = new_songs;
        self.refresh_capsules();
    }

    /// `fromResults` with `playRankAnim`: once the DJ's intro is done, the
    /// capsule gets its new rank badge.
    pub fn from_results(&mut self, r: FromResults) {
        // rankAnimStart: `rememberedSongId` / `rememberedDifficulty`.
        if let Some(d) = self.diff_ids.iter().position(|x| *x == r.difficulty) {
            self.diff = d;
            self.dot_prev = d;
        }
        self.rebuild(Some(&r.song_id));
        self.pending_rank = Some(r);
    }

    /// Every song chart's (song, variation, difficulty), for `isSongNew`.
    pub fn new_song_queries(songs: &[FreeplaySong]) -> Vec<(String, String, String)> {
        songs.iter().flat_map(|s| s.charts.iter().map(move |(d, v)| (s.id.clone(), v.clone(), d.clone()))).collect()
    }

    /// `song:variation` for the favourites.
    fn fav_key(&self, s: usize) -> String {
        let song = &self.songs[s];
        format!("{}:{}", song.id, song.variation(self.diff_id()).unwrap_or("default"))
    }

    /// `FreeplaySongData.scoringRank` on this difficulty.
    fn song_rank(&self, s: usize) -> Option<ScoringRank> {
        let song = &self.songs[s];
        let diff = self.diff_id().to_owned();
        let diff = diff.as_str();
        self.ranks.get(&format!("{}:{}:{}", song.id, diff, song.variation(diff).unwrap_or("default"))).copied()
    }

    /// `FreeplaySongData.isNew` on this difficulty.
    fn song_new(&self, s: usize) -> bool {
        let song = &self.songs[s];
        let diff = self.diff_id().to_owned();
        let diff = diff.as_str();
        self.new_songs.contains(&format!("{}:{}:{}", song.id, song.variation(diff).unwrap_or("default"), diff))
    }

    /// `refreshDisplay` for every capsule: rank badge, heart, NEW.
    fn refresh_capsules(&mut self) {
        for i in 0..self.capsules.len() {
            let Some(s) = self.capsules[i].song else { continue };
            let rank = self.song_rank(s);
            let fav = self.favorites.contains(&self.fav_key(s));
            let is_new = self.song_new(s);
            let c = &mut self.capsules[i];
            if c.rank != rank {
                c.rank = rank;
                c.rank_at = self.time;
                c.sparkle = (rank == Some(ScoringRank::PerfectGold)).then_some((-10.0, 0.0, 0.0, self.time + 1.0));
            }
            // initData: the heart sits on its last frame.
            c.heart = match (fav, c.heart) {
                (true, Some((at, false))) => Some((at, false)),
                (true, _) => Some((-10.0, false)),
                (false, _) => None,
            };
            c.is_new = is_new;
        }
    }

    fn diff_id(&self) -> &str {
        &self.diff_ids[self.diffs[self.diff]]
    }

    /// The selected song id and difficulty, for coming back to freeplay.
    pub fn remembered(&self) -> Option<(String, String)> {
        let song = self.capsules.get(self.selected)?.song?;
        Some((self.songs[song].id.clone(), self.diff_id().to_owned()))
    }

    /// `sortSongs` with the letter sort's filter, then the songs with a chart
    /// on this difficulty.
    fn filtered(&self) -> Vec<usize> {
        let diff = self.diff_id().to_owned();
        let diff = diff.as_str();
        let mut list: Vec<usize> = (0..self.songs.len()).filter(|&i| self.songs[i].variation(diff).is_some()).collect();
        match LETTERS[self.letter_sel] {
            "ALL" => {}
            // Favourites keep the week order.
            "fav" => list.retain(|&i| self.favorites.contains(&self.fav_key(i))),
            f => {
                // `^[A-B].*` (case-insensitive), sorted alphabetically.
                let (a, b) = if f == "#" { ('0', '9') } else { (f.chars().next().unwrap_or('A'), f.chars().last().unwrap_or('Z')) };
                list.retain(|&i| self.songs[i].name.chars().next().map(|c| c.to_ascii_uppercase()).is_some_and(|c| c >= a && c <= b));
                list.sort_by_key(|&i| self.songs[i].name.to_uppercase());
            }
        }
        list
    }

    /// `generateSongList(filter, force = true, onlyIfChanged = false)`: "Random"
    /// then the filtered songs, all jumping in again; `keep` is `rememberedSongId`.
    fn rebuild(&mut self, keep: Option<&str>) {
        let mut list = vec![None];
        list.extend(self.filtered().into_iter().map(Some));
        let t = self.time;
        self.capsules = list
            .into_iter()
            .enumerate()
            .map(|(i, song)| {
                let (x, y) = (VIEW_W, Self::intended_y(i as f32 + 1.0) + 10.0);
                Capsule { song, x, y, tx: x, ty: y, jump_at: t, heart: None, rank: None, rank_at: t, new_frame: 45 - (i * 4) % 45, is_new: false, sparkle: None }
            })
            .collect();
        self.selected = keep
            .and_then(|id| self.capsules.iter().position(|c| c.song.is_some_and(|s| self.songs[s].id == id)))
            .unwrap_or(0)
            .min(self.capsules.len() - 1);
        self.refresh_capsules();
        self.retarget();
    }

    /// `LetterSort.changeSelection` and its callback.
    fn change_letter(&mut self, audio: &Audio, music: &mut Music, by: i32) {
        let n = LETTERS.len() as i32;
        self.letter_change = Some((self.time, by as f32));
        self.letter_sel = (self.letter_sel as i32 + by).rem_euclid(n) as usize;
        for l in &mut self.letter_cur {
            *l = (*l as i32 + by).rem_euclid(n) as usize;
        }
        if by != 0 {
            self.sfx(audio, &self.sfx_scroll, 0.4);
        }
        let cur = self.capsules.get(self.selected).and_then(|c| c.song);
        let keep = cur.map(|s| self.songs[s].id.clone());
        self.rebuild(keep.as_deref());
        // The song stays selected if it's still listed; otherwise the first song.
        if cur.is_some() && !self.capsules.iter().any(|c| c.song == cur) {
            self.selected = if self.capsules.len() > 1 { 1 } else { 0 };
        }
        self.change_selection(audio, music, 0);
    }

    /// `dj.onPlayerAction()`.
    fn player_action(&mut self) {
        self.time_idling = 0.0;
        self.seen_egg = false;
        if self.dj_script.is_some() {
            self.dj_calls.push("onPlayerAction");
        }
    }

    /// Run freeplay's scripts: its modules and the DJ's `scriptClass`
    /// (after `has_new_character` is known).
    pub fn load_scripts(&mut self, assets: &Assets, audio: &Audio) {
        let mut host = crate::scripting::FreeplayDjHost::new();
        host.prefixes = self.dj_prefixes.clone();
        host.labels = self.dj.all_labels();
        host.character_id = self.character.clone();
        host.has_new_character = self.has_new_character;
        // BaseFreeplayDJ.resetPosition (no cutout at 16:9).
        host.x = 640.0;
        host.y = 366.0;
        let fp = &self.fist_pump;
        host.fist_pump = [
            fp.intro_start_frame,
            fp.intro_end_frame,
            fp.loop_start_frame,
            fp.loop_end_frame,
            fp.intro_bad_start_frame,
            fp.intro_bad_end_frame,
            fp.loop_bad_start_frame,
            fp.loop_bad_end_frame,
        ]
        .map(|f| f as i64);
        let (scripts, inst) = crate::scripting::Scripts::load_freeplay(assets, audio, host, &self.dj_script_class);
        self.scripts = Some(scripts);
        self.dj_script = inst;
        self.dj_seen_frame = self.dj_start as i64 - 1;
    }

    /// A freeplay script event (`FreeplayState.dispatchEvent`): the modules, then the DJ.
    fn script_event(&mut self, audio: &Audio, name: &str, fields: Vec<(&str, Value)>) {
        if let Some(s) = &mut self.scripts {
            s.dispatch_audio(audio, name, crate::scripting::event(fields.clone()));
        }
        // FreeplayState.dispatchEvent: then the backing card.
        if let Some(c) = &mut self.card {
            c.event(audio, name, crate::scripting::event(fields));
        }
    }

    /// A `CapsuleScriptEvent`'s fields for the selected capsule.
    fn capsule_event(&self) -> Vec<(&'static str, Value)> {
        let diff = self.diff_id().to_owned();
        let song = self.capsules.get(self.selected).and_then(|c| c.song).map(|s| &self.songs[s]);
        let var = song.and_then(|s| s.variation(&diff)).unwrap_or("default").to_owned();
        let data = match song {
            Some(s) => Value::object(vec![
                ("songId", Value::str(&s.id)),
                ("songName", Value::str(&s.name)),
                ("levelId", s.level.as_deref().map(Value::str).unwrap_or(Value::Null)),
                ("isFav", Value::Bool(self.favorites.contains(&format!("{}:{var}", s.id)))),
                ("data", Value::object(vec![("id", Value::str(&s.id)), ("songName", Value::str(&s.name))])),
            ]),
            None => Value::Null,
        };
        let capsule = Value::object(vec![("freeplayData", data), ("selected", Value::Bool(true))]);
        vec![("capsule", capsule), ("difficultyId", Value::str(&diff)), ("variationId", Value::str(&var))]
    }

    /// Leaving freeplay: the DJ is destroyed and script sounds stop.
    fn close_scripts(&mut self, audio: &Audio) {
        if let (Some(s), Some(dj)) = (&mut self.scripts, &self.dj_script) {
            s.call_audio(audio, dj, "destroy", vec![]);
        }
        if let Some(s) = &mut self.scripts {
            s.stop_sounds(audio);
        }
    }

    /// `FreeplayDJState` name of the DJ's state.
    fn dj_state_name(&self) -> &'static str {
        match self.dj_state {
            Dj::Intro => "Intro",
            Dj::Idle => "Idle",
            Dj::IdleEasterEgg => "IdleEasterEgg",
            Dj::Cartoon => "Cartoon",
            Dj::Confirm => "Confirm",
            Dj::FistPumpIntro(_) => "FistPumpIntro",
            Dj::FistPump(_) => "FistPump",
            Dj::NewUnlock => "NewUnlock",
            Dj::CharSelect => "CharSelect",
        }
    }

    fn dj_prefix(&self, key: &str) -> String {
        self.dj_prefixes.iter().find(|(k, _)| k == key).map(|(_, p)| p.clone()).unwrap_or_default()
    }

    /// The DJ's state into the script host.
    fn dj_push(&mut self) {
        let (name, looped) = self.dj_anim_name();
        let prefix = self.dj_prefix(name);
        let len = self.dj_anims.get(name).map(|r| r.len).unwrap_or(1).max(1) as i64;
        let raw = self.dj_start as i64 + (self.dj_since * 24.0) as i64;
        let (frame, finished) = if looped { (raw.rem_euclid(len), false) } else { (raw.min(len - 1), raw >= len) };
        let state = self.dj_state_name();
        let (ti, seen, new) = (self.time_idling as f64, self.seen_egg, self.has_new_character);
        let Some(s) = &mut self.scripts else { return };
        let h = s.fdj();
        h.state = state.into();
        h.time_idling = ti;
        h.seen_egg = seen;
        h.has_new_character = new;
        h.cur_anim = prefix;
        h.cur_frame = frame;
        h.finished = finished;
    }

    /// The script host's DJ state back into freeplay. Returns whether the
    /// intro finished (`onIntroDone`).
    fn dj_pull(&mut self) -> bool {
        let Some(s) = &mut self.scripts else { return false };
        let h = s.fdj();
        let play = h.play.take();
        let intro_done = std::mem::take(&mut h.intro_done);
        h.char_select_done = false;
        let (state, cur, ti, seen) = (h.state.clone(), h.cur_anim.clone(), h.time_idling, h.seen_egg);
        self.time_idling = ti as f32;
        self.seen_egg = seen;
        let loss = !cur.is_empty() && cur == self.dj_prefix("loss");
        let new_state = match state.as_str() {
            "Intro" => Dj::Intro,
            "Idle" => Dj::Idle,
            "IdleEasterEgg" => Dj::IdleEasterEgg,
            "Cartoon" => Dj::Cartoon,
            "Confirm" => Dj::Confirm,
            "FistPumpIntro" => Dj::FistPumpIntro(loss),
            "FistPump" => Dj::FistPump(loss),
            "NewUnlock" => Dj::NewUnlock,
            "CharSelect" => Dj::CharSelect,
            _ => self.dj_state,
        };
        if new_state != self.dj_state {
            self.set_dj_raw(new_state, 0);
            if new_state == Dj::IdleEasterEgg {
                self.seen_egg = true;
            }
        }
        if let Some((prefix, frame, _)) = play {
            let key = self.dj_prefixes.iter().find(|(_, p)| *p == prefix).map(|(k, _)| k.clone());
            match key {
                // The state's own animation, from `frame`.
                Some(k) if k == self.dj_anim_name().0 => self.set_dj_raw(self.dj_state, frame as i32),
                Some(k) => {
                    let st = match k.as_str() {
                        "intro" => Some(Dj::Intro),
                        "idle" => Some(Dj::Idle),
                        "confirm" => Some(Dj::Confirm),
                        "charSelect" => Some(Dj::CharSelect),
                        "idleEasterEgg" => Some(Dj::IdleEasterEgg),
                        "cartoon" => Some(Dj::Cartoon),
                        "fistPump" | "loss" => Some(match self.dj_state {
                            Dj::FistPumpIntro(_) => Dj::FistPumpIntro(k == "loss"),
                            _ => Dj::FistPump(k == "loss"),
                        }),
                        "newUnlock" => Some(Dj::NewUnlock),
                        _ => None,
                    };
                    if let Some(st) = st {
                        self.set_dj_raw(st, frame as i32);
                    }
                }
                None => {}
            }
        }
        intro_done
    }

    /// Call a DJ method on the script (with the state synced both ways).
    fn dj_script_call(&mut self, audio: &Audio, method: &str, args: Vec<Value>) -> (Value, bool) {
        let Some(dj) = self.dj_script.clone() else { return (Value::Null, false) };
        self.dj_push();
        let v = match &mut self.scripts {
            Some(s) => s.call_audio(audio, &dj, method, args),
            None => Value::Null,
        };
        let intro = self.dj_pull();
        (v, intro)
    }

    /// `AnimateAtlasFreeplayDJ.update` with the DJ's script: the engine's
    /// per-state logic, then `onFrameChange` for each frame shown and
    /// `onFinishAnim` when the animation ends or loops. Returns whether the
    /// intro finished.
    fn update_dj_scripted(&mut self, dt: f32, audio: &Audio) -> bool {
        let mut intro_done = false;
        for m in std::mem::take(&mut self.dj_calls) {
            intro_done |= self.dj_script_call(audio, m, vec![]).1;
        }
        match self.dj_state {
            Dj::Idle => self.time_idling += dt,
            Dj::Intro | Dj::IdleEasterEgg | Dj::Cartoon | Dj::Confirm => self.time_idling = 0.0,
            _ => {}
        }
        let (name, looped) = self.dj_anim_name();
        let Some(&range) = self.dj_anims.get(name) else {
            // No animation for this state: the engine's fallbacks.
            match self.dj_state {
                Dj::Cartoon => self.set_dj_raw(Dj::IdleEasterEgg, 0),
                Dj::NewUnlock | Dj::IdleEasterEgg | Dj::FistPump(_) | Dj::FistPumpIntro(_) => self.set_dj_raw(Dj::Idle, 0),
                _ => {}
            }
            return intro_done;
        };
        let len = range.len.max(1) as i64;
        // The fist pump's own loops (frame ranges from the player data).
        let raw = self.dj_start as i64 + (self.dj_since * 24.0) as i64;
        if let Dj::FistPumpIntro(loss) | Dj::FistPump(loss) = self.dj_state {
            let fp = &self.fist_pump;
            let intro = matches!(self.dj_state, Dj::FistPumpIntro(_));
            let (start, end) = match (intro, loss) {
                (true, false) => (fp.intro_start_frame, fp.intro_end_frame),
                (true, true) => (fp.intro_bad_start_frame, fp.intro_bad_end_frame),
                (false, false) => (fp.loop_start_frame, fp.loop_end_frame),
                (false, true) => (fp.loop_bad_start_frame, fp.loop_bad_end_frame),
            };
            if end > -1 && raw >= end as i64 {
                self.set_dj_raw(self.dj_state, start);
                return intro_done;
            }
        }
        let prefix = self.dj_prefix(name);
        let state = self.dj_state;
        // Frames shown since last time.
        let shown = if looped { raw } else { raw.min(len - 1) };
        let listeners = self.scripts.as_mut().map(|s| s.fdj().frame_listeners()).unwrap_or_default();
        if !listeners.is_empty() {
            let mut f = self.dj_seen_frame;
            while f < shown && f - self.dj_seen_frame < len {
                f += 1;
                let n = Value::Int(f.rem_euclid(len));
                self.dj_push();
                if let Some(s) = &mut self.scripts {
                    for cb in &listeners {
                        s.call_value_audio(audio, cb, vec![Value::str(&prefix), n.clone(), n.clone()]);
                    }
                }
                intro_done |= self.dj_pull();
                if self.dj_state != state || self.dj_since == 0.0 {
                    return intro_done;
                }
            }
        }
        self.dj_seen_frame = self.dj_seen_frame.max(shown);
        // onLoop / onFinish → onFinishAnim(name).
        let ended = if looped { raw >= len } else { raw >= len && !self.dj_finish_sent };
        if ended {
            if looped {
                self.dj_since -= len as f32 / 24.0;
                self.dj_seen_frame -= len;
            } else {
                self.dj_finish_sent = true;
            }
            let extra = self.scripts.as_mut().map(|s| s.fdj().finish_listeners(looped)).unwrap_or_default();
            let p = Value::str(&prefix);
            intro_done |= self.dj_script_call(audio, "onFinishAnim", vec![p.clone()]).1;
            if !extra.is_empty() {
                self.dj_push();
                if let Some(s) = &mut self.scripts {
                    for cb in &extra {
                        s.call_value_audio(audio, cb, vec![p.clone()]);
                    }
                }
                intro_done |= self.dj_pull();
            }
        }
        intro_done
    }

    /// Scripts' time: tweens, timers, sounds, `onUpdate`, the conductor's
    /// beats, and the music fades and preview volume they ask for.
    fn update_scripts(&mut self, dt: f32, audio: &Audio, music: &mut Music, song_ms: f64, bpm: f64) {
        if let Some(s) = &mut self.scripts {
            s.tick(audio, dt as f64);
        }
        if music.playing() && bpm > 0.0 {
            let step = (song_ms / (15000.0 / bpm)).floor() as i64;
            if step != self.script_step && step >= 0 {
                self.script_step = step;
                if let Some(s) = &mut self.scripts {
                    s.state.step = step;
                    s.state.beat = step.div_euclid(4);
                }
                let f = vec![("step", Value::Int(step)), ("beat", Value::Int(step.div_euclid(4)))];
                self.script_event(audio, "onStepHit", f.clone());
                if step % 4 == 0 {
                    self.script_event(audio, "onBeatHit", f);
                }
            }
        }
        let Some(s) = &mut self.scripts else { return };
        if let Some((from, to, dur)) = s.take_music_fade() {
            music.fade_to(from, to, dur);
        }
        if let Some(dj) = self.dj_script.clone() {
            let m = s.call_audio(audio, &dj, "getMusicPreviewMult", vec![]);
            self.dj_preview_mult = if m.is_null() { 1.0 } else { m.f() as f32 };
        }
    }

    /// Play a DJ animation from `frame`, as the DJ's script asked.
    fn set_dj_raw(&mut self, state: Dj, frame: i32) {
        self.dj_state = state;
        self.dj_since = 0.0;
        self.dj_start = frame.max(0) as u32;
        self.dj_seen_frame = frame.max(0) as i64 - 1;
        self.dj_finish_sent = false;
    }

    /// Play a DJ animation from `frame`; states without their animation fall back.
    fn set_dj(&mut self, state: Dj, frame: i32) {
        let state = match state {
            Dj::Idle | Dj::FistPumpIntro(_) | Dj::FistPump(_) | Dj::Confirm if self.has_new_character && self.dj_anims.contains_key("newUnlock") => Dj::NewUnlock,
            Dj::Cartoon if !self.dj_anims.contains_key("cartoon") => Dj::IdleEasterEgg,
            s => s,
        };
        self.dj_state = state;
        self.dj_since = 0.0;
        self.dj_start = frame.max(0) as u32;
        self.dj_seen_frame = frame.max(0) as i64 - 1;
        self.dj_finish_sent = false;
        if state == Dj::IdleEasterEgg {
            self.seen_egg = true;
        }
    }

    /// The DJ's current animation name and whether it loops.
    fn dj_anim_name(&self) -> (&'static str, bool) {
        match self.dj_state {
            Dj::Intro => ("intro", false),
            Dj::Idle => ("idle", true),
            Dj::IdleEasterEgg => ("idleEasterEgg", false),
            Dj::Cartoon => ("cartoon", false),
            Dj::Confirm => ("confirm", false),
            Dj::FistPumpIntro(loss) | Dj::FistPump(loss) => (if loss { "loss" } else { "fistPump" }, false),
            Dj::NewUnlock => ("newUnlock", true),
            Dj::CharSelect => ("charSelect", false),
        }
    }

    /// `AnimateAtlasFreeplayDJ.update` / `onFinishAnim`.
    fn update_dj(&mut self, dt: f32) {
        let (name, looped) = self.dj_anim_name();
        let len = self.dj_anims.get(name).map(|r| r.len).unwrap_or(0);
        if len == 0 && !matches!(self.dj_state, Dj::Intro | Dj::Idle | Dj::CharSelect | Dj::Confirm) {
            self.set_dj(Dj::Idle, 0);
            return;
        }
        let frame = self.dj_start as f32 + self.dj_since * 24.0;
        match self.dj_state {
            Dj::Idle => {
                self.time_idling += dt;
                if self.dj_since * 24.0 >= len as f32 {
                    // The idle loop finished.
                    self.dj_since -= len as f32 / 24.0;
                    if self.time_idling >= IDLE_EGG_PERIOD && !self.seen_egg {
                        self.set_dj(Dj::IdleEasterEgg, 0);
                    } else if self.time_idling >= IDLE_CARTOON_PERIOD {
                        self.set_dj(Dj::Cartoon, 0);
                    }
                }
            }
            Dj::IdleEasterEgg | Dj::Cartoon | Dj::Confirm => self.time_idling = 0.0,
            Dj::FistPumpIntro(loss) => {
                let fp = &self.fist_pump;
                let (start, end) = if loss { (fp.intro_bad_start_frame, fp.intro_bad_end_frame) } else { (fp.intro_start_frame, fp.intro_end_frame) };
                if end > -1 && frame >= end as f32 {
                    self.set_dj(Dj::FistPumpIntro(loss), start);
                }
            }
            Dj::FistPump(loss) => {
                let fp = &self.fist_pump;
                let (start, end) = if loss { (fp.loop_bad_start_frame, fp.loop_bad_end_frame) } else { (fp.loop_start_frame, fp.loop_end_frame) };
                if end > -1 && frame >= end as f32 {
                    self.set_dj(Dj::FistPump(loss), start);
                } else if frame >= len as f32 {
                    self.set_dj(Dj::Idle, 0);
                }
            }
            _ => {}
        }
        if !looped && matches!(self.dj_state, Dj::IdleEasterEgg) && self.dj_since * 24.0 >= len as f32 {
            self.set_dj(Dj::Idle, 0);
        }
    }

    fn intended_x(i: f32) -> f32 {
        270.0 + 60.0 * i.sin()
    }

    fn intended_y(i: f32) -> f32 {
        i * (CAPSULE_H * REAL_SCALED + 10.0) + 120.0
    }

    /// `changeSelection`'s capsule targets.
    fn retarget(&mut self) {
        self.selected_at = self.time;
        let cur = self.selected as f32;
        for (m, c) in self.capsules.iter_mut().enumerate() {
            let idx = m as f32 + 1.0 - cur;
            let mut y_off = 0.0;
            if idx < 0.0 {
                y_off += 50.0;
            } else if idx > 4.0 {
                y_off -= 10.0;
            }
            c.ty = Self::intended_y(idx) - y_off;
            c.tx = Self::intended_x(idx);
            if (m + 1) < self.selected {
                c.ty -= 100.0;
            }
        }
    }

    fn sfx(&self, audio: &Audio, s: &Option<Arc<Pcm>>, v: f32) {
        if let Some(s) = s {
            audio.play_sfx(s.clone(), v);
        }
    }

    fn interactive(&self) -> bool {
        self.intro_done_at.is_some()
            && self.exit_at.is_none()
            && self.confirm_at.is_none()
            && self.char_select_at.is_none()
            && self.rank_anim.as_ref().is_none_or(|r| self.time - r.at >= 2.2)
            && self.fav_bump.is_none_or(|(at, _)| self.time - at >= 0.2)
            && self.inst_picker.is_none()
    }

    /// The selected capsule's favourite bump (y offset).
    fn fav_bump_y(&self) -> f32 {
        let Some((at, dir)) = self.fav_bump else { return 0.0 };
        let e = self.time - at;
        if e < 0.1 {
            dir * 5.0 * ease_k("expoOut", e / 0.1)
        } else if e < 0.2 {
            dir * 5.0 * (1.0 - ease_k("expoIn", (e - 0.1) / 0.1))
        } else {
            0.0
        }
    }

    /// `favoriteSong`.
    fn toggle_favorite(&mut self, audio: &Audio) {
        let Some(s) = self.capsules.get(self.selected).and_then(|c| c.song) else { return };
        let key = self.fav_key(s);
        let fav = !self.favorites.remove(&key);
        if fav {
            self.favorites.insert(key);
        }
        self.favorites_changed = true;
        let t = self.time;
        self.capsules[self.selected].heart = Some((t, !fav));
        let sfx = if fav { self.sfx_fav.clone() } else { self.sfx_unfav.clone() };
        self.sfx(audio, &sfx, 1.0);
        self.fav_bump = Some((t, if fav { -1.0 } else { 1.0 }));
    }

    /// `CapsuleText.clipWidth` (`checkClip`): narrower with a rank badge and / or a heart.
    fn clip_width(&self, c: &Capsule) -> f32 {
        match c.rank.is_some() as u8 + c.heart.is_some() as u8 {
            2 => 210.0,
            1 => 245.0,
            _ => CLIP_WIDTH,
        }
    }

    /// `updateOSTName`: the album's OST name; the stroke flashes when it changes.
    fn update_ost(&mut self, force: bool) {
        let name = self.album.ost_name(DEFAULT_OST_NAME);
        if force || name != self.ost_name {
            self.ost_name = name;
            self.ost_stroke_at = self.time;
        }
    }

    /// The DJ's intro is done (`onDJIntroDone`): with a better result, the rank animation.
    fn start_rank_anim(&mut self, audio: &Audio, music: &mut Music) {
        let Some(from) = self.pending_rank.take() else { return };
        let capsule = self.selected;
        if self.dj_script.is_some() {
            self.dj_calls.push(if from.new_rank == ScoringRank::Shit { "fistPumpLossIntro" } else { "fistPumpIntro" });
        } else {
            self.set_dj(Dj::FistPumpIntro(from.new_rank == ScoringRank::Shit), {
                let fp = &self.fist_pump;
                if from.new_rank == ScoringRank::Shit { fp.intro_bad_start_frame } else { fp.intro_start_frame }
            });
        }
        music.stop(audio);
        self.preview_due = None;
        if let Some(c) = self.capsules.get_mut(capsule) {
            c.rank = from.old_rank;
        }
        self.rank_anim = Some(RankAnim { at: self.time, from, capsule });
    }

    fn change_selection(&mut self, audio: &Audio, music: &mut Music, by: i32) {
        let n = self.capsules.len() as i32;
        let prev = self.selected;
        self.selected = (self.selected as i32 + by).rem_euclid(n) as usize;
        if by != 0 {
            self.player_action();
        }
        if self.selected != prev && self.rank_anim.is_none() {
            self.sfx(audio, &self.sfx_scroll, 0.4);
        }
        self.retarget();
        // `prepForNewRank`: no preview until the rank animation is done.
        if self.rank_anim.is_none() && self.pending_rank.is_none() {
            music.stop(audio);
            self.preview_rx = None;
            self.preview_due = Some((self.selected, self.time + FADE_IN_DELAY));
        }
        self.update_album();
        let ev = self.capsule_event();
        self.script_event(audio, "onCapsuleSelected", ev);
    }

    /// The album roll and backing card follow the selected capsule.
    fn update_album(&mut self) {
        let diff = self.diff_id().to_owned();
        let diff = diff.as_str();
        let song = self.capsules.get(self.selected).and_then(|c| c.song).map(|s| &self.songs[s]);
        let id = song.map(|s| s.album(diff).to_owned());
        // changeSelection clears the album for "Random" before changeDiff runs.
        if song.is_none() {
            self.album.set_album(None);
        }
        if self.album.album_id() != id.as_deref() && self.interactive() {
            self.album.set_album(id.as_deref());
            self.album.skip_intro();
        }
        self.album.set_difficulty_stars(song.and_then(|s| s.ratings.get(diff).copied()).unwrap_or(0));
        if self.intro_done_at.is_some() {
            self.update_ost(false);
        }
    }

    fn change_diff(&mut self, audio: &Audio, music: &mut Music, by: i32) {
        let keep = self.remembered().map(|(s, _)| s);
        self.player_action();
        self.dot_prev = self.diff;
        self.dot_changed_at = self.time;
        self.diff_changed_at = self.time;
        self.diff = (self.diff as i32 + by).rem_euclid(self.diffs.len() as i32) as usize;
        self.rebuild(keep.as_deref());
        let from = if by > 0 { 500.0 } else { -320.0 };
        self.diff_slide = Tween::new(from, 90.0, self.time, 0.2, "circInOut");
        self.selector_press[if by > 0 { 1 } else { 0 }] = self.time;
        self.change_selection(audio, music, 0);
        self.sfx(audio, &self.sfx_scroll, 0.4);
        let ev = self.capsule_event();
        self.script_event(audio, "onDifficultySwitch", ev);
    }

    /// A key went up (`UI_UP` / `UI_DOWN` stop repeating).
    pub fn key_up(&mut self, code: KeyCode) {
        let dir = match code {
            KeyCode::ArrowUp => -1,
            KeyCode::ArrowDown => 1,
            _ => return,
        };
        if self.held.is_some_and(|(d, ..)| d == dir) {
            self.held = None;
        }
    }

    /// The mouse wheel (`FlxG.mouse.deltaWheel`).
    pub fn wheel(&mut self, audio: &Audio, music: &mut Music, notches: f32) {
        let n = notches.clamp(-1.0, 1.0).round() as i32;
        if n != 0 && self.interactive() {
            self.player_action();
            self.change_selection(audio, music, -n);
        }
    }

    pub fn key(&mut self, code: KeyCode, repeat: bool, audio: &Audio, music: &mut Music) -> MenuAction {
        if repeat {
            return MenuAction::None;
        }
        if self.inst_picker.is_some() {
            self.picker_key(code, audio, music);
            return MenuAction::None;
        }
        // Everything here is `justPressed`; held Up / Down repeat on their own timer.
        if !self.interactive() {
            return MenuAction::None;
        }
        match code {
            KeyCode::ArrowUp | KeyCode::ArrowDown => {
                let dir = if code == KeyCode::ArrowUp { -1 } else { 1 };
                self.held = Some((dir, f32::EPSILON, false));
                self.change_selection(audio, music, dir);
            }
            KeyCode::ArrowLeft => self.change_diff(audio, music, -1),
            KeyCode::ArrowRight => self.change_diff(audio, music, 1),
            // FREEPLAY_FAVORITE / FREEPLAY_LEFT / FREEPLAY_RIGHT (see `Controls::menu_key`).
            KeyCode::F13 => self.toggle_favorite(audio),
            KeyCode::F14 => self.change_letter(audio, music, -1),
            KeyCode::F15 => self.change_letter(audio, music, 1),
            // FREEPLAY_JUMP_TO_TOP / _BOTTOM (see `Controls::menu_key`).
            KeyCode::F17 => {
                let by = -(self.selected as i32);
                if by != 0 {
                    self.change_selection(audio, music, by);
                }
            }
            KeyCode::F18 => {
                let by = self.capsules.len() as i32 - 1 - self.selected as i32;
                if by != 0 {
                    self.change_selection(audio, music, by);
                }
            }
            // FREEPLAY_CHAR_SELECT (`tryOpenCharSelect`).
            KeyCode::F16 => {
                if !self.can_char_select {
                    self.sfx(audio, &self.sfx_cancel, 1.0);
                } else {
                    self.sfx(audio, &self.sfx_confirm, 1.0);
                    self.char_select_at = Some(self.time);
                    self.preview_due = None;
                    self.preview_rx = None;
                    if self.dj_script.is_some() {
                        self.dj_calls.push("toCharSelect");
                    } else if self.dj_anims.contains_key("charSelect") {
                        self.set_dj(Dj::CharSelect, 0);
                    }
                }
            }
            KeyCode::Enter | KeyCode::Space => {
                let song = match self.capsules[self.selected].song {
                    Some(s) => Some(s),
                    None => {
                        // Random: any song on this difficulty.
                        let pool: Vec<usize> = self.capsules.iter().filter_map(|c| c.song).collect();
                        (!pool.is_empty()).then(|| pool[((random() * pool.len() as f32) as usize).min(pool.len() - 1)])
                    }
                };
                let random = self.capsules[self.selected].song.is_none();
                if let Some(s) = song {
                    // capsuleOnOpenDefault: songs with alternate instrumentals ask which.
                    let diff = self.diff_id().to_owned();
        let diff = diff.as_str();
                    let var = self.songs[s].variation(diff).unwrap_or("default").to_owned();
                    match self.songs[s].insts.get(&var).filter(|(_, alts)| !alts.is_empty() && !random) {
                        Some((base, alts)) => {
                            let mut ids = vec![base.clone()];
                            ids.extend(alts.iter().cloned());
                            let c = &self.capsules[self.selected];
                            self.inst_picker = Some(InstPicker { song: s, x: c.tx + 175.0, y: c.ty + 115.0, ids, index: 0, opened_at: self.time, closing_at: None, press: [-1.0; 2] });
                        }
                        None => self.confirm_song(s, None, audio, music),
                    }
                }
            }
            KeyCode::Escape => {
                self.script_event(audio, "onFreeplayOutro", vec![]);
                self.exit_at = Some(self.time);
                if let Some(c) = &mut self.card {
                    c.exit(audio);
                }
                self.preview_due = None;
                self.preview_rx = None;
                music.stop(audio);
                self.sfx(audio, &self.sfx_cancel, 1.0);
            }
            _ => {}
        }
        MenuAction::None
    }

    /// `capsuleOnConfirmDefault`: play `s` (with `inst`, an alternate instrumental).
    fn confirm_song(&mut self, s: usize, inst: Option<String>, audio: &Audio, music: &mut Music) {
        let song = &self.songs[s];
        let diff = self.diff_id().to_owned();
        let diff = diff.as_str();
        let variation = song.variation(diff).unwrap_or("default").to_owned();
        self.pending_play = Some(PlayRequest {
            song_id: song.id.clone(),
            difficulty: diff.to_owned(),
            variation,
            playlist: vec![],
            is_story: false,
            level_id: None,
            instrumental: inst.filter(|i| !i.is_empty()),
        });
        self.confirm_at = Some(self.time);
        if let Some(c) = &mut self.card {
            c.confirm(audio);
        }
        let ev = self.capsule_event();
        self.script_event(audio, "onSongSelected", ev);
        if self.dj_script.is_some() {
            self.dj_calls.push("onConfirm");
        } else {
            self.set_dj(Dj::Confirm, 0);
        }
        self.preview_due = None;
        music.fade(PREVIEW_VOLUME, 0.0, 1.0);
        self.sfx(audio, &self.sfx_confirm, 1.0);
    }

    /// `CapsuleOptionsMenu.update`: Left / Right pick, Enter plays, Escape closes.
    fn picker_key(&mut self, code: KeyCode, audio: &Audio, music: &mut Music) {
        let t = self.time;
        let Some(p) = &mut self.inst_picker else { return };
        if p.closing_at.is_some() {
            return;
        }
        let n = p.ids.len();
        match code {
            KeyCode::Escape => p.closing_at = Some(t),
            // (Left goes forward through the list, as in the original.)
            KeyCode::ArrowLeft => {
                p.index = (p.index + 1) % n;
                p.press[0] = t;
            }
            KeyCode::ArrowRight => {
                p.index = (p.index + n - 1) % n;
                p.press[1] = t;
            }
            KeyCode::Enter => {
                let (s, id) = (p.song, p.ids[p.index].clone());
                p.closing_at = Some(f32::INFINITY);
                self.confirm_song(s, Some(id), audio, music);
            }
            _ => {}
        }
    }

    /// The picker over everything (`zIndex = 10000`).
    fn draw_picker(&self, gfx: &mut Gfx, fonts: &Fonts) {
        let (Some(p), Some((atlas, open, idle))) = (&self.inst_picker, &self.inst_box) else { return };
        let t = self.time;
        let open_len = open.duration(24.0);
        let f = match p.closing_at {
            // close(): `open` backwards.
            Some(at) if at.is_finite() => {
                let k = ((t - at) * 24.0) as usize;
                open.frames.len().checked_sub(1 + k).map(|i| open.frames[i])
            }
            _ if t - p.opened_at < open_len => open.frame_at(t - p.opened_at, 24.0, false),
            _ => idle.frame_at(t - p.opened_at - open_len, 24.0, true),
        };
        let Some(f) = f else { return };
        atlas.draw(gfx, f, p.x, p.y, 1.0, WHITE);
        let bw = idle.frames.first().map(|&i| atlas.frames[i].frame_w).unwrap_or(300.0);
        // InstrumentalSelector arrows at 0.6x (0.5x for two frames when pressed).
        if let Some(af) = self.selector_anim.frame_at(t, 24.0, true) {
            let aw = self.selector.frames[af].frame_w * 0.6;
            for (i, ax) in [p.x + 4.0, p.x + bw - aw - 4.0].into_iter().enumerate() {
                let pressed = p.press[i] >= 0.0 && t - p.press[i] < 2.0 / 24.0;
                let s = if pressed { 0.5 * 0.6 } else { 0.6 };
                let fr = &self.selector.frames[af];
                let (cx, cy) = (ax + aw / 2.0, p.y + 30.0 + fr.frame_h * 0.3 + if pressed { 5.0 } else { 0.0 });
                let m = Affine::translate(cx, cy).then(&Affine::scale(s, s)).then(&Affine::translate(-fr.frame_w / 2.0, -fr.frame_h / 2.0));
                self.selector.draw_xf(gfx, af, &m, i == 1, WHITE);
            }
        }
        if let Some(vcr) = &fonts.vcr {
            let name = p.ids[p.index].clone();
            let name = match name.chars().next() {
                None => "Default".to_owned(),
                Some(c) => c.to_uppercase().collect::<String>() + &name[c.len_utf8()..],
            };
            for (text, size, dy) in [("INSTRUMENTAL", 24.0, 5.0), (name.as_str(), 40.0, 36.0)] {
                let w = vcr.width(gfx, text, size);
                vcr.draw(gfx, text, p.x + (bw - w) / 2.0, p.y + dy, size, WHITE);
            }
        }
    }

    /// `intendedScore` / `intendedCompletion` for the selected song.
    fn intended_score(&self) -> (i64, f64) {
        let Some(s) = self.capsules.get(self.selected).and_then(|c| c.song) else { return (0, 0.0) };
        let song = &self.songs[s];
        let diff = self.diff_id().to_owned();
        let diff = diff.as_str();
        let var = song.variation(diff).unwrap_or("default");
        self.scores.get(&format!("{}:{}:{}", song.id, diff, var)).copied().unwrap_or((0, 0.0))
    }

    pub fn update(&mut self, dt: f32, audio: &Audio, assets: &Assets, music: &mut Music) -> MenuAction {
        self.time += dt;
        // lerpScoreDisplays: smoothLerpPrecision then snap.
        let (score, completion) = self.intended_score();
        let lerp = |cur: f64, target: f64, dur: f64, snap: f64| {
            let v = target + (cur - target) * 0.01f64.powf(dt as f64 / dur);
            if (v - target).abs() < snap { target } else { v }
        };
        self.lerp_score = lerp(self.lerp_score, score as f64, 0.2, 1.0);
        self.lerp_completion = lerp(self.lerp_completion, completion, 0.5, 0.01);
        self.dj_since += dt;

        // DJ: intro → idle (and the rest of the screen appears). A scripted
        // DJ ends its intro itself (`onIntroDone`).
        let scripted_intro = self.dj_script.is_some() && !self.from_char_select && self.intro_done_at.is_none() && self.update_dj_scripted(dt, audio);
        if self.dj_state == Dj::Intro || scripted_intro {
            let len = self.dj_anims.get("intro").map(|r| r.len).unwrap_or(0) as f32;
            if scripted_intro || ((self.dj_script.is_none() || self.from_char_select) && (self.from_char_select || self.dj_since * 24.0 >= len)) {
                if !scripted_intro {
                    self.set_dj(Dj::Idle, 0);
                }
                // onDJIntroDone: the backing card's intro is done too.
                if let Some(c) = &mut self.card {
                    c.intro_done(audio);
                }
                self.script_event(audio, "onFreeplayIntroDone", vec![]);
                self.dots_in_at = Some(self.time);
                if self.from_char_select {
                    // onDJIntroDone with the intro tweens already finished.
                    self.intro_done_at = Some(self.time - 10.0);
                    self.diff_slide = Tween::new(90.0, 90.0, 0.0, 0.0, "linear");
                    self.album.skip_intro();
                } else {
                    self.intro_done_at = Some(self.time);
                    self.diff_slide = Tween::new(-300.0, 90.0, self.time, 0.6, "quartOut");
                    self.album.play_intro();
                }
                let diff = self.diff_id().to_owned();
        let diff = diff.as_str();
                let id = self.capsules.get(self.selected).and_then(|c| c.song).map(|s| self.songs[s].album(diff).to_owned());
                self.album.set_album(id.as_deref());
                self.update_ost(true);
                if self.pending_rank.is_some() {
                    self.album.skip_intro();
                    self.start_rank_anim(audio, music);
                }
                self.change_selection(audio, music, 0);
            }
        } else if self.dj_script.is_some() {
            if self.intro_done_at.is_some() || self.from_char_select {
                self.update_dj_scripted(dt, audio);
            }
        } else {
            self.update_dj(dt);
        }

        // Held Up / Down (`handleDirectionalInput`): after 0.9 s, every 0.07 s.
        if let Some((dir, timer, spamming)) = self.held {
            let mut timer = timer;
            let mut spamming = spamming;
            if self.interactive() {
                if spamming {
                    if timer >= 0.07 {
                        timer = 0.0;
                        self.change_selection(audio, music, dir);
                    }
                } else if timer >= 0.9 {
                    spamming = true;
                } else if timer <= 0.0 {
                    self.change_selection(audio, music, dir);
                }
                self.player_action();
            }
            self.held = Some((dir, timer + dt, spamming));
        }

        // The rank animation's sounds, the DJ's fist pump, and the preview at the end.
        if let Some(r) = &self.rank_anim {
            let (e0, e1) = (self.time - dt - r.at, self.time - r.at);
            let crossed = |x: f32| e0 < x && e1 >= x;
            let rank = r.from.new_rank;
            let capsule = r.capsule;
            if crossed(0.5) {
                if let Some(c) = self.capsules.get_mut(capsule) {
                    c.rank = Some(rank);
                    c.rank_at = self.time;
                }
            }
            if crossed(0.6) {
                let s = match rank {
                    ScoringRank::Shit => "default:ranks/rankinbad",
                    ScoringRank::Perfect | ScoringRank::PerfectGold => "default:ranks/rankinperfect",
                    _ => "default:ranks/rankinnormal",
                };
                if let Some(p) = assets.sound(s) {
                    audio.play_sfx(p, 1.0);
                }
            }
            if crossed(1.1) {
                let s = match rank {
                    ScoringRank::Shit => "default:ranks/loss",
                    ScoringRank::Good => "default:ranks/good",
                    ScoringRank::Great => "default:ranks/great",
                    ScoringRank::Excellent => "default:ranks/excellent",
                    ScoringRank::Perfect | ScoringRank::PerfectGold => "default:ranks/perfect",
                };
                if let Some(p) = assets.sound(s) {
                    audio.play_sfx(p, 1.0);
                }
            }
            if crossed(1.6) {
                let loss = rank == ScoringRank::Shit;
                if self.dj_script.is_some() {
                    self.dj_calls.push(if loss { "fistPumpLoss" } else { "fistPump" });
                } else {
                    let start = if loss { self.fist_pump.loop_bad_start_frame } else { self.fist_pump.loop_start_frame };
                    self.set_dj(Dj::FistPump(loss), start);
                }
                if let Some(c) = self.capsules.get_mut(capsule) {
                    // The capsule lands where it belongs.
                    c.x = 320.488;
                    c.y = 235.6;
                }
            }
            if crossed(2.2) {
                // `uiStateMachine.transition(Idle)`, `playCurSongPreview`.
                if let Some(c) = self.capsules.get_mut(capsule) {
                    if let Some(sp) = &mut c.sparkle {
                        sp.3 = self.time;
                    }
                }
                self.preview_due = Some((self.selected, self.time));
            }
        }

        // cleanupInstSelectMenu once the picker has folded away.
        if let (Some(p), Some((_, open, _))) = (&self.inst_picker, &self.inst_box) {
            if p.closing_at.is_some_and(|at| at.is_finite() && self.time - at >= open.duration(24.0)) {
                self.inst_picker = None;
            }
        }

        // Hearts that were unfavourited hide after 0.2 s.
        let t = self.time;
        for c in &mut self.capsules {
            if c.heart.is_some_and(|(at, rev)| rev && t - at >= 0.2) {
                c.heart = None;
            }
            // `sparkleEffect`: after 1 s, then every 1.2-4.5 s somewhere around the badge.
            if let Some(sp) = &mut c.sparkle {
                if t >= sp.3 {
                    *sp = (t, -20.0 + random() * 23.0, -29.0 + random() * 33.0, t + 1.2 + random() * 3.3);
                }
            }
        }
        if self.fav_bump.is_some_and(|(at, _)| t - at >= 0.2) {
            self.fav_bump = None;
        }
        // `fnfHighscoreSpr`: plays at a random 12-50 s, then every 20-60 s.
        if t >= self.highscore_next {
            self.highscore_at = Some(t);
            self.highscore_next = t + 20.0 + random() * 40.0;
        }

        self.album.update(dt);
        // The conductor follows the preview (mapped to its song's BPM).
        let bpm = music
            .id
            .split_once(':')
            .and_then(|(id, _)| self.songs.iter().find(|s| s.id == id))
            .map(|s| s.bpm)
            .unwrap_or(102.0);
        let ms = music.time_ms(audio);
        self.update_scripts(dt, audio, music, ms, bpm);
        if let Some(c) = &mut self.card {
            c.update(audio, dt);
        }

        // transitionToCharSelect, after the DJ's transition delay.
        if let Some(at) = self.char_select_at {
            if self.to_char_select_at.is_none() && self.time - at >= self.char_select_delay {
                self.to_char_select_at = Some(self.time);
                if let Some(c) = &mut self.card {
                    c.to_char_select(audio);
                }
                music.fade(music.volume(), 0.0, 0.9);
            }
        }
        if let Some(at) = self.to_char_select_at {
            if self.time - at >= 0.9 {
                music.stop(audio);
                self.close_scripts(audio);
                return MenuAction::OpenCharSelect(self.character.clone());
            }
        }

        // `doLerp` is off for the capsule being ranked (until it lands) and
        // during a favourite bump.
        let frozen = self.rank_anim.as_ref().filter(|r| self.time - r.at < 2.2).map(|r| r.capsule);
        let bumping = self.fav_bump.map(|_| self.selected);
        for (i, c) in self.capsules.iter_mut().enumerate() {
            if self.time >= c.jump_at && Some(i) != frozen && Some(i) != bumping {
                c.x = smooth_lerp(c.x, c.tx, dt, 0.256);
                c.y = smooth_lerp(c.y, c.ty, dt, 0.192);
            }
        }

        // Song previews.
        if let Some((idx, at)) = self.preview_due {
            if self.time >= at {
                self.preview_due = None;
                if idx == self.selected {
                    self.start_preview(audio, assets, music);
                }
            }
        }
        if let Some((key, rx)) = &self.preview_rx {
            if let Ok(result) = rx.try_recv() {
                let key = key.clone();
                self.preview_rx = None;
                match result {
                    Ok(pcm) => {
                        let t = Track::new(pcm);
                        self.preview_cache.insert(key.clone(), t.clone());
                        if self.preview_key().as_deref() == Some(key.as_str()) {
                            self.play_preview(audio, music, &key, t);
                        }
                    }
                    Err(e) => log::warn!("preview: {e}"),
                }
            }
        }

        if let Some(at) = self.confirm_at {
            if self.time - at >= 1.0 {
                if let Some(req) = self.pending_play.take() {
                    music.stop(audio);
                    self.close_scripts(audio);
                    return MenuAction::Play(req);
                }
            }
        }
        if let Some(at) = self.exit_at {
            if self.time - at >= 0.4 {
                self.script_event(audio, "onFreeplayClose", vec![]);
                self.close_scripts(audio);
                return MenuAction::CloseFreeplay;
            }
        }
        MenuAction::None
    }

    fn preview_key(&self) -> Option<String> {
        let s = self.capsules.get(self.selected)?.song?;
        let song = &self.songs[s];
        let var = song.variation(self.diff_id())?;
        Some(format!("{}:{}", song.id, var))
    }

    fn start_preview(&mut self, audio: &Audio, assets: &Assets, music: &mut Music) {
        let Some(key) = self.preview_key() else {
            // The "Random" capsule plays its own track.
            if music.play_menu(audio, assets, "freeplayRandom", false) {
                music.fade(0.0, PREVIEW_VOLUME, 2.0);
            }
            return;
        };
        if let Some(t) = self.preview_cache.get(&key).cloned() {
            self.play_preview(audio, music, &key, t);
            return;
        }
        let Some(s) = self.capsules[self.selected].song else { return };
        let song = &self.songs[s];
        let var = song.variation(self.diff_id()).unwrap_or("default");
        let Some((path, ..)) = song.previews.get(var).or_else(|| song.previews.get("default")).cloned() else { return };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(Pcm::load_ogg(&path));
        });
        self.preview_rx = Some((key, rx));
    }

    fn play_preview(&mut self, audio: &Audio, music: &mut Music, key: &str, track: Arc<Track>) {
        let Some((id, var)) = key.split_once(':') else { return };
        let Some(song) = self.songs.iter().find(|s| s.id == id) else { return };
        let Some(&(_, a, b)) = song.previews.get(var).or_else(|| song.previews.get("default")) else { return };
        let len = track.pcm.duration_ms();
        music.start_preview(audio, key, track, (a * len, b * len), PREVIEW_VOLUME * self.dj_preview_mult);
    }

    fn dj_frame(&self) -> Option<(AnimRange, u32)> {
        let (name, looped) = self.dj_anim_name();
        let r = *self.dj_anims.get(name)?;
        let i = self.dj_start + (self.dj_since * 24.0) as u32;
        let i = if looped { i % r.len.max(1) } else { i.min(r.len.saturating_sub(1)) };
        Some((r, r.start + i))
    }

    /// `funnyCam` and `rankCamera` during the rank animation: zooms (about
    /// the screen centre) and the slam's shake.
    fn rank_cameras(&self) -> (Affine, Affine) {
        let Some(r) = &self.rank_anim else { return (Affine::IDENTITY, Affine::IDENTITY) };
        let e = self.time - r.at;
        let tw = |from: f32, to: f32, start: f32, dur: f32, ease: &str| from + (to - from) * ease_k(ease, (e - start) / dur);
        let funny = if e < 0.6 {
            tw(1.15, 1.1, 0.0, 0.6, "sineIn")
        } else if e < 0.9 {
            tw(1.1, 1.05, 0.6, 0.3, "elasticOut")
        } else if e < 1.6 {
            tw(1.05, 1.0, 0.9, 0.8, "sineIn")
        } else {
            tw(0.8, 1.0, 1.6, 0.8, "elasticOut")
        };
        let rank = if e < 0.6 {
            tw(1.85, 1.8, 0.0, 0.6, "sineIn")
        } else if e < 0.9 {
            tw(1.3, 1.5, 0.6, 0.3, "backInOut")
        } else if e < 1.6 {
            tw(1.5, 1.2, 0.9, 0.8, "backIn")
        } else {
            tw(0.8, 1.0, 1.6, 1.0, "elasticOut")
        };
        // funnyCam.shake(0.0045, 0.35) at the slam.
        let (sx, sy) = if (1.6..1.95).contains(&e) {
            let step = ((e - 1.6) * 60.0) as u64;
            (jitter(step * 2 + 11) * 0.0045 * VIEW_W, jitter(step * 2 + 12) * 0.0045 * VIEW_H)
        } else {
            (0.0, 0.0)
        };
        (Affine::translate(sx, sy).then(&Affine::zoom_about(funny, VIEW_W / 2.0, VIEW_H / 2.0)), Affine::zoom_about(rank, VIEW_W / 2.0, VIEW_H / 2.0))
    }

    /// The ranked capsule's position and angle on the rank camera (`None` once it's back).
    fn ranked_capsule_pos(&self) -> Option<(usize, f32, f32, f32)> {
        let r = self.rank_anim.as_ref()?;
        let e = self.time - r.at;
        if e >= 2.2 {
            return None;
        }
        let (mut x, mut y, mut angle) = (VIEW_W / 2.0 - CAPSULE_W / 2.0, VIEW_H / 2.0 - CAPSULE_H / 2.0, 0.0);
        if e >= 0.6 {
            x -= 10.0;
            y -= 20.0;
            angle = -3.0 * (1.0 - ease_k("backOut", (e - 0.6) / 0.5));
            let (dx, dy) = interval_shake(e - 0.6, 0.3, 1.0 / 30.0, 0.1, 0.0, CAPSULE_W * REAL_SCALED, 1);
            x += dx;
            y += dy;
        }
        if e >= 0.9 {
            let k = ease_k("quartIn", (e - 0.9) / 1.3);
            let (bx, by) = (VIEW_W / 2.0 - CAPSULE_W / 2.0 - 10.0, VIEW_H / 2.0 - CAPSULE_H / 2.0 - 20.0);
            x = bx + (320.488 - 7.0 - bx) * k;
            y = by + (235.6 - 80.0 - by) * k;
        }
        if e >= 1.6 {
            let (dx, dy) = interval_shake(e - 1.6, 0.6, 1.0 / 24.0, 0.12, 0.0, CAPSULE_W * REAL_SCALED, 2);
            x = 320.488 + dx;
            y = 235.6 + dy;
            angle = 0.0;
        }
        Some((r.capsule, x, y, angle))
    }

    /// The slam's jolt for the other capsules near the ranked one: (dx, dy, angle).
    fn slam_jolt(&self, m: usize) -> (f32, f32, f32) {
        let Some(r) = &self.rank_anim else { return (0.0, 0.0, 0.0) };
        let d = (m as f32 - r.capsule as f32).abs() - 1.0;
        if m == r.capsule || d >= 5.0 {
            return (0.0, 0.0, 0.0);
        }
        let start = 1.6 + d / 20.0;
        let e = self.time - r.at - start;
        if !(0.0..0.6).contains(&e) {
            return (0.0, 0.0, 0.0);
        }
        let a0 = jitter(m as u64 * 31 + 5) * (10.0 - d * 2.0);
        let angle = a0 * (1.0 - ease_k("backOut", e / 0.5));
        let (dx, dy) = interval_shake(e, 0.6, 1.0 / 24.0, 0.12 / (d + 1.0), 0.0, CAPSULE_W * REAL_SCALED, m as u64 + 3);
        (dx, dy, angle)
    }

    pub fn draw(&self, gfx: &mut Gfx, fonts: &Fonts) {
        let (funny, rank_cam) = self.rank_cameras();
        gfx.set_transform(funny);
        self.draw_main(gfx, fonts, &funny);
        // rankCamera: the dark backdrop, the ranked capsule and the sparks.
        if let Some(r) = &self.rank_anim {
            let e = self.time - r.at;
            gfx.set_transform(rank_cam);
            let bg = if e < 1.1 { 1.0 } else { 1.0 - ease_k("expoIn", (e - 1.1) / 0.5) };
            if bg > 0.0 {
                gfx.rect(-VIEW_W, -VIEW_H, VIEW_W * 3.0, VIEW_H * 3.0, [0.0, 0.0, 0.0, 0.827 * bg]);
            }
            if let Some((m, x, y, angle)) = self.ranked_capsule_pos() {
                let c = &self.capsules[m];
                let moved = Capsule { x, y, heart: c.heart, sparkle: None, ..*c };
                let pivot = Affine::translate(x + CAPSULE_W / 2.0, y + CAPSULE_H / 2.0).then(&Affine::rotate_deg(angle)).then(&Affine::translate(-x - CAPSULE_W / 2.0, -y - CAPSULE_H / 2.0));
                gfx.set_transform(rank_cam.then(&pivot));
                self.draw_capsule(gfx, fonts, &moved, m, m == self.selected, 99.0, 0.0, 0.0);
                gfx.set_transform(rank_cam);
            }
            // Sparks off the old badge (as the new one lands).
            if r.from.old_rank.is_some() && e >= 0.6 {
                gfx.set_blend(crate::gfx::Blend::Add);
                for (sp, x, y, color) in [(&self.sparks, 517.0, 134.0, WHITE), (&self.sparks_add, 498.0, 116.0, r.from.old_rank.map(rank_color).unwrap_or(WHITE))] {
                    if let Some((a, an)) = sp {
                        if e - 0.6 < an.duration(24.0) {
                            if let Some(f) = an.frame_at(e - 0.6, 24.0, false) {
                                let fr = &a.frames[f];
                                let m = Affine::translate(x + fr.frame_w / 2.0, y + fr.frame_h / 2.0).then(&Affine::scale(0.5, 0.5)).then(&Affine::translate(-fr.frame_w / 2.0, -fr.frame_h / 2.0));
                                a.draw_xf(gfx, f, &m, false, color);
                            }
                        }
                    }
                }
                gfx.set_blend(crate::gfx::Blend::Normal);
            }
            // The camera fade from black as the animation starts.
            gfx.set_transform(Affine::IDENTITY);
            if e < 0.5 {
                gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.0, 0.0, 0.0, 1.0 - e / 0.5]);
            }
        } else if self.pending_rank.is_some() {
            // `rankCamera.fade(black, 0)`: black until the DJ's intro is over.
            gfx.set_transform(Affine::IDENTITY);
            gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.0, 0.0, 0.0, 1.0]);
        }
        gfx.set_transform(Affine::IDENTITY);
    }

    fn draw_main(&self, gfx: &mut Gfx, fonts: &Fonts, cam: &Affine) {
        let t = self.time;
        let intro = self.intro_done_at;
        let since_intro = intro.map(|at| t - at);
        // Exit movers: everything slides off in 0.4 s.
        let exit = self.exit_at.map(|at| ((t - at) / 0.4).clamp(0.0, 1.0)).unwrap_or(0.0);
        let exit_left = -exit * 700.0;
        let exit_right = exit * 900.0;
        let exit_up = -exit * 170.0;

        // Backing card (the character's script), behind the DJ.
        let (pw, _) = gfx.texture_size(self.pink_back);
        // skipIntroTween: coming from character select the intro tweens are done.
        let ti = if self.from_char_select { t + 10.0 } else { t };
        let confirm = self.confirm_at.map(|at| t - at);
        if let Some(c) = &self.card {
            c.draw(gfx);
            gfx.set_transform(*cam);
        }

        // DJ, drawn through the Animate stage matrix.
        if let Some((r, f)) = self.dj_frame() {
            let m = Affine::translate(640.0 + exit_left * 1.2, 360.0 + self.char_select_y(175.0));
            self.dj.draw(gfx, r.tl, f, &m, WHITE);
        }

        // Backing image (angle-masked), fading from black after the intro.
        let (bw, bh) = gfx.texture_size(self.backing_image);
        let s = (VIEW_H + 1.0) / bh;
        let bx = pw * 0.74 + exit_right;
        let black_x = Tween::new(VIEW_W, bx, 0.0, 0.7, "quintOut").at(ti).max(bx);
        let back_y = self.char_select_y(100.0);
        let card_tint = self.card.as_ref().and_then(|c| c.backing_tint());
        let tint = match (since_intro, confirm) {
            // The card's confirm() tints the backing image (`angleMaskShader.extraColor`).
            (_, Some(_)) if card_tint.is_some() => card_tint.map_or(1.0, |c| c[0]),
            (_, Some(c)) => 0.66 - 0.33 * ease_k("expoOut", c / 2.0),
            (Some(e), None) => ease_k("expoOut", e / 0.6),
            _ => 0.0,
        };
        if since_intro.is_none_or(|e| e < 0.6) {
            let white = gfx.white();
            draw_angle_masked(gfx, white, 90.0 / bw, black_x, back_y, bw * s, bh * s, [0.0, 0.0, 0.0, 1.0]);
        }
        if intro.is_some() {
            draw_angle_masked(gfx, self.backing_image, 90.0 / bw, bx, back_y, bw * s, bh * s, [tint, tint, tint, 1.0]);
        }

        // Difficulty sprite.
        let diff_x = self.diff_slide.at(t) + exit_left;
        let up270 = self.char_select_y(270.0);
        if intro.is_some() {
            // changeDiff: half see-through and 5 px up for a frame.
            let flick = t - self.diff_changed_at < 1.0 / 24.0;
            let (dy, col) = if flick { (-5.0, [1.0, 1.0, 1.0, 0.5]) } else { (0.0, WHITE) };
            if let Some(Some((tex, sparrow))) = self.diff_sprites.get(self.diffs[self.diff]) {
                match sparrow {
                    Some((a, an)) if !an.frames.is_empty() => {
                        let at = if self.flashing_lights { t } else { 0.0 };
                        if let Some(f) = an.frame_at(at, 24.0, true) {
                            a.draw(gfx, f, diff_x, 80.0 + up270 + dy, 1.0, col);
                        }
                    }
                    _ => gfx.sprite(*tex, diff_x, 80.0 + up270 + dy, 1.0, col),
                }
            }
        }
        self.draw_dots(gfx);

        // Capsules (exitMoversCharSel: up 250 px going to character select,
        // back down coming from it).
        let cs_y = self.char_select_y(250.0);
        let ranked = self.ranked_capsule_pos().map(|r| r.0);
        for (m, c) in self.capsules.iter().enumerate() {
            if t < c.jump_at || Some(m) == ranked {
                continue;
            }
            let jump = t - c.jump_at;
            let near = (m as f32 - self.selected as f32).abs() - 1.0 < 5.0;
            let mut dy = if near { cs_y } else { 0.0 };
            if m == self.selected {
                dy += self.fav_bump_y();
            }
            let (jx, jy, angle) = self.slam_jolt(m);
            // Off-screen capsules are skipped, as Flixel skips sprites outside the
            // camera (the list holds every song; a handful show at once). The
            // margin covers the jump-in squash, badges and the slam's rotation.
            const MARGIN: f32 = 120.0;
            let (top, bottom) = (c.y + dy + jy - MARGIN, c.y + dy + jy + CAPSULE_H + MARGIN);
            let ys = [cam.apply([0.0, top])[1], cam.apply([0.0, bottom])[1], cam.apply([VIEW_W, top])[1], cam.apply([VIEW_W, bottom])[1]];
            if ys.iter().all(|&y| y < 0.0) || ys.iter().all(|&y| y > VIEW_H) {
                continue;
            }
            if angle != 0.0 {
                let (px, py) = (c.x + exit_right + jx + CAPSULE_W / 2.0, c.y + dy + jy + CAPSULE_H / 2.0);
                gfx.set_transform(cam.then(&Affine::translate(px, py)).then(&Affine::rotate_deg(angle)).then(&Affine::translate(-px, -py)));
            }
            let moved = Capsule { x: c.x + jx, y: c.y + jy, sparkle: c.sparkle, ..*c };
            self.draw_capsule(gfx, fonts, &moved, m, m == self.selected, jump, exit_right, dy);
            if angle != 0.0 {
                gfx.set_transform(*cam);
            }
        }

        // Difficulty selectors.
        if intro.is_some() {
            for (i, x) in [20.0f32, 325.0].into_iter().enumerate() {
                let pressed = self.selector_press[i] >= 0.0 && t - self.selector_press[i] < 0.1;
                if let Some(f) = self.selector_anim.frame_at(t, 24.0, true) {
                    let m = Affine::translate(x + exit_left, 70.0 + up270 + if pressed { 5.0 } else { 0.0 });
                    self.selector.draw_xf(gfx, f, &m, i == 1, WHITE);
                }
            }
        }

        self.album.draw(gfx, exit * 360.0);

        // Overhang bar + texts.
        let up300 = self.char_select_y(300.0);
        let bar_y = Tween::new(-164.0, -100.0, 0.0, 0.3, "quartOut").at(ti) + exit_up + up300;
        gfx.rect(0.0, bar_y, VIEW_W, 164.0, [0.0, 0.0, 0.0, 1.0]);
        if let Some(e) = since_intro {
            if e >= 1.0 / 24.0 {
                let y = 8.0 + exit_up + up300;
                let ost = self.ost_name.as_str();
                match &fonts.vcr {
                    Some(vcr) => {
                        // topLeftCornerText (its stroke is cleared after the intro).
                        vcr.draw(gfx, "FREEPLAY", 8.0, y, 48.0, WHITE);
                        // ostName: right-aligned in an 8..1272 field; its 2 px white
                        // stroke flashes for 1.5 frames when the name changes.
                        let w = vcr.width(gfx, ost, 48.0);
                        let x = VIEW_W - 8.0 - 2.0 - w - 2.0;
                        if t - self.ost_stroke_at < 1.5 / 24.0 {
                            for (dx, dy) in [(-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0)] {
                                vcr.draw(gfx, ost, x + dx, y + dy, 48.0, WHITE);
                            }
                        }
                        vcr.draw(gfx, ost, x, y, 48.0, WHITE);
                    }
                    None => {
                        let ts = 0.62;
                        fonts.default.draw(gfx, "FREEPLAY", 8.0, y, ts, fill(WHITE));
                        let w = fonts.default.width(&ost.to_uppercase(), ts);
                        fonts.default.draw(gfx, &ost.to_uppercase(), VIEW_W - 8.0 - w, y, ts, fill(WHITE));
                    }
                }

                // Score panel.
                let hs = match self.highscore_at {
                    Some(at) => self.highscore_anim.frame_at(t - at, 24.0, false),
                    None => self.highscore_anim.frames.first().copied(),
                };
                if let Some(f) = hs {
                    self.highscore.draw(gfx, f, VIEW_W - 420.0 + exit_right, 70.0 + up270, 1.0, WHITE);
                }
                // FreeplayScore: digits filled from the right, 0s past the number.
                let mut n = (self.lerp_score as i64).max(0);
                for i in (0..7).rev() {
                    let x = VIEW_W - 353.0 + 45.0 * i as f32 + exit_right;
                    self.score_digits.draw(gfx, (n % 10) as usize, e, x, 120.0 + up270, 0.4);
                    n /= 10;
                }
                gfx.sprite(self.clear_box, VIEW_W - 115.0 + exit_right, 65.0 + up270, 1.0, WHITE);
                // txtCompletion, right-aligned by its length.
                let pct = ((self.lerp_completion * 100.0).floor() as i64).clamp(0, 100).to_string();
                let off = match pct.len() {
                    3 => 10.0,
                    1 => -24.0,
                    _ => 0.0,
                };
                fonts.clear.draw(gfx, &pct, VIEW_W - 95.0 - off + exit_right, 87.0 + up270, 1.0, WHITE);
            }
        }
        // charSelectHint: drops in over 0.8 s and pulses between 0.3 and 0.9 alpha.
        if self.can_char_select {
            if let Some(font) = &fonts.five_by_seven {
                let text = format!("Press [ {} ] to change characters", self.char_select_key);
                let text = text.as_str();
                let drop = Tween::new(-100.0, 0.0, 0.0, 0.8, "quartOut").at(ti);
                let y = 18.0 + drop + exit_up + up300;
                let a = 0.3 + 0.6 * ((t * 2.0).sin() + 1.0) / 2.0;
                let w = font.width(gfx, text, 32.0);
                let x = -40.0 + (VIEW_W - 16.0 - w) / 2.0;
                font.draw(gfx, text, x, y, 32.0, [0x5F as f32 / 255.0, 0x5F as f32 / 255.0, 0x5F as f32 / 255.0, a]);
            }
        }
        if intro.is_some() {
            let e = self.exit_at.map(|at| ease_k("expoIn", (t - at) / 0.3)).unwrap_or(0.0);
            self.draw_letter_sort(gfx, SORT_X, SORT_Y - 100.0 * e + self.char_select_y(270.0));
        }
        self.draw_picker(gfx, fonts);
        // rankVignette: flashes in the new rank's colour at the slam.
        if let (Some(r), Some(v)) = (&self.rank_anim, self.rank_vignette) {
            let e = self.time - r.at - 1.6;
            if (0.0..0.6).contains(&e) {
                let a = 1.0 - ease_k("expoOut", e / 0.6);
                let (w, h) = gfx.texture_size(v);
                let c = rank_color(r.from.new_rank);
                gfx.set_blend(crate::gfx::Blend::Add);
                gfx.image(v, [0.0, 0.0, w, h], 0.0, 0.0, w * 2.0, h * 2.0, [c[0], c[1], c[2], a]);
                gfx.set_blend(crate::gfx::Blend::Normal);
            }
        }
        self.draw_char_select_fade(gfx);
    }

    /// `LetterSort` at `(x, y)`.
    fn draw_letter_sort(&self, gfx: &mut Gfx, x: f32, y: f32) {
        let t = self.time;
        // doLetterChangeAnims: offsets [-10, -22, 2, 0] over 4 frames.
        let (frame, dir) = match self.letter_change {
            Some((at, dir)) if t - at < 4.0 / 24.0 => (((t - at) * 24.0) as usize, dir),
            _ => (4, 0.0),
        };
        let off = [-10.0, -22.0, 2.0, 0.0].get(frame).map(|o| o * dir).unwrap_or(0.0);
        let dark = |i: usize| 1.0 - ((i as f32 - 2.0).abs() / 6.0).max(0.01);
        if let Some(sep) = self.separator {
            for i in 0..4 {
                let d = dark(i);
                let k = d * d;
                gfx.sprite(sep, x + i as f32 * 80.0 + 60.0 - off, y + 20.0, 1.0, [k, k, k, 1.0]);
            }
        }
        if let Some(arrow) = self.mini_arrow {
            let (w, h) = gfx.texture_size(arrow);
            let nudge = |left: bool| match self.letter_change {
                Some((at, d)) if t - at < 2.0 / 24.0 && (d < 0.0) == left => -3.0 * d,
                _ => 0.0,
            };
            let lx = x - 20.0 + nudge(true);
            gfx.quad(arrow, [0.0, 0.0, w, h], [[lx + w, y + 15.0], [lx, y + 15.0], [lx, y + 15.0 + h], [lx + w, y + 15.0 + h]], WHITE);
            gfx.image(arrow, [0.0, 0.0, w, h], x + 380.0 + nudge(false), y + 15.0, w, h, WHITE);
        }
        let Some(atlas) = &self.letters else { return };
        for (i, &cur) in self.letter_cur.iter().enumerate() {
            if i == 0 && frame == 1 {
                continue;
            }
            let name = format!("{} move", LETTERS[cur].replace('-', ""));
            let Some(r) = atlas.symbol(&name).or_else(|| atlas.anim(&name)) else { continue };
            // The middle letter bounces (looping); the rest are paused on their first frame.
            let f = if i == 2 {
                let since = self.letter_change.map(|(at, _)| t - at).unwrap_or(t);
                r.start + ((since * 24.0) as u32 % r.len.max(1))
            } else {
                r.start
            };
            let o = if i == 2 && frame >= 3 { 0.0 } else { off };
            // FlxAnimate puts the symbol's bounds at the sprite's position;
            // the smaller letters scale about their middle.
            let b = atlas.frame_bounds(r.tl, r.start);
            let (ox, oy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
            let (hw, hh) = ((b[2] - b[0]) / 2.0, (b[3] - b[1]) / 2.0);
            let s = if i == 2 { 1.0 } else { 0.8 };
            let k = dark(i);
            let m = Affine::translate(x + i as f32 * 80.0 - o + hw, y - 10.0 + hh).then(&Affine::scale(s, s)).then(&Affine::translate(-ox, -oy));
            atlas.draw(gfx, r.tl, f, &m, [k, k, k, 1.0]);
        }
    }

    /// The `DifficultyDot`s under the difficulty (`refreshDots(5, ..)`).
    fn draw_dots(&self, gfx: &mut Gfx) {
        let (Some(dot), Some(fade_in)) = (self.separator, self.dots_in_at) else { return };
        let t = self.time;
        let n = self.diffs.len();
        let base_x = 260.0 - 14.7 * (n.min(8) as f32 - 1.0);
        let song = self.capsules.get(self.selected).and_then(|c| c.song).map(|s| &self.songs[s]);
        let fade = ease_k("quartOut", (t - fade_in) / 0.5);
        let out = match (self.exit_at, self.to_char_select_at) {
            (Some(at), _) | (None, Some(at)) => 1.0 - ease_k("quartOut", (t - at) / 0.25),
            _ => 1.0,
        };
        let (dw, dh) = gfx.texture_size(dot);
        for (i, &d) in self.diffs.iter().enumerate() {
            let id = self.diff_ids[d].as_str();
            let (x, y) = (base_x + 30.0 * (i % 8) as f32 - 75.0, 170.0 + 30.0 * (i / 8) as f32);
            let night = id == "erect" || id == "nightmare";
            let colors = if night { DOT_NIGHT } else { DOT_NORMAL };
            let inactive = song.is_some_and(|s| s.variation(id).is_none());
            let (mut color, alpha) = if inactive {
                (hex(0x121212), 0.33)
            } else if i == self.diff {
                (hex(colors[1]), 1.0)
            } else if i == self.dot_prev && t - self.dot_changed_at < 0.5 {
                (lerp_color(hex(colors[1]), hex(colors[0]), ease_k("quartOut", (t - self.dot_changed_at) / 0.5)), 1.0)
            } else {
                (hex(colors[0]), 1.0)
            };
            // `important`: a new erect / nightmare chart pulses.
            let important = night && !inactive && song.is_some_and(|s| self.new_songs.contains(&format!("{}:{}:{id}", s.id, s.variation(id).unwrap_or("default"))));
            let pulse = self.dot_pulse.as_ref().filter(|_| important);
            if let Some((a, an)) = pulse {
                let len = an.frames.len().max(1);
                let k = ((t * 12.0) as usize + (len * 8 - 2 * i) ) % len;
                let pair = if i == self.diff { (colors[3], colors[1]) } else { (colors[2], colors[0]) };
                color = lerp_color(hex(pair.0), hex(pair.1), k as f32 / len as f32);
                let f = an.frames[k];
                let fr = &a.frames[f];
                let px = x + dw / 2.0 - fr.frame_w / 2.0;
                let py = y + dh / 2.0 - fr.frame_h / 2.0;
                a.draw(gfx, f, px, py, 1.0, [color[0], color[1], color[2], out]);
            }
            gfx.sprite(dot, x, y, 1.0, [color[0], color[1], color[2], alpha * fade * out]);
        }
    }

    /// The y offset of `exitMoversCharSel` items moving by `-amount`.
    fn char_select_y(&self, amount: f32) -> f32 {
        let t = self.time;
        if let Some(at) = self.to_char_select_at {
            return -amount * ease_k("backIn", (t - at) / 0.8);
        }
        if self.from_char_select {
            return -amount * (1.0 - ease_k("expoOut", t / (0.8 * 1.2)));
        }
        0.0
    }

    /// The transition gradient and fade for character select, drawn last.
    fn draw_char_select_fade(&self, gfx: &mut Gfx) {
        let t = self.time;
        let (fade, grad_y) = if let Some(at) = self.to_char_select_at {
            let e = t - at;
            (1.0 - ease_k("quadIn", e / 0.8), 720.0 - 720.0 * ease_k("backIn", e / 0.8))
        } else if self.from_char_select {
            // enterFromCharSel: the gradient starts over the screen and slides down.
            (ease_k("quadIn", t / 0.8), 720.0 * ease_k("expoOut", t / 1.8))
        } else {
            return;
        };
        if let Some(g) = self.gradient {
            if grad_y > -720.0 && grad_y < VIEW_H {
                gfx.quad_uv(g, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], [[0.0, grad_y], [VIEW_W, grad_y], [VIEW_W, grad_y + 720.0], [0.0, grad_y + 720.0]], WHITE);
            }
        }
        if fade < 1.0 {
            gfx.set_blend(crate::gfx::Blend::Multiply);
            gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [fade * fade, fade * fade, fade, 1.0]);
            gfx.set_blend(crate::gfx::Blend::Normal);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_capsule(&self, gfx: &mut Gfx, fonts: &Fonts, c: &Capsule, idx: usize, selected: bool, jump: f32, exit_x: f32, dy: f32) {
        let (x, y) = (c.x + exit_x, c.y + dy);
        // Jump-in wobble: 7 frames of x/y squash at 24 fps.
        let k = ((jump.max(0.0) * 24.0) as usize).min(X_FRAMES.len() - 1);
        let xf = X_FRAMES[k];
        let (sx, sy) = (xf * REAL_SCALED, REAL_SCALED / xf);
        let anim = if selected { &self.capsule_sel } else { &self.capsule_unsel };
        if let Some(f) = anim.frame_at(self.time, 24.0, true) {
            let off = if selected { 0.0 } else { 5.0 };
            let m = Affine::translate(x + off + CAPSULE_W / 2.0, y + CAPSULE_H / 2.0)
                .then(&Affine::scale(sx, sy))
                .then(&Affine::translate(-CAPSULE_W / 2.0, -CAPSULE_H / 2.0));
            self.capsule.draw_xf(gfx, f, &m, false, WHITE);
        }

        let name = match c.song {
            Some(s) => self.songs[s].name.as_str(),
            None => "Random",
        };
        let (tx, ty) = (x + CAPSULE_W * 0.26, y + 45.0);
        let alpha = if selected { 1.0 } else { 0.6 };
        match &fonts.five_by_seven {
            Some(f) => {
                // CapsuleText: 5by7 at 32 px, white with a glow; `textAppear` squashes it in.
                let since = jump - SHOW_AFTER;
                let (sx, sy) = if since < 1.0 / 24.0 {
                    (1.7, 0.2)
                } else if since < 3.0 / 24.0 {
                    (0.4, 1.4)
                } else {
                    (1.0, 1.0)
                };
                let size = 32.0;
                let w = f.width(gfx, name, size) + 4.0;
                let h = size * 1.2;
                // checkClipWidth: names wider than the capsule are clipped, and the
                // selected one scrolls to its end and back (initMove).
                let clip = self.clip_width(c);
                let too_long = w > clip;
                let scroll = if too_long && selected { capsule_scroll(self.time - self.selected_at, w - clip) } else { 0.0 };
                let (ox, oy) = (tx + w * (1.0 - sx) / 2.0 - scroll, ty + h * (1.0 - sy) / 2.0);
                if too_long {
                    gfx.mask(MaskOp::Begin);
                    gfx.rect(tx, ty - 20.0, clip, h + 40.0, WHITE);
                    gfx.mask(MaskOp::Content);
                }
                // A faint halo outside the strokes; the letters themselves stay white.
                let glow = if selected { 0.12 } else { 0.05 };
                for r in [4.0f32, 3.0] {
                    for k in 0..8 {
                        let a = k as f32 * std::f32::consts::FRAC_PI_4;
                        f.draw_scaled(gfx, name, ox + r * a.cos(), oy + r * a.sin(), size, sx, sy, [self.glow[0], self.glow[1], self.glow[2], glow]);
                    }
                }
                f.draw_scaled(gfx, name, ox, oy, size, sx, sy, [1.0, 1.0, 1.0, alpha]);
                if too_long {
                    gfx.mask(MaskOp::End);
                    gfx.rect(tx, ty - 20.0, clip, h + 40.0, WHITE);
                    gfx.mask(MaskOp::Done);
                }
            }
            None => {
                let ts = 0.5;
                if selected {
                    for (dx, dy) in [(-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0)] {
                        fonts.default.draw(gfx, name, tx + dx, ty + dy, ts, fill([self.glow[0], self.glow[1], self.glow[2], 0.45]));
                    }
                }
                fonts.default.draw(gfx, name, tx, ty, ts, fill([1.0, 1.0, 1.0, alpha]));
            }
        }

        // BPM and difficulty rating.
        let Some(s) = c.song else { return };
        let song = &self.songs[s];
        if let Some(Some(icon)) = song.opponent(self.diff_id()).and_then(|o| self.icons.get(o)) {
            let confirm = self.confirm_at.filter(|_| selected).map(|at| self.time - at);
            icon.draw(gfx, x + 160.0, y + 35.0, self.time, confirm);
        }
        let gray = if selected { WHITE } else { [0.55, 0.55, 0.55, 1.0] };
        let (bw, bh) = gfx.texture_size(self.bpm_text);
        gfx.image(self.bpm_text, [0.0, 0.0, bw, bh], x + 144.0 + bw * 0.05, y + 87.0 + bh * 0.05, bw * 0.9, bh * 0.9, gray);
        let (dw, dh) = gfx.texture_size(self.diff_text);
        gfx.image(self.diff_text, [0.0, 0.0, dw, dh], x + 414.0 + dw * 0.05, y + 87.0 + dh * 0.05, dw * 0.9, dh * 0.9, gray);

        let bpm = song.bpm.round().max(0.0) as i64;
        let shift = if bpm / 100 == 1 { 186.0 } else { 191.0 };
        let digits = [if bpm < 100 { 0 } else { (bpm / 100) % 10 }, if bpm < 10 { 0 } else { (bpm / 10) % 10 }, bpm % 10];
        let mut temp = 0.0;
        for (i, d) in digits.iter().enumerate() {
            if i == 1 && bpm >= 10 && *d == 1 {
                temp = -4.0;
            }
            if i == 2 && *d == 1 {
                temp -= 4.0;
            }
            self.small_nums.draw(gfx, *d as usize, 99.0, x + shift + i as f32 * 11.0 + temp, y + 88.5, 0.9);
        }
        let rating = song.ratings.get(self.diff_id()).copied().unwrap_or(0).max(0) as usize;
        let rd = [if rating < 10 { 0 } else { rating / 10 }, rating % 10];
        for (i, d) in rd.iter().enumerate() {
            self.big_nums.draw(gfx, *d, 99.0, x + 466.0 + i as f32 * 30.0, y + 32.0, 0.9);
        }
        self.draw_capsule_icons(gfx, c, idx, selected, x, y);
    }

    /// The rank badge (and its sparkle), the favourite heart and the NEW badge.
    fn draw_capsule_icons(&self, gfx: &mut Gfx, c: &Capsule, idx: usize, selected: bool, x: f32, y: f32) {
        let t = self.time;
        let rank_e = self.rank_anim.as_ref().filter(|r| r.capsule == idx).map(|r| t - r.at);
        gfx.set_blend(crate::gfx::Blend::Add);
        if let (Some(rank), Some(badges)) = (c.rank, &self.badges) {
            let an = badges.prefix(rank_badge_prefix(rank));
            // rankDisplayNew: the new badge drops in from 20x over 0.1 s.
            let mut scale = 0.9;
            if let Some(e) = rank_e {
                if (0.5..0.6).contains(&e) {
                    scale = 20.0 + (0.9 - 20.0) * (e - 0.5) / 0.1;
                    // The old badge stays until the new one lands.
                    if let Some(old) = self.rank_anim.as_ref().and_then(|r| r.from.old_rank) {
                        let oan = badges.prefix(rank_badge_prefix(old));
                        if let Some(&f) = oan.frames.last() {
                            // fakeRanking and fakeBlurredRanking.
                            for _ in 0..2 {
                                badges.draw(gfx, f, x + 420.0, y + 41.0, 0.9, WHITE);
                            }
                        }
                    }
                }
            }
            if let Some(f) = an.frame_at(t - c.rank_at, 24.0, false) {
                let fr = &badges.frames[f];
                let col = if selected { WHITE } else { [0.667, 0.667, 0.667, 0.7] };
                let (cx, cy) = (x + 420.0 + fr.frame_w * 0.45, y + 41.0 + fr.frame_h * 0.45);
                let m = Affine::translate(cx, cy).then(&Affine::scale(scale, scale)).then(&Affine::translate(-fr.frame_w / 2.0, -fr.frame_h / 2.0));
                badges.draw_xf(gfx, f, &m, false, col);
                // blurredRanking: the same badge again, always at full brightness.
                badges.draw_xf(gfx, f, &m, false, WHITE);
            }
            // The perfect gold sparkle (hidden while the rank animation plays).
            if let (Some((a, an)), Some((at, dx, dy, _)), None) = (&self.sparkle, c.sparkle, rank_e.filter(|&e| e < 2.2)) {
                if rank == ScoringRank::PerfectGold {
                    if let Some(f) = an.frame_at(t - at, 24.0, false) {
                        let fr = &a.frames[f];
                        let (sx, sy) = (x + 420.0 + dx, y + 41.0 + dy);
                        let m = Affine::translate(sx + fr.frame_w / 2.0, sy + fr.frame_h / 2.0).then(&Affine::scale(0.8, 0.8)).then(&Affine::translate(-fr.frame_w / 2.0, -fr.frame_h / 2.0));
                        a.draw_xf(gfx, f, &m, false, [1.0, 1.0, 1.0, 0.7]);
                    }
                }
            }
        }
        // favIcon: 50x50, further left when there's a badge.
        if let (Some((at, reverse)), Some((a, an))) = (c.heart, &self.fav_heart) {
            let n = an.frames.len();
            let k = ((t - at).max(0.0) * 24.0) as usize;
            let i = if reverse { 9usize.min(n.saturating_sub(1)).saturating_sub(k) } else { k.min(n.saturating_sub(1)) };
            if let Some(&f) = an.frames.get(i) {
                let first = &a.frames[an.frames[0]];
                let (fw, fh) = (first.frame_w, first.frame_h);
                let hx = x + if c.rank.is_some() { 370.0 } else { 405.0 };
                let m = Affine::translate(hx + fw / 2.0, y + 40.0 + fh / 2.0).then(&Affine::scale(50.0 / fw, 50.0 / fh)).then(&Affine::translate(-fw / 2.0, -fh / 2.0));
                // favIconBlurred (only on the selected capsule), then favIcon.
                if selected {
                    a.draw_xf(gfx, f, &m, false, WHITE);
                }
                a.draw_xf(gfx, f, &m, false, [1.0, 1.0, 1.0, if selected { 1.0 } else { 0.6 }]);
            }
        }
        gfx.set_blend(crate::gfx::Blend::Normal);
        // newText: loops, each capsule starting on its own frame.
        if let (true, Some((a, an))) = (c.is_new, &self.new_text) {
            let n = an.frames.len();
            if n > 0 {
                let f = an.frames[(c.new_frame + (t * 24.0) as usize) % n];
                let fr = &a.frames[f];
                let m = Affine::translate(x + 454.0 + fr.frame_w / 2.0, y + 9.0 + fr.frame_h / 2.0).then(&Affine::scale(0.9, 0.9)).then(&Affine::translate(-fr.frame_w / 2.0, -fr.frame_h / 2.0));
                a.draw_xf(gfx, f, &m, false, WHITE);
            }
        }
    }
}

fn hex(c: u32) -> Color {
    [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0, 1.0]
}

fn lerp_color(a: Color, b: Color, k: f32) -> Color {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k, 1.0]
}

fn ease_k(name: &str, t: f32) -> f32 {
    funkin_core::camera::ease(name, t.clamp(0.0, 1.0) as f64) as f32
}

/// `AngleMask` (endPosition.x = 90 texels): hide everything left of the line
/// from the texture's top-left to (90, bottom).
#[allow(clippy::too_many_arguments)]
/// `CapsuleText.clipWidth` with no rank or favourite icon.
const CLIP_WIDTH: f32 = 290.0;

/// `CapsuleText.moveTextRight` / `moveTextLeft`: after 0.6 s, 2 s to the end
/// (sineInOut), 0.3 s pause, 2 s back, 0.3 s pause, repeat.
fn capsule_scroll(e: f32, dist: f32) -> f32 {
    let e = e - 0.6;
    if e <= 0.0 {
        return 0.0;
    }
    let k = e % 4.6;
    let ease = |x: f32| ease_k("sineInOut", x);
    match k {
        k if k < 2.0 => dist * ease(k / 2.0),
        k if k < 2.3 => dist,
        k if k < 4.3 => dist * (1.0 - ease((k - 2.3) / 2.0)),
        _ => 0.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_angle_masked(gfx: &mut Gfx, tex: TexId, cut: f32, x: f32, y: f32, w: f32, h: f32, color: Color) {
    let dst = [[x, y], [x + w, y], [x + w, y + h], [x + w * cut, y + h]];
    gfx.quad_uv(tex, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [cut, 1.0]], dst, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs real assets: `RUSTED_MIC_TEST_ASSETS=<assets folder> cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn songs_per_character() {
        let Some(root) = std::env::var_os("RUSTED_MIC_TEST_ASSETS") else { return };
        let root = std::path::PathBuf::from(root);
        let assets = Assets::new(root.clone());
        let players = Players::load(&assets);
        assert!(players.unlocked_count() >= 2);
        let registry = SongRegistry::new(&root);
        for c in ["bf", "pico"] {
            let songs = list_songs(&registry, &players, c);
            let names: Vec<String> = songs.iter().map(|s| format!("{}{:?}", s.id, s.charts)).collect();
            println!("{c}: {} songs: {}", songs.len(), names.join(", "));
            assert!(!songs.is_empty());
        }
    }
}
