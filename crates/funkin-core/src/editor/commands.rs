//! Port of `funkin/ui/debug/charting/commands/*.hx`: every undoable edit.
//!
//! Each variant keeps what it needs to undo itself; `execute` fills in the
//! results (moved notes, removed notes, previous selection) the first time.

use super::util::*;
use super::{ClipboardItems, EditorState, STRUMLINE_SIZE};
use crate::song::{SongEventData, SongNoteData, SongTimeChange};

#[derive(Debug, Clone)]
pub enum Command {
    AddNotes { notes: Vec<SongNoteData>, append: bool },
    RemoveNotes { notes: Vec<SongNoteData> },
    AddEvents { events: Vec<SongEventData>, append: bool },
    RemoveEvents { events: Vec<SongEventData> },
    RemoveItems { notes: Vec<SongNoteData>, events: Vec<SongEventData> },
    /// `MoveNotesCommand` / `MoveEventsCommand` / `MoveItemsCommand`: by `offset` ms and `columns`.
    MoveItems { notes: Vec<SongNoteData>, events: Vec<SongEventData>, offset: f64, columns: i32, moved_notes: Vec<SongNoteData>, moved_events: Vec<SongEventData> },
    /// `ExtendNoteLengthCommand` (ms).
    ExtendNoteLength { note: SongNoteData, new_length: f64 },
    FlipNotes { notes: Vec<SongNoteData>, flipped: Vec<SongNoteData> },
    MirrorNotes { notes: Vec<SongNoteData>, mirrored: Vec<SongNoteData>, mirror_x: bool, mirror_y: bool },
    /// `CutItemsCommand`: the caller puts the items on the clipboard.
    CutItems { notes: Vec<SongNoteData>, events: Vec<SongEventData> },
    /// `PasteItemsCommand`, with the clipboard already read.
    PasteItems { target: f64, clipboard: Option<ClipboardItems>, added_notes: Vec<SongNoteData>, added_events: Vec<SongEventData>, removed_notes: Vec<SongNoteData>, is_redo: bool },
    /// `RemoveStackedNotesCommand`: in `notes`, or the whole chart.
    RemoveStackedNotes { notes: Option<Vec<SongNoteData>>, overlapped: Vec<SongNoteData>, removed: Vec<SongNoteData> },
    SelectItems { notes: Vec<SongNoteData>, events: Vec<SongEventData> },
    DeselectItems { notes: Vec<SongNoteData>, events: Vec<SongEventData> },
    SetItemSelection { notes: Vec<SongNoteData>, events: Vec<SongEventData>, prev_notes: Vec<SongNoteData>, prev_events: Vec<SongEventData> },
    SelectAll { notes: bool, events: bool, prev_notes: Vec<SongNoteData>, prev_events: Vec<SongEventData> },
    DeselectAll { prev_notes: Vec<SongNoteData>, prev_events: Vec<SongEventData> },
    InvertSelection { prev_notes: Vec<SongNoteData>, prev_events: Vec<SongEventData> },
    /// `SelectAllItemsBetweenTimeCommand` / `DeselectAllItemsBetweenTimeCommand`:
    /// everything before (`above`) or after `time`.
    SelectBetweenTime { time: f64, above: bool, select: bool, notes: Vec<SongNoteData>, events: Vec<SongEventData> },
    SwitchDifficulty { prev_difficulty: String, new_difficulty: String, prev_variation: String, new_variation: String },
    AddNewTimeChange { index: usize, time_stamp: f64, previous: Vec<SongTimeChange> },
    ModifyTimeChange { index: usize, time_stamp: f64, bpm: f64, num: u32, den: u32, previous: Option<SongTimeChange> },
    RemoveTimeChange { index: usize, previous: Vec<SongTimeChange> },
    /// `SetFreeplayPreviewCommand` (ms).
    SetFreeplayPreview { start: f64, end: f64, prev: Option<(f64, f64)> },
    /// `SetAudioOffsetCommand`: the instrumental (`None`) or a character's vocals.
    SetAudioOffset { vocals_char: Option<String>, offset: f64, prev: Option<f64> },
}

/// `thx.Floats.ceilTo(v, places)`.
fn ceil_to(v: f64, places: i32) -> f64 {
    let m = 10f64.powi(places);
    (v * m).ceil() / m
}

