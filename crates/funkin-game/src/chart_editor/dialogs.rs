//! The modal dialogs (`ChartEditorDialogHandler`, `dialogs/*.hx`,
//! `data/ui/chart-editor/dialogs/*.xml`). One is up at a time
//! (`ed.dialog`); when it closes, `dialog_closed` moves any wizard along.

use funkin_core::editor::util::title_case;
use funkin_core::editor::NoticeLevel;

use super::panels::{act, names, wrap_lines, Act};
use super::ui::{rgb, Ui, BUTTON_SIZE, PAD, ROW, TITLE_H};
use super::{ChartEditor, DialogKind, MessageKind, WizardKind};

/// Lay out the open dialog.
pub(super) fn run(ed: &mut ChartEditor, ui: &mut Ui, dt: f32, acts: &mut Vec<Act>) {
    let Some(d) = &ed.dialog else { return };
    let mut win = d.win.clone();
    let mut kind = d.kind.clone();
    let closable = d.closable;
    if win.age == 0.0 {
        init_form(ed, &kind);
    }
    ui.modal_backdrop("dialog", 1.0);
    let title = match &kind {
        DialogKind::Welcome => "Chart Editor - New Song".to_owned(),
        DialogKind::UploadChart => "New Chart - Upload Chart".to_owned(),
        DialogKind::ImportChart(f) => format!("Import Chart - {}", import_format(f).0),
        DialogKind::UploadInst => "New Chart - Upload Instrumental".to_owned(),
        DialogKind::UploadVocals { .. } => "New Chart - Upload Vocals".to_owned(),
        DialogKind::SongMetadata { variation, .. } => {
            if variation == "default" {
                "New Chart - Provide Song Metadata".to_owned()
            } else {
                format!("New Chart - Provide Song Metadata ({})", title_case(variation))
            }
        }
        DialogKind::AddVariation => "Add Variation".to_owned(),
        DialogKind::AddDifficulty => "Add Difficulty".to_owned(),
        DialogKind::CloneDifficulty => "Clone Difficulty".to_owned(),
        DialogKind::MoveDifficulty => "Move Difficulty".to_owned(),
        DialogKind::Backup => "Hey! Listen!".to_owned(),
        DialogKind::UserGuide(_) => "Help".to_owned(),
        DialogKind::About => "About".to_owned(),
        DialogKind::Message(MessageKind::Leave) => "Leave Editor".to_owned(),
        DialogKind::Message(MessageKind::RemoveDifficulty(..)) => "Remove Difficulty".to_owned(),
    };
    let shown = ui.begin_window("dialog", &title, &mut win, closable, false, dt);
    let mut close: Option<bool> = None;
    if !win.open {
        // The X: `DialogButton.CANCEL`.
        close = Some(false);
    } else if shown {
        let body = [win.rect[0] + PAD, win.rect[1] + TITLE_H + PAD, win.rect[2] - PAD * 2.0, win.rect[3] - TITLE_H - PAD * 2.0];
        match &mut kind {
            DialogKind::Welcome => welcome(ed, ui, body, acts),
            DialogKind::UploadChart => {
                let label = "Drag and drop a chart file (.fnfc) here, or click to browse.";
                match upload_box(ui, body, label, 24.0, true) {
                    Some(true) => acts.push(act(|ed, _, a| {
                        if let Some(p) = super::open_dialog("Friday Night Funkin' Chart", &["fnfc"]) {
                            super::panels::upload_chart_file(ed, p, a);
                        }
                    })),
                    Some(false) => acts.push(act(move |ed, _, a| {
                        ed.dialog_closed(false, a);
                        if !closable {
                            ed.open_welcome(false);
                        }
                    })),
                    None => {}
                }
            }
            DialogKind::ImportChart(f) => {
                let (_, ext) = import_format(f);
                let label = format!("Drag and drop a chart.{ext} file, or click to browse.");
                match upload_box(ui, body, &label, 24.0, true) {
                    Some(true) => {
                        let f = f.clone();
                        acts.push(act(move |ed, _, a| {
                            let (pretty, ext) = import_format(&f);
                            if let Some(p) = super::open_dialog(&format!("{pretty} Chart"), &[ext]) {
                                super::panels::import_chart_file(ed, &f, p, a);
                            }
                        }));
                    }
                    Some(false) => close = Some(false),
                    None => {}
                }
            }
            DialogKind::UploadInst => match upload_box(ui, body, "Drag and drop an instrumental here, or click to browse.", 24.0, true) {
                Some(true) => acts.push(act(|ed, _, a| {
                    if let Some(p) = super::open_dialog("Audio File (.ogg)", &["ogg"]) {
                        super::panels::upload_inst_file(ed, p, a);
                    }
                })),
                Some(false) => close = Some(false),
                None => {}
            },
            DialogKind::UploadVocals { labels, loaded, .. } => close = upload_vocals(ui, body, labels, *loaded, acts),
            DialogKind::SongMetadata { .. } => close = song_metadata(ed, ui, body, &mut kind, acts),
            DialogKind::AddVariation => close = add_variation(ed, ui, body, acts),
            DialogKind::AddDifficulty => close = add_difficulty(ed, ui, body, acts),
            DialogKind::CloneDifficulty => close = clone_difficulty(ed, ui, body, false, acts),
            DialogKind::MoveDifficulty => close = clone_difficulty(ed, ui, body, true, acts),
            DialogKind::Backup => close = backup(ui, body, acts),
            DialogKind::UserGuide(tab) => user_guide(ed, ui, body, tab),
            DialogKind::About => {
                for l in ["Friday Night Funkin'", "Chart Editor v1.0", "Built by EliteMasterEric", "HaxeUI by Ian Harrigan"] {
                    ui.label_centered(l);
                }
            }
            DialogKind::Message(m) => close = message(ui, body, m, acts),
        }
        ui.end_window(&mut win);
    }
    // Write back (unless something already replaced the dialog).
    if let Some(d) = &mut ed.dialog {
        d.win = win;
        d.kind = kind;
    }
    if let Some(apply) = close {
        acts.push(act(move |ed, _, a| ed.dialog_closed(apply, a)));
    }
}

