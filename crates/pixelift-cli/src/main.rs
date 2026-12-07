//! Command-line front end for the Pixelift engine.
//!
//! Used for development, batch work and by Claude Code skills. It goes through exactly the
//! same engine entry points as the desktop app.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pixelift_core::analyze::{self, PlanResult};
use pixelift_core::export::{ExportOptions, export};
use pixelift_core::matte::{Mask, Rect};
use pixelift_core::{Recipe, composite, layer, ops, runtime, source};
use pixelift_models::tasks;
use serde_json::json;

const USAGE: &str = "\
pixelift-cli: Pixelift image engine

USAGE:
  pixelift-cli info <image>                      measurements, diagnosis hints (JSON)
  pixelift-cli ops                               operation schema (JSON)
  pixelift-cli auto <image> -o <out>             offline auto-enhance and export
  pixelift-cli apply <image> <recipe.json> -o <out>
  pixelift-cli composite <base> <generated> -o <out> [--mask <mask>]
  pixelift-cli runtime                           capability tier of this machine (JSON)

LOCAL MODELS (installed under %LOCALAPPDATA%\\com.pixelift.app\\models, shared with the app):
  pixelift-cli models                            installed models (JSON)
  pixelift-cli models-get <id|all>               download and verify (matting, inpaint)
  pixelift-cli matte <image> -o <mask.png> [--box x0,y0,x1,y1]
  pixelift-cli cutout <image> -o <out.png>       subject on a transparent background
  pixelift-cli insert <base> <reference> -o <out> [--box x0,y0,x1,y1] [--place k=v,...]
        --box is the subject's box in the reference (fractions); --place sets the placement:
        x, foot_y, height, flip, light_x, shadow, harmonize, ev, warmth
  pixelift-cli remove <image> -o <out> (--mask <mask.png> | --box x0,y0,x1,y1)
  pixelift-cli background <image> <new-background> -o <out> [--amount <harmonize 0-1>]
  pixelift-cli blur-bg <image> -o <out> [--amount 0-1]

OPTIONS (auto, apply, composite):
  -o, --out <file>        output file; the extension picks the format (jpg, png, webp)
  --quality <1-100>       JPEG quality (default 92)
  --long-edge <px>        resize so the long edge has this many pixels
  --recipe-out <file>     (auto) also write the planned recipe
  --no-metadata           do not carry EXIF and the colour profile
";

struct Args {
    positional: Vec<String>,
    out: Option<PathBuf>,
    quality: u8,
    long_edge: Option<u32>,
    recipe_out: Option<PathBuf>,
    mask: Option<PathBuf>,
    keep_metadata: bool,
    bbox: Option<[f32; 4]>,
    place: Option<String>,
    amount: Option<f32>,
}

fn parse(raw: Vec<String>) -> Result<Args, String> {
    let mut a = Args {
        positional: vec![],
        out: None,
        quality: 92,
        long_edge: None,
        recipe_out: None,
        mask: None,
        keep_metadata: true,
        bbox: None,
        place: None,
        amount: None,
    };
    let mut it = raw.into_iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-o" | "--out" => a.out = Some(value("--out")?.into()),
            "--quality" => {
                a.quality = value("--quality")?.parse().map_err(|_| "--quality must be 1-100".to_string())?
            }
            "--long-edge" => {
                a.long_edge =
                    Some(value("--long-edge")?.parse().map_err(|_| "--long-edge must be a number".to_string())?)
            }
            "--recipe-out" => a.recipe_out = Some(value("--recipe-out")?.into()),
            "--mask" => a.mask = Some(value("--mask")?.into()),
            "--no-metadata" => a.keep_metadata = false,
            "--box" => {
                let v: Vec<f32> = value("--box")?.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                a.bbox = Some(v.try_into().map_err(|_| "--box needs x0,y0,x1,y1 (fractions 0-1)".to_string())?);
            }
            "--place" => a.place = Some(value("--place")?),
            "--amount" => {
                a.amount = Some(value("--amount")?.parse().map_err(|_| "--amount must be a number".to_string())?)
            }
            s if s.starts_with('-') && s.len() > 1 => return Err(format!("unknown option {s}")),
            _ => a.positional.push(arg),
        }
    }
    Ok(a)
}

fn options(a: &Args, out: &Path) -> Result<ExportOptions, String> {
    let ext = out.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let format = match ext.as_str() {
        "jpg" | "jpeg" => "jpeg",
        "png" => "png",
        "webp" => "webp",
        other => return Err(format!("cannot tell the format from extension '.{other}' (use jpg, png or webp)")),
    };
    Ok(ExportOptions {
        format: format.into(),
        quality: a.quality,
        long_edge: a.long_edge,
        keep_metadata: a.keep_metadata,
    })
}

