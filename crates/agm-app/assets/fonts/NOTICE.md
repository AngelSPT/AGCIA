# Fuentes embebidas en AGCIA (`include_bytes!`)

**Texto completo de todas las licencias (OFL 1.1, MIT, Apache 2.0, URI de CC BY 4.0) en `THIRD-PARTY-LICENSES.txt`**, embebido en el binario (`agcia --licenses`); el empaquetado/instalador debe copiarlo junto al ejecutable.

Todas las fuentes, bajo **SIL Open Font License 1.1** (texto completo en `OFL-*.txt`). Se redistribuyen sin modificar, dentro del
binario, junto con su licencia en el repositorio. Ninguna de las dos licencias declara «Reserved Font Name» tras la línea
de copyright (comprobado en los `OFL.txt` oficiales), así que no hay nombres reservados que respetar.

| Fichero | Familia (nombre tipográfico) | Origen oficial | Licencia |
|---|---|---|---|
| `SpaceGrotesk-Regular.ttf` (400), `SpaceGrotesk-Medium.ttf` (500), `SpaceGrotesk-Bold.ttf` (700) | Space Grotesk | https://github.com/floriankarsten/space-grotesk, release 2.0.0, `ttf/static/` | OFL 1.1 — `OFL-SpaceGrotesk.txt` (Copyright 2020 The Space Grotesk Project Authors) |
| `JetBrainsMonoNLNerdFontMono-Regular.ttf`, `JetBrainsMonoNLNerdFontMono-Bold.ttf` | JetBrainsMonoNL Nerd Font Mono (variante NL: **sin ligaduras**, S45) | https://github.com/ryanoasis/nerd-fonts, release v3.5.1, `JetBrainsMono.zip` (SHA-256 del zip `fab782a6…d6396e`, igual al `SHA-256.txt` del release) | OFL 1.1 — `OFL-JetBrainsMono-NerdFonts.txt` (Copyright 2020 The JetBrains Mono Project Authors) |

## Aviso de obra derivada (Nerd Fonts)
`JetBrainsMonoNL Nerd Font Mono` es JetBrains Mono 2.304 sin ligaduras (NL) parcheada por el proyecto Nerd Fonts (v3.5.1) con conjuntos de
iconos; la fuente resultante se distribuye bajo OFL 1.1 y cambia el nombre de la familia respecto a la original. Los
conjuntos de iconos que incorpora (según el `README.md` del release) son:

| Conjunto | Licencia |
|---|---|
| Codicons, Font Awesome | CC BY 4.0 |
| Devicons, extraglyphs (Hack), Font Awesome Extension, Octicons, Seti-UI, Powerline Extra Symbols, Powerline Symbols, Power Symbols IEC | MIT |
| MaterialDesign | Apache 2.0 |
| Pomicons | OFL 1.1 (con nombre reservado propio; no se usa su nombre) |
| Weather Icons | OFL 1.1 |
| Font Logos | sin licencia declarada (upstream) |

Atribución CC BY 4.0 (licencia: https://creativecommons.org/licenses/by/4.0/): iconos de Codicons (Microsoft, https://github.com/microsoft/vscode-codicons) y Font Awesome
(Fonticons, Inc., https://fontawesome.com) incluidos en la fuente, sin cambios más allá del parcheado de Nerd Fonts.
Los glifos se usan solo para renderizar texto de terminal; no se extraen ni se redistribuyen por separado.

## Integridad (SHA-256)
```
f799fc4b215c7b7254bf6cee51c0bce122ac684b53b46fd3cb83d408a0ccf385  JetBrainsMonoNLNerdFontMono-Bold.ttf
d9a80146bbf2ff23b187316a3e82ee2a2ceab8220267fe09ac150ca46ab2c3bd  JetBrainsMonoNLNerdFontMono-Regular.ttf
7209bbb75fc0f5c546a5f5773b0db74ffc6abf04c2148c1105cace5765a96bdb  SpaceGrotesk-Bold.ttf
3183b7eb0b4241476360e2cd8e527868616cc16d3ce332c4376505989b772b44  SpaceGrotesk-Medium.ttf
5ede28c4425f3fe4830c8f4754b39e9a87a93d0c3baa5e0a9924532aaa8a98bd  SpaceGrotesk-Regular.ttf
```
