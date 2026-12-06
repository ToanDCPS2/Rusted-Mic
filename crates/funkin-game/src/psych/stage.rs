//! Psych `stages/<id>.json` (with Psych 1.0's `objects`) and the layout of
//! `stages/<id>.lua` → V-Slice `data/stages/<id>.json`.
//!
//! A Lua stage is read, not run: the sprite calls in its main chunk,
//! `onCreate` and `onCreatePost` give the props, and an animation played in
//! `onBeatHit` makes that prop bop. Anything computed at run time is lost.

use std::collections::HashMap;

use serde_json::{json, Value};

use super::character::{indices, pair, round, sheet};
use super::{num, text, Ctx, SLOT_SHIFT};

/// Psych's built-in stages, as V-Slice stages (id, pixel).
pub fn base_stage(psych: &str) -> (&'static str, bool) {
    match psych {
        "spooky" => ("spookyMansion", false),
        "philly" => ("phillyTrain", false),
        "limo" => ("limoRide", false),
        "mall" => ("mallXmas", false),
        "mallEvil" => ("mallEvil", false),
        "school" => ("school", true),
        "schoolEvil" => ("schoolEvil", true),
        "tank" => ("tankmanBattlefield", false),
        _ => ("mainStage", false),
    }
}

/// A prop on its way out.
#[derive(Debug, Clone)]
struct Prop {
    name: String,
    image: String,
    x: f64,
    y: f64,
    scale: [f64; 2],
    scroll: [f64; 2],
    alpha: f64,
    angle: f64,
    flip_x: bool,
    pixel: bool,
    color: Option<String>,
    /// (name, prefix, fps, loop, indices, offsets).
    anims: Vec<(String, String, f64, bool, Vec<i32>, [f64; 2])>,
    first_anim: Option<String>,
    dance_every: f64,
    /// A solid block `make_graphic` sized (w, h, colour).
    solid: Option<(f64, f64, String)>,
    /// Scaled without `updateHitbox`: Flixel scales about the centre.
    centred_scale: bool,
    visible: bool,
}

impl Prop {
    fn new(name: &str, image: &str, x: f64, y: f64) -> Self {
        Self {
            name: name.to_owned(),
            image: image.to_owned(),
            x,
            y,
            scale: [1.0, 1.0],
            scroll: [1.0, 1.0],
            alpha: 1.0,
            angle: 0.0,
            flip_x: false,
            pixel: false,
            color: None,
            anims: vec![],
            first_anim: None,
            dance_every: 0.0,
            solid: None,
            centred_scale: false,
            visible: true,
        }
    }
}

/// A `#RRGGBB` from Psych's `FFFFFF`, `0xFF...` or colour names.
fn colour(c: &str) -> Option<String> {
    let c = c.trim().trim_start_matches('#');
    let c = c.strip_prefix("0x").or_else(|| c.strip_prefix("0X")).unwrap_or(c);
    let hex = match c.to_lowercase().as_str() {
        "black" => "000000".to_owned(),
        "white" => "FFFFFF".to_owned(),
        "red" => "FF0000".to_owned(),
        "green" => "008000".to_owned(),
        "blue" => "0000FF".to_owned(),
        "gray" | "grey" => "808080".to_owned(),
        h if h.len() == 8 => h[2..].to_owned(),
        h => h.to_owned(),
    };
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{}", hex.to_uppercase()))
}

