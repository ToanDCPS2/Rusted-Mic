//! Ports of `SongDataUtils` / `SongNoteDataUtils` and the editor's small helpers.

use super::STRUMLINE_SIZE;
use crate::conductor::Conductor;
use crate::song::{SongEventData, SongNoteData};

/// Note equality as the editor uses it: same time, lane, length, kind and params
/// (an empty kind and no kind are the same).
pub fn note_eq(a: &SongNoteData, b: &SongNoteData) -> bool {
    a.time == b.time && a.data == b.data && a.length == b.length && a.kind() == b.kind() && a.params == b.params
}

/// `subtractNotes`.
pub fn subtract_notes(notes: &[SongNoteData], sub: &[SongNoteData]) -> Vec<SongNoteData> {
    notes.iter().filter(|n| !sub.iter().any(|s| note_eq(s, n))).cloned().collect()
}

/// `subtractEvents`.
pub fn subtract_events(events: &[SongEventData], sub: &[SongEventData]) -> Vec<SongEventData> {
    events.iter().filter(|e| !sub.contains(e)).cloned().collect()
}

/// `offsetSongNoteData` (params are dropped, as in the original).
pub fn offset_notes(notes: &[SongNoteData], offset: f64) -> Vec<SongNoteData> {
    notes
        .iter()
        .map(|n| SongNoteData { time: n.time + offset, data: n.data, length: n.length, kind: n.kind.clone(), params: vec![] })
        .collect()
}

/// `offsetSongEventData`.
pub fn offset_events(events: &[SongEventData], offset: f64) -> Vec<SongEventData> {
    events.iter().map(|e| SongEventData { time: e.time + offset, ..e.clone() }).collect()
}

/// `clampSongNoteData`.
pub fn clamp_notes(notes: Vec<SongNoteData>, start: f64, end: f64) -> Vec<SongNoteData> {
    notes.into_iter().filter(|n| n.time >= start && n.time <= end).collect()
}

/// `clampSongEventData`.
pub fn clamp_events(events: Vec<SongEventData>, start: f64, end: f64) -> Vec<SongEventData> {
    events.into_iter().filter(|e| e.time >= start && e.time <= end).collect()
}

/// `flipNotes`: player lanes to the opponent and back.
pub fn flip_notes(notes: &[SongNoteData]) -> Vec<SongNoteData> {
    let s = STRUMLINE_SIZE;
    notes
        .iter()
        .map(|n| SongNoteData { data: if n.data < s { n.data + s } else { n.data - s }, params: vec![], ..n.clone() })
        .collect()
}

/// `mirrorNotes`.
pub fn mirror_notes(notes: &[SongNoteData], flip: bool, mirror_x: bool, mirror_y: bool) -> Vec<SongNoteData> {
    let s = STRUMLINE_SIZE;
    if notes.is_empty() {
        return vec![];
    }
    let (mut min_t, mut max_t) = (notes[0].time, notes[0].time);
    let (mut min_s, mut max_s) = (notes[0].data, notes[0].data);
    for n in notes {
        if flip {
            if n.data < min_s {
                min_s = n.data;
            } else if n.data > max_s {
                max_s = n.data;
            }
        }
        if n.time < min_t {
            min_t = n.time;
        } else if n.time > max_t {
            max_t = n.time;
        }
    }
    let mid = min_t + (max_t - min_t) / 2.0;
    let notes = if flip && min_s < s && s < max_s { flip_notes(notes) } else { notes.to_vec() };
    notes
        .into_iter()
        .map(|n| {
            let mut data = n.data;
            let mut time = n.time;
            if mirror_x {
                data = if data < s { s - 1 - data } else { s + s * 2 - 1 - data };
            }
            if mirror_y {
                if time < mid {
                    time += (mid - time) * 2.0;
                } else if time > mid {
                    time -= (time - mid) * 2.0;
                }
            }
            SongNoteData { time, data, params: vec![], ..n }
        })
        .collect()
}

/// `buildNoteClipboard`: sorted, relative to `offset` (the first note by default).
pub fn build_note_clipboard(notes: &[SongNoteData], offset: Option<i64>) -> Vec<SongNoteData> {
    if notes.is_empty() {
        return vec![];
    }
    let mut v = notes.to_vec();
    v.sort_by(|a, b| a.time.total_cmp(&b.time));
    let off = offset.unwrap_or(notes[0].time as i64);
    offset_notes(&v, -(off as f64))
}