/// (pretty name, file extension) of an import format (`openImportChartDialog`).
fn import_format(f: &str) -> (&'static str, &'static str) {
    match f {
        "stepmania" => ("StepMania", "sm"),
        "osumania" => ("osu!Mania", "osu"),
        _ => ("FNF Legacy", "json"),
    }
}

/// Set a dialog's form fields up when it opens.
fn init_form(ed: &mut ChartEditor, kind: &DialogKind) {
    let m = ed.s.metadata_or_default();
    match kind {
        DialogKind::AddVariation => {
            for (k, v) in [
                ("av:name", String::new()),
                ("av:song", m.song_name.clone()),
                ("av:artist", m.artist.clone()),
                ("av:charter", m.charter.clone().unwrap_or_default()),
                ("av:stage", m.play_data.stage.clone()),
                ("av:noteStyle", m.play_data.note_style.clone()),
                ("av:album", m.play_data.album.clone().unwrap_or_default()),
                ("av:sticker", m.play_data.sticker_pack.clone().unwrap_or_default()),
                ("av:player", m.play_data.characters.player.clone()),
                ("av:opponent", m.play_data.characters.opponent.clone()),
                ("av:gf", m.play_data.characters.girlfriend.clone()),
            ] {
                ed.form.insert(k, v);
            }
            ed.form_num.insert("av:bpm", m.time_changes.first().map(|t| t.bpm).unwrap_or(100.0));
        }
        DialogKind::AddDifficulty | DialogKind::CloneDifficulty | DialogKind::MoveDifficulty => {
            ed.form.insert("ad:name", String::new());
            ed.form.insert("ad:variation", ed.s.selected_variation.clone());
            ed.form_num.insert("ad:speed", ed.s.scroll_speed());
        }
        _ => {}
    }
}

/// Cancel at the left, then buttons at the right (`<hbox>` with a spacer).
/// Returns the clicked button: 0 = the left one, 1.. = the right ones.
fn button_row(ui: &mut Ui, body: [f32; 4], left: &str, right: &[(&str, bool)]) -> Option<usize> {
    let y = body[1] + body[3] - (ROW - 2.0);
    let mut out = None;
    if !left.is_empty() {
        let w = ui.measure_sized(left, BUTTON_SIZE) + 24.0;
        if ui.button_at([body[0], y, w, ROW - 2.0], left, true) {
            out = Some(0);
        }
    }
    let mut x = body[0] + body[2];
    for (i, (l, en)) in right.iter().enumerate().rev() {
        let w = ui.measure_sized(l, BUTTON_SIZE) + 24.0;
        x -= w;
        if ui.button_at([x, y, w, ROW - 2.0], l, *en) {
            out = Some(i + 1);
        }
        x -= 5.0;
    }
    out
}