impl Command {
    pub fn add_notes(notes: Vec<SongNoteData>, append: bool) -> Self {
        Self::AddNotes { notes, append }
    }
    pub fn move_items(notes: Vec<SongNoteData>, events: Vec<SongEventData>, offset: f64, columns: i32) -> Self {
        Self::MoveItems { notes, events, offset, columns, moved_notes: vec![], moved_events: vec![] }
    }
    pub fn flip(notes: Vec<SongNoteData>) -> Self {
        let flipped = flip_notes(&notes);
        Self::FlipNotes { notes, flipped }
    }
    /// `MirrorNotesCommand(notes, mirrorIndividually, flipMiddle, mirrorX, mirrorY)`.
    pub fn mirror(notes: Vec<SongNoteData>, individually: bool, flip_middle: bool, mirror_x: bool, mirror_y: bool) -> Self {
        let mirrored = if individually {
            let (player, opponent): (Vec<_>, Vec<_>) = notes.iter().cloned().partition(|n| n.data < STRUMLINE_SIZE);
            let mut m = vec![];
            if !player.is_empty() {
                m.extend(mirror_notes(&player, flip_middle, mirror_x, mirror_y));
            }
            if !opponent.is_empty() {
                m.extend(mirror_notes(&opponent, flip_middle, mirror_x, mirror_y));
            }
            m
        } else {
            mirror_notes(&notes, flip_middle, mirror_x, mirror_y)
        };
        Self::MirrorNotes { notes, mirrored, mirror_x, mirror_y }
    }
    pub fn paste(target: f64, clipboard: Option<ClipboardItems>) -> Self {
        Self::PasteItems { target, clipboard, added_notes: vec![], added_events: vec![], removed_notes: vec![], is_redo: false }
    }
    pub fn set_selection(notes: Vec<SongNoteData>, events: Vec<SongEventData>) -> Self {
        Self::SetItemSelection { notes, events, prev_notes: vec![], prev_events: vec![] }
    }
    pub fn select_all(notes: bool, events: bool) -> Self {
        Self::SelectAll { notes, events, prev_notes: vec![], prev_events: vec![] }
    }
    pub fn deselect_all() -> Self {
        Self::DeselectAll { prev_notes: vec![], prev_events: vec![] }
    }
    pub fn invert_selection() -> Self {
        Self::InvertSelection { prev_notes: vec![], prev_events: vec![] }
    }
    pub fn select_between(time: f64, above: bool, select: bool) -> Self {
        Self::SelectBetweenTime { time, above, select, notes: vec![], events: vec![] }
    }
    pub fn add_time_change(index: usize, time_stamp: f64) -> Self {
        Self::AddNewTimeChange { index, time_stamp: ceil_to(time_stamp, 4), previous: vec![] }
    }
    pub fn modify_time_change(index: usize, time_stamp: f64, bpm: f64, num: u32, den: u32) -> Self {
        Self::ModifyTimeChange { index, time_stamp: ceil_to(time_stamp, 4), bpm: ceil_to(bpm, 3), num, den, previous: None }
    }