/// Convert one stage. Returns whether it's a pixel stage.
pub fn convert(ctx: &mut Ctx, id: &str, j: Option<&Value>, lua: Option<&str>) -> Result<bool, String> {
    let empty = json!({});
    let j = j.unwrap_or(&empty);
    let directory = j.get("directory").map(text).filter(|d| !d.trim().is_empty());
    let ui = j.get("stageUI").map(text).unwrap_or_default();
    let pixel = j.get("isPixelStage").and_then(Value::as_bool).unwrap_or(false) || ui == "pixel" || ui.ends_with("-pixel");
    let slot = |k: &str, d: [f64; 2]| pair(j.get(k), d);
    let pos = [slot("boyfriend", [770.0, 100.0]), slot("opponent", [100.0, 100.0]), slot("girlfriend", [400.0, 130.0])];
    let cam = [slot("camera_boyfriend", [0.0, 0.0]), slot("camera_opponent", [0.0, 0.0]), slot("camera_girlfriend", [0.0, 0.0])];
    let hide_gf = j.get("hide_girlfriend").and_then(Value::as_bool).unwrap_or(false);

    // Layers in order: props and the three character slots.
    enum Layer {
        Prop(Prop),
        Char(usize),
    }
    let mut layers = vec![];
    let objects = j.get("objects").and_then(Value::as_array);
    if let Some(objs) = objects {
        for (i, o) in objs.iter().enumerate() {
            let ty = o.get("type").map(text).unwrap_or_default();
            match ty.as_str() {
                "boyfriend" | "boyfriendGroup" => layers.push(Layer::Char(0)),
                "dad" | "dadGroup" => layers.push(Layer::Char(1)),
                "gf" | "gfGroup" => layers.push(Layer::Char(2)),
                "sprite" | "animatedSprite" | "square" => layers.push(Layer::Prop(json_prop(o, i, &ty))),
                other => ctx.note("Stages", format!("{id}: object type \"{other}\" skipped")),
            }
        }
    }
    let (mut back, mut front) = (vec![], vec![]);
    if let Some(src) = lua {
        let (b, f, skipped) = lua_props(src);
        back = b;
        front = f;
        if skipped > 0 {
            ctx.note("Stages", format!("{id}.lua: {skipped} calls the converter can't follow (scripts aren't run)"));
        }
    }
    if objects.is_none() {
        layers.extend(back.into_iter().map(Layer::Prop));
        layers.extend([Layer::Char(2), Layer::Char(1), Layer::Char(0)]);
    } else {
        // Lua sprites with `front = false` go just under the characters.
        let first_char = layers.iter().position(|l| matches!(l, Layer::Char(_))).unwrap_or(layers.len());
        for (n, p) in back.into_iter().enumerate() {
            layers.insert(first_char + n, Layer::Prop(p));
        }
    }
    layers.extend(front.into_iter().map(Layer::Prop));

    let mut props = vec![];
    let mut chars = json!({});
    let mut names: HashMap<String, usize> = HashMap::new();
    for (z, layer) in layers.into_iter().enumerate() {
        let z = z as i32 * 10;
        match layer {
            Layer::Char(c) => {
                if c == 2 && hide_gf {
                    continue;
                }
                let k = SLOT_SHIFT[c];
                let base_cam = [[-100.0, -100.0], [150.0, -100.0], [0.0, 0.0]][c];
                let mut slot = json!({
                    "zIndex": z,
                    "position": [round(pos[c][0] + k[0]), round(pos[c][1] + k[1])],
                    "cameraOffsets": [base_cam[0] + cam[c][0], base_cam[1] + cam[c][1]],
                });
                if c == 2 {
                    slot["scroll"] = json!([0.95, 0.95]);
                }
                chars[["bf", "dad", "gf"][c]] = slot;
            }
            Layer::Prop(mut p) => {
                if !p.visible {
                    continue;
                }
                let n = names.entry(p.name.clone()).or_default();
                *n += 1;
                if *n > 1 {
                    p.name = format!("{}{}", p.name, n);
                }
                if let Some(v) = prop_json(ctx, id, &p, z, directory.as_deref()) {
                    props.push(v);
                }
            }
        }
    }
    if chars.get("gf").is_none() && !hide_gf {
        chars["gf"] = json!({ "zIndex": 0, "position": [pos[2][0] + SLOT_SHIFT[2][0], pos[2][1] + SLOT_SHIFT[2][1]], "scroll": [0.95, 0.95] });
    }
    for (c, name) in ["bf", "dad"].iter().enumerate() {
        if chars.get(*name).is_none() {
            let k = SLOT_SHIFT[c];
            chars[*name] = json!({ "zIndex": 1000 + c as i32, "position": [pos[c][0] + k[0], pos[c][1] + k[1]] });
        }
    }
    if props.is_empty() && lua.is_none() {
        ctx.note("Stages", format!("{id}: no objects or Lua file, so it has no art (Psych builds it in code)"));
    }
    if let Some(speed) = j.get("camera_speed").and_then(num).filter(|s| (*s - 1.0).abs() > 1e-6) {
        ctx.note("Stages", format!("{id}: camera speed {speed} isn't converted"));
    }
    let mut data = json!({
        "version": "1.0.1",
        "name": id,
        "cameraZoom": j.get("defaultZoom").and_then(num).unwrap_or(1.05),
        "props": props,
        "characters": chars,
    });
    if let Some(d) = directory {
        data["directory"] = json!(d);
    }
    super::write_json(&ctx.out.join("data/stages").join(format!("{id}.json")), &data)?;
    Ok(pixel)
}

