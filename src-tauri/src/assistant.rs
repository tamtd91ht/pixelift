//! The assistant: one instruction in, an adjusted recipe and/or a generative edit out.
//!
//! Claude sees a downscaled view of the photo and decides what to do. Adjustments come back as a
//! recipe for the UI. A generative edit is sent to the chosen image provider (downscaled, without
//! metadata), and only the region the model changed is blended back over the original pixels.

use std::path::Path;
use std::sync::Arc;

// pixelift-allow: base64-pixels-over-ipc decodes the small mask PNG the UI sends in; no pixels go out as base64
use base64::Engine;
use pixelift_core::analyze::{self, PlanResult};
use pixelift_core::composite::composite_generated;
use pixelift_core::recipe::Recipe;
use pixelift_core::source::{self, Pixels, Raster};
use pixelift_core::{PREVIEW_LONG_EDGE, export, pipeline};
use pixelift_director::providers::{self, EditInput, ProviderSpec};
use pixelift_director::{ImageBytes, claude, claude_code};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::local::{self, LocalJob};
use crate::{AppState, DocInfo, MAX_UNDO, NO_DOC, analyse, blocking, chosen_provider, doc_info, err, keys};
use pixelift_core::layer::Placement as SubjectPlacement;
use pixelift_core::matte::Mask;
use tauri::Emitter;

const MAX_REFERENCES: usize = 4;
const REFERENCE_LONG_EDGE: usize = 1280;

#[derive(Deserialize)]
pub struct AssistantRequest {
    instruction: String,
    #[serde(default)]
    reference_paths: Vec<String>,
    /// PNG at preview size; white = may change.
    #[serde(default)]
    mask_png_base64: Option<String>,
    /// The conversation so far about this photo, oldest first (without this message).
    #[serde(default)]
    history: Vec<claude::Turn>,
}

#[derive(Serialize)]
pub struct AssistantResult {
    kind: &'static str,
    message: String,
    plan: Option<PlanResult>,
    info: Option<DocInfo>,
    provider: Option<String>,
    model: Option<String>,
    changed_area_pct: Option<f32>,
    /// Local models the plan needs that are not installed yet (ids).
    needs_models: Vec<String>,
    /// Set after a subject was inserted: its placement, which `place_layer` can change.
    layer: Option<SubjectPlacement>,
    /// Set after the background was blurred: the amount (0–1), which `set_background_blur` can change.
    blur: Option<f32>,
    /// Where the local models ran ("CPU" or "DirectML").
    device: Option<String>,
    /// What the reply asks the user for, so the UI can offer the action: "reference_image",
    /// "painted_mask", "answer", "models" or "image_key".
    asks: Vec<&'static str>,
}

fn rgba_of(r: &Raster) -> Result<Vec<u8>, String> {
    pipeline::render_raster(r, &Recipe::neutral(1), |_, _| true).ok_or_else(|| "Đã huỷ.".to_string())
}

fn jpeg_of(rgba: &[u8], w: usize, h: usize, quality: u8) -> Result<ImageBytes, String> {
    let bytes = export::encode_jpeg(rgba, w, h, quality).map_err(err)?;
    Ok(ImageBytes { mime: "image/jpeg", bytes, width: w as u32, height: h as u32 })
}

fn png_of(rgba: &[u8], w: usize, h: usize) -> Result<ImageBytes, String> {
    let bytes = export::encode_png(rgba, w, h).map_err(err)?;
    Ok(ImageBytes { mime: "image/png", bytes, width: w as u32, height: h as u32 })
}

/// Where the photo sits inside the frame that was sent, as pixels of that frame.
#[derive(Clone, Copy)]
struct Placement {
    canvas: (usize, usize),
    offset: (usize, usize),
    inner: (usize, usize),
}

struct Prepared {
    base: ImageBytes,
    mask_white: Option<ImageBytes>,
    mask_alpha: Option<ImageBytes>,
    /// Set when the photo was padded to a frame size the provider requires.
    placement: Option<Placement>,
}

