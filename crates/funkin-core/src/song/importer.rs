//! Chart importers for the chart editor's Import Chart wizard.
//!
//! Ported from `funkin/data/song/importer/`: `FNFLegacyImporter` (pre-Weekend 1
//! `<song>.json` charts), `OsuManiaImporter` (`.osu` beatmaps) and
//! `StepManiaImporter` (`.sm` / `.ssc` step files). Each produces the
//! metadata and chart data of a song's `default` variation.

use std::collections::HashMap;

use serde_json::Value;

use super::*;
use crate::constants::*;

/// `new SongMetadata(name, artist, charter, DEFAULT_VARIATION)`.
fn new_metadata(name: &str, artist: &str, charter: Option<&str>) -> SongMetadata {
    let mut m = crate::editor::new_metadata(DEFAULT_VARIATION);
    m.song_name = name.to_owned();
    m.artist = artist.to_owned();
    m.charter = charter.map(str::to_owned);
    m.divisions = None;
    m.play_data.ratings.clear();
    m.time_changes = vec![SongTimeChange::new(0.0, 100.0)];
    m
}

/// `new SongCharacterData(player, girlfriend, opponent)`.
fn characters(player: &str, girlfriend: &str, opponent: &str) -> SongCharacterData {
    SongCharacterData {
        player: player.to_owned(),
        girlfriend: girlfriend.to_owned(),
        opponent: opponent.to_owned(),
        instrumental: String::new(),
        alt_instrumentals: vec![],
        opponent_vocals: Some(vec![opponent.to_owned()]),
        player_vocals: Some(vec![player.to_owned()]),
    }
}

/// `new SongChartData(scrollSpeed, events, notes)`.
fn new_chart(scroll_speed: HashMap<String, f64>, events: Vec<SongEventData>, notes: HashMap<String, Vec<SongNoteData>>) -> SongChartData {
    SongChartData {
        version: SONG_CHART_DATA_VERSION.to_owned(),
        scroll_speed,
        events,
        notes,
        generated_by: default_generated_by(),
        variation: DEFAULT_VARIATION.to_owned(),
    }
}

fn note(time: f64, data: i32, length: f64, kind: &str) -> SongNoteData {
    SongNoteData { time, data, length, kind: (!kind.is_empty()).then(|| kind.to_owned()), params: vec![] }
}

const STRUMLINE_SIZE: i32 = 4;

// ----------------------------------------------------------------------
// FNF Legacy (`FNFLegacyImporter`, `FNFLegacyData`)
// ----------------------------------------------------------------------

/// `LegacyNote`: `[time, data, length, alt]`.
#[derive(Debug, Clone)]
struct LegacyNote {
    time: f64,
    data: i32,
    length: f64,
    alt: bool,
}

/// `LegacyNoteSection`.
#[derive(Debug, Clone, Default)]
struct LegacySection {
    must_hit: bool,
    notes: Vec<LegacyNote>,
    change_bpm: Option<bool>,
    bpm: Option<f64>,
}

/// `Either<Array<LegacyNoteSection>, LegacyNoteData>`.
#[derive(Debug, Clone)]
enum LegacyNotes {
    One(Vec<LegacySection>),
    /// easy, normal, hard.
    Many([Option<Vec<LegacySection>>; 3]),
}

/// `FNFLegacyData.song`.
#[derive(Debug, Clone)]
pub struct FnfLegacyData {
    player1: Option<String>,
    player2: Option<String>,
    /// `Either<Float, LegacyScrollSpeeds>`: one speed, or easy / normal / hard.
    speed: Result<f64, [Option<f64>; 3]>,
    stage: Option<String>,
    bpm: Option<f64>,
    notes: Option<LegacyNotes>,
    song: Option<String>,
}

const LEGACY_DIFFS: [&str; 3] = ["easy", "normal", "hard"];

fn legacy_note(v: &Value) -> Result<LegacyNote, String> {
    let a = v.as_array().ok_or("expected a note array")?;
    let time = a.first().and_then(Value::as_f64).ok_or("note is missing its time")?;
    let data = a.get(1).and_then(Value::as_f64).ok_or("note is missing its data")? as i32;
    let length = a.get(2).and_then(Value::as_f64).unwrap_or(0.0);
    let alt = a.get(3).and_then(Value::as_bool).unwrap_or(false);
    Ok(LegacyNote { time, data, length, alt })
}

