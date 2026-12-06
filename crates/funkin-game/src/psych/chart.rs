//! Psych Engine charts (`data/<song>/<song>[-<difficulty>].json`, plus an
//! optional `events.json`) into V-Slice song metadata and chart data.
//!
//! Both chart layouts are read: the old one (`{"song": {...}}`, lanes 0-3
//! belong to whoever the section is on, `mustHitSection`) and Psych 1.0's
//! (`"format": "psych_v1..."` at the top level, lanes 0-3 always the player).

use std::collections::HashMap;

use funkin_core::song::{SongChartData, SongEventData, SongMetadata, SongNoteData, SongTimeChange};
use serde_json::{json, Value};

/// A number that Psych may have written as a string.
pub(crate) fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

pub(crate) fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// One `notes` section (`SwagSection`).
#[derive(Debug, Clone)]
struct Section {
    beats: f64,
    must_hit: bool,
    gf: bool,
    alt: bool,
    /// `changeBPM` with its `bpm`.
    bpm: Option<f64>,
    notes: Vec<Value>,
}

/// A parsed Psych chart (`SwagSong`).
#[derive(Debug, Clone)]
pub struct PsychChart {
    pub name: String,
    pub player1: Option<String>,
    pub player2: Option<String>,
    pub gf: Option<String>,
    pub stage: Option<String>,
    pub bpm: f64,
    pub speed: f64,
    pub needs_voices: bool,
    pub artist: Option<String>,
    pub charter: Option<String>,
    /// Psych 1.0 lanes: 0-3 the player, 4-7 the opponent, whatever the section.
    absolute_lanes: bool,
    sections: Vec<Section>,
    /// (time, name, value 1, value 2).
    pub events: Vec<(f64, String, String, String)>,
}

/// Read a chart file (or `events.json`, which has only events).
pub fn parse(input: &str) -> Result<PsychChart, String> {
    let input = input.trim_start_matches('\u{feff}');
    let root: Value = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let s = match root.get("song") {
        Some(inner @ Value::Object(_)) => inner,
        _ => &root,
    };
    let opt = |k: &str| s.get(k).map(text).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty() && t != "null");
    let absolute_lanes = s.get("format").and_then(Value::as_str).is_some_and(|f| f.starts_with("psych_v1"));
    let mut sections = vec![];
    for sec in s.get("notes").and_then(Value::as_array).into_iter().flatten() {
        let beats = sec.get("sectionBeats").and_then(num).or_else(|| sec.get("lengthInSteps").and_then(num).map(|st| st / 4.0)).filter(|b| *b > 0.0).unwrap_or(4.0);
        let flag = |k: &str| sec.get(k).and_then(Value::as_bool).unwrap_or(false);
        let bpm = if flag("changeBPM") { sec.get("bpm").and_then(num).filter(|b| *b > 0.0) } else { None };
        let notes = sec.get("sectionNotes").and_then(Value::as_array).cloned().unwrap_or_default();
        sections.push(Section { beats, must_hit: flag("mustHitSection"), gf: flag("gfSection"), alt: flag("altAnim"), bpm, notes });
    }
    let mut events = vec![];
    for e in s.get("events").and_then(Value::as_array).into_iter().flatten() {
        let Some(t) = e.get(0).and_then(num) else { continue };
        for sub in e.get(1).and_then(Value::as_array).into_iter().flatten() {
            let get = |i: usize| sub.get(i).map(text).unwrap_or_default();
            events.push((t, get(0), get(1), get(2)));
        }
    }
    // Old charts keep events as notes on lane -1: [time, -1, name, v1, v2].
    for sec in &sections {
        for n in &sec.notes {
            if n.get(1).and_then(num).is_some_and(|d| d < 0.0) {
                let get = |i: usize| n.get(i).map(text).unwrap_or_default();
                events.push((n.get(0).and_then(num).unwrap_or(0.0), get(2), get(3), get(4)));
            }
        }
    }
    Ok(PsychChart {
        name: opt("song").unwrap_or_default(),
        player1: opt("player1"),
        player2: opt("player2"),
        gf: opt("gfVersion").or_else(|| opt("player3")),
        stage: opt("stage"),
        bpm: s.get("bpm").and_then(num).filter(|b| *b > 0.0).unwrap_or(100.0),
        speed: s.get("speed").and_then(num).filter(|v| *v > 0.0).unwrap_or(1.0),
        needs_voices: s.get("needsVoices").and_then(Value::as_bool).unwrap_or(true),
        artist: opt("artist").filter(|a| a != "Unknown"),
        charter: opt("charter").filter(|a| a != "Unknown"),
        absolute_lanes,
        sections,
        events,
    })
}