/// Pick the allowed frame whose shape is closest to the photo's.
fn nearest_frame(w: usize, h: usize, sizes: &[(u32, u32)]) -> (usize, usize) {
    let aspect = (w as f64 / h as f64).ln();
    sizes
        .iter()
        .map(|&(cw, ch)| (cw as usize, ch as usize))
        .min_by(|a, b| {
            let d = |s: &(usize, usize)| ((s.0 as f64 / s.1 as f64).ln() - aspect).abs();
            d(a).total_cmp(&d(b))
        })
        .unwrap_or((1024, 1024))
}

/// Place `inner` RGBA in the middle of a canvas, filling the border by repeating edge pixels so
/// the model sees a plausible continuation instead of a hard frame.
fn pad_replicate(inner: &[u8], p: Placement) -> Vec<u8> {
    let ((cw, ch), (ox, oy), (iw, ih)) = (p.canvas, p.offset, p.inner);
    let mut out = vec![0u8; cw * ch * 4];
    for y in 0..ch {
        let sy = y.saturating_sub(oy).min(ih - 1);
        for x in 0..cw {
            let sx = x.saturating_sub(ox).min(iw - 1);
            out[(y * cw + x) * 4..(y * cw + x) * 4 + 4]
                .copy_from_slice(&inner[(sy * iw + sx) * 4..(sy * iw + sx) * 4 + 4]);
        }
    }
    out
}

/// Mask as grey values (0 = keep, 255 = may change) at `w`×`h`.
fn mask_grey(mask: &Raster, w: usize, h: usize) -> Result<Vec<u8>, String> {
    let rgba = rgba_of(&mask.resized(w, h).map_err(err)?)?;
    // pixelift-allow: truncating-cast integer division with +127 rounds to nearest
    Ok(rgba.chunks_exact(4).map(|p| ((p[0] as u32 * p[3] as u32 + 127) / 255) as u8).collect())
}

fn mask_images(grey: &[u8], w: usize, h: usize) -> Result<(ImageBytes, ImageBytes), String> {
    let white: Vec<u8> = grey.iter().flat_map(|&g| [g, g, g, 255]).collect();
    let alpha: Vec<u8> = grey.iter().flat_map(|&g| [0, 0, 0, 255 - g]).collect();
    Ok((png_of(&white, w, h)?, png_of(&alpha, w, h)?))
}

fn prepare(base: &Raster, mask: Option<&Raster>, spec: &ProviderSpec) -> Result<Prepared, String> {
    match spec.fixed_sizes {
        None => {
            let sent = base.fitted(spec.max_long_edge as usize).map_err(err)?;
            let (w, h) = (sent.w, sent.h);
            let masks = mask.map(|m| mask_grey(m, w, h).and_then(|g| mask_images(&g, w, h))).transpose()?;
            let (mask_white, mask_alpha) = masks.map_or((None, None), |(a, b)| (Some(a), Some(b)));
            Ok(Prepared { base: jpeg_of(&rgba_of(&sent)?, w, h, 93)?, mask_white, mask_alpha, placement: None })
        }
        Some(sizes) => {
            let (cw, ch) = nearest_frame(base.w, base.h, sizes);
            let scale = (cw as f64 / base.w as f64).min(ch as f64 / base.h as f64);
            let iw = ((base.w as f64 * scale).round() as usize).clamp(1, cw);
            let ih = ((base.h as f64 * scale).round() as usize).clamp(1, ch);
            let p = Placement { canvas: (cw, ch), offset: ((cw - iw) / 2, (ch - ih) / 2), inner: (iw, ih) };
            let inner = rgba_of(&base.resized(iw, ih).map_err(err)?)?;
            let canvas = pad_replicate(&inner, p);
            let masks = mask
                .map(|m| {
                    let g = mask_grey(m, iw, ih)?;
                    // Outside the photo nothing may change: the border is cropped away afterwards.
                    let mut full = vec![0u8; cw * ch];
                    for y in 0..ih {
                        let row = (y + p.offset.1) * cw + p.offset.0;
                        full[row..row + iw].copy_from_slice(&g[y * iw..(y + 1) * iw]);
                    }
                    mask_images(&full, cw, ch)
                })
                .transpose()?;
            let (mask_white, mask_alpha) = masks.map_or((None, None), |(a, b)| (Some(a), Some(b)));
            Ok(Prepared { base: png_of(&canvas, cw, ch)?, mask_white, mask_alpha, placement: Some(p) })
        }
    }
}