/// An `upload-bg` drop box with a centred label and a Cancel button under it.
/// Some(true): the box was clicked; Some(false): Cancel.
fn upload_box(ui: &mut Ui, body: [f32; 4], label: &str, size: f32, cancel: bool) -> Option<bool> {
    let r = [body[0], body[1], body[2], body[3] - if cancel { ROW + 4.0 } else { 0.0 }];
    let clicked = drop_target(ui, r, label, size);
    if clicked {
        return Some(true);
    }
    if cancel && button_row(ui, body, "Cancel", &[]) == Some(0) {
        return Some(false);
    }
    None
}

/// `.upload-bg` (#666666, #444444 hovered) with a 2 px dotted #DDDDDD border.
fn drop_target(ui: &mut Ui, r: [f32; 4], label: &str, size: f32) -> bool {
    let hot = ui.hot(r);
    ui.rect(r, rgb(if hot { 0x444444 } else { 0x666666 }, 1.0));
    ui.dotted(r, 2.0, rgb(0xDDDDDD, 1.0));
    let lines = wrap_lines(ui, label, r[2] - 20.0, size);
    let lh = size * 1.25;
    let mut y = r[1] + (r[3] - lines.len() as f32 * lh) / 2.0;
    for l in &lines {
        let w = ui.measure_sized(l, size);
        ui.text_sized(r[0] + (r[2] - w) / 2.0, y, size, l, rgb(0xFFFFFF, 1.0));
        y += lh;
    }
    ui.click(r)
}

/// A HaxeUI `card`: a titled panel. Returns its content rect.
fn card(ui: &mut Ui, r: [f32; 4], title: &str) -> [f32; 4] {
    let th = ui.th;
    ui.rect(r, th.solid);
    ui.border(r, 1.0, th.field_border);
    ui.text_sized(r[0] + 8.0, r[1] + 6.0, 14.0, title, th.text);
    ui.rect([r[0] + 6.0, r[1] + 26.0, r[2] - 12.0, 1.0], th.rule);
    [r[0] + 8.0, r[1] + 32.0, r[2] - 16.0, r[3] - 40.0]
}

/// A scrolling list of links in `r`: the clicked index.
fn link_list(ui: &mut Ui, id: &str, r: [f32; 4], items: &[(String, bool, String)]) -> Option<usize> {
    let row = ROW - 4.0;
    let max = (items.len() as f32 * row - r[3]).max(0.0);
    let mut scroll = ui.st.scrolls.get(id).copied().unwrap_or(0.0).clamp(0.0, max);
    if ui.hot(r) && ui.input.wheel != 0.0 {
        scroll = (scroll - ui.input.wheel * row).clamp(0.0, max);
        ui.input.wheel = 0.0;
    }
    scroll = (scroll / row).round() * row;
    ui.st.scrolls.insert(id.to_owned(), scroll);
    let (sx, sy, sw) = (ui.x, ui.y, ui.w);
    ui.x = r[0];
    ui.w = r[2];
    let mut out = None;
    for (i, (text, enabled, tip)) in items.iter().enumerate() {
        let y = r[1] + i as f32 * row - scroll;
        if y < r[1] - 0.5 || y + row > r[1] + r[3] + 0.5 {
            continue;
        }
        ui.y = y;
        if ui.link(text, *enabled, tip) {
            out = Some(i);
        }
    }
    ui.x = sx;
    ui.y = sy;
    ui.w = sw;
    out
}

// ----------------------------------------------------------------------
// Welcome (`welcome.xml`, `openWelcomeDialog`)
// ----------------------------------------------------------------------

