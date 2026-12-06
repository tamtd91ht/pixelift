//! Hosted image models for edits that need invented pixels.
//!
//! Contracts are recorded in `.claude/reference/provider-apis.md`. Each provider takes the photo
//! (already downscaled and stripped of metadata by the caller), optional reference images, an
//! optional mask and a prompt, and returns the encoded bytes of a full edited frame. The caller
//! composites only the changed region back over the original.

use std::time::{Duration, Instant};

use base64::Engine;
use serde::Serialize;
use serde_json::{Value, json};

use crate::{Error, ImageBytes, Result, http, net_err, status_err};

/// A provider the user can choose in Settings.
#[derive(Clone, Debug, Serialize)]
pub struct ProviderSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub default_model: &'static str,
    pub note: &'static str,
    pub key_url: &'static str,
    /// Longest edge worth sending, in pixels.
    #[serde(skip)]
    pub max_long_edge: u32,
    /// Aspect ratios the provider can return; `None` means it follows the input image.
    #[serde(skip)]
    pub fixed_sizes: Option<&'static [(u32, u32)]>,
}

pub fn registry() -> &'static [ProviderSpec] {
    const OPENAI_SIZES: &[(u32, u32)] = &[(1024, 1024), (1536, 1024), (1024, 1536)];
    &[
        ProviderSpec {
            id: "gemini",
            label: "Google Gemini (Nano Banana)",
            default_model: "gemini-nano-banana-2.1",
            note: "Giá thấp, ghép người và vật từ ảnh tham chiếu tốt. Không nhận vùng chọn chính xác: Pixelift tự giới hạn vùng thay đổi khi ghép lại.",
            key_url: "https://aistudio.google.com/apikey",
            max_long_edge: 2048,
            fixed_sizes: None,
        },
        ProviderSpec {
            id: "openai",
            label: "OpenAI GPT Image",
            default_model: "gpt-image-2.6-sunburst",
            note: "Chỉnh sửa theo lời tả chính xác nhất, chậm hơn (tới 2 phút) và đắt hơn. Có thể cần xác minh tổ chức.",
            key_url: "https://platform.openai.com/api-keys",
            max_long_edge: 1536,
            fixed_sizes: Some(OPENAI_SIZES),
        },
        ProviderSpec {
            id: "bfl",
            label: "Black Forest Labs FLUX",
            default_model: "flux-3.1-image",
            note: "Tôn trọng vùng chọn tuyệt đối: ngoài vùng tô, từng điểm ảnh giữ nguyên. Hợp khi bạn đã tô vùng cần sửa.",
            key_url: "https://dashboard.bfl.ai/",
            max_long_edge: 2048,
            fixed_sizes: None,
        },
    ]
}

pub fn spec(id: &str) -> Option<&'static ProviderSpec> {
    registry().iter().find(|p| p.id == id)
}

/// One generative edit.
pub struct EditInput<'a> {
    /// Instruction for the image model, in English.
    pub prompt: &'a str,
    /// The photo to edit. For a provider with `fixed_sizes` it must already have one of them.
    pub base: &'a ImageBytes,
    pub references: &'a [ImageBytes],
    /// Greyscale-as-RGB PNG, white = may change, same size as `base`.
    pub mask_white_changes: Option<&'a ImageBytes>,
    /// RGBA PNG, transparent = may change, same size as `base` (the convention OpenAI uses).
    pub mask_alpha_changes: Option<&'a ImageBytes>,
}

fn full_prompt(input: &EditInput, mask_as_image: bool) -> String {
    let mut s = String::from("Image 1 is the photograph to edit. ");
    let n = input.references.len();
    if n > 0 {
        s += &format!("Images 2 to {} are reference images. ", n + 1);
    }
    if mask_as_image {
        s += &format!(
            "Image {} is a mask for image 1: change only the white area and keep the black area exactly as it is. ",
            n + 2
        );
    }
    s += "\n\n";
    s += input.prompt.trim();
    s += "\n\nKeep everything that was not mentioned exactly as it is in image 1: the same framing and size, the same \
          people and faces, the same lighting, colours and grain. The result must look like one real photograph, \
          not a collage: match light direction, perspective, scale, focus and contact shadows.";
    s
}

fn decode_b64(service: &str, data: &str) -> Result<Vec<u8>> {
    let clean = data.rsplit_once("base64,").map_or(data, |(_, d)| d);
    base64::engine::general_purpose::STANDARD
        .decode(clean.trim())
        .map_err(|e| Error::BadResponse(service.into(), e.to_string()))
}

