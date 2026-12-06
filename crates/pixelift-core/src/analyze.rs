//! Measuring a photo and proposing a conservative enhancement without any network or model.
//!
//! The numbers here are what the app shows as the diagnosis, what Claude receives alongside
//! the picture, and what the offline "auto enhance" plans from.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::color::{Planes, Space, linear_to_oklab, lut_u8};
use crate::ops;
use crate::recipe::{Recipe, Step};
use crate::source::SourceInfo;

/// Measured facts about an image. Lightness values are Oklab L scaled to 0..100.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Stats {
    pub l_mean: f32,
    pub l_p1: f32,
    pub l_p50: f32,
    pub l_p99: f32,
    /// Share of pixels with all channels at white, in percent.
    pub clip_highlights_pct: f32,
    /// Share of pixels with all channels at black, in percent.
    pub clip_shadows_pct: f32,
    /// Mean Oklab chroma x100. Typical photographs: 4..12.
    pub chroma_mean: f32,
    /// Noise floor in flat areas, in 8-bit levels.
    pub noise_sigma: f32,
    /// Colour of near-neutral midtones, Oklab a and b x100. Positive a is magenta, positive b is yellow.
    pub cast_a: f32,
    pub cast_b: f32,
}

/// Stats plus the extra percentiles the planner uses.
#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub stats: Stats,
    pub p_lo: f32,
    pub p5: f32,
    pub p10: f32,
    pub p90: f32,
    pub p95: f32,
    pub p_hi: f32,
    /// Share of pixels that were usable as near-neutral midtones (0..1).
    pub neutral_share: f32,
    pub chroma_p95: f32,
    /// How concentrated the image's colour is around one hue (0 = every hue, 1 = one hue).
    /// A one-hue scene has no trustworthy neutral reference: its "cast" is the subject.
    pub hue_concentration: f32,
}

const BINS: usize = 2048;

/// Analyse linear RGB planes (normally the preview-sized proxy).
pub fn analyze(img: &Planes) -> Analysis {
    debug_assert_eq!(img.space, Space::LinearRgb);
    let n = img.len().max(1);
    let hi = lut_u8()[253];
    let lo = lut_u8()[2];
    let mut hist = vec![0u32; BINS];
    let mut chroma_hist = vec![0u32; 512];
    let (mut l_sum, mut c_sum) = (0.0f64, 0.0f64);
    let (mut clip_hi, mut clip_lo) = (0u32, 0u32);
    let (mut na, mut nb, mut nn) = (0.0f64, 0.0f64, 0u32);
    let (mut ha, mut hb) = (0.0f64, 0.0f64);
    let mut lum = Vec::with_capacity(img.len());
    for i in 0..img.len() {
        let (r, g, b) = (img.c[0][i], img.c[1][i], img.c[2][i]);
        if r.min(g).min(b) >= hi {
            clip_hi += 1;
        }
        if r.max(g).max(b) <= lo {
            clip_lo += 1;
        }
        let (l, a, bb) = linear_to_oklab(r.max(0.0), g.max(0.0), b.max(0.0));
        let c = a.hypot(bb);
        hist[((l.clamp(0.0, 1.0) * (BINS - 1) as f32) as usize).min(BINS - 1)] += 1;
        chroma_hist[((c * 1000.0) as usize).min(511)] += 1;
        l_sum += l as f64;
        c_sum += c as f64;
        ha += a as f64;
        hb += bb as f64;
        if c < 0.045 && l > 0.35 && l < 0.85 {
            na += a as f64;
            nb += bb as f64;
            nn += 1;
        }
        lum.push(l);
    }
    let pct = |h: &[u32], q: f32, scale: f32| {
        let target = (q * n as f32) as u64;
        let mut acc = 0u64;
        for (i, &c) in h.iter().enumerate() {
            acc += c as u64;
            if acc > target {
                return i as f32 / scale;
            }
        }
        (h.len() - 1) as f32 / scale
    };
    let l = |q: f32| pct(&hist, q, (BINS - 1) as f32);
    let neutral_share = nn as f32 / n as f32;
    let (cast_a, cast_b) = if nn > 200 { ((na / nn as f64) as f32, (nb / nn as f64) as f32) } else { (0.0, 0.0) };
    let stats = Stats {
        l_mean: (l_sum / n as f64) as f32 * 100.0,
        l_p1: l(0.01) * 100.0,
        l_p50: l(0.50) * 100.0,
        l_p99: l(0.99) * 100.0,
        clip_highlights_pct: clip_hi as f32 / n as f32 * 100.0,
        clip_shadows_pct: clip_lo as f32 / n as f32 * 100.0,
        chroma_mean: (c_sum / n as f64) as f32 * 100.0,
        noise_sigma: noise_floor(&lum, img.w, img.h) * 255.0,
        cast_a: cast_a * 100.0,
        cast_b: cast_b * 100.0,
    };
    Analysis {
        stats,
        p_lo: l(0.002),
        p5: l(0.05),
        p10: l(0.10),
        p90: l(0.90),
        p95: l(0.95),
        p_hi: l(0.998),
        neutral_share,
        chroma_p95: pct(&chroma_hist, 0.95, 1000.0),
        hue_concentration: if c_sum > 1e-6 { (ha.hypot(hb) / c_sum) as f32 } else { 0.0 },
    }
}