impl PsychChart {
    /// Each section's start time (`Conductor.mapBPMChanges`) and the BPM in it.
    fn section_times(&self) -> Vec<(f64, f64)> {
        let mut out = Vec::with_capacity(self.sections.len());
        let (mut t, mut bpm) = (0.0, self.bpm);
        for s in &self.sections {
            if let Some(b) = s.bpm {
                bpm = b;
            }
            out.push((t, bpm));
            t += s.beats * 60_000.0 / bpm;
        }
        out
    }

    /// `rebuildTimeChanges`: the song BPM, then each section's `changeBPM`.
    pub fn time_changes(&self) -> Vec<SongTimeChange> {
        let mut out = vec![SongTimeChange::new(0.0, self.bpm)];
        for ((t, bpm), s) in self.section_times().into_iter().zip(&self.sections) {
            if s.bpm.is_some() && out.last().is_some_and(|l| l.bpm != bpm) {
                if t <= 0.0 {
                    out[0].bpm = bpm;
                } else {
                    out.push(SongTimeChange::new(t, bpm));
                }
            }
        }
        out
    }

    /// The playable notes, in V-Slice lanes (0-3 player, 4-7 opponent).
    /// `stats` counts what was dropped or changed, by note type.
    pub fn notes(&self, stats: &mut HashMap<String, usize>) -> Vec<SongNoteData> {
        let mut out = vec![];
        for s in &self.sections {
            for n in &s.notes {
                let (Some(time), Some(data)) = (n.get(0).and_then(num), n.get(1).and_then(num)) else { continue };
                if data < 0.0 {
                    continue;
                }
                let mut d = data as i32 % 8;
                if !self.absolute_lanes && !s.must_hit {
                    d = (d + 4) % 8;
                }
                let length = n.get(2).and_then(num).unwrap_or(0.0).max(0.0);
                // Note type: a name (Psych 0.5+), or old charts' `true` for an alt animation.
                let ty = match n.get(3) {
                    Some(Value::String(t)) => t.trim().to_owned(),
                    Some(Value::Bool(true)) => "Alt Animation".to_owned(),
                    _ => String::new(),
                };
                let opponent = d >= 4;
                let kind = match ty.as_str() {
                    "" if s.alt && opponent => Some("alt".to_owned()),
                    "" => None,
                    // A note to avoid: the converted chart has no way to say so yet.
                    "Hurt Note" => {
                        *stats.entry(ty).or_default() += 1;
                        continue;
                    }
                    "Alt Animation" => Some("alt".to_owned()),
                    other => {
                        *stats.entry(other.to_owned()).or_default() += 1;
                        Some(other.to_owned())
                    }
                };
                out.push(SongNoteData { time, data: d, length, kind, params: vec![] });
            }
        }
        out.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.data.cmp(&b.data)));
        out
    }

    /// `moveCameraSection` at each section start, as FocusCamera events
    /// (0 the player, 1 the opponent, 2 the girlfriend) when the target
    /// changes, with Camera Follow Pos (`follow`, see [`follow_points`]):
    /// a fixed point holds the camera until it's released, and the next
    /// section start moves it again.
    pub fn camera_events(&self, follow: &[(f64, Option<[f64; 2]>)]) -> Vec<SongEventData> {
        let mut out = vec![];
        let mut last = None;
        let mut locked = false;
        let mut follow = follow.iter().peekable();
        let apply = |f: &(f64, Option<[f64; 2]>), locked: &mut bool, last: &mut Option<i64>, out: &mut Vec<SongEventData>| match f.1 {
            Some([x, y]) => {
                *locked = true;
                out.push(SongEventData { time: f.0, event_kind: "FocusCamera".into(), value: json!({ "char": -1, "x": x, "y": y }) });
            }
            None => {
                if *locked {
                    *locked = false;
                    *last = None;
                }
            }
        };
        for ((t, _), s) in self.section_times().into_iter().zip(&self.sections) {
            while let Some(f) = follow.next_if(|f| f.0 <= t) {
                apply(f, &mut locked, &mut last, &mut out);
            }
            let target = if s.gf { 2 } else if s.must_hit { 0 } else { 1 };
            if !locked && last != Some(target) {
                last = Some(target);
                out.push(SongEventData { time: t, event_kind: "FocusCamera".into(), value: json!({ "char": target }) });
            }
        }
        for f in follow {
            apply(f, &mut locked, &mut last, &mut out);
        }
        out
    }
}

