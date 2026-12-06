//! Port of `GameOverSubState`: the player's death animation on black, the
//! blue-balled sound, the game over music (`gameOverStart` → `gameOver` loop →
//! `gameOverEnd`), death quotes, and the retry confirm. What's particular to a
//! character (Nene's knife toss, Pico's timings, the quotes, the music
//! suffixes) comes from its script, through [`Req`]s that the play scene runs
//! and `GameOverSubState.instance` calls it feeds back in.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use crate::assets::Assets;
use crate::audio::{Audio, Pcm, Track};
use crate::gfx::{Gfx, VIEW_H, VIEW_W};
use crate::menus::smooth_lerp;
use crate::world::{CharType, World};

/// `Constants.DEFAULT_CAMERA_FOLLOW_RATE / 2`.
const FOLLOW_RATE: f64 = 0.04 / 2.0;
const CAMERA_ZOOM_DURATION: f32 = 0.5;

/// What the game over screen wants next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeathAction {
    None,
    /// The confirm fade is done: restart the song, fading in (in 10 steps if `pixel`).
    Retry { pixel: bool },
}

/// What the game over asks of the player character (through its script).
#[derive(Debug, Clone, PartialEq)]
pub enum Req {
    /// `boyfriend.playAnimation(name, restart, ignoreOther)`.
    Play(String, bool, bool),
    /// `playDeathQuote()`: needs `boyfriend.getDeathQuote()`.
    Quote,
}

/// State scripts read and write (`GameOverSubState.instance.mustNotExit`, ...).
#[derive(Debug, Clone, Copy, Default)]
pub struct DeathCtl {
    pub must_not_exit: bool,
    pub has_played_quote: bool,
    pub is_ending: bool,
}

/// The parts of `GameOverSubState` a character and its script decide.
#[derive(Debug, Clone, Default)]
pub struct DeathCfg {
    pub music_suffix: String,
    pub blue_ball_suffix: String,
    pub anim_suffix: String,
    /// `getDeathCameraOffsets()` / `getDeathCameraZoom()` (None: the character data's).
    pub cam_offsets: Option<[f64; 2]>,
    pub cam_zoom: Option<f64>,
    /// `getDeathQuote() != null`.
    pub has_quote: bool,
}

struct DeathMusic {
    track: Arc<Track>,
    id: u64,
    len_ms: f64,
    looped: bool,
    /// `gameOverStart`: when it ends, the loop starts.
    starting: bool,
    /// `fadeIn(duration, from, to)`: (from, to, start, duration).
    fade: Option<(f32, f32, Instant, f32)>,
}

impl DeathMusic {
    fn playing(&self, audio: &Audio) -> bool {
        self.looped || !audio.started(self.id) || audio.song_time_at(Instant::now()) < self.len_ms
    }
}

pub struct GameOver {
    cfg: DeathCfg,
    level: Option<String>,
    started: bool,
    blueballed: bool,
    is_starting: bool,
    music: Option<DeathMusic>,
    /// The playing quote: (sfx id, when it started, its length in seconds).
    quote_playing: Option<(u64, Instant, f32)>,
    target_zoom: f64,
    stage_zoom: f64,
    /// The camera follow point (`cameraFollowPoint`).
    pub follow: [f64; 2],
    time: f32,
    want_confirm: bool,
    /// Confirmed at this time; the fade starts `fade_delay` later.
    confirmed: Option<(f32, f32)>,
}

/// `Paths.music` / `Paths.sound` with the current level: the level library,
/// then `shared`, then the default library.
fn find(assets: &Assets, level: Option<&str>, kind: &str, key: &str) -> Option<PathBuf> {
    let root = assets.root();
    level
        .into_iter()
        .chain(["shared", ""])
        .map(|l| if l.is_empty() { root.join(kind) } else { root.join(l).join(kind) }.join(format!("{key}.ogg")))
        .find(|p| funkin_core::vfs::exists(p))
}

impl GameOver {
    /// `create` + `setCameraTarget`.
    pub fn new(world: &mut World, cfg: DeathCfg) -> Self {
        let level = world.stage.directory.clone();
        let cam = &mut world.camera;
        cam.current_zoom = cam.zoom();
        cam.bop_multiplier = 1.0;
        cam.hud_zoom = 1.0;
        let stage_zoom = cam.stage_zoom;
        let mut target_zoom = stage_zoom;
        let mut follow = world.camera.follow_point;
        if let Some(bf) = world.chars[CharType::Bf as usize].as_mut() {
            // `boyfriend.canPlayOtherAnims = true`: e.g. Pico's can-hit pose can't hold off the death.
            bf.actor.unlock();
            // `death_focus` already has the data's death offsets in it.
            let data = bf.death.camera_offsets;
            let o = cfg.cam_offsets.unwrap_or(data);
            follow = [bf.death_focus[0] - data[0] + o[0], bf.death_focus[1] - data[1] + o[1]];
            target_zoom *= cfg.cam_zoom.unwrap_or(bf.death.camera_zoom);
            world.camera.focus(follow[0], follow[1], None, "");
        }
        Self {
            cfg,
            level,
            started: false,
            blueballed: false,
            is_starting: true,
            music: None,
            quote_playing: None,
            target_zoom,
            stage_zoom,
            follow,
            time: 0.0,
            want_confirm: false,
            confirmed: None,
        }
    }

