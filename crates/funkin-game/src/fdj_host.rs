//! The freeplay DJ as scripts see it: `BaseFreeplayDJ` /
//! `AnimateAtlasFreeplayDJ` behind a script class that extends one
//! (`freeplayDJ.scriptClass` in the player data, e.g. `BoyfriendFreeplayDJ`).
//!
//! Freeplay owns the DJ's drawing and timing; it copies the DJ's state in here
//! before calling the script and reads it back afterwards. The base-class
//! methods below are the engine's own (`onFinishAnim`, `onConfirm`,
//! `fistPump`, ...), so a script that doesn't override one gets V-Slice's.

use std::collections::HashMap;

use funkin_script::{HostRef, Interp, Value};

use super::{arg, Ctx};

/// The DJ itself (`this` past the script class).
pub(crate) const K_FDJ: u32 = 48;
/// `playableCharData`.
pub(crate) const K_FDJDATA: u32 = 49;
/// `animation` / `anim`.
pub(crate) const K_FDJANIM: u32 = 50;
/// Signals: 0 `onFrameChange`, 1 `onFinish`, 2 `onLoop`, 3 `onIntroDone`, 4 `onIdleEasterEgg`.
pub(crate) const K_FDJSIG: u32 = 51;
/// `library` (the texture atlas).
pub(crate) const K_FDJLIB: u32 = 52;
/// `FlxG.sound` (id 0) and `FlxG.sound.music` (id 1).
pub(crate) const K_FLXSOUND: u32 = 53;

/// The engine classes a scripted freeplay DJ can extend.
pub(crate) const DJ_BASES: [&str; 5] = ["BaseFreeplayDJ", "AnimateAtlasFreeplayDJ", "SparrowFreeplayDJ", "MultiSparrowFreeplayDJ", "PackerFreeplayDJ"];

#[derive(Default)]
pub struct FreeplayDjHost {
    /// `currentState` (a `FreeplayDJState` name).
    pub state: String,
    pub time_idling: f64,
    pub seen_egg: bool,
    pub egg_period: f64,
    pub cartoon_period: f64,
    pub character_id: String,
    pub x: f64,
    pub y: f64,
    /// Animation key (`intro`, `idle`, `cartoon`, ...) → its prefix (frame label).
    pub prefixes: Vec<(String, String)>,
    /// `fistPump` frames: intro start/end, loop start/end, then the bad ones.
    pub fist_pump: [i64; 8],
    /// The playing animation's prefix, frame, and whether it finished.
    pub cur_anim: String,
    pub cur_frame: i64,
    pub finished: bool,
    /// Symbol name → its frame labels (name, index, duration); "" is the main timeline.
    pub labels: HashMap<String, Vec<(String, u32, u32)>>,
    /// `PlayerRegistry.instance.hasNewCharacter()`.
    pub has_new_character: bool,
    /// `playFlashAnimation(prefix, ..., loop, frame)` since freeplay last looked.
    pub play: Option<(String, i64, bool)>,
    /// `onIntroDone.dispatch()` / `onIdleEasterEgg.dispatch()` / `onCharSelectComplete()`.
    pub intro_done: bool,
    pub char_select_done: bool,
    pub(crate) signals: [Vec<Value>; 5],
}

impl FreeplayDjHost {
    pub fn new() -> Self {
        Self { state: "Intro".into(), egg_period: 60.0, cartoon_period: 120.0, ..Default::default() }
    }

    pub fn prefix(&self, key: &str) -> Option<&str> {
        self.prefixes.iter().find(|(k, _)| k == key).map(|(_, p)| p.as_str())
    }

    /// The animation key a prefix belongs to.
    pub fn key_of(&self, prefix: &str) -> Option<&str> {
        self.prefixes.iter().find(|(_, p)| p == prefix).map(|(k, _)| k.as_str())
    }

    /// Callbacks on `animation.onFrameChange`.
    pub fn frame_listeners(&self) -> Vec<Value> {
        self.signals[0].clone()
    }

    /// Callbacks on `animation.onFinish` (1) / `onLoop` (2).
    pub fn finish_listeners(&self, looped: bool) -> Vec<Value> {
        self.signals[if looped { 2 } else { 1 }].clone()
    }

    fn play(&mut self, key: &str, frame: i64, looped: bool) {
        if let Some(p) = self.prefix(key).map(str::to_owned) {
            self.cur_anim = p.clone();
            self.cur_frame = frame;
            self.finished = false;
            self.play = Some((p, frame, looped));
        }
    }
}

