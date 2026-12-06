//! Song event schemas for the event data toolbox (`SongEventSchema`).
//!
//! The base game's events are compiled classes (`funkin.play.event.*`), so
//! their schemas are ported here; scripted events (`extends SongEvent`)
//! supply theirs through the interpreter (`getEventSchema()`).

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    String,
    Integer,
    Float,
    Bool,
    Enum,
    /// A collapsible group of `children`.
    Frame,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub title: String,
    pub ty: FieldType,
    pub default: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub units: String,
    /// Enum options: (label, value), in order.
    pub keys: Vec<(String, Value)>,
    pub children: Vec<Field>,
}

#[derive(Debug, Clone)]
pub struct EventSchema {
    pub id: String,
    pub title: String,
    pub fields: Vec<Field>,
}

impl EventSchema {
    /// `getFirstField().name`: the key a non-object event value stands for.
    pub fn first_key(&self) -> Option<String> {
        fn first(f: &[Field]) -> Option<String> {
            for x in f {
                if x.ty == FieldType::Frame {
                    if let Some(n) = first(&x.children) {
                        return Some(n);
                    }
                } else {
                    return Some(x.name.clone());
                }
            }
            None
        }
        first(&self.fields)
    }

    /// Every non-frame field.
    pub fn flat(&self) -> Vec<&Field> {
        fn walk<'a>(f: &'a [Field], out: &mut Vec<&'a Field>) {
            for x in f {
                if x.ty == FieldType::Frame {
                    walk(&x.children, out);
                } else {
                    out.push(x);
                }
            }
        }
        let mut out = vec![];
        walk(&self.fields, &mut out);
        out
    }
}

fn f(name: &str, title: &str, ty: FieldType, default: Value) -> Field {
    Field { name: name.into(), title: title.into(), ty, default, min: None, max: None, step: None, units: String::new(), keys: vec![], children: vec![] }
}

impl Field {
    fn min(mut self, v: f64) -> Self {
        self.min = Some(v);
        self
    }
    fn max(mut self, v: f64) -> Self {
        self.max = Some(v);
        self
    }
    fn step(mut self, v: f64) -> Self {
        self.step = Some(v);
        self
    }
    fn units(mut self, u: &str) -> Self {
        self.units = u.into();
        self
    }
    fn keys(mut self, k: &[(&str, Value)]) -> Self {
        self.keys = k.iter().map(|(a, b)| ((*a).to_owned(), b.clone())).collect();
        self
    }
    fn frame(name: &str, title: &str, children: Vec<Field>) -> Self {
        let mut x = f(name, title, FieldType::Frame, Value::Null);
        x.children = children;
        x
    }
}

fn eases(classic: bool) -> Vec<(&'static str, Value)> {
    let mut v = vec![("Linear", json!("linear")), ("Instant (Ignores duration)", json!("INSTANT"))];
    if classic {
        v.push(("Classic (Ignores duration)", json!("CLASSIC")));
    }
    for (l, e) in [
        ("Sine", "sine"),
        ("Quad", "quad"),
        ("Cube", "cube"),
        ("Quart", "quart"),
        ("Quint", "quint"),
        ("Expo", "expo"),
        ("Smooth Step", "smoothStep"),
        ("Smoother Step", "smootherStep"),
        ("Elastic", "elastic"),
        ("Back", "back"),
        ("Bounce", "bounce"),
        ("Circ", "circ"),
    ] {
        v.push((l, json!(e)));
    }
    v
}

fn ease_dirs() -> Vec<(&'static str, Value)> {
    vec![("In", json!("In")), ("Out", json!("Out")), ("In/Out", json!("InOut"))]
}

