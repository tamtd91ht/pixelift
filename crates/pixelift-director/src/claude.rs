//! What Claude is asked and what it must answer.
//!
//! Pure functions: the system prompt (rules plus the engine's operation schema), the user turn
//! (the photo as it looks now, reference images, measured facts, the instruction), the JSON
//! schema the answer must follow, and parsing that answer into a validated plan. The Claude Code
//! CLI carries the request (see [`crate::claude_code`]).

use std::collections::BTreeMap;

use pixelift_core::layer::Placement;
use pixelift_core::ops;
use pixelift_core::recipe::{Recipe, Step};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Error, ImageBytes, Result};

pub const SERVICE: &str = "Claude";
const SYSTEM_PROMPT: &str = include_str!("../../../prompts/director-system.md");
const REVIEW_PROMPT: &str = include_str!("../../../prompts/director-review.md");

/// Everything Claude is shown for one request.
#[derive(Clone, Copy)]
pub struct PlanInput<'a> {
    pub instruction: &'a str,
    /// The photo as it currently looks, downscaled.
    pub photo: &'a ImageBytes,
    pub references: &'a [ImageBytes],
    /// Measured facts about the photo (see `pixelift_core::analyze::stats_for_prompt`).
    pub facts: &'a BTreeMap<String, Value>,
    /// Adjustments currently applied.
    pub current: &'a Recipe,
    pub has_mask: bool,
    /// Whether a hosted image model is configured for generative edits.
    pub image_provider: Option<&'a str>,
    /// Which local models are installed ("matting", "inpaint").
    pub local_models: &'a [&'a str],
    /// Earlier messages of this conversation about this photo, oldest first.
    pub history: &'a [Turn],
}

/// One earlier message of the conversation: what the user asked or what the assistant answered.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Turn {
    /// "user" or "assistant".
    pub role: String,
    pub text: String,
}

/// What Claude needs from the user before it can do what was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    None,
    /// A photo to take a person, object or background from.
    ReferenceImage,
    /// The area to change, painted with the brush.
    PaintedMask,
    /// A reply in words (a choice, a detail).
    Answer,
}

impl Ask {
    pub fn as_str(self) -> &'static str {
        match self {
            Ask::None => "none",
            Ask::ReferenceImage => "reference_image",
            Ask::PaintedMask => "painted_mask",
            Ask::Answer => "answer",
        }
    }
}

/// Most earlier messages sent along, and most characters of each.
const HISTORY_TURNS: usize = 12;
const HISTORY_CHARS: usize = 1200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Adjust,
    Generate,
    Both,
    /// An edit the local models do on this machine (remove, insert, background), optionally
    /// followed by adjustments.
    Local,
    None,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Adjust => "adjust",
            Kind::Generate => "generate",
            Kind::Both => "both",
            Kind::Local => "local",
            Kind::None => "none",
        }
    }
    pub fn adjusts(self) -> bool {
        matches!(self, Kind::Adjust | Kind::Both | Kind::Local)
    }
    pub fn generates(self) -> bool {
        matches!(self, Kind::Generate | Kind::Both)
    }
}

/// Claude's plan, validated against the engine's operation schema.
#[derive(Clone, Debug)]
pub struct Plan {
    pub kind: Kind,
    pub message: String,
    pub summary: String,
    pub cannot_fix: Vec<String>,
    /// Canonical recipe (every operation present, values clamped to their ranges).
    pub recipe: Recipe,
    /// English prompt for the image model; empty when `kind` does not generate.
    pub generate_prompt: String,
    /// Operations or parameters Claude named that the engine does not have.
    pub dropped: Vec<String>,
    /// The model that actually answered (differs from the request after a fallback).
    pub model: String,
    /// Whether Claude gave any adjustments. A local edit without them keeps the current ones.
    pub has_steps: bool,
    /// The local edit, when `kind` is `local`.
    pub local: Option<LocalEdit>,
    /// What Claude asked the user for, if anything.
    pub ask: Ask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalAction {
    Remove,
    Insert,
    ReplaceBackground,
    BlurBackground,
    TransparentBackground,
}

impl LocalAction {
    pub fn as_str(self) -> &'static str {
        match self {
            LocalAction::Remove => "remove",
            LocalAction::Insert => "insert",
            LocalAction::ReplaceBackground => "replace_background",
            LocalAction::BlurBackground => "blur_background",
            LocalAction::TransparentBackground => "transparent_background",
        }
    }
    /// The local models the action needs.
    pub fn needs(self) -> &'static [&'static str] {
        match self {
            LocalAction::Remove => &["matting", "inpaint"],
            _ => &["matting"],
        }
    }
}