/// Analyse a source: tone and colour from the preview-sized proxy, noise from native-resolution
/// bands. Downscaling averages noise away, so a proxy alone under-reports it by the scale factor.
pub fn analyze_source(raster: &crate::source::Raster, proxy: &Planes) -> Analysis {
    let mut a = analyze(proxy);
    let band = 384.min(raster.h);
    let mut sigmas = Vec::new();
    for k in [1usize, 3, 5] {
        let y0 = (raster.h * k / 6).saturating_sub(band / 2).min(raster.h - band);
        let (p, _) = raster.region(y0, y0 + band);
        let l: Vec<f32> = (0..p.len())
            .map(|i| linear_to_oklab(p.c[0][i].max(0.0), p.c[1][i].max(0.0), p.c[2][i].max(0.0)).0)
            .collect();
        sigmas.push(noise_floor(&l, p.w, p.h));
    }
    sigmas.sort_by(|x, y| x.total_cmp(y));
    a.stats.noise_sigma = sigmas[sigmas.len() / 2] * 255.0;
    a
}

/// Immerkaer's noise estimate per 16x16 block; a low percentile approximates flat areas.
pub fn noise_floor(l: &[f32], w: usize, h: usize) -> f32 {
    if w < 18 || h < 18 {
        return 0.0;
    }
    const B: usize = 16;
    let mut sig = Vec::new();
    let mut by = 1;
    while by + B < h {
        let mut bx = 1;
        while bx + B < w {
            let mut acc = 0.0f32;
            for y in by..by + B {
                for x in bx..bx + B {
                    let i = y * w + x;
                    let v = l[i - w - 1] - 2.0 * l[i - w] + l[i - w + 1] - 2.0 * l[i - 1] + 4.0 * l[i] - 2.0 * l[i + 1]
                        + l[i + w - 1]
                        - 2.0 * l[i + w]
                        + l[i + w + 1];
                    acc += v.abs();
                }
            }
            sig.push(acc / (B * B) as f32 * (std::f32::consts::PI / 2.0).sqrt() / 6.0);
            bx += B;
        }
        by += B;
    }
    if sig.is_empty() {
        return 0.0;
    }
    sig.sort_by(|a, b| a.total_cmp(b));
    sig[sig.len() / 10]
}

