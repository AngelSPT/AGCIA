import { invoke, Channel } from "@tauri-apps/api/core";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { Unicode11Addon } from "@xterm/addon-unicode11";

interface Config { terminals: number; cmd: string; no_tmux: boolean; bench: string | null; reps: number; out: string; tree_root: string; type_text: string | null }
const enc = new TextEncoder();
const dec = new TextDecoder("latin1");
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const raf = () => new Promise<number>((r) => requestAnimationFrame(r));
const now = () => performance.now();

// ---------------------------------------------------------------- terminales
class T {
  term: Terminal; fit = new FitAddon(); el: HTMLDivElement; webgl: WebglAddon | null = null;
  tap: ((b: Uint8Array, t1: number) => void) | null = null;
  acc = 0; lastData = now(); bytes = 0; firstData: number | null = null;
  constructor(public id: number, parent: HTMLElement) {
    this.el = document.createElement("div"); this.el.className = "term"; parent.appendChild(this.el);
    this.term = new Terminal({
      fontFamily: "Cascadia Mono, Consolas, monospace", fontSize: 13, scrollback: 5000,
      allowProposedApi: true, cursorBlink: false,
    });
    this.term.loadAddon(this.fit);
    this.term.loadAddon(new Unicode11Addon()); this.term.unicode.activeVersion = "11";
    this.term.open(this.el);
    // Shift+Enter → ESC CR (lo que espera Claude Code para salto de línea)
    this.term.attachCustomKeyEventHandler((e) => {
      if (e.key === "Enter" && e.shiftKey) { if (e.type === "keydown") sendInput(this, "\x1b\r"); return false; } // también keypress/keyup: evita el \r extra
      if (e.type === "keydown" && e.ctrlKey && !e.altKey && (e.key === "v" || e.key === "V")) return false; // deja que el navegador dispare 'paste' → xterm lo envía con DEC 2004
      if (e.type === "keydown" && e.ctrlKey && (e.key === "c" || e.key === "C") && (e.shiftKey || this.term.hasSelection())) { navigator.clipboard.writeText(this.term.getSelection()).catch(() => {}); return false; }
      return true;
    });
    // Backspace: xterm.js emite 0x7f por defecto. Bracketed paste lo gestiona xterm (DEC 2004).
    this.term.onData((d) => sendInput(this, d));
    this.term.onBinary((d) => sendBytes(this, Uint8Array.from(d, (c) => c.charCodeAt(0))));
    this.el.addEventListener("focusin", () => { document.querySelectorAll(".term.focus").forEach((x) => x.classList.remove("focus")); this.el.classList.add("focus"); });
    // WebGL solo cuando el terminal es visible
    new IntersectionObserver((es) => { for (const e of es) e.isIntersecting ? this.enableGl() : this.disableGl(); }).observe(this.el);
  }
  enableGl() {
    if (this.webgl) return;
    try {
      const w = new WebglAddon(); w.onContextLoss(() => { this.disableGl(); });
      this.term.loadAddon(w); this.webgl = w;
    } catch (e) { console.error("webgl", e); }
  }
  disableGl() { try { this.webgl?.dispose(); } catch { /* */ } this.webgl = null; }
  async start() {
    this.fit.fit();
    const ch = new Channel<ArrayBuffer | number[]>();
    ch.onmessage = (m) => this.onBytes(m instanceof ArrayBuffer ? new Uint8Array(m) : new Uint8Array(m));
    await invoke("spawn_term", { id: this.id, cols: this.term.cols, rows: this.term.rows, onData: ch });
    const ro = new ResizeObserver(() => { clearTimeout(this.rt); this.rt = window.setTimeout(() => this.doResize(), 50); });
    ro.observe(this.el);
  }
  rt = 0;
  doResize() { this.fit.fit(); invoke("resize_term", { id: this.id, cols: this.term.cols, rows: this.term.rows }); }
  onBytes(b: Uint8Array) {
    const t1 = now(); this.lastData = t1; this.bytes += b.length;
    if (this.firstData === null) { this.firstData = t1; onFirstData(this); }
    this.tap?.(b, t1);
    this.term.write(b, () => { this.acc += b.length; if (this.acc >= 131072) { invoke("ack_term", { id: this.id, n: this.acc }); this.acc = 0; } });
  }
  async waitQuiet(ms: number, max = 30000) {
    const t0 = now();
    while (now() - t0 < max) { if (now() - this.lastData > ms && this.firstData !== null) return true; await sleep(10); }
    return false;
  }
}
function sendBytes(t: T, b: Uint8Array) { invoke("write_term", b, { headers: { id: String(t.id) } }); }
function sendInput(t: T, s: string) { sendBytes(t, enc.encode(s)); }