/// A box as fractions of an image's width and height: x0, y0, x1, y1.
pub type Frac = [f32; 4];

/// An edit for the local models, validated.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalEdit {
    pub action: LocalAction,
    /// What to remove, in the photo being edited.
    pub targets: Vec<Frac>,
    /// Which reference image (0 = the first one the user attached) to take the subject or the
    /// new background from.
    pub reference: Option<usize>,
    /// The subject inside the reference image; `None` for its main subject.
    pub subject_box: Option<Frac>,
    pub placement: Placement,
    /// How strongly to blur the background, 0–1.
    pub amount: f32,
}

/// Claude's verdict on an inserted subject.
#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    pub accept: bool,
    pub message: String,
    pub placement: Placement,
}

/// JSON schema of the answer. Structured outputs need `additionalProperties: false` on every
/// object and do not support numeric ranges, so parameters are a list of name/value pairs and
/// ranges are enforced by the engine after parsing.
pub fn output_schema() -> Value {
    let op_names: Vec<&str> = ops::schema().iter().map(|o| o.op).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["kind", "message", "summary", "cannot_fix", "steps", "generate_prompt", "local", "ask"],
        "properties": {
            "kind": {"type": "string", "enum": ["adjust", "generate", "both", "local", "none"]},
            "message": {"type": "string"},
            "summary": {"type": "string"},
            "cannot_fix": {"type": "array", "items": {"type": "string"}},
            "steps": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["op", "params", "strength", "why"],
                    "properties": {
                        "op": {"type": "string", "enum": op_names},
                        "params": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "additionalProperties": false,
                                "required": ["name", "value"],
                                "properties": {"name": {"type": "string"}, "value": {"type": "number"}}
                            }
                        },
                        "strength": {"type": "number"},
                        "why": {"type": "string"}
                    }
                }
            },
            "generate_prompt": {"type": "string"},
            "local": local_schema(),
            "ask": {"type": "string", "enum": ["none", "reference_image", "painted_mask", "answer"]}
        }
    })
}

/// A box as fractions of the image (0 = left/top, 1 = right/bottom).
fn box_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["x0", "y0", "x1", "y1"],
        "properties": {
            "x0": {"type": "number"}, "y0": {"type": "number"},
            "x1": {"type": "number"}, "y1": {"type": "number"}
        }
    })
}

fn placement_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["x", "foot_y", "height", "flip", "light_x", "shadow", "ev", "warmth"],
        "properties": {
            "x": {"type": "number"},
            "foot_y": {"type": "number"},
            "height": {"type": "number"},
            "flip": {"type": "boolean"},
            "light_x": {"type": "number"},
            "shadow": {"type": "number"},
            "ev": {"type": "number"},
            "warmth": {"type": "number"}
        }
    })
}

fn local_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["action", "target_boxes", "reference_image", "subject_box", "placement", "blur_amount"],
        "properties": {
            "action": {
                "type": "string",
                "enum": ["none", "remove", "insert", "replace_background", "blur_background", "transparent_background"]
            },
            "target_boxes": {"type": "array", "items": box_schema()},
            "reference_image": {"type": "integer"},
            "subject_box": box_schema(),
            "placement": placement_schema(),
            "blur_amount": {"type": "number"}
        }
    })
}

/// JSON schema of the answer to a placement review.
pub fn review_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["verdict", "message", "placement"],
        "properties": {
            "verdict": {"type": "string", "enum": ["accept", "adjust"]},
            "message": {"type": "string"},
            "placement": placement_schema()
        }
    })
}

fn image_block(img: &ImageBytes) -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": img.mime, "data": img.base64()}})
}

/// System prompt: the director's rules and the operation schema. Identical for every request.
pub fn system_prompt() -> String {
    format!(
        "{SYSTEM_PROMPT}\n## Operation schema\n\n```json\n{}\n```\n",
        serde_json::to_string_pretty(&ops::schema()).unwrap_or_default()
    )
}