    /// `shouldAddToHistory`.
    pub fn should_add_to_history(&self, s: &EditorState) -> bool {
        use Command::*;
        match self {
            AddNotes { notes, .. } | RemoveNotes { notes } | FlipNotes { notes, .. } => !notes.is_empty(),
            AddEvents { events, .. } | RemoveEvents { events } => !events.is_empty(),
            RemoveItems { notes, events } | CutItems { notes, events } | MoveItems { notes, events, .. } | SelectItems { notes, events } | DeselectItems { notes, events } => {
                !notes.is_empty() || !events.is_empty()
            }
            ExtendNoteLength { note, new_length } => note.length != *new_length,
            MirrorNotes { notes, mirror_x, mirror_y, .. } => (!notes.is_empty() && *mirror_x) || (!mirror_x && *mirror_y && notes.len() > 1),
            PasteItems { added_notes, added_events, removed_notes, .. } => !added_notes.is_empty() || !added_events.is_empty() || !removed_notes.is_empty(),
            RemoveStackedNotes { removed, .. } => !removed.is_empty(),
            SetItemSelection { prev_notes, prev_events, .. } => s.note_selection != *prev_notes || s.event_selection != *prev_events,
            SelectAll { .. } => !s.note_selection.is_empty() || !s.event_selection.is_empty(),
            DeselectAll { prev_notes, prev_events } | InvertSelection { prev_notes, prev_events } => !prev_notes.is_empty() || !prev_events.is_empty(),
            SelectBetweenTime { notes, events, .. } => !notes.is_empty() || !events.is_empty(),
            SwitchDifficulty { prev_difficulty, new_difficulty, prev_variation, new_variation } => prev_variation != new_variation || prev_difficulty != new_difficulty,
            AddNewTimeChange { .. } | RemoveTimeChange { .. } => true,
            ModifyTimeChange { previous, time_stamp, bpm, num, den, .. } => previous
                .as_ref()
                .is_none_or(|p| p.bpm != *bpm || p.time_stamp != *time_stamp || p.time_signature_num != *num || p.time_signature_den != *den),
            SetFreeplayPreview { start, end, prev } => prev.is_none_or(|(a, b)| a != *start || b != *end),
            SetAudioOffset { offset, prev, .. } => prev.is_none_or(|p| p != *offset),
        }
    }

    /// `toString` (the undo / redo menu labels).
    pub fn label(&self) -> String {
        use Command::*;
        let plural = |n: usize, one: &str, many: &str| if n == 1 { one.to_owned() } else { format!("{n} {many}") };
        match self {
            AddNotes { notes, .. } => {
                if notes.len() == 1 {
                    format!("Add {} Note", direction_name(notes[0].data))
                } else {
                    format!("Add {} Notes", notes.len())
                }
            }
            RemoveNotes { notes } => {
                if notes.len() == 1 {
                    format!("Remove {} Note", direction_name(notes[0].data))
                } else {
                    format!("Remove {} Notes", notes.len())
                }
            }
            AddEvents { events, .. } => format!("Add {}", plural(events.len(), "Event", "Events")),
            RemoveEvents { events } => format!("Remove {}", plural(events.len(), "Event", "Events")),
            RemoveItems { notes, events } => format!("Remove {} Items", notes.len() + events.len()),
            MoveItems { notes, events, .. } => {
                if events.is_empty() {
                    format!("Move {} Notes", notes.len())
                } else if notes.is_empty() {
                    format!("Move {} Events", events.len())
                } else {
                    format!("Move {} Items", notes.len() + events.len())
                }
            }
            ExtendNoteLength { note, new_length } => {
                if note.length == 0.0 {
                    "Add Hold to Note".into()
                } else if *new_length == 0.0 {
                    "Remove Hold from Note".into()
                } else {
                    "Extend Hold Note Length".into()
                }
            }
            FlipNotes { notes, .. } => format!("Flip {} Notes", notes.len()),
            MirrorNotes { notes, mirror_x, mirror_y, .. } => format!(
                "Mirror {} on {} Axis",
                if notes.len() > 1 { format!("{} Notes", notes.len()) } else { "Note".into() },
                if *mirror_x { "X" } else if *mirror_y { "Y" } else { "huh?" }
            ),
            CutItems { notes, events } => {
                let len = notes.len() + events.len();
                if notes.is_empty() {
                    format!("Cut {len} Events to Clipboard")
                } else if events.is_empty() {
                    format!("Cut {len} Notes to Clipboard")
                } else {
                    format!("Cut {len} Items to Clipboard")
                }
            }
            PasteItems { clipboard, .. } => {
                let (n, e) = clipboard.as_ref().map(|c| (c.notes.len(), c.events.len())).unwrap_or((0, 0));
                if n == 0 {
                    format!("Paste {} Events", n + e)
                } else if e == 0 {
                    format!("Paste {} Notes", n + e)
                } else {
                    format!("Paste {} Items", n + e)
                }
            }
            RemoveStackedNotes { removed, .. } => {
                if removed.len() == 1 {
                    format!("Remove {} Stacked Note", direction_name(removed[0].data))
                } else {
                    format!("Remove {} Stacked Notes", removed.len())
                }
            }
            SelectItems { notes, events } | SelectBetweenTime { notes, events, select: true, .. } => {
                if notes.is_empty() {
                    if events.len() == 1 { "Select Event".into() } else { format!("Select {} Events", events.len()) }
                } else if events.is_empty() {
                    if notes.len() == 1 { "Select Note".into() } else { format!("Select {} Notes", notes.len()) }
                } else {
                    format!("Select {} Items", notes.len() + events.len())
                }
            }
            DeselectItems { notes, events } | SelectBetweenTime { notes, events, .. } => format!("Deselect {} Items", notes.len() + events.len()),
            SetItemSelection { notes, events, .. } => format!("Select {} Items", notes.len() + events.len()),
            SelectAll { notes, events, .. } => match (notes, events) {
                (true, false) => "Select All Notes".into(),
                (false, true) => "Select All Events".into(),
                (true, true) => "Select All Notes and Events".into(),
                _ => "Select Nothing (Huh?)".into(),
            },
            DeselectAll { .. } => "Deselect All Items".into(),
            InvertSelection { .. } => "Invert Selected Items".into(),
            SwitchDifficulty { new_difficulty, new_variation, .. } => format!("Switch Difficulty to {new_difficulty} ({new_variation})"),
            AddNewTimeChange { index, time_stamp, .. } => format!("Added new TimeChange {} at {}", index + 1, time_stamp),
            ModifyTimeChange { index, time_stamp, bpm, num, den, .. } => format!("TimeChange {index}: {time_stamp} ms : BPM: {bpm} in {num}/{den}"),
            RemoveTimeChange { index, previous } => match previous.get(*index) {
                Some(t) => format!("TimeChange {index} : {} ms : BPM: {} in {}/{} removed", t.time_stamp, t.bpm, t.time_signature_num, t.time_signature_den),
                None => "huh?".into(),
            },
            SetFreeplayPreview { .. } => "Set Freeplay Preview".into(),
            SetAudioOffset { vocals_char: None, offset, .. } => format!("Set Inst. Audio Offset to {offset}"),
            SetAudioOffset { vocals_char: Some(c), offset, .. } => format!("Set {c} Vocals Offset to {offset}"),
        }
    }