fn label_obj(name: &str, index: u32, duration: u32) -> Value {
    Value::object(vec![("name", Value::str(name)), ("index", Value::Int(index as i64)), ("duration", Value::Int(duration as i64))])
}

impl Ctx<'_> {
    /// `signal.dispatch()` on one of the DJ's own signals.
    fn fdj_dispatch(&mut self, interp: &mut Interp, which: usize) -> Result<(), String> {
        match which {
            3 => self.state.fdj.intro_done = true,
            _ => {}
        }
        for cb in self.state.fdj.signals[which].clone() {
            interp.call(self, &cb, vec![])?;
        }
        Ok(())
    }

    pub(crate) fn fdj_get(&mut self, obj: HostRef, field: &str) -> Option<Value> {
        let d = &self.state.fdj;
        Some(match (obj.kind, field) {
            (K_FDJ, "currentState") => Value::str(&d.state),
            (K_FDJ, "timeIdling") => Value::Float(d.time_idling),
            (K_FDJ, "seenIdleEasterEgg") => Value::Bool(d.seen_egg),
            (K_FDJ, "IDLE_EGG_PERIOD") => Value::Float(d.egg_period),
            (K_FDJ, "IDLE_CARTOON_PERIOD") => Value::Float(d.cartoon_period),
            (K_FDJ, "characterId") => Value::str(&d.character_id),
            (K_FDJ, "x") => Value::Float(d.x),
            (K_FDJ, "y") => Value::Float(d.y),
            (K_FDJ, "visible" | "active" | "alive" | "exists") => Value::Bool(true),
            (K_FDJ, "alpha") => Value::Float(1.0),
            (K_FDJ, "applyStageMatrix") => Value::Bool(true),
            (K_FDJ, "playableCharData") => Value::Host(HostRef { kind: K_FDJDATA, id: 0 }),
            (K_FDJ, "animation" | "anim") => Value::Host(HostRef { kind: K_FDJANIM, id: 0 }),
            (K_FDJ, "library") => Value::Host(HostRef { kind: K_FDJLIB, id: 0 }),
            (K_FDJ, "onIntroDone") => Value::Host(HostRef { kind: K_FDJSIG, id: 3 }),
            (K_FDJ, "onIdleEasterEgg") => Value::Host(HostRef { kind: K_FDJSIG, id: 4 }),
            (K_FDJANIM, "onFrameChange") => Value::Host(HostRef { kind: K_FDJSIG, id: 0 }),
            (K_FDJANIM, "onFinish") => Value::Host(HostRef { kind: K_FDJSIG, id: 1 }),
            (K_FDJANIM, "onLoop") => Value::Host(HostRef { kind: K_FDJSIG, id: 2 }),
            (K_FDJANIM, "name") => Value::str(&d.cur_anim),
            (K_FDJANIM, "curFrame") => Value::Int(d.cur_frame),
            (K_FDJANIM, "finished") => Value::Bool(d.finished),
            (K_FDJANIM, "curAnim") => {
                if d.cur_anim.is_empty() {
                    Value::Null
                } else {
                    Value::object(vec![("name", Value::str(&d.cur_anim)), ("curFrame", Value::Int(d.cur_frame)), ("finished", Value::Bool(d.finished))])
                }
            }
            (K_FDJDATA, "useAnimatePosition") => Value::Bool(false),
            (K_FLXSOUND, "music") => Value::Host(HostRef { kind: K_FLXSOUND, id: 1 }),
            (K_FLXSOUND, "volume") => Value::Float(1.0),
            // `FlxG.sound.list`: script sounds already pause and stop with the game.
            (K_FLXSOUND, "list") => Value::Host(HostRef { kind: K_FLXSOUND, id: 2 }),
            // During a song, the music is the instrumental.
            (K_FLXSOUND, "length") if obj.id == 1 && self.state.song_length.is_some() => Value::Float(self.state.song_length.unwrap_or(0.0)),
            (K_FLXSOUND, "time") if obj.id == 1 && self.state.song_length.is_some() => Value::Float(self.state.song_pos.max(0.0)),
            (K_FLXSOUND, "playing") if obj.id == 1 && self.state.song_length.is_some() => Value::Bool(self.state.song_pos >= 0.0),
            _ => return None,
        })
    }

    pub(crate) fn fdj_set(&mut self, obj: HostRef, field: &str, v: &Value) -> bool {
        let d = &mut self.state.fdj;
        match (obj.kind, field) {
            (K_FDJ, "currentState") => d.state = v.to_string(),
            (K_FDJ, "timeIdling") => d.time_idling = v.f(),
            (K_FDJ, "seenIdleEasterEgg") => d.seen_egg = v.truthy(),
            (K_FDJ, "IDLE_EGG_PERIOD") => d.egg_period = v.f(),
            (K_FDJ, "IDLE_CARTOON_PERIOD") => d.cartoon_period = v.f(),
            (K_FDJ, "x") => d.x = v.f(),
            (K_FDJ, "y") => d.y = v.f(),
            (K_FDJANIM, "curFrame") => d.cur_frame = v.i(),
            _ => return false,
        }
        true
    }

    pub(crate) fn fdj_call(&mut self, interp: &mut Interp, obj: HostRef, method: &str, a: &[Value]) -> Result<Option<Value>, String> {
        let has_new = self.state.fdj.has_new_character;
        Ok(Some(match (obj.kind, method) {
            (K_FDJ, "playFlashAnimation") => {
                // (id, Force, Reverse, Loop, Frame)
                let d = &mut self.state.fdj;
                let (id, looped, frame) = (arg(a, 0).to_string(), arg(a, 3).truthy(), arg(a, 4).i());
                d.cur_anim = id.clone();
                d.cur_frame = frame;
                d.finished = false;
                d.play = Some((id, frame, looped));
                Value::Null
            }
            (K_FDJ, "getCurrentAnimation") => Value::str(&self.state.fdj.cur_anim),
            (K_FDJ, "hasAnimation") => {
                let p = arg(a, 0).to_string();
                Value::Bool(self.state.fdj.key_of(&p).is_some())
            }
            (K_FDJ, "getFrameLabel") => {
                // (label, timeline): the timeline is what `library.getSymbol(name).timeline` gave.
                let (label, tl) = (arg(a, 0).to_string(), arg(a, 1));
                let symbol = match &tl {
                    Value::Str(s) => s.to_string(),
                    Value::Null => String::new(),
                    v => v.field("name").map(|n| n.to_string()).unwrap_or_default(),
                };
                let d = &self.state.fdj;
                d.labels.get(&symbol).and_then(|l| l.iter().find(|(n, ..)| *n == label)).map(|(n, i, du)| label_obj(n, *i, *du)).unwrap_or(Value::Null)
            }
            (K_FDJ, "onCharSelectComplete") => {
                self.state.fdj.char_select_done = true;
                Value::Null
            }
            (K_FDJ, "onPlayerAction" | "resetAFKTimer") => {
                self.state.fdj.time_idling = 0.0;
                self.state.fdj.seen_egg = false;
                Value::Null
            }
            (K_FDJ, "getMusicPreviewMult") => Value::Float(1.0),
            (K_FDJ, "onConfirm") => {
                self.state.fdj.state = if has_new { "NewUnlock" } else { "Confirm" }.into();
                Value::Null
            }
            (K_FDJ, "toCharSelect") => {
                let d = &mut self.state.fdj;
                if d.prefix("charSelect").is_some() {
                    d.state = "CharSelect".into();
                    d.play("charSelect", 0, false);
                } else {
                    d.state = "Confirm".into();
                    d.char_select_done = true;
                }
                Value::Null
            }
            (K_FDJ, m @ ("fistPumpIntro" | "fistPump" | "fistPumpLossIntro" | "fistPumpLoss")) => {
                let d = &mut self.state.fdj;
                if has_new {
                    d.state = "NewUnlock".into();
                } else {
                    let intro = m.ends_with("Intro");
                    let loss = m.contains("Loss");
                    d.state = if intro { "FistPumpIntro" } else { "FistPump" }.into();
                    let start = d.fist_pump[(if loss { 4 } else { 0 }) + if intro { 0 } else { 2 }];
                    d.play(if loss { "loss" } else { "fistPump" }, start, false);
                }
                Value::Null
            }
            (K_FDJ, "onFinishAnim") => {
                // AnimateAtlasFreeplayDJ.onFinishAnim.
                let name = arg(a, 0).to_string();
                let key = self.state.fdj.key_of(&name).map(str::to_owned).unwrap_or_default();
                let d = &mut self.state.fdj;
                match key.as_str() {
                    "intro" => {
                        d.state = if has_new { "NewUnlock" } else { "Idle" }.into();
                        self.fdj_dispatch(interp, 3)?;
                    }
                    "idle" => {
                        if d.time_idling >= d.egg_period && !d.seen_egg {
                            d.state = "IdleEasterEgg".into();
                        } else if d.time_idling >= d.cartoon_period {
                            d.state = "Cartoon".into();
                        }
                    }
                    "fistPump" | "idleEasterEgg" | "loss" => d.state = "Idle".into(),
                    "charSelect" => d.char_select_done = true,
                    _ => {}
                }
                Value::Null
            }
            (K_FDJ, "update" | "draw" | "destroy" | "kill" | "revive" | "resetPosition" | "applyAnimationOffset" | "loadAnimations") => Value::Null,
            // IFreeplayScriptedClass / IScriptedClass hooks: nothing in the base class.
            (K_FDJ, m) if m.starts_with("on") => Value::Null,
            (K_FDJDATA, "getAnimationPrefix") => {
                let k = arg(a, 0).to_string();
                self.state.fdj.prefix(&k).map(Value::str).unwrap_or(Value::Null)
            }
            (K_FDJDATA, m) if m.starts_with("getFistPump") => {
                let names = [
                    "getFistPumpIntroStartFrame",
                    "getFistPumpIntroEndFrame",
                    "getFistPumpLoopStartFrame",
                    "getFistPumpLoopEndFrame",
                    "getFistPumpIntroBadStartFrame",
                    "getFistPumpIntroBadEndFrame",
                    "getFistPumpLoopBadStartFrame",
                    "getFistPumpLoopBadEndFrame",
                ];
                match names.iter().position(|n| *n == m) {
                    Some(i) => Value::Int(self.state.fdj.fist_pump[i]),
                    None => return Ok(None),
                }
            }
            (K_FDJDATA, "getGlobalOffsets") => Value::array(vec![Value::Float(0.0), Value::Float(0.0)]),
            (K_FDJDATA, "getAnimationOffsetsByPrefix") => Value::Null,
            (K_FDJDATA, "useApplyStageMatrix") => Value::Bool(true),
            (K_FDJLIB, "getSymbol") => {
                let n = arg(a, 0).to_string();
                if self.state.fdj.labels.contains_key(&n) {
                    Value::object(vec![("name", Value::str(&n)), ("timeline", Value::str(&n))])
                } else {
                    Value::Null
                }
            }
            (K_FDJANIM, "play") => {
                let (id, frame) = (arg(a, 0).to_string(), arg(a, 3).i());
                let d = &mut self.state.fdj;
                d.cur_anim = id.clone();
                d.cur_frame = frame;
                d.play = Some((id, frame, false));
                Value::Null
            }
            (K_FDJANIM, "getNameList") => Value::array(self.state.fdj.prefixes.iter().map(|(_, p)| Value::str(p)).collect()),
            (K_FDJANIM, "exists") => {
                let p = arg(a, 0).to_string();
                Value::Bool(self.state.fdj.key_of(&p).is_some())
            }
            (K_FDJSIG, "add" | "addOnce") => {
                let list = &mut self.state.fdj.signals[obj.id as usize % 5];
                list.push(arg(a, 0));
                Value::Null
            }
            (K_FDJSIG, "remove") => {
                let f = arg(a, 0);
                self.state.fdj.signals[obj.id as usize % 5].retain(|c| !super::same_value(c, &f));
                Value::Null
            }
            (K_FDJSIG, "removeAll") => {
                self.state.fdj.signals[obj.id as usize % 5].clear();
                Value::Null
            }
            (K_FDJSIG, "dispatch") => {
                self.fdj_dispatch(interp, obj.id as usize % 5)?;
                Value::Null
            }
            // `FlxG.sound.music.fadeOut(duration, to)` / `fadeIn(duration, from, to)`.
            (K_FLXSOUND, "fadeOut") if obj.id == 1 => {
                let dur = if a.is_empty() { 1.0 } else { arg(a, 0).f() };
                let to = if a.len() > 1 { arg(a, 1).f() } else { 0.0 };
                self.state.music_fade = Some((None, to as f32, dur as f32));
                Value::Null
            }
            (K_FLXSOUND, "fadeIn") if obj.id == 1 => {
                let dur = if a.is_empty() { 1.0 } else { arg(a, 0).f() };
                let from = if a.len() > 1 { arg(a, 1).f() } else { 0.0 };
                let to = if a.len() > 2 { arg(a, 2).f() } else { 1.0 };
                self.state.music_fade = Some((Some(from as f32), to as f32, dur as f32));
                Value::Null
            }
            (K_FLXSOUND, _) => Value::Null,
            _ => return Ok(None),
        }))
    }
}