// ---------------------------------------------------------------- árbol virtualizado
async function buildTree(cfg: Config) {
  const box = document.getElementById("tree")!; const spacer = document.getElementById("spacer")!;
  const r = await invoke<{ names: string[]; depth: number[]; dir: boolean[]; ms: number }>("list_tree", { root: cfg.tree_root });
  const n = r.names.length; const collapsed = new Set<number>(); const ROW = 18;
  for (let i = 0; i < n; i++) if (r.dir[i] && r.depth[i] >= 1) collapsed.add(i);
  let vis: number[] = [];
  const recompute = () => {
    vis = []; let skipDepth = -1;
    for (let i = 0; i < n; i++) {
      if (skipDepth >= 0 && r.depth[i] > skipDepth) continue; skipDepth = -1;
      vis.push(i); if (r.dir[i] && collapsed.has(i)) skipDepth = r.depth[i];
    }
    spacer.style.height = vis.length * ROW + "px";
  };
  const pool: HTMLDivElement[] = [];
  const render = () => {
    const first = Math.floor(box.scrollTop / ROW); const cnt = Math.ceil(box.clientHeight / ROW) + 2;
    for (let k = 0; k < cnt; k++) {
      let d = pool[k]; if (!d) { d = document.createElement("div"); d.className = "row"; box.appendChild(d); pool[k] = d; d.onclick = () => { const i = Number(d.dataset.i); if (r.dir[i]) { collapsed.has(i) ? collapsed.delete(i) : collapsed.add(i); recompute(); render(); } }; }
      const idx = vis[first + k];
      if (idx === undefined) { d.style.display = "none"; continue; }
      d.style.display = ""; d.dataset.i = String(idx); d.style.top = (first + k) * ROW + "px";
      d.textContent = "  ".repeat(r.depth[idx]) + (r.dir[idx] ? (collapsed.has(idx) ? "▸ " : "▾ ") : "  ") + r.names[idx];
    }
  };
  recompute(); box.addEventListener("scroll", render); new ResizeObserver(render).observe(box); render();
  return { n, ms: r.ms, render, box };
}

// ---------------------------------------------------------------- bench
let cfg: Config; let terms: T[] = [];
const variantOf = () => (cfg.cmd === "claude" ? "claude" : cfg.no_tmux ? "bash-notmux" : "bash-tmux");
const pctl = (a: number[], p: number) => { const s = [...a].sort((x, y) => x - y); const r = (p / 100) * (s.length - 1); const lo = Math.floor(r), hi = Math.ceil(r); return s[lo] + (s[hi] - s[lo]) * (r - lo); };
async function finish(file: string, scenario: string, unit: string, samples: number[], notes: string, extra: Record<string, unknown> = {}) {
  await invoke("bench_finish", { file, scenario, unit, samples, notes, extra });
}

const marks: Record<string, number> = {};
let firstDataCb: (() => void) | null = null;
function onFirstData(_t: T) { if (!marks.first_term_data) { marks.first_term_data = now(); firstDataCb?.(); } }

// Calibración de relojes JS (performance.now) <-> Rust (Instant desde START): offset = rust - js, con el RTT mínimo de N round-trips de invoke.
async function calibrate(n = 50) {
  for (let i = 0; i < 5; i++) await invoke<number>("elapsed_ms"); // calentamiento
  let best = { rtt: Infinity, off: 0 }; const rtts: number[] = [];
  for (let i = 0; i < n; i++) {
    const a = now(); const r = await invoke<number>("elapsed_ms"); const b = now();
    rtts.push(b - a); if (b - a < best.rtt) best = { rtt: b - a, off: r - (a + b) / 2 };
  }
  return { off: best.off, rttMin: best.rtt, rttP50: pctl(rtts, 50) };
}