fn legacy_sections(v: &Value) -> Result<Vec<LegacySection>, String> {
    let a = v.as_array().ok_or("expected an array of sections")?;
    a.iter()
        .map(|s| {
            let o = s.as_object().ok_or("expected a section object")?;
            Ok(LegacySection {
                must_hit: o.get("mustHitSection").and_then(Value::as_bool).unwrap_or(false),
                notes: match o.get("sectionNotes") {
                    Some(n) => n.as_array().ok_or("sectionNotes is not an array")?.iter().map(legacy_note).collect::<Result<_, _>>()?,
                    None => vec![],
                },
                change_bpm: o.get("changeBPM").and_then(Value::as_bool),
                bpm: o.get("bpm").and_then(Value::as_f64),
            })
        })
        .collect()
}

/// `FNFLegacyImporter.parseLegacyDataRaw`.
pub fn parse_legacy(input: &str) -> Result<FnfLegacyData, String> {
    let root: Value = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let song = root.get("song").ok_or("missing \"song\"")?;
    let s = |k: &str| song.get(k).and_then(Value::as_str).map(str::to_owned);
    let speed = match song.get("speed") {
        Some(Value::Number(n)) => Ok(n.as_f64().unwrap_or(DEFAULT_SCROLLSPEED)),
        Some(Value::Object(o)) => Err(LEGACY_DIFFS.map(|d| o.get(d).and_then(Value::as_f64))),
        Some(other) => return Err(format!("expected property speed to be scroll speeds, but it was {other}")),
        None => Ok(DEFAULT_SCROLLSPEED),
    };
    let notes = match song.get("notes") {
        Some(v @ Value::Array(_)) => Some(LegacyNotes::One(legacy_sections(v)?)),
        Some(Value::Object(o)) => {
            let mut many: [Option<Vec<LegacySection>>; 3] = [None, None, None];
            for (i, d) in LEGACY_DIFFS.iter().enumerate() {
                if let Some(v) = o.get(*d) {
                    many[i] = Some(legacy_sections(v)?);
                }
            }
            Some(LegacyNotes::Many(many))
        }
        Some(other) => return Err(format!("expected property notes to be note data, but it was {other}")),
        None => None,
    };
    Ok(FnfLegacyData { player1: s("player1"), player2: s("player2"), speed, stage: s("stageDefault"), bpm: song.get("bpm").and_then(Value::as_f64), notes, song: s("song") })
}

impl FnfLegacyData {
    /// The sections camera events and BPM changes come from: easy, else hard,
    /// else normal (the original checks them in that overriding order).
    fn reference_sections(&self) -> &[LegacySection] {
        match &self.notes {
            Some(LegacyNotes::One(s)) => s,
            Some(LegacyNotes::Many(m)) => m[0].as_deref().or(m[2].as_deref()).or(m[1].as_deref()).unwrap_or(&[]),
            None => &[],
        }
    }
}

/// `FNFLegacyImporter.migrateMetadata` (difficulty `normal`).
pub fn legacy_metadata(data: &FnfLegacyData) -> SongMetadata {
    let difficulty = DEFAULT_DIFFICULTY;
    let mut m = new_metadata("Import", "Unknown", Some("Unknown"));
    m.generated_by = "Chart Editor Import (FNF Legacy)".into();
    m.play_data.stage = data.stage.clone().unwrap_or_else(|| "mainStage".into());
    m.song_name = data.song.clone().unwrap_or_else(|| "Import".into());
    m.play_data.difficulties = match &data.notes {
        Some(LegacyNotes::One(_)) => vec![difficulty.into()],
        Some(LegacyNotes::Many(many)) => LEGACY_DIFFS.iter().zip(many).filter(|(_, n)| n.is_some()).map(|(d, _)| (*d).to_owned()).collect(),
        None => vec![],
    };
    m.play_data.song_variations = vec![];
    // `rebuildTimeChanges`: a change at the first note of each section with `changeBPM`.
    let mut tcs = vec![SongTimeChange::new(0.0, data.bpm.unwrap_or(DEFAULT_BPM))];
    for s in data.reference_sections() {
        if s.change_bpm.unwrap_or(false) {
            if let Some(first) = s.notes.first() {
                tcs.push(SongTimeChange::new(first.time, s.bpm.unwrap_or(DEFAULT_BPM)));
            }
        }
    }
    m.time_changes = tcs;
    m.play_data.characters = characters(data.player1.as_deref().unwrap_or("bf"), "gf", data.player2.as_deref().unwrap_or("dad"));
    m
}