fn welcome(ed: &mut ChartEditor, ui: &mut Ui, body: [f32; 4], acts: &mut Vec<Act>) {
    let gap = 5.0;
    let cw = (body[2] * 0.25).floor();
    // Open Recent.
    let left = card(ui, [body[0], body[1], cw, body[3]], "Open Recent");
    let recent: Vec<(String, bool, String)> = ed
        .recent
        .iter()
        .map(|p| {
            let exists = p.is_file();
            let modified = std::fs::metadata(p)
                .and_then(|m| m.modified())
                .ok()
                .map(|t| crate::overlay::format_local_time(t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)))
                .unwrap_or_default();
            (super::file_name(p), exists, format!("{}\nLast Modified: {modified}", p.display()))
        })
        .collect();
    let list = [left[0], left[1], left[2], (left[3] * 0.5).floor()];
    if let Some(i) = link_list(ui, "dlg:recent", list, &recent) {
        let p = ed.recent[i].clone();
        acts.push(act(move |ed, _, a| {
            ed.dialog_closed(false, a);
            ed.open_path(p);
        }));
    }
    let bw = ui.measure_sized("Browse for Chart", BUTTON_SIZE) + 24.0;
    if ui.button_at([left[0], list[1] + list[3] + 5.0, bw, ROW - 2.0], "Browse for Chart", true) {
        acts.push(act(|ed, _, a| {
            ed.dialog_closed(false, a);
            ed.open_dialog_kind(DialogKind::UploadChart, false);
        }));
    }
    // Create New / Import Chart.
    let mx = body[0] + cw + gap;
    let half = (body[3] - gap) / 2.0;
    let top = card(ui, [mx, body[1], cw, half], "Create New");
    let (sx, sy, sw) = (ui.x, ui.y, ui.w);
    ui.x = top[0];
    ui.y = top[1];
    ui.w = top[2];
    let mut start: Option<WizardKind> = None;
    for (label, k) in [
        ("Easy/Normal/Hard Only", WizardKind::BasicOnly),
        ("Erect/Nightmare Only", WizardKind::ErectOnly),
        ("Easy/Normal/Hard/Erect/Nightmare", WizardKind::BasicErect),
    ] {
        if ui.link(label, true, "") {
            start = Some(k);
        }
    }
    let bottom = card(ui, [mx, body[1] + half + gap, cw, half], "Import Chart");
    ui.x = bottom[0];
    ui.y = bottom[1];
    ui.w = bottom[2];
    for (label, f) in [("FNF Legacy", "legacy"), ("Osu!Mania", "osumania"), ("StepMania", "stepmania")] {
        if ui.link(label, true, "") {
            start = Some(WizardKind::Import(f.into()));
        }
    }
    ui.x = sx;
    ui.y = sy;
    ui.w = sw;
    if let Some(k) = start {
        acts.push(act(move |ed, _, a| {
            ed.dialog_closed(false, a);
            ed.start_wizard(k, false);
        }));
    }
    // Create From Song.
    let right = card(ui, [mx + cw + gap, body[1], cw, body[3]], "Create From Song");
    let songs: Vec<(String, bool, String)> = ed.song_list.iter().map(|(_, n)| (n.clone(), true, String::new())).collect();
    if let Some(i) = link_list(ui, "dlg:songs", right, &songs) {
        let id = ed.song_list[i].0.clone();
        acts.push(act(move |ed, reg, a| {
            ed.dialog_closed(false, a);
            ed.load_template(reg, &id);
        }));
    }
}

// ----------------------------------------------------------------------
// Upload Vocals (`ChartEditorUploadVocalsDialog`, `upload-vocals.xml`)
// ----------------------------------------------------------------------

fn upload_vocals(ui: &mut Ui, body: [f32; 4], labels: &[String; 2], loaded: bool, acts: &mut Vec<Act>) -> Option<bool> {
    let area = [body[0], body[1], body[2], body[3] - ROW - 4.0];
    let w = (area[2] - 5.0) / 2.0;
    for (i, label) in labels.iter().enumerate() {
        let r = [area[0] + i as f32 * (w + 5.0), area[1], w, area[3]];
        if drop_target(ui, r, label, 16.0) {
            acts.push(act(move |ed, _, _| {
                if let Some(p) = super::open_dialog("Audio File (.ogg)", &["ogg"]) {
                    super::panels::upload_vocals_file(ed, i, p);
                }
            }));
        }
    }
    // "Skip (No Vocals)" goes once vocals are loaded.
    let right: Vec<(&str, bool)> = if loaded { vec![("Continue", true)] } else { vec![("Skip (No Vocals)", true), ("Continue", true)] };
    match button_row(ui, body, "Cancel", &right) {
        Some(0) => Some(false),
        Some(1) if !loaded => {
            acts.push(act(|ed, _, _| ed.wipe_vocals()));
            Some(true)
        }
        Some(_) => Some(true),
        None => None,
    }
}

