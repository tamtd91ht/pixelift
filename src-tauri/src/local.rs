//! Edits done by models on this machine: remove, insert from a reference photo, background
//! replace, blur and cut-out. The photo never leaves the machine for these.
//!
//! Model files are downloaded on request into the app's local data folder. Sessions are loaded
//! once and kept; matting takes 10 to 40 s to load on a CPU-only laptop, so installed models are
//! warmed in the background when the app starts.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

// pixelift-allow: base64-pixels-over-ipc decodes the small mask PNG the UI sends in; no pixels go out as base64
use base64::Engine;
use pixelift_core::layer::{self, Cutout, Placement};
use pixelift_core::matte::{Mask, Rect};
use pixelift_core::source::{self, Raster};
use pixelift_core::{PREVIEW_LONG_EDGE, export, pipeline};
use pixelift_director::claude::{self, Frac, LocalAction, LocalEdit};
use pixelift_director::{ImageBytes, claude_code};
use pixelift_models::registry::{self, ModelSpec};
use pixelift_models::{ModelStatus, Models, tasks};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::{AppState, DocInfo, MAX_UNDO, NO_DOC, analyse, blocking, doc_info, err};

/// The last local edit, kept so it can be changed without running the models again.
pub struct Layer {
    /// The photo before the edit.
    pub under: Arc<Raster>,
    pub kind: LayerKind,
    /// `Doc::revision` right after the edit; any other change to the photo ends the layer.
    pub revision: u32,
}

pub enum LayerKind {
    /// A subject the assistant placed: it can be moved or restyled.
    Subject { cutout: Arc<Cutout>, placement: Placement },
    /// A blurred background: the blur can be made stronger or weaker.
    Blur { matte: Arc<Mask>, amount: f32, seed: u32 },
}

/// Downloads in progress, by model id, with their cancel flags.
#[derive(Default)]
pub struct Downloads(Mutex<HashMap<String, Arc<AtomicBool>>>);

/// The model store, created on first use.
pub fn models(state: &AppState) -> Result<Arc<Models>, String> {
    if let Some(m) = state.models.get() {
        return Ok(m.clone());
    }
    let dir = state.models_dir.get().ok_or("Chưa xác định được thư mục model.")?.clone();
    let gpu = std::env::var_os("PIXELIFT_NO_GPU").is_none() && state.runtime.get().is_some_and(|r| !r.gpus.is_empty());
    Ok(state.models.get_or_init(|| Arc::new(Models::new(dir).with_gpu(gpu))).clone())
}

/// Load the installed models in the background so the first edit does not wait for them.
pub fn warm_in_background(state: &AppState) {
    let Ok(m) = models(state) else { return };
    std::thread::spawn(move || {
        for spec in registry::ALL.iter() {
            if m.installed(spec) {
                let _ = m.warm(spec);
            }
        }
    });
}

#[derive(Serialize)]
pub struct ModelsInfo {
    models: Vec<ModelStatus>,
    folder: String,
    /// Set when the GPU could not be used and the CPU took over.
    gpu_note: Option<String>,
}

#[tauri::command]
pub fn models_status(state: State<'_, AppState>) -> Result<ModelsInfo, String> {
    let m = models(&state)?;
    Ok(ModelsInfo {
        models: m.status(),
        folder: m.path(&registry::ALL[0]).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        gpu_note: m.gpu_note(),
    })
}

#[derive(Clone, Serialize)]
struct DownloadProgress {
    id: String,
    done: u64,
    total: u64,
}

fn spec_of(id: &str) -> Result<&'static ModelSpec, String> {
    registry::spec(id).ok_or_else(|| format!("Không có model: {id}"))
}

#[tauri::command]
pub async fn model_download(id: String, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let spec = spec_of(&id)?;
    let m = models(&state)?;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut d = state.downloads.0.lock().map_err(err)?;
        if d.contains_key(&id) {
            return Err("Model này đang được tải.".into());
        }
        d.insert(id.clone(), cancel.clone());
    }
    let (id2, app2) = (id.clone(), app.clone());
    let result = blocking(move || {
        let mut last = 0u64;
        m.download(spec, |done, total| {
            // About every 2 MB, so the UI is not flooded.
            if done == total || done >= last + 2_000_000 {
                last = done;
                let _ = app2.emit("model-progress", DownloadProgress { id: id2.clone(), done, total });
            }
            !cancel.load(Ordering::Relaxed)
        })
        .map_err(err)?;
        let _ = m.warm(spec);
        Ok(())
    })
    .await;
    state.downloads.0.lock().map_err(err)?.remove(&id);
    result
}