// ---- Gemini --------------------------------------------------------------------------------

pub fn gemini_request(model: &str, input: &EditInput) -> Value {
    let img = |i: &ImageBytes| json!({"type": "image", "mime_type": i.mime, "data": i.base64()});
    let mut parts =
        vec![json!({"type": "text", "text": full_prompt(input, input.mask_white_changes.is_some())}), img(input.base)];
    parts.extend(input.references.iter().map(img));
    if let Some(m) = input.mask_white_changes {
        parts.push(img(m));
    }
    // No `response_format`: the output then follows the size of the input image.
    // `store: false`: the provider keeps interactions by default.
    json!({"model": model, "input": parts, "store": false})
}

pub fn gemini_parse(v: &Value) -> Result<Vec<u8>> {
    const S: &str = "Gemini";
    let mut text = String::new();
    for step in v["steps"].as_array().map(Vec::as_slice).unwrap_or_default() {
        if step["type"] != "model_output" {
            continue;
        }
        for part in step["content"].as_array().map(Vec::as_slice).unwrap_or_default() {
            match part["type"].as_str() {
                Some("image") => {
                    if let Some(d) = part["data"].as_str() {
                        return decode_b64(S, d);
                    }
                }
                Some("text") => text += part["text"].as_str().unwrap_or(""),
                _ => {}
            }
        }
    }
    // No image: the model declined or failed. Show whatever it said.
    let status = v["status"].as_str().unwrap_or("");
    let said: String = text.trim().chars().take(300).collect();
    if status == "completed" || status == "incomplete" || !said.is_empty() {
        Err(Error::Refused(S.into(), said))
    } else {
        Err(Error::BadResponse(S.into(), format!("không có ảnh trong kết quả (trạng thái: {status})")))
    }
}

async fn gemini(key: &str, model: &str, input: &EditInput<'_>) -> Result<Vec<u8>> {
    const S: &str = "Gemini";
    let client = http(240).map_err(|e| net_err(S, e))?;
    let resp = client
        .post("https://generativelanguage.googleapis.com/v1beta/interactions")
        .header("x-goog-api-key", key)
        .json(&gemini_request(model, input))
        .send()
        .await
        .map_err(|e| net_err(S, e))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.map_err(|e| net_err(S, e))?;
    if status != 200 {
        return Err(status_err(S, status, &text));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| Error::BadResponse(S.into(), e.to_string()))?;
    gemini_parse(&v)
}

// ---- OpenAI --------------------------------------------------------------------------------

pub fn openai_request(model: &str, input: &EditInput) -> Value {
    let mut images = vec![json!({"image_url": input.base.data_uri()})];
    images.extend(input.references.iter().map(|r| json!({"image_url": r.data_uri()})));
    let mut body = json!({
        "model": model,
        "prompt": full_prompt(input, false),
        "images": images,
        "size": format!("{}x{}", input.base.width, input.base.height),
        "quality": "high",
        "output_format": "png",
        "n": 1
    });
    if let Some(m) = input.mask_alpha_changes {
        body["mask"] = json!({"image_url": m.data_uri()});
    }
    body
}

pub fn openai_parse(v: &Value) -> Result<Vec<u8>> {
    const S: &str = "OpenAI";
    let d = v["data"][0]["b64_json"]
        .as_str()
        .ok_or_else(|| Error::BadResponse(S.into(), "không có ảnh trong kết quả".into()))?;
    decode_b64(S, d)
}

async fn openai(key: &str, model: &str, input: &EditInput<'_>) -> Result<Vec<u8>> {
    const S: &str = "OpenAI";
    let client = http(300).map_err(|e| net_err(S, e))?;
    let resp = client
        .post("https://api.openai.com/v1/images/edits")
        .bearer_auth(key)
        .json(&openai_request(model, input))
        .send()
        .await
        .map_err(|e| net_err(S, e))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.map_err(|e| net_err(S, e))?;
    if status != 200 {
        return Err(status_err(S, status, &text));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| Error::BadResponse(S.into(), e.to_string()))?;
    openai_parse(&v)
}

// ---- Black Forest Labs ---------------------------------------------------------------------