    /// `resolveMusicPath`: strip `-suffix` parts until a track exists.
    fn music_path(&self, assets: &Assets, ending: bool) -> Option<PathBuf> {
        let base = format!(
            "gameplay/gameover/gameOver{}",
            if ending { "End" } else if self.is_starting { "Start" } else { "" }
        );
        let mut suffix = self.cfg.music_suffix.clone();
        loop {
            if let Some(p) = find(assets, self.level.as_deref(), "music", &format!("{base}{suffix}")) {
                return Some(p);
            }
            if suffix.is_empty() {
                return None;
            }
            suffix = match suffix.rfind('-') {
                Some(i) => suffix[..i].to_owned(),
                None => String::new(),
            };
        }
    }

    /// `startDeathMusic(startingVolume, force)`.
    pub fn start_music(&mut self, audio: &Audio, assets: &Assets, volume: f32, force: bool, ending: bool) {
        let mut path = self.music_path(assets, ending);
        let mut starting = false;
        if self.is_starting && !ending {
            if path.is_none() {
                self.is_starting = false;
                path = self.music_path(assets, ending);
            } else {
                starting = true;
            }
        }
        let Some(path) = path else {
            log::warn!("game over music not found");
            return;
        };
        if self.music.as_ref().is_some_and(|m| m.playing(audio)) && !force {
            return;
        }
        let pcm = match Pcm::load_ogg(&path) {
            Ok(p) => p,
            Err(e) => {
                log::warn!("game over music: {e}");
                return;
            }
        };
        let track = Track::new(pcm);
        track.set_volume(volume);
        let len_ms = track.pcm.duration_ms();
        let looped = !(ending || starting);
        let id = if looped { audio.play_looped(vec![track.clone()], 0.0, 0.0, len_ms) } else { audio.play(vec![track.clone()], 0.0) };
        self.music = Some(DeathMusic { track, id, len_ms, looped, starting, fade: None });
    }

    /// `playBlueBalledSFX`.
    pub fn blue_balled(&mut self, audio: &Audio, assets: &Assets) {
        self.blueballed = true;
        let key = format!("gameplay/gameover/fnf_loss_sfx{}", self.cfg.blue_ball_suffix);
        match find(assets, self.level.as_deref(), "sounds", &key).and_then(|p| Pcm::load_ogg(&p).ok()) {
            Some(p) => audio.play_sfx(Arc::new(p), 1.0),
            None => log::warn!("missing blue ball sound effect: {key}"),
        }
    }

    fn stop_quote(&mut self, audio: &Audio) {
        if let Some((id, ..)) = self.quote_playing.take() {
            audio.stop_sfx(id);
        }
    }

    /// `playDeathQuote` with the sound `getDeathQuote()` gave.
    pub fn play_quote(&mut self, audio: &Audio, assets: &Assets, ctl: &DeathCtl, quote: Arc<Pcm>, reqs: &mut Vec<Req>) {
        if ctl.is_ending {
            return;
        }
        self.stop_quote(audio);
        // The music starts quietly under it.
        self.start_music(audio, assets, 0.2, false, false);
        reqs.push(Req::Play(format!("deathLoop{}", self.cfg.anim_suffix), false, false));
        let len = quote.duration_ms() as f32 / 1000.0;
        self.quote_playing = Some((audio.play_sfx_tracked(quote, 1.0), Instant::now(), len));
    }

    /// `GameOverSubState.instance.resetCameraZoom()`.
    pub fn reset_zoom(&self, world: &mut World) {
        world.camera.current_zoom = self.stage_zoom;
    }

    /// Accept: `confirmDeath` on the next update.
    pub fn confirm(&mut self) {
        self.want_confirm = true;
    }

    /// Back: `goBack` (only once the blue-balled sound has played).
    pub fn can_go_back(&self, ctl: &DeathCtl) -> bool {
        self.blueballed && !ctl.is_ending && !ctl.must_not_exit
    }

    /// Leaving for the menu: stop the music and any quote.
    pub fn stop(&mut self, audio: &Audio) {
        self.blueballed = false;
        self.stop_quote(audio);
        if self.music.take().is_some() {
            audio.stop();
        }
    }

    fn pixel(&self) -> bool {
        self.cfg.music_suffix.contains("-pixel")
    }

