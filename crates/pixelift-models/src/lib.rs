//! Models that run on this machine, through ONNX Runtime.
//!
//! - [`registry`]: what can be installed, with URL, size, SHA-256 and licence
//! - [`Models`]: the install folder, verified downloads, and one session per model, tried on
//!   DirectML first (any DirectX 12 GPU, including integrated ones) and on the CPU if that fails
//! - [`Models::subject_matte`] and [`Models::fill`]: the two jobs, with each model's own input
//!   and output conventions kept here, next to the model
//!
//! A photo never leaves the machine on this path. Downloads only fetch model files, and only
//! when the person asks for them.

pub mod registry;
pub mod tasks;

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ort::ep;
use ort::session::Session;
use ort::value::Tensor;
use pixelift_core::Raster;
use pixelift_core::matte::{self, Mask, Rect};
use registry::ModelSpec;
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Chưa tải model {0}. Mở Cài đặt › Model trên máy để tải (chỉ cần một lần).")]
    NotInstalled(&'static str),
    #[error("Tải model không thành công: {0}")]
    Download(String),
    #[error("Tệp model tải về bị hỏng (mã kiểm tra không khớp). Hãy tải lại.")]
    Checksum,
    #[error("Đã huỷ tải model.")]
    Cancelled,
    #[error("Không chạy được model {0}: {1}")]
    Runtime(&'static str, String),
    #[error(
        "Máy đang thiếu bộ nhớ: {label} cần khoảng {need:.1} GB trống nhưng chỉ còn {free:.1} GB. Hãy đóng bớt ứng dụng (trình duyệt, IDE) rồi thử lại; ảnh của bạn vẫn nguyên."
    )]
    Memory { label: &'static str, need: f32, free: f32 },
    #[error(
        "Máy hết bộ nhớ giữa chừng khi chạy {0}. Hãy đóng bớt ứng dụng (trình duyệt, IDE) rồi thử lại; ảnh của bạn vẫn nguyên."
    )]
    OutOfMemory(&'static str),
    #[error("{0}")]
    Engine(#[from] pixelift_core::Error),
    #[error("Không ghi được tệp model: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Serialize)]
pub struct ModelStatus {
    #[serde(flatten)]
    pub spec: ModelSpec,
    pub installed: bool,
    /// "DirectML" or "CPU" once the model has run in this session of the app.
    pub device: Option<&'static str>,
}

/// Memory BiRefNet takes while it runs at 1024² on the CPU, on top of what is already loaded:
/// measured 5.3–6.0 GB of private bytes at the peak (2026-12-07, ort 2.0.0-rc.15, CPU,
/// with any graph optimisation level or thread count). The model's input size is fixed.
const MATTE_PEAK_BYTES: u64 = 6_000_000_000;

/// Refuse to start a model run that the machine cannot hold. Running out of commit charge in
/// the middle aborts the whole app (an allocation failure is fatal in Rust), and the user loses
/// their unsaved edit, so a plain message beforehand is far better.
fn memory_check(spec: &'static ModelSpec, need: u64) -> Result<()> {
    match available_commit() {
        Some(free) if free < need + need / 10 => {
            Err(Error::Memory { label: spec.label, need: need as f32 / 1e9, free: free as f32 / 1e9 })
        }
        _ => Ok(()),
    }
}

/// Bytes this process can still commit (RAM plus page file left), or None where unknown.
#[cfg(windows)]
fn available_commit() -> Option<u64> {
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut m = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    // SAFETY: `m` is a correctly sized MEMORYSTATUSEX with dwLength set, as the API requires.
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) };
    // "Page file" here is the commit limit: what an allocation can still get.
    (ok != 0).then_some(m.avail_page_file)
}

#[cfg(not(windows))]
fn available_commit() -> Option<u64> {
    None
}

/// ONNX Runtime reports a failed allocation as a runtime error ("bad allocation" from
/// `std::bad_alloc` on Windows, "Failed to allocate memory" from its own allocators).
fn out_of_memory(e: &Error) -> bool {
    matches!(e, Error::Runtime(_, m)
        if m.contains("bad allocation") || m.contains("bad_alloc") || m.contains("Failed to allocate memory"))
}

