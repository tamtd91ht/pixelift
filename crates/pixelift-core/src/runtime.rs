//! Runtime capability probe: what can this machine run?
//!
//! Tier names and thresholds are defined here and mirrored by the session hook
//! (`.claude/hooks/session-runtime-probe.mjs`) and the dev probe script. Change them together.

use std::process::Command;

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vram_mb: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct RuntimeProfile {
    /// "T0".."T3"
    pub tier: String,
    pub tier_label: String,
    /// Discrete GPUs with known memory.
    pub gpus: Vec<Gpu>,
    /// Every display adapter Windows reports, including integrated graphics.
    pub adapters: Vec<String>,
    pub cpu: String,
    pub cores: usize,
    pub ram_gb: f32,
}

/// VRAM thresholds in MB for tiers T3, T2, T1.
pub const TIER_THRESHOLDS_MB: [u64; 3] = [15_000, 5_500, 1];

pub fn tier_for(vram_mb: u64) -> (&'static str, &'static str) {
    if vram_mb >= TIER_THRESHOLDS_MB[0] {
        ("T3", "GPU mạnh: chạy được mọi model mã nguồn mở, kể cả sinh ảnh")
    } else if vram_mb >= TIER_THRESHOLDS_MB[1] {
        ("T2", "GPU tầm trung: chạy được model phục chế lớn và sinh ảnh đã lượng tử hoá")
    } else if vram_mb >= TIER_THRESHOLDS_MB[2] {
        ("T1", "GPU nhỏ: model ONNX nhỏ chạy trên GPU; sinh ảnh dùng dịch vụ đám mây")
    } else {
        ("T0", "Chỉ CPU: xử lý ảnh cổ điển chạy tại máy; sinh ảnh dùng dịch vụ đám mây")
    }
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash from a GUI app
    }
    let out = cmd.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn nvidia_gpus() -> Vec<Gpu> {
    let Some(out) = run("nvidia-smi", &["--query-gpu=name,memory.total", "--format=csv,noheader,nounits"]) else {
        return Vec::new();
    };
    out.lines()
        .filter_map(|l| {
            let (name, mem) = l.split_once(',')?;
            Some(Gpu { name: name.trim().to_string(), vram_mb: mem.trim().parse::<f64>().ok()? as u64 })
        })
        .collect()
}

/// Probe the machine. Takes up to a second or two (it asks Windows and the NVIDIA driver);
/// call it off the UI thread and cache the result.
pub fn probe() -> RuntimeProfile {
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let (mut adapters, mut cpu, mut ram_gb) = (Vec::new(), String::new(), 0.0f32);
    let mut other_discrete: Vec<Gpu> = Vec::new();

    if cfg!(windows) {
        let script = "Get-CimInstance Win32_VideoController | ForEach-Object { 'GPU|' + $_.Name + '|' + $_.AdapterRAM }; \
                      'CPU|' + (Get-CimInstance Win32_Processor | Select-Object -First 1).Name; \
                      'RAM|' + (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory";
        if let Some(out) = run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", script]) {
            for line in out.lines() {
                let parts: Vec<&str> = line.trim().split('|').collect();
                match parts.as_slice() {
                    ["GPU", name, mem] => {
                        adapters.push(name.trim().to_string());
                        let lower = name.to_lowercase();
                        // Integrated graphics share system memory and do not count as a GPU tier.
                        let discrete = lower.contains("radeon rx")
                            || lower.contains("arc(")
                            || lower.contains("arc a")
                            || lower.contains("arc b");
                        if discrete {
                            let mb = mem.trim().parse::<u64>().unwrap_or(0) / (1024 * 1024);
                            other_discrete.push(Gpu { name: name.trim().to_string(), vram_mb: mb });
                        }
                    }
                    ["CPU", name] => cpu = name.trim().to_string(),
                    ["RAM", bytes] => ram_gb = bytes.trim().parse::<f64>().unwrap_or(0.0) as f32 / 1_073_741_824.0,
                    _ => {}
                }
            }
        }
    }

    let mut gpus = nvidia_gpus();
    if gpus.is_empty() {
        gpus = other_discrete;
    }
    let best = gpus.iter().map(|g| g.vram_mb).max().unwrap_or(0);
    let (tier, label) = tier_for(best);
    RuntimeProfile {
        tier: tier.into(),
        tier_label: label.into(),
        gpus,
        adapters,
        cpu: if cpu.is_empty() { "không rõ".into() } else { cpu },
        cores,
        ram_gb: (ram_gb * 10.0).round() / 10.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_match_the_documented_thresholds() {
        assert_eq!(tier_for(0).0, "T0");
        assert_eq!(tier_for(3072).0, "T1"); // the 3 GB development card
        assert_eq!(tier_for(8192).0, "T2");
        assert_eq!(tier_for(24_000).0, "T3");
    }
}