/// Plain-language observations for the diagnosis panel. They are hints: a low-key portrait is
/// supposed to be dark, and the wording leaves that judgement to the person (or to Claude).
pub fn hints(info: &SourceInfo, a: &Analysis) -> Vec<String> {
    let s = &a.stats;
    let mut out = Vec::new();
    if s.clip_highlights_pct > 1.0 {
        out.push(format!(
            "{:.1}% điểm ảnh đã cháy trắng: chi tiết ở đó không còn, không nên kéo tối lại (sẽ thành xám).",
            s.clip_highlights_pct
        ));
    }
    if s.clip_shadows_pct > 2.0 {
        out.push(format!("{:.1}% vùng tối đã bệt đen: mở vùng tối sẽ lộ nhiễu.", s.clip_shadows_pct));
    }
    if s.l_p50 < 38.0 {
        out.push("Ảnh tối tổng thể. Thiếu sáng, hay là ý đồ tông trầm?".into());
    } else if s.l_p50 > 80.0 {
        out.push("Ảnh sáng tổng thể. Dư sáng, hay là ý đồ tông sáng?".into());
    }
    if s.l_p99 - s.l_p1 < 55.0 {
        out.push("Dải tông hẹp (ảnh phẳng, mờ đục). Có thể đặt lại điểm đen/trắng và tăng nhẹ tương phản.".into());
    }
    if a.neutral_share > 0.03 && (s.cast_a.abs() > 1.0 || s.cast_b.abs() > 1.4) {
        let mut d = Vec::new();
        if s.cast_b.abs() > 1.4 {
            d.push(if s.cast_b > 0.0 { "vàng/ấm" } else { "xanh/lạnh" });
        }
        if s.cast_a.abs() > 1.0 {
            d.push(if s.cast_a > 0.0 { "hồng" } else { "lục" });
        }
        out.push(format!(
            "Vùng trung tính ngả {}. Có thể do cân bằng trắng sai, hoặc là ánh sáng thật của cảnh (hoàng hôn, đèn vàng).",
            d.join(" + ")
        ));
    }
    if a.chroma_p95 > 0.22 {
        out.push("Màu đã rất đậm ở một số vùng: tăng thêm sẽ cháy màu và trông giả.".into());
    } else if s.chroma_mean < 2.5 {
        out.push("Gần như không có màu: coi như ảnh đen trắng trừ khi bạn muốn khác.".into());
    }
    if s.noise_sigma > 3.0 {
        out.push(format!("Nhiễu rõ (σ≈{:.1}). Nên khử nhiễu trước khi làm nét hay phóng to.", s.noise_sigma));
    } else if s.noise_sigma < 0.25 && info.width * info.height > 500_000 {
        out.push("Bề mặt gần như không có hạt: ảnh có thể đã bị khử nhiễu mạnh. Làm mịn thêm sẽ như sáp.".into());
    }
    if info.width * info.height < 1_000_000 {
        out.push("Ảnh dưới 1 MP: phóng to sẽ phải bịa chi tiết, chỉ nên phóng nhẹ.".into());
    }
    if info.bit_depth == 8 && (info.format == "JPEG" || info.format == "WEBP") {
        out.push("Nguồn 8-bit có nén: chỉnh tông/màu mạnh dễ gây sọc màu. Nên chỉnh vừa phải.".into());
    }
    if info.icc.is_none() {
        out.push("Không có hồ sơ màu nhúng: coi như sRGB.".into());
    }
    if out.is_empty() {
        out.push("Không thấy vấn đề kỹ thuật rõ rệt. Chỉ nên tinh chỉnh nhẹ.".into());
    }
    out
}

/// A proposed edit with its explanation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanResult {
    pub recipe: Recipe,
    pub summary: String,
    pub cannot_fix: Vec<String>,
    /// "auto" (offline heuristics) or "claude".
    pub source: String,
}

fn set(recipe: &mut Recipe, op: &str, params: &[(&str, f32)], why: String) {
    if let Some(step) = recipe.steps.iter_mut().find(|s| s.op == op) {
        for (k, v) in params {
            step.params.insert((*k).to_string(), (*v * 1000.0).round() / 1000.0);
        }
        step.why = Some(why);
    }
}

/// White-balance settings that cancel a measured neutral cast (Oklab a, b), found by probing
/// the operation's own response so the two can never drift apart.
fn wb_for_cast(cast_a: f32, cast_b: f32) -> (f32, f32) {
    let grey = 0.3f32;
    let probe = |temp: f32, tint: f32| {
        let (r, g, b) = ops::white_balance_gains(temp, tint);
        let (_, a, bb) = linear_to_oklab(grey * r, grey * g, grey * b);
        (a, bb)
    };
    let (ta, tb) = probe(0.1, 0.0);
    let (na, nb) = probe(0.0, 0.1);
    let det = ta * nb - tb * na;
    if det.abs() < 1e-9 {
        return (0.0, 0.0);
    }
    // Solve temp * T + tint * N = -cast, with T and N per 0.1 of slider.
    let (ca, cb) = (-cast_a, -cast_b);
    (0.1 * (ca * nb - cb * na) / det, 0.1 * (ta * cb - tb * ca) / det)
}

