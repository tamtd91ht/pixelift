//! Pixelift desktop shell: thin commands over the engine and the director.
//!
//! The webview is a view. Pixels, files, models and API keys stay on this side.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assistant;
mod console;
mod keys;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use pixelift_core::analyze::{self, Analysis, PlanResult, Stats};
use pixelift_core::export::{ExportOptions, ExportReport};
use pixelift_core::recipe::Recipe;
use pixelift_core::runtime::RuntimeProfile;
use pixelift_core::source::{Raster, Source};
use pixelift_core::{PREVIEW_LONG_EDGE, ops, pipeline};
use pixelift_director::{claude, providers};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};

/// How many generative edits can be undone. Each one holds a full-resolution copy of the photo.
const MAX_UNDO: usize = 3;

/// The open photo.
pub struct Doc {
    pub source: Arc<Source>,
    /// Pixels the recipe renders from: the file as opened, or the result of generative edits.
    pub base: Arc<Raster>,
    /// `base` fitted to the preview size.
    pub proxy: Arc<Raster>,
    /// The file as opened, fitted to the preview size ("before").
    pub original_proxy: Arc<Raster>,
    pub analysis: Analysis,
    pub revision: u32,
    pub undo: Vec<Arc<Raster>>,
    /// Changes whenever another file is opened, so a slow task can tell its photo is gone.
    pub generation: u64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub image_provider: String,
    /// How Claude requests authenticate: "key" (API key, the default) or "console" (`ant` sign-in).
    #[serde(default)]
    pub claude_auth: String,
    /// Model overrides keyed by "claude" or a provider id. Missing or empty means the default.
    #[serde(default)]
    pub models: BTreeMap<String, String>,
}

#[derive(Default)]
pub struct AppState {
    pub doc: Mutex<Option<Doc>>,
    pub settings: Mutex<Settings>,
    pub settings_path: OnceLock<PathBuf>,
    pub runtime: OnceLock<RuntimeProfile>,
    pub generation: Mutex<u64>,
}

#[derive(Serialize)]
pub struct DocInfo {
    path: String,
    file_name: String,
    width: usize,
    height: usize,
    megapixels: f32,
    format: String,
    bit_depth: u8,
    icc: Option<String>,
    has_alpha: bool,
    exif: BTreeMap<String, String>,
    preview_width: usize,
    preview_height: usize,
    stats: Stats,
    hints: Vec<String>,
    revision: u32,
}

pub fn doc_info(doc: &Doc) -> DocInfo {
    let i = &doc.source.info;
    DocInfo {
        path: i.path.clone(),
        file_name: i.file_name.clone(),
        width: doc.base.w,
        height: doc.base.h,
        megapixels: (doc.base.w * doc.base.h) as f32 / 1e6,
        format: i.format.clone(),
        bit_depth: i.bit_depth,
        icc: i.icc.clone(),
        has_alpha: i.has_alpha,
        exif: i.exif.clone(),
        preview_width: doc.proxy.w,
        preview_height: doc.proxy.h,
        stats: doc.analysis.stats.clone(),
        hints: analyze::hints(i, &doc.analysis),
        revision: doc.revision,
    }
}

pub fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub const NO_DOC: &str = "Chưa mở ảnh nào.";

/// Run CPU-heavy work off the async runtime's threads.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| format!("Tác vụ bị dừng đột ngột: {e}"))?
}

/// Analyse `base` through its preview-sized proxy.
pub fn analyse(base: &Raster, proxy: &Raster) -> Analysis {
    let (planes, _) = proxy.region(0, proxy.h);
    analyze::analyze_source(base, &planes)
}

/// Preview payload: width and height as u32 little-endian, then RGBA8.
fn preview_bytes(raster: &Raster, recipe: &Recipe) -> Result<Vec<u8>, String> {
    let rgba = pipeline::render_raster(raster, recipe, |_, _| true).ok_or("Đã huỷ dựng ảnh xem trước.")?;
    let mut out = Vec::with_capacity(8 + rgba.len());
    out.extend_from_slice(&(raster.w as u32).to_le_bytes());
    out.extend_from_slice(&(raster.h as u32).to_le_bytes());
    out.extend_from_slice(&rgba);
    Ok(out)
}

