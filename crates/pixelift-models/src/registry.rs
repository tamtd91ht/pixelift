//! The models Pixelift can run on this machine, each with where to get it, its exact size and
//! SHA-256, and its licence. Checked on 2026-12-07 (see `.claude/reference/repo-landscape.md`).
//! Only weights whose licence allows commercial use are listed.

use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ModelSpec {
    /// Stable id, also used in settings and messages.
    pub id: &'static str,
    /// Short Vietnamese name for the UI.
    pub label: &'static str,
    /// What it is used for, in Vietnamese.
    pub purpose: &'static str,
    pub file: &'static str,
    #[serde(skip)]
    pub url: &'static str,
    pub bytes: u64,
    #[serde(skip)]
    pub sha256: &'static str,
    pub licence: &'static str,
    /// Where the weights come from, for the about box.
    pub source: &'static str,
}

/// Subject matting: BiRefNet lite (swin-tiny), 1024×1024 input. MIT, © 2024 ZhengPeng.
pub const MATTING: ModelSpec = ModelSpec {
    id: "matting",
    label: "Tách chủ thể (BiRefNet lite)",
    purpose: "Tách người hoặc vật khỏi nền: ghép người từ ảnh khác, đổi nền, xoá phông, nền trong suốt.",
    file: "birefnet_lite.onnx",
    url: "https://huggingface.co/onnx-community/BiRefNet_lite-ONNX/resolve/main/onnx/model.onnx",
    bytes: 224_005_088,
    sha256: "5600024376f572a557870a5eb0afb1e5961636bef4e1e22132025467d0f03333",
    licence: "MIT (ZhengPeng7/BiRefNet)",
    source: "huggingface.co/onnx-community/BiRefNet_lite-ONNX",
};

/// Inpainting: MI-GAN pipeline v2 (Picsart AI Research, 2023), any input size, 512 inside.
/// Weights MIT, © 2024 Picsart AI Research (PAIR); the notice must be kept. Trained on Places2.
/// Chosen over big-LaMa after measuring on the T0 laptop: LaMa's ONNX export took 100–200 s just
/// to load and 14 s to run; MI-GAN loads in 2 s and runs in 3 s with sharper texture.
pub const INPAINT: ModelSpec = ModelSpec {
    id: "inpaint",
    label: "Xoá vật thể (MI-GAN)",
    purpose: "Xoá người, vật, chữ khỏi ảnh và dựng lại phần nền phía sau.",
    file: "migan_pipeline_v2.onnx",
    url: "https://huggingface.co/andraniksargsyan/migan/resolve/main/migan_pipeline_v2.onnx",
    bytes: 28_079_181,
    sha256: "6f1f3530a1a2324b19752018ce756088b07973cda8d7d890034ace5c8a48c40b",
    licence: "MIT, © 2024 Picsart AI Research (PAIR)",
    source: "huggingface.co/andraniksargsyan/migan (github.com/Picsart-AI-Research/MI-GAN)",
};

pub const ALL: [ModelSpec; 2] = [MATTING, INPAINT];

pub fn spec(id: &str) -> Option<&'static ModelSpec> {
    ALL.iter().find(|m| m.id == id)
}