/// The step length (ms) at `time`.
fn step_ms(tcs: &[SongTimeChange], time: f64) -> f64 {
    let bpm = tcs.iter().rev().find(|t| t.time_stamp <= time).or(tcs.first()).map(|t| t.bpm).unwrap_or(100.0);
    15_000.0 / bpm
}

/// Camera Follow Pos events: a point, or `None` to let sections move the camera again.
pub fn follow_points(events: &[(f64, String, String, String)]) -> Vec<(f64, Option<[f64; 2]>)> {
    let mut out: Vec<_> = events
        .iter()
        .filter(|e| e.1 == "Camera Follow Pos")
        .map(|(t, _, v1, v2)| {
            let (x, y) = (v1.trim().parse::<f64>().ok(), v2.trim().parse::<f64>().ok());
            (*t, (x.is_some() || y.is_some()).then(|| [x.unwrap_or(0.0), y.unwrap_or(0.0)]))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Psych's Change Character target: 0 the player, 1 the opponent, 2 the girlfriend.
pub fn change_character_slot(v1: &str) -> usize {
    match v1.trim().to_lowercase().as_str() {
        "gf" | "girlfriend" => 2,
        "dad" | "opponent" => 1,
        other => match other.parse::<i64>() {
            Ok(1) => 1,
            Ok(2) => 2,
            _ => 0,
        },
    }
}

/// Psych events that V-Slice has a built-in event for, and Change
/// Character (as `ChangeCharacter`, which this game adds; `resolve` maps a
/// Psych character id for a slot to ours). The rest are counted in
/// `skipped` (they need scripts). Camera Follow Pos is in [`PsychChart::camera_events`].
pub fn convert_events(
    events: &[(f64, String, String, String)],
    tcs: &[SongTimeChange],
    skipped: &mut HashMap<String, usize>,
    resolve: &mut dyn FnMut(&str, usize) -> String,
) -> Vec<SongEventData> {
    let mut out = vec![];
    let play = |t: f64, target: &str, anim: &str| SongEventData { time: t, event_kind: "PlayAnimation".into(), value: json!({ "target": target, "anim": anim, "force": true }) };
    for (t, name, v1, v2) in events {
        let (t, v1l, v2l) = (*t, v1.trim().to_lowercase(), v2.trim().to_lowercase());
        match name.as_str() {
            "Hey!" => {
                // `value1`: bf / gf, or both.
                let who = match v1l.as_str() {
                    "bf" | "boyfriend" | "0" => 0,
                    "gf" | "girlfriend" | "1" => 1,
                    _ => 2,
                };
                if who != 1 {
                    out.push(play(t, "bf", "hey"));
                }
                if who != 0 {
                    out.push(play(t, "gf", "cheer"));
                }
            }
            "Play Animation" => {
                let target = match v2l.as_str() {
                    "bf" | "boyfriend" | "1" => "bf",
                    "gf" | "girlfriend" | "2" => "gf",
                    _ => "dad",
                };
                out.push(play(t, target, v1.trim()));
            }
            "Change Scroll Speed" => {
                // An empty duration changes it at once.
                let mult = v1.trim().parse::<f64>().unwrap_or(1.0);
                let secs = v2.trim().parse::<f64>().unwrap_or(0.0);
                let value = if secs <= 0.0 {
                    json!({ "scroll": mult, "ease": "INSTANT" })
                } else {
                    json!({ "scroll": mult, "duration": secs * 1000.0 / step_ms(tcs, t), "ease": "linear" })
                };
                out.push(SongEventData { time: t, event_kind: "ScrollSpeed".into(), value });
            }
            "Set GF Speed" => {
                let speed = v1.trim().parse::<f64>().unwrap_or(1.0).max(1.0);
                out.push(SongEventData { time: t, event_kind: "SetTargetBopSpeed".into(), value: json!({ "target": "gf", "rate": speed }) });
            }
            "Change Character" => {
                let slot = change_character_slot(v1);
                let id = resolve(v2.trim(), slot);
                if !id.is_empty() {
                    out.push(SongEventData { time: t, event_kind: "ChangeCharacter".into(), value: json!({ "char": slot, "id": id }) });
                }
            }
            "Camera Follow Pos" => {}
            "" => {}
            other => *skipped.entry(other.to_owned()).or_default() += 1,
        }
    }
    out
}

/// Fill in metadata from the reference chart.
pub fn metadata(id: &str, reference: &PsychChart, display_name: Option<&str>, mod_title: &str) -> SongMetadata {
    let mut m = funkin_core::editor::new_metadata("default");
    m.song_name = display_name.map(str::to_owned).or_else(|| (!reference.name.is_empty()).then(|| reference.name.clone())).unwrap_or_else(|| id.to_owned());
    m.artist = reference.artist.clone().unwrap_or_else(|| mod_title.to_owned());
    m.charter = reference.charter.clone();
    m.time_changes = reference.time_changes();
    m.generated_by = "Rusted Mic Psych Engine converter".into();
    m
}

/// The chart file of all difficulties.
pub fn chart(notes: HashMap<String, Vec<SongNoteData>>, speeds: HashMap<String, f64>, mut events: Vec<SongEventData>) -> SongChartData {
    events.sort_by(|a, b| a.time.total_cmp(&b.time));
    SongChartData {
        version: funkin_core::song::SONG_CHART_DATA_VERSION.to_owned(),
        scroll_speed: speeds,
        events,
        notes,
        generated_by: "Rusted Mic Psych Engine converter".into(),
        variation: "default".into(),
    }
}

/// Does this JSON file hold a Psych chart (not dialogue or events alone)?
pub fn looks_like_chart(path: &std::path::Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else { return false };
    let s = match v.get("song") {
        Some(inner @ Value::Object(_)) => inner,
        _ => &v,
    };
    s.get("notes").is_some_and(Value::is_array) && s.get("bpm").is_some()
}

/// One song folder of `data/`.
pub struct SongSource {
    pub id: String,
    /// The Normal chart, else the first one: characters, stage, BPM, events.
    pub reference: PsychChart,
    /// (difficulty id, chart).
    pub charts: Vec<(String, PsychChart)>,
    /// `events.json`.
    pub events: Option<PsychChart>,
}

/// Read `data/<song>/`.
pub fn read_song(dir: &std::path::Path, id: &str) -> Result<SongSource, String> {
    let mut charts = vec![];
    let mut events = None;
    for (stem, path) in super::json_files(dir) {
        let lower = stem.to_lowercase();
        if lower == "events" {
            events = std::fs::read_to_string(&path).ok().and_then(|t| parse(&t).ok());
            continue;
        }
        if !looks_like_chart(&path) {
            continue;
        }
        let diff = if lower == id {
            "normal".to_owned()
        } else if let Some(d) = lower.strip_prefix(&format!("{id}-")) {
            d.to_owned()
        } else {
            continue;
        };
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        charts.push((diff, parse(&text).map_err(|e| format!("{stem}.json: {e}"))?));
    }
    if charts.is_empty() {
        return Err("no charts".into());
    }
    let reference = charts.iter().find(|(d, _)| d == "normal").unwrap_or(&charts[0]).1.clone();
    Ok(SongSource { id: id.to_owned(), reference, charts, events })
}

fn diff_rank(d: &str) -> (usize, String) {
    let i = funkin_core::constants::DEFAULT_DIFFICULTY_LIST_FULL.iter().position(|x| *x == d).unwrap_or(usize::MAX);
    (i, d.to_owned())
}

/// Write `data/songs/<id>/` for a song, sorting out its vocal tracks.
pub fn write_song(
    ctx: &mut super::Ctx,
    s: &SongSource,
    display: Option<&str>,
    week_diffs: Option<Vec<String>>,
    [player, gf, opponent]: [&String; 3],
    stage: &str,
    pixel: bool,
) -> Result<(), String> {
    let id = &s.id;
    let audio = find_song_audio(&ctx.out, id).ok_or("no songs/ folder with Inst.ogg")?;
    if !audio.join("Inst.ogg").is_file() {
        return Err("no Inst.ogg".into());
    }
    // Difficulties: the week's order, then any other charts.
    let mut diffs: Vec<String> = week_diffs.unwrap_or_default().into_iter().map(|d| d.trim().to_lowercase()).filter(|d| s.charts.iter().any(|(c, _)| c == d)).collect();
    let mut rest: Vec<String> = s.charts.iter().map(|(d, _)| d.clone()).filter(|d| !diffs.contains(d)).collect();
    rest.sort_by_key(|d| diff_rank(d));
    diffs.extend(rest);

    let mut stats = HashMap::new();
    let mut notes = HashMap::new();
    let mut speeds = HashMap::new();
    for d in &diffs {
        let c = &s.charts.iter().find(|(x, _)| x == d).unwrap().1;
        notes.insert(d.clone(), c.notes(&mut stats));
        speeds.insert(d.clone(), c.speed);
    }
    let r = &s.reference;
    let tcs = r.time_changes();
    let mut raw = r.events.clone();
    for e in s.events.iter().flat_map(|e| e.events.iter()) {
        if !raw.contains(e) {
            raw.push(e.clone());
        }
    }
    let mut skipped = HashMap::new();
    let mut events = r.camera_events(&follow_points(&raw));
    let mut resolve = |id: &str, slot: usize| super::resolve_character(ctx, Some(id), [super::Role::Player, super::Role::Opponent, super::Role::Girlfriend][slot.min(2)]);
    events.extend(convert_events(&raw, &tcs, &mut skipped, &mut resolve));

    let mut meta = metadata(id, r, display, &ctx.title);
    meta.play_data.difficulties = diffs.clone();
    meta.play_data.ratings = diffs.iter().map(|d| (d.clone(), 0)).collect();
    meta.play_data.stage = stage.to_owned();
    meta.play_data.note_style = if pixel { "pixel".into() } else { "funkin".into() };
    let c = &mut meta.play_data.characters;
    c.player = player.clone();
    c.girlfriend = gf.clone();
    c.opponent = opponent.clone();

    // Vocals: Psych plays `Voices-Player.ogg` (or the character's
    // `vocals_file`), falling back to `Voices.ogg`, and `Voices-Opponent.ogg`.
    let has = |n: &str| audio.join(format!("Voices-{n}.ogg")).is_file();
    let vocals_file = |psych_id: &Option<String>| psych_id.as_ref().and_then(|i| ctx.characters.get(i)).and_then(|c| c.vocals_file.clone());
    let pick = |own: Option<String>, generic: &str| own.filter(|v| has(v)).or_else(|| has(generic).then(|| generic.to_owned()));
    let mut pv = pick(vocals_file(&r.player1), "Player");
    let ov = pick(vocals_file(&r.player2), "Opponent");
    let shared = audio.join("Voices.ogg").is_file();
    if !r.needs_voices {
        c.player_vocals = Some(vec![]);
        c.opponent_vocals = Some(vec![]);
    } else {
        if pv.is_none() && ov.is_some() && shared {
            // One side has its own track: the shared one becomes the player's.
            super::copy_file(&audio.join("Voices.ogg"), &audio.join("Voices-Player.ogg"))?;
            pv = Some("Player".into());
        }
        c.player_vocals = Some(pv.into_iter().collect());
        c.opponent_vocals = Some(ov.into_iter().collect());
    }

    let dir = ctx.out.join("data/songs").join(id);
    super::write_text(&dir.join(format!("{id}-metadata.json")), &meta.serialize_json())?;
    super::write_text(&dir.join(format!("{id}-chart.json")), &chart(notes, speeds, events).serialize_json())?;

    let mut lost: Vec<String> = stats.iter().map(|(k, n)| format!("{n} \"{k}\" notes")).collect();
    lost.sort();
    if !lost.is_empty() {
        ctx.note("Songs", format!("{id}: note types that need scripts (Hurt Notes are left out, the rest play as plain notes): {}", lost.join(", ")));
    }
    let mut ev: Vec<String> = skipped.iter().map(|(k, n)| format!("{k} x{n}")).collect();
    ev.sort();
    if !ev.is_empty() {
        ctx.note("Songs", format!("{id}: events not converted: {}", ev.join(", ")));
    }
    Ok(())
}

/// `songs/<id>/` in the new mod, renaming a folder that differs only in case.
fn find_song_audio(out: &std::path::Path, id: &str) -> Option<std::path::PathBuf> {
    let songs = out.join("songs");
    let exact = songs.join(id);
    if exact.is_dir() {
        return Some(exact);
    }
    let found = std::fs::read_dir(&songs).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.is_dir() && p.file_name().is_some_and(|n| super::song_path(&n.to_string_lossy()) == id)
    })?;
    std::fs::rename(&found, &exact).ok()?;
    Some(exact)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_format_swaps_by_section() {
        let c = parse(r#"{"song":{"song":"Test","bpm":120,"speed":2,"player1":"bf","player2":"dad","notes":[
            {"mustHitSection":true,"sectionNotes":[[0,1,0],[100,5,0]]},
            {"mustHitSection":false,"sectionNotes":[[2000,1,300,"Alt Animation"],[2100,5,0,"Hurt Note"],[2200,-1,"Hey!","bf",""]],"changeBPM":true,"bpm":60}
        ]}}"#)
        .unwrap();
        let mut stats = HashMap::new();
        let n = c.notes(&mut stats);
        assert_eq!(n.iter().map(|n| (n.time, n.data)).collect::<Vec<_>>(), [(0.0, 1), (100.0, 5), (2000.0, 5)]);
        assert_eq!(n[2].kind.as_deref(), Some("alt"));
        assert_eq!(stats.get("Hurt Note"), Some(&1));
        // Section 2 starts after 4 beats at 120 BPM.
        let tc = c.time_changes();
        assert_eq!(tc.len(), 2);
        assert_eq!((tc[1].time_stamp, tc[1].bpm), (2000.0, 60.0));
        let cam = c.camera_events(&[]);
        assert_eq!(cam.iter().map(|e| (e.time, e.value["char"].as_i64().unwrap())).collect::<Vec<_>>(), [(0.0, 0), (2000.0, 1)]);
        assert_eq!(c.events, [(2200.0, "Hey!".into(), "bf".into(), String::new())]);
    }

    #[test]
    fn psych_v1_lanes_are_absolute() {
        let c = parse(r#"{"song":"Test","format":"psych_v1_convert","bpm":100,"speed":1,"notes":[
            {"mustHitSection":false,"sectionNotes":[[0,1,0],[10,6,0]]}],
            "events":[[500,[["Change Scroll Speed","1.5","1"],["Change Character","dad","pico"]]]]}"#)
        .unwrap();
        let n = c.notes(&mut HashMap::new());
        assert_eq!(n.iter().map(|n| n.data).collect::<Vec<_>>(), [1, 6]);
        let mut skipped = HashMap::new();
        let ev = convert_events(&c.events, &c.time_changes(), &mut skipped, &mut |id, _| id.to_owned());
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].event_kind, "ScrollSpeed");
        // 1 s at 100 BPM is 6.67 steps.
        assert!((ev[0].value["duration"].as_f64().unwrap() - 1000.0 / 150.0).abs() < 1e-9);
        assert_eq!(ev[1].event_kind, "ChangeCharacter");
        assert_eq!(ev[1].value, json!({ "char": 1, "id": "pico" }));
        assert!(skipped.is_empty());
    }

    #[test]
    fn camera_follow_pos_holds_the_camera() {
        let c = parse(r#"{"song":{"song":"T","bpm":60,"speed":1,"notes":[
            {"mustHitSection":true,"sectionNotes":[]},{"mustHitSection":true,"sectionNotes":[]},
            {"mustHitSection":false,"sectionNotes":[]},{"mustHitSection":false,"sectionNotes":[]}],
            "events":[[1000,[["Camera Follow Pos","100","200"]]],[9000,[["Camera Follow Pos","",""]]]]}}"#)
        .unwrap();
        let cam = c.camera_events(&follow_points(&c.events));
        let got: Vec<_> = cam.iter().map(|e| (e.time, e.value["char"].as_i64().unwrap())).collect();
        // Sections every 4 s: bf at 0, the fixed point at 1 s holds through
        // the dad section at 8 s, released at 9 s, dad again at 12 s.
        assert_eq!(got, [(0.0, 0), (1000.0, -1), (12000.0, 1)]);
        assert_eq!(cam[1].value["x"], json!(100.0));
        assert_eq!(change_character_slot("bf"), 0);
        assert_eq!(change_character_slot("1"), 1);
        assert_eq!(change_character_slot("Girlfriend"), 2);
    }
}
