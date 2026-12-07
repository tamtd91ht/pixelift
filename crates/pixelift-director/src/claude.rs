//! Claude plans the edit.
//!
//! One Messages API request: the photo as it looks now, any reference images, measured facts and
//! the user's instruction go in; a plan constrained by a JSON schema comes out. There is no
//! official Rust SDK, so this is the documented HTTP API through `reqwest`.

use std::collections::BTreeMap;

use pixelift_core::ops;
use pixelift_core::recipe::{Recipe, Step};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Error, ImageBytes, Result, http, net_err, status_err};

pub const SERVICE: &str = "Claude";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
const ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
const API_VERSION: &str = "2026-10-21";
/// Lets the API re-run a request on another model when a safety classifier declines it.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const SYSTEM_PROMPT: &str = include_str!("../../../prompts/director-system.md");

/// How a request proves who is calling.
#[derive(Clone)]
pub enum Auth {
    /// A Claude Console API key (`sk-ant-api…`), sent as `x-api-key`.
    ApiKey(String),
    /// A short-lived OAuth access token from a Claude Console sign-in (`ant auth login`), sent as
    /// `Authorization: Bearer`.
    Bearer(String),
}

impl Auth {
    fn is_empty(&self) -> bool {
        match self {
            Auth::ApiKey(k) | Auth::Bearer(k) => k.trim().is_empty(),
        }
    }
}

/// Everything Claude is shown for one request.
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Adjust,
    Generate,
    Both,
    None,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Adjust => "adjust",
            Kind::Generate => "generate",
            Kind::Both => "both",
            Kind::None => "none",
        }
    }
    pub fn adjusts(self) -> bool {
        matches!(self, Kind::Adjust | Kind::Both)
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
}

/// JSON schema of the answer. Structured outputs need `additionalProperties: false` on every
/// object and do not support numeric ranges, so parameters are a list of name/value pairs and
/// ranges are enforced by the engine after parsing.
fn output_schema() -> Value {
    let op_names: Vec<&str> = ops::schema().iter().map(|o| o.op).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["kind", "message", "summary", "cannot_fix", "steps", "generate_prompt"],
        "properties": {
            "kind": {"type": "string", "enum": ["adjust", "generate", "both", "none"]},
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
            "generate_prompt": {"type": "string"}
        }
    })
}

fn image_block(img: &ImageBytes) -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": img.mime, "data": img.base64()}})
}

/// Build the request body. Pure, so it can be tested without a network.
pub fn build_request(model: &str, input: &PlanInput) -> Value {
    // The stable part (rules and operation schema) is one cached system block; everything that
    // changes per request comes after it, in the user turn.
    let system = format!(
        "{SYSTEM_PROMPT}\n## Operation schema\n\n```json\n{}\n```\n",
        serde_json::to_string_pretty(&ops::schema()).unwrap_or_default()
    );
    let active: Vec<&Step> = input.current.steps.iter().filter(|s| ops::is_active(s)).collect();
    let facts = json!({
        "photo": input.facts,
        "view_sent_px": [input.photo.width, input.photo.height],
        "current_adjustments": active,
        "reference_images": input.references.len(),
        "user_painted_mask": input.has_mask,
        "image_provider_configured": input.image_provider,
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
    content.push(json!({
        "type": "text",
        "text": format!(
            "Measured facts:\n```json\n{}\n```\n\nThe user's instruction:\n<instruction>\n{}\n</instruction>",
            serde_json::to_string_pretty(&facts).unwrap_or_default(),
            input.instruction.trim()
        )
    }));
    json!({
        "model": model,
        "max_tokens": 16000,
        "fallbacks": "default",
        "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
        "output_config": {
            "effort": "medium",
            "format": {"type": "json_schema", "schema": output_schema()}
        },
        "messages": [{"role": "user", "content": content}]
    })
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
}

/// Turn a Messages API response into a validated plan. Pure.
pub fn parse_response(body: &Value, instruction: &str, seed: u32) -> Result<Plan> {
    let bad = |m: &str| Error::BadResponse(SERVICE.into(), m.to_string());
    // Always look at the stop reason before the content: a refusal is an HTTP 200.
    match body["stop_reason"].as_str() {
        Some("refusal") => {
            let why = body["stop_details"]["explanation"].as_str().unwrap_or("").to_string();
            return Err(Error::Refused(SERVICE.into(), why));
        }
        Some("max_tokens") => return Err(bad("câu trả lời bị cắt giữa chừng")),
        _ => {}
    }
    let text = body["content"]
        .as_array()
        .and_then(|blocks| blocks.iter().rev().find(|b| b["type"] == "text"))
        .and_then(|b| b["text"].as_str())
        .ok_or_else(|| bad("không có phần văn bản"))?;
    let raw: RawPlan = serde_json::from_str(text).map_err(|e| bad(&e.to_string()))?;
    let kind = match raw.kind.as_str() {
        "adjust" => Kind::Adjust,
        "generate" => Kind::Generate,
        "both" => Kind::Both,
        "none" => Kind::None,
        other => return Err(bad(&format!("kind không hợp lệ: {other}"))),
    };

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
        model: body["model"].as_str().unwrap_or("").to_string(),
    })
}