/// Content blocks of the user turn: labelled images first, then facts and the instruction.
pub fn user_content(input: &PlanInput) -> Vec<Value> {
    let active: Vec<&Step> = input.current.steps.iter().filter(|s| ops::is_active(s)).collect();
    let facts = json!({
        "photo": input.facts,
        "view_sent_px": [input.photo.width, input.photo.height],
        "current_adjustments": active,
        "reference_images": input.references.len(),
        "user_painted_mask": input.has_mask,
        "image_provider_configured": input.image_provider,
        "local_models_installed": input.local_models,
    });
    let mut content = vec![
        json!({"type": "text", "text": "Image 1: the photo being edited, as it looks now."}),
        image_block(input.photo),
    ];
    for (i, r) in input.references.iter().enumerate() {
        content
            .push(json!({"type": "text", "text": format!("Image {}: reference image supplied by the user.", i + 2)}));
        content.push(image_block(r));
    }
    let earlier = conversation(input.history);
    content.push(json!({
        "type": "text",
        "text": format!(
            "Measured facts:\n```json\n{}\n```\n\n{earlier}The user's {}:\n<instruction>\n{}\n</instruction>\n\nAnswer with the plan in the required JSON structure.",
            serde_json::to_string_pretty(&facts).unwrap_or_default(),
            if earlier.is_empty() { "instruction" } else { "new message" },
            input.instruction.trim()
        )
    }));
    content
}