#[tauri::command]
pub fn model_cancel(id: String, state: State<'_, AppState>) -> Result<(), String> {
    if let Some(flag) = state.downloads.0.lock().map_err(err)?.get(&id) {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
pub fn model_remove(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let spec = spec_of(&id)?;
    models(&state)?.remove(spec).map_err(err)
}

/// The models `action` needs that are not installed, by label.
pub fn missing_for(m: &Models, action: LocalAction) -> Vec<&'static ModelSpec> {
    action.needs().iter().filter_map(|id| registry::spec(id)).filter(|s| !m.installed(s)).collect()
}

fn rect_of(f: Frac, w: usize, h: usize) -> Rect {
    Rect::from_fractions(f, w, h)
}

/// Union of two frame-covering masks (resampled to the first one's size).
fn union(a: Mask, b: &Mask) -> Mask {
    let b = if (b.w, b.h) == (a.w, a.h) { b.clone() } else { b.resized(a.w, a.h) };
    Mask { w: a.w, h: a.h, v: a.v.iter().zip(&b.v).map(|(&x, &y)| x.max(y)).collect() }
}

/// The mask the user painted (PNG at preview size, white = selected) as a frame-covering mask.
pub fn painted_mask(png_base64: &str) -> Result<Mask, String> {
    let clean = png_base64.rsplit_once("base64,").map_or(png_base64, |(_, d)| d);
    // pixelift-allow: base64-pixels-over-ipc inbound mask only
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(clean.trim())
        .map_err(|e| format!("Vùng chọn không hợp lệ: {e}"))?;
    let r = source::load_bytes(&bytes).map_err(|e| format!("Vùng chọn không hợp lệ: {e}"))?;
    Ok(Mask::from_raster(&r))
}

/// What a local edit produced.
pub struct LocalOutcome {
    pub raster: Raster,
    pub note: String,
    pub device: &'static str,
    /// Set for an insert: what is needed to move the subject later.
    pub layer: Option<(Arc<Raster>, Arc<Cutout>, Placement)>,
    /// Set for a background blur: the subject matte and the amount, to change the blur later.
    pub blur: Option<(Arc<Mask>, f32)>,
}

/// Inputs of one local edit beyond the plan itself.
pub struct LocalJob<'a> {
    pub models: &'a Models,
    pub base: &'a Arc<Raster>,
    /// Full-resolution reference photos, in the order the user attached them.
    pub references: &'a [Raster],
    pub painted: Option<&'a Mask>,
    pub seed: u32,
}

