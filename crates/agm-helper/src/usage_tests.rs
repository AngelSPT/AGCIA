//! Tests de `usage.rs` (story 63): fixture JSONL con resultados exactos, incremental por bytes leídos, líneas
//! truncadas/corruptas, privacidad de la caché, cancelación y degradado de Codex/Gemini.
use super::*;
use std::io::Write;

const T10: u64 = 1_767_261_600_000; // 2026-01-01T10:00:00Z
const SECRET: &str = "TEXTO-SECRETO-DEL-USUARIO-12345";

fn assistant(ts: &str, id: &str, model: &str, i: u64, o: u64, cc: u64, cr: u64) -> String {
    format!(
        r#"{{"parentUuid":"x","isSidechain":false,"type":"assistant","timestamp":"{ts}","message":{{"id":"{id}","model":"{model}","role":"assistant","content":[{{"type":"text","text":"{SECRET}"}}],"usage":{{"input_tokens":{i},"cache_creation_input_tokens":{cc},"cache_read_input_tokens":{cr},"output_tokens":{o},"service_tier":"standard"}}}}}}"#
    )
}

struct Home {
    dir: tempfile::TempDir,
}
impl Home {
    fn new() -> Self {
        Home {
            dir: tempfile::tempdir().unwrap(),
        }
    }
    fn p(&self) -> &Path {
        self.dir.path()
    }
    fn cache(&self) -> PathBuf {
        self.p().join("cache/agcia/usage-v1.bin")
    }
    fn write(&self, rel: &str, lines: &[String]) -> PathBuf {
        let f = self.p().join(rel);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(
            &f,
            lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
        )
        .unwrap();
        f
    }
    fn refresh(&self) -> (Cache, Stats) {
        refresh(self.p(), &self.cache(), &AtomicBool::new(false), &|_| {})
    }
}
fn append(f: &Path, s: &str) {
    std::fs::OpenOptions::new()
        .append(true)
        .open(f)
        .unwrap()
        .write_all(s.as_bytes())
        .unwrap();
}
fn req() -> UsageReq {
    UsageReq {
        range: "all".into(),
        since_ms: 0,
        until_ms: T10 + 48 * HOUR_MS,
        ..Default::default()
    }
}

/// Sesión principal + subagente con totales conocidos.
fn fixture(h: &Home) -> PathBuf {
    let main = h.write(
        ".claude/projects/-p-uno/sess1.jsonl",
        &[
            r#"{"type":"user","timestamp":"2026-01-01T09:59:00.000Z","message":{"role":"user","content":"hola"}}"#.into(),
            assistant("2026-01-01T10:00:00.000Z", "msg_a", "claude-opus-5-5", 10, 1, 100, 200), // streaming: se queda la última
            assistant("2026-01-01T10:00:01.000Z", "msg_a", "claude-opus-5-5", 10, 5, 100, 200),
            "{esto no es json".into(),
            assistant("2026-01-01T10:03:00.000Z", "msg_b", "claude-sonnet-5", 1, 2, 0, 50),
            assistant("2026-01-01T10:04:00.000Z", "msg_s", "<synthetic>", 99, 99, 99, 99),
            r#"{"type":"assistant","timestamp":"2026-01-01T10:04:30.000Z","message":{"id":"m","model":"claude-opus-5-5"}}"#.into(), // sin usage
            assistant("2026-01-01T11:00:00.000Z", "msg_c", "claude-opus-5-5", 3, 4, 0, 0),
        ],
    );
    h.write(
        ".claude/projects/-p-uno/sess1/subagents/agent-x.jsonl",
        &[
            assistant(
                "2026-01-01T10:01:00.000Z",
                "msg_d",
                "claude-haiku-5",
                7,
                8,
                0,
                0,
            ),
            assistant(
                "2026-01-01T10:02:00.000Z",
                "msg_e",
                "claude-haiku-5",
                1,
                1,
                0,
                0,
            ),
        ],
    );
    main
}

fn tot(d: &UsageData, f: fn(&UsageBucket) -> u64) -> u64 {
    d.buckets.iter().map(f).sum()
}