/// Earlier messages as text for the prompt, most recent last; empty when there are none.
/// The photo shown is always the current one: earlier messages may describe an older state.
fn conversation(history: &[Turn]) -> String {
    let recent = &history[history.len().saturating_sub(HISTORY_TURNS)..];
    let lines: Vec<String> = recent
        .iter()
        .filter(|t| !t.text.trim().is_empty())
        .map(|t| {
            let who = if t.role == "assistant" { "You" } else { "User" };
            let text: String = t.text.trim().chars().take(HISTORY_CHARS).collect();
            format!("{who}: {text}")
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "Earlier in this conversation about this photo (oldest first; image 1 shows the photo as it is now, after anything done since):\n<conversation>\n{}\n</conversation>\n\n",
        lines.join("\n")
    )
}

#[derive(Deserialize)]
struct RawParam {
    name: String,
    value: f64,
}

#[derive(Deserialize)]
struct RawStep {
    op: String,
    #[serde(default)]
    params: Vec<RawParam>,
    #[serde(default = "one")]
    strength: f64,
    #[serde(default)]
    why: String,
}

fn one() -> f64 {
    1.0
}

#[derive(Deserialize)]
struct RawPlan {
    kind: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    cannot_fix: Vec<String>,
    #[serde(default)]
    steps: Vec<RawStep>,
    #[serde(default)]
    generate_prompt: String,
    #[serde(default)]
    local: Option<RawLocal>,
    #[serde(default)]
    ask: String,
}

#[derive(Deserialize, Default, Clone, Copy)]
struct RawBox {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl RawBox {
    /// Ordered, clipped to the image, and at least 0.5% on each side; `None` when empty.
    fn frac(self) -> Option<Frac> {
        let c = |v: f64| if v.is_finite() { v.clamp(0.0, 1.0) as f32 } else { f32::NAN };
        let (a, b, cc, d) = (c(self.x0), c(self.y0), c(self.x1), c(self.y1));
        if [a, b, cc, d].iter().any(|v| v.is_nan()) {
            return None;
        }
        let (x0, x1, y0, y1) = (a.min(cc), a.max(cc), b.min(d), b.max(d));
        (x1 - x0 >= 0.005 && y1 - y0 >= 0.005).then_some([x0, y0, x1, y1])
    }
}

#[derive(Deserialize)]
struct RawPlacement {
    x: f32,
    foot_y: f32,
    height: f32,
    #[serde(default)]
    flip: bool,
    #[serde(default)]
    light_x: f32,
    #[serde(default)]
    shadow: f32,
    #[serde(default)]
    ev: f32,
    #[serde(default)]
    warmth: f32,
}

impl RawPlacement {
    fn placement(self) -> Placement {
        Placement {
            x: self.x,
            foot_y: self.foot_y,
            height: self.height,
            flip: self.flip,
            light_x: self.light_x,
            shadow: self.shadow,
            ev: self.ev,
            warmth: self.warmth,
            ..Placement::default()
        }
        .canonical()
    }
}

#[derive(Deserialize)]
struct RawLocal {
    action: String,
    #[serde(default)]
    target_boxes: Vec<RawBox>,
    #[serde(default)]
    reference_image: i64,
    #[serde(default)]
    subject_box: RawBox,
    placement: Option<RawPlacement>,
    #[serde(default)]
    blur_amount: f64,
}

/// Validate the local part of a plan. `references` is how many reference images were sent;
/// `has_mask` whether the user painted a mask (which can stand in for the target boxes).
fn parse_local(raw: RawLocal, references: usize, has_mask: bool) -> std::result::Result<Option<LocalEdit>, String> {
    let action = match raw.action.as_str() {
        "none" => return Ok(None),
        "remove" => LocalAction::Remove,
        "insert" => LocalAction::Insert,
        "replace_background" => LocalAction::ReplaceBackground,
        "blur_background" => LocalAction::BlurBackground,
        "transparent_background" => LocalAction::TransparentBackground,
        other => return Err(format!("thao tác không hợp lệ: {other}")),
    };
    let targets: Vec<Frac> = raw.target_boxes.iter().filter_map(|b| b.frac()).collect();
    if action == LocalAction::Remove && targets.is_empty() && !has_mask {
        return Err("cần xoá nhưng không chỉ ra vùng nào".into());
    }
    // Claude counts images from 1 (the photo); references start at image 2.
    let reference = (raw.reference_image >= 2 && ((raw.reference_image - 2) as usize) < references)
        .then(|| (raw.reference_image - 2) as usize);
    if matches!(action, LocalAction::Insert | LocalAction::ReplaceBackground) && reference.is_none() {
        return Err("cần một ảnh tham chiếu nhưng không có ảnh phù hợp".into());
    }
    let subject_box = raw.subject_box.frac().filter(|b| b != &[0.0, 0.0, 1.0, 1.0]);
    let placement = raw.placement.map(RawPlacement::placement).unwrap_or_default();
    let amount = if raw.blur_amount.is_finite() { raw.blur_amount.clamp(0.0, 1.0) as f32 } else { 0.5 };
    Ok(Some(LocalEdit { action, targets, reference, subject_box, placement, amount }))
}

/// Validate Claude's structured answer into a plan. Pure.
pub fn parse_plan(answer: &Value, instruction: &str, seed: u32, model: &str, ctx: PlanContext) -> Result<Plan> {
    let bad = |m: &str| Error::BadResponse(SERVICE.into(), m.to_string());
    let raw: RawPlan = serde_json::from_value(answer.clone()).map_err(|e| bad(&e.to_string()))?;
    let kind = match raw.kind.as_str() {
        "adjust" => Kind::Adjust,
        "generate" => Kind::Generate,
        "both" => Kind::Both,
        "local" => Kind::Local,
        "none" => Kind::None,
        other => return Err(bad(&format!("kind không hợp lệ: {other}"))),
    };
    // A filled-in local edit is the decision even if `kind` disagrees (cheap guard against
    // prompt or schema drift). Generative kinds keep priority.
    let wants_local = raw.local.as_ref().is_some_and(|l| l.action != "none");
    let kind = match kind {
        Kind::Adjust | Kind::None if wants_local => Kind::Local,
        k => k,
    };
    let local = match (kind, raw.local) {
        (Kind::Local, Some(l)) => parse_local(l, ctx.references, ctx.has_mask).map_err(|m| bad(&m))?,
        _ => None,
    };
    if kind == Kind::Local && local.is_none() {
        return Err(bad("kế hoạch chỉnh trên máy nhưng không có thao tác"));
    }
    let has_steps = !raw.steps.is_empty();

    let mut dropped = Vec::new();
    let mut steps = Vec::new();
    for s in raw.steps {
        let Some(spec) = ops::spec(&s.op) else {
            dropped.push(s.op);
            continue;
        };
        let mut params = BTreeMap::new();
        for p in s.params {
            if spec.params.iter().any(|ps| ps.name == p.name) && p.value.is_finite() {
                params.insert(p.name, p.value as f32);
            } else {
                dropped.push(format!("{}.{}", s.op, p.name));
            }
        }
        let strength = if s.strength.is_finite() { s.strength.clamp(0.0, 1.0) as f32 } else { 1.0 };
        let why = (!s.why.trim().is_empty()).then(|| s.why.trim().to_string());
        steps.push(Step { op: s.op, params, strength, enabled: true, why });
    }
    let draft = Recipe {
        version: pixelift_core::recipe::RECIPE_VERSION,
        intent: Some(instruction.trim().to_string()),
        seed,
        steps,
    };
    // `canonical` fills in every operation, clamps values to their ranges and reports leftovers.
    let (recipe, more) = draft.canonical();
    dropped.extend(more);

    let generate_prompt = if kind.generates() { raw.generate_prompt.trim().to_string() } else { String::new() };
    if kind.generates() && generate_prompt.is_empty() {
        return Err(bad("kế hoạch cần sinh ảnh nhưng không có mô tả"));
    }
    Ok(Plan {
        kind,
        message: raw.message.trim().to_string(),
        summary: raw.summary.trim().to_string(),
        cannot_fix: raw.cannot_fix.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        recipe,
        generate_prompt,
        dropped,
        model: model.to_string(),
        has_steps,
        local,
        ask: match raw.ask.as_str() {
            "reference_image" => Ask::ReferenceImage,
            "painted_mask" => Ask::PaintedMask,
            "answer" => Ask::Answer,
            _ => Ask::None,
        },
    })
}

/// What a plan is checked against besides the operation schema.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlanContext {
    /// Reference images sent with the request.
    pub references: usize,
    pub has_mask: bool,
}

/// What Claude is shown to review an inserted subject.
pub struct ReviewInput<'a> {
    pub instruction: &'a str,
    /// The whole photo with the subject placed, downscaled.
    pub composite: &'a ImageBytes,
    /// A closer view round the subject, at higher resolution.
    pub closeup: &'a ImageBytes,
    pub placement: Placement,
    /// What the engine reported (shadow, light match).
    pub note: &'a str,
}

