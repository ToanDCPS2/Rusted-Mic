use super::*;
use crate::song::fnfc::ChartFile;
use crate::song::SongRegistry;

fn note(time: f64, data: i32, length: f64) -> SongNoteData {
    SongNoteData { time, data, length, kind: None, params: vec![] }
}

fn event(time: f64, kind: &str, value: Value) -> SongEventData {
    SongEventData { time, event_kind: kind.into(), value }
}

fn editor_with(notes: Vec<SongNoteData>) -> EditorState {
    let mut s = EditorState::new_song("test-song");
    s.set_song_length_ms(60_000.0);
    *s.notes_mut() = notes;
    s.sort_chart_data();
    s
}

#[test]
fn new_song_round_trips_through_fnfc() {
    let mut s = editor_with(vec![]);
    // Loading needs an instrumental; its bytes are carried as they are.
    s.song.inst.insert(DEFAULT_VARIATION.into(), b"OggS not really".to_vec());
    s.perform(Command::add_notes(vec![note(500.0, 0, 0.0), note(1000.0, 5, 250.0)], false));
    s.perform(Command::AddEvents {
        events: vec![event(0.0, "FocusCamera", serde_json::json!({ "char": 1 }))],
        append: false,
    });
    s.prepare_save();
    let bytes = s.song.write_fnfc().unwrap();
    let (back, warnings) = ChartFile::read_fnfc(&bytes).unwrap();
    assert!(warnings.iter().all(|w| w.contains("vocals")), "{warnings:?}");
    assert_eq!(back.song_id, "test-song");
    assert_eq!(back.metadata, s.song.metadata);
    assert_eq!(back.charts, s.song.charts);
    // Saving again gives the same bytes for every JSON entry.
    let mut again = back.clone();
    let a: Vec<_> = s.song.entries();
    let b: Vec<_> = again.entries();
    assert_eq!(a, b);
}

#[test]
fn json_round_trip_is_identical() {
    let mut s = editor_with(vec![]);
    s.perform(Command::add_notes(vec![note(10.0, 3, 0.0), note(20.0, 7, 100.0)], false));
    s.prepare_save();
    let meta = s.metadata().unwrap().clone();
    let chart = s.chart().unwrap().clone();
    let meta_text = meta.serialize_json();
    let chart_text = chart.serialize_json();
    let meta2 = SongMetadata::parse_json(&meta_text, "test-song", DEFAULT_VARIATION).unwrap();
    let chart2 = SongChartData::parse_json(&chart_text, "test-song", DEFAULT_VARIATION).unwrap();
    assert_eq!(meta, meta2);
    assert_eq!(chart, chart2);
    assert_eq!(meta2.serialize_json(), meta_text);
    assert_eq!(chart2.serialize_json(), chart_text);
    // V-Slice's writer: one-space indent.
    assert!(chart_text.starts_with("{\n \""), "{chart_text}");
}

#[test]
fn undo_redo_add_remove_notes() {
    let mut s = editor_with(vec![]);
    s.perform(Command::add_notes(vec![note(100.0, 1, 0.0)], false));
    assert_eq!(s.notes().len(), 1);
    assert_eq!(s.note_selection.len(), 1);
    s.perform(Command::RemoveNotes { notes: vec![note(100.0, 1, 0.0)] });
    assert!(s.notes().is_empty());
    s.undo();
    assert_eq!(s.notes().len(), 1);
    s.undo();
    assert!(s.notes().is_empty());
    s.redo();
    s.redo();
    assert!(s.notes().is_empty());
    assert!(s.dirty);
}

#[test]
fn move_flip_mirror_and_undo() {
    let start = vec![note(0.0, 0, 0.0), note(500.0, 1, 0.0), note(1000.0, 6, 0.0)];
    let mut s = editor_with(start.clone());
    s.perform(Command::move_items(start.clone(), vec![], 250.0, 0));
    let times: Vec<f64> = s.notes().iter().map(|n| n.time).collect();
    assert_eq!(times, vec![250.0, 750.0, 1250.0]);
    s.undo();
    assert_eq!(s.notes(), &start[..]);

    s.perform(Command::flip(start.clone()));
    let data: Vec<i32> = s.notes().iter().map(|n| n.data).collect();
    assert_eq!(data, vec![4, 5, 2]);
    s.undo();
    assert_eq!(s.notes(), &start[..]);

    s.perform(Command::mirror(start.clone(), false, false, true, false));
    let data: Vec<i32> = s.notes().iter().map(|n| n.data).collect();
    assert_eq!(data, vec![3, 2, 5]);
    s.undo();
    assert_eq!(s.notes(), &start[..]);
}

#[test]
fn cut_and_paste() {
    let start = vec![note(1000.0, 0, 0.0), note(1500.0, 2, 0.0)];
    let mut s = editor_with(start.clone());
    let clip = ClipboardItems {
        valid: Some(true),
        notes: util::build_note_clipboard(&start, None),
        events: vec![],
    };
    let text = clip.to_json();
    assert_eq!(ClipboardItems::from_json(&text).unwrap(), clip);
    s.perform(Command::CutItems { notes: start.clone(), events: vec![] });
    assert!(s.notes().is_empty());
    s.perform(Command::paste(4000.0, Some(clip)));
    let times: Vec<f64> = s.notes().iter().map(|n| n.time).collect();
    assert_eq!(times, vec![4000.0, 4500.0]);
    s.undo();
    s.undo();
    assert_eq!(s.notes(), &start[..]);
}