// ----------------------------------------------------------------------
// Form dialogs
// ----------------------------------------------------------------------

/// A `<grid columns="2">`'s label column: as wide as its widest label, right-aligned.
fn label_column(ui: &mut Ui, widest: &str) {
    ui.label_w = ui.measure(widest) + 12.0;
    ui.label_right = true;
}

/// A two-column form row with a dropdown of `(id, name)` entries over `value`.
fn pick_row(ui: &mut Ui, id: &str, label: &str, list: &[(String, String)], value: &mut String) {
    let Some(r) = ui.field_row(label) else { return };
    let items = names(list);
    let sel = list.iter().position(|x| x.0 == *value);
    let text = sel.map(|i| items[i].clone()).unwrap_or_else(|| value.clone());
    if let Some(i) = ui.dropdown_text_at(id, r, &text, &items, sel, 200.0) {
        *value = list[i].0.clone();
    }
}

fn text_row(ui: &mut Ui, id: &str, label: &str, value: &mut String, placeholder: &str) {
    let Some(r) = ui.field_row(label) else { return };
    if let Some(v) = ui.edit_box(id, r, value, placeholder).0 {
        *value = v;
    }
}

/// The characters, with a blank (none) entry first for the girlfriend.
fn character_list(ed: &ChartEditor, none: bool) -> Vec<(String, String)> {
    let mut l = ed.characters.clone();
    if none {
        l.insert(0, (String::new(), "None".into()));
    }
    l
}

/// `openSongMetadataDialog`.
fn song_metadata(ed: &mut ChartEditor, ui: &mut Ui, body: [f32; 4], kind: &mut DialogKind, acts: &mut Vec<Act>) -> Option<bool> {
    let DialogKind::SongMetadata { variation, clear, meta } = kind else { return None };
    label_column(ui, "Girlfriend Character:");
    text_row(ui, "dlg:md:name", "Song Name:", &mut meta.song_name, "");
    text_row(ui, "dlg:md:artist", "Song Artist:", &mut meta.artist, "");
    let mut charter = meta.charter.clone().unwrap_or_default();
    text_row(ui, "dlg:md:charter", "Charter:", &mut charter, "");
    meta.charter = Some(charter);
    let pd = &mut meta.play_data;
    pick_row(ui, "dlg:md:stage", "Stage:", &ed.stages, &mut pd.stage);
    pick_row(ui, "dlg:md:noteStyle", "Note Style:", &ed.note_styles, &mut pd.note_style);
    let mut album = pd.album.clone().unwrap_or_default();
    pick_row(ui, "dlg:md:album", "Album:", &ed.albums, &mut album);
    pd.album = (!album.is_empty()).then_some(album);
    let mut sticker = pd.sticker_pack.clone().unwrap_or_default();
    pick_row(ui, "dlg:md:sticker", "Sticker Pack:", &ed.sticker_packs, &mut sticker);
    pd.sticker_pack = (!sticker.is_empty()).then_some(sticker);
    let chars = character_list(ed, false);
    let chars_none = character_list(ed, true);
    pick_row(ui, "dlg:md:player", "Player Character:", &chars, &mut pd.characters.player);
    pick_row(ui, "dlg:md:opponent", "Opponent Character:", &chars, &mut pd.characters.opponent);
    pick_row(ui, "dlg:md:gf", "Girlfriend Character:", &chars_none, &mut pd.characters.girlfriend);
    if let Some(tc) = meta.time_changes.first_mut() {
        if let Some(r) = ui.field_row("Starting BPM:") {
            ui.stepper_at("dlg:md:bpm", r, &mut tc.bpm, 10.0, 500.0, 1.0, 3);
        }
    }
    match button_row(ui, body, "Cancel", &[("Continue", true)]) {
        Some(0) => Some(false),
        Some(_) => {
            let (variation, clear, meta) = (variation.clone(), *clear, (**meta).clone());
            acts.push(act(move |ed, _, a| {
                if clear {
                    ed.s.song.metadata.clear();
                    ed.s.song.charts.clear();
                    ed.s.song.song_id.clear();
                }
                let mut meta = meta;
                meta.variation = variation.clone();
                ed.s.song.metadata.insert(variation.clone(), meta);
                ed.s.refresh_play_data_variations();
                let first = ed.s.difficulties_of("default").first().cloned().unwrap_or_else(|| "normal".into());
                ed.s.select("default", &first);
                ed.s.remap();
                ed.s.audio_version += 1;
                ed.s.display_version += 1;
                ed.dialog_closed(true, a);
            }));
            None
        }
        None => None,
    }
}