/// System prompt of the placement review.
pub fn review_prompt() -> String {
    REVIEW_PROMPT.to_string()
}

pub fn review_content(input: &ReviewInput) -> Vec<Value> {
    let p = input.placement;
    let current = json!({
        "x": p.x, "foot_y": p.foot_y, "height": p.height, "flip": p.flip,
        "light_x": p.light_x, "shadow": p.shadow, "ev": p.ev, "warmth": p.warmth
    });
    vec![
        json!({"type": "text", "text": "Image 1: the photo with the subject placed, whole."}),
        image_block(input.composite),
        json!({"type": "text", "text": "Image 2: a closer view round the placed subject."}),
        image_block(input.closeup),
        json!({"type": "text", "text": format!(
            "The user's instruction:\n<instruction>\n{}\n</instruction>\n\nCurrent placement:\n```json\n{}\n```\n\nEngine notes: {}\n\nAnswer with your verdict in the required JSON structure.",
            input.instruction.trim(),
            serde_json::to_string_pretty(&current).unwrap_or_default(),
            if input.note.trim().is_empty() { "none" } else { input.note.trim() }
        )}),
    ]
}

#[derive(Deserialize)]
struct RawReview {
    verdict: String,
    #[serde(default)]
    message: String,
    placement: Option<RawPlacement>,
}

