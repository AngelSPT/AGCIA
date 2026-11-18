#!/usr/bin/env python3
"""Genera la tabla de cifras de NOTAS.md a partir de spike/bench/results/gpui-*.json (python3 -I gen_tabla.py)."""
import json, glob, os
R = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "bench", "results")
def L(f):
    try: return json.load(open(f, encoding="utf-8-sig"))
    except Exception: return None
def r(x, n=1): return f"{x:.{n}f}"
out = []
out.append("| Escenario | Ruta | n | p50 | p95 | detalle |\n|---|---|---|---|---|---|")
for sc in ["startup", "startup-claude", "startup-1term", "tree", "latency-bash-notmux", "latency-bash-tmux", "latency-claude",
           "throughput-cat-notmux", "throughput-seq-notmux", "throughput-cat-tmux", "throughput-seq-tmux"]:
    for ro in "ab":
        d = L(f"{R}/gpui-{ro}-{sc}.json")
        if not d: continue
        det = ""
        if sc.startswith("latency"):
            det = f"PTY→rejilla p50/p95 {r(d['pty_p50'])}/{r(d['pty_p95'])}; render p50/p95 {r(d['render_p50'])}/{r(d['render_p95'])}"
        elif sc.startswith("startup"):
            def med(k):
                v = sorted(d.get(k, []));
                return r(v[len(v)//2], 0) if v else "-"
            det = f"1er byte PTY {med('first_byte_ms')} ms, 1er frame {med('first_paint_ms')} ms (desde main)"
        elif sc.startswith("throughput"):
            det = f"{r(d['mb_per_s_p50'],0)} MB/s, frames p50 {r(d['frames_p50'],0)}, p99 frame p50 {r(d['p99_frame_ms_p50'])} ms"
        unit = d["unit"]
        out.append(f"| {sc} | {ro} | {len(d['samples'])} | {r(d['p50'],1 if unit=='ms' and d['p50']<100 else 0)} {unit} | {r(d['p95'],1 if d['p95']<100 else 0)} {unit} | {det} |")
print("\n".join(out))
