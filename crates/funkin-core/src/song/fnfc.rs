//! `.fnfc` chart files: a ZIP of the metadata, charts and audio of one song,
//! with a `manifest.json` naming the song.
//!
//! Ported from `funkin/data/song/importer/ChartManifestData.hx` and the
//! `loadFromFNFC` / `exportAllSongData` halves of
//! `ui/debug/charting/handlers/ChartEditorImportExportHandler.hx`.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use serde::{Deserialize, Serialize};

use super::*;
use crate::constants::DEFAULT_VARIATION;

/// `ChartManifestData.CHART_MANIFEST_DATA_VERSION`.
pub const CHART_MANIFEST_DATA_VERSION: &str = "1.0.0";

/// Port of `ChartManifestData` (`manifest.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartManifestData {
    pub version: String,
    pub song_id: String,
}

/// `ChartManifestData.invalidIdRegex`: `/\:*?"<>|` can't be in a song id.
pub fn is_invalid_id_char(c: char) -> bool {
    matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

impl ChartManifestData {
    pub fn new(song_id: &str) -> Self {
        Self {
            version: CHART_MANIFEST_DATA_VERSION.to_owned(),
            song_id: sanitize_song_id(song_id),
        }
    }

    fn suffix(variation: &str) -> String {
        if variation.is_empty() || variation == DEFAULT_VARIATION {
            String::new()
        } else {
            format!("-{variation}")
        }
    }

    pub fn metadata_file_name(&self, variation: &str) -> String {
        format!("{}-metadata{}.json", self.song_id, Self::suffix(variation))
    }

    pub fn chart_data_file_name(&self, variation: &str) -> String {
        format!("{}-chart{}.json", self.song_id, Self::suffix(variation))
    }

    pub fn inst_file_name(&self, variation: &str) -> String {
        format!("Inst{}.ogg", Self::suffix(variation))
    }

    pub fn vocals_file_name(&self, char_id: &str, variation: &str) -> String {
        format!("Voices-{char_id}{}.ogg", Self::suffix(variation))
    }
}

/// `set_songId`: trimmed, with the invalid characters removed.
pub fn sanitize_song_id(id: &str) -> String {
    id.trim().chars().filter(|c| !is_invalid_id_char(*c)).collect()
}

/// Everything in one chart file. Audio stays encoded (OGG bytes).
#[derive(Debug, Clone, Default)]
pub struct ChartFile {
    pub song_id: String,
    /// By variation id (`default`, `erect`, ...).
    pub metadata: BTreeMap<String, SongMetadata>,
    pub charts: BTreeMap<String, SongChartData>,
    /// `audioInstTrackData`: by instrumental id (`default` for the chart's own).
    pub inst: BTreeMap<String, Vec<u8>>,
    /// `audioVocalTrackData`: by `<character>[-<instrumental id>]`.
    pub vocals: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug, thiserror::Error)]