/// With `PIXELIFT_MODEL_LOG` set, sessions and timings are written to stderr.
pub(crate) fn trace(msg: &str) {
    if std::env::var_os("PIXELIFT_MODEL_LOG").is_some() {
        eprintln!("[models] {msg}");
    }
}

struct Loaded {
    session: Session,
    device: &'static str,
}

/// The install folder and the loaded sessions. Cheap to create; sessions load on first use.
pub struct Models {
    dir: PathBuf,
    loaded: Mutex<HashMap<&'static str, Loaded>>,
    /// Why the GPU was not used, the last time it was not.
    gpu_note: Mutex<Option<String>>,
    /// Try DirectML at all. Off by default: on integrated graphics the large models run past
    /// the driver's time limit (TDR) and building the GPU session alone takes minutes.
    allow_gpu: bool,
}

/// Models whose GPU run failed on this machine; they go straight to the CPU next time.
const GPU_FAILED_FILE: &str = "gpu-failed.txt";

fn environment() -> Result<&'static ort::environment::Environment> {
    static ENV: OnceLock<std::result::Result<ort::environment::Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| ort::init().with_name("pixelift").build().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| Error::Runtime("ONNX Runtime", e.clone()))
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

impl Models {
    pub fn new(dir: impl Into<PathBuf>) -> Models {
        Models { dir: dir.into(), loaded: Mutex::new(HashMap::new()), gpu_note: Mutex::new(None), allow_gpu: false }
    }

    /// Allow DirectML (use when the machine has a discrete GPU).
    pub fn with_gpu(mut self, allow: bool) -> Models {
        self.allow_gpu = allow;
        self
    }

    fn gpu_failed(&self, spec: &ModelSpec) -> bool {
        fs::read_to_string(self.dir.join(GPU_FAILED_FILE)).is_ok_and(|s| s.lines().any(|l| l.trim() == spec.id))
    }

    fn mark_gpu_failed(&self, spec: &ModelSpec) {
        if self.gpu_failed(spec) {
            return;
        }
        let _ = fs::create_dir_all(&self.dir);
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(self.dir.join(GPU_FAILED_FILE)) {
            let _ = writeln!(f, "{}", spec.id);
        }
    }

    /// Load a model's session now (for example in the background when the app starts), so the
    /// first edit does not wait for it.
    pub fn warm(&self, spec: &'static ModelSpec) -> Result<()> {
        self.with_session(spec, |_| Ok(())).map(|_| ())
    }

    fn note(&self, msg: String) {
        if let Ok(mut n) = self.gpu_note.lock() {
            *n = Some(msg);
        }
    }

    /// Why the GPU was not used, if it was not.
    pub fn gpu_note(&self) -> Option<String> {
        self.gpu_note.lock().ok().and_then(|n| n.clone())
    }

    pub fn path(&self, spec: &ModelSpec) -> PathBuf {
        self.dir.join(spec.file)
    }

    /// Installed means the file is there with the expected size. The hash is checked once,
    /// when the download finishes.
    pub fn installed(&self, spec: &ModelSpec) -> bool {
        fs::metadata(self.path(spec)).map(|m| m.len() == spec.bytes).unwrap_or(false)
    }

    pub fn status(&self) -> Vec<ModelStatus> {
        let loaded = self.loaded.lock().ok();
        registry::ALL
            .iter()
            .map(|s| ModelStatus {
                spec: *s,
                installed: self.installed(s),
                device: loaded.as_ref().and_then(|l| l.get(s.id).map(|x| x.device)),
            })
            .collect()
    }