fn add_variation(ed: &mut ChartEditor, ui: &mut Ui, body: [f32; 4], acts: &mut Vec<Act>) -> Option<bool> {
    label_column(ui, "Girlfriend Character:");
    let mut f = |ui: &mut Ui, key: &'static str, label: &str, ph: &str| {
        let mut v = ed.form.get(key).cloned().unwrap_or_default();
        text_row(ui, key, label, &mut v, ph);
        ed.form.insert(key, v);
    };
    f(ui, "av:name", "Variation Name:", "Variation name...");
    f(ui, "av:song", "Song Name:", "Song name...");
    f(ui, "av:artist", "Song Artist:", "Song artist...");
    f(ui, "av:charter", "Charter:", "Song charter...");
    let chars = character_list(ed, false);
    let chars_none = character_list(ed, true);
    let lists = [
        ("av:stage", "Stage:", ed.stages.clone()),
        ("av:noteStyle", "Note Style:", ed.note_styles.clone()),
        ("av:album", "Album:", ed.albums.clone()),
        ("av:sticker", "Sticker Pack:", ed.sticker_packs.clone()),
        ("av:player", "Player Character:", chars.clone()),
        ("av:opponent", "Opponent Character:", chars),
        ("av:gf", "Girlfriend Character:", chars_none),
    ];
    for (key, label, list) in lists {
        let mut v = ed.form.get(key).cloned().unwrap_or_default();
        pick_row(ui, key, label, &list, &mut v);
        ed.form.insert(key, v);
    }
    let mut bpm = ed.form_num.get("av:bpm").copied().unwrap_or(100.0);
    if let Some(r) = ui.field_row("Starting BPM:") {
        ui.stepper_at("av:bpm", r, &mut bpm, 10.0, 500.0, 1.0, 3);
    }
    ed.form_num.insert("av:bpm", bpm);
    let g = |k: &str| ed.form.get(k).cloned().unwrap_or_default();
    // `validator="required"`.
    let valid = ["av:name", "av:song", "av:artist", "av:charter", "av:stage"].iter().all(|k| !g(k).trim().is_empty());
    match button_row(ui, body, "Cancel", &[("Add", valid)]) {
        Some(0) => Some(false),
        Some(_) => {
            let (v, name, artist, charter, stage, style, album, sticker) = (g("av:name"), g("av:song"), g("av:artist"), g("av:charter"), g("av:stage"), g("av:noteStyle"), g("av:album"), g("av:sticker"));
            acts.push(act(move |ed, _, a| {
                let opt = |s: String| (!s.is_empty()).then_some(s);
                ed.s.add_variation_metadata(&v, &name, &artist, &charter, &stage, &style, opt(album), opt(sticker), bpm);
                ed.notify(NoticeLevel::Success, "Add Variation", &format!("Added new variation \"{}\"", v.to_lowercase()));
                ed.dialog_closed(true, a);
            }));
            None
        }
        None => None,
    }
}

/// The name / variation / scroll speed form of Add, Clone and Move Difficulty.
fn difficulty_form(ed: &mut ChartEditor, ui: &mut Ui, name_label: &str) -> (String, String, f64) {
    label_column(ui, name_label);
    let mut name = ed.form.get("ad:name").cloned().unwrap_or_default();
    text_row(ui, "ad:name", name_label, &mut name, "Difficulty name...");
    ed.form.insert("ad:name", name.clone());
    let vars = ed.s.available_variations();
    let mut var = ed.form.get("ad:variation").cloned().unwrap_or_default();
    if let Some(r) = ui.field_row("Variation:") {
        let sel = vars.iter().position(|v| *v == var);
        let text = if sel.is_some() { var.clone() } else { "Variation...".into() };
        if let Some(i) = ui.dropdown_text_at("ad:variation", r, &text, &vars, sel, r[2]) {
            var = vars[i].clone();
        }
    }
    ed.form.insert("ad:variation", var.clone());
    let mut speed = ed.form_num.get("ad:speed").copied().unwrap_or(1.0);
    ui.label(&format!("Scroll Speed: {}x", (speed * 10.0).round() / 10.0));
    let r = [ui.x, ui.y, ui.w * 0.6, ROW];
    if ui.slider_at("ad:speed", r, &mut speed, 0.5, 5.0, 0.1, None) {
        speed = (speed * 10.0).round() / 10.0;
    }
    ui.y += ROW;
    ed.form_num.insert("ad:speed", speed);
    (name, var, speed)
}