/// Validate Claude's verdict on a placement. Pure.
pub fn parse_review(answer: &Value, current: Placement) -> Result<Review> {
    let bad = |m: &str| Error::BadResponse(SERVICE.into(), m.to_string());
    let raw: RawReview = serde_json::from_value(answer.clone()).map_err(|e| bad(&e.to_string()))?;
    let accept = match raw.verdict.as_str() {
        "accept" => true,
        "adjust" => false,
        other => return Err(bad(&format!("verdict không hợp lệ: {other}"))),
    };
    let placement = if accept {
        current
    } else {
        let p = raw.placement.map(RawPlacement::placement).ok_or_else(|| bad("thiếu vị trí mới"))?;
        Placement { harmonize: current.harmonize, ..p }
    };
    Ok(Review { accept, message: raw.message.trim().to_string(), placement })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo() -> ImageBytes {
        ImageBytes { mime: "image/jpeg", bytes: vec![1, 2, 3], width: 1600, height: 1000 }
    }

    #[test]
    fn prompt_and_content_carry_everything_claude_needs() {
        let facts = BTreeMap::new();
        let current = Recipe::neutral(1);
        let refs = [photo()];
        let input = PlanInput {
            instruction: " ghép thêm người ở image 2 vào bên trái ",
            photo: &photo(),
            references: &refs,
            facts: &facts,
            current: &current,
            has_mask: false,
            image_provider: Some("gemini"),
            local_models: &["matting"],
            history: &[],
        };
        let content = user_content(&input);
        assert_eq!(content.iter().filter(|c| c["type"] == "image").count(), 2);
        assert_eq!(content[1]["source"]["data"], "AQID");
        let last = content.last().expect("text")["text"].as_str().expect("str");
        assert!(last.contains("ghép thêm người") && last.contains("\"image_provider_configured\": \"gemini\""));
        assert!(last.contains("\"local_models_installed\""));
        assert!(!last.contains("<conversation>"), "a first message has no history");

        // A reply: the earlier messages come along, oldest first, and the new message is named so.
        let history = vec![
            Turn { role: "user".into(), text: "Thay nền bằng phông 20-11".into() },
            Turn { role: "assistant".into(), text: "Bạn có ảnh phông nền không?".into() },
        ];
        let reply = PlanInput { instruction: "Đây là ảnh phông", history: &history, ..input };
        let content = user_content(&reply);
        let last = content.last().expect("text")["text"].as_str().expect("str");
        let (u, a) = (last.find("User: Thay nền").expect("user"), last.find("You: Bạn có ảnh").expect("assistant"));
        assert!(u < a && last.contains("new message") && last.contains("Đây là ảnh phông"));
        assert!(system_prompt().contains("\"white_balance\""));
        let schema = output_schema();
        assert_eq!(schema["additionalProperties"], false);
        let ops_enum = &schema["properties"]["steps"]["items"]["properties"]["op"]["enum"];
        assert_eq!(ops_enum.as_array().map(Vec::len), Some(ops::schema().len()));
    }

    #[test]
    fn parses_and_clamps_an_adjust_plan() {
        let answer = json!({
            "kind": "adjust", "message": "Ảnh hơi tối.", "summary": "Tăng sáng.", "cannot_fix": [" "],
            "steps": [
                {"op": "exposure", "params": [{"name": "ev", "value": 9.0}], "strength": 1.5, "why": "Trung vị thấp"},
                {"op": "vibrance", "params": [{"name": "amount", "value": 0.2}, {"name": "bogus", "value": 1}], "strength": 0.8, "why": ""}
            ],
            "generate_prompt": "ignored for adjust"
        });
        let p = parse_plan(&answer, "tăng sáng", 7, "claude-opus-5-5", PlanContext::default()).expect("plan");
        assert_eq!(p.kind, Kind::Adjust);
        assert!(p.generate_prompt.is_empty() && p.cannot_fix.is_empty());
        assert_eq!(p.recipe.steps.len(), ops::schema().len());
        let ev = p.recipe.steps.iter().find(|s| s.op == "exposure").expect("exposure");
        assert_eq!(ev.params["ev"], 3.0, "out-of-range value is clamped to the schema maximum");
        assert_eq!(ev.strength, 1.0);
        assert_eq!(ev.why.as_deref(), Some("Trung vị thấp"));
        assert_eq!(p.dropped, vec!["vibrance.bogus".to_string()]);
        assert_eq!(p.recipe.seed, 7);
        assert_eq!(p.model, "claude-opus-5-5");
    }

    #[test]
    fn generate_plan_needs_a_prompt() {
        let ok = json!({"kind": "generate", "message": "m", "summary": "s", "cannot_fix": [],
            "steps": [], "generate_prompt": "Add the man from image 2 on the left."});
        let p = parse_plan(&ok, "ghép người", 1, "", PlanContext::default()).expect("plan");
        assert!(p.kind.generates() && !p.kind.adjusts());
        assert!(p.recipe.is_identity());
        let empty = json!({"kind": "both", "message": "m", "summary": "s", "cannot_fix": [],
            "steps": [], "generate_prompt": "  "});
        assert!(matches!(parse_plan(&empty, "x", 1, "", PlanContext::default()), Err(Error::BadResponse(..))));
        assert!(matches!(
            parse_plan(&json!({"kind": "dance"}), "x", 1, "", PlanContext::default()),
            Err(Error::BadResponse(..))
        ));
    }

    fn local_answer(local: Value) -> Value {
        json!({"kind": "local", "message": "m", "summary": "s", "cannot_fix": [], "steps": [],
            "generate_prompt": "", "local": local})
    }

    fn placement_json() -> Value {
        json!({"x": 0.3, "foot_y": 0.9, "height": 0.5, "flip": true, "light_x": -0.5, "shadow": 2.0, "ev": 0.0, "warmth": 0.1})
    }

    #[test]
    fn parses_local_edits_and_checks_what_they_need() {
        let zero = json!({"x0": 0, "y0": 0, "x1": 0, "y1": 0});
        let remove = local_answer(json!({"action": "remove",
            "target_boxes": [{"x0": 0.7, "y0": 0.6, "x1": 0.5, "y1": 0.9}, {"x0": 0.2, "y0": 0.2, "x1": 0.2, "y1": 0.3}],
            "reference_image": 0, "subject_box": zero, "placement": placement_json(), "blur_amount": 0}));
        let p = parse_plan(&remove, "xoá người", 1, "", PlanContext::default()).expect("plan");
        assert_eq!(p.kind, Kind::Local);
        assert!(!p.has_steps, "no steps: the current adjustments stay");
        let l = p.local.expect("local");
        assert_eq!(l.action, LocalAction::Remove);
        assert_eq!(l.targets, vec![[0.5, 0.6, 0.7, 0.9]], "ordered, and the empty box dropped");

        // "adjust" with a removal filled in: the removal is what was meant.
        let mut mislabelled = remove.clone();
        mislabelled["kind"] = json!("adjust");
        let p = parse_plan(&mislabelled, "xoá rong biển", 1, "", PlanContext::default()).expect("plan");
        assert_eq!((p.kind, p.local.map(|l| l.action)), (Kind::Local, Some(LocalAction::Remove)));

        let no_box = local_answer(json!({"action": "remove", "target_boxes": [], "reference_image": 0,
            "subject_box": zero, "placement": placement_json(), "blur_amount": 0}));
        assert!(parse_plan(&no_box, "x", 1, "", PlanContext::default()).is_err());
        let with_mask = PlanContext { references: 0, has_mask: true };
        assert!(parse_plan(&no_box, "x", 1, "", with_mask).is_ok(), "a painted mask stands in for the boxes");

        let insert = local_answer(json!({"action": "insert", "target_boxes": [], "reference_image": 2,
            "subject_box": {"x0": 0, "y0": 0, "x1": 1, "y1": 1}, "placement": placement_json(), "blur_amount": 0}));
        assert!(parse_plan(&insert, "ghép", 1, "", PlanContext::default()).is_err(), "no reference sent");
        let ctx = PlanContext { references: 1, has_mask: false };
        let l = parse_plan(&insert, "ghép", 1, "", ctx).expect("plan").local.expect("local");
        assert_eq!((l.action, l.reference, l.subject_box), (LocalAction::Insert, Some(0), None));
        assert!(l.placement.flip && l.placement.shadow == 1.0, "clamped: {:?}", l.placement);
        assert_eq!(l.action.needs(), &["matting"]);

        // The CLI constrains the answer to the schema: "local" must be choosable and required.
        let schema = output_schema();
        assert!(schema["properties"]["kind"]["enum"].as_array().is_some_and(|e| e.contains(&json!("local"))));
        assert!(schema["required"].as_array().is_some_and(|r| r.contains(&json!("local"))));
        assert_eq!(schema["properties"]["ask"]["enum"][1], "reference_image");
        assert!(schema["required"].as_array().is_some_and(|r| r.contains(&json!("ask"))));
        let mut asking = remove.clone();
        asking["ask"] = json!("reference_image");
        assert_eq!(parse_plan(&asking, "x", 1, "", PlanContext::default()).expect("plan").ask, Ask::ReferenceImage);
        assert_eq!(parse_plan(&remove, "x", 1, "", PlanContext::default()).expect("plan").ask, Ask::None);
        let local_schema = &schema["properties"]["local"];
        assert_eq!(local_schema["additionalProperties"], false);
        assert_eq!(local_schema["properties"]["placement"]["additionalProperties"], false);
    }

    #[test]
    fn parses_a_review() {
        let current = Placement { harmonize: 0.3, ..Placement::default() };
        let ok =
            parse_review(&json!({"verdict": "accept", "message": " Ổn. ", "placement": placement_json()}), current)
                .expect("review");
        assert!(ok.accept && ok.placement == current && ok.message == "Ổn.");
        let moved = parse_review(
            &json!({"verdict": "adjust", "message": "Dời sang trái.", "placement": placement_json()}),
            current,
        )
        .expect("review");
        assert!(!moved.accept && moved.placement.x == 0.3 && moved.placement.harmonize == 0.3);
        assert!(
            parse_review(&json!({"verdict": "maybe", "message": "", "placement": placement_json()}), current).is_err()
        );
        assert_eq!(review_schema()["additionalProperties"], false);
        assert!(review_prompt().contains("Ground contact"));
    }
}
