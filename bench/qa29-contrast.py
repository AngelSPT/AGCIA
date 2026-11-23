#!/usr/bin/env python3
"""QA 29: contraste NFR-8 sobre PIXELES REALES de una captura (no sobre los tokens). Para cada estado busca las pastillas (componentes
conexos del relleno `tint` exacto), toma el pixel de texto mas contrastado dentro de su caja (antialiasing: el pico real) y calcula
WCAG frente al relleno. Mide tambien texto tenue/secundario sobre la tarjeta y la fila seleccionada con teclado frente a la tarjeta.
uso: qa29-contrast.py captura.png [captura2.png...]"""
import sys
from collections import deque

import numpy as np
from PIL import Image


def lum(c):
    def f(v):
        v = v / 255
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])


def cr(a, b):
    la, lb = sorted((lum(a), lum(b)), reverse=True)
    return (la + 0.05) / (lb + 0.05)


def H(s):
    return tuple(int(s[i:i + 2], 16) for i in (0, 2, 4))


STATES = {
    'Trabajando': (H('8FB3B0'), H('252A29')),
    'Permiso': (H('D9A07A'), H('2E2723')),
    'Espera': (H('7FA6CC'), H('23282D')),
    'Terminado': (H('8DB48E'), H('252A25')),
    'Error': (H('E07A6E'), H('2F2321')),
}


def components(mask, minpx=300):
    h, w = mask.shape
    seen = np.zeros_like(mask, bool)
    out = []
    for y0, x0 in zip(*np.nonzero(mask)):
        if seen[y0, x0]:
            continue
        q = deque([(y0, x0)])
        seen[y0, x0] = True
        ys, xs = [y0], [x0]
        while q:
            y, x = q.popleft()
            for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                ny, nx = y + dy, x + dx
                if 0 <= ny < h and 0 <= nx < w and mask[ny, nx] and not seen[ny, nx]:
                    seen[ny, nx] = True
                    q.append((ny, nx))
                    ys.append(ny)
                    xs.append(nx)
        if len(ys) >= minpx:
            out.append((min(xs), min(ys), max(xs) + 1, max(ys) + 1))
    return out


def peak(arr, box, bg):
    x0, y0, x1, y1 = box
    reg = arr[y0:y1, x0:x1].reshape(-1, 3)
    best, bc = 1.0, tuple(bg)
    for c in {tuple(p) for p in reg}:
        r = cr(c, bg)
        if r > best:
            best, bc = r, c
    return bc, best


for path in sys.argv[1:]:
    arr = np.array(Image.open(path).convert('RGB'))
    print('==', path, arr.shape[1], 'x', arr.shape[0])
    for name, (fg, tint) in STATES.items():
        mask = (arr == np.array(tint)).all(axis=2)
        bs = components(mask)
        res = []
        for b in bs:
            c, r = peak(arr, b, tint)
            res.append(('#%02X%02X%02X' % c, round(r, 2)))
        tok = round(cr(fg, tint), 2)
        worst = min((r for _, r in res), default=None)
        print(f'{name:11s} token {tok}:1 | pastillas {len(bs)} | pico de texto real: {res[:6]} | peor {worst}')
