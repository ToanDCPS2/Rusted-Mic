//! Psych Engine mod → V-Slice mod converter.
//!
//! Makes a second mod folder next to the Psych one with what's needed to
//! play its songs here: charts and audio, characters, stages (Psych 1.0
//! JSON objects or the layout of a Lua stage), story weeks, and replaced
//! menu art (title logo and girlfriend, main menu buttons). Scripts, custom
//! events and note types aren't converted; `conversion-report.txt` in the
//! new mod lists what was left out.
//!
//! Psych places a character's top-left at the stage slot plus its
//! `position`; V-Slice centres the feet on the slot. The converted stage
//! moves each slot by the gap between the two engines' base stages
//! ([`SLOT_SHIFT`]), so the base game's own characters still stand where
//! Psych would put them, and a converted character's `position`, scale and
//! hitbox are baked into its animation offsets against that shift.

mod chart;
mod character;
mod menus;
mod stage;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde_json::Value;

pub(crate) use chart::{num, text};

/// V-Slice `mainStage` slot minus Psych `stage.json` slot (bf, dad, gf).
pub const SLOT_SHIFT: [[f64; 2]; 3] = [[219.5, 785.0], [235.0, 785.0], [351.5, 657.0]];

/// Which side of the song a character is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Player = 0,
    Opponent = 1,
    Girlfriend = 2,
}

/// Shared with the menu while a conversion runs on another thread.
#[derive(Default)]
pub struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    label: Mutex<String>,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        let t = self.total.load(Ordering::Relaxed).max(1);
        (self.done.load(Ordering::Relaxed) as f32 / t as f32).min(1.0)
    }

    pub fn label(&self) -> String {
        self.label.lock().map(|l| l.clone()).unwrap_or_default()
    }

    fn set(&self, label: impl Into<String>) {
        if let Ok(mut l) = self.label.lock() {
            *l = label.into();
        }
    }

    fn add_total(&self, n: usize) {
        self.total.fetch_add(n, Ordering::Relaxed);
    }

    fn tick(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }
}

/// What a finished conversion made.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// The new mod's folder.
    pub dir: PathBuf,
    pub songs: usize,
    pub characters: usize,
    pub stages: usize,
    pub weeks: usize,
    /// Lines of `conversion-report.txt` worth showing.
    pub notes: Vec<String>,
}

/// A Psych mod folder: `pack.json`, or the folders only Psych mods have.
pub fn is_psych_mod(dir: &Path) -> bool {
    if dir.join("_polymod_meta.json").is_file() {
        return false;
    }
    dir.join("pack.json").is_file() || dir.join("weeks").is_dir() || (dir.join("characters").is_dir() && dir.join("stages").is_dir())
}

/// `Paths.formatToSongPath`.
pub fn song_path(name: &str) -> String {
    let lower = name.trim().to_lowercase().replace(' ', "-");
    lower.chars().filter(|c| !matches!(c, '~' | '&' | '\\' | ';' | ':' | '<' | '>' | '#' | '%' | '?' | '"' | '*' | '|' | '/' | '.' | ',' | '\'')).collect()
}

/// Read a JSON file, tolerating a BOM and trailing commas Psych's parser allows.
pub(crate) fn read_json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    let text = text.trim_start_matches('\u{feff}');
    serde_json::from_str(text).ok().or_else(|| serde_json::from_str(&strip_trailing_commas(text)).ok())
}