/// `migrateNoteSections`: notes are 0-3 player, 4-7 opponent when `mustHitSection`.
fn legacy_notes(sections: &[LegacySection]) -> Vec<SongNoteData> {
    let mut out = vec![];
    for s in sections {
        for n in &s.notes {
            let mut d = n.data;
            if d < 0 {
                // Psych event notes.
                continue;
            }
            if d > STRUMLINE_SIZE * 2 {
                // Other engines' event notes.
                d %= 2 * STRUMLINE_SIZE;
            }
            if !s.must_hit {
                d = if d >= STRUMLINE_SIZE { d - STRUMLINE_SIZE } else { d + STRUMLINE_SIZE };
            }
            out.push(note(n.time, d, n.length, if n.alt { "alt" } else { "" }));
        }
    }
    out
}

/// `FNFLegacyImporter.migrateChartData` (difficulty `normal`).
pub fn legacy_chart(data: &FnfLegacyData) -> SongChartData {
    let difficulty = DEFAULT_DIFFICULTY;
    let mut notes: HashMap<String, Vec<SongNoteData>> = HashMap::from([(difficulty.to_owned(), vec![])]);
    let mut speeds: HashMap<String, f64> = HashMap::from([(difficulty.to_owned(), 1.0)]);
    match &data.notes {
        Some(LegacyNotes::One(s)) => {
            notes.insert(difficulty.into(), legacy_notes(s));
        }
        Some(LegacyNotes::Many(many)) => {
            for (d, s) in LEGACY_DIFFS.iter().zip(many) {
                if let Some(s) = s {
                    notes.insert((*d).into(), legacy_notes(s));
                }
            }
        }
        None => {}
    }
    // `rebuildEventData`: FocusCamera where the section's side changes.
    let mut events = vec![];
    let mut last: Option<bool> = None;
    for s in data.reference_sections() {
        let Some(first) = s.notes.first() else { continue };
        if Some(s.must_hit) != last {
            last = Some(s.must_hit);
            events.push(SongEventData { time: first.time, event_kind: "FocusCamera".into(), value: serde_json::json!({ "char": if s.must_hit { 0 } else { 1 } }) });
        }
    }
    match &data.speed {
        Ok(v) => {
            speeds.insert(difficulty.into(), *v);
        }
        Err(per) => {
            for (d, v) in LEGACY_DIFFS.iter().zip(per) {
                if let Some(v) = v {
                    speeds.insert((*d).into(), *v);
                }
            }
        }
    }
    new_chart(speeds, events, notes)
}

// ----------------------------------------------------------------------
// osu!mania (`OsuManiaImporter`, `OsuManiaData`)
// ----------------------------------------------------------------------

/// A parsed `.osu` file: the INI sections, and the CSV-like ones as lines.
#[derive(Debug, Clone, Default)]
pub struct OsuManiaData {
    pub sections: HashMap<String, HashMap<String, String>>,
    pub lists: HashMap<String, Vec<String>>,
}