/// Run a validated local edit. Blocking: tens of seconds on a CPU.
pub fn run(edit: &LocalEdit, job: &LocalJob, stage: &dyn Fn(&str)) -> Result<LocalOutcome, String> {
    let (base, m) = (job.base.as_ref(), job.models);
    let reference = |i: Option<usize>| -> Result<&Raster, String> {
        i.and_then(|i| job.references.get(i)).ok_or_else(|| "Thiếu ảnh tham chiếu.".to_string())
    };
    match edit.action {
        LocalAction::Remove => {
            stage("Đang tách vật cần xoá…");
            let mut hole: Option<Mask> = job.painted.cloned();
            let mut device = "CPU";
            for &t in &edit.targets {
                let (mk, d) = tasks::removal_mask(m, base, rect_of(t, base.w, base.h)).map_err(err)?;
                device = d;
                hole = Some(match hole {
                    None => mk,
                    Some(h) => union(h, &mk),
                });
            }
            let hole = hole.ok_or("Chưa có vùng nào để xoá.")?;
            if hole.coverage() < 1e-5 {
                return Err("Không tìm thấy vật nào trong vùng đã chỉ.".into());
            }
            stage("Đang dựng lại phần nền phía sau…");
            let (raster, note, d) = tasks::remove(m, base, &hole, job.seed).map_err(err)?;
            Ok(LocalOutcome { raster, note, device: if d == "CPU" { device } else { d }, layer: None, blur: None })
        }
        LocalAction::Insert => {
            let r = reference(edit.reference)?;
            stage("Đang tách chủ thể khỏi ảnh tham chiếu…");
            let bbox = edit.subject_box.map(|b| rect_of(b, r.w, r.h));
            let (cut, device) = tasks::cut_subject(m, r, bbox).map_err(err)?;
            stage("Đang ghép vào ảnh…");
            let placed = layer::place(base, &cut, &edit.placement, job.seed).map_err(err)?;
            Ok(LocalOutcome {
                raster: placed.raster,
                note: placed.note,
                device,
                layer: Some((job.base.clone(), Arc::new(cut), edit.placement)),
                blur: None,
            })
        }
        LocalAction::ReplaceBackground => {
            let r = reference(edit.reference)?;
            stage("Đang tách chủ thể và thay nền…");
            let (raster, device) = tasks::replace_background(m, base, r, 0.6, job.seed).map_err(err)?;
            Ok(LocalOutcome { raster, note: String::new(), device, layer: None, blur: None })
        }
        LocalAction::BlurBackground => {
            stage("Đang tách chủ thể và làm mờ nền…");
            let amount = edit.amount.clamp(0.0, 1.0);
            let (raster, matte, device) = tasks::blur_background(m, base, amount, job.seed).map_err(err)?;
            Ok(LocalOutcome { raster, note: String::new(), device, layer: None, blur: Some((Arc::new(matte), amount)) })
        }
        LocalAction::TransparentBackground => {
            stage("Đang tách chủ thể khỏi nền…");
            let (raster, device) = tasks::transparent_background(m, base, job.seed).map_err(err)?;
            Ok(LocalOutcome {
                raster,
                note: "Nền đã trong suốt; xuất ảnh dạng PNG để giữ phần trong suốt.".into(),
                device,
                layer: None,
                blur: None,
            })
        }
    }
}

fn jpeg_of(r: &Raster, quality: u8) -> Result<ImageBytes, String> {
    let rgba = pipeline::render_raster(r, &pixelift_core::recipe::Recipe::neutral(1), |_, _| true)
        .ok_or_else(|| "Đã huỷ.".to_string())?;
    let bytes = export::encode_jpeg(&rgba, r.w, r.h, quality).map_err(err)?;
    Ok(ImageBytes { mime: "image/jpeg", bytes, width: r.w as u32, height: r.h as u32 })
}

/// The views Claude reviews an insert from: the whole photo and a close-up round the subject.
pub fn review_views(composite: &Raster, subject: Rect) -> Result<(ImageBytes, ImageBytes), String> {
    let whole = composite.fitted(1280).map_err(err)?;
    let around = subject.grown(0.6, 64, composite.w, composite.h);
    let (planes, alpha) = composite.rect(around.x0, around.y0, around.x1, around.y1);
    let close = pixelift_core::matte::planes_raster(planes, alpha).fitted(1024).map_err(err)?;
    Ok((jpeg_of(&whole, 85)?, jpeg_of(&close, 88)?))
}

/// The subject's box for a placement (same arithmetic as `layer::place`, without rendering).
pub fn subject_rect(base: &Raster, cut: &Cutout, p: &Placement) -> Rect {
    let p = p.canonical();
    let h = (p.height * base.h as f32).max(1.0);
    let w = h * cut.rgb.w as f32 / cut.rgb.h.max(1) as f32;
    let cx = p.x * base.w as f32;
    let foot = p.foot_y * base.h as f32;
    let clamp = |v: f32, hi: usize| v.clamp(0.0, hi as f32) as usize;
    Rect {
        x0: clamp(cx - w / 2.0, base.w),
        y0: clamp(foot - h, base.h),
        x1: clamp(cx + w / 2.0, base.w),
        y1: clamp(foot, base.h),
    }
}