/// Ask Claude for a plan. Takes 5 to 60 seconds.
pub async fn plan(auth: &Auth, model: &str, input: &PlanInput<'_>, seed: u32) -> Result<Plan> {
    if auth.is_empty() {
        return Err(Error::NoKey(SERVICE.into()));
    }
    let model = if model.trim().is_empty() { DEFAULT_MODEL } else { model.trim() };
    let body = build_request(model, input);
    let client = http(240).map_err(|e| net_err(SERVICE, e))?;

    // One retry for overload or a dropped connection; other failures are reported as they are.
    let mut last = None;
    for attempt in 0..2 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
        let req = match auth {
            Auth::ApiKey(k) => client.post(ENDPOINT).header("x-api-key", k.trim()),
            Auth::Bearer(t) => client.post(ENDPOINT).bearer_auth(t.trim()),
        };
        let sent = req
            .header("anthropic-version", API_VERSION)
            .header("anthropic-beta", FALLBACK_BETA)
            .json(&body)
            .send()
            .await;
        let resp = match sent {
            Ok(r) => r,
            Err(e) => {
                let retry = e.is_connect();
                last = Some(net_err(SERVICE, e));
                if retry {
                    continue;
                }
                break;
            }
        };
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(|e| net_err(SERVICE, e))?;
        if status == 200 {
            let v: Value =
                serde_json::from_str(&text).map_err(|e| Error::BadResponse(SERVICE.into(), e.to_string()))?;
            return parse_response(&v, input.instruction, seed);
        }
        last = Some(status_err(SERVICE, status, &text));
        if !(status == 529 || status >= 500) {
            break;
        }
    }
    Err(last.unwrap_or_else(|| Error::Network(SERVICE.into(), "không rõ".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo() -> ImageBytes {
        ImageBytes { mime: "image/jpeg", bytes: vec![1, 2, 3], width: 1600, height: 1000 }
    }

    #[test]
    fn request_has_the_documented_shape() {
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
        };
        let b = build_request(DEFAULT_MODEL, &input);
        assert_eq!(b["model"], "claude-opus-5-5");
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        assert_eq!(b["output_config"]["format"]["schema"]["additionalProperties"], false);
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        // Sampling parameters and explicit thinking budgets are rejected by current models.
        for gone in ["temperature", "top_p", "top_k", "thinking"] {
            assert!(b.get(gone).is_none(), "{gone} must not be sent");
        }
        let content = b["messages"][0]["content"].as_array().expect("content");
        assert_eq!(content.iter().filter(|c| c["type"] == "image").count(), 2);
        assert_eq!(content[1]["source"]["data"], "AQID");
        let last = content.last().expect("text")["text"].as_str().expect("str");
        assert!(last.contains("ghép thêm người") && last.contains("\"image_provider_configured\": \"gemini\""));
        // The schema lists exactly the engine's operations.
        let ops_enum =
            &b["output_config"]["format"]["schema"]["properties"]["steps"]["items"]["properties"]["op"]["enum"];
        assert_eq!(ops_enum.as_array().map(Vec::len), Some(ops::schema().len()));
    }

    fn response(plan: Value) -> Value {
        json!({
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
            "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": plan.to_string()}],
            "stop_reason": "end_turn"
        })
    }

    #[test]
    fn parses_and_clamps_an_adjust_plan() {
        let body = response(json!({
            "kind": "adjust", "message": "Ảnh hơi tối.", "summary": "Tăng sáng.", "cannot_fix": [" "],
            "steps": [
                {"op": "exposure", "params": [{"name": "ev", "value": 9.0}], "strength": 1.5, "why": "Trung vị thấp"},
                {"op": "vibrance", "params": [{"name": "amount", "value": 0.2}, {"name": "bogus", "value": 1}], "strength": 0.8, "why": ""}
            ],
            "generate_prompt": "ignored for adjust"
        }));
        let p = parse_response(&body, "tăng sáng", 7).expect("plan");
        assert_eq!(p.kind, Kind::Adjust);
        assert!(p.generate_prompt.is_empty() && p.cannot_fix.is_empty());
        assert_eq!(p.recipe.steps.len(), ops::schema().len());
        let ev = p.recipe.steps.iter().find(|s| s.op == "exposure").expect("exposure");
        assert_eq!(ev.params["ev"], 3.0, "out-of-range value is clamped to the schema maximum");
        assert_eq!(ev.strength, 1.0);
        assert_eq!(ev.why.as_deref(), Some("Trung vị thấp"));
        assert_eq!(p.dropped, vec!["vibrance.bogus".to_string()]);
        assert_eq!(p.recipe.seed, 7);
    }

    #[test]
    fn generate_plan_needs_a_prompt() {
        let ok = response(json!({"kind": "generate", "message": "m", "summary": "s", "cannot_fix": [],
            "steps": [], "generate_prompt": "Add the man from image 2 on the left."}));
        let p = parse_response(&ok, "ghép người", 1).expect("plan");
        assert!(p.kind.generates() && !p.kind.adjusts());
        assert!(p.recipe.is_identity());
        let empty = response(json!({"kind": "both", "message": "m", "summary": "s", "cannot_fix": [],
            "steps": [], "generate_prompt": "  "}));
        assert!(matches!(parse_response(&empty, "x", 1), Err(Error::BadResponse(..))));
    }

    #[test]
    fn refusal_and_truncation_are_errors() {
        let refusal = json!({"content": [], "stop_reason": "refusal",
            "stop_details": {"type": "refusal", "category": null, "explanation": "declined"}});
        assert!(matches!(parse_response(&refusal, "x", 1), Err(Error::Refused(_, why)) if why == "declined"));
        let cut = json!({"content": [{"type": "text", "text": "{\"kind\":"}], "stop_reason": "max_tokens"});
        assert!(matches!(parse_response(&cut, "x", 1), Err(Error::BadResponse(..))));
    }

    #[test]
    fn http_errors_map_to_plain_messages() {
        let e = status_err(
            SERVICE,
            401,
            r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
        );
        assert!(matches!(e, Error::BadKey(_)));
        let e = status_err(
            SERVICE,
            400,
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"bad field"}}"#,
        );
        assert!(matches!(e, Error::Api(_, 400, m) if m == "bad field"));
        assert!(matches!(status_err(SERVICE, 429, "{}"), Error::RateLimited(..)));
    }
}
