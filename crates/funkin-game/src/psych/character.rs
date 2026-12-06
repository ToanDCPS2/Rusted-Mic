//! Psych `characters/<id>.json` → V-Slice `data/characters/<id>.json`.

use serde_json::{json, Value};

use super::{num, text, Ctx, Role, SLOT_SHIFT};
use crate::gfx::atlas::{parse_packer, parse_sparrow, Frame};

/// What songs need to know about a converted character.
#[derive(Debug, Clone)]
pub struct Converted {
    /// `vocals_file`: `Voices-<this>.ogg`.
    pub vocals_file: Option<String>,
    pub health_icon: String,
}

/// An image's frames, from its Sparrow `.xml` or packer `.txt`.
pub struct Sheet {
    pub frames: Vec<Frame>,
    pub packer: bool,
}

pub fn sheet(ctx: &Ctx, key: &str, library: Option<&str>) -> Option<Sheet> {
    if let Some(p) = ctx.any_image(key, "xml", library) {
        let text = funkin_core::vfs::read_to_string(&p).ok()?;
        return Some(Sheet { frames: parse_sparrow(&text), packer: false });
    }
    let p = ctx.any_image(key, "txt", library)?;
    let text = funkin_core::vfs::read_to_string(&p).ok()?;
    Some(Sheet { frames: parse_packer(&text), packer: true })
}

/// The number after `prefix` in a frame name (`idle0003` → 3).
fn suffix_num(name: &str, prefix: &str) -> Option<u32> {
    let rest = name.strip_prefix(prefix)?;
    let digits: String = rest.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    digits.parse().ok()
}

/// The first frame an animation shows (`addByPrefix` sorts by the number
/// at the end; `addByIndices` starts at `indices[0]`).
pub fn first_frame<'a>(frames: &'a [Frame], prefix: &str, indices: &[i32]) -> Option<&'a Frame> {
    let mut matching: Vec<&Frame> = frames.iter().filter(|f| f.name.starts_with(prefix)).collect();
    if let Some(&i) = indices.first() {
        return matching.iter().copied().find(|f| suffix_num(&f.name, prefix) == Some(i.max(0) as u32)).or(matching.first().copied());
    }
    matching.sort_by_key(|f| suffix_num(&f.name, prefix).unwrap_or(0));
    matching.first().copied()
}

pub fn indices(v: Option<&Value>) -> Vec<i32> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(num).map(|n| n as i32).collect(),
        Some(Value::String(s)) => s.split(',').filter_map(|p| p.trim().parse().ok()).collect(),
        _ => vec![],
    }
}

pub fn pair(v: Option<&Value>, default: [f64; 2]) -> [f64; 2] {
    match v.and_then(Value::as_array) {
        Some(a) => [a.first().and_then(num).unwrap_or(default[0]), a.get(1).and_then(num).unwrap_or(default[1])],
        None => default,
    }
}