#[test]
fn parse_ts_formatos() {
    assert_eq!(parse_ts("2026-01-01T10:00:00Z"), Some(T10));
    assert_eq!(parse_ts("2026-01-01T10:00:00.250Z"), Some(T10 + 250));
    assert_eq!(parse_ts("2026-01-01T12:00:00+02:00"), Some(T10));
    assert_eq!(parse_ts("2026-01-01T05:30:00-04:30"), Some(T10));
    assert_eq!(parse_ts("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_ts("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
    for bad in [
        "",
        "ayer",
        "2026-13-01T00:00:00Z",
        "2026-01-01",
        "1969-12-31T23:59:59Z",
    ] {
        assert_eq!(parse_ts(bad), None, "{bad}");
    }
}

#[test]
fn fixture_tokens_turnos_modelos_y_tiempos_exactos() {
    let h = Home::new();
    fixture(&h);
    let (c, st) = h.refresh();
    assert_eq!((st.files_total, st.files_read), (2, 2));
    let d = aggregate(&c.files, &req(), T10 + 24 * HOUR_MS);
    // A (10,5,100,200) + B (1,2,0,50) + C (3,4,0,0) + D (7,8,0,0) + E (1,1,0,0); <synthetic> y la línea sin usage excluidos
    assert_eq!(d.turns, 5);
    assert_eq!(tot(&d, |b| b.input), 22);
    assert_eq!(tot(&d, |b| b.output), 20);
    assert_eq!(tot(&d, |b| b.cache_create), 100);
    assert_eq!(tot(&d, |b| b.cache_read), 250);
    let m = |model: &str| {
        d.buckets
            .iter()
            .filter(|b| b.model == model)
            .map(|b| (b.h, b.turns, b.input, b.output))
            .collect::<Vec<_>>()
    };
    let h10 = (T10 / HOUR_MS) as u32;
    assert_eq!(
        m("claude-opus-5-5"),
        vec![(h10, 1, 10, 5), (h10 + 1, 1, 3, 4)]
    );
    assert_eq!(m("claude-sonnet-5"), vec![(h10, 1, 1, 2)]);
    assert_eq!(m("claude-haiku-5"), vec![(h10, 2, 8, 9)]);
    assert!(!d.buckets.iter().any(|b| b.model == "<synthetic>"));
    assert!(d.buckets.iter().all(|b| b.agent == "claude"));
    // tiempos (S120): principal 10:00→10:03 = 180 s (11:00 queda aislado: 0); subagente 10:01→10:02 = 60 s
    assert_eq!(d.agent_ms, 240_000);
    assert_eq!(d.wall_ms, 180_000);
    assert_eq!(d.max_concurrency, 2);
    assert_eq!(
        d.active,
        vec![UsageActive {
            h: h10,
            ms: 240_000
        }]
    );
    // tareas: solo el archivo principal
    assert_eq!(d.tasks, 1);
    assert_eq!(d.sessions.len(), 1);
    let s = &d.sessions[0];
    assert_eq!(
        (
            s.project.as_str(),
            s.id.as_str(),
            s.turns,
            s.active_ms,
            s.start_ms,
            s.end_ms
        ),
        ("-p-uno", "sess1", 3, 240_000, T10, T10 + 3_600_000)
    );
    assert!(d.detected.is_empty() || d.detected.iter().all(|x| x != "claude"));
}

#[test]
fn ventana_alineada_a_horas_y_filtra() {
    let h = Home::new();
    fixture(&h);
    let (c, _) = h.refresh();
    let d = aggregate(
        &c.files,
        &UsageReq {
            range: "7d".into(),
            since_ms: T10 + HOUR_MS + 5,
            until_ms: T10 + 5 * HOUR_MS,
            ..Default::default()
        },
        0,
    );
    assert_eq!((d.since_ms, d.until_ms), (T10 + HOUR_MS, T10 + 5 * HOUR_MS));
    assert_eq!((d.turns, d.tasks, d.agent_ms), (1, 1, 0));
    assert_eq!(d.max_concurrency, 1);
    let d0 = aggregate(
        &c.files,
        &UsageReq {
            since_ms: T10 + 10 * HOUR_MS,
            until_ms: T10 + 11 * HOUR_MS,
            ..Default::default()
        },
        0,
    );
    assert_eq!((d0.turns, d0.tasks, d0.max_concurrency), (0, 0, 0));
}

#[test]
fn reabrir_lee_solo_los_bytes_anadidos() {
    let h = Home::new();
    let main = fixture(&h);
    let (_, a) = h.refresh();
    assert_eq!(a.bytes_read, a.bytes_total);
    assert!(a.bytes_read > 0);
    // sin cambios: ni se abren los archivos
    let (_, b) = h.refresh();
    assert_eq!((b.bytes_read, b.files_read), (0, 0));
    // se añade una línea completa y otra a medio escribir
    let l1 = format!(
        "{}\n",
        assistant(
            "2026-01-01T12:00:00Z",
            "msg_f",
            "claude-opus-5-5",
            2,
            2,
            0,
            0
        )
    );
    let l2 = assistant(
        "2026-01-01T12:01:00Z",
        "msg_g",
        "claude-opus-5-5",
        5,
        5,
        0,
        0,
    );
    append(&main, &l1);
    append(&main, &l2[..l2.len() / 2]);
    let (c, s) = h.refresh();
    assert_eq!(
        s.bytes_read,
        l1.len() as u64,
        "solo la línea completa añadida"
    );
    assert_eq!(aggregate(&c.files, &req(), 0).turns, 6);
    // la línea truncada se completa: se lee (solo ella) y entra
    append(&main, &format!("{}\n", &l2[l2.len() / 2..]));
    let (c, s) = h.refresh();
    assert_eq!(s.bytes_read, l2.len() as u64 + 1);
    let d = aggregate(&c.files, &req(), 0);
    assert_eq!(d.turns, 7);
    // equivale a indexar todo desde cero
    std::fs::remove_file(h.cache()).unwrap();
    let (c0, s0) = h.refresh();
    assert_eq!(s0.bytes_read, s0.bytes_total);
    assert_eq!(aggregate(&c0.files, &req(), 0), d);
}

#[test]
fn linea_truncada_o_corrupta_al_final_no_rompe_ni_se_consume() {
    let h = Home::new();
    let f = h.write(
        ".claude/projects/p/s.jsonl",
        &[assistant(
            "2026-01-01T10:00:00Z",
            "m1",
            "claude-opus-5-5",
            1,
            1,
            0,
            0,
        )],
    );
    append(
        &f,
        r#"{"type":"assistant","timestamp":"2026-01-01T10:01:00Z","mess"#,
    );
    let (c, s) = h.refresh();
    assert_eq!(aggregate(&c.files, &req(), 0).turns, 1);
    let full = std::fs::metadata(&f).unwrap().len();
    assert!(s.bytes_read < full, "la cola sin \\n no se consume");
    // sigue sin completarse: no hay más turnos ni errores
    let (c, _) = h.refresh();
    assert_eq!(aggregate(&c.files, &req(), 0).turns, 1);
}

#[test]
fn streaming_con_el_mismo_id_cuenta_una_vez_aunque_cruce_una_lectura() {
    let h = Home::new();
    let f = h.write(
        ".claude/projects/p/s.jsonl",
        &[assistant(
            "2026-01-01T10:00:00Z",
            "m1",
            "claude-opus-5-5",
            4,
            1,
            10,
            20,
        )],
    );
    let (c, _) = h.refresh();
    assert_eq!(tot(&aggregate(&c.files, &req(), 0), |b| b.output), 1);
    append(
        &f,
        &format!(
            "{}\n",
            assistant(
                "2026-01-01T10:00:02Z",
                "m1",
                "claude-opus-5-5",
                4,
                9,
                10,
                20
            )
        ),
    );
    let (c, _) = h.refresh();
    let d = aggregate(&c.files, &req(), 0);
    assert_eq!(
        (
            d.turns,
            tot(&d, |b| b.input),
            tot(&d, |b| b.output),
            tot(&d, |b| b.cache_read)
        ),
        (1, 4, 9, 20)
    );
    // un id distinto sí es otro turno
    append(
        &f,
        &format!(
            "{}\n",
            assistant("2026-01-01T10:00:05Z", "m2", "claude-opus-5-5", 1, 1, 0, 0)
        ),
    );
    let (c, _) = h.refresh();
    assert_eq!(aggregate(&c.files, &req(), 0).turns, 2);
}

#[test]
fn archivo_reescrito_se_reindexa() {
    let h = Home::new();
    let f = h.write(
        ".claude/projects/p/s.jsonl",
        &[assistant(
            "2026-01-01T10:00:00Z",
            "m1",
            "claude-opus-5-5",
            1,
            1,
            0,
            0,
        )],
    );
    h.refresh();
    // sustituido por otro contenido MÁS largo: la huella de cabecera lo delata
    let nuevo: Vec<String> = (0..3)
        .map(|i| {
            assistant(
                &format!("2026-01-02T10:0{i}:00Z"),
                &format!("n{i}"),
                "claude-sonnet-5",
                2,
                2,
                0,
                0,
            )
        })
        .collect();
    h.write(".claude/projects/p/s.jsonl", &nuevo);
    let (c, _) = h.refresh();
    let d = aggregate(&c.files, &req(), 0);
    assert_eq!((d.turns, tot(&d, |b| b.input)), (3, 6));
    assert!(f.exists());
    // truncado a menos bytes que el offset
    h.write(".claude/projects/p/s.jsonl", &nuevo[..1]);
    let (c, _) = h.refresh();
    assert_eq!(aggregate(&c.files, &req(), 0).turns, 1);
}

#[test]
fn la_cache_no_contiene_texto_de_mensajes() {
    let h = Home::new();
    fixture(&h);
    h.refresh();
    let bytes = std::fs::read(h.cache()).unwrap();
    assert!(!bytes.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()));
    for s in [
        "hola",
        "esto no es json",
        "text",
        "assistant",
        "tool_use",
        "thinking",
    ] {
        assert!(
            !bytes.windows(s.len()).any(|w| w == s.as_bytes()),
            "la caché contiene {s:?}"
        );
    }
    // todas las cadenas de la caché decodificada son ruta/proyecto/id/agente/modelo
    let files = decode_cache(&bytes).unwrap();
    let permitidas = |f: &FileState| {
        let mut v = vec![
            f.path.clone(),
            f.project.clone(),
            f.id.clone(),
            f.agent.clone(),
            f.ctx_model.clone(),
        ];
        v.extend(f.models.clone());
        v
    };
    let todas: usize = files
        .iter()
        .map(|f| permitidas(f).iter().map(|s| s.len()).sum::<usize>())
        .sum();
    // el binario es: magic + números + SOLO esas cadenas; con tan pocos datos queda muy por debajo de 4 KiB
    assert!(
        bytes.len() < todas + 2048,
        "{} bytes para {todas} de cadenas permitidas",
        bytes.len()
    );
    assert_eq!(files.len(), 2);
    assert_eq!(encode_cache(&files), bytes, "ida y vuelta exacta");
    assert!(bytes.len() < 4096);
    assert_eq!(&bytes[..8], CACHE_MAGIC);
}

#[test]
fn cache_corrupta_o_de_otra_version_se_descarta() {
    let h = Home::new();
    fixture(&h);
    let (a, _) = h.refresh();
    let want = aggregate(&a.files, &req(), 0);
    let mut b = std::fs::read(h.cache()).unwrap();
    b.truncate(b.len() / 2);
    std::fs::write(h.cache(), &b).unwrap();
    let (c, s) = h.refresh();
    assert_eq!(s.bytes_read, s.bytes_total);
    assert_eq!(aggregate(&c.files, &req(), 0), want);
    std::fs::write(h.cache(), b"basura").unwrap();
    assert_eq!(aggregate(&h.refresh().0.files, &req(), 0), want);
    assert!(decode_cache(b"AGCIAUS2xxxxxxxx").is_none());
}

#[test]
fn cancelar_conserva_lo_indexado_y_se_reanuda() {
    let h = Home::new();
    fixture(&h);
    let cancel = AtomicBool::new(true);
    let (_, s) = refresh(h.p(), &h.cache(), &cancel, &|_| {});
    assert!(s.cancelled);
    assert_eq!(s.bytes_read, 0);
    let (c, s) = h.refresh();
    assert!(!s.cancelled);
    assert_eq!(aggregate(&c.files, &req(), 0).turns, 5);
}

#[test]
fn el_progreso_se_informa_al_indexar_y_no_al_estar_al_dia() {
    let h = Home::new();
    fixture(&h);
    let n = std::sync::atomic::AtomicU32::new(0);
    let last = Mutex::new(UsageProgress::default());
    let f = |p: UsageProgress| {
        n.fetch_add(1, Ordering::Relaxed);
        *last.lock().unwrap() = p;
    };
    refresh(h.p(), &h.cache(), &AtomicBool::new(false), &f);
    assert!(n.load(Ordering::Relaxed) >= 1);
    let p = last.lock().unwrap().clone();
    assert_eq!((p.files_done, p.files_total), (2, 2));
    assert_eq!(p.bytes_done, p.bytes_total);
    n.store(0, Ordering::Relaxed);
    refresh(h.p(), &h.cache(), &AtomicBool::new(false), &f);
    assert_eq!(
        n.load(Ordering::Relaxed),
        0,
        "al día: sin trabajo, sin progreso"
    );
}

#[test]
fn sin_codex_ni_gemini_no_hay_error_y_con_logs_de_ejemplo_aparecen() {
    let h = Home::new();
    fixture(&h);
    assert!(detected(h.p()).is_empty());
    let (c, _) = h.refresh();
    assert!(aggregate(&c.files, &req(), 0)
        .buckets
        .iter()
        .all(|b| b.agent == "claude"));
    // Codex (formato SIN verificar, R29): turn_context + token_count repetidos
    let ctx = r#"{"timestamp":"2026-01-01T10:00:00Z","type":"turn_context","payload":{"model":"gpt-5-codex"}}"#;
    let tok = |ts: &str, total: u64, i: u64, c: u64, o: u64| {
        format!(
            r#"{{"timestamp":"{ts}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{total}}},"last_token_usage":{{"input_tokens":{i},"cached_input_tokens":{c},"output_tokens":{o},"total_tokens":{}}}}}}}}}"#,
            i + o
        )
    };
    h.write(
        ".codex/sessions/2026/01/01/rollout-a.jsonl",
        &[ctx.into(), r#"{"timestamp":"2026-01-01T10:00:01Z","type":"event_msg","payload":{"type":"token_count","info":null}}"#.into(), tok("2026-01-01T10:00:05Z", 120, 100, 40, 20), tok("2026-01-01T10:00:06Z", 120, 100, 40, 20), tok("2026-01-01T10:01:00Z", 300, 150, 100, 30)],
    );
    std::fs::create_dir_all(h.p().join(".gemini/antigravity-cli")).unwrap();
    assert_eq!(
        detected(h.p()),
        vec!["codex".to_string(), "gemini".to_string()]
    );
    let (c, _) = h.refresh();
    let d = aggregate(&c.files, &req(), 0);
    let cx: Vec<_> = d.buckets.iter().filter(|b| b.agent == "codex").collect();
    assert_eq!(cx.len(), 1);
    assert_eq!(
        (
            cx[0].model.as_str(),
            cx[0].turns,
            cx[0].input,
            cx[0].cache_read,
            cx[0].output
        ),
        ("gpt-5-codex", 2, 110, 140, 50)
    );
    assert_eq!(d.turns, 7);
}

#[test]
fn codex_atribuye_el_uso_previo_al_llegar_la_carpeta() {
    let h = Home::new();
    let turno = r#"{"timestamp":"2026-01-01T10:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":120},"last_token_usage":{"input_tokens":100,"cached_input_tokens":40,"output_tokens":20}}}}"#;
    let f = h.write(
        ".codex/sessions/2026/01/01/rollout-a.jsonl",
        &[
            r#"{"type":"session_meta","payload":{"id":"a"}}"#.into(),
            format!(
                r#"{{"type":"event_msg","payload":{{"type":"user_message","message":"{SECRET}"}}}}"#
            ),
            r#"{"type":"turn_context","payload":{"model":"gpt-5-codex"}}"#.into(),
            turno.into(),
            turno.replace("10:00:00", "10:01:00").replace("120", "240"),
        ],
    );
    let mut esperado = aggregate(&h.refresh().0.files, &req(), 0);
    assert_eq!(esperado.sessions[0].project, "codex");
    assert_eq!((esperado.turns, esperado.agent_ms), (2, 60_000));
    assert_eq!(tot(&esperado, |b| b.input + b.cache_read + b.output), 240);
    esperado.sessions[0].project = "-work-proyecto".into();

    // El total repetido no debe contarse de nuevo al corregir el proyecto.
    let extra = format!(
        "{}\n{turno}\n",
        r#"{"type":"turn_context","payload":{"cwd":"/work/proyecto/"}}"#
    );
    append(&f, &extra);
    let (actual, stats) = h.refresh();
    assert_eq!(stats.bytes_read, extra.len() as u64);
    assert_eq!(aggregate(&actual.files, &req(), 0), esperado);
    let (limpia, _) = refresh(
        h.p(),
        &h.p().join("otra.bin"),
        &AtomicBool::new(false),
        &|_| {},
    );
    assert_eq!(actual.files, limpia.files);
    assert_eq!(load_cache(&h.cache()), limpia.files);
    assert!(memmem::find(&std::fs::read(h.cache()).unwrap(), SECRET.as_bytes()).is_none());
}

#[test]
fn codex_carpeta_fuera_de_cabecera_y_cola_en_actualizacion_y_migracion() {
    let h = Home::new();
    let relleno = format!(
        r#"{{"type":"user","content":"{}"}}"#,
        "x".repeat(TRANSCRIPT_TAIL_BYTES as usize)
    );
    let f = h.write(
        ".codex/sessions/rollout-a.jsonl",
        &[
            r#"{"type":"session_meta","payload":{"cwd":"relativa"}}"#.into(),
            " ".repeat(TRANSCRIPT_COUNT_MAX_BYTES as usize + 1),
            r#"{"timestamp":"2026-01-01T10:01:00Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":80,"output_tokens":20}}}}"#.into(),
        ],
    );
    let sin_carpeta = h.refresh().0.files;
    assert_eq!(
        aggregate(&sin_carpeta, &req(), 0).sessions[0].project,
        "codex"
    );
    // Los metadatos ya examinados sin éxito no provocarán nuevas pasadas de migración.
    let mut anterior = sin_carpeta.clone();
    anterior[0].project = "codex".into();
    save_cache(&h.cache(), &anterior).unwrap();
    assert_eq!(h.refresh().0.files, sin_carpeta);
    assert_eq!(load_cache(&h.cache()), sin_carpeta);
    append(
        &f,
        &format!(
            "{}\n{relleno}\n",
            r#"{"type":"turn_context","payload":{"cwd":"/work/largo/"}}"#
        ),
    );
    let (actual, _) = h.refresh();
    assert_eq!(actual.files[0].project, "-work-largo");
    assert_eq!(
        h.refresh().0.files,
        actual.files,
        "la ausencia de metadatos en los extremos no borra la carpeta"
    );
    let (limpia, _) = refresh(
        h.p(),
        &h.p().join("otra.bin"),
        &AtomicBool::new(false),
        &|_| {},
    );
    assert_eq!(actual.files, limpia.files);

    // Con el offset ya al final, v1.9 también debe recuperar la carpeta del tramo intermedio.
    let mut anterior = limpia.files.clone();
    anterior[0].project = "codex".into();
    save_cache(&h.cache(), &anterior).unwrap();
    let (_, cancelada) = refresh(h.p(), &h.cache(), &AtomicBool::new(true), &|_| {});
    assert!(cancelada.cancelled);
    assert_eq!(load_cache(&h.cache()), anterior);
    let (migrada, stats) = h.refresh();
    assert_eq!((stats.files_read, stats.bytes_read), (0, 0));
    assert_eq!(migrada.files, limpia.files);
    assert_eq!(load_cache(&h.cache()), limpia.files);
}

#[test]
fn codex_migra_cache_v1_sin_reindexar_y_conserva_sesiones_ausentes() {
    let h = Home::new();
    let turno = r#"{"timestamp":"2026-01-01T10:01:00Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":80,"output_tokens":20}}}}"#;
    h.write(
        ".codex/sessions/rollout-a.jsonl",
        &[
            r#"{"type":"session_meta","payload":{"cwd":"/work/proyecto/"}}"#.into(),
            turno.into(),
        ],
    );
    let otra = h.write(".codex/sessions/rollout-b.jsonl", &[turno.into()]);
    let (limpia, _) = h.refresh();
    assert_eq!(limpia.files[0].project, "-work-proyecto");
    // v1.9 guardaba la etiqueta genérica aunque la cabecera ya declarase la carpeta.
    let mut anterior = limpia.files.clone();
    anterior[0].project = "codex".into();
    save_cache(&h.cache(), &anterior).unwrap();
    std::fs::remove_file(otra).unwrap();
    let (actual, stats) = refresh(h.p(), &h.cache(), &AtomicBool::new(false), &|_| {
        panic!("solo cambió la atribución")
    });
    assert_eq!(
        (stats.files_total, stats.files_read, stats.bytes_read),
        (1, 0, 0)
    );
    assert_eq!(actual.files, limpia.files);
    assert_eq!(load_cache(&h.cache()), limpia.files);
    let d = aggregate(&actual.files, &req(), 0);
    assert_eq!((d.tasks, d.turns, tot(&d, |b| b.input)), (2, 2, 160));
}

#[test]
fn lineas_gigantes_se_saltan_sin_acumular() {
    let h = Home::new();
    let big = format!(
        r#"{{"type":"user","message":{{"content":"{}"}}}}"#,
        "x".repeat(MAX_LINE + 10)
    );
    h.write(
        ".claude/projects/p/s.jsonl",
        &[
            assistant("2026-01-01T10:00:00Z", "m1", "claude-opus-5-5", 1, 1, 0, 0),
            big,
            assistant("2026-01-01T10:01:00Z", "m2", "claude-opus-5-5", 1, 1, 0, 0),
        ],
    );
    let (c, s) = h.refresh();
    assert_eq!(aggregate(&c.files, &req(), 0).turns, 2);
    assert_eq!(s.bytes_read, s.bytes_total);
}

#[test]
fn intervalos_con_hueco_mayor_de_5_minutos_no_suman() {
    let h = Home::new();
    h.write(
        ".claude/projects/p/s.jsonl",
        &[
            assistant("2026-01-01T10:00:00Z", "a", "m", 1, 1, 0, 0),
            assistant("2026-01-01T10:05:00Z", "b", "m", 1, 1, 0, 0), // hueco exacto de 5 min: cuenta
            assistant("2026-01-01T10:10:01Z", "c", "m", 1, 1, 0, 0), // 5 min 1 s: no cuenta
            assistant("2026-01-01T10:11:01Z", "d", "m", 1, 1, 0, 0),
        ],
    );
    let (c, _) = h.refresh();
    let d = aggregate(&c.files, &req(), 0);
    assert_eq!(d.agent_ms, 300_000 + 60_000);
}

/// qa(63): la caché se escribe 0600/0700, sin seguir enlaces simbólicos (ni el destino ni un temporal plantado).
#[test]
fn guardar_la_cache_no_sigue_enlaces_y_usa_permisos_privados() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let h = Home::new();
    let victim = h.p().join("victima");
    std::fs::write(&victim, "INTACTO").unwrap();
    let cache = h.cache();
    std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
    symlink(&victim, &cache).unwrap(); // la caché es un enlace
    symlink(
        &victim,
        cache.with_extension(format!("tmp{}", std::process::id())),
    )
    .unwrap(); // temporal plantado
    save_cache(&cache, &[]).unwrap();
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "INTACTO");
    let m = std::fs::symlink_metadata(&cache).unwrap();
    assert!(m.is_file() && !m.file_type().is_symlink());
    assert_eq!(m.permissions().mode() & 0o777, 0o600);
    assert!(decode_cache(&std::fs::read(&cache).unwrap()).is_some());
    let fresh = h.p().join("otro/agcia/usage-v1.bin");
    save_cache(&fresh, &[]).unwrap();
    assert_eq!(
        std::fs::metadata(fresh.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}

#[test]
fn antigravity_indexa_tokens_ignora_full_mapea_proyecto_y_sin_texto_en_cache() {
    let h = Home::new();
    h.write(
        ".gemini/antigravity-cli/history.jsonl",
        &[r#"{"conversationId":"conv-ag","workspace":"/work/demo","display":"SECRETO_AG_PROMPT"}"#.into()],
    );
    h.write(
        ".gemini/antigravity-cli/brain/conv-ag/.system_generated/logs/transcript.jsonl",
        &[
            r#"{"step_index":0,"type":"USER_INPUT","created_at":"2026-01-01T10:00:00Z","content":"SECRETO_AG_USER"}"#.into(),
            r#"{"step_index":1,"type":"PLANNER_RESPONSE","created_at":"2026-01-01T10:00:05Z","model":"gemini-4-neon-high","input_tokens":3000,"cache_read_tokens":400000,"output_tokens":500,"content":"SECRETO_AG_MODEL"}"#.into(),
            // mismo step_index (actualización): sustituye al anterior, no duplica
            r#"{"step_index":1,"type":"PLANNER_RESPONSE","created_at":"2026-01-01T10:00:10Z","model":"gemini-4-neon-high","input_tokens":3000,"cache_read_tokens":400000,"output_tokens":900}"#.into(),
            r#"{"step_index":2,"type":"PLANNER_RESPONSE","created_at":"2026-01-01T10:02:00Z","model":"gemini-4-neon-high","input_tokens":2000,"cache_read_tokens":410000,"output_tokens":400}"#.into(),
        ],
    );
    // transcript_full.jsonl NO debe leerse (evita doble conteo)
    h.write(
        ".gemini/antigravity-cli/brain/conv-ag/.system_generated/logs/transcript_full.jsonl",
        &[
            r#"{"step_index":9,"type":"PLANNER_RESPONSE","created_at":"2026-01-01T10:03:00Z","model":"gemini-4-neon-high","input_tokens":999999,"cache_read_tokens":999999,"output_tokens":999999}"#.into(),
        ],
    );
    assert_eq!(detected(h.p()), vec!["antigravity".to_string()]);
    let (c, _) = h.refresh();
    let d = aggregate(&c.files, &req(), 0);
    let ag: Vec<_> = d
        .buckets
        .iter()
        .filter(|b| b.agent == "antigravity")
        .collect();
    assert_eq!(ag.len(), 1);
    assert_eq!(
        (
            ag[0].model.as_str(),
            ag[0].turns,
            ag[0].input,
            ag[0].cache_read,
            ag[0].cache_create,
            ag[0].output
        ),
        ("gemini-4-neon-high", 2, 5000, 810_000, 0, 1300)
    );
    assert_eq!(d.sessions.len(), 1);
    assert_eq!(d.sessions[0].agent, "antigravity");
    assert_eq!(d.sessions[0].project, "-work-demo");
    assert_eq!(d.sessions[0].id, "conv-ag");
    let raw_cache = std::fs::read(h.cache()).unwrap();
    for secret in ["SECRETO_AG_PROMPT", "SECRETO_AG_USER", "SECRETO_AG_MODEL"] {
        assert!(
            !raw_cache
                .windows(secret.len())
                .any(|w| w == secret.as_bytes()),
            "la caché filtró {secret}"
        );
    }
}

#[test]
fn opencode_indexa_mensajes_json_mapea_proyecto_y_sin_texto_en_cache() {
    let h = Home::new();
    let sess_file = h
        .p()
        .join(".local/share/opencode/storage/session/proj1/ses_oc1.json");
    std::fs::create_dir_all(sess_file.parent().unwrap()).unwrap();
    std::fs::write(
        &sess_file,
        r#"{"id":"ses_oc1","directory":"/work/oc","title":"SECRETO_OC_TITULO","time":{"created":1767261600000,"updated":1767261720000}}"#,
    )
    .unwrap();

    let msg_dir = h.p().join(".local/share/opencode/storage/message/ses_oc1");
    std::fs::create_dir_all(&msg_dir).unwrap();
    // Sin salto de línea final + texto secreto que NO debe entrar en la caché.
    std::fs::write(
        msg_dir.join("msg_1.json"),
        format!(
            r#"{{"id":"msg_1","sessionID":"ses_oc1","role":"assistant","modelID":"claude-sonnet-4-5","time":{{"created":{},"completed":{}}},"tokens":{{"input":100,"output":40,"cache":{{"read":2000,"write":300}}}},"parts":[{{"text":"SECRETO_OC_MSG1"}}]}}"#,
            T10,
            T10 + 5_000
        ),
    )
    .unwrap();
    // Segundo mensaje (pretty-printed multi-línea) 120 s después.
    std::fs::write(
        msg_dir.join("msg_2.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "id": "msg_2",
            "sessionID": "ses_oc1",
            "role": "assistant",
            "modelID": "claude-sonnet-4-5",
            "time": {"created": T10 + 120_000, "completed": T10 + 125_000},
            "tokens": {"input": 50, "output": 20, "cache": {"read": 1000, "write": 0}},
            "secret": "SECRETO_OC_MSG2"
        }))
        .unwrap(),
    )
    .unwrap();
    // Mensaje user sin tokens: ignorado.
    std::fs::write(
        msg_dir.join("msg_0.json"),
        r#"{"id":"msg_0","sessionID":"ses_oc1","role":"user","time":{"created":1767261600000}}"#,
    )
    .unwrap();

    assert_eq!(detected(h.p()), vec!["opencode".to_string()]);
    let (c, _) = h.refresh();
    let d = aggregate(&c.files, &req(), T10 + 24 * HOUR_MS);
    let oc: Vec<_> = d.buckets.iter().filter(|b| b.agent == "opencode").collect();
    assert_eq!(oc.len(), 1);
    assert_eq!(
        (
            oc[0].model.as_str(),
            oc[0].turns,
            oc[0].input,
            oc[0].output,
            oc[0].cache_read,
            oc[0].cache_create,
        ),
        ("claude-sonnet-4-5", 2, 150, 60, 3000, 300)
    );
    assert_eq!(d.tasks, 1);
    assert_eq!(d.sessions.len(), 1);
    assert_eq!(d.sessions[0].agent, "opencode");
    assert_eq!(d.sessions[0].project, "-work-oc");
    assert_eq!(d.sessions[0].id, "ses_oc1");
    assert_eq!(d.sessions[0].active_ms, 120_000);

    let raw_cache = std::fs::read(h.cache()).unwrap();
    for secret in ["SECRETO_OC_TITULO", "SECRETO_OC_MSG1", "SECRETO_OC_MSG2"] {
        assert!(
            !raw_cache
                .windows(secret.len())
                .any(|w| w == secret.as_bytes()),
            "la caché filtró {secret}"
        );
    }
}