fn strip_trailing_commas(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_str = false;
    let mut esc = false;
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if in_str {
            esc = !esc && c == '\\';
            if c == '"' && !esc {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if c == ',' && chars[i + 1..].iter().find(|c| !c.is_whitespace()).is_some_and(|n| *n == '}' || *n == ']') {
            continue;
        }
        if c != '\\' {
            esc = false;
        }
        out.push(c);
    }
    out
}

pub(crate) fn write_json(path: &Path, v: &Value) -> Result<(), String> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(p) = to.parent() {
        fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    fs::copy(from, to).map(|_| ()).map_err(|e| format!("{}: {e}", from.display()))
}

/// Every file under `dir`, as paths relative to it ('/'-separated).
fn walk(dir: &Path) -> Vec<String> {
    fn go(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.is_dir() {
                go(base, &p, out);
            } else if let Ok(rel) = p.strip_prefix(base) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = vec![];
    go(dir, dir, &mut out);
    out
}

fn json_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")))
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p)))
        .collect();
    out.sort();
    out
}

/// The conversion's working state.
pub(crate) struct Ctx<'a> {
    pub src: &'a Path,
    pub out: PathBuf,
    /// The base game's asset root (read only).
    pub base: &'a Path,
    pub title: String,
    /// Image keys (no extension) the Psych mod supplies.
    pub mod_images: HashSet<String>,
    /// Character ids written to `data/characters`.
    pub characters: BTreeMap<String, character::Converted>,
    /// Report lines, by section.
    pub report: BTreeMap<&'static str, BTreeSet<String>>,
}

impl Ctx<'_> {
    pub fn note(&mut self, section: &'static str, line: impl Into<String>) {
        self.report.entry(section).or_default().insert(line.into());
    }

    /// A base game file (`shared/images/x.png`, ...).
    pub fn base_file(&self, rel: &str) -> Option<PathBuf> {
        let p = self.base.join(rel);
        funkin_core::vfs::is_file(&p).then_some(p)
    }

    /// The Psych mod's image `key` with `ext`, if it has one.
    pub fn mod_image(&self, key: &str, ext: &str) -> Option<PathBuf> {
        let p = self.src.join("images").join(format!("{key}.{ext}"));
        p.is_file().then_some(p)
    }

    /// An image (with `ext`) from the mod, else from the base game: the
    /// stage `directory` library, then `shared`, then the root.
    pub fn any_image(&self, key: &str, ext: &str, library: Option<&str>) -> Option<PathBuf> {
        self.mod_image(key, ext).or_else(|| {
            library.into_iter().chain(["shared", ""]).find_map(|l| {
                let rel = if l.is_empty() { format!("images/{key}.{ext}") } else { format!("{l}/images/{key}.{ext}") };
                self.base_file(&rel)
            })
        })
    }

    pub fn base_character(&self, id: &str) -> bool {
        self.base_file(&format!("data/characters/{id}.json")).is_some()
    }
}

/// Psych's built-in characters, by the V-Slice id that plays them.
fn base_alias(id: &str) -> Option<&'static str> {
    Some(match id {
        "bf" | "boyfriend" => "bf",
        "gf" | "girlfriend" => "gf",
        "dad" => "dad",
        "pico" => "pico",
        "pico-player" | "pico-playable" => "pico-playable",
        "spooky" => "spooky",
        "mom" | "mom-car" => "mom-car",
        "monster" => "monster",
        "monster-christmas" => "monster-christmas",
        "parents-christmas" => "parents-christmas",
        "bf-car" => "bf-car",
        "bf-christmas" => "bf-christmas",
        "gf-car" => "gf-car",
        "gf-christmas" => "gf-christmas",
        "senpai" => "senpai",
        "senpai-angry" => "senpai-angry",
        "spirit" => "spirit",
        "bf-pixel" | "bf-pixel-opponent" => "bf-pixel",
        "gf-pixel" => "gf-pixel",
        "tankman" | "tankman-player" => "tankman",
        "bf-holding-gf" => "bf-holding-gf",
        "gf-tankmen" => "gf-tankmen",
        "pico-speaker" => "pico-speaker",
        _ => return None,
    })
}