fn add_difficulty(ed: &mut ChartEditor, ui: &mut Ui, body: [f32; 4], acts: &mut Vec<Act>) -> Option<bool> {
    let (name, var, speed) = difficulty_form(ed, ui, "Difficulty Name:");
    let valid = !name.trim().is_empty() && !var.is_empty();
    match button_row(ui, body, "Cancel", &[("Add", valid)]) {
        Some(0) => Some(false),
        Some(_) => {
            acts.push(act(move |ed, _, a| {
                let d = name.to_lowercase();
                ed.s.create_difficulty(&var, &d, speed);
                ed.notify(NoticeLevel::Success, "Add Difficulty", &format!("Added new difficulty \"{d}\""));
                ed.dialog_closed(true, a);
            }));
            None
        }
        None => None,
    }
}

/// Clone Difficulty, or (`moving`) Move Difficulty.
fn clone_difficulty(ed: &mut ChartEditor, ui: &mut Ui, body: [f32; 4], moving: bool, acts: &mut Vec<Act>) -> Option<bool> {
    ui.label_centered(if moving { "Moving selected difficulty..." } else { "Cloning selected difficulty..." });
    let (name, var, speed) = difficulty_form(ed, ui, "New Difficulty Name:");
    let valid = !name.trim().is_empty() && !var.is_empty();
    match button_row(ui, body, "Cancel", &[(if moving { "Move" } else { "Clone" }, valid)]) {
        Some(0) => Some(false),
        Some(_) => {
            acts.push(act(move |ed, _, a| {
                let (ov, od) = (ed.s.selected_variation.clone(), ed.s.selected_difficulty.clone());
                let d = name.to_lowercase();
                ed.s.clone_difficulty(&ov, &od, &var, &d, speed);
                if moving {
                    ed.s.remove_difficulty(&ov, &od);
                    ed.s.select(&var, &d);
                    ed.notify(NoticeLevel::Success, "Move Difficulty", &format!("Moved difficulty \"{od}\" to \"{d}\""));
                } else {
                    ed.notify(NoticeLevel::Success, "Clone Difficulty", &format!("Cloned difficulty \"{od}\" to \"{d}\""));
                }
                ed.s.display_version += 1;
                ed.dialog_closed(true, a);
            }));
            None
        }
        None => None,
    }
}

// ----------------------------------------------------------------------
// Backup, User Guide, messages
// ----------------------------------------------------------------------

fn backup(ui: &mut Ui, body: [f32; 4], acts: &mut Vec<Act>) -> Option<bool> {
    ui.label_centered("There is a chart backup available, would you like to load it?");
    ui.space(6.0);
    let latest = super::latest_backup();
    let info = latest.as_deref().map(super::backup_info).unwrap_or_default();
    ui.label_centered(&info);
    // No Thanks | Open In Folder | Load Backup, spread out.
    let y = body[1] + body[3] - (ROW - 2.0);
    let w = |ui: &Ui, s: &str| ui.measure_sized(s, BUTTON_SIZE) + 24.0;
    let (w0, w1, w2) = (w(ui, "No Thanks"), w(ui, "Open In Folder"), w(ui, "Load Backup"));
    if ui.button_at([body[0], y, w0, ROW - 2.0], "No Thanks", true) {
        return Some(false);
    }
    if ui.button_at([body[0] + (body[2] - w1) / 2.0, y, w1, ROW - 2.0], "Open In Folder", true) {
        acts.push(act(|_, _, _| super::open_folder(&super::backups_dir())));
    }
    if ui.button_at([body[0] + body[2] - w2, y, w2, ROW - 2.0], "Load Backup", latest.is_some()) {
        if let Some(p) = latest {
            acts.push(act(move |ed, _, a| {
                ed.dialog_closed(true, a);
                ed.open_path(p);
            }));
        }
    }
    None
}