    /// `update`. `added`: sprites a script put on the game over screen.
    pub fn update(&mut self, dt: f32, world: &mut World, audio: &Audio, assets: &Assets, ctl: &mut DeathCtl, added: &[u64], reqs: &mut Vec<Req>) -> DeathAction {
        self.time += dt;
        let suffix = self.cfg.anim_suffix.clone();
        let has_bf = world.chars[CharType::Bf as usize].is_some();
        if !self.started {
            self.started = true;
            let bf = world.chars[CharType::Bf as usize].as_ref();
            let has = |n: &str| bf.is_some_and(|b| b.actor.has_anim(n));
            if !has_bf {
                self.blue_balled(audio, assets);
            } else if has("fakeoutDeath") && crate::menus::random() < 1.0 / 4096.0 {
                // The fakeout's script plays the real death after.
                reqs.push(Req::Play("fakeoutDeath".into(), true, false));
            } else {
                // ignoreOther is off so the death can be confirmed straight away.
                reqs.push(Req::Play(format!("firstDeath{suffix}"), true, false));
                self.blue_balled(audio, assets);
                if !has(&format!("firstDeath{suffix}")) {
                    // Nothing to wait for.
                    self.start_music(audio, assets, 1.0, false, false);
                }
            }
        }

        // The camera: follow the point, zoom to the death zoom.
        let cam = &mut world.camera;
        cam.follow_point = self.follow;
        cam.update_follow(dt as f64, FOLLOW_RATE);
        cam.current_zoom = smooth_lerp(cam.current_zoom as f32, self.target_zoom as f32, dt, CAMERA_ZOOM_DURATION) as f64;

        if std::mem::take(&mut self.want_confirm) && self.blueballed && !ctl.must_not_exit && !ctl.is_ending {
            self.blueballed = false;
            ctl.is_ending = true;
            ctl.has_played_quote = true;
            self.stop_quote(audio);
            self.start_music(audio, assets, 1.0, true, true);
            if has_bf {
                reqs.push(Req::Play(format!("deathConfirm{suffix}"), true, false));
            }
            let len = self.music.as_ref().map(|m| m.len_ms).unwrap_or(0.0);
            self.confirmed = Some((self.time, (len / 7000.0) as f32));
        }

        let (cur, finished) = match world.chars[CharType::Bf as usize].as_ref() {
            Some(b) => (b.actor.current().to_owned(), b.actor.finished()),
            None => (String::new(), false),
        };
        // The music: the start jingle hands over to the loop; fades.
        if let Some(m) = &mut self.music {
            if let Some((from, to, at, dur)) = m.fade {
                let k = (at.elapsed().as_secs_f32() / dur).min(1.0);
                m.track.set_volume(from + (to - from) * k);
                if k >= 1.0 {
                    m.fade = None;
                }
            }
        }
        let music_playing = self.music.as_ref().is_some_and(|m| m.playing(audio));
        if !music_playing && self.music.as_ref().is_some_and(|m| m.starting) && !ctl.is_ending {
            self.is_starting = false;
            self.start_music(audio, assets, 1.0, true, false);
        } else if !music_playing && has_bf && !ctl.is_ending {
            // Music hasn't started yet: wait for the first death animation.
            let first_done = cur.starts_with("firstDeath") && finished;
            if self.cfg.has_quote {
                if first_done && !ctl.has_played_quote {
                    ctl.has_played_quote = true;
                    reqs.push(Req::Quote);
                }
            } else if first_done {
                self.start_music(audio, assets, 1.0, false, false);
                reqs.push(Req::Play(format!("deathLoop{suffix}"), false, false));
            }
        }
        // The quote ended: the music comes back up.
        if let Some((_, at, len)) = self.quote_playing {
            if at.elapsed().as_secs_f32() >= len {
                self.quote_playing = None;
                if let (false, Some(m)) = (ctl.is_ending, &mut self.music) {
                    m.fade = Some((0.2, 1.0, Instant::now(), 4.0));
                }
            }
        }

        if let Some(bf) = world.char_mut(CharType::Bf) {
            bf.actor.update(dt);
        }
        for &id in added {
            if let Some(p) = world.props.get_mut(id as usize) {
                p.update(dt);
            }
        }

        // After the confirm: wait, fade to black over 2 s, then retry.
        if let Some((at, delay)) = self.confirmed {
            if self.time - at >= delay + 2.0 {
                return DeathAction::Retry { pixel: self.pixel() };
            }
        }
        DeathAction::None
    }

    /// Black, the player and what scripts added, by `zIndex`.
    pub fn draw(&self, gfx: &mut Gfx, world: &World, added: &[u64]) {
        gfx.begin([0.0, 0.0, 0.0, 1.0]);
        let mut list: Vec<&crate::actor::Actor> = Vec::new();
        if let Some(bf) = &world.chars[CharType::Bf as usize] {
            list.push(&bf.actor);
        }
        for &id in added {
            if let Some(p) = world.props.get(id as usize) {
                list.push(p);
            }
        }
        list.sort_by_key(|a| a.z_index);
        for a in list {
            a.draw(gfx, &world.camera);
        }
        if let Some((at, delay)) = self.confirmed {
            // FlxG.camera.fade(BLACK, 2), or RetroCameraFade's 10 steps for pixel styles.
            let k = ((self.time - at - delay) / 2.0).clamp(0.0, 1.0);
            let k = if self.pixel() { (k * 10.0).floor() / 10.0 } else { k };
            if k > 0.0 {
                gfx.rect(0.0, 0.0, VIEW_W, VIEW_H, [0.0, 0.0, 0.0, k]);
            }
        }
    }
}