/// Conservative enhancement from measurements alone. Every step states why.
pub fn auto_plan(a: &Analysis, seed: u32) -> PlanResult {
    let s = &a.stats;
    let mut r = Recipe::neutral(seed);
    r.intent = Some("Tự động nâng cấp: sửa những gì đang kìm ảnh lại, giữ ánh sáng và chất ảnh gốc".into());
    let mut done: Vec<&str> = Vec::new();
    let mut cannot = Vec::new();

    // A scene that is mostly dark with real highlights is probably dark on purpose (night,
    // stage, low-key portrait): move tone much less.
    let low_key = s.l_p50 < 35.0 && a.p_hi > 0.85;
    let caution = if low_key { 0.4 } else { 1.0 };

    // Black and white points: use the tonal range the photo is not using, most of the way.
    let black = if a.p_lo > 0.10 { ((a.p_lo.powi(3)).powf(1.0 / 2.2) * 0.7).min(0.2) } else { 0.0 };
    let white = if a.p_hi < 0.90 { ((1.0 - a.p_hi.powi(3).powf(1.0 / 2.2)) * 0.6 * caution).min(0.25) } else { 0.0 };
    if black > 0.004 || white > 0.004 {
        set(
            &mut r,
            "levels",
            &[("black", black), ("white", white)],
            format!(
                "Ảnh chỉ dùng dải tông {:.0}–{:.0}/100: đặt lại điểm đen/trắng để có độ sâu",
                a.p_lo * 100.0,
                a.p_hi * 100.0
            ),
        );
        done.push("đặt lại điểm đen/trắng");
    }

    // Stretching the tonal range multiplies the noise with it, so judge noise as it will look
    // after the stretch, not as it sits in the file.
    let noise = s.noise_sigma / (1.0 - black - white).max(0.4);
    if noise > 1.0 {
        let k = ((noise - 1.0) / 5.0).clamp(0.0, 1.0);
        set(
            &mut r,
            "denoise",
            &[("luma", 0.12 + 0.28 * k), ("chroma", 0.4 + 0.4 * k)],
            format!(
                "Nhiễu đo được σ≈{:.1} (sau khi kéo tông ≈{noise:.1}): khử nhiễu màu, nhiễu sáng nhẹ để giữ chất bề mặt",
                s.noise_sigma
            ),
        );
        done.push("khử nhiễu");
    }

    // A scene dominated by one hue (blue hour, forest, a coloured backdrop) has no neutral
    // reference: what looks like a cast is the picture. Correct less, down to nothing.
    // (A grey scene under coloured light is also one hue, but weakly coloured: that one is a cast.)
    let one_hue =
        crate::color::smoothstep(0.55, 0.8, a.hue_concentration) * crate::color::smoothstep(0.06, 0.12, a.chroma_p95);
    let wb_trust = 1.0 - one_hue;
    if a.neutral_share > 0.04 && wb_trust > 0.05 {
        let (ca, cb) = (s.cast_a / 100.0, s.cast_b / 100.0);
        if ca.abs() > 0.008 || cb.abs() > 0.012 {
            // Correct half of it: the rest may be the real colour of the light.
            let (temp, tint) = wb_for_cast(ca * 0.5 * wb_trust, cb * 0.5 * wb_trust);
            let (temp, tint) = (temp.clamp(-0.25, 0.25), tint.clamp(-0.2, 0.2));
            if temp.abs() > 0.01 || tint.abs() > 0.01 {
                set(
                    &mut r,
                    "white_balance",
                    &[("temp", temp), ("tint", tint)],
                    format!(
                        "Vùng trung tính lệch màu (a={:+.1}, b={:+.1}): sửa một nửa, giữ lại sắc thái ánh sáng của cảnh",
                        s.cast_a, s.cast_b
                    ),
                );
                done.push("cân bằng trắng");
            }
        }
    }

    let median = s.l_p50 / 100.0;
    if median < 0.50 && white < 0.1 {
        let ev = ((0.56 - median) * 2.4).clamp(0.0, 0.9) * 0.7 * caution;
        if ev > 0.05 {
            set(
                &mut r,
                "exposure",
                &[("ev", ev)],
                format!("Độ sáng trung vị {:.0}/100 hơi thấp: nâng {:.2} EV, có giữ vùng sáng", s.l_p50, ev),
            );
            done.push("tăng sáng");
        }
    } else if median > 0.78 && s.clip_highlights_pct < 2.0 {
        let ev = -((median - 0.74) * 2.0).clamp(0.0, 0.5);
        set(
            &mut r,
            "exposure",
            &[("ev", ev)],
            format!("Ảnh hơi dư sáng (trung vị {:.0}/100): hạ {:.2} EV", s.l_p50, -ev),
        );
        done.push("giảm sáng");
    }

    if a.p95 > 0.9 && s.clip_highlights_pct < 8.0 {
        let amt = -(0.2 + ((a.p95 - 0.9) * 3.0).clamp(0.0, 0.2));
        set(
            &mut r,
            "highlights",
            &[("amount", amt)],
            "Vùng sáng sát ngưỡng: kéo nhẹ để giữ chi tiết mây, da, vải trắng".into(),
        );
        done.push("giữ vùng sáng");
    }
    if s.clip_highlights_pct > 1.0 {
        cannot.push(format!(
            "{:.1}% ảnh đã cháy trắng hoàn toàn. Chi tiết ở đó không khôi phục được bằng chỉnh sửa.",
            s.clip_highlights_pct
        ));
    }

    if a.p10 < 0.22 {
        let amt = ((0.26 - a.p10) * 1.6).clamp(0.0, 0.38) * caution;
        if amt > 0.04 {
            set(
                &mut r,
                "shadows",
                &[("amount", amt)],
                "Vùng tối nặng: mở vừa phải để thấy chi tiết, vẫn tối hơn vùng trung tính".into(),
            );
            done.push("mở vùng tối");
        }
    }

    let spread = a.p90 - a.p10;
    if spread < 0.34 {
        let amt = ((0.36 - spread) * 0.9).clamp(0.05, 0.22);
        set(
            &mut r,
            "contrast",
            &[("amount", amt)],
            format!("Tương phản thấp (khoảng tông {:.0}/100): thêm đường cong S nhẹ", spread * 100.0),
        );
        done.push("tăng tương phản");
    }

    if s.chroma_mean >= 2.5 && a.chroma_p95 < 0.2 {
        let amt = if s.chroma_mean < 6.0 {
            0.2
        } else if s.chroma_mean < 10.0 {
            0.12
        } else {
            0.06
        };
        set(
            &mut r,
            "vibrance",
            &[("amount", amt)],
            "Tăng màu ở vùng còn nhạt, giữ nguyên vùng đã đậm và màu da".into(),
        );
        done.push("làm màu trong hơn");
    }

    set(&mut r, "clarity", &[("amount", 0.07)], "Một chút tương phản cục bộ ở vùng trung tính để ảnh có độ sâu".into());
    let sharpen = 0.22 * (1.0 - crate::color::smoothstep(0.8, 3.5, noise));
    if sharpen > 0.05 {
        set(
            &mut r,
            "sharpen",
            &[("amount", sharpen), ("radius", 1.0)],
            "Làm nét nhẹ, có giới hạn để không tạo viền sáng".into(),
        );
    }
    if r.steps.iter().any(|st| st.op == "denoise" && ops::is_active(st)) {
        set(
            &mut r,
            "grain",
            &[("amount", 0.18), ("size", 1.0)],
            "Trả lại hạt mịn sau khi khử nhiễu để bề mặt không bị trơn".into(),
        );
    }
    if noise > 6.0 {
        cannot.push("Nhiễu rất nặng: khử thêm sẽ làm bệt chi tiết, nên chấp nhận còn hạt.".into());
    }

    let summary = if done.is_empty() {
        "Ảnh đã cân bằng tốt: chỉ thêm một chút độ sâu và độ nét.".to_string()
    } else {
        format!("Đã {}. Mọi bước đều ở mức vừa phải, bạn có thể chỉnh lại từng thanh trượt.", done.join(", "))
    };
    PlanResult { recipe: r, summary, cannot_fix: cannot, source: "auto".into() }
}