    /// Download a model to the install folder, verify its SHA-256, then move it into place.
    /// `progress(done, total)` is called as bytes arrive; returning `false` cancels.
    pub fn download(&self, spec: &ModelSpec, mut progress: impl FnMut(u64, u64) -> bool) -> Result<()> {
        if self.installed(spec) {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        let part = self.dir.join(format!("{}.part", spec.file));
        let client = reqwest::blocking::Client::builder()
            .user_agent("Pixelift-model-download")
            .connect_timeout(std::time::Duration::from_secs(20))
            .timeout(None)
            .build()
            .map_err(|e| Error::Download(e.to_string()))?;
        let mut resp = client.get(spec.url).send().map_err(|e| Error::Download(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(Error::Download(format!("máy chủ trả về {}", resp.status())));
        }
        let total = resp.content_length().unwrap_or(spec.bytes);
        let mut out = fs::File::create(&part)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut done = 0u64;
        loop {
            let n = resp.read(&mut buf).map_err(|e| Error::Download(e.to_string()))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            done += n as u64;
            if !progress(done, total) {
                drop(out);
                let _ = fs::remove_file(&part);
                return Err(Error::Cancelled);
            }
        }
        out.flush()?;
        drop(out);
        let got: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != spec.sha256 || done != spec.bytes {
            let _ = fs::remove_file(&part);
            return Err(Error::Checksum);
        }
        fs::rename(&part, self.path(spec))?;
        Ok(())
    }

    /// Verify an installed file's hash (slow: reads the whole file).
    pub fn verify(&self, spec: &ModelSpec) -> Result<bool> {
        Ok(self.installed(spec) && sha256_file(&self.path(spec))? == spec.sha256)
    }

    pub fn remove(&self, spec: &ModelSpec) -> Result<()> {
        if let Ok(mut l) = self.loaded.lock() {
            l.remove(spec.id);
        }
        let p = self.path(spec);
        if p.exists() {
            fs::remove_file(p)?;
        }
        Ok(())
    }

    // ort's builder error carries the builder back (large); it is converted at once.
    #[allow(clippy::result_large_err)]
    fn open(&self, spec: &'static ModelSpec, cpu_only: bool) -> Result<Loaded> {
        let env = environment()?;
        let path = self.path(spec);
        let rt = |e: ort::Error| Error::Runtime(spec.label, e.to_string());
        let rtb = |e: ort::Error<ort::session::builder::SessionBuilder>| Error::Runtime(spec.label, e.to_string());
        if !cpu_only && self.allow_gpu && !self.gpu_failed(spec) {
            let dml = Session::builder(env)
                .map_err(rt)?
                .with_memory_pattern(false)
                .and_then(|b| b.with_parallel_execution(false))
                .and_then(|b| b.with_execution_providers([ep::DirectML::default().build().error_on_failure()]))
                .map_err(rtb)
                .and_then(|mut b| b.commit_from_file(&path).map_err(rt));
            match dml {
                Ok(session) => {
                    trace(&format!("{}: DirectML session ready", spec.id));
                    return Ok(Loaded { session, device: "DirectML" });
                }
                Err(e) => {
                    trace(&format!("{}: DirectML unavailable: {e}", spec.id));
                    self.mark_gpu_failed(spec);
                    self.note(format!("Không dùng được GPU (DirectML) cho {}: {e}", spec.label));
                }
            }
        }
        // ONNX Runtime's default thread count (physical cores) is faster than one thread per
        // logical core on hyper-threaded laptops. Without the CPU arena, memory is returned
        // between operators: the arena grows in large chunks, and on the 16 GB laptop BiRefNet
        // failed now and then to get one ("Failed to allocate memory ... 205520896") although
        // gigabytes were free.
        let session = Session::builder(env)
            .map_err(rt)?
            .with_memory_pattern(false)
            .and_then(|b| b.with_execution_providers([ep::CPU::default().with_arena_allocator(false).build()]))
            .map_err(rtb)?
            .commit_from_file(&path)
            .map_err(rt)?;
        Ok(Loaded { session, device: "CPU" })
    }

    /// Run `f` on the model's session, loading it first. If the GPU session fails while
    /// running (out of video memory, an operator DirectML lacks), retry once on the CPU and
    /// keep using the CPU for this model.
    fn with_session<T>(
        &self,
        spec: &'static ModelSpec,
        f: impl Fn(&mut Session) -> Result<T>,
    ) -> Result<(T, &'static str)> {
        if !self.installed(spec) {
            return Err(Error::NotInstalled(spec.label));
        }
        let mut loaded = self.loaded.lock().map_err(|_| Error::Runtime(spec.label, "khoá phiên bị hỏng".into()))?;
        if !loaded.contains_key(spec.id) {
            let t0 = std::time::Instant::now();
            let l = self.open(spec, false)?;
            trace(&format!("{}: session opened on {} in {:.2}s", spec.id, l.device, t0.elapsed().as_secs_f32()));
            loaded.insert(spec.id, l);
        }
        let first = {
            let l = loaded.get_mut(spec.id).ok_or(Error::Runtime(spec.label, "không có phiên".into()))?;
            let t0 = std::time::Instant::now();
            let r = f(&mut l.session).map(|v| (v, l.device));
            trace(&format!("{}: run on {} took {:.2}s", spec.id, l.device, t0.elapsed().as_secs_f32()));
            r
        };
        match first {
            Ok(v) => Ok(v),
            // Memory ran short in the middle of a run (other apps grew meanwhile): free every
            // loaded session and try once more before telling the user.
            Err(e) if out_of_memory(&e) => {
                trace(&format!("{}: out of memory, retrying with fresh sessions: {e}", spec.id));
                loaded.clear();
                let mut fresh = self.open(spec, false)?;
                let device = fresh.device;
                let out = f(&mut fresh.session)
                    .map_err(|e| if out_of_memory(&e) { Error::OutOfMemory(spec.label) } else { e })?;
                loaded.insert(spec.id, fresh);
                Ok((out, device))
            }
            Err(e) => {
                if loaded.get(spec.id).map(|l| l.device) != Some("DirectML") {
                    return Err(e);
                }
                trace(&format!("{}: DirectML run failed, retrying on CPU: {e}", spec.id));
                self.mark_gpu_failed(spec);
                self.note(format!("GPU (DirectML) chạy {} không thành công, đã chuyển sang CPU: {e}", spec.label));
                let mut cpu = self.open(spec, true)?;
                let out = f(&mut cpu.session)?;
                loaded.insert(spec.id, cpu);
                Ok((out, "CPU"))
            }
        }
    }

    /// The subject's matte inside `rect` of `src`, at that rectangle's full resolution.
    ///
    /// BiRefNet sees the rectangle squeezed to 1024×1024, normalised with ImageNet mean and
    /// standard deviation, and answers with logits. The answer is turned into 0–1, cleared of
    /// stray specks, and refined to the photo's own edges.
    pub fn subject_matte(&self, src: &Raster, rect: Rect) -> Result<(Mask, &'static str)> {
        const SIZE: usize = 1024;
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];
        memory_check(&registry::MATTING, MATTE_PEAK_BYTES)?;
        let hwc = matte::square_input(src, rect, SIZE)?;
        let mut chw = vec![0.0f32; 3 * SIZE * SIZE];
        for (i, px) in hwc.chunks_exact(3).enumerate() {
            for k in 0..3 {
                chw[k * SIZE * SIZE + i] = (px[k] - MEAN[k]) / STD[k];
            }
        }
        let spec = &registry::MATTING;
        let (logits, device) = self.with_session(spec, |s| {
            let input = Tensor::from_array(([1usize, 3, SIZE, SIZE], chw.clone()))
                .map_err(|e| Error::Runtime(spec.label, e.to_string()))?;
            let out = s.run(ort::inputs![input]).map_err(|e| Error::Runtime(spec.label, e.to_string()))?;
            let (_, v) = out[0].try_extract_tensor::<f32>().map_err(|e| Error::Runtime(spec.label, e.to_string()))?;
            if v.len() != SIZE * SIZE {
                return Err(Error::Runtime(spec.label, format!("kết quả có {} giá trị", v.len())));
            }
            Ok(v.to_vec())
        })?;
        let coarse = Mask::new(SIZE, SIZE, logits.iter().map(|&x| 1.0 / (1.0 + (-x).exp())).collect())?;
        let coarse = coarse.largest_region();
        Ok((matte::refine_alpha(src, rect, &coarse)?, device))
    }

    /// Fill the hole (1 = fill) in a 512×512 window with MI-GAN. `rgb` is sRGB-encoded 0–1
    /// HWC; the answer is in the same form.
    ///
    /// The MI-GAN pipeline takes and returns 8-bit RGB, channels first, and its mask means the
    /// opposite of ours: 255 keeps a pixel, 0 fills it.
    pub fn fill(&self, rgb: &[f32], hole: &[f32]) -> Result<(Vec<f32>, &'static str)> {
        const SIZE: usize = 512;
        let spec = &registry::INPAINT;
        if rgb.len() != SIZE * SIZE * 3 || hole.len() != SIZE * SIZE {
            return Err(Error::Runtime(spec.label, "đầu vào phải là 512×512".into()));
        }
        if !hole.iter().any(|&v| v > 0.5) {
            return Ok((rgb.to_vec(), "CPU"));
        }
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8; // pixelift-allow: truncating-cast +0.5 rounds
        let mut chw = vec![0u8; 3 * SIZE * SIZE];
        for (i, px) in rgb.chunks_exact(3).enumerate() {
            for k in 0..3 {
                chw[k * SIZE * SIZE + i] = q(px[k]);
            }
        }
        let mask: Vec<u8> = hole.iter().map(|&v| if v > 0.5 { 0 } else { 255 }).collect();
        let (out, device) = self.with_session(spec, |s| {
            let img = Tensor::from_array(([1usize, 3, SIZE, SIZE], chw.clone()))
                .map_err(|e| Error::Runtime(spec.label, e.to_string()))?;
            let msk = Tensor::from_array(([1usize, 1, SIZE, SIZE], mask.clone()))
                .map_err(|e| Error::Runtime(spec.label, e.to_string()))?;
            let out = s
                .run(ort::inputs!["image" => img, "mask" => msk])
                .map_err(|e| Error::Runtime(spec.label, e.to_string()))?;
            let (_, v) = out[0].try_extract_tensor::<u8>().map_err(|e| Error::Runtime(spec.label, e.to_string()))?;
            if v.len() != 3 * SIZE * SIZE {
                return Err(Error::Runtime(spec.label, format!("kết quả có {} giá trị", v.len())));
            }
            Ok(v.to_vec())
        })?;
        let mut hwc = vec![0.0f32; SIZE * SIZE * 3];
        for i in 0..SIZE * SIZE {
            for k in 0..3 {
                hwc[i * 3 + k] = out[k * SIZE * SIZE + i] as f32 / 255.0;
            }
        }
        Ok((hwc, device))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_the_machine_cannot_hold_is_refused_with_a_message() {
        if cfg!(windows) {
            assert!(available_commit().is_some_and(|b| b > 0));
        }
        assert!(memory_check(&registry::MATTING, 0).is_ok());
        if available_commit().is_some() {
            let e = memory_check(&registry::MATTING, u64::MAX / 4).expect_err("refused");
            assert!(matches!(e, Error::Memory { .. }));
            assert!(e.to_string().contains("đóng bớt ứng dụng"), "{e}");
        }
    }

    #[test]
    fn an_allocation_failure_mid_run_is_recognised() {
        let label = registry::MATTING.label;
        let ort = "Non-zero status code returned while running Mul node. Status Message: bad allocation";
        assert!(out_of_memory(&Error::Runtime(label, ort.into())));
        assert!(out_of_memory(&Error::Runtime(label, "Failed to allocate memory for requested buffer".into())));
        assert!(!out_of_memory(&Error::Runtime(label, "Invalid input name".into())));
        assert!(!out_of_memory(&Error::NotInstalled(label)));
        let m = Error::OutOfMemory(label).to_string();
        assert!(m.contains("hết bộ nhớ") && m.contains(label) && !m.contains("bad allocation"), "{m}");
    }

    #[test]
    fn registry_is_complete_and_unique() {
        for (i, a) in registry::ALL.iter().enumerate() {
            assert!(a.url.starts_with("https://huggingface.co/"), "{}", a.id);
            assert_eq!(a.sha256.len(), 64, "{}", a.id);
            assert!(a.bytes > 1_000_000);
            for b in &registry::ALL[i + 1..] {
                assert!(a.id != b.id && a.file != b.file);
            }
        }
        assert!(registry::spec("matting").is_some() && registry::spec("nope").is_none());
    }

    #[test]
    fn missing_model_is_reported_in_vietnamese() {
        let dir = std::env::temp_dir().join("pixelift-models-test-empty");
        let m = Models::new(&dir);
        assert!(m.status().iter().all(|s| !s.installed));
        let r = m.fill(&vec![0.5; 512 * 512 * 3], &vec![1.0; 512 * 512]);
        assert!(matches!(r, Err(Error::NotInstalled(_))));
        let msg = r.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(msg.contains("Chưa tải model"));
    }
}