/// `buildEventClipboard`.
pub fn build_event_clipboard(events: &[SongEventData], offset: Option<i64>) -> Vec<SongEventData> {
    if events.is_empty() {
        return vec![];
    }
    let mut v = events.to_vec();
    v.sort_by(|a, b| a.time.total_cmp(&b.time));
    let off = offset.unwrap_or(events[0].time as i64);
    offset_events(&v, -(off as f64))
}

/// `doNotesStack`.
pub fn notes_stack(a: &SongNoteData, b: &SongNoteData, threshold: f64, c: &Conductor) -> bool {
    if a.data != b.data {
        false
    } else if threshold == 0.0 {
        (a.time - b.time).abs().floor() < 1.0
    } else {
        (c.time_in_steps(a.time) - c.time_in_steps(b.time)).abs() <= threshold + 0.001
    }
}

/// `listStackedNotes`: notes on top of an earlier one (in 2.5 s chunks).
/// `overlapped` collects the notes they are stacked on.
pub fn list_stacked_notes(
    notes: &[SongNoteData],
    threshold: f64,
    include_overlapped: bool,
    mut overlapped: Option<&mut Vec<SongNoteData>>,
    c: &Conductor,
) -> Vec<SongNoteData> {
    const CHUNK: f64 = 2500.0;
    let mut stacked: Vec<SongNoteData> = vec![];
    let mut chunks: Vec<Vec<&SongNoteData>> = vec![vec![]];
    let mut chunk_time = 0.0;
    for n in notes {
        while n.time >= chunk_time + CHUNK {
            chunk_time += CHUNK;
            chunks.push(vec![]);
        }
        chunks.last_mut().unwrap().push(n);
    }
    for chunk in &chunks {
        for i in 0..chunk.len().saturating_sub(1) {
            for j in i + 1..chunk.len() {
                let (ni, nj) = (chunk[i], chunk[j]);
                if notes_stack(ni, nj, threshold, c) {
                    if !stacked.iter().any(|s| note_eq(s, ni)) {
                        if include_overlapped {
                            stacked.push(ni.clone());
                        }
                        if let Some(o) = overlapped.as_deref_mut() {
                            if !o.iter().any(|s| note_eq(s, ni)) {
                                o.push(ni.clone());
                            }
                        }
                    }
                    if !stacked.iter().any(|s| note_eq(s, nj)) {
                        stacked.push(nj.clone());
                    }
                }
            }
        }
    }
    stacked
}

/// `concatOverwrite`: add `rhs` to `lhs`, a pasted note replacing one it stacks on
/// (if that one isn't longer). Replaced notes go to `overwritten`.
pub fn concat_overwrite(
    lhs: &[SongNoteData],
    rhs: &[SongNoteData],
    overwritten: &mut Vec<SongNoteData>,
    threshold: f64,
    c: &Conductor,
) -> Vec<SongNoteData> {
    if rhs.is_empty() {
        return lhs.to_vec();
    }
    if lhs.is_empty() {
        return rhs.to_vec();
    }
    let mut result = lhs.to_vec();
    for b in rhs {
        let mut overlap = false;
        for (j, a) in lhs.iter().enumerate() {
            if notes_stack(a, b, threshold, c) {
                if a.length <= b.length {
                    overwritten.push(result[j].clone());
                    result[j] = b.clone();
                }
                overlap = true;
                break;
            }
        }
        if !overlap {
            result.push(b.clone());
        }
    }
    result
}

/// `noteDataToGridColumn` / `gridColumnToNoteData` (the same swap): the
/// opponent's lanes are drawn on the left.
pub fn swap_column(input: i32) -> i32 {
    let input = input.max(0);
    let all = STRUMLINE_SIZE * 2 + 1;
    if input >= all {
        all
    } else if input >= STRUMLINE_SIZE {
        input - STRUMLINE_SIZE
    } else {
        input + STRUMLINE_SIZE
    }
}

/// `getDirectionName`.
pub fn direction_name(data: i32) -> &'static str {
    ["Left", "Down", "Up", "Right"][data.rem_euclid(4) as usize]
}

/// `toTitleCase`.
pub fn title_case(s: &str) -> String {
    s.split(' ')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `toLowerKebabCase().sanitize()`.
pub fn kebab_case(s: &str) -> String {
    let mut out = String::new();
    for w in s.trim().split_whitespace() {
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(&w.to_lowercase());
    }
    out.chars().filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect()
}