/// Decode the provider's frame and cut away any padding that was added before sending.
fn recover(bytes: &[u8], placement: Option<Placement>) -> Result<Raster, String> {
    let generated = source::load_bytes(bytes).map_err(|e| format!("Không đọc được ảnh model trả về: {e}"))?;
    let Some(p) = placement else { return Ok(generated) };
    let (gw, gh) = (generated.w, generated.h);
    let (sx, sy) = (gw as f64 / p.canvas.0 as f64, gh as f64 / p.canvas.1 as f64);
    let x0 = ((p.offset.0 as f64 * sx).round() as usize).min(gw - 1);
    let y0 = ((p.offset.1 as f64 * sy).round() as usize).min(gh - 1);
    let w = ((p.inner.0 as f64 * sx).round() as usize).clamp(1, gw - x0);
    let h = ((p.inner.1 as f64 * sy).round() as usize).clamp(1, gh - y0);
    let rgba = rgba_of(&generated)?;
    let mut data = Vec::with_capacity(w * h * 3);
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            data.extend_from_slice(&rgba[(y * gw + x) * 4..(y * gw + x) * 4 + 3]);
        }
    }
    Ok(Raster { w, h, px: Pixels::U8 { data, ch: 3 } })
}

fn load_reference(path: &str) -> Result<ImageBytes, String> {
    let p = Path::new(path);
    if !p.is_file() {
        return Err(format!("Không tìm thấy ảnh tham chiếu: {path}"));
    }
    let r = source::load(p).map_err(err)?.raster.fitted(REFERENCE_LONG_EDGE).map_err(err)?;
    jpeg_of(&rgba_of(&r)?, r.w, r.h, 90)
}