#[tauri::command]
fn ops_schema() -> Vec<ops::OpSpec> {
    ops::schema()
}

#[tauri::command]
async fn open_image(path: String, state: State<'_, AppState>) -> Result<DocInfo, String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(format!("Không tìm thấy tệp: {path}"));
    }
    let (source, proxy, analysis) = blocking(move || {
        let source = pixelift_core::source::load(&p).map_err(err)?;
        let proxy = source.raster.fitted(PREVIEW_LONG_EDGE).map_err(err)?;
        let analysis = analyse(&source.raster, &proxy);
        Ok((source, proxy, analysis))
    })
    .await?;
    let generation = {
        let mut g = state.generation.lock().map_err(err)?;
        *g += 1;
        *g
    };
    let base = Arc::new(source.raster.clone());
    let proxy = Arc::new(proxy);
    let doc = Doc {
        source: Arc::new(source),
        base,
        original_proxy: proxy.clone(),
        proxy,
        analysis,
        revision: 0,
        undo: Vec::new(),
        generation,
    };
    let info = doc_info(&doc);
    *state.doc.lock().map_err(err)? = Some(doc);
    Ok(info)
}

#[tauri::command]
async fn preview_original(state: State<'_, AppState>) -> Result<tauri::ipc::Response, String> {
    let proxy = state.doc.lock().map_err(err)?.as_ref().ok_or(NO_DOC)?.original_proxy.clone();
    let bytes = blocking(move || preview_bytes(&proxy, &Recipe::neutral(1))).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
async fn render_preview(recipe: Recipe, state: State<'_, AppState>) -> Result<tauri::ipc::Response, String> {
    let proxy = state.doc.lock().map_err(err)?.as_ref().ok_or(NO_DOC)?.proxy.clone();
    let bytes = blocking(move || preview_bytes(&proxy, &recipe.canonical().0)).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn auto_enhance(state: State<'_, AppState>) -> Result<PlanResult, String> {
    let guard = state.doc.lock().map_err(err)?;
    let doc = guard.as_ref().ok_or(NO_DOC)?;
    Ok(analyze::auto_plan(&doc.analysis, 1))
}

#[tauri::command]
fn ai_undo(state: State<'_, AppState>) -> Result<DocInfo, String> {
    let mut guard = state.doc.lock().map_err(err)?;
    let doc = guard.as_mut().ok_or(NO_DOC)?;
    let previous = doc.undo.pop().ok_or("Không còn chỉnh sửa AI nào để hoàn tác.")?;
    let proxy = previous.fitted(PREVIEW_LONG_EDGE).map_err(err)?;
    doc.analysis = analyse(&previous, &proxy);
    doc.base = previous;
    doc.proxy = Arc::new(proxy);
    doc.revision = doc.revision.saturating_sub(1);
    Ok(doc_info(doc))
}

#[derive(Clone, Serialize)]
struct Progress {
    done: usize,
    total: usize,
}

#[tauri::command]
async fn export_image(
    recipe: Recipe,
    path: String,
    options: ExportOptions,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<ExportReport, String> {
    let (source, base) = {
        let guard = state.doc.lock().map_err(err)?;
        let doc = guard.as_ref().ok_or(NO_DOC)?;
        (doc.source.clone(), doc.base.clone())
    };
    let target = PathBuf::from(&path);
    if target.parent().is_none_or(|d| !d.as_os_str().is_empty() && !d.is_dir()) {
        return Err("Thư mục lưu không tồn tại.".into());
    }
    blocking(move || {
        let recipe = recipe.canonical().0;
        pixelift_core::export::export(&source, &base, &recipe, &target, &options, |done, total| {
            let _ = app.emit("export-progress", Progress { done, total });
            true
        })
        .map_err(err)
    })
    .await
}

#[derive(Serialize)]
struct RuntimeInfo {
    #[serde(flatten)]
    profile: RuntimeProfile,
    claude_key_set: bool,
    version: &'static str,
}

#[tauri::command]
async fn runtime_profile(state: State<'_, AppState>) -> Result<RuntimeInfo, String> {
    let profile = match state.runtime.get() {
        Some(p) => p.clone(),
        None => {
            let p = blocking(|| Ok(pixelift_core::runtime::probe())).await?;
            state.runtime.get_or_init(|| p).clone()
        }
    };
    let ready = claude_ready(&*state.settings.lock().map_err(err)?);
    Ok(RuntimeInfo { profile, claude_key_set: ready, version: env!("CARGO_PKG_VERSION") })
}

#[derive(Serialize)]
struct ClaudeInfo {
    /// Claude can be called: an API key is saved, or Console sign-in is chosen and `ant` exists.
    key_set: bool,
    /// An API key is saved in the credential store.
    api_key_saved: bool,
    /// "key" or "console".
    auth: &'static str,
    model: String,
    default_model: &'static str,
}

#[derive(Serialize)]
struct ProviderInfo {
    id: &'static str,
    label: &'static str,
    key_set: bool,
    model: String,
    default_model: &'static str,
    note: &'static str,
    key_url: &'static str,
}

#[derive(Serialize)]
struct AiSettings {
    claude: ClaudeInfo,
    image_provider: String,
    providers: Vec<ProviderInfo>,
}

const OAUTH_TOKEN_PASTED: &str = concat!(
    "Đây là token đăng nhập (OAuth), không phải khoá API. Claude API nhận khoá dạng sk-ant-api… ",
    "tạo tại console.anthropic.com, hoặc chọn “Đăng nhập Claude Console” trong Cài đặt. ",
    "Token của gói Claude Pro/Max chỉ dùng được trong Claude Code và các ứng dụng của Anthropic."
);

pub fn uses_console(settings: &Settings) -> bool {
    settings.claude_auth == "console"
}

/// Whether Claude can be called, without running anything slow (the sign-in is checked on use).
pub fn claude_ready(settings: &Settings) -> bool {
    if uses_console(settings) { console::find_ant().is_some() } else { keys::is_set("claude") }
}

/// Credentials for one Claude request. Runs `ant` in console mode, so call it off the UI thread.
pub fn claude_auth(settings: &Settings) -> Result<Option<claude::Auth>, String> {
    if uses_console(settings) {
        console::access_token().map(|t| Some(claude::Auth::Bearer(t)))
    } else {
        match keys::get("claude") {
            // Saved by an earlier version, which accepted anything: never send it as a key.
            Some(k) if k.starts_with("sk-ant-oat") => Err(format!("{OAUTH_TOKEN_PASTED} Hãy xoá token đã lưu.")),
            other => Ok(other.map(claude::Auth::ApiKey)),
        }
    }
}

/// The provider to use: the saved choice, else the first one that has a key, else the first.
pub fn chosen_provider(settings: &Settings) -> &'static providers::ProviderSpec {
    let reg = providers::registry();
    providers::spec(&settings.image_provider).or_else(|| reg.iter().find(|p| keys::is_set(p.id))).unwrap_or(&reg[0])
}

#[tauri::command]
fn ai_settings(state: State<'_, AppState>) -> Result<AiSettings, String> {
    let s = state.settings.lock().map_err(err)?.clone();
    let model = |id: &str| s.models.get(id).cloned().unwrap_or_default();
    Ok(AiSettings {
        claude: ClaudeInfo {
            key_set: claude_ready(&s),
            api_key_saved: keys::is_set("claude"),
            auth: if uses_console(&s) { "console" } else { "key" },
            model: model("claude"),
            default_model: claude::DEFAULT_MODEL,
        },
        image_provider: chosen_provider(&s).id.to_string(),
        providers: providers::registry()
            .iter()
            .map(|p| ProviderInfo {
                id: p.id,
                label: p.label,
                key_set: keys::is_set(p.id),
                model: model(p.id),
                default_model: p.default_model,
                note: p.note,
                key_url: p.key_url,
            })
            .collect(),
    })
}

fn known_service(id: &str) -> bool {
    id == "claude" || providers::spec(id).is_some()
}

#[tauri::command]
fn set_provider_key(provider: String, key: String) -> Result<(), String> {
    if !known_service(&provider) {
        return Err(format!("Dịch vụ không được hỗ trợ: {provider}"));
    }
    let key = key.trim();
    if provider == "claude" && key.starts_with("sk-ant-oat") {
        return Err(OAUTH_TOKEN_PASTED.into());
    }
    keys::set(&provider, key)
}

fn save_settings(state: &AppState, s: &Settings) -> Result<(), String> {
    if let Some(path) = state.settings_path.get() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(err)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(s).map_err(err)?).map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
fn set_claude_auth(mode: String, state: State<'_, AppState>) -> Result<(), String> {
    if mode != "key" && mode != "console" {
        return Err(format!("Cách đăng nhập không hợp lệ: {mode}"));
    }
    let mut s = state.settings.lock().map_err(err)?;
    s.claude_auth = mode;
    save_settings(&state, &s)
}

#[tauri::command]
async fn claude_console_status() -> Result<console::ConsoleStatus, String> {
    blocking(|| Ok(console::status())).await
}

#[tauri::command]
fn claude_console_login() -> Result<(), String> {
    console::open_login()
}

#[tauri::command]
fn set_ai_options(
    image_provider: String,
    models: BTreeMap<String, String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if providers::spec(&image_provider).is_none() {
        return Err(format!("Dịch vụ tạo ảnh không được hỗ trợ: {image_provider}"));
    }
    let mut s = state.settings.lock().map_err(err)?;
    s.image_provider = image_provider;
    s.models = models
        .into_iter()
        .map(|(k, v)| (k, v.trim().to_string()))
        .filter(|(k, v)| known_service(k) && !v.is_empty() && v.len() < 100)
        .collect();
    save_settings(&state, &s)
}

fn recipe_path(path: &str) -> Result<&Path, String> {
    let p = Path::new(path);
    match p.extension().and_then(|e| e.to_str()) {
        Some(e) if e.eq_ignore_ascii_case("json") => Ok(p),
        _ => Err("Tệp công thức phải có đuôi .json".into()),
    }
}

#[tauri::command]
fn save_recipe(path: String, recipe: Recipe) -> Result<(), String> {
    let p = recipe_path(&path)?;
    std::fs::write(p, serde_json::to_vec_pretty(&recipe.canonical().0).map_err(err)?).map_err(err)
}

#[tauri::command]
fn load_recipe(path: String) -> Result<Recipe, String> {
    let p = recipe_path(&path)?;
    let meta = std::fs::metadata(p).map_err(err)?;
    if meta.len() > 1_000_000 {
        return Err("Tệp quá lớn để là một công thức Pixelift.".into());
    }
    let recipe: Recipe = serde_json::from_slice(&std::fs::read(p).map_err(err)?)
        .map_err(|e| format!("Không đọc được công thức: {e}"))?;
    Ok(recipe.canonical().0)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .setup(|app| {
            let state = app.state::<AppState>();
            if let Ok(dir) = app.path().app_config_dir() {
                let path = dir.join("settings.json");
                if let Ok(bytes) = std::fs::read(&path)
                    && let Ok(saved) = serde_json::from_slice::<Settings>(&bytes)
                    && let Ok(mut s) = state.settings.lock()
                {
                    *s = saved;
                }
                let _ = state.settings_path.set(path);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ops_schema,
            open_image,
            preview_original,
            render_preview,
            auto_enhance,
            assistant::assistant_request,
            ai_undo,
            export_image,
            runtime_profile,
            ai_settings,
            set_provider_key,
            set_ai_options,
            set_claude_auth,
            claude_console_status,
            claude_console_login,
            save_recipe,
            load_recipe,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Pixelift"); // pixelift-allow: panic-in-engine application entry point, nothing to recover to
}
