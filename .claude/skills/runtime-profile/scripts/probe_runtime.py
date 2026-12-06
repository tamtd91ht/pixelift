#!/usr/bin/env python3
"""Deep runtime probe: what can THIS machine run, measured rather than assumed.

Usage:
    python probe_runtime.py [--bench] [--json]

Reports CPU, RAM, GPUs, the ONNX Runtime execution providers that are actually loadable,
and the capability tier from .claude/rules/runtime-tiers.md. With --bench it times a small
convolution workload on every loadable provider, because "available" does not mean "faster":
an integrated GPU through DirectML is often slower than the CPU for small models.

This is the dev-time mirror of the engine's own probe (Rust, crates/pixelift-runtime).
The two must agree on tier names and thresholds; change them together.
Standard library only; onnxruntime and numpy are used when installed.
"""
from __future__ import annotations

import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import time

TIERS = [  # (min VRAM MB, name, what it allows)
    (15000, "T3 gpu-high", "local diffusion editing, large restorers"),
    (5500, "T2 gpu-mid", "quantised diffusion, one model in VRAM at a time"),
    (1, "T1 gpu-lite", "small ONNX models on GPU with small tiles; no local diffusion"),
    (0, "T0 cpu", "classical processing and small ONNX models on CPU/iGPU; no local diffusion"),
]


def sh(cmd, timeout=6):
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        return r.stdout.strip() if r.returncode == 0 else ""
    except Exception:
        return ""


def nvidia():
    out = sh(["nvidia-smi", "--query-gpu=name,memory.total,memory.free,driver_version",
              "--format=csv,noheader,nounits"])
    gpus = []
    for line in out.splitlines():
        p = [x.strip() for x in line.split(",")]
        if len(p) >= 4:
            gpus.append({"name": p[0], "vram_mb": int(float(p[1])), "free_mb": int(float(p[2])), "driver": p[3]})
    return gpus


def adapters():
    if platform.system() != "Windows":
        return []
    out = sh(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
              "Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name }"])
    return [x.strip() for x in out.splitlines() if x.strip()]


def ram_gb():
    try:
        if platform.system() == "Windows":
            import ctypes

            class MS(ctypes.Structure):
                _fields_ = [("dwLength", ctypes.c_ulong), ("dwMemoryLoad", ctypes.c_ulong)] + [
                    (n, ctypes.c_ulonglong) for n in ("total", "avail", "tpf", "apf", "tv", "av", "ave")]

            m = MS()
            m.dwLength = ctypes.sizeof(MS)
            ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(m))
            return round(m.total / 2**30, 1), round(m.avail / 2**30, 1)
        pages, size = os.sysconf("SC_PHYS_PAGES"), os.sysconf("SC_PAGE_SIZE")
        return round(pages * size / 2**30, 1), None
    except Exception:
        return None, None


def ort_info(bench):
    try:
        import onnxruntime as ort
    except Exception:
        return {"installed": False}
    info = {"installed": True, "version": ort.__version__, "providers": ort.get_available_providers()}
    if not bench:
        return info
    try:
        import numpy as np
        from onnx import TensorProto, helper, numpy_helper  # optional
    except Exception:
        info["bench"] = "skipped (needs numpy and onnx)"
        return info
    # Three 3x3 convs at 48 channels on a 256x256 tile: roughly the per-tile cost shape of a compact upscaler.
    rng = np.random.default_rng(0)
    nodes, inits, prev, cin = [], [], "x", 3
    for i in range(3):
        w = numpy_helper.from_array((rng.standard_normal((48, cin, 3, 3)) * 0.05).astype("float32"), f"w{i}")
        inits.append(w)
        nodes.append(helper.make_node("Conv", [prev, f"w{i}"], [f"c{i}"], pads=[1, 1, 1, 1]))
        nodes.append(helper.make_node("Relu", [f"c{i}"], [f"r{i}"]))
        prev, cin = f"r{i}", 48
    g = helper.make_graph(nodes, "bench", [helper.make_tensor_value_info("x", TensorProto.FLOAT, [1, 3, 256, 256])],
                          [helper.make_tensor_value_info(prev, TensorProto.FLOAT, [1, 48, 256, 256])], inits)
    model = helper.make_model(g, opset_imports=[helper.make_opsetid("", 17)])
    model.ir_version = 9
    blob = model.SerializeToString()
    x = rng.standard_normal((1, 3, 256, 256)).astype("float32")
    results = {}
    for prov in info["providers"]:
        try:
            s = ort.InferenceSession(blob, providers=[prov])
            if s.get_providers()[0] != prov:
                results[prov] = "fell back to " + s.get_providers()[0]
                continue
            s.run(None, {"x": x})  # warm-up (GPU providers compile here)
            t = time.perf_counter()
            for _ in range(5):
                s.run(None, {"x": x})
            results[prov] = f"{(time.perf_counter() - t) / 5 * 1000:.1f} ms/tile"
        except Exception as e:
            results[prov] = f"failed: {str(e).splitlines()[0][:120]}"
    info["bench_256px_tile"] = results
    return info


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--bench", action="store_true", help="time each loadable ONNX Runtime provider")
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args()

    gpus = nvidia()
    best = max((g["vram_mb"] for g in gpus), default=0)
    tier, allows = next((n, w) for m, n, w in TIERS if best >= m)
    total, avail = ram_gb()
    prof = {
        "tier": tier,
        "allows": allows,
        "nvidia_gpus": gpus,
        "display_adapters": adapters(),
        "cpu": {"name": platform.processor(), "logical_cores": os.cpu_count()},
        "ram_gb": {"total": total, "available": avail},
        "os": f"{platform.system()} {platform.release()} ({platform.version()})",
        "onnxruntime": ort_info(a.bench),
        "tools": {t: bool(shutil.which(t)) for t in ("cargo", "node", "pnpm", "magick", "vips", "exiftool", "ffmpeg")},
        "provider_keys_set": {k: bool(os.environ.get(k)) for k in
                              ("ANTHROPIC_API_KEY", "FAL_KEY", "BFL_API_KEY", "REPLICATE_API_TOKEN", "GEMINI_API_KEY")},
    }
    if a.json:
        print(json.dumps(prof, indent=2))
        return 0
    print(f"tier      : {prof['tier']} - {prof['allows']}")
    print("nvidia    : " + ("; ".join(f"{g['name']} {g['vram_mb']} MB ({g['free_mb']} free), driver {g['driver']}" for g in gpus) or "none"))
    print("adapters  : " + (", ".join(prof["display_adapters"]) or "unknown"))
    print(f"cpu / ram : {prof['cpu']['logical_cores']} logical cores; {total} GB total, {avail} GB available")
    o = prof["onnxruntime"]
    if o["installed"]:
        print(f"onnxruntime {o['version']}: {', '.join(o['providers'])}")
        b = o.get("bench_256px_tile")
        if isinstance(b, dict):
            for k, v in b.items():
                print(f"  bench {k}: {v}")
        elif o.get("bench"):
            print(f"  bench: {o['bench']}")
    else:
        print("onnxruntime: not installed in this Python (the engine links its own)")
    print("tools     : " + " ".join(f"{k}:{'yes' if v else 'no'}" for k, v in prof["tools"].items()))
    print("keys set  : " + " ".join(f"{k}:{'yes' if v else 'no'}" for k, v in prof["provider_keys_set"].items()))
    return 0


if __name__ == "__main__":
    sys.exit(main())