/// Let Claude look at a placed subject and move it, up to `rounds` times. Returns the final
/// placement, its rendering and what Claude said.
#[allow(clippy::too_many_arguments)]
pub fn review_insert(
    bin: &Path,
    token: &str,
    model: &str,
    instruction: &str,
    under: &Raster,
    cut: &Cutout,
    mut placement: Placement,
    mut placed: Raster,
    mut note: String,
    seed: u32,
    rounds: usize,
    stage: &dyn Fn(&str),
) -> (Placement, Raster, String, Vec<String>) {
    let mut said = Vec::new();
    for _ in 0..rounds {
        stage("Claude đang kiểm tra chỗ ghép…");
        let rect = subject_rect(under, cut, &placement);
        let Ok((whole, close)) = review_views(&placed, rect) else { break };
        let input = claude::ReviewInput { instruction, composite: &whole, closeup: &close, placement, note: &note };
        let line = claude_code::build_review_input(&input);
        match claude_code::review(bin, token, model, &line, placement) {
            Ok(r) => {
                if !r.message.is_empty() {
                    said.push(r.message.clone());
                }
                if r.accept || r.placement == placement {
                    break;
                }
                stage("Đang dời lại chủ thể theo nhận xét…");
                match layer::place(under, cut, &r.placement, seed) {
                    Ok(p) => {
                        placement = r.placement;
                        placed = p.raster;
                        note = p.note;
                    }
                    Err(_) => break,
                }
            }
            Err(e) => {
                said.push(format!("(Không kiểm tra lại được chỗ ghép: {e})"));
                break;
            }
        }
    }
    (placement, placed, note, said)
}

/// Preview and analysis of a new base, computed before the document is locked.
pub fn prepare_base(raster: Raster) -> Result<Prepared, String> {
    let proxy = raster.fitted(PREVIEW_LONG_EDGE).map_err(err)?;
    let analysis = analyse(&raster, &proxy);
    Ok(Prepared { raster: Arc::new(raster), proxy: Arc::new(proxy), analysis })
}

pub struct Prepared {
    pub raster: Arc<Raster>,
    pub proxy: Arc<Raster>,
    pub analysis: pixelift_core::analyze::Analysis,
}

/// Put a new base into the document: undo entry, preview, analysis, revision.
pub fn commit_base(doc: &mut crate::Doc, p: Prepared) {
    doc.analysis = p.analysis;
    doc.undo.push(doc.base.clone());
    if doc.undo.len() > MAX_UNDO {
        doc.undo.remove(0);
    }
    doc.base = p.raster;
    doc.proxy = p.proxy;
    doc.revision += 1;
    doc.ai_edits += 1;
    doc.layer = None;
}

#[derive(Serialize)]
pub struct LayerResult {
    info: DocInfo,
    placement: Placement,
    note: String,
}

/// Move or restyle the subject the assistant placed last, from its kept cut-out.
#[tauri::command]
pub async fn place_layer(placement: Placement, state: State<'_, AppState>) -> Result<LayerResult, String> {
    let (under, cut, revision, generation) = {
        let guard = state.doc.lock().map_err(err)?;
        let d = guard.as_ref().ok_or(NO_DOC)?;
        let gone = "Không còn chủ thể nào để dời.";
        let l = d.layer.as_ref().filter(|l| l.revision == d.revision).ok_or(gone)?;
        let LayerKind::Subject { cutout, .. } = &l.kind else { return Err(gone.into()) };
        (l.under.clone(), cutout.clone(), d.revision, d.generation)
    };
    let placement = placement.canonical();
    let (raster, note, proxy, analysis) = blocking(move || {
        let p = layer::place(&under, &cut, &placement, revision.wrapping_add(1)).map_err(err)?;
        let proxy = p.raster.fitted(PREVIEW_LONG_EDGE).map_err(err)?;
        let analysis = analyse(&p.raster, &proxy);
        Ok((p.raster, p.note, proxy, analysis))
    })
    .await?;
    let mut guard = state.doc.lock().map_err(err)?;
    let doc = guard.as_mut().ok_or(NO_DOC)?;
    if doc.generation != generation || doc.revision != revision {
        return Err("Ảnh đã thay đổi trong lúc chờ nên kết quả không được áp dụng.".into());
    }
    // The same undo entry still holds the photo before the subject: no new one.
    doc.base = Arc::new(raster);
    doc.proxy = Arc::new(proxy);
    doc.analysis = analysis;
    doc.revision += 1;
    if let Some(l) = doc.layer.as_mut() {
        if let LayerKind::Subject { placement: p, .. } = &mut l.kind {
            *p = placement;
        }
        l.revision = doc.revision;
    }
    Ok(LayerResult { info: doc_info(doc), placement, note })
}

#[derive(Serialize)]
pub struct BlurResult {
    info: DocInfo,
    amount: f32,
}