/// Title-case an id for the character's display name.
fn display_name(id: &str) -> String {
    id.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn convert(ctx: &mut Ctx, id: &str, j: &Value, role: Option<Role>) -> Result<(), String> {
    let images: Vec<String> = j.get("image").map(text).unwrap_or_default().split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
    let main = images.first().ok_or("no image")?.clone();
    let animate = ctx.src.join("images").join(&main).join("Animation.json").is_file();
    let mut sheets = vec![];
    for img in &images {
        match sheet(ctx, img, None) {
            Some(s) => sheets.push((img.clone(), s)),
            None if animate && img == &main => {}
            None => {
                if img == &main {
                    return Err(format!("its image \"{img}\" isn't in the mod or the base game"));
                }
                ctx.note("Characters", format!("{id}: extra atlas \"{img}\" not found"));
            }
        }
    }
    let empty = Sheet { frames: vec![], packer: false };
    let main_sheet = sheets.first().filter(|(k, _)| *k == main).map(|(_, s)| s).unwrap_or(&empty);
    let render_type = if animate {
        ctx.note("Characters", format!("{id}: texture atlas character; positions may be off"));
        "animateatlas"
    } else if sheets.len() > 1 {
        "multisparrow"
    } else if main_sheet.packer {
        "packer"
    } else {
        "sparrow"
    };

    let s = j.get("scale").and_then(num).filter(|s| *s > 0.0).unwrap_or(1.0);
    let pos = pair(j.get("position"), [0.0, 0.0]);
    let cam = pair(j.get("camera_position"), [0.0, 0.0]);
    let player = role.map_or_else(|| j.get("_editor_isPlayer").and_then(Value::as_bool).unwrap_or(false), |r| r == Role::Player);
    let role = role.unwrap_or(if player { Role::Player } else { Role::Opponent });
    let k = SLOT_SHIFT[role as usize];
    // Psych's hitbox: the atlas's first frame, scaled (`setGraphicSize` + `updateHitbox`).
    let (fw0, fh0) = main_sheet.frames.first().map_or((0.0, 0.0), |f| (f.frame_w as f64, f.frame_h as f64));

    let anims: Vec<&Value> = j.get("animations").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default();
    let anim_name = |a: &Value| a.get("anim").map(text).unwrap_or_default();
    let has = |n: &str| anims.iter().any(|a| anim_name(a) == n);
    // Ours: the idle's first frame (danceLeft for a dancer).
    let hitbox_anim = if has("danceLeft") { "danceLeft" } else { "idle" };
    let mut hit = (fw0, fh0);
    let atlas_of = |prefix: &str| sheets.iter().find(|(_, sh)| sh.frames.iter().any(|f| f.name.starts_with(prefix)));
    if let Some(a) = anims.iter().find(|a| anim_name(a) == hitbox_anim) {
        let prefix = a.get("name").map(text).unwrap_or_default();
        if let Some((_, sh)) = atlas_of(&prefix) {
            if let Some(f) = first_frame(&sh.frames, &prefix, &indices(a.get("indices"))) {
                hit = (f.frame_w as f64, f.frame_h as f64);
            }
        }
    }
    let (hw, hh) = hit;

    let mut out_anims = vec![];
    for a in &anims {
        let name = anim_name(a);
        let prefix = a.get("name").map(text).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let ap = pair(a.get("offsets"), [0.0, 0.0]);
        let ox = (ap[0] - pos[0] - fw0 * (1.0 - s) / 2.0 - hw * s / 2.0 + k[0]) / s;
        let oy = (ap[1] - pos[1] - fh0 * (1.0 - s) / 2.0 - hh * s + k[1]) / s;
        let mut o = json!({
            "name": name,
            "prefix": prefix,
            "offsets": [round(ox), round(oy)],
            "looped": a.get("loop").and_then(Value::as_bool).unwrap_or(false),
            "frameRate": a.get("fps").and_then(num).unwrap_or(24.0),
        });
        let idx = indices(a.get("indices"));
        if !idx.is_empty() {
            o["frameIndices"] = json!(idx);
        }
        if render_type == "multisparrow" {
            if let Some((key, _)) = atlas_of(&prefix).filter(|(key, _)| *key != main) {
                o["assetPath"] = json!(key);
            }
        }
        out_anims.push(o);
    }

    let cx = pos[0] + fw0 * s / 2.0 + if role == Role::Player { -cam[0] } else { cam[0] } - k[0];
    let cy = pos[1] + fh0 * s / 2.0 + hh * s / 2.0 + cam[1] - k[1];
    let icon = j.get("healthicon").map(text).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "face".into());
    let pixel = j.get("no_antialiasing").and_then(Value::as_bool).unwrap_or(false);
    let data = json!({
        "version": "1.0.0",
        "name": display_name(id),
        "renderType": render_type,
        "assetPath": main,
        "scale": s,
        "offsets": [0, 0],
        "cameraOffsets": [round(cx), round(cy)],
        "isPixel": pixel,
        "danceEvery": if has("danceLeft") && has("danceRight") { 1 } else { 2 },
        "singTime": 1.1 * j.get("sing_duration").and_then(num).unwrap_or(4.0),
        "flipX": j.get("flip_x").and_then(Value::as_bool).unwrap_or(false),
        "healthIcon": { "id": icon, "isPixel": icon.ends_with("-pixel") },
        "animations": out_anims,
    });
    super::write_json(&ctx.out.join("data/characters").join(format!("{id}.json")), &data)?;
    // Psych also finds `icons/<name>.png`; ours wants `icons/icon-<name>.png`.
    let dashed = ctx.out.join(format!("images/icons/icon-{icon}.png"));
    let plain = ctx.src.join(format!("images/icons/{icon}.png"));
    if !dashed.is_file() && plain.is_file() {
        super::copy_file(&plain, &dashed)?;
    }
    let vocals_file = j.get("vocals_file").map(text).filter(|v| !v.trim().is_empty());
    ctx.characters.insert(id.to_owned(), Converted { vocals_file, health_icon: icon });
    Ok(())
}

pub fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(name: &str, w: f32) -> Frame {
        Frame { name: name.into(), x: 0.0, y: 0.0, w, h: w, frame_x: 0.0, frame_y: 0.0, frame_w: w, frame_h: w, rotated: false }
    }

    #[test]
    fn first_frame_sorts_and_indexes() {
        let f = [frame("idle0002", 2.0), frame("idle0000", 0.5), frame("idle0001", 1.0), frame("left0000", 9.0)];
        assert_eq!(first_frame(&f, "idle", &[]).unwrap().w, 0.5);
        assert_eq!(first_frame(&f, "idle", &[2, 1]).unwrap().w, 2.0);
        assert!(first_frame(&f, "up", &[]).is_none());
    }
}