/// The compiled song events' schemas (`funkin.play.event`).
pub fn native() -> Vec<EventSchema> {
    use FieldType::*;
    vec![
        // Not in the base game: Psych's Change Character, for converted mods.
        EventSchema {
            id: "ChangeCharacter".into(),
            title: "Change Character".into(),
            fields: vec![
                f("char", "Target", Enum, json!(1)).keys(&[("Player", json!(0)), ("Opponent", json!(1)), ("Girlfriend", json!(2))]),
                f("id", "Character ID", String, json!("dad")),
            ],
        },
        EventSchema {
            id: "FocusCamera".into(),
            title: "Focus Camera".into(),
            fields: vec![
                f("char", "Target", Enum, json!(0)).keys(&[("Position", json!(-1)), ("Player", json!(0)), ("Opponent", json!(1)), ("Girlfriend", json!(2))]),
                f("x", "X Position", Float, json!(0.0)).step(10.0).units("px"),
                f("y", "Y Position", Float, json!(0.0)).step(10.0).units("px"),
                f("duration", "Duration", Float, json!(4.0)).min(0.0).step(0.5).units("steps"),
                f("ease", "Easing Type", Enum, json!("CLASSIC")).keys(&eases(true)),
                f("easeDir", "Easing Direction", Enum, json!("In")).keys(&ease_dirs()),
            ],
        },
        EventSchema {
            id: "PlayAnimation".into(),
            title: "Play Animation".into(),
            fields: vec![
                f("target", "Target", String, json!("boyfriend")),
                f("anim", "Animation", String, json!("idle")),
                f("force", "Force", Bool, json!(false)),
            ],
        },
        EventSchema {
            id: "ScrollSpeed".into(),
            title: "Scroll Speed".into(),
            fields: vec![
                f("scroll", "Target Value", Float, json!(1.0)).min(0.1).step(0.1).units("x"),
                f("duration", "Duration", Float, json!(4.0)).min(0.0).step(0.5).units("steps"),
                f("ease", "Easing Type", Enum, json!("linear")).keys(&eases(false)),
                f("easeDir", "Easing Direction", Enum, json!("In")).keys(&ease_dirs()),
                Field::frame(
                    "advanced",
                    "Advanced",
                    vec![
                        f("strumline", "Target Strumline", Enum, json!("both")).keys(&[("Both", json!("both")), ("Player", json!("player")), ("Opponent", json!("opponent"))]),
                        f("absolute", "Absolute", Bool, json!(false)),
                    ],
                ),
            ],
        },
        EventSchema {
            id: "SetCameraBop".into(),
            title: "Set Camera Bop".into(),
            fields: vec![
                f("intensity", "Intensity", Float, json!(1.015)).min(0.0).step(0.1),
                f("offset", "Offset", Float, json!(0.0)).step(0.25).units("beats"),
                f("rate", "Rate", Float, json!(4.0)).min(0.0).step(0.25).units("beats/zoom"),
            ],
        },
        EventSchema {
            id: "SetHealthIcon".into(),
            title: "Set Health Icon".into(),
            fields: vec![
                f("char", "Target", Enum, json!(0)).keys(&[("Player", json!(0)), ("Opponent", json!(1))]),
                f("id", "Health Icon ID", String, json!("face")),
                f("shouldBop", "Should Bop?", Bool, json!(true)),
                f("scale", "Scale", Float, json!(1.0)).min(0.0).step(0.1),
                f("flipX", "Flip X?", Bool, json!(false)),
                Field::frame(
                    "advanced",
                    "Advanced",
                    vec![
                        f("isPixel", "Is Pixel?", Bool, json!(false)),
                        f("offsetX", "X Offset", Float, json!(0.0)).step(1.0).units("px"),
                        f("offsetY", "Y Offset", Float, json!(0.0)).step(1.0).units("px"),
                    ],
                ),
            ],
        },
        EventSchema {
            id: "SetTargetBopSpeed".into(),
            title: "Set Target Bop Speed".into(),
            fields: vec![
                f("target", "Target", String, json!("boyfriend")),
                f("rate", "Rate", Float, json!(1.0)).min(0.0).step(0.25).units("beats"),
            ],
        },
        EventSchema {
            id: "ZoomCamera".into(),
            title: "Zoom Camera".into(),
            fields: vec![
                f("zoom", "Zoom Level", Float, json!(1.0)).min(0.0).step(0.05).units("x"),
                f("duration", "Duration", Float, json!(4.0)).min(0.0).step(0.5).units("steps"),
                f("ease", "Easing Type", Enum, json!("linear")).keys(&eases(false)),
                f("easeDir", "Easing Direction", Enum, json!("In")).keys(&ease_dirs()),
                Field::frame(
                    "advanced",
                    "Advanced",
                    vec![
                        f("mode", "Mode", Enum, json!("direct")).keys(&[("Stage zoom", json!("stage")), ("Absolute zoom", json!("direct"))]),
                        f("widescreenScaleX", "Widescreen Scale X", Float, json!(0.0)).min(0.0).max(1.0).step(0.05),
                        f("widescreenScaleY", "Widescreen Scale Y", Float, json!(0.0)).min(0.0).max(1.0).step(0.05),
                    ],
                ),
            ],
        },
    ]
}

/// A schema from a script's `getEventSchema()` (an array of field objects).
pub fn from_script(id: &str, title: &str, schema: &Value) -> EventSchema {
    fn parse(v: &Value) -> Vec<Field> {
        let Some(arr) = v.as_array() else { return vec![] };
        arr.iter()
            .filter_map(|o| {
                let o = o.as_object()?;
                let s = |k: &str| o.get(k).and_then(|v| v.as_str()).map(str::to_owned);
                let n = |k: &str| o.get(k).and_then(|v| v.as_f64());
                let ty = match s("type").unwrap_or_default().to_lowercase().as_str() {
                    "integer" | "int" => FieldType::Integer,
                    "float" | "number" => FieldType::Float,
                    "bool" | "boolean" => FieldType::Bool,
                    "enum" => FieldType::Enum,
                    "frame" => FieldType::Frame,
                    _ => FieldType::String,
                };
                let name = s("name").unwrap_or_default();
                let keys = o
                    .get("keys")
                    .and_then(|k| k.as_object())
                    .map(|m| m.iter().map(|(a, b)| (a.clone(), b.clone())).collect())
                    .unwrap_or_default();
                Some(Field {
                    title: s("title").unwrap_or_else(|| name.clone()),
                    name,
                    ty,
                    default: o.get("defaultValue").cloned().unwrap_or(Value::Null),
                    min: n("min"),
                    max: n("max"),
                    step: n("step"),
                    units: s("units").unwrap_or_default(),
                    keys,
                    children: o.get("children").map(parse).unwrap_or_default(),
                })
            })
            .collect()
    }
    EventSchema { id: id.into(), title: if title.is_empty() || title == "null" { id.into() } else { title.into() }, fields: parse(schema) }
}