#[tauri::command]
pub async fn assistant_request(
    request: AssistantRequest,
    recipe: Recipe,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<AssistantResult, String> {
    let instruction = request.instruction.trim().to_string();
    if instruction.is_empty() {
        return Err("Hãy viết điều bạn muốn làm với ảnh.".into());
    }
    if request.reference_paths.len() > MAX_REFERENCES {
        return Err(format!("Tối đa {MAX_REFERENCES} ảnh tham chiếu."));
    }
    let (src, base, proxy, analysis, generation, revision) = {
        let guard = state.doc.lock().map_err(err)?;
        let d = guard.as_ref().ok_or(NO_DOC)?;
        (d.source.clone(), d.base.clone(), d.proxy.clone(), d.analysis.clone(), d.generation, d.revision)
    };
    let settings = state.settings.lock().map_err(err)?.clone();
    let spec = chosen_provider(&settings);
    let provider_key = keys::get(spec.id);
    let claude_bin = crate::claude_cli();
    if claude_bin.is_none() && provider_key.is_none() {
        return Err(format!("{} Hoặc nhập khoá một dịch vụ tạo ảnh trong Cài đặt.", claude_code::NO_CLI));
    }
    // The saved `claude setup-token` token; empty means the CLI uses its own sign-in.
    let claude_token = keys::get("claude").unwrap_or_default();
    let model_for = |id: &str| settings.models.get(id).cloned().unwrap_or_default();
    let recipe = recipe.canonical().0;

    // Decode what the user attached, off the async threads.
    let (refs, mask) = {
        let (paths, mask_b64) = (request.reference_paths.clone(), request.mask_png_base64.clone());
        blocking(move || {
            let refs = paths.iter().map(|p| load_reference(p)).collect::<Result<Vec<_>, _>>()?;
            let mask = match mask_b64.filter(|m| !m.is_empty()) {
                None => None,
                Some(b64) => {
                    let clean = b64.rsplit_once("base64,").map_or(b64.as_str(), |(_, d)| d);
                    // pixelift-allow: base64-pixels-over-ipc inbound mask only
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(clean.trim())
                        .map_err(|e| format!("Vùng chọn không hợp lệ: {e}"))?;
                    Some(source::load_bytes(&bytes).map_err(|e| format!("Vùng chọn không hợp lệ: {e}"))?)
                }
            };
            Ok((refs, mask))
        })
        .await?
    };

    // 1. Claude plans. Without a Claude key the instruction goes straight to the image model.
    let plan = match &claude_bin {
        Some(bin) => {
            let (p, r) = (proxy.clone(), recipe.clone());
            let photo = blocking(move || {
                let rgba = pipeline::render_raster(&p, &r, |_, _| true).ok_or("Đã huỷ.")?;
                jpeg_of(&rgba, p.w, p.h, 86)
            })
            .await?;
            let facts = analyze::stats_for_prompt(&src.info, &analysis);
            let installed: Vec<&str> = local::models(&state)
                .map(|m| m.status().iter().filter(|s| s.installed).map(|s| s.spec.id).collect())
                .unwrap_or_default();
            let ctx = claude::PlanContext { references: refs.len(), has_mask: mask.is_some() };
            let input = claude::PlanInput {
                instruction: &instruction,
                photo: &photo,
                references: &refs,
                facts: &facts,
                current: &recipe,
                has_mask: mask.is_some(),
                image_provider: provider_key.as_ref().map(|_| spec.label),
                local_models: &installed,
                history: &request.history,
            };
            let line = claude_code::build_input(&input);
            let (bin, token, model, instr, seed) =
                (bin.clone(), claude_token.clone(), model_for("claude"), instruction.clone(), recipe.seed);
            let _ = app.emit("assistant-stage", "Claude đang xem ảnh và lập kế hoạch…");
            Some(
                blocking(move || claude_code::plan(&bin, &token, &model, &line, &instr, seed, ctx).map_err(err))
                    .await?,
            )
        }
        None => None,
    };

    let (kind, mut message, prompt) = match &plan {
        Some(p) => (p.kind, p.message.clone(), p.generate_prompt.clone()),
        None => (
            claude::Kind::Generate,
            format!(
                "Chưa có Claude Code nên yêu cầu được gửi thẳng tới {}. Cài Claude Code để có kế hoạch chỉnh sửa đầy đủ.",
                spec.label
            ),
            instruction.clone(),
        ),
    };
    if let Some(p) = &plan
        && !p.dropped.is_empty()
    {
        message += &format!("\n(Đã bỏ qua phần engine chưa hỗ trợ: {}.)", p.dropped.join(", "));
    }
    // A local edit without adjustments keeps the current ones.
    let adjust_plan =
        plan.as_ref().filter(|p| p.kind.adjusts() && (p.kind != claude::Kind::Local || p.has_steps)).map(|p| {
            PlanResult {
                recipe: p.recipe.clone(),
                summary: p.summary.clone(),
                cannot_fix: p.cannot_fix.clone(),
                source: "claude".into(),
            }
        });
    let mut result = AssistantResult {
        kind: kind.as_str(),
        message: String::new(),
        plan: adjust_plan,
        info: None,
        provider: None,
        model: plan.as_ref().map(|p| p.model.clone()).filter(|m| !m.is_empty()),
        changed_area_pct: None,
        needs_models: Vec::new(),
        layer: None,
        blur: None,
        device: None,
        asks: plan
            .as_ref()
            .map(|p| p.ask)
            .filter(|a| *a != claude::Ask::None)
            .map(|a| a.as_str())
            .into_iter()
            .collect(),
    };

    // 2. Local edit, done on this machine: the photo does not leave it.
    if let Some(edit) = plan.as_ref().and_then(|p| p.local.clone()) {
        let m = local::models(&state)?;
        let missing = local::missing_for(&m, edit.action);
        if !missing.is_empty() {
            result.needs_models = missing.iter().map(|s| s.id.to_string()).collect();
            result.asks.push("models");
            message += &format!("\n{}", local::needs_models_message(&missing));
            result.message = message.trim().to_string();
            return Ok(result);
        }
        let paths = request.reference_paths.clone();
        let (bin, token, model, instr) =
            (claude_bin.clone(), claude_token.clone(), model_for("claude"), instruction.clone());
        let (b, painted, app2) = (base.clone(), mask.as_ref().map(Mask::from_raster), app.clone());
        let seed = revision.wrapping_add(1);
        let outcome = blocking(move || {
            let stage = |s: &str| {
                let _ = app2.emit("assistant-stage", s);
            };
            let references = paths.iter().map(|p| local::load_full(p)).collect::<Result<Vec<_>, _>>()?;
            let job = LocalJob { models: &m, base: &b, references: &references, painted: painted.as_ref(), seed };
            let mut o = local::run(&edit, &job, &stage)?;
            let mut said = Vec::new();
            if let (Some(bin), Some((under, cut, placement))) = (bin, o.layer.clone()) {
                let (p, r, n, s) = local::review_insert(
                    &bin, &token, &model, &instr, &under, &cut, placement, o.raster, o.note, seed, 2, &stage,
                );
                o.raster = r;
                o.note = n;
                said = s;
                o.layer = Some((under, cut, p));
            }
            stage("Đang hoàn tất…");
            let layer = match (o.layer.take(), o.blur.take()) {
                (Some((under, cutout, placement)), _) => Some((under, local::LayerKind::Subject { cutout, placement })),
                (None, Some((matte, amount))) => Some((b.clone(), local::LayerKind::Blur { matte, amount, seed })),
                (None, None) => None,
            };
            Ok((local::prepare_base(o.raster)?, o.note, o.device, layer, said))
        })
        .await;
        match outcome {
            Ok((prepared, note, device, layer, said)) => {
                let mut guard = state.doc.lock().map_err(err)?;
                let doc = guard.as_mut().ok_or(NO_DOC)?;
                if doc.generation != generation || doc.revision != revision {
                    return Err("Ảnh đã thay đổi trong lúc chờ nên kết quả không được áp dụng.".into());
                }
                local::commit_base(doc, prepared);
                if let Some((under, kind)) = layer {
                    match &kind {
                        local::LayerKind::Subject { placement, .. } => result.layer = Some(*placement),
                        local::LayerKind::Blur { amount, .. } => result.blur = Some(*amount),
                    }
                    doc.layer = Some(local::Layer { under, kind, revision: doc.revision });
                }
                result.info = Some(doc_info(doc));
                result.device = Some(device.to_string());
                for s in said {
                    message += &format!("\n{s}");
                }
                if !note.is_empty() {
                    message += &format!("\n{note}");
                }
            }
            Err(e) if result.plan.is_some() => {
                result.kind = "adjust";
                message += &format!("\nPhần chỉnh trên máy chưa thực hiện được: {e}");
            }
            Err(e) => return Err(e),
        }
        result.message = message.trim().to_string();
        return Ok(result);
    }

    // 3. Generative edit, when the plan needs invented pixels.
    if kind.generates() {
        let Some(key) = &provider_key else {
            // Not an error: Claude's answer stands, with what can be done instead.
            // The adjustments of a "both" plan still apply.
            result.kind = if result.plan.is_some() { "adjust" } else { "none" };
            result.asks.push("image_key");
            message += &format!("\n{}", no_image_key_message(spec.label));
            result.message = message.trim().to_string();
            return Ok(result);
        };
        let outcome = generate(spec, key, &model_for(spec.id), &prompt, &base, mask, &refs, revision).await;
        match outcome {
            Ok((raster, pct, note)) => {
                let raster = Arc::new(raster);
                let r2 = raster.clone();
                let (new_proxy, new_analysis) = blocking(move || {
                    let proxy = r2.fitted(PREVIEW_LONG_EDGE).map_err(err)?;
                    let analysis = analyse(&r2, &proxy);
                    Ok((proxy, analysis))
                })
                .await?;
                let mut guard = state.doc.lock().map_err(err)?;
                let doc = guard.as_mut().ok_or(NO_DOC)?;
                if doc.generation != generation || doc.revision != revision {
                    return Err("Ảnh đã thay đổi trong lúc chờ nên kết quả không được áp dụng.".into());
                }
                doc.undo.push(doc.base.clone());
                if doc.undo.len() > MAX_UNDO {
                    doc.undo.remove(0);
                }
                doc.base = raster;
                doc.proxy = Arc::new(new_proxy);
                doc.analysis = new_analysis;
                doc.revision += 1;
                doc.ai_edits += 1;
                doc.layer = None;
                result.info = Some(doc_info(doc));
                result.provider = Some(spec.label.to_string());
                result.changed_area_pct = Some(pct);
                message += &format!("\n{note}");
            }
            // The adjustments are still worth having when only the generative half failed.
            Err(e) if result.plan.is_some() => {
                result.kind = "adjust";
                message += &format!("\nPhần sinh ảnh chưa thực hiện được: {e}");
            }
            Err(e) => return Err(e),
        }
    }
    result.message = message.trim().to_string();
    Ok(result)
}

/// Why a generative plan stopped, and what can be done instead without any key.
fn no_image_key_message(provider: &str) -> String {
    format!(
        "{}{provider} trong Cài đặt.",
        concat!(
            "Chưa có khoá dịch vụ tạo ảnh nên phần vẽ nội dung mới chưa thực hiện. Có ảnh mẫu thì ",
            "đính kèm để làm ngay trên máy, không cần khoá; hoặc nhập khoá "
        )
    )
}

#[allow(clippy::too_many_arguments)]
async fn generate(
    spec: &'static ProviderSpec,
    key: &str,
    model: &str,
    prompt: &str,
    base: &Arc<Raster>,
    mask: Option<Raster>,
    refs: &[ImageBytes],
    revision: u32,
) -> Result<(Raster, f32, String), String> {
    let mask = mask.map(Arc::new);
    let (b, m) = (base.clone(), mask.clone());
    let prepared = blocking(move || prepare(&b, m.as_deref(), spec)).await?;
    let input = EditInput {
        prompt,
        base: &prepared.base,
        references: refs,
        mask_white_changes: prepared.mask_white.as_ref(),
        mask_alpha_changes: prepared.mask_alpha.as_ref(),
    };
    let bytes = providers::edit(spec.id, key, model, &input).await.map_err(err)?;
    let (b, placement) = (base.clone(), prepared.placement);
    blocking(move || {
        let generated = recover(&bytes, placement)?;
        let c = composite_generated(&b, &generated, mask.as_deref(), revision + 1).map_err(err)?;
        Ok((c.raster, c.changed_area_pct, c.note))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_and_recovery_round_trip() {
        // A 300×100 photo goes into the 3:2 frame, letterboxed; cutting the frame returns it.
        let (w, h) = (300usize, 100usize);
        let data: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, (i / w) as u8, 90]).collect();
        let base = Raster { w, h, px: Pixels::U8 { data, ch: 3 } };
        let spec = providers::spec("openai").expect("openai");
        let prep = prepare(&base, None, spec).expect("prepare");
        let p = prep.placement.expect("placement");
        assert_eq!(p.canvas, (1536, 1024));
        assert_eq!(p.inner.0, 1536);
        assert!((p.inner.1 as i32 - 512).abs() <= 1);
        assert_eq!((prep.base.width, prep.base.height), (1536, 1024));
        let back = recover(&prep.base.bytes, prep.placement).expect("recover");
        assert_eq!((back.w, back.h), p.inner);
        let aspect = back.w as f32 / back.h as f32;
        assert!((aspect / 3.0 - 1.0).abs() < 0.04, "recovered frame keeps the photo's shape");
    }

    #[test]
    fn mask_conventions() {
        let grey = [0u8, 255, 128, 0];
        let (white, alpha) = mask_images(&grey, 2, 2).expect("masks");
        let w = rgba_of(&source::load_bytes(&white.bytes).expect("w")).expect("rgba");
        assert_eq!(&w[4..8], &[255, 255, 255, 255], "white = may change");
        let a = rgba_of(&source::load_bytes(&alpha.bytes).expect("a")).expect("rgba");
        assert_eq!(a[7], 0, "transparent = may change");
        assert_eq!(a[3], 255, "opaque = keep");
    }

    #[test]
    fn nearest_frame_follows_orientation() {
        let sizes = providers::spec("openai").and_then(|s| s.fixed_sizes).expect("sizes");
        assert_eq!(nearest_frame(4000, 3000, sizes), (1536, 1024));
        assert_eq!(nearest_frame(3000, 4000, sizes), (1024, 1536));
        assert_eq!(nearest_frame(2000, 2100, sizes), (1024, 1024));
    }

    #[test]
    fn a_missing_image_key_says_what_to_do_instead() {
        let m = no_image_key_message("Google Gemini");
        assert!(m.contains("đính kèm") && m.contains("trên máy") && m.contains("Google Gemini"), "{m}");
        assert!(!m.contains("  ") && !m.contains('\n'), "one clean paragraph: {m:?}");
    }
}
