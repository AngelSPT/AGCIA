#!/usr/bin/env python3
"""Genera los archivos de marca de AGCIA (SVG, PNG e .ico) a partir de una única geometría.

Uso: python3 brand/generar.py        (requiere Pillow; sin otras dependencias)
La geometría está en un lienzo de 100x100 (la misma que el lienzo de diseño).
"""
from pathlib import Path
from PIL import Image, ImageDraw

BEIGE = "#D9A07A"
NEGRO = "#111111"
BLANCO = "#FFFFFF"
OUT = Path(__file__).resolve().parent

# Geometría de la marca «<A>» (viewBox 0 0 100 100)
CORCHETE_IZQ = [(24, 26), (6, 50), (24, 74)]
CORCHETE_DER = [(76, 26), (94, 50), (76, 74)]
LETRA_A = [(35, 76), (50, 24), (65, 76)]
TRAVESANO = [(40, 59), (60, 59)]
NEURONA = (50, 59, 6.5)  # cx, cy, r


def marca(corchetes, letra, neurona, pequena=False):
    """Elementos de la marca. pequena=True: sin neurona y con trazo más grueso (≤32 px)."""
    w = 10 if pequena else 7
    els = [
        ("poly", CORCHETE_IZQ, corchetes, w),
        ("poly", CORCHETE_DER, corchetes, w),
        ("poly", LETRA_A, letra, w),
    ]
    if not pequena:
        els.append(("poly", TRAVESANO, letra, 3.5))
        els.append(("circle", NEURONA, neurona, 0))
    return els


def svg_elems(els, s=1.0, dx=0.0, dy=0.0):
    out = []
    for kind, geo, color, w in els:
        if kind == "poly":
            pts = " ".join(f"{x * s + dx:g},{y * s + dy:g}" for x, y in geo)
            out.append(f'  <polyline points="{pts}" fill="none" stroke="{color}" stroke-width="{w * s:g}" '
                       f'stroke-linecap="round" stroke-linejoin="round"/>')
        else:
            cx, cy, r = geo
            out.append(f'  <circle cx="{cx * s + dx:g}" cy="{cy * s + dy:g}" r="{r * s:g}" fill="{color}"/>')
    return "\n".join(out)


def svg(w, h, body, titulo):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" '
            f'role="img" aria-label="{titulo}">\n  <title>{titulo}</title>\n{body}\n</svg>\n')


def icono_geo(size):
    """Radio de esquina y escala/desplazamiento de la marca dentro del icono de app."""
    pequena = size <= 32
    radio = {16: 4, 32: 7}.get(size, round(size * 0.22))
    lado = size * (14 / 16 if size <= 16 else 27 / 32 if size <= 32 else 0.75)
    return pequena, radio, lado / 100, (size - lado) / 2


def svg_icono(size):
    pequena, radio, s, off = icono_geo(size)
    body = (f'  <rect width="{size}" height="{size}" rx="{radio}" fill="{NEGRO}"/>\n'
            + svg_elems(marca(BLANCO, BEIGE, BLANCO, pequena), s, off, off))
    return svg(size, size, body, "AGCIA")


def png_icono(size, ss=8):
    pequena, radio, s, off = icono_geo(size)
    S = size * ss
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([0, 0, S - 1, S - 1], radius=radio * ss, fill=NEGRO)
    k = s * ss
    o = off * ss
    for kind, geo, color, w in marca(BLANCO, BEIGE, BLANCO, pequena):
        if kind == "poly":
            pts = [(x * k + o, y * k + o) for x, y in geo]
            lw = w * k
            for a, b in zip(pts, pts[1:]):
                d.line([a, b], fill=color, width=round(lw))
            for x, y in pts:  # extremos y uniones redondeadas
                d.ellipse([x - lw / 2, y - lw / 2, x + lw / 2, y + lw / 2], fill=color)
        else:
            cx, cy, r = geo
            cx, cy, r = cx * k + o, cy * k + o, r * k
            d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=color)
    return img.resize((size, size), Image.LANCZOS)


def lockup(fondo_claro):
    trazo = NEGRO if fondo_claro else BLANCO
    texto = NEGRO if fondo_claro else BLANCO
    body = svg_elems(marca(trazo, BEIGE, trazo), 1.2, 0, 0)
    body += (f'\n  <text x="140" y="83" font-family="\'Space Grotesk\', sans-serif" font-weight="700" '
             f'font-size="72" letter-spacing="-1.4" fill="{texto}">AGCIA</text>')
    return svg(400, 120, body, "AGCIA")


def main():
    logo = OUT / "logo"
    icons = OUT / "icons"
    logo.mkdir(exist_ok=True)
    icons.mkdir(exist_ok=True)
    archivos = {
        "agcia-marca-fondo-oscuro.svg": svg(100, 100, svg_elems(marca(BLANCO, BEIGE, BLANCO)), "AGCIA"),
        "agcia-marca-fondo-claro.svg": svg(100, 100, svg_elems(marca(NEGRO, BEIGE, NEGRO)), "AGCIA"),
        "agcia-marca-pequena-fondo-oscuro.svg": svg(100, 100, svg_elems(marca(BLANCO, BEIGE, BLANCO, True)), "AGCIA"),
        "agcia-marca-pequena-fondo-claro.svg": svg(100, 100, svg_elems(marca(NEGRO, BEIGE, NEGRO, True)), "AGCIA"),
        "agcia-logo-fondo-oscuro.svg": lockup(False),
        "agcia-logo-fondo-claro.svg": lockup(True),
        "agcia-icono-app.svg": svg_icono(256),
        "agcia-icono-app-pequeno.svg": svg_icono(32),
    }
    for nombre, contenido in archivos.items():
        (logo / nombre).write_text(contenido, encoding="utf-8")
    tamanos = [16, 24, 32, 48, 64, 128, 256]
    imgs = {t: png_icono(t) for t in tamanos}
    for t, im in imgs.items():
        im.save(icons / f"agcia-{t}.png")
    # .ico multi-tamaño: cada tamaño con su propio dibujo (los pequeños sin neurona)
    imgs[256].save(icons / "agcia.ico", sizes=[(t, t) for t in tamanos],
                   append_images=[imgs[t] for t in tamanos if t != 256])
    print("generados:", len(archivos), "SVG,", len(tamanos), "PNG y agcia.ico")


if __name__ == "__main__":
    main()