pub fn bfl_request(input: &EditInput) -> Value {
    let mut images = vec![json!(input.base.data_uri())];
    images.extend(input.references.iter().map(|r| json!(r.data_uri())));
    // The schema rejects unknown fields, so send only documented ones.
    let mut body = json!({
        "prompt": full_prompt(input, false),
        "images": images,
        "aspect_ratio": "match_first_image",
        "resolution": "match_first_image",
        "output_format": "png",
        "mode": "quality",
        "safety_tolerance": 2
    });
    if let Some(m) = input.mask_white_changes {
        body["mask"] = json!(m.data_uri());
    }
    body
}

/// What one poll of a BFL task says.
#[derive(Debug, PartialEq)]
pub enum BflPoll {
    Pending,
    Ready(String),
}

pub fn bfl_poll_parse(v: &Value) -> Result<BflPoll> {
    const S: &str = "Black Forest Labs";
    match v["status"].as_str().unwrap_or("") {
        "Ready" => v["result"]["sample"]
            .as_str()
            .map(|u| BflPoll::Ready(u.to_string()))
            .ok_or_else(|| Error::BadResponse(S.into(), "không có đường dẫn ảnh".into())),
        "Request Moderated" | "Content Moderated" => {
            let why = v["details"]["Moderation Reasons"].to_string();
            Err(Error::Refused(S.into(), if why == "null" { String::new() } else { why }))
        }
        "Error" | "Failed" | "Task not found" => {
            Err(Error::Api(S.into(), 200, v["details"].to_string().chars().take(300).collect()))
        }
        _ => Ok(BflPoll::Pending),
    }
}

fn https_only(service: &str, url: &str) -> Result<()> {
    if url.starts_with("https://") {
        Ok(())
    } else {
        Err(Error::BadResponse(service.into(), "đường dẫn kết quả không phải https".into()))
    }
}

async fn bfl(key: &str, model: &str, input: &EditInput<'_>) -> Result<Vec<u8>> {
    const S: &str = "Black Forest Labs";
    if !model.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')) {
        return Err(Error::Api(S.into(), 0, "tên model không hợp lệ".into()));
    }
    let client = http(120).map_err(|e| net_err(S, e))?;
    let resp = client
        .post(format!("https://api.bfl.ai/v1/{model}"))
        .header("x-key", key)
        .json(&bfl_request(input))
        .send()
        .await
        .map_err(|e| net_err(S, e))?;
    let status = resp.status().as_u16();
    let text = resp.text().await.map_err(|e| net_err(S, e))?;
    if !(200..300).contains(&status) {
        return Err(status_err(S, status, &text));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| Error::BadResponse(S.into(), e.to_string()))?;
    let poll_url = v["polling_url"]
        .as_str()
        .ok_or_else(|| Error::BadResponse(S.into(), "không có polling_url".into()))?
        .to_string();
    https_only(S, &poll_url)?;

    let started = Instant::now();
    loop {
        if started.elapsed() > Duration::from_secs(300) {
            return Err(Error::Timeout(S.into()));
        }
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let r = client.get(&poll_url).header("x-key", key).send().await.map_err(|e| net_err(S, e))?;
        let st = r.status().as_u16();
        let body = r.text().await.map_err(|e| net_err(S, e))?;
        if st != 200 {
            return Err(status_err(S, st, &body));
        }
        let v: Value = serde_json::from_str(&body).map_err(|e| Error::BadResponse(S.into(), e.to_string()))?;
        if let BflPoll::Ready(url) = bfl_poll_parse(&v)? {
            // The signed URL expires in minutes: fetch it now. It is not our API, so no key is sent.
            https_only(S, &url)?;
            let img = client.get(&url).send().await.map_err(|e| net_err(S, e))?;
            if !img.status().is_success() {
                return Err(Error::Api(S.into(), img.status().as_u16(), "không tải được ảnh kết quả".into()));
            }
            return Ok(img.bytes().await.map_err(|e| net_err(S, e))?.to_vec());
        }
    }
}