/// Convert the Psych mod at `src` into a new mod folder next to it.
pub fn convert_mod(src: &Path, base: &Path, progress: &Progress) -> Result<Outcome, String> {
    let parent = src.parent().ok_or("the mod has no parent folder")?;
    let folder = src.file_name().map(|f| f.to_string_lossy().into_owned()).ok_or("bad mod folder")?;
    let pack = read_json(&src.join("pack.json"));
    let title = pack.as_ref().and_then(|p| p.get("name")).map(text).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| folder.clone());
    let mut dst_name = format!("{folder} (V-Slice)");
    let mut n = 2;
    while parent.join(&dst_name).exists() {
        dst_name = format!("{folder} (V-Slice {n})");
        n += 1;
    }
    let tmp = parent.join(format!(".{dst_name}.converting"));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let mut ctx = Ctx {
        src,
        out: tmp.clone(),
        base,
        title: title.clone(),
        mod_images: HashSet::new(),
        characters: BTreeMap::new(),
        report: BTreeMap::new(),
    };
    let result = run(&mut ctx, pack.as_ref(), progress);
    match result {
        Ok(mut outcome) => {
            let dst = parent.join(&dst_name);
            fs::rename(&tmp, &dst).map_err(|e| {
                let _ = fs::remove_dir_all(&tmp);
                format!("{}: {e}", dst.display())
            })?;
            outcome.dir = dst;
            Ok(outcome)
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp);
            Err(e)
        }
    }
}