/// Compact description of the stats for a planner prompt.
pub fn stats_for_prompt(info: &SourceInfo, a: &Analysis) -> BTreeMap<String, serde_json::Value> {
    use serde_json::json;
    let s = &a.stats;
    BTreeMap::from([
        ("size_px".into(), json!([info.width, info.height])),
        ("format".into(), json!(info.format)),
        ("bit_depth".into(), json!(info.bit_depth)),
        ("icc".into(), json!(info.icc)),
        (
            "lightness_percentiles_0_100".into(),
            json!({"p1": s.l_p1, "p10": a.p10 * 100.0, "p50": s.l_p50, "p90": a.p90 * 100.0, "p99": s.l_p99}),
        ),
        ("clipped_highlights_pct".into(), json!(s.clip_highlights_pct)),
        ("clipped_shadows_pct".into(), json!(s.clip_shadows_pct)),
        ("chroma_mean_x100".into(), json!(s.chroma_mean)),
        ("chroma_p95_x100".into(), json!(a.chroma_p95 * 100.0)),
        ("noise_sigma_8bit".into(), json!(s.noise_sigma)),
        ("neutral_cast_oklab_a_b_x100".into(), json!([s.cast_a, s.cast_b])),
        ("exif".into(), json!(info.exif)),
    ])
}