/// Run a generative edit and return the encoded result image.
pub async fn edit(provider: &str, key: &str, model: &str, input: &EditInput<'_>) -> Result<Vec<u8>> {
    let spec = spec(provider).ok_or_else(|| Error::Api(provider.into(), 0, "nhà cung cấp không được hỗ trợ".into()))?;
    let key = key.trim();
    if key.is_empty() {
        return Err(Error::NoKey(spec.label.into()));
    }
    let model = if model.trim().is_empty() { spec.default_model } else { model.trim() };
    match spec.id {
        "gemini" => gemini(key, model, input).await,
        "openai" => openai(key, model, input).await,
        _ => bfl(key, model, input).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(mime: &'static str) -> ImageBytes {
        ImageBytes { mime, bytes: vec![1, 2, 3], width: 1536, height: 1024 }
    }

    fn input<'a>(base: &'a ImageBytes, refs: &'a [ImageBytes], mask: Option<&'a ImageBytes>) -> EditInput<'a> {
        EditInput {
            prompt: "Add the man from image 2.",
            base,
            references: refs,
            mask_white_changes: mask,
            mask_alpha_changes: mask,
        }
    }

    #[test]
    fn gemini_request_and_response() {
        let (b, r, m) = (img("image/jpeg"), [img("image/jpeg")], img("image/png"));
        let req = gemini_request("gemini-nano-banana-2.1", &input(&b, &r, Some(&m)));
        assert_eq!(req["store"], false);
        assert!(req.get("response_format").is_none());
        let parts = req["input"].as_array().expect("input");
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[1]["data"], "AQID");
        assert!(parts[0]["text"].as_str().expect("t").contains("Image 3 is a mask"));

        let ok = json!({"status": "completed", "steps": [
            {"type": "thought"},
            {"type": "model_output", "content": [{"type": "text", "text": "done"}, {"type": "image", "mime_type": "image/jpeg", "data": "AQID"}]}]});
        assert_eq!(gemini_parse(&ok).expect("bytes"), vec![1, 2, 3]);
        let refused = json!({"status": "completed", "steps": [{"type": "model_output", "content": [{"type": "text", "text": "I can't help with that."}]}]});
        assert!(matches!(gemini_parse(&refused), Err(Error::Refused(_, t)) if t.contains("can't")));
        assert!(matches!(gemini_parse(&json!({"status": "failed"})), Err(Error::BadResponse(..))));
    }

    #[test]
    fn openai_request_and_response() {
        let (b, m) = (img("image/png"), img("image/png"));
        let req = openai_request("gpt-image-2.6-sunburst", &input(&b, &[], Some(&m)));
        assert_eq!(req["size"], "1536x1024");
        assert_eq!(req["images"][0]["image_url"], "data:image/png;base64,AQID");
        assert_eq!(req["mask"]["image_url"], "data:image/png;base64,AQID");
        for gone in ["input_fidelity", "response_format"] {
            assert!(req.get(gone).is_none());
        }
        assert_eq!(openai_parse(&json!({"created": 0, "data": [{"b64_json": "AQID"}]})).expect("bytes"), vec![1, 2, 3]);
        let blocked = status_err(
            "OpenAI",
            400,
            r#"{"error":{"message":"blocked","type":"x","param":null,"code":"moderation_blocked"}}"#,
        );
        assert!(matches!(blocked, Error::Refused(..)));
    }

    #[test]
    fn bfl_request_and_polling() {
        let (b, m) = (img("image/jpeg"), img("image/png"));
        let req = bfl_request(&input(&b, &[], Some(&m)));
        assert_eq!(req["aspect_ratio"], "match_first_image");
        assert!(req.get("seed").is_none());
        assert_eq!(req["mask"], "data:image/png;base64,AQID");
        assert_eq!(bfl_poll_parse(&json!({"status": "Generating"})).expect("p"), BflPoll::Pending);
        assert_eq!(
            bfl_poll_parse(&json!({"status": "Ready", "result": {"sample": "https://x/y.png"}})).expect("r"),
            BflPoll::Ready("https://x/y.png".into())
        );
        let moderated =
            json!({"status": "Content Moderated", "details": {"Moderation Reasons": ["Derivative Works Filter"]}});
        assert!(matches!(bfl_poll_parse(&moderated), Err(Error::Refused(_, w)) if w.contains("Derivative")));
        assert!(
            matches!(status_err("BFL", 422, r#"{"detail":[{"loc":["body","x"],"msg":"extra field","type":"t"}]}"#), Error::Api(_, 422, m) if m == "extra field")
        );
        assert!(https_only("x", "http://evil/").is_err());
    }

    #[test]
    fn every_provider_has_a_default_model_and_key_page() {
        for p in registry() {
            assert!(!p.default_model.is_empty() && p.key_url.starts_with("https://"));
            assert!(spec(p.id).is_some());
        }
    }
}
