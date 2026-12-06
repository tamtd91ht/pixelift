//! Command-line front end for the Pixelift engine.
//!
//! Used for development, batch work and by Claude Code skills. It goes through exactly the
//! same engine entry points as the desktop app.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pixelift_core::analyze::{self, PlanResult};
use pixelift_core::export::{ExportOptions, export};
use pixelift_core::{Recipe, composite, ops, runtime, source};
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
        other => return Err(format!("unknown command '{other}'\n\n{USAGE}")),
    }
    Ok(())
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