pub enum FnfcError {
    #[error("not a valid chart file: {0}")]
    Zip(String),
    #[error("{0}")]
    Missing(String),
    #[error(transparent)]
    Song(#[from] SongError),
}

fn zip_err(e: impl std::fmt::Display) -> FnfcError {
    FnfcError::Zip(e.to_string())
}

/// Read the entries of a ZIP into memory, by name.
pub fn read_zip(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, FnfcError> {
    let mut za = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(zip_err)?;
    let mut out = BTreeMap::new();
    for i in 0..za.len() {
        let mut f = za.by_index(i).map_err(zip_err)?;
        if f.is_dir() {
            continue;
        }
        let mut buf = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut buf).map_err(zip_err)?;
        out.insert(f.name().to_owned(), buf);
    }
    Ok(out)
}

/// Write named entries as a ZIP (JSON deflated, audio stored).
pub fn write_zip(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, FnfcError> {
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in entries {
        let method = if name.ends_with(".json") {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        };
        let opts = zip::write::SimpleFileOptions::default().compression_method(method);
        zw.start_file(name.as_str(), opts).map_err(zip_err)?;
        zw.write_all(data).map_err(zip_err)?;
    }
    Ok(zw.finish().map_err(zip_err)?.into_inner())
}

impl ChartFile {
    /// The variations in editor order: `default` first, then alphabetically
    /// (`SortUtil.defaultThenAlphabetically`).
    pub fn variations(&self) -> Vec<String> {
        sorted_variations(self.metadata.keys())
    }

    /// Port of `loadFromFNFC`. Returns the file and the problems that didn't stop it loading.
    pub fn read_fnfc(bytes: &[u8]) -> Result<(Self, Vec<String>), FnfcError> {
        let files = read_zip(bytes)?;
        let text = |name: &str, what: &str| -> Result<String, FnfcError> {
            files
                .get(name)
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .ok_or_else(|| FnfcError::Missing(format!("Could not locate {what}.")))
        };
        let manifest: ChartManifestData = serde_json::from_str(&text("manifest.json", "manifest")?)
            .map_err(|_| FnfcError::Missing("Could not read manifest.".into()))?;
        let mut out = ChartFile { song_id: manifest.song_id.clone(), ..Default::default() };
        let mut warnings = Vec::new();

        let base_meta_path = manifest.metadata_file_name(DEFAULT_VARIATION);
        let base_meta = SongMetadata::parse_json(&text(&base_meta_path, "metadata (default)")?, &base_meta_path, DEFAULT_VARIATION)?;
        let base_chart_path = manifest.chart_data_file_name(DEFAULT_VARIATION);
        let base_chart = SongChartData::parse_json(&text(&base_chart_path, "chart data (default)")?, &base_chart_path, DEFAULT_VARIATION)?;
        let variations = base_meta.play_data.song_variations.clone();
        out.metadata.insert(DEFAULT_VARIATION.to_owned(), base_meta);
        out.charts.insert(DEFAULT_VARIATION.to_owned(), base_chart);
        for v in variations {
            let mp = manifest.metadata_file_name(&v);
            let meta = SongMetadata::parse_json(&text(&mp, &format!("metadata ({v})"))?, &mp, &v)?;
            let cp = manifest.chart_data_file_name(&v);
            let chart = SongChartData::parse_json(&text(&cp, &format!("chart data ({v})"))?, &cp, &v)?;
            out.metadata.insert(v.clone(), meta);
            out.charts.insert(v, chart);
        }

        for v in out.variations() {
            let meta = &out.metadata[&v];
            let chars = &meta.play_data.characters;
            let inst_id = chars.instrumental.clone();
            let inst_name = manifest.inst_file_name(&inst_id);
            let bytes = files
                .get(&inst_name)
                .ok_or_else(|| FnfcError::Missing(format!("Could not locate instrumental ({inst_name}).")))?;
            out.inst.insert(if inst_id.is_empty() { DEFAULT_VARIATION.to_owned() } else { inst_id.clone() }, bytes.clone());
            let player = if chars.player.is_empty() { crate::constants::DEFAULT_CHARACTER.to_owned() } else { chars.player.clone() };
            let opponent = if chars.opponent.is_empty() { "dad".to_owned() } else { chars.opponent.clone() };
            let lists = [
                chars.player_vocals.clone().unwrap_or_else(|| vec![player]),
                chars.opponent_vocals.clone().unwrap_or_else(|| vec![opponent]),
            ];
            for voice in lists.iter().flatten() {
                let name = manifest.vocals_file_name(voice, &v);
                match files.get(&name) {
                    Some(b) => {
                        out.vocals.insert(vocal_key(voice, &inst_id), b.clone());
                    }
                    None => warnings.push(format!("Could not find vocals ({name}).")),
                }
            }
        }
        Ok((out, warnings))
    }

    /// The files of an `.fnfc`, as `exportAllSongData` builds them. Sets each
    /// chart's and metadata's version and `generatedBy`.
    pub fn entries(&mut self) -> Vec<(String, Vec<u8>)> {
        let manifest = ChartManifestData::new(&self.song_id);
        let mut entries = Vec::new();
        for v in self.variations() {
            if let Some(m) = self.metadata.get_mut(&v) {
                m.version = SONG_METADATA_VERSION.to_owned();
                m.generated_by = default_generated_by();
                entries.push((manifest.metadata_file_name(&v), m.serialize_json().into_bytes()));
            }
            if let Some(c) = self.charts.get_mut(&v) {
                c.version = SONG_CHART_DATA_VERSION.to_owned();
                c.generated_by = default_generated_by();
                entries.push((manifest.chart_data_file_name(&v), c.serialize_json().into_bytes()));
            }
        }
        for (key, data) in &self.inst {
            let name = if key == DEFAULT_VARIATION { "Inst.ogg".to_owned() } else { format!("Inst-{key}.ogg") };
            entries.push((name, data.clone()));
        }
        for (key, data) in &self.vocals {
            entries.push((format!("Voices-{key}.ogg"), data.clone()));
        }
        entries.push(("manifest.json".to_owned(), to_json_pretty(&manifest).into_bytes()));
        entries
    }

    /// The whole `.fnfc`.
    pub fn write_fnfc(&mut self) -> Result<Vec<u8>, FnfcError> {
        write_zip(&self.entries())
    }

    /// Port of `loadSongAsTemplate`: every variation of a song in the registry,
    /// with its audio (`Paths.inst` / the difficulty's voice lists).
    pub fn from_registry(registry: &SongRegistry, song_id: &str) -> Result<Self, SongError> {
        let song = registry.load_song(song_id)?;
        let mut out = ChartFile { song_id: song_id.to_owned(), ..Default::default() };
        let read = |p: &std::path::Path| crate::vfs::read(p).ok();
        for (v, var) in &song.variations {
            out.metadata.insert(v.clone(), var.metadata.clone());
            out.charts.insert(v.clone(), var.chart.clone());
            let meta = &var.metadata;
            // `Paths.inst(songId, '-$variation')`, keyed by the instrumental the editor will look for.
            let inst_id = editor_instrumental_id(meta, v);
            let key = if inst_id.is_empty() { DEFAULT_VARIATION.to_owned() } else { inst_id.clone() };
            if let Some(b) = read(&registry.inst_path(song_id, &inst_id)) {
                out.inst.insert(key, b);
            }
            for alt in &meta.play_data.characters.alt_instrumentals {
                if let Some(b) = read(&registry.inst_path(song_id, alt)) {
                    out.inst.entry(alt.clone()).or_insert(b);
                }
            }
            let suffix_id = if v == DEFAULT_VARIATION { String::new() } else { v.clone() };
            let chars = &meta.play_data.characters;
            let player = registry.player_voices(song_id, meta);
            let opponent = registry.opponent_voices(song_id, meta);
            for p in &player {
                if let Some(b) = read(p) {
                    out.vocals.insert(vocal_key(&chars.player, &suffix_id), b);
                }
            }
            for p in &opponent {
                if let Some(b) = read(p) {
                    out.vocals.insert(vocal_key(&chars.opponent, &suffix_id), b);
                }
            }
            if player.is_empty() && opponent.is_empty() {
                // Legacy `Voices.ogg`, as the player's.
                if let Some(b) = registry.voice_list(song_id, meta).first().and_then(|p| read(p)) {
                    out.vocals.insert(vocal_key(&chars.player, &suffix_id), b);
                }
            }
        }
        Ok(out)
    }
}

/// `'${charId}${instId == '' ? '' : '-${instId}'}'`.
pub fn vocal_key(char_id: &str, inst_id: &str) -> String {
    if inst_id.is_empty() {
        char_id.to_owned()
    } else {
        format!("{char_id}-{inst_id}")
    }
}

/// `currentInstrumentalId`: the metadata's instrumental, else the variation (none for `default`).
pub fn editor_instrumental_id(meta: &SongMetadata, variation: &str) -> String {
    let i = &meta.play_data.characters.instrumental;
    if !i.is_empty() {
        i.clone()
    } else if variation == DEFAULT_VARIATION {
        String::new()
    } else {
        variation.to_owned()
    }
}

/// `default` first, then alphabetically.
pub fn sorted_variations<'a>(keys: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut v: Vec<String> = keys.cloned().collect();
    v.sort_by(|a, b| (a != DEFAULT_VARIATION, a).cmp(&(b != DEFAULT_VARIATION, b)));
    v
}