impl OsuManiaData {
    fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections.get(section)?.get(key).map(String::as_str)
    }
    fn int(&self, section: &str, key: &str) -> Option<i64> {
        let v = self.get(section, key)?;
        v.parse::<i64>().ok().or_else(|| v.parse::<f64>().ok().map(|f| f as i64))
    }
    /// `General.Mode`: 3 is osu!mania.
    pub fn mode(&self) -> i64 {
        self.int("General", "Mode").unwrap_or(0)
    }
    fn list(&self, section: &str) -> &[String] {
        self.lists.get(section).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// `OsuManiaImporter.parseOsuFile`.
pub fn parse_osu(content: &str) -> OsuManiaData {
    const INI: [&str; 4] = ["General", "Editor", "Metadata", "Difficulty"];
    let mut out = OsuManiaData::default();
    let mut current: Option<String> = None;
    for line in content.split('\n') {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.len() > 2 && line.starts_with('[') && line.ends_with(']') {
            let name = line[1..line.len() - 1].to_owned();
            if INI.contains(&name.as_str()) {
                out.sections.insert(name.clone(), HashMap::new());
            } else {
                out.lists.insert(name.clone(), vec![]);
            }
            current = Some(name);
            continue;
        }
        let Some(sec) = &current else { continue };
        if INI.contains(&sec.as_str()) {
            let (k, v) = line.split_once(':').unwrap_or((line, ""));
            out.sections.entry(sec.clone()).or_default().insert(k.trim().to_owned(), v.trim().to_owned());
        } else {
            out.lists.entry(sec.clone()).or_default().push(line.to_owned());
        }
    }
    out
}

/// `OsuManiaImporter.migrateMetadata` (difficulty `normal`).
pub fn osu_metadata(data: &OsuManiaData) -> SongMetadata {
    let difficulty = DEFAULT_DIFFICULTY;
    let meta = |k: &str| data.get("Metadata", k).map(str::to_owned);
    let artist = meta("ArtistUnicode").or_else(|| meta("Artist")).unwrap_or_else(|| "Unknown".into());
    let charter = meta("Creator").unwrap_or_else(|| "Unknown".into());
    let mut m = new_metadata("Import", &artist, Some(&charter));
    m.generated_by = "Chart Editor Import (Osu!Mania)".into();
    m.play_data.stage = "mainStage".into();
    m.song_name = meta("TitleUnicode").or_else(|| meta("Title")).unwrap_or_else(|| "Import".into());
    m.play_data.difficulties = vec![difficulty.into()];
    m.play_data.song_variations = vec![];
    // `rebuildTimeChanges`: the uninherited timing points.
    let mut tcs = vec![];
    let mut first = true;
    for line in data.list("TimingPoints") {
        let p: Vec<&str> = line.split(',').collect();
        let num = |i: usize| p.get(i).and_then(|s| s.trim().parse::<f64>().ok());
        if num(6).map(|u| u as i64) != Some(1) {
            continue;
        }
        let (time, beat_len) = (num(0).unwrap_or(0.0), num(1).unwrap_or(0.0));
        let bpm = if beat_len != 0.0 { ((60000.0 / beat_len) * 10.0).round() / 10.0 } else { DEFAULT_BPM };
        tcs.push(SongTimeChange::new(if first { 0.0 } else { time }, bpm));
        first = false;
    }
    if tcs.is_empty() {
        tcs.push(SongTimeChange::new(0.0, DEFAULT_BPM));
    }
    m.time_changes = tcs;
    m.play_data.characters = characters("bf", "gf", "dad");
    m.play_data.ratings.insert(difficulty.into(), data.int("Difficulty", "OverallDifficulty").unwrap_or(0) as i32);
    m
}

/// `OsuManiaImporter.migrateChartData` (difficulty `normal`).
pub fn osu_chart(data: &OsuManiaData) -> SongChartData {
    let difficulty = DEFAULT_DIFFICULTY;
    let keys = data.int("Difficulty", "CircleSize").unwrap_or(4).max(1) as i32;
    let mut notes = vec![];
    // `parseManiaHitObjects` + `convertNotes`.
    for line in data.list("HitObjects") {
        let p: Vec<&str> = line.split(',').collect();
        let int = |i: usize| p.get(i).and_then(|s| s.trim().parse::<f64>().ok()).map(|f| f as i64);
        let x = int(0).unwrap_or(0);
        let time = int(2).unwrap_or(0);
        let ty = int(3).unwrap_or(0);
        let column = (x as f64 / (512.0 / keys as f64)) as i32;
        let hold = if ty & 128 == 128 { p.get(5).and_then(|s| s.split(':').next()).and_then(|s| s.trim().parse::<i64>().ok()).map(|e| e - time).unwrap_or(0) } else { 0 };
        let mut col = column % (keys * 2);
        if keys <= 4 {
            // 4K or less: onto the player's side.
            col -= 4;
            col = col + keys + (keys - STRUMLINE_SIZE).abs();
        }
        notes.push(note(time as f64, col, hold as f64, ""));
    }
    new_chart(HashMap::from([(difficulty.to_owned(), DEFAULT_SCROLLSPEED)]), vec![], HashMap::from([(difficulty.to_owned(), notes)]))
}

// ----------------------------------------------------------------------
// StepMania (`StepManiaImporter`, `StepManiaData`)
// ----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepChartType {
    DanceSingle,
    DanceDouble,
    Unknown,
}

