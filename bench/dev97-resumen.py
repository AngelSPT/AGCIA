#!/usr/bin/env python3
"""Story 97: resume los JSON de bench/results (o la carpeta dada) por NFR y variante (base = v1.5, new = v1.6).
Uso: python3 -I bench/dev97-resumen.py [carpeta]   (por defecto bench/results/v1-6)
"""
import glob, json, os, re, statistics as st, sys

d = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), 'results', 'v1-6')


def load(p):
    return json.load(open(p, encoding='utf-8-sig'))


def med(x):
    return st.median(x) if x else float('nan')


def mean(x):
    return sum(x) / len(x) if x else float('nan')


def by_variant(pattern, rx):
    out = {}
    for p in sorted(glob.glob(os.path.join(d, pattern))):
        m = re.search(rx, os.path.basename(p))
        if m:
            out.setdefault(m.group(1), []).append((m.group(2), load(p)))
    return out


def show(title, rows, fmt):
    print(f'\n## {title}')
    for v, items in rows.items():
        vals = [fmt(j) for _, j in items]
        print(f'{v}: ' + ' / '.join(f'{x:.1f}' if isinstance(x, float) else str(x) for x in vals) + f'  -> media {mean([x for x in vals if x == x]):.2f}, mediana {med([x for x in vals if x == x]):.2f}')


show('NFR-7 restauracion p50 (ms) por ronda', by_variant('agm-none-restore-d97-*-r*.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['p50'])
show('NFR-7 recuperacion tras kill-server (ms)', by_variant('agm-none-restore-d97-*-r*.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j.get('recovery_ms', float('nan')))
show('NFR-1 ventana visible p50 (ms)', by_variant('agm-none-startup-d97-*-r*-mvp10.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['p50'])
show('NFR-1 ready p50 (ms)', by_variant('agm-none-startup-d97-*-r*-mvp10.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j.get('warm_ready_p50', float('nan')))
show('NFR-1 primer fotograma desde CreateProcess p50 (ms)', by_variant('agm-none-startup-d97-*-r*-mvp10.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j.get('int_first_frame_from_cp_ms_p50', float('nan')))
show('NFR-4 RAM privada p50 (MB), 10 paneles', by_variant('agm-none-ram-10-d97-*-r*-mvp10.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['private_ws_mb_p50'])
show('NFR-6 CPU media % de un nucleo (6 paneles, 5 min)', by_variant('agm-none-idle-d97-*-r*-claude6-run1.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['mean_pct_core'])
show('NFR-6 CPU p95 %', by_variant('agm-none-idle-d97-*-r*-claude6-run1.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['p95'])
show('NFR-5 cat tmux fps p50', by_variant('agm-none-throughput-cat-tmux-d97-*-r*.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['fps_p50'])
show('NFR-5 cat tmux p99 frame p50 (ms)', by_variant('agm-none-throughput-cat-tmux-d97-*-r*.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['p99_frame_ms_p50'])
show('NFR-5 cat tmux MB/s p50', by_variant('agm-none-throughput-cat-tmux-d97-*-r*.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['mb_per_s_p50'])
show('NFR-5 seq tmux fps p50', by_variant('agm-none-throughput-seq-tmux-d97-*-r*.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['fps_p50'])
show('NFR-5 seq tmux p99 frame p50 (ms)', by_variant('agm-none-throughput-seq-tmux-d97-*-r*.json', r'd97-([a-z0-9]+)-r(\d+)'), lambda j: j['p99_frame_ms_p50'])
for tag in ('d97', 'd97l3'):
    show(f'NFR-2 total p50 (ms) [{tag}]', by_variant(f'agm-none-latency-{tag}-*-r*.json', rf'{tag}-([a-z0-9]+)-r(\d+)'), lambda j: j['total_p50'])
    show(f'NFR-2 app p50 (ms) [{tag}]', by_variant(f'agm-none-latency-{tag}-*-r*.json', rf'{tag}-([a-z0-9]+)-r(\d+)'), lambda j: j['app_p50'])
show('NFR-7 con START_POOL (4 vs 10), p50 (ms)', by_variant('agm-none-restore-d97-pool*-r*.json', r'd97-(pool\d+)-r(\d+)'), lambda j: j['p50'])


def pooled(title, pattern):
    xs = []
    for p in sorted(glob.glob(os.path.join(d, pattern))):
        xs += load(p)['samples']
    if xs:
        s = sorted(xs)
        print(f'{title}: n={len(xs)} mediana {st.median(xs):.0f}, media {mean(xs):.0f}, p25 {s[len(s)//4]:.0f}, p75 {s[3*len(s)//4]:.0f}, min {s[0]:.0f}')


print('\n## NFR-7 muestras agrupadas (ms; cada reapertura es una muestra)')
pooled('v1.5 (base)', 'agm-none-restore-d97-base-r*.json')
pooled('v1.6 pool 4 (new, ronda nfr)', 'agm-none-restore-d97-new-r*.json')
pooled('v1.6 pool 4 (serie pool)', 'agm-none-restore-d97-pool4-r*.json')
pooled('v1.6 pool 10 (serie pool)', 'agm-none-restore-d97-pool10-r*.json')
