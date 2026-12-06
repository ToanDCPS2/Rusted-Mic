//! Song data: metadata, charts, levels (weeks), and a registry that discovers
//! them from an asset directory.
//!
//! Ported from `funkin/data/song/SongData.hx`, `SongRegistry.hx`,
//! `funkin/data/story/level/LevelData.hx` and `funkin/play/song/Song.hx`.
//!
//! On-disk layout (relative to the asset root, i.e. the game's `assets/` folder):
//!
//! ```text
//! data/songs/<id>/<id>-metadata[-<variation>].json
//! data/songs/<id>/<id>-chart[-<variation>].json
//! data/levels/<levelId>.json
//! songs/<id>/Inst[-<suffix>].ogg
//! songs/<id>/Voices-<char>[-<variation>].ogg
//! ```

mod chart;
pub mod fnfc;
pub mod importer;
mod level;
mod metadata;
mod registry;

pub use chart::*;
pub use level::*;
pub use metadata::*;
pub use registry::*;

/// `SongRegistry.SONG_METADATA_VERSION`: what the chart editor writes.
pub const SONG_METADATA_VERSION: &str = "2.2.4";
/// `SongRegistry.SONG_CHART_DATA_VERSION`.
pub const SONG_CHART_DATA_VERSION: &str = "2.0.0";

/// `SongRegistry.DEFAULT_GENERATEDBY` (`'${Constants.TITLE} - ${Constants.VERSION}'`).
pub fn default_generated_by() -> String {
    format!("Rusted Mic - {}", env!("CARGO_PKG_VERSION"))
}

/// Maps keyed by difficulty are written in `Constants.DEFAULT_DIFFICULTY_LIST_FULL`
/// order, then the rest alphabetically (json2object's `@:order`).
pub(crate) fn ordered_difficulty_map<S: serde::Serializer, V: serde::Serialize>(
    map: &std::collections::HashMap<String, V>,
    s: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort_by_key(|k| {
        let i = crate::constants::DEFAULT_DIFFICULTY_LIST_FULL
            .iter()
            .position(|d| d == k)
            .unwrap_or(usize::MAX);
        (i, (*k).clone())
    });
    let mut m = s.serialize_map(Some(keys.len()))?;
    for k in keys {
        m.serialize_entry(k, &map[k])?;
    }
    m.end()
}

/// Serialize a map with its keys sorted, so saved files don't depend on hash order.
pub(crate) fn sorted_map<S: serde::Serializer, V: serde::Serialize>(
    map: &std::collections::HashMap<String, V>,
    s: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&map.iter().collect::<std::collections::BTreeMap<_, _>>(), s)
}

/// [`sorted_map`] for a map of maps.
pub(crate) fn sorted_nested_map<S: serde::Serializer, V: serde::Serialize>(
    map: &std::collections::HashMap<String, std::collections::HashMap<String, V>>,
    s: S,
) -> Result<S::Ok, S::Error> {
    let sorted: std::collections::BTreeMap<_, std::collections::BTreeMap<_, _>> =
        map.iter().map(|(k, v)| (k, v.iter().collect())).collect();
    serde::Serialize::serialize(&sorted, s)
}

/// Serialize like json2object's `JsonWriter.write(data, ' ')`: pretty, one-space indent.
pub fn to_json_pretty<T: serde::Serialize>(value: &T) -> String {
    let mut out = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
    // Only fails for non-string map keys, which these types don't have.
    value.serialize(&mut ser).expect("song data serializes");
    String::from_utf8(out).expect("serde_json writes UTF-8")
}

impl SongMetadata {
    /// Port of `SongMetadata.serialize` (the version and `generatedBy` are the caller's).
    pub fn serialize_json(&self) -> String {
        to_json_pretty(self)
    }

    /// Parse `<id>-metadata[-<variation>].json` text, checking its version.
    pub fn parse_json(text: &str, name: &str, variation: &str) -> Result<Self, SongError> {
        let path = std::path::PathBuf::from(name);
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut meta: SongMetadata =
            serde_json::from_str(text).map_err(|source| SongError::Parse { path: path.clone(), source })?;
        check_version(&path, &meta.version, SONG_METADATA_VERSION_RULE)?;
        meta.variation = variation.to_owned();
        Ok(meta)
    }
}

impl SongChartData {
    /// Port of `SongChartData.serialize`.
    pub fn serialize_json(&self) -> String {
        to_json_pretty(self)
    }

    /// Parse `<id>-chart[-<variation>].json` text, checking its version. Notes
    /// and events come back sorted by time.
    pub fn parse_json(text: &str, name: &str, variation: &str) -> Result<Self, SongError> {
        let path = std::path::PathBuf::from(name);
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut chart: SongChartData =
            serde_json::from_str(text).map_err(|source| SongError::Parse { path: path.clone(), source })?;
        check_version(&path, &chart.version, SONG_CHART_DATA_VERSION_RULE)?;
        chart.variation = variation.to_owned();
        for notes in chart.notes.values_mut() {
            notes.sort_by(|a, b| a.time.total_cmp(&b.time));
        }
        chart.events.sort_by(|a, b| a.time.total_cmp(&b.time));
        Ok(chart)
    }
}

use thiserror::Error;

/// Errors produced while loading song data.
#[derive(Debug, Error)]
pub enum SongError {
    #[error("could not read {path}: {source}")]
    Io {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not parse {path}: {source}")]
    Parse {
        path: std::path::PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("{path}: unsupported data version {found} (this port supports {supported})")]
    UnsupportedVersion {
        path: std::path::PathBuf,
        found: String,
        supported: &'static str,
    },
    #[error("song '{0}' was not found")]
    NotFound(String),
    #[error("song '{song}' has no chart for difficulty '{difficulty}' (variation '{variation}')")]
    MissingDifficulty {
        song: String,
        variation: String,
        difficulty: String,
    },
}

/// Read and deserialize a JSON file with good error context.
pub(crate) fn read_json<T: serde::de::DeserializeOwned>(
    path: &std::path::Path,
) -> Result<T, SongError> {
    let text = crate::vfs::read_to_string(path).map_err(|source| SongError::Io {
        path: path.to_owned(),
        source,
    })?;
    // Some shipped JSON files start with a UTF-8 BOM.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str(text).map_err(|source| SongError::Parse {
        path: path.to_owned(),
        source,
    })
}

/// Check a semver string against a `major.minor.x`-style rule.
/// Mirrors `VersionUtil.validateVersion` for the rules used by the song registry.
pub(crate) fn check_version(
    path: &std::path::Path,
    version: &str,
    req: &'static str,
) -> Result<(), SongError> {
    let ok = semver::Version::parse(version.trim())
        .ok()
        .zip(semver::VersionReq::parse(req).ok())
        .map(|(v, r)| r.matches(&v))
        .unwrap_or(false);
    if ok {
        Ok(())
    } else {
        Err(SongError::UnsupportedVersion {
            path: path.to_owned(),
            found: version.to_owned(),
            supported: req,
        })
    }
}

/// `-<variation>` for non-default variations, empty otherwise.
pub fn variation_suffix(variation: &str) -> String {
    if variation.is_empty() || variation == crate::constants::DEFAULT_VARIATION {
        String::new()
    } else {
        format!("-{variation}")
    }
}