/// Make the last background blur stronger or weaker, from the kept matte: no model runs, the
/// photo before the blur is blurred again, so changing it many times loses nothing.
#[tauri::command]
pub async fn set_background_blur(amount: f32, state: State<'_, AppState>) -> Result<BlurResult, String> {
    if !amount.is_finite() {
        return Err("Độ mờ không hợp lệ.".into());
    }
    let amount = amount.clamp(0.0, 1.0);
    let (under, matte, seed, revision, generation) = {
        let guard = state.doc.lock().map_err(err)?;
        let d = guard.as_ref().ok_or(NO_DOC)?;
        let gone = "Không còn lớp nền mờ nào để chỉnh.";
        let l = d.layer.as_ref().filter(|l| l.revision == d.revision).ok_or(gone)?;
        let LayerKind::Blur { matte, seed, .. } = &l.kind else { return Err(gone.into()) };
        (l.under.clone(), matte.clone(), *seed, d.revision, d.generation)
    };
    let prepared = blocking(move || {
        let raster = layer::blur_background(&under, &matte, amount, seed).map_err(err)?;
        prepare_base(raster)
    })
    .await?;
    let mut guard = state.doc.lock().map_err(err)?;
    let doc = guard.as_mut().ok_or(NO_DOC)?;
    if doc.generation != generation || doc.revision != revision {
        return Err("Ảnh đã thay đổi trong lúc chờ nên kết quả không được áp dụng.".into());
    }
    // The same undo entry still holds the photo before the blur: no new one.
    doc.base = prepared.raster;
    doc.proxy = prepared.proxy;
    doc.analysis = prepared.analysis;
    doc.revision += 1;
    if let Some(l) = doc.layer.as_mut() {
        if let LayerKind::Blur { amount: a, .. } = &mut l.kind {
            *a = amount;
        }
        l.revision = doc.revision;
    }
    Ok(BlurResult { info: doc_info(doc), amount })
}

#[derive(Serialize)]
pub struct RemoveResult {
    info: DocInfo,
    message: String,
}

/// Remove what the user painted, without asking Claude.
#[tauri::command]
pub async fn remove_painted(
    mask_png_base64: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RemoveResult, String> {
    let m = models(&state)?;
    let missing = missing_for(&m, LocalAction::Remove);
    if !missing.is_empty() {
        return Err(needs_models_message(&missing));
    }
    let (base, revision, generation) = {
        let guard = state.doc.lock().map_err(err)?;
        let d = guard.as_ref().ok_or(NO_DOC)?;
        (d.base.clone(), d.revision, d.generation)
    };
    let (prepared, note) = blocking(move || {
        let hole = painted_mask(&mask_png_base64)?;
        if hole.coverage() < 1e-5 {
            return Err("Hãy tô lên phần cần xoá trước.".to_string());
        }
        let _ = app.emit("assistant-stage", "Đang dựng lại phần nền phía sau…");
        let (raster, note, _) = tasks::remove(&m, &base, &hole, revision.wrapping_add(1)).map_err(err)?;
        Ok((prepare_base(raster)?, note))
    })
    .await?;
    let mut guard = state.doc.lock().map_err(err)?;
    let doc = guard.as_mut().ok_or(NO_DOC)?;
    if doc.generation != generation || doc.revision != revision {
        return Err("Ảnh đã thay đổi trong lúc chờ nên kết quả không được áp dụng.".into());
    }
    commit_base(doc, prepared);
    let message = if note.is_empty() {
        "Đã xoá vùng đã tô.".to_string()
    } else {
        format!("Đã xoá vùng đã tô. {note}")
    };
    Ok(RemoveResult { info: doc_info(doc), message })
}

pub fn needs_models_message(missing: &[&'static ModelSpec]) -> String {
    let names: Vec<String> =
        missing.iter().map(|s| format!("{} ({} MB)", s.label, (s.bytes as f64 / 1e6).round())).collect();
    format!(
        "Việc này chạy ngay trên máy, ảnh không gửi đi đâu, nhưng cần tải model: {}. Mở Cài đặt › Model trên máy để tải.",
        names.join(", ")
    )
}

/// Load a reference photo at full resolution (the assistant also sends Claude a small copy).
pub fn load_full(path: &str) -> Result<Raster, String> {
    let p = Path::new(path);
    if !p.is_file() {
        return Err(format!("Không tìm thấy ảnh tham chiếu: {path}"));
    }
    // Large enough for any subject, small enough for memory: 24 MP.
    source::load(p).map_err(err)?.raster.fitted(6000).map_err(err)
}