fn user_guide(ed: &mut ChartEditor, ui: &mut Ui, body: [f32; 4], tab: &mut usize) {
    let th = ui.th;
    // The tab bar.
    let mut x = body[0];
    for (i, t) in ["Basics", "Hotkeys", "Even More Details"].iter().enumerate() {
        let w = ui.measure_sized(t, BUTTON_SIZE) + 24.0;
        let r = [x, body[1], w, ROW - 2.0];
        if *tab == i {
            ui.rect(r, th.body);
            ui.border(r, 1.0, th.border);
            ui.text_sized(x + 12.0, r[1] + (r[3] - BUTTON_SIZE * 1.2) / 2.0, BUTTON_SIZE, t, th.text);
        } else if ui.button_at(r, t, true) {
            *tab = i;
        }
        x += w;
    }
    let page = [body[0], body[1] + ROW - 2.0, body[2], body[3] - ROW + 2.0];
    ui.border(page, 1.0, th.border);
    let inner = [page[0] + 6.0, page[1] + 6.0, page[2] - 12.0, page[3] - 12.0];
    match *tab {
        0 => ui.text(inner[0], inner[1], "No one's around to help.", th.text),
        1 => {
            // `tableview`: Action | Keybind.
            let half = inner[2] / 2.0;
            ui.gradient([inner[0], inner[1], inner[2], 24.0], th.button_top, th.button_bottom);
            ui.border([inner[0], inner[1], inner[2], 24.0], 1.0, th.border);
            ui.text_sized(inner[0] + 6.0, inner[1] + 5.0, BUTTON_SIZE, "Action", th.text);
            ui.text_sized(inner[0] + half + 6.0, inner[1] + 5.0, BUTTON_SIZE, "Keybind", th.text);
            let list = [inner[0], inner[1] + 24.0, inner[2], 510.0_f32.min(inner[3]) - 24.0];
            let row = 22.0;
            let max = (ed.guide_rows.len() as f32 * row - list[3]).max(0.0);
            let mut scroll = ui.st.scrolls.get("dlg:guide").copied().unwrap_or(0.0).clamp(0.0, max);
            if ui.hot(list) && ui.input.wheel != 0.0 {
                scroll = (scroll - ui.input.wheel * row * 2.0).clamp(0.0, max);
                ui.input.wheel = 0.0;
            }
            scroll = (scroll / row).round() * row;
            ui.st.scrolls.insert("dlg:guide".into(), scroll);
            for (i, (action, key)) in ed.guide_rows.iter().enumerate() {
                let y = list[1] + i as f32 * row - scroll;
                if y < list[1] || y + row > list[1] + list[3] {
                    continue;
                }
                if i % 2 == 1 {
                    ui.rect([list[0], y, list[2], row], th.solid);
                }
                let a = ui.fit_head(action, half - 12.0, BUTTON_SIZE);
                ui.text_sized(list[0] + 6.0, y + 4.0, BUTTON_SIZE, &a, th.text);
                let k = ui.fit_head(key, half - 12.0, BUTTON_SIZE);
                ui.text_sized(list[0] + half + 6.0, y + 4.0, BUTTON_SIZE, &k, th.text);
            }
        }
        _ => {}
    }
}

/// `Dialogs.messageBox` with Yes / No.
fn message(ui: &mut Ui, body: [f32; 4], m: &MessageKind, acts: &mut Vec<Act>) -> Option<bool> {
    let text = match m {
        MessageKind::Leave => "You are about to leave the editor without saving.\n\nAre you sure?",
        MessageKind::RemoveDifficulty(..) => "Are you sure? This cannot be undone.",
    };
    ui.paragraph(text);
    match button_row(ui, body, "", &[("Yes", true), ("No", true)]) {
        Some(1) => {
            let m = m.clone();
            acts.push(act(move |ed, _, a| {
                ed.dialog_closed(true, a);
                match m {
                    MessageKind::Leave => ed.quit(a),
                    MessageKind::RemoveDifficulty(v, d) => ed.s.remove_difficulty(&v, &d),
                }
            }));
            None
        }
        Some(_) => Some(false),
        None => None,
    }
}