fn json_prop(o: &Value, i: usize, ty: &str) -> Prop {
    let name = o.get("name").map(text).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("object{i}"));
    let mut p = Prop::new(&name, &o.get("image").map(text).unwrap_or_default(), o.get("x").and_then(num).unwrap_or(0.0), o.get("y").and_then(num).unwrap_or(0.0));
    p.scale = pair(o.get("scale"), [1.0, 1.0]);
    p.scroll = pair(o.get("scroll"), [1.0, 1.0]);
    p.alpha = o.get("alpha").and_then(num).unwrap_or(1.0);
    p.angle = o.get("angle").and_then(num).unwrap_or(0.0);
    p.flip_x = o.get("flipX").and_then(Value::as_bool).unwrap_or(false);
    p.pixel = !o.get("antialiasing").and_then(Value::as_bool).unwrap_or(true);
    p.color = o.get("color").map(text).and_then(|c| colour(&c)).filter(|c| c != "#FFFFFF");
    if ty == "square" {
        // `makeGraphic(1, 1)` scaled to size.
        p.solid = Some((1.0, 1.0, p.color.take().unwrap_or_else(|| "#FFFFFF".into())));
    }
    for a in o.get("animations").and_then(Value::as_array).into_iter().flatten() {
        p.anims.push((
            a.get("anim").map(text).unwrap_or_default(),
            a.get("name").map(text).unwrap_or_default(),
            a.get("fps").and_then(num).unwrap_or(24.0),
            a.get("loop").and_then(Value::as_bool).unwrap_or(false),
            indices(a.get("indices")),
            pair(a.get("offsets"), [0.0, 0.0]),
        ));
    }
    p.first_anim = o.get("firstAnimation").map(text).filter(|a| !a.is_empty()).or_else(|| p.anims.first().map(|a| a.0.clone()));
    p
}

fn prop_json(ctx: &mut Ctx, stage: &str, p: &Prop, z: i32, library: Option<&str>) -> Option<Value> {
    let (asset, size) = if let Some((w, h, c)) = &p.solid {
        (c.clone(), (*w, *h))
    } else {
        if p.image.is_empty() {
            return None;
        }
        // Static images: the PNG's size; animated ones: the first frame.
        let size = if p.anims.is_empty() {
            ctx.any_image(&p.image, "png", library).and_then(|f| png_size(&f)).map(|(w, h)| (w as f64, h as f64))
        } else {
            sheet(ctx, &p.image, library).and_then(|s| s.frames.first().map(|f| (f.frame_w as f64, f.frame_h as f64)))
        };
        let Some(size) = size else {
            ctx.note("Stages", format!("{stage}: image \"{}\" not found", p.image));
            return None;
        };
        let key = if ctx.mod_images.contains(&p.image) { format!("default:{}", p.image) } else { p.image.clone() };
        (key, size)
    };
    let (mut x, mut y) = (p.x, p.y);
    if p.centred_scale {
        x += size.0 * (1.0 - p.scale[0]) / 2.0;
        y += size.1 * (1.0 - p.scale[1]) / 2.0;
    }
    let scale = if p.solid.is_some() { [p.scale[0] * size.0, p.scale[1] * size.1] } else { p.scale };
    let mut v = json!({
        "name": p.name,
        "assetPath": asset,
        "position": [round(x), round(y)],
        "zIndex": z,
        "isPixel": p.pixel,
        "scale": [scale[0], scale[1]],
        "alpha": p.alpha,
        "scroll": p.scroll,
        "danceEvery": p.dance_every,
    });
    if p.flip_x {
        v["flipX"] = json!(true);
    }
    if p.angle != 0.0 {
        v["angle"] = json!(p.angle);
    }
    if let Some(c) = &p.color {
        v["color"] = json!(c);
    }
    if !p.anims.is_empty() {
        let sx = p.scale[0].abs().max(1e-6);
        let sy = p.scale[1].abs().max(1e-6);
        let anims: Vec<Value> = p
            .anims
            .iter()
            .map(|(name, prefix, fps, looped, idx, off)| {
                let mut a = json!({ "name": name, "prefix": prefix, "frameRate": fps, "looped": looped, "offsets": [round(off[0] / sx), round(off[1] / sy)] });
                if !idx.is_empty() {
                    a["frameIndices"] = json!(idx);
                }
                a
            })
            .collect();
        v["animType"] = json!("sparrow");
        v["animations"] = json!(anims);
        if let Some(f) = &p.first_anim {
            v["startingAnimation"] = json!(f);
        }
    }
    Some(v)
}