async function benchLatency(t: T) {
  const N = 200, WARM = 10;
  await t.waitQuiet(cfg.cmd === "claude" ? 2500 : 600, 45000);
  t.term.focus();
  const cal0 = await calibrate();
  const tot: number[] = [], t0t1: number[] = [], t1t2r: number[] = [], t2rt2p: number[] = [], ipc: number[] = [], parsed: number[] = [], t1t2p: number[] = [];
  let lost = 0;
  for (let i = 0; i < N + WARM; i++) {
    let tArr = 0; let resolveEcho!: () => void; const echo = new Promise<void>((r) => (resolveEcho = r));
    t.tap = (bytes, tt) => { if (!tArr && bytes.includes(120 /* 'x' */)) { tArr = tt; t.tap = null; resolveEcho(); } };
    await invoke("probe_arm");
    // Inyección en el manejador de teclado JS: t0 = entrada de la tecla en la app.
    const t0 = now(); sendInput(t, "x");
    await echo;
    // cola de escritura de xterm vacía ⇒ eco ya parseado
    await new Promise<void>((r) => t.term.write("", () => r())); const tPar = now();
    // t2r: primer rAF tras parsear (el rAF de render de xterm se encoló antes, así que corre antes que este)
    await raf(); const t2r = now();
    // t2p: un rAF más (inicio del frame siguiente, aprox. de Present)
    await raf(); const t2p = now();
    const r1 = await invoke<number | null>("probe_t1"); // fuera de la zona medida
    if (r1 !== null && i >= WARM) {
      const t1 = r1 - cal0.off; // t1 de Rust llevado al reloj JS
      tot.push(t2p - t0); t0t1.push(t1 - t0); t1t2r.push(t2r - t1); t2rt2p.push(t2p - t2r);
      ipc.push(tArr - t1); parsed.push(tPar - t1); t1t2p.push(t2p - t1);
    } else if (r1 === null) lost++;
    await sleep(20); sendInput(t, "\x7f"); await t.waitQuiet(i % 5 === 0 ? 150 : 80, 5000);
  }
  const cal1 = await calibrate();
  const stats = (k: string, v: number[]) => ({ [`${k}_ms`]: v, [`${k}_p50`]: pctl(v, 50), [`${k}_p95`]: pctl(v, 95) });
  await finish(`tauri-a-latency-${variantOf()}.json`, "latency", "ms", tot,
    "Definicion comun GPUI/Tauri. t0=tecla inyectada en el manejador JS (performance.now). t1=el read() del proceso Rust (portable-pty/ConPTY) devuelve el trozo que contiene el eco, antes de enviarlo por IPC; tomado con Instant en Rust y llevado al reloj JS con el offset calibrado (min RTT de 50 invoke antes de medir; verificado con otra calibracion al final). t2r=primer callback rAF tras vaciarse la cola de escritura de xterm (ya renderizado el eco en ese frame). t2p=un rAF mas (inicio del frame siguiente, aprox. de Present). NO incluye entrada SO, GPU real ni compositor. samples=t2p-t0. Tramos t0_t1,t1_t2r,t2r_t2p; subtramos t1_arrive (t1->llegada al frontend por IPC) y t1_parsed (t1->eco parseado por xterm). El error del offset (±RTT/2) afecta a t0_t1 y t1_t2r (signo opuesto) pero no al total ni a t2r_t2p. 10 calentamientos descartados.",
    { ...stats("t0_t1", t0t1), ...stats("t1_t2r", t1t2r), ...stats("t2r_t2p", t2rt2p), ...stats("t1_t2p", t1t2p), ...stats("t1_arrive", ipc), ...stats("t1_parsed", parsed),
      clock_cal: { start: cal0, end: cal1, drift_ms: cal1.off - cal0.off, err_bound_ms: cal0.rttMin / 2 }, lost, variant: variantOf() });
}