fn run(ctx: &mut Ctx, pack: Option<&Value>, progress: &Progress) -> Result<Outcome, String> {
    let src = ctx.src;
    // Plan the work so the bar moves evenly.
    let copy_dirs = ["images", "songs", "sounds", "music", "fonts", "videos"];
    let copies: Vec<(String, String)> = copy_dirs.iter().flat_map(|d| walk(&src.join(d)).into_iter().map(move |f| (d.to_string(), f))).collect();
    let chars = json_files(&src.join("characters"));
    let stages = json_files(&src.join("stages"));
    let weeks = json_files(&src.join("weeks"));
    let song_dirs: Vec<PathBuf> = fs::read_dir(src.join("data"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && json_files(p).iter().any(|(_, f)| chart::looks_like_chart(f)))
        .collect();
    progress.add_total(copies.len() + chars.len() + stages.len() + weeks.len() + song_dirs.len() * 4 + 6);

    progress.set("Copying files");
    for (dir, rel) in &copies {
        let from = src.join(dir).join(rel);
        if rel.to_lowercase().ends_with("readme.txt") || rel.to_lowercase().ends_with("-goes-here.txt") {
            progress.tick();
            continue;
        }
        copy_file(&from, &ctx.out.join(dir).join(rel))?;
        if dir == "images" {
            let key = rel.rsplit_once('.').map_or(rel.as_str(), |(k, _)| k).to_owned();
            // Base `shared` art wins over the root for a bare key, so a
            // replacement for it goes there too.
            if ctx.base_file(&format!("shared/images/{rel}")).is_some() {
                copy_file(&from, &ctx.out.join("shared/images").join(rel))?;
            }
            ctx.mod_images.insert(key);
        }
        progress.tick();
    }

    // Weeks first: they give song names and difficulties.
    progress.set("Reading weeks");
    let mut week_data = vec![];
    for (id, path) in &weeks {
        match read_json(path) {
            Some(w) => week_data.push((id.clone(), w)),
            None => ctx.note("Skipped", format!("weeks/{id}.json: not valid JSON")),
        }
    }
    let mut song_names: HashMap<String, String> = HashMap::new();
    let mut song_diffs: HashMap<String, Vec<String>> = HashMap::new();
    for (_, w) in &week_data {
        let diffs = menus::week_difficulties(w);
        for s in w.get("songs").and_then(Value::as_array).into_iter().flatten() {
            if let Some(name) = s.get(0).map(text) {
                let id = song_path(&name);
                song_names.entry(id.clone()).or_insert(name);
                song_diffs.entry(id).or_insert_with(|| diffs.clone());
            }
        }
    }

    // Read every chart to learn which characters and stages are used, and how.
    progress.set("Reading charts");
    let mut songs = vec![];
    for dir in &song_dirs {
        let id = dir.file_name().unwrap().to_string_lossy().to_lowercase();
        match chart::read_song(dir, &id) {
            Ok(s) => songs.push(s),
            Err(e) => ctx.note("Skipped", format!("song {id}: {e}")),
        }
        progress.tick();
    }
    let mut roles: HashMap<String, BTreeMap<Role, usize>> = HashMap::new();
    for s in &songs {
        let r = &s.reference;
        // Characters a Change Character event brings in, by the slot they take.
        for (_, name, v1, v2) in r.events.iter().chain(s.events.iter().flat_map(|e| e.events.iter())) {
            if name == "Change Character" && !v2.trim().is_empty() {
                let role = [Role::Player, Role::Opponent, Role::Girlfriend][chart::change_character_slot(v1)];
                *roles.entry(v2.trim().to_owned()).or_default().entry(role).or_default() += 1;
            }
        }
        for (c, role) in [(&r.player1, Role::Player), (&r.player2, Role::Opponent), (&r.gf, Role::Girlfriend)] {
            if let Some(c) = c {
                *roles.entry(c.clone()).or_default().entry(role).or_default() += 1;
            }
        }
    }

    progress.set("Converting characters");
    for (id, path) in &chars {
        match read_json(path) {
            Some(json) => {
                let role = roles.get(id).and_then(|m| m.iter().max_by_key(|(_, n)| **n).map(|(r, _)| *r));
                if let Err(e) = character::convert(ctx, id, &json, role) {
                    ctx.note("Characters", format!("{id}: {e}"));
                }
            }
            None => ctx.note("Skipped", format!("characters/{id}.json: not valid JSON")),
        }
        progress.tick();
    }

    progress.set("Converting stages");
    let mut stage_ids = HashMap::new();
    let mut pixel_stages = HashSet::new();
    for (id, path) in &stages {
        let json = read_json(path);
        let lua = fs::read_to_string(src.join("stages").join(format!("{id}.lua"))).ok();
        match stage::convert(ctx, id, json.as_ref(), lua.as_deref()) {
            Ok(pixel) => {
                stage_ids.insert(id.clone(), id.clone());
                if pixel {
                    pixel_stages.insert(id.clone());
                }
            }
            Err(e) => ctx.note("Stages", format!("{id}: {e}")),
        }
        progress.tick();
    }

    progress.set("Converting songs");
    let mut converted_songs = vec![];
    for s in &songs {
        let mut char_id = |c: &Option<String>, role: Role| resolve_character(ctx, c.as_deref(), role);
        let player = char_id(&s.reference.player1, Role::Player);
        let opponent = char_id(&s.reference.player2, Role::Opponent);
        let gf = char_id(&s.reference.gf, Role::Girlfriend);
        let (stage_id, pixel) = match s.reference.stage.as_deref() {
            Some(st) if stage_ids.contains_key(st) => (st.to_owned(), pixel_stages.contains(st)),
            other => {
                let (id, px) = stage::base_stage(other.unwrap_or("stage"));
                (id.to_owned(), px)
            }
        };
        let display = song_names.get(&s.id).map(String::as_str);
        let diffs = song_diffs.get(&s.id).cloned();
        match chart::write_song(ctx, s, display, diffs, [&player, &gf, &opponent], &stage_id, pixel) {
            Ok(()) => converted_songs.push(s.id.clone()),
            Err(e) => ctx.note("Skipped", format!("song {}: {e}", s.id)),
        }
        for _ in 0..3 {
            progress.tick();
        }
    }

    progress.set("Converting weeks");
    let mut levels = 0;
    let mut in_levels = HashSet::new();
    for (id, w) in &week_data {
        match menus::convert_week(ctx, id, w, &converted_songs) {
            Ok(songs) => {
                levels += 1;
                in_levels.extend(songs);
            }
            Err(e) => ctx.note("Weeks", format!("{id}: {e}")),
        }
        progress.tick();
    }
    // Freeplay lists the songs of levels, so songs without a week get a hidden one.
    let loose: Vec<String> = converted_songs.iter().filter(|s| !in_levels.contains(*s)).cloned().collect();
    if !loose.is_empty() {
        menus::hidden_level(ctx, &loose)?;
    }

    progress.set("Converting menus");
    menus::convert_menu_assets(ctx);
    progress.tick();
    menus::pixel_icons(ctx, &converted_songs);
    progress.tick();

    // Polymod metadata.
    let desc = pack.and_then(|p| p.get("description")).map(text).unwrap_or_default();
    let meta = serde_json::json!({
        "title": format!("{} (V-Slice)", ctx.title),
        "description": if desc.trim().is_empty() { format!("Converted from the Psych Engine mod \"{}\".", ctx.title) } else { format!("{}\n\nConverted from Psych Engine by Rusted Mic.", desc.trim()) },
        "api_version": crate::setup_screen::BASED_ON,
        "mod_version": "1.0.0",
        "license": "",
    });
    write_json(&ctx.out.join("_polymod_meta.json"), &meta)?;
    menus::mod_icon(ctx);
    progress.tick();

    let outcome = Outcome {
        dir: PathBuf::new(),
        songs: converted_songs.len(),
        characters: ctx.characters.len(),
        stages: stage_ids.len(),
        weeks: levels,
        notes: ctx.report.iter().flat_map(|(k, v)| v.iter().map(move |l| format!("{k}: {l}"))).collect(),
    };
    write_report(ctx, &outcome)?;
    progress.tick();
    progress.set("Done");
    Ok(outcome)
}

/// The V-Slice character to use for a Psych character id.
pub(crate) fn resolve_character(ctx: &mut Ctx, id: Option<&str>, role: Role) -> String {
    let Some(id) = id.filter(|i| !i.is_empty()) else {
        return if role == Role::Girlfriend { String::new() } else { ["bf", "dad", "gf"][role as usize].to_owned() };
    };
    if ctx.characters.contains_key(id) {
        return id.to_owned();
    }
    if let Some(a) = base_alias(id).filter(|a| ctx.base_character(a)) {
        return a.to_owned();
    }
    if ctx.base_character(id) {
        return id.to_owned();
    }
    let fallback = ["bf", "dad", "gf"][role as usize];
    ctx.note("Characters", format!("\"{id}\" isn't in the mod or the base game; {fallback} stands in"));
    fallback.to_owned()
}

fn write_report(ctx: &Ctx, o: &Outcome) -> Result<(), String> {
    let mut s = format!(
        "Converted from the Psych Engine mod \"{}\" by Rusted Mic.\n\n{} songs, {} characters, {} stages, {} story weeks.\n\n\
         Lua and HScript scripts, custom events, custom note types and shaders are not converted:\n\
         the songs play without them.\n",
        ctx.title, o.songs, o.characters, o.stages, o.weeks
    );
    for (section, lines) in &ctx.report {
        s.push_str(&format!("\n{section}:\n"));
        for l in lines {
            s.push_str(&format!("  - {l}\n"));
        }
    }
    write_text(&ctx.out.join("conversion-report.txt"), &s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn song_paths_match_psych() {
        assert_eq!(song_path("Pissy Rivals"), "pissy-rivals");
        assert_eq!(song_path("Tutorial Remix?"), "tutorial-remix");
    }

    #[test]
    fn trailing_commas_are_tolerated() {
        assert_eq!(strip_trailing_commas(r#"{"a": [1, 2,], "b": "x,]",}"#), r#"{"a": [1, 2], "b": "x,]"}"#);
    }
}