    pub fn execute(&mut self, s: &mut EditorState) {
        use Command::*;
        match self {
            AddNotes { notes, append } => {
                s.notes_mut().extend(notes.iter().cloned());
                if *append {
                    s.note_selection.extend(notes.iter().cloned());
                } else {
                    s.note_selection = notes.clone();
                    s.event_selection.clear();
                }
                s.sfx.push("noteLay");
                s.dirty = true;
                s.sort_chart_data();
            }
            RemoveNotes { notes } => {
                if notes.is_empty() {
                    return;
                }
                let left = subtract_notes(s.notes(), notes);
                *s.notes_mut() = left;
                s.note_selection.clear();
                s.event_selection.clear();
                s.sfx.push("noteErase");
                s.dirty = true;
                s.sort_chart_data();
            }
            AddEvents { events, append } => {
                s.events_mut().extend(events.iter().cloned());
                if *append {
                    s.event_selection.extend(events.iter().cloned());
                } else {
                    s.note_selection.clear();
                    s.event_selection = events.clone();
                }
                s.sfx.push("noteLay");
                s.dirty = true;
                s.sort_chart_data();
            }
            RemoveEvents { events } => {
                if events.is_empty() {
                    return;
                }
                let left = subtract_events(s.events(), events);
                *s.events_mut() = left;
                s.event_selection.clear();
                s.sfx.push("noteErase");
                s.dirty = true;
                s.sort_chart_data();
            }
            RemoveItems { notes, events } => {
                if notes.is_empty() && events.is_empty() {
                    return;
                }
                let left = subtract_notes(s.notes(), notes);
                *s.notes_mut() = left;
                let left = subtract_events(s.events(), events);
                *s.events_mut() = left;
                s.note_selection.clear();
                s.event_selection.clear();
                s.sfx.push("noteErase");
                s.dirty = true;
                s.sort_chart_data();
            }
            MoveItems { notes, events, offset, columns, moved_notes, moved_events } => {
                let left = subtract_notes(s.notes(), notes);
                *s.notes_mut() = left;
                let left = subtract_events(s.events(), events);
                *s.events_mut() = left;
                let max = s.max_item_time();
                *moved_notes = notes
                    .iter()
                    .map(|n| {
                        let mut r = n.clone();
                        r.time = (r.time + *offset).clamp(0.0, max.max(0.0));
                        r.data = swap_column((swap_column(r.data) + *columns).clamp(0, STRUMLINE_SIZE * 2 - 1));
                        r
                    })
                    .collect();
                *moved_events = events.iter().map(|e| SongEventData { time: (e.time + *offset).clamp(0.0, max.max(0.0)), ..e.clone() }).collect();
                s.notes_mut().extend(moved_notes.iter().cloned());
                s.events_mut().extend(moved_events.iter().cloned());
                s.note_selection = moved_notes.clone();
                s.event_selection = moved_events.clone();
                s.sfx.push("noteLay");
                s.dirty = true;
                s.sort_chart_data();
            }
            ExtendNoteLength { note, new_length } => {
                set_note_length(s, note, *new_length);
                s.dirty = true;
                s.sort_chart_data();
            }
            FlipNotes { notes, flipped } | MirrorNotes { notes, mirrored: flipped, .. } => {
                let left = subtract_notes(s.notes(), notes);
                *s.notes_mut() = left;
                s.notes_mut().extend(flipped.iter().cloned());
                s.note_selection = flipped.clone();
                s.event_selection.clear();
                s.dirty = true;
                s.sort_chart_data();
            }
            CutItems { notes, events } => {
                let left = subtract_notes(s.notes(), notes);
                *s.notes_mut() = left;
                let left = subtract_events(s.events(), events);
                *s.events_mut() = left;
                s.note_selection.clear();
                s.event_selection.clear();
                s.dirty = true;
                s.sort_chart_data();
            }
            PasteItems { target, clipboard, added_notes, added_events, removed_notes, is_redo } => {
                let Some(clip) = clipboard.as_ref() else {
                    s.notice(super::NoticeLevel::Error, "Failed to Paste", "Could not parse clipboard contents.");
                    return;
                };
                let step_cutoff = s.conductor.time_in_steps(s.song_length_ms()) - 1.0;
                let ms_cutoff = s.conductor.step_time_in_ms(step_cutoff);
                let t = target.trunc();
                *added_notes = clamp_notes(offset_notes(&clip.notes, t), 0.0, ms_cutoff);
                *added_events = clamp_events(offset_events(&clip.events, t), 0.0, ms_cutoff);
                removed_notes.clear();
                let merged = concat_overwrite(s.notes(), added_notes, removed_notes, 0.0, &s.conductor);
                *s.notes_mut() = merged;
                s.events_mut().extend(added_events.iter().cloned());
                s.note_selection = added_notes.clone();
                s.event_selection = added_events.clone();
                s.dirty = true;
                s.sort_chart_data();
                let title = if *is_redo { "Redone Paste Successfully" } else { "Paste Successful" };
                let (level, msg) = match removed_notes.len() {
                    1 => (super::NoticeLevel::Warning, "But 1 overlapped note was overwritten.".to_owned()),
                    n if n > 1 => (super::NoticeLevel::Warning, format!("But {n} overlapped notes were overwritten.")),
                    _ if *is_redo => (super::NoticeLevel::Success, "Successfully placed pasted note(s) back.".to_owned()),
                    _ => (super::NoticeLevel::Success, "Successfully pasted clipboard contents.".to_owned()),
                };
                s.notice(level, title, &msg);
                *is_redo = false;
            }
            RemoveStackedNotes { notes, overlapped, removed } => {
                let is_selection = notes.is_some();
                let source = notes.clone().unwrap_or_else(|| s.notes().to_vec());
                if source.is_empty() {
                    return;
                }
                overlapped.clear();
                *removed = list_stacked_notes(&source, s.stacked_note_threshold, false, Some(overlapped), &s.conductor);
                if removed.is_empty() {
                    return;
                }
                // Remove one copy per stacked note (the overlapped one stays).
                let mut left = s.notes().to_vec();
                for r in removed.iter() {
                    if let Some(i) = left.iter().rposition(|n| note_eq(n, r)) {
                        left.remove(i);
                    }
                }
                *s.notes_mut() = left;
                s.note_selection = if is_selection { overlapped.clone() } else { vec![] };
                s.event_selection.clear();
                s.sfx.push("noteErase");
                s.dirty = true;
                s.sort_chart_data();
            }
            SelectItems { notes, events } => {
                s.note_selection.extend(notes.iter().cloned());
                s.event_selection.extend(events.iter().cloned());
                let (n, e) = (notes.clone(), events.clone());
                s.adopt_single_selection(&n, &e);
            }
            DeselectItems { notes, events } => {
                s.note_selection = subtract_notes(&s.note_selection, notes);
                s.event_selection = subtract_events(&s.event_selection, events);
            }
            SetItemSelection { notes, events, prev_notes, prev_events } => {
                *prev_notes = std::mem::replace(&mut s.note_selection, notes.clone());
                *prev_events = std::mem::replace(&mut s.event_selection, events.clone());
                let (n, e) = (notes.clone(), events.clone());
                s.adopt_single_selection(&n, &e);
            }
            SelectAll { notes, events, prev_notes, prev_events } => {
                *prev_notes = std::mem::take(&mut s.note_selection);
                *prev_events = std::mem::take(&mut s.event_selection);
                if *notes {
                    s.note_selection = s.notes().to_vec();
                }
                if *events {
                    s.event_selection = s.events().to_vec();
                }
            }
            DeselectAll { prev_notes, prev_events } => {
                *prev_notes = std::mem::take(&mut s.note_selection);
                *prev_events = std::mem::take(&mut s.event_selection);
            }
            InvertSelection { prev_notes, prev_events } => {
                *prev_notes = std::mem::take(&mut s.note_selection);
                *prev_events = std::mem::take(&mut s.event_selection);
                s.note_selection = subtract_notes(s.notes(), prev_notes);
                s.event_selection = subtract_events(s.events(), prev_events);
            }
            SelectBetweenTime { time, above, select, notes, events } => {
                notes.clear();
                events.clear();
                if *above {
                    notes.extend(s.notes().iter().take_while(|n| n.time < *time).cloned());
                    events.extend(s.events().iter().take_while(|e| e.time < *time).cloned());
                } else {
                    notes.extend(s.notes().iter().rev().take_while(|n| n.time > *time).cloned());
                    events.extend(s.events().iter().rev().take_while(|e| e.time > *time).cloned());
                }
                if *select {
                    s.note_selection.extend(notes.iter().cloned());
                    s.event_selection.extend(events.iter().cloned());
                    let (n, e) = (notes.clone(), events.clone());
                    s.adopt_single_selection(&n, &e);
                } else {
                    s.note_selection = subtract_notes(&s.note_selection, notes);
                    s.event_selection = subtract_events(&s.event_selection, events);
                }
            }
            SwitchDifficulty { new_difficulty, new_variation, .. } => {
                let (v, d) = (new_variation.clone(), new_difficulty.clone());
                s.select(&v, &d);
            }
            AddNewTimeChange { index, time_stamp, previous } => {
                let tcs = &mut s.metadata_mut().time_changes;
                *previous = tcs.clone();
                if tcs.is_empty() {
                    tcs.push(SongTimeChange::new(0.0, 100.0));
                } else {
                    let i = (*index).min(tcs.len() - 1);
                    let base = tcs[i].clone();
                    let mut tc = SongTimeChange::new(*time_stamp, base.bpm);
                    tc.time_signature_num = base.time_signature_num;
                    tc.time_signature_den = base.time_signature_den;
                    tcs.insert(i + 1, tc);
                }
                time_changes_changed(s);
            }
            ModifyTimeChange { index, time_stamp, bpm, num, den, previous } => {
                let len = s.song_length_ms();
                let tcs = &mut s.metadata_mut().time_changes;
                if tcs.is_empty() {
                    *previous = None;
                    tcs.push(SongTimeChange::new(0.0, *bpm));
                } else if let Some(tc) = tcs.get(*index).cloned() {
                    *previous = Some(tc);
                    let lo = if *index > 0 { tcs[*index - 1].time_stamp + 1.0 } else { 0.0 };
                    let hi = tcs.get(*index + 1).map_or(len, |t| t.time_stamp) - 1.0;
                    let t = &mut tcs[*index];
                    t.bpm = *bpm;
                    // The first change always starts at 0.
                    t.time_stamp = if *index == 0 { t.time_stamp } else { time_stamp.clamp(lo, hi.max(lo)) };
                    t.time_signature_num = *num;
                    t.time_signature_den = *den;
                    t.beat_time = None;
                }
                time_changes_changed(s);
            }
            RemoveTimeChange { index, previous } => {
                let tcs = &mut s.metadata_mut().time_changes;
                *previous = tcs.clone();
                if tcs.is_empty() {
                    tcs.push(SongTimeChange::new(0.0, 100.0));
                } else if *index < tcs.len() && tcs.len() > 1 {
                    tcs.remove(*index);
                }
                time_changes_changed(s);
            }
            SetFreeplayPreview { start, end, prev } => {
                let pd = &mut s.metadata_mut().play_data;
                *prev = Some((pd.preview_start, pd.preview_end));
                pd.preview_start = *start;
                pd.preview_end = *end;
                s.dirty = true;
            }
            SetAudioOffset { vocals_char, offset, prev } => {
                let o = s.metadata_mut().offsets.get_or_insert_with(Default::default);
                match vocals_char {
                    None => {
                        *prev = Some(o.instrumental);
                        o.instrumental = *offset;
                    }
                    Some(c) => {
                        *prev = Some(o.vocals.get(c.as_str()).copied().unwrap_or(0.0));
                        o.vocals.insert(c.clone(), *offset);
                    }
                }
                s.remap();
                s.dirty = true;
                s.audio_version += 1;
            }
        }
    }