/// Helper for tests and the CLI: is this step set to something?
pub fn active_ops(recipe: &Recipe) -> Vec<&Step> {
    recipe.steps.iter().filter(|s| ops::is_active(s)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: usize, h: usize, rgb: (f32, f32, f32)) -> Planes {
        let mut p = Planes::new(w, h, Space::LinearRgb);
        p.c[0].fill(rgb.0);
        p.c[1].fill(rgb.1);
        p.c[2].fill(rgb.2);
        p
    }

    #[test]
    fn wb_probe_cancels_a_cast() {
        // A bluish grey: the suggested setting must move it back toward neutral.
        let (r, g, b) = (0.27f32, 0.30, 0.36);
        let (_, a0, b0) = linear_to_oklab(r, g, b);
        let (temp, tint) = wb_for_cast(a0, b0);
        let (gr, gg, gb) = ops::white_balance_gains(temp, tint);
        let (_, a1, b1) = linear_to_oklab(r * gr, g * gg, b * gb);
        assert!(a1.hypot(b1) < a0.hypot(b0) * 0.35, "before {a0},{b0} after {a1},{b1}");
        assert!(temp > 0.0, "a blue cast needs a warmer setting");
    }

    #[test]
    fn dark_flat_image_gets_brightened_not_darkened() {
        let img = flat(64, 64, (0.03, 0.03, 0.03));
        let plan = auto_plan(&analyze(&img), 1);
        let get = |op: &str, k: &str| plan.recipe.steps.iter().find(|s| s.op == op).map(|s| s.params[k]).unwrap_or(0.0);
        // Brightening may come from the white point or from exposure, never the opposite.
        assert!(get("exposure", "ev") >= 0.0);
        assert!(get("exposure", "ev") > 0.0 || get("levels", "white") > 0.0);
        let (c, dropped) = plan.recipe.canonical();
        assert!(dropped.is_empty());
        assert_eq!(c.steps.len(), ops::schema().len());
    }

    #[test]
    fn noise_floor_tracks_added_noise() {
        let (w, h) = (128usize, 128usize);
        let clean = vec![0.5f32; w * h];
        let noisy: Vec<f32> =
            (0..w * h).map(|i| 0.5 + ops::dither_noise((i % w) as u32, (i / w) as u32, 9) * 0.08).collect();
        assert!(noise_floor(&clean, w, h) < 1e-6);
        assert!(noise_floor(&noisy, w, h) > 0.005);
    }
}