#[test]
fn stacked_notes_and_selection() {
    let mut s = editor_with(vec![note(100.0, 0, 0.0), note(100.0, 0, 0.0), note(200.0, 1, 0.0)]);
    s.perform(Command::RemoveStackedNotes { notes: None, overlapped: vec![], removed: vec![] });
    assert_eq!(s.notes().len(), 2);
    s.undo();
    assert_eq!(s.notes().len(), 3);

    s.perform(Command::select_all(true, false));
    assert_eq!(s.note_selection.len(), 3);
    s.perform(Command::invert_selection());
    assert!(s.note_selection.is_empty());
    s.undo();
    assert_eq!(s.note_selection.len(), 3);
}

#[test]
fn time_changes() {
    let mut s = editor_with(vec![]);
    s.perform(Command::add_time_change(1, 4000.0));
    assert_eq!(s.metadata().unwrap().time_changes.len(), 2);
    s.perform(Command::modify_time_change(1, 4000.0, 150.0, 3, 4));
    assert_eq!(s.metadata().unwrap().time_changes[1].bpm, 150.0);
    s.undo();
    s.undo();
    assert_eq!(s.metadata().unwrap().time_changes.len(), 1);
}

#[test]
fn snapping() {
    let mut s = editor_with(vec![]);
    assert_eq!(s.snap_quant(), 16);
    s.change_snap(-1);
    assert_eq!(s.snap_quant(), 12);
    s.change_snap(1);
    s.change_snap(1);
    assert_eq!(s.snap_quant(), 20);
}

#[test]
fn grid_columns() {
    // Opponent on the left, player on the right, events last.
    assert_eq!(util::swap_column(0), 4);
    assert_eq!(util::swap_column(4), 0);
    assert_eq!(util::swap_column(7), 3);
    assert_eq!(util::swap_column(9), 9);
}

/// Every base-game song: registry -> .fnfc -> back, charts unchanged.
/// Needs the real game: `RUSTED_MIC_TEST_ASSETS=<install>/assets`.
#[test]
fn base_game_songs_round_trip() {
    let Some(root) = std::env::var_os("RUSTED_MIC_TEST_ASSETS") else { return };
    let registry = SongRegistry::new(std::path::PathBuf::from(root));
    let ids = registry.list_song_ids();
    assert!(!ids.is_empty());
    for id in ids {
        let song = match registry.load_song(&id) {
            Ok(s) => s,
            Err(_) => continue,
        };
        // Charts and metadata only: audio is checked for a couple of songs below.
        let mut file = ChartFile { song_id: id.clone(), ..Default::default() };
        file.inst.insert(DEFAULT_VARIATION.into(), b"OggS".to_vec());
        for (v, var) in &song.variations {
            file.metadata.insert(v.clone(), var.metadata.clone());
            file.charts.insert(v.clone(), var.chart.clone());
            let inst = crate::song::fnfc::editor_instrumental_id(&var.metadata, v);
            let key = if inst.is_empty() { DEFAULT_VARIATION.to_owned() } else { inst };
            file.inst.insert(key, b"OggS".to_vec());
        }
        let original = file.clone();
        let bytes = file.write_fnfc().unwrap();
        let (back, warnings) = ChartFile::read_fnfc(&bytes).unwrap();
        assert!(warnings.iter().all(|w| w.contains("vocals")), "{id}: {warnings:?}");
        for (v, chart) in &original.charts {
            let b = &back.charts[v];
            assert_eq!(b.notes, chart.notes, "{id} {v} notes");
            assert_eq!(b.events, chart.events, "{id} {v} events");
            assert_eq!(b.scroll_speed, chart.scroll_speed, "{id} {v} scroll speed");
        }
        for (v, meta) in &original.metadata {
            let b = &back.metadata[v];
            assert_eq!(b.play_data, meta.play_data, "{id} {v} play data");
            assert_eq!(b.time_changes, meta.time_changes, "{id} {v} time changes");
            assert_eq!(b.song_name, meta.song_name, "{id} {v}");
        }
        // Re-saving what was loaded gives the same file contents.
        let mut again = back.clone();
        let (a, b) = (file.entries(), again.entries());
        assert_eq!(a.len(), b.len(), "{id}");
        for ((na, da), (nb, db)) in a.iter().zip(b.iter()) {
            assert_eq!(na, nb, "{id}");
            assert_eq!(String::from_utf8_lossy(da), String::from_utf8_lossy(db), "{id} {na}");
        }
    }

    for id in ["bopeebo", "tutorial"] {
        let mut file = ChartFile::from_registry(&registry, id).unwrap();
        assert!(!file.inst.is_empty(), "{id}: no instrumental");
        let bytes = file.write_fnfc().unwrap();
        let (back, warnings) = ChartFile::read_fnfc(&bytes).unwrap();
        assert!(warnings.iter().all(|w| w.contains("vocals")), "{id}: {warnings:?}");
        assert_eq!(back.inst, file.inst);
        assert_eq!(back.vocals, file.vocals);
        assert_eq!(back.charts, file.charts);
    }
}