/// A PNG's size, from the mod or the (maybe packed) base assets.
fn png_size(path: &std::path::Path) -> Option<(u32, u32)> {
    let bytes = funkin_core::vfs::read(path).ok()?;
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
}

// ---- Lua ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Arg {
    Str(String),
    Num(f64),
    Bool(bool),
    Other,
}

impl Arg {
    fn s(&self) -> Option<&str> {
        match self {
            Arg::Str(s) => Some(s),
            _ => None,
        }
    }
    fn n(&self) -> Option<f64> {
        match self {
            Arg::Num(n) => Some(*n),
            Arg::Str(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    fn b(&self) -> Option<bool> {
        match self {
            Arg::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

/// Remove comments, keeping strings intact.
fn strip_comments(src: &str) -> String {
    let b: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '"' || c == '\'' {
            out.push(c);
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == '\\' && i + 1 < b.len() {
                    out.push(b[i]);
                    i += 1;
                }
                out.push(b[i]);
                i += 1;
            }
            if i < b.len() {
                out.push(b[i]);
            }
            i += 1;
        } else if c == '-' && b.get(i + 1) == Some(&'-') {
            if b.get(i + 2) == Some(&'[') && b.get(i + 3) == Some(&'[') {
                let rest: String = b[i + 4..].iter().collect();
                i += 4 + rest.find("]]").map_or(rest.chars().count(), |p| rest[..p].chars().count() + 2);
            } else {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// The code of the main chunk plus the named top-level functions' bodies.
fn chunks(src: &str) -> (String, HashMap<String, String>) {
    let words: Vec<(usize, &str)> = word_spans(src);
    let mut main = String::new();
    let mut funcs = HashMap::new();
    let mut depth = 0i32;
    let mut current: Option<(String, usize)> = None;
    let mut last = 0;
    for (wi, &(at, w)) in words.iter().enumerate() {
        match w {
            "function" => {
                if depth == 0 {
                    main.push_str(&src[last..at]);
                    let name = words.get(wi + 1).map(|(_, n)| n.to_string()).unwrap_or_default();
                    current = Some((name, at));
                }
                depth += 1;
            }
            "if" | "do" => depth += 1,
            "end" => {
                depth -= 1;
                if depth == 0 {
                    if let Some((name, start)) = current.take() {
                        funcs.insert(name, src[start..at].to_owned());
                    }
                    last = at + 3;
                }
                depth = depth.max(0);
            }
            _ => {}
        }
    }
    main.push_str(&src[last.min(src.len())..]);
    (main, funcs)
}

/// Identifier words outside strings, with their byte offsets.
fn word_spans(src: &str) -> Vec<(usize, &str)> {
    let mut out = vec![];
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' || c == b'\'' {
            i += 1;
            while i < bytes.len() && bytes[i] != c {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.') {
                i += 1;
            }
            out.push((start, &src[start..i]));
        } else {
            i += 1;
        }
    }
    out
}

/// Calls `name(args)` in order.
fn calls(code: &str) -> Vec<(String, Vec<Arg>)> {
    let mut out = vec![];
    for (at, w) in word_spans(code) {
        let after = &code[at + w.len()..];
        let Some(rest) = after.trim_start().strip_prefix('(') else { continue };
        // Find the matching ')'.
        let mut depth = 1;
        let mut end = None;
        let mut in_str: Option<char> = None;
        let mut prev = ' ';
        for (i, c) in rest.char_indices() {
            match in_str {
                Some(q) => {
                    if c == q && prev != '\\' {
                        in_str = None;
                    }
                }
                None => match c {
                    '"' | '\'' => in_str = Some(c),
                    '(' | '{' => depth += 1,
                    ')' | '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(i);
                            break;
                        }
                    }
                    _ => {}
                },
            }
            prev = c;
        }
        let Some(end) = end else { continue };
        out.push((w.to_owned(), split_args(&rest[..end]).iter().map(|a| eval(a)).collect()));
    }
    out
}

fn split_args(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut depth = 0;
    let mut in_str: Option<char> = None;
    for c in s.chars() {
        match in_str {
            Some(q) => {
                cur.push(c);
                if c == q {
                    in_str = None;
                }
            }
            None => match c {
                '"' | '\'' => {
                    in_str = Some(c);
                    cur.push(c);
                }
                '(' | '{' | '[' => {
                    depth += 1;
                    cur.push(c);
                }
                ')' | '}' | ']' => {
                    depth -= 1;
                    cur.push(c);
                }
                ',' if depth == 0 => out.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            },
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// A literal, or simple arithmetic on numbers.
fn eval(a: &str) -> Arg {
    let a = a.trim();
    if a.len() >= 2 && (a.starts_with('"') && a.ends_with('"') || a.starts_with('\'') && a.ends_with('\'')) {
        return Arg::Str(a[1..a.len() - 1].to_owned());
    }
    match a {
        "true" => return Arg::Bool(true),
        "false" => return Arg::Bool(false),
        _ => {}
    }
    arith(a).map_or(Arg::Other, Arg::Num)
}

/// `+ - * /` and parentheses over number literals.
fn arith(s: &str) -> Option<f64> {
    fn expr(t: &[char], i: &mut usize) -> Option<f64> {
        let mut v = term(t, i)?;
        while *i < t.len() && (t[*i] == '+' || t[*i] == '-') {
            let op = t[*i];
            *i += 1;
            let r = term(t, i)?;
            v = if op == '+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn term(t: &[char], i: &mut usize) -> Option<f64> {
        let mut v = factor(t, i)?;
        while *i < t.len() && (t[*i] == '*' || t[*i] == '/') {
            let op = t[*i];
            *i += 1;
            let r = factor(t, i)?;
            v = if op == '*' { v * r } else { v / r };
        }
        Some(v)
    }
    fn factor(t: &[char], i: &mut usize) -> Option<f64> {
        match t.get(*i)? {
            '-' => {
                *i += 1;
                factor(t, i).map(|v| -v)
            }
            '(' => {
                *i += 1;
                let v = expr(t, i)?;
                (t.get(*i) == Some(&')')).then(|| *i += 1)?;
                Some(v)
            }
            _ => {
                let start = *i;
                while *i < t.len() && (t[*i].is_ascii_digit() || t[*i] == '.') {
                    *i += 1;
                }
                t[start..*i].iter().collect::<String>().parse().ok()
            }
        }
    }
    let t: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    let mut i = 0;
    let v = expr(&t, &mut i)?;
    (i == t.len()).then_some(v)
}

/// Props from a Lua stage: (behind the characters, in front, calls skipped).
fn lua_props(src: &str) -> (Vec<Prop>, Vec<Prop>, usize) {
    let src = strip_comments(src);
    let (main, funcs) = chunks(&src);
    let mut code = main;
    for f in ["onCreate", "onCreatePost"] {
        if let Some(body) = funcs.get(f) {
            code.push('\n');
            code.push_str(body);
        }
    }
    let mut sprites: HashMap<String, Prop> = HashMap::new();
    let mut order: Vec<(String, bool)> = vec![];
    let mut skipped = 0;
    let mut graphic_size: HashMap<String, (f64, f64)> = HashMap::new();
    for (f, args) in calls(&code) {
        let a = |i: usize| args.get(i).cloned().unwrap_or(Arg::Other);
        let tag = a(0).s().map(str::to_owned).unwrap_or_default();
        let sprite = sprites.get_mut(&tag);
        match (f.as_str(), sprite) {
            ("makeLuaSprite" | "makeAnimatedLuaSprite", _) => {
                let p = Prop::new(&tag, a(1).s().unwrap_or(""), a(2).n().unwrap_or(0.0), a(3).n().unwrap_or(0.0));
                sprites.insert(tag, p);
            }
            ("addAnimationByPrefix" | "luaSpriteAddAnimationByPrefix", Some(p)) => {
                let name = a(1).s().unwrap_or("").to_owned();
                p.anims.retain(|x| x.0 != name);
                p.anims.push((name, a(2).s().unwrap_or("").to_owned(), a(3).n().unwrap_or(24.0), a(4).b().unwrap_or(true), vec![], [0.0, 0.0]));
            }
            ("addAnimationByIndices" | "addAnimationByIndicesLoop" | "luaSpriteAddAnimationByIndices", Some(p)) => {
                let name = a(1).s().unwrap_or("").to_owned();
                let idx = a(3).s().map(|s| indices(Some(&Value::String(s.to_owned())))).unwrap_or_default();
                p.anims.retain(|x| x.0 != name);
                p.anims.push((name, a(2).s().unwrap_or("").to_owned(), a(4).n().unwrap_or(24.0), f == "addAnimationByIndicesLoop" || a(5).b().unwrap_or(false), idx, [0.0, 0.0]));
            }
            ("addOffset", Some(p)) => {
                let name = a(1).s().unwrap_or("").to_owned();
                if let Some(x) = p.anims.iter_mut().find(|x| x.0 == name) {
                    x.5 = [a(2).n().unwrap_or(0.0), a(3).n().unwrap_or(0.0)];
                }
            }
            ("playAnim" | "objectPlayAnimation" | "luaSpritePlayAnimation", Some(p)) => p.first_anim = a(1).s().map(str::to_owned),
            ("setScrollFactor", Some(p)) => p.scroll = [a(1).n().unwrap_or(1.0), a(2).n().unwrap_or(1.0)],
            ("scaleObject", Some(p)) => {
                p.scale = [a(1).n().unwrap_or(1.0), a(2).n().unwrap_or(1.0)];
                p.centred_scale = a(3).b() == Some(false);
            }
            ("setGraphicSize", Some(p)) => {
                graphic_size.insert(tag.clone(), (a(1).n().unwrap_or(0.0), a(2).n().unwrap_or(0.0)));
                p.centred_scale = a(3).b() == Some(false);
            }
            ("updateHitbox", Some(p)) => p.centred_scale = false,
            ("makeGraphic" | "luaSpriteMakeGraphic", Some(p)) => {
                let c = a(3).s().and_then(colour).unwrap_or_else(|| "#FFFFFF".into());
                p.solid = Some((a(1).n().unwrap_or(1.0), a(2).n().unwrap_or(1.0), c));
            }
            ("setProperty", _) => {
                let key = a(0).s().unwrap_or("").to_owned();
                let Some((tag, prop)) = key.split_once('.') else { continue };
                let Some(p) = sprites.get_mut(tag) else { continue };
                let v = a(1);
                match prop {
                    "alpha" => p.alpha = v.n().unwrap_or(p.alpha),
                    "visible" => p.visible = v.b().unwrap_or(true),
                    "antialiasing" => p.pixel = v.b() == Some(false),
                    "flipX" => p.flip_x = v.b().unwrap_or(false),
                    "angle" => p.angle = v.n().unwrap_or(0.0),
                    "x" => p.x = v.n().unwrap_or(p.x),
                    "y" => p.y = v.n().unwrap_or(p.y),
                    "scale.x" => {
                        p.scale[0] = v.n().unwrap_or(1.0);
                        p.centred_scale = true;
                    }
                    "scale.y" => {
                        p.scale[1] = v.n().unwrap_or(1.0);
                        p.centred_scale = true;
                    }
                    "scrollFactor.x" => p.scroll[0] = v.n().unwrap_or(1.0),
                    "scrollFactor.y" => p.scroll[1] = v.n().unwrap_or(1.0),
                    "color" => p.color = v.n().map(|c| format!("#{:06X}", (c as i64) & 0xFFFFFF)),
                    _ => skipped += 1,
                }
            }
            ("addLuaSprite", Some(_)) => {
                order.retain(|(t, _)| *t != tag);
                order.push((tag, a(1).b().unwrap_or(false)));
            }
            ("removeLuaSprite", _) => order.retain(|(t, _)| *t != tag),
            ("doTween" | "doTweenX" | "doTweenY" | "doTweenAlpha" | "doTweenAngle" | "doTweenColor" | "runTimer" | "setShaderFloat" | "initLuaShader" | "setSpriteShader" | "screenCenter" | "setBlendMode" | "setObjectCamera" | "setObjectOrder", _) => skipped += 1,
            _ => {}
        }
    }
    // `setGraphicSize(w, h)` needs the image size: keep it as a scale factor to resolve later.
    for (tag, (w, h)) in graphic_size {
        if let Some(p) = sprites.get_mut(&tag) {
            if let Some((sw, sh, _)) = &p.solid {
                p.scale = [if w > 0.0 { w / sw } else { 1.0 }, if h > 0.0 { h / sh } else if w > 0.0 { w / sw } else { 1.0 }];
            }
        }
    }
    // Bopping: an animation played on a prop every beat.
    if let Some(body) = funcs.get("onBeatHit") {
        let every = if body.contains("% 2") || body.contains("%2") { 2.0 } else { 1.0 };
        for (f, args) in calls(body) {
            if matches!(f.as_str(), "playAnim" | "objectPlayAnimation") {
                let (Some(tag), Some(anim)) = (args.first().and_then(Arg::s), args.get(1).and_then(Arg::s)) else { continue };
                if let Some(p) = sprites.get_mut(tag) {
                    p.dance_every = every;
                    for x in p.anims.iter_mut().filter(|x| x.0 == anim) {
                        x.0 = "idle".into();
                    }
                    if p.first_anim.as_deref() == Some(anim) || p.first_anim.is_none() {
                        p.first_anim = Some("idle".into());
                    }
                }
            }
        }
    }
    let (mut back, mut front) = (vec![], vec![]);
    for (tag, is_front) in order {
        if let Some(p) = sprites.remove(&tag) {
            if is_front {
                front.push(p);
            } else {
                back.push(p);
            }
        }
    }
    (back, front, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_lua_stage() {
        let src = r#"
            --[[ a block
            comment ]]
            local x = 5
            function onCreate()
                makeLuaSprite('bg', 'stageback', -600, -200 + 100) -- trailing
                setScrollFactor('bg', 0.9, 0.9)
                if not lowQuality then
                    makeAnimatedLuaSprite('crowd', 'crowd', 0, 0)
                    addAnimationByPrefix('crowd', 'bop', 'Crowd Bop', 24, false)
                    addLuaSprite('crowd', true)
                end
                setProperty('bg.alpha', 0.5)
                addLuaSprite('bg', false)
                addLuaSprite('ghost', false)
            end
            function onBeatHit()
                if curBeat % 2 == 0 then playAnim('crowd', 'bop', true) end
            end
        "#;
        let (back, front, _) = lua_props(src);
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].x, back[0].y, back[0].scroll, back[0].alpha), (-600.0, -100.0, [0.9, 0.9], 0.5));
        assert_eq!(front.len(), 1);
        assert_eq!(front[0].dance_every, 2.0);
        assert_eq!(front[0].anims[0].0, "idle");
        assert_eq!(front[0].anims[0].1, "Crowd Bop");
    }

    #[test]
    fn colours() {
        assert_eq!(colour("FFFFFF").as_deref(), Some("#FFFFFF"));
        assert_eq!(colour("0xFF00ff00").as_deref(), Some("#00FF00"));
        assert_eq!(colour("black").as_deref(), Some("#000000"));
        assert_eq!(colour("nope"), None);
    }
}