async function main() {
  cfg = await invoke<Config>("get_config"); const tJs = await invoke<number>("elapsed_ms"); // primer JS ejecutado (tras crear WebView2 y cargar el bundle)
  const grid = document.getElementById("grid")!;
  const n = cfg.bench === "latency" || cfg.bench?.startsWith("throughput") ? 1 : cfg.terminals;
  const cols = n <= 3 ? n : n <= 6 ? 3 : n <= 12 ? 4 : 5; const rows = Math.ceil(n / cols);
  grid.style.gridTemplateColumns = `repeat(${cols}, 1fr)`; grid.style.gridTemplateRows = `repeat(${rows}, 1fr)`;
  terms = Array.from({ length: n }, (_, i) => new T(i + 1, grid));
  await raf(); await raf();
  const tUi = await invoke<number>("elapsed_ms"); // primer frame de la UI con la rejilla montada
  const treeP = buildTree(cfg);
  if (cfg.bench === "startup") {
    const firstP = new Promise<void>((r) => (firstDataCb = r));
    await Promise.all(terms.map((t) => t.start()));
    await firstP; await new Promise<void>((r) => terms[0].term.write("", () => r())); await raf();
    const tData = await invoke<number>("elapsed_ms");
    const tree = await treeP; await raf(); const tTree = await invoke<number>("elapsed_ms");
    await finish(`tauri-a-startup-${variantOf()}.json`, "startup", "ms", [tUi],
      "Una muestra por proceso (lo agrega bench/startup.ps1). Muestra=ms desde main() de Rust hasta el primer rAF con la UI (rejilla de terminales montada, sin esperar PTY ni arbol). Ver first_term_data_ms y tree_ms.",
      { js_main_start_ms: tJs, first_term_data_ms: tData, tree_ms: tTree, tree_walk_ms: tree.ms, tree_nodes: tree.n });
    return;
  }
  await Promise.all(terms.map((t) => t.start()));
  terms[0].term.focus();
  if (cfg.type_text) { await terms[0].waitQuiet(1500, 30000); sendInput(terms[0], cfg.type_text + "\r"); }
  if (cfg.bench === "latency") return benchLatency(terms[0]);
  if (cfg.bench === "claudecheck") { // solo escribe (sin enviar) en cada terminal para revisar el render a mano
    for (const t of terms) { await t.waitQuiet(2500, 45000); t.term.focus(); sendInput(t, "hola"); await sleep(300); sendInput(t, "\x1b\r"); await sleep(300); sendInput(t, "linea 2"); await sleep(300); sendInput(t, "/"); }
    return;
  }
  if (cfg.bench === "throughput-cat" || cfg.bench === "throughput-seq") {
    const kind = cfg.bench.split("-")[1];
    return benchThroughputKind(terms[0], kind);
  }
}
async function benchThroughputKind(t: T, kind: string) {
  await t.waitQuiet(600, 30000); t.term.focus();
  const cmd = kind === "cat" ? "cat /tmp/agm-100mb.txt" : "seq 1 5000000";
  const secs: number[] = [], frames: number[] = [], p99: number[] = [], fps: number[] = [], mbps: number[] = []; let bytesOne = 0;
  for (let r = 0; r < cfg.reps; r++) {
    t.bytes = 0; const ts: number[] = []; let running = true;
    const loop = (x: number) => { ts.push(x); if (running) requestAnimationFrame(loop); }; requestAnimationFrame(loop);
    let tail = ""; let done = false; let tEnd = 0; let resolveDone!: () => void; const dp = new Promise<void>((rs) => (resolveDone = rs));
    t.tap = (bytes) => {
      tail = (tail + dec.decode(bytes).replace(/\x1b\[[0-9;?]*[ -\/]*[@-~]/g, "")).slice(-80); // sin CSI (tmux intercala secuencias)
      if (!done && tail.includes("DONE_2__")) { done = true; t.tap = null; t.term.write("", () => { tEnd = now(); resolveDone(); }); }
    };
    const t0 = now(); sendInput(t, `${cmd}; echo __DONE_$((1+1))__\r`);
    const to = await Promise.race([dp.then(() => false), sleep(240000).then(() => true)]);
    if (to) { await finish(`tauri-a-throughput-${kind}-${cfg.no_tmux ? "notmux" : "tmux"}.json`, `throughput-${kind}`, "ms", secs, "ABORTADO por timeout de 240 s en la repeticion " + r, { error: "timeout" }); return; }
    running = false; await raf();
    document.title = `rep ${r} ok`; const dur = tEnd - t0; secs.push(dur); bytesOne = t.bytes;
    const iv: number[] = []; for (let i = 1; i < ts.length; i++) if (ts[i] <= tEnd + 20 && ts[i - 1] >= t0) iv.push(ts[i] - ts[i - 1]);
    frames.push(iv.length); p99.push(iv.length ? pctl(iv, 99) : NaN); fps.push(iv.length / (dur / 1000)); mbps.push(t.bytes / 1048576 / (dur / 1000));
    t.term.clear(); await t.waitQuiet(300, 10000);
  }
  await finish(`tauri-a-throughput-${kind}-${cfg.no_tmux ? "notmux" : "tmux"}.json`, `throughput-${kind}`, "ms", secs,
    "Tiempo total desde enviar el comando hasta que el centinela esta parseado por xterm (WebGL, contrapresion por acks). frames=rAF presentados durante la tarea; p99 = intervalo entre rAF.",
    { bytes: bytesOne, frames, p99_frame_ms: p99, fps, mb_per_s: mbps, p50_mb_s: pctl(mbps, 50), p50_fps: pctl(fps, 50), p50_p99_frame_ms: pctl(p99.filter((x) => !isNaN(x)), 50) });
}
window.addEventListener("error", (e) => { document.title = "ERR " + e.message; });
window.addEventListener("unhandledrejection", (e) => { document.title = "REJ " + String(e.reason); });
main().catch((e) => { document.body.prepend(String(e)); console.error(e); });