fn chart_type(s: &str) -> StepChartType {
    match s {
        "dance-single" => StepChartType::DanceSingle,
        "dance-double" => StepChartType::DanceDouble,
        _ => StepChartType::Unknown,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepNoteType {
    Tap,
    Head,
    Tail,
    Roll,
    Mine,
    Fake,
}

#[derive(Debug, Clone)]
struct StepNote {
    beat: f64,
    column: i32,
    ty: StepNoteType,
}

#[derive(Debug, Clone)]
struct StepDifficulty {
    name: String,
    charter: String,
    rating: i32,
    ty: StepChartType,
    notes: Vec<StepNote>,
}

#[derive(Debug, Clone)]
struct StepTimingPoint {
    bpm: f64,
    start_beat: f64,
    end_beat: f64,
    start_ts: f64,
    end_ts: f64,
}

#[derive(Debug, Clone)]
struct StepStop {
    start_beat: f64,
    duration: f64,
    start_ts: f64,
}

#[derive(Debug, Clone, Default)]
pub struct StepManiaData {
    title: String,
    artist: String,
    credit: String,
    offset: f64,
    timing: Vec<StepTimingPoint>,
    stops: Vec<StepStop>,
    difficulties: Vec<StepDifficulty>,
}

/// `Std.parseFloat`: the leading number, else NaN.
fn parse_float(s: &str) -> f64 {
    let s = s.trim();
    let end = s.char_indices().take_while(|(i, c)| c.is_ascii_digit() || *c == '.' || ((*c == '-' || *c == '+') && *i == 0) || *c == 'e' || *c == 'E').map(|(i, c)| i + c.len_utf8()).last().unwrap_or(0);
    (0..=end).rev().find_map(|e| s[..e].parse::<f64>().ok()).unwrap_or(f64::NAN)
}

/// `parseTimingPointLine` / `parseStopsLine`: `beat=value` pairs.
fn beat_pairs(line: &str, prefix: &str) -> Vec<(f64, f64)> {
    let line = line.strip_prefix(prefix).unwrap_or(line);
    line.split(',')
        .filter_map(|p| {
            let sp: Vec<&str> = p.split('=').collect();
            if sp.len() != 2 {
                return None;
            }
            Some((parse_float(sp[0]), parse_float(sp[1].strip_suffix(';').unwrap_or(sp[1]))))
        })
        .collect()
}

/// `parseMeasure`: 192 rows a measure, 48 a beat.
fn parse_measure(lines: &[String], index: usize) -> Vec<StepNote> {
    let row_len = 192.0 / lines.len() as f64;
    let mut out = vec![];
    for (r, l) in lines.iter().enumerate() {
        let beat = (index as f64 * 192.0 + row_len * r as f64) / 48.0;
        for (j, c) in l.chars().enumerate() {
            if c != '0' {
                let ty = match c {
                    '2' => StepNoteType::Head,
                    '3' => StepNoteType::Tail,
                    '4' => StepNoteType::Roll,
                    'M' => StepNoteType::Mine,
                    'F' => StepNoteType::Fake,
                    _ => StepNoteType::Tap,
                };
                out.push(StepNote { beat, column: j as i32, ty });
            }
        }
    }
    out
}

/// `synchronizeStepTimingPoints`.
fn synchronize(stops: &mut [StepStop], tps: &mut [StepTimingPoint]) {
    let mut tp_i = 1;
    let mut sp_i = 0;
    if tps.is_empty() || (tps.len() <= 1 && stops.is_empty()) {
        return;
    }
    if stops.len() > 1 {
        while tp_i < tps.len() || sp_i < stops.len() {
            if tp_i == tps.len() {
                let prev = tps[tp_i - 1].clone();
                let mut cts = 0.0;
                while sp_i < stops.len() {
                    let sp = &mut stops[sp_i];
                    sp.start_ts = (prev.start_ts + (sp.start_beat - prev.start_beat) / (prev.bpm / 60.0)) + cts;
                    cts += sp.duration;
                    sp_i += 1;
                }
                continue;
            }
            if sp_i == stops.len() {
                while tp_i < tps.len() {
                    let start = tps[tp_i].start_beat;
                    let prev = &mut tps[tp_i - 1];
                    prev.end_beat = start;
                    prev.end_ts += (prev.end_beat - prev.start_beat) / (prev.bpm / 60.0);
                    let ets = prev.end_ts;
                    let tp = &mut tps[tp_i];
                    tp.start_ts = ets;
                    tp.end_ts = ets;
                    tp_i += 1;
                    if tp_i == tps.len() {
                        let tp = &mut tps[tp_i - 1];
                        tp.end_ts = f64::INFINITY;
                        tp.end_beat = f64::INFINITY;
                    }
                }
                continue;
            }
            let start = tps[tp_i].start_beat;
            tps[tp_i - 1].end_beat = start;
            let sp_beat = stops[sp_i].start_beat;
            if sp_beat < tps[tp_i - 1].end_beat {
                let prev = &mut tps[tp_i - 1];
                stops[sp_i].start_ts = prev.end_ts + (sp_beat - prev.start_beat) / (prev.bpm / 60.0);
                prev.end_ts += stops[sp_i].duration;
                sp_i += 1;
            } else {
                let prev = &mut tps[tp_i - 1];
                prev.end_ts += (prev.end_beat - prev.start_beat) / (prev.bpm / 60.0);
                let ets = prev.end_ts;
                tps[tp_i].start_ts = ets;
                tps[tp_i].end_ts = ets;
                tp_i += 1;
            }
        }
    } else {
        while tp_i < tps.len() {
            let start = tps[tp_i].start_beat;
            let prev = &mut tps[tp_i - 1];
            prev.end_beat = start;
            prev.end_ts = prev.start_ts + (prev.end_beat - prev.start_beat) / (prev.bpm / 60.0);
            let ets = prev.end_ts;
            tps[tp_i].start_ts = ets;
            tp_i += 1;
            if tp_i == tps.len() {
                let tp = &mut tps[tp_i - 1];
                tp.end_ts = f64::INFINITY;
                tp.end_beat = f64::INFINITY;
            }
        }
    }
}

/// `StepManiaImporter.parseStepManiaFile`.
pub fn parse_stepmania(content: &str) -> StepManiaData {
    #[derive(PartialEq)]
    enum St {
        Metadata,
        Timing,
        Stops,
        Notes,
    }
    let mut out = StepManiaData::default();
    let mut diff_meta: Vec<(String, String)> = vec![];
    let mut working: Option<StepDifficulty> = None;
    let mut measure: Vec<String> = vec![];
    let mut current = 0usize;
    let mut header = 0;
    let mut state = St::Metadata;
    let push = |w: Option<StepDifficulty>, meta: &mut Vec<(String, String)>, out: &mut StepManiaData| {
        if let Some(mut w) = w {
            if !w.notes.is_empty() {
                for (k, v) in meta.iter() {
                    match k.as_str() {
                        "STEPSTYPE" => w.ty = chart_type(v),
                        "DIFFICULTY" => w.name = v.clone(),
                        "CREDIT" => w.charter = v.clone(),
                        _ => {}
                    }
                }
                out.difficulties.push(w);
            }
        }
        meta.clear();
    };
    for line in content.split('\n') {
        let mut line = line.trim().to_owned();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        match state {
            St::Metadata => {
                if line.starts_with("#BPMS:") {
                    state = St::Timing;
                    out.timing.extend(beat_pairs(&line, "#BPMS:").into_iter().map(|(b, bpm)| StepTimingPoint { bpm, start_beat: b, end_beat: f64::INFINITY, start_ts: 0.0, end_ts: 0.0 }));
                    if line.ends_with(';') {
                        state = St::Metadata;
                    }
                } else if line.starts_with("#STOPS:") {
                    state = St::Stops;
                    out.stops.extend(beat_pairs(&line, "#STOPS:").into_iter().map(|(b, d)| StepStop { start_beat: b, duration: d, start_ts: f64::NEG_INFINITY }));
                    if line.ends_with(';') {
                        state = St::Metadata;
                    }
                } else if line.starts_with("#NOTES:") {
                    push(working.take(), &mut diff_meta, &mut out);
                    working = Some(StepDifficulty { name: String::new(), charter: String::new(), rating: 0, ty: StepChartType::Unknown, notes: vec![] });
                    header = 0;
                    current = 0;
                    measure.clear();
                    state = St::Notes;
                } else if let Some(rest) = line.strip_prefix('#') {
                    // `parseMetadataLine`: exactly one ':'.
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() == 2 {
                        let key = parts[0].trim();
                        let mut value = parts[1].trim();
                        value = value.strip_suffix(';').unwrap_or(value);
                        match key {
                            "TITLE" => out.title = value.into(),
                            "ARTIST" => out.artist = value.into(),
                            "CREDIT" => {
                                if out.credit.is_empty() {
                                    out.credit = value.into();
                                } else {
                                    diff_meta.push(("CREDIT".into(), value.into()));
                                }
                            }
                            "OFFSET" => out.offset = parse_float(value),
                            "STEPSTYPE" | "DESCRIPTION" | "DIFFICULTY" => diff_meta.push((key.into(), value.into())),
                            _ => {}
                        }
                    }
                }
            }
            St::Timing | St::Stops => {
                if line == ";" {
                    state = St::Metadata;
                } else {
                    if state == St::Timing {
                        out.timing.extend(beat_pairs(&line, "#BPMS:").into_iter().map(|(b, bpm)| StepTimingPoint { bpm, start_beat: b, end_beat: f64::INFINITY, start_ts: 0.0, end_ts: 0.0 }));
                    } else {
                        out.stops.extend(beat_pairs(&line, "#STOPS:").into_iter().map(|(b, d)| StepStop { start_beat: b, duration: d, start_ts: f64::NEG_INFINITY }));
                    }
                    if line.ends_with(';') {
                        state = St::Metadata;
                    }
                }
            }
            St::Notes => {
                if line == "#NOTES:" {
                    continue;
                }
                if let Some(i) = line.find("//") {
                    line = line[..i].trim().to_owned();
                }
                let Some(w) = working.as_mut() else { continue };
                if line.contains(':') {
                    let v = line.trim().replace(':', "");
                    match header {
                        0 => w.ty = chart_type(&v),
                        1 => w.charter = v,
                        2 => w.name = v,
                        3 => w.rating = v.trim().parse().unwrap_or(0),
                        _ => {}
                    }
                    header += 1;
                    continue;
                }
                if line == "," || line == ";" {
                    w.notes.extend(parse_measure(&measure, current));
                    measure.clear();
                    current += 1;
                    if line == ";" {
                        state = St::Metadata;
                    }
                } else {
                    measure.push(line);
                }
            }
        }
    }
    push(working.take(), &mut diff_meta, &mut out);
    // The first timing point starts at 0 s; its end runs on until the next one.
    if out.timing.len() == 1 {
        out.timing[0].end_beat = f64::INFINITY;
    }
    let mut stops = std::mem::take(&mut out.stops);
    synchronize(&mut stops, &mut out.timing);
    out.stops = stops;
    out
}

/// `beatToTime`, in ms.
fn beat_to_time(beat: f64, offset: f64, tps: &[StepTimingPoint], stops: &[StepStop]) -> f64 {
    let mut time = 0.0;
    for tp in tps {
        if tp.start_beat <= beat && tp.end_beat > beat {
            let stop = stops.iter().filter(|s| s.start_beat < beat).last();
            let (mut b, mut start) = (tp.start_beat, tp.start_ts);
            if let Some(s) = stop {
                if s.start_beat > tp.start_beat {
                    b = s.start_beat;
                    start = s.start_ts + s.duration;
                }
            }
            time = start + (beat - b) / (tp.bpm / 60.0);
        }
    }
    time * 1000.0 - offset * 1000.0
}

/// `convertStepNotes`.
fn step_notes(data: &StepManiaData, d: &StepDifficulty) -> Vec<SongNoteData> {
    let mut holds = match d.ty {
        StepChartType::DanceSingle => vec![-1.0; 4],
        StepChartType::DanceDouble => vec![-1.0; 8],
        StepChartType::Unknown => return vec![],
    };
    let mut out = vec![];
    for n in &d.notes {
        let time = beat_to_time(n.beat, data.offset, &data.timing, &data.stops);
        let Some(slot) = holds.get_mut(n.column as usize) else { continue };
        if matches!(n.ty, StepNoteType::Head | StepNoteType::Roll) {
            *slot = time;
            continue;
        }
        let mut s = note(time, n.column, 0.0, match n.ty {
            StepNoteType::Mine => "mine",
            StepNoteType::Fake => "fake",
            _ => "",
        });
        if n.ty == StepNoteType::Tail {
            let length = if *slot != -1.0 { time - *slot } else { 0.0 };
            s.time = *slot;
            s.length = length;
            *slot = -1.0;
        }
        if d.ty != StepChartType::DanceSingle {
            s.data = if n.column < 4 { n.column + 4 } else { n.column - 4 };
        } else if s.data >= 4 {
            s.data -= 4;
        }
        out.push(s);
    }
    out
}

/// `StepManiaImporter.migrateChartMetadata`.
pub fn stepmania_metadata(data: &StepManiaData) -> SongMetadata {
    let mut m = new_metadata(&data.title, &data.artist, None);
    m.play_data.stage = "mainStage".into();
    m.play_data.characters = characters("bf", "gf", "dad");
    m.generated_by = "Chart Editor Import (StepMania)".into();
    m.play_data.song_variations = vec![];
    m.play_data.difficulties = vec![];
    for d in data.difficulties.iter().filter(|d| d.ty != StepChartType::Unknown) {
        m.play_data.difficulties.push(d.name.clone());
        m.play_data.ratings.insert(d.name.clone(), d.rating);
    }
    m.charter = (!data.credit.is_empty()).then(|| data.credit.clone());
    m.time_changes = data
        .timing
        .iter()
        .map(|tp| {
            let mut tc = SongTimeChange::new(tp.start_ts * 1000.0, tp.bpm);
            tc.beat_time = Some(tp.start_beat);
            tc
        })
        .collect();
    if m.time_changes.is_empty() {
        m.time_changes.push(SongTimeChange::new(0.0, DEFAULT_BPM));
    }
    m
}

/// `StepManiaImporter.migrateChartData`.
pub fn stepmania_chart(data: &StepManiaData) -> SongChartData {
    let mut speeds = HashMap::new();
    let mut notes = HashMap::new();
    for d in data.difficulties.iter().filter(|d| d.ty != StepChartType::Unknown) {
        speeds.insert(d.name.clone(), DEFAULT_SCROLLSPEED);
        notes.insert(d.name.clone(), step_notes(data, d));
    }
    new_chart(speeds, vec![], notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_flips_non_must_hit_sections_and_adds_camera_events() {
        let json = r#"{"song":{"song":"Test","bpm":150,"speed":2.1,"player1":"bf","player2":"dad","notes":[
            {"mustHitSection":true,"sectionNotes":[[0,0,0],[100,5,200]]},
            {"mustHitSection":false,"sectionNotes":[[1600,1,0,true],[1700,6,0]]},
            {"mustHitSection":false,"changeBPM":true,"bpm":180,"sectionNotes":[[3200,-1,0],[3200,2,0]]}
        ]}}"#;
        let d = parse_legacy(json).unwrap();
        let m = legacy_metadata(&d);
        assert_eq!(m.song_name, "Test");
        assert_eq!(m.play_data.difficulties, vec!["normal"]);
        assert_eq!(m.time_changes.len(), 2);
        assert_eq!(m.time_changes[1].time_stamp, 3200.0);
        assert_eq!(m.time_changes[1].bpm, 180.0);
        let c = legacy_chart(&d);
        let n = &c.notes["normal"];
        assert_eq!(n.iter().map(|n| n.data).collect::<Vec<_>>(), vec![0, 5, 5, 2, 6]);
        assert_eq!(n[2].kind.as_deref(), Some("alt"));
        assert_eq!(c.scroll_speed["normal"], 2.1);
        assert_eq!(c.events.len(), 2);
        assert_eq!(c.events[1].value["char"], 1);
    }

    #[test]
    fn osu_four_key_lands_on_the_player_side() {
        let osu = "osu file format v14\n[General]\nMode: 3\n[Metadata]\nTitle:Song\nArtist:Someone\nCreator:Mapper\n[Difficulty]\nCircleSize:4\nOverallDifficulty:7\n[TimingPoints]\n100,500,4,1,0,100,1,0\n[HitObjects]\n64,192,1000,1,0,0:0:0:0:\n448,192,2000,128,0,2500:0:0:0:0:\n";
        let d = parse_osu(osu);
        assert_eq!(d.mode(), 3);
        let m = osu_metadata(&d);
        assert_eq!(m.song_name, "Song");
        assert_eq!(m.time_changes[0].bpm, 120.0);
        assert_eq!(m.play_data.ratings["normal"], 7);
        let c = osu_chart(&d);
        let n = &c.notes["normal"];
        assert_eq!((n[0].data, n[1].data, n[1].length), (0, 3, 500.0));
    }

    #[test]
    fn stepmania_single_holds_and_bpm() {
        let sm = "#TITLE:Steps;\n#ARTIST:Me;\n#OFFSET:0;\n#BPMS:0=120;\n#NOTES:\n     dance-single:\n     Author:\n     Hard:\n     5:\n     0.0,0.0,0.0,0.0,0.0:\n1000\n0200\n0000\n0300\n;\n";
        let d = parse_stepmania(sm);
        let m = stepmania_metadata(&d);
        assert_eq!(m.play_data.difficulties, vec!["Hard"]);
        assert_eq!(m.time_changes[0].bpm, 120.0);
        let c = stepmania_chart(&d);
        let n = &c.notes["Hard"];
        assert_eq!(n.len(), 2);
        assert_eq!((n[0].time, n[0].data), (0.0, 0));
        // A beat is 500 ms: the hold runs from beat 1 to beat 3.
        assert_eq!((n[1].time, n[1].data, n[1].length), (500.0, 1, 1000.0));
    }
}