    pub fn undo(&mut self, s: &mut EditorState) {
        use Command::*;
        match self {
            AddNotes { notes, .. } => {
                let left = subtract_notes(s.notes(), notes);
                *s.notes_mut() = left;
                s.note_selection.clear();
                s.event_selection.clear();
                s.sfx.push("undo");
                s.dirty = true;
                s.sort_chart_data();
            }
            RemoveNotes { notes } => {
                if notes.is_empty() {
                    return;
                }
                s.notes_mut().extend(notes.iter().cloned());
                s.note_selection = notes.clone();
                s.event_selection.clear();
                s.sfx.push("undo");
                s.dirty = true;
                s.sort_chart_data();
            }
            AddEvents { events, .. } => {
                let left = subtract_events(s.events(), events);
                *s.events_mut() = left;
                s.note_selection.clear();
                s.event_selection.clear();
                s.sfx.push("undo");
                s.dirty = true;
                s.sort_chart_data();
            }
            RemoveEvents { events } => {
                s.events_mut().extend(events.iter().cloned());
                s.note_selection.clear();
                s.event_selection = events.clone();
                s.sfx.push("undo");
                s.dirty = true;
                s.sort_chart_data();
            }
            RemoveItems { notes, events } | CutItems { notes, events } => {
                s.notes_mut().extend(notes.iter().cloned());
                s.events_mut().extend(events.iter().cloned());
                s.note_selection = notes.clone();
                s.event_selection = events.clone();
                s.sfx.push("undo");
                s.dirty = true;
                s.sort_chart_data();
            }
            MoveItems { notes, events, moved_notes, moved_events, .. } => {
                let left = subtract_notes(s.notes(), moved_notes);
                *s.notes_mut() = left;
                let left = subtract_events(s.events(), moved_events);
                *s.events_mut() = left;
                s.notes_mut().extend(notes.iter().cloned());
                s.events_mut().extend(events.iter().cloned());
                s.note_selection = notes.clone();
                s.event_selection = events.clone();
                s.dirty = true;
                s.sort_chart_data();
            }
            ExtendNoteLength { note, new_length } => {
                let mut cur = note.clone();
                cur.length = *new_length;
                s.sfx.push("undo");
                set_note_length(s, &cur, note.length);
                s.dirty = true;
                s.sort_chart_data();
            }
            FlipNotes { notes, flipped } | MirrorNotes { notes, mirrored: flipped, .. } => {
                let left = subtract_notes(s.notes(), flipped);
                *s.notes_mut() = left;
                s.notes_mut().extend(notes.iter().cloned());
                s.note_selection = notes.clone();
                s.event_selection.clear();
                s.dirty = true;
                s.sort_chart_data();
            }
            PasteItems { added_notes, added_events, removed_notes, is_redo, .. } => {
                s.sfx.push("undo");
                let mut left = subtract_notes(s.notes(), added_notes);
                left.extend(removed_notes.iter().cloned());
                *s.notes_mut() = left;
                let left = subtract_events(s.events(), added_events);
                *s.events_mut() = left;
                s.event_selection.clear();
                s.note_selection = removed_notes.clone();
                s.dirty = true;
                s.sort_chart_data();
                *is_redo = true;
            }
            RemoveStackedNotes { overlapped, removed, .. } => {
                if removed.is_empty() {
                    return;
                }
                s.notes_mut().extend(removed.iter().cloned());
                let mut sel = overlapped.clone();
                sel.extend(removed.iter().cloned());
                s.note_selection = sel;
                s.event_selection.clear();
                s.sfx.push("undo");
                s.dirty = true;
                s.sort_chart_data();
            }
            SelectItems { notes, events } => {
                s.note_selection = subtract_notes(&s.note_selection, notes);
                s.event_selection = subtract_events(&s.event_selection, events);
            }
            DeselectItems { notes, events } => {
                s.note_selection.extend(notes.iter().cloned());
                s.event_selection.extend(events.iter().cloned());
            }
            SetItemSelection { prev_notes, prev_events, .. }
            | SelectAll { prev_notes, prev_events, .. }
            | DeselectAll { prev_notes, prev_events }
            | InvertSelection { prev_notes, prev_events } => {
                s.note_selection = prev_notes.clone();
                s.event_selection = prev_events.clone();
            }
            SelectBetweenTime { select, notes, events, .. } => {
                if *select {
                    s.note_selection = subtract_notes(&s.note_selection, notes);
                    s.event_selection = subtract_events(&s.event_selection, events);
                } else {
                    s.note_selection.extend(notes.iter().cloned());
                    s.event_selection.extend(events.iter().cloned());
                }
            }
            SwitchDifficulty { prev_difficulty, prev_variation, .. } => {
                let (v, d) = (prev_variation.clone(), prev_difficulty.clone());
                s.select(&v, &d);
            }
            AddNewTimeChange { previous, .. } | RemoveTimeChange { previous, .. } => {
                let p = if previous.is_empty() { vec![SongTimeChange::new(0.0, 100.0)] } else { previous.clone() };
                s.metadata_mut().time_changes = p;
                time_changes_changed(s);
            }
            ModifyTimeChange { index, previous, .. } => {
                let tcs = &mut s.metadata_mut().time_changes;
                if let (Some(p), Some(t)) = (previous.as_ref(), tcs.get_mut(*index)) {
                    *t = p.clone();
                }
                time_changes_changed(s);
            }
            SetFreeplayPreview { prev, .. } => {
                if let Some((a, b)) = *prev {
                    let pd = &mut s.metadata_mut().play_data;
                    pd.preview_start = a;
                    pd.preview_end = b;
                }
                s.dirty = true;
            }
            SetAudioOffset { vocals_char, prev, .. } => {
                let p = prev.unwrap_or(0.0);
                let o = s.metadata_mut().offsets.get_or_insert_with(Default::default);
                match vocals_char {
                    None => o.instrumental = p,
                    Some(c) => {
                        o.vocals.insert(c.clone(), p);
                    }
                }
                s.remap();
                s.dirty = true;
                s.audio_version += 1;
            }
        }
    }
}

/// Find `note` in the chart (and the selection) and set its hold length.
fn set_note_length(s: &mut EditorState, note: &SongNoteData, length: f64) {
    if let Some(n) = s.notes_mut().iter_mut().find(|n| note_eq(n, note)) {
        n.length = length;
    }
    for n in s.note_selection.iter_mut().filter(|n| note_eq(n, note)) {
        n.length = length;
    }
}

/// After any time change command: remap the conductor, refit the grid.
fn time_changes_changed(s: &mut EditorState) {
    s.remap();
    let len = s.song_length_ms;
    s.set_song_length_ms(len);
    s.dirty = true;
}