fn run() -> Result<(), String> {
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() || raw[0] == "-h" || raw[0] == "--help" {
        print!("{USAGE}");
        return Ok(());
    }
    let cmd = raw.remove(0);
    let a = parse(raw)?;
    let pos = |i: usize, what: &str| {
        a.positional.get(i).map(PathBuf::from).ok_or_else(|| format!("missing <{what}>\n\n{USAGE}"))
    };
    let e = |err: pixelift_core::Error| err.to_string();
    let show = |v: serde_json::Value| println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());

    match cmd.as_str() {
        "ops" => show(json!(ops::schema())),
        "runtime" => show(json!(runtime::probe())),
        "info" => {
            let src = source::load(&pos(0, "image")?).map_err(e)?;
            let proxy = src.raster.fitted(pixelift_core::PREVIEW_LONG_EDGE).map_err(e)?;
            let (planes, _) = proxy.region(0, proxy.h);
            let an = analyze::analyze_source(&src.raster, &planes);
            show(json!({ "file": src.info, "stats": an.stats, "hints": analyze::hints(&src.info, &an) }));
        }
        "auto" | "apply" => {
            let image = pos(0, "image")?;
            let out = a.out.clone().ok_or("missing -o <out>")?;
            let src = source::load(&image).map_err(e)?;
            let plan: PlanResult = if cmd == "auto" {
                let proxy = src.raster.fitted(pixelift_core::PREVIEW_LONG_EDGE).map_err(e)?;
                let (planes, _) = proxy.region(0, proxy.h);
                analyze::auto_plan(&analyze::analyze_source(&src.raster, &planes), 1)
            } else {
                let text = std::fs::read_to_string(pos(1, "recipe.json")?).map_err(|x| x.to_string())?;
                let recipe: Recipe = serde_json::from_str(&text).map_err(|x| format!("recipe: {x}"))?;
                let (recipe, dropped) = recipe.canonical();
                if !dropped.is_empty() {
                    eprintln!("warning: ignored unknown operations or parameters: {}", dropped.join(", "));
                }
                PlanResult { recipe, summary: String::new(), cannot_fix: vec![], source: "file".into() }
            };
            if let Some(p) = &a.recipe_out {
                std::fs::write(p, serde_json::to_string_pretty(&plan.recipe).unwrap_or_default())
                    .map_err(|x| x.to_string())?;
            }
            let report = export(&src, &src.raster, &plan.recipe, &out, &options(&a, &out)?, |_, _| true).map_err(e)?;
            let steps: Vec<_> = analyze::active_ops(&plan.recipe)
                .iter()
                .map(|s| json!({ "op": s.op, "params": s.params, "strength": s.strength, "why": s.why }))
                .collect();
            show(json!({ "export": report, "summary": plan.summary, "cannot_fix": plan.cannot_fix, "steps": steps }));
        }
        "composite" => {
            let out = a.out.clone().ok_or("missing -o <out>")?;
            let src = source::load(&pos(0, "base")?).map_err(e)?;
            let generated = source::load(&pos(1, "generated")?).map_err(e)?;
            let mask = match &a.mask {
                Some(m) => Some(source::load(m).map_err(e)?.raster),
                None => None,
            };
            let c = composite::composite_generated(&src.raster, &generated.raster, mask.as_ref(), 1).map_err(e)?;
            let report =
                export(&src, &c.raster, &Recipe::neutral(1), &out, &options(&a, &out)?, |_, _| true).map_err(e)?;
            show(json!({ "export": report, "changed_area_pct": c.changed_area_pct, "note": c.note }));
        }
        "models" => show(json!(models()?.status())),
        "models-get" => {
            let which = a.positional.first().cloned().ok_or("missing <id|all>")?;
            let m = models()?;
            for spec in pixelift_models::registry::ALL.iter().filter(|s| which == "all" || which == s.id) {
                eprintln!("{}: {} MB", spec.label, spec.bytes / 1_000_000);
                let mut last = 0u64;
                m.download(spec, |done, total| {
                    if done - last > 20_000_000 || done == total {
                        eprintln!("  {} / {} MB", done / 1_000_000, total / 1_000_000);
                        last = done;
                    }
                    true
                })
                .map_err(|x| x.to_string())?;
                eprintln!("  verified");
            }
            show(json!(m.status()));
        }
        "matte" | "cutout" | "insert" | "remove" | "background" | "blur-bg" => {
            let out = a.out.clone().ok_or("missing -o <out>")?;
            let src = source::load(&pos(0, "image")?).map_err(e)?;
            let m = models()?;
            let me = |x: pixelift_models::Error| x.to_string();
            let (w, h) = (src.raster.w, src.raster.h);
            let t0 = std::time::Instant::now();
            let (raster, note, device) = match cmd.as_str() {
                "matte" => {
                    let (mask, d) = match a.bbox {
                        Some(b) => tasks::object_in_box(&m, &src.raster, Rect::from_fractions(b, w, h)),
                        None => tasks::subject_of(&m, &src.raster),
                    }
                    .map_err(me)?;
                    let data = mask
                        .v
                        .iter()
                        .map(|&v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
                        .flat_map(|g| [g, g, g])
                        .collect(); // pixelift-allow: truncating-cast +0.5 rounds
                    let r = pixelift_core::source::Raster {
                        w: mask.w,
                        h: mask.h,
                        px: pixelift_core::source::Pixels::U8 { data, ch: 3 },
                    };
                    (r, String::new(), d)
                }
                "cutout" => {
                    let (r, d) = tasks::transparent_background(&m, &src.raster, 1).map_err(me)?;
                    (r, String::new(), d)
                }
                "insert" => {
                    let reference = source::load(&pos(1, "reference")?).map_err(e)?.raster;
                    let bbox = a.bbox.map(|b| Rect::from_fractions(b, reference.w, reference.h));
                    let (cut, d) = tasks::cut_subject(&m, &reference, bbox).map_err(me)?;
                    let p = placement(a.place.as_deref().unwrap_or(""))?;
                    let placed = layer::place(&src.raster, &cut, &p, 1).map_err(e)?;
                    (placed.raster, placed.note, d)
                }
                "remove" => {
                    let hole = match (&a.mask, a.bbox) {
                        (Some(mp), _) => Mask::from_raster(&source::load(mp).map_err(e)?.raster),
                        (None, Some(b)) => {
                            tasks::removal_mask(&m, &src.raster, Rect::from_fractions(b, w, h)).map_err(me)?.0
                        }
                        (None, None) => return Err("remove needs --mask or --box".into()),
                    };
                    tasks::remove(&m, &src.raster, &hole, 1).map_err(me)?
                }
                "background" => {
                    let bg = source::load(&pos(1, "new-background")?).map_err(e)?.raster;
                    let (r, d) =
                        tasks::replace_background(&m, &src.raster, &bg, a.amount.unwrap_or(0.6), 1).map_err(me)?;
                    (r, String::new(), d)
                }
                _ => {
                    let (r, _, d) = tasks::blur_background(&m, &src.raster, a.amount.unwrap_or(0.6), 1).map_err(me)?;
                    (r, String::new(), d)
                }
            };
            let secs = t0.elapsed().as_secs_f32();
            let report =
                export(&src, &raster, &Recipe::neutral(1), &out, &options(&a, &out)?, |_, _| true).map_err(e)?;
            show(json!({ "export": report, "note": note, "device": device, "seconds": secs }));
        }
        other => return Err(format!("unknown command '{other}'\n\n{USAGE}")),
    }
    Ok(())
}

fn models() -> Result<pixelift_models::Models, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    let gpu = !runtime::probe().gpus.is_empty() && std::env::var_os("PIXELIFT_NO_GPU").is_none();
    Ok(pixelift_models::Models::new(PathBuf::from(base).join("com.pixelift.app").join("models")).with_gpu(gpu))
}

/// `x=0.3,foot_y=0.9,height=0.5,flip=1` over the default placement.
fn placement(spec: &str) -> Result<layer::Placement, String> {
    let mut p = layer::Placement::default();
    for kv in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (k, v) = kv.split_once('=').ok_or_else(|| format!("--place: '{kv}' is not key=value"))?;
        let f: f32 = v.trim().parse().map_err(|_| format!("--place: '{v}' is not a number"))?;
        match k.trim() {
            "x" => p.x = f,
            "foot_y" => p.foot_y = f,
            "height" => p.height = f,
            "flip" => p.flip = f != 0.0,
            "light_x" => p.light_x = f,
            "shadow" => p.shadow = f,
            "harmonize" => p.harmonize = f,
            "ev" => p.ev = f,
            "warmth" => p.warmth = f,
            other => return Err(format!("--place: unknown key '{other}'")),
        }
    }
    Ok(p.canonical())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}
