//! Modelo puro del panel «Uso de IA» (story 64, FR-46; S120–S123; architecture §10.5b). Sin UI ni E/S: convierte el
//! `UsageData` del helper (story 63; agregados por hora UTC × agente × modelo) en lo que pinta la vista —KPIs con delta,
//! tokens por día, mapa de calor día de la semana × hora, tablas de modelos y agentes— y formatea los números en español
//! (coma decimal, punto de millares, «mil M» = miles de millones). El día local se aplica aquí con el desfase del equipo.
use agm_proto::{UsageData, UsageReq};

pub const DAY_MS: i64 = 86_400_000;
pub const HOUR_MS: i64 = 3_600_000;
/// Refresco con el panel abierto y visible (S108); cerrado no hay temporizador.
pub const POLL_SECS: u64 = 30;
/// Filas de la tabla de modelos antes de «N más».
pub const MODEL_ROWS: usize = 6;
/// Tope de días de las series (≈ 10 años): una caché corrupta con horas absurdas no dispara la reserva de memoria.
const MAX_DAYS: i64 = 3660;

/// Rango del selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Range {
    D7,
    #[default]
    D30,
    D90,
    All,
}

impl Range {
    pub const ALL: [Range; 4] = [Range::D7, Range::D30, Range::D90, Range::All];
    pub fn id(self) -> &'static str {
        match self {
            Range::D7 => "7d",
            Range::D30 => "30d",
            Range::D90 => "90d",
            Range::All => "all",
        }
    }
    pub fn parse(s: &str) -> Option<Range> {
        Range::ALL.into_iter().find(|r| r.id() == s)
    }
    pub fn label(self) -> &'static str {
        match self {
            Range::D7 => "7 días",
            Range::D30 => "30 días",
            Range::D90 => "90 días",
            Range::All => "Todo",
        }
    }
    /// Días naturales (hoy incluido); `None` = todo el histórico.
    pub fn days(self) -> Option<i64> {
        match self {
            Range::D7 => Some(7),
            Range::D30 => Some(30),
            Range::D90 => Some(90),
            Range::All => None,
        }
    }
}

/// Tabs internos de la vista (S122).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Usage,
    Work,
}

impl Tab {
    pub const ALL: [Tab; 2] = [Tab::Usage, Tab::Work];
    pub fn id(self) -> &'static str {
        match self {
            Tab::Usage => "usage",
            Tab::Work => "work",
        }
    }
    pub fn parse(s: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|t| t.id() == s)
    }
    pub fn label(self) -> &'static str {
        match self {
            Tab::Usage => "Uso de IA",
            Tab::Work => "Trabajo",
        }
    }
}

/// Proveedor de un modelo, inferido por prefijo (S121): claude→Anthropic, gemini→Google, gpt/o<dígito>→OpenAI, resto→Otros.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    Anthropic,
    Google,
    OpenAi,
    Other,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Provider::Anthropic => "Anthropic",
            Provider::Google => "Google",
            Provider::OpenAi => "OpenAI",
            Provider::Other => "Otros",
        }
    }
}

pub fn provider_of(model: &str) -> Provider {
    let m = model.trim().to_ascii_lowercase();
    let m = m.rsplit('/').next().unwrap_or(&m); // «models/gemini-…», «openai/gpt-…»
    if m.starts_with("claude") {
        Provider::Anthropic
    } else if m.starts_with("gemini") {
        Provider::Google
    } else if m.starts_with("gpt")
        || m.starts_with("chatgpt")
        || m.starts_with("codex")
        || (m.starts_with('o') && m[1..].starts_with(|c: char| c.is_ascii_digit()))
    {
        Provider::OpenAi
    } else {
        Provider::Other
    }
}

/// Nombre legible: `claude-opus-5-5` → «Opus 5.5», `claude-haiku-4-5-20251001` → «Haiku 4.5», `claude-3-5-sonnet-20241022` →
/// «Sonnet 3.5». Cualquier otro id se deja tal cual.
pub fn model_label(model: &str) -> String {
    let Some(rest) = model.strip_prefix("claude-") else {
        return model.to_string();
    };
    let mut words: Vec<String> = vec![];
    let mut nums: Vec<&str> = vec![];
    for t in rest.split('-') {
        if t.len() >= 8 && t.chars().all(|c| c.is_ascii_digit()) {
            continue; // fecha de snapshot
        }
        if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
            nums.push(t);
        } else if !t.is_empty() {
            let mut c = t.chars();
            words.push(
                c.next()
                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                    .unwrap_or_default(),
            );
        }
    }
    if words.is_empty() {
        return model.to_string();
    }
    let mut out = words.join(" ");
    if !nums.is_empty() {
        out.push(' ');
        out.push_str(&nums.join("."));
    }
    out
}

/// Nombre del agente (`claude` → «Claude Code», `antigravity` → «Antigravity»).
pub fn agent_name(id: &str) -> String {
    match id {
        "claude" => "Claude Code".into(),
        "antigravity" => "Antigravity".into(),
        "codex" => "Codex".into(),
        "gemini" => "Gemini".into(),
        other => {
            let mut c = other.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Formato (español)
// ---------------------------------------------------------------------------------------------

/// Entero con punto de millares: `1110` → «1.110».
pub fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Cifra con coma decimal: 1 decimal por debajo de 100, ninguno por encima; sin «,0» final.
fn scaled(v: f64) -> String {
    let s = if v >= 99.95 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    };
    s.replace('.', ",").trim_end_matches(",0").to_string()
}

/// Tokens abreviados: `11_600_000_000` → «11,6 mil M», `61_300_000` → «61,3 M», `22_900` → «22,9 mil», `1110` → «1.110».
pub fn fmt_tokens(n: u64) -> String {
    const UNITS: [(f64, &str); 3] = [(1e9, "mil M"), (1e6, "M"), (1e3, "mil")];
    if n < 10_000 {
        return fmt_int(n);
    }
    let x = n as f64;
    let mut i = UNITS.iter().position(|(d, _)| x >= *d).unwrap_or(2);
    // 999,96 M se redondearía a «1000 M»: se promueve a la unidad siguiente.
    while i > 0 && (x / UNITS[i].0) >= 999.5 {
        i -= 1;
    }
    format!("{} {}", scaled(x / UNITS[i].0), UNITS[i].1)
}

/// Duración: «347 h», «9,2 h», «23 min», «<1 min».
pub fn fmt_dur(ms: u64) -> String {
    if ms >= HOUR_MS as u64 {
        format!("{} h", scaled(ms as f64 / HOUR_MS as f64))
    } else if ms >= 60_000 {
        format!("{} min", ms / 60_000)
    } else if ms > 0 {
        "<1 min".into()
    } else {
        "0 min".into()
    }
}

/// Bytes: «340 MB», «1,2 GB» (base 1024, coma decimal).
pub fn fmt_bytes(b: u64) -> String {
    const MB: f64 = 1_048_576.;
    let x = b as f64;
    if x >= 1024. * MB {
        format!("{} GB", scaled(x / (1024. * MB)))
    } else if x >= MB {
        format!("{} MB", scaled(x / MB))
    } else {
        format!("{} KB", scaled((x / 1024.).max(0.)))
    }
}

/// «98 %».
pub fn fmt_pct(p: f64) -> String {
    format!("{} %", p.round() as i64)
}

/// «+578 %» / «−12 %» (tope ±999, como la referencia).
pub fn fmt_delta(d: i32) -> String {
    if d >= 0 {
        format!("+{d} %")
    } else {
        format!("−{} %", -d)
    }
}

/// Variación porcentual frente al periodo anterior (S121). Sin periodo anterior (0) no hay delta; tope ±999.
pub fn delta_pct(cur: u64, prev: u64) -> Option<i32> {
    if prev == 0 {
        return None;
    }
    let d = (cur as f64 - prev as f64) / prev as f64 * 100.;
    Some(d.round().clamp(-999., 999.) as i32)
}

const MONTHS: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
];
pub const WEEKDAYS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];
/// Etiquetas de una letra del mapa de calor (lunes primero).
pub const WEEKDAY_INITIALS: [&str; 7] = ["L", "M", "X", "J", "V", "S", "D"];

/// Fecha civil (año, mes 1..=12, día) de un día numerado desde 1970-01-01 (algoritmo de Hinnant).
pub fn civil(day: i64) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// «23 oct».
pub fn fmt_day(day: i64) -> String {
    let (_, m, d) = civil(day);
    format!("{d} {}", MONTHS[(m - 1) as usize])
}

/// Día de la semana de un día numerado (0 = lunes). 1970-01-01 fue jueves.
pub fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// «23 oct – hoy» (o «hoy» si el rango es un solo día).
pub fn range_label(first_day: i64, today: i64) -> String {
    if first_day >= today {
        "hoy".into()
    } else {
        format!("{} – hoy", fmt_day(first_day))
    }
}

// ---------------------------------------------------------------------------------------------
// Ventanas
// ---------------------------------------------------------------------------------------------

/// Día local (desde 1970-01-01) de un instante en ms UNIX con desfase `off_min` respecto a UTC.
pub fn local_day(ms: i64, off_min: i64) -> i64 {
    (ms + off_min * 60_000).div_euclid(DAY_MS)
}

/// Inicio (ms UNIX) del día local numerado `day`.
pub fn day_start_ms(day: i64, off_min: i64) -> i64 {
    day * DAY_MS - off_min * 60_000
}

/// Peticiones al helper para un rango: la del periodo y, salvo en «Todo» (S121), la del periodo anterior de igual
/// duración. Las ventanas empiezan en la medianoche local (días naturales, hoy incluido).
pub fn requests(range: Range, now_ms: u64, off_min: i64) -> (UsageReq, Option<UsageReq>) {
    let today = local_day(now_ms as i64, off_min);
    match range.days() {
        None => (
            UsageReq {
                range: range.id().into(),
                since_ms: 0,
                until_ms: 0,
                ..Default::default()
            },
            None,
        ),
        Some(n) => {
            let cur_start = day_start_ms(today - (n - 1), off_min).max(0) as u64;
            let prev_start = day_start_ms(today - (2 * n - 1), off_min).max(0) as u64;
            (
                UsageReq {
                    range: range.id().into(),
                    since_ms: cur_start,
                    until_ms: 0,
                    ..Default::default()
                },
                Some(UsageReq {
                    range: range.id().into(),
                    since_ms: prev_start,
                    until_ms: cur_start,
                    ..Default::default()
                }),
            )
        }
    }
}

/// Días locales `[lo, hi]` a los que se recortan los agregados (las horas parciales del borde se descartan).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub lo: i64,
    pub hi: i64,
}

impl Span {
    /// Periodo actual de `range` (en «Todo» el inicio es la primera hora con datos; lo fija `summarize`).
    pub fn current(range: Range, today: i64) -> Span {
        Span {
            lo: range.days().map_or(i64::MIN, |n| today - (n - 1)),
            hi: today,
        }
    }
    /// Periodo anterior de igual duración (`None` en «Todo»).
    pub fn previous(range: Range, today: i64) -> Option<Span> {
        range.days().map(|n| Span {
            lo: today - (2 * n - 1),
            hi: today - n,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Resumen
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    /// Entrada total (S121): input + cache_creation + cache_read.
    pub input: u64,
    pub cache_read: u64,
    pub output: u64,
    pub turns: u64,
    pub tasks: u32,
    /// Suma del tiempo activo de cada sesión/subagente (S120): la cifra grande del KPI.
    pub agent_ms: u64,
    /// Tiempo real con algún agente activo y concurrencia máxima. `None` con un filtro de agente en una vista con varios
    /// agentes (el helper solo los calcula en conjunto).
    pub wall_ms: Option<u64>,
    pub max_conc: Option<u32>,
    /// `tasks`/`agent_ms` salen de la lista de sesiones, que el helper trunca (2000): cifra aproximada.
    pub approx: bool,
}

impl Totals {
    /// «% desde caché» = cache_read / entrada total (S121).
    pub fn cache_pct(&self) -> Option<f64> {
        (self.input > 0).then(|| self.cache_read as f64 / self.input as f64 * 100.)
    }
    pub fn out_per_turn(&self) -> Option<u64> {
        (self.turns > 0).then(|| self.output / self.turns)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Day {
    pub day: i64,
    pub input: u64,
    pub output: u64,
    pub turns: u64,
    pub agent_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRow {
    pub model: String,
    pub label: String,
    pub provider: Provider,
    pub input: u64,
    pub output: u64,
    pub turns: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRow {
    pub id: String,
    pub name: String,
    pub input: u64,
    pub output: u64,
    pub turns: u64,
    pub active_ms: Option<u64>,
    /// Detectado (su carpeta existe) pero sin cifras: se muestra atenuado con «—».
    pub detected_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub totals: Totals,
    /// Un elemento por día local del rango, el último = hoy.
    pub days: Vec<Day>,
    /// Turnos por día de la semana (0 = lunes) × hora local.
    pub heat: [[u64; 24]; 7],
    /// Modelos ordenados por entrada (con el filtro de agente aplicado).
    pub models: Vec<ModelRow>,
    /// Entrada por proveedor, mayor primero.
    pub providers: Vec<(Provider, u64)>,
    /// Agentes SIN filtrar (para poder cambiar de uno a otro), mayor entrada primero.
    pub agents: Vec<AgentRow>,
    pub first_day: i64,
    pub today: i64,
    /// Días del rango con al menos un turno.
    pub active_days: u32,
    /// Celda más activa (día de la semana, hora).
    pub peak: Option<(usize, usize)>,
}

impl Summary {
    pub fn is_empty(&self) -> bool {
        self.totals.turns == 0 && self.totals.input == 0 && self.totals.output == 0
    }
    /// Primeros `n` modelos y, si hay más, una fila agregada «N más».
    pub fn models_top(&self, n: usize) -> (Vec<ModelRow>, Option<ModelRow>) {
        if self.models.len() <= n {
            return (self.models.clone(), None);
        }
        let rest = &self.models[n..];
        let more = ModelRow {
            model: String::new(),
            label: format!("{} más", rest.len()),
            provider: Provider::Other,
            input: rest.iter().map(|m| m.input).sum(),
            output: rest.iter().map(|m| m.output).sum(),
            turns: rest.iter().map(|m| m.turns).sum(),
        };
        (self.models[..n].to_vec(), Some(more))
    }
    pub fn max_day_tokens(&self) -> (u64, u64) {
        (
            self.days.iter().map(|d| d.input).max().unwrap_or(0),
            self.days.iter().map(|d| d.output).max().unwrap_or(0),
        )
    }
    pub fn heat_max(&self) -> u64 {
        self.heat.iter().flatten().copied().max().unwrap_or(0)
    }
    /// «sáb 18 h».
    pub fn peak_label(&self) -> Option<String> {
        self.peak.map(|(d, h)| format!("{} {h} h", WEEKDAYS[d]))
    }
}

/// Nivel 0..=4 de una celda del mapa de calor respecto al máximo (raíz cuadrada: reparte mejor un histórico con picos).
pub fn heat_level(v: u64, max: u64) -> usize {
    if v == 0 || max == 0 {
        return 0;
    }
    let r = (v as f64 / max as f64).sqrt();
    1 + ((r * 4.).floor() as usize).min(3)
}

fn in_span(day: i64, s: Span) -> bool {
    day >= s.lo && day <= s.hi
}

fn bucket_day(h: u32, off_min: i64) -> i64 {
    local_day(i64::from(h) * HOUR_MS, off_min)
}

/// Resume `data` para el periodo `span`, con `filter` = agente elegido (`None` = todos). `off_min` = desfase local.
pub fn summarize(data: &UsageData, filter: Option<&str>, span: Span, off_min: i64) -> Summary {
    let today = span.hi;
    // «Todo»: el rango empieza en el primer día con datos.
    let mut span = span;
    if span.lo == i64::MIN {
        span.lo = data
            .buckets
            .iter()
            .map(|b| bucket_day(b.h, off_min))
            .filter(|d| *d <= span.hi)
            .min()
            .unwrap_or(span.hi);
    }
    span.lo = span.lo.max(span.hi - MAX_DAYS + 1);
    let n_days = (span.hi - span.lo + 1).max(1) as usize;
    let mut s = Summary {
        first_day: span.lo,
        today,
        days: (0..n_days as i64)
            .map(|i| Day {
                day: span.lo + i,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };

    // Agentes presentes (sin filtro) y sus cifras.
    let mut agents: Vec<AgentRow> = vec![];
    let mut models: Vec<ModelRow> = vec![];
    for b in data
        .buckets
        .iter()
        .filter(|b| in_span(bucket_day(b.h, off_min), span))
    {
        let input = b.input + b.cache_create + b.cache_read;
        let a = match agents.iter_mut().find(|a| a.id == b.agent) {
            Some(a) => a,
            None => {
                agents.push(AgentRow {
                    id: b.agent.clone(),
                    name: agent_name(&b.agent),
                    input: 0,
                    output: 0,
                    turns: 0,
                    active_ms: None,
                    detected_only: false,
                });
                agents.last_mut().unwrap()
            }
        };
        a.input += input;
        a.output += b.output;
        a.turns += b.turns;
        if filter.is_some_and(|f| f != b.agent) {
            continue;
        }
        let day = bucket_day(b.h, off_min);
        let d = &mut s.days[(day - span.lo) as usize];
        d.input += input;
        d.output += b.output;
        d.turns += b.turns;
        s.totals.input += input;
        s.totals.cache_read += b.cache_read;
        s.totals.output += b.output;
        s.totals.turns += b.turns;
        let local_ms = i64::from(b.h) * HOUR_MS + off_min * 60_000;
        let hour = (local_ms.rem_euclid(DAY_MS) / HOUR_MS) as usize;
        s.heat[weekday(day)][hour] += b.turns;
        match models.iter_mut().find(|m| m.model == b.model) {
            Some(m) => {
                m.input += input;
                m.output += b.output;
                m.turns += b.turns;
            }
            None => models.push(ModelRow {
                label: model_label(&b.model),
                provider: provider_of(&b.model),
                model: b.model.clone(),
                input,
                output: b.output,
                turns: b.turns,
            }),
        }
    }
    for id in &data.detected {
        if !agents.iter().any(|a| &a.id == id) {
            agents.push(AgentRow {
                id: id.clone(),
                name: agent_name(id),
                input: 0,
                output: 0,
                turns: 0,
                active_ms: None,
                detected_only: true,
            });
        }
    }
    // Un solo agente con datos: el filtro equivale a «todos» y se usan los totales completos del helper (incluyen
    // sesiones sin turnos con usage y la concurrencia real).
    let with_data = agents.iter().filter(|a| !a.detected_only).count();
    let whole = filter.is_none()
        || (with_data <= 1
            && agents
                .iter()
                .filter(|a| !a.detected_only)
                .all(|a| Some(a.id.as_str()) == filter));
    let by_agent = |id: &str| {
        data.sessions
            .iter()
            .filter(move |x| x.agent == id)
            .collect::<Vec<_>>()
    };

    // Tiempo activo por día (S120): `active` es agnóstico del agente; con un filtro entre varios agentes se reparte la serie
    // por turnos (la cifra total sí sale de las sesiones del agente).
    for a in data
        .active
        .iter()
        .filter(|a| in_span(bucket_day(a.h, off_min), span))
    {
        s.days[(bucket_day(a.h, off_min) - span.lo) as usize].agent_ms += a.ms;
    }
    if whole {
        s.totals.tasks = data.tasks;
        s.totals.agent_ms = data.agent_ms; // el helper ya lo calculó para la ventana pedida (días naturales)
        s.totals.wall_ms = Some(data.wall_ms);
        s.totals.max_conc = Some(data.max_concurrency);
    } else if let Some(f) = filter {
        s.totals.tasks = by_agent(f).len() as u32;
        s.totals.agent_ms = by_agent(f).iter().map(|x| x.active_ms).sum();
        s.totals.approx = data.sessions_truncated;
        let all_turns: u64 = agents.iter().map(|a| a.turns).sum();
        let mine: u64 = agents.iter().filter(|a| a.id == f).map(|a| a.turns).sum();
        if all_turns > 0 {
            for d in &mut s.days {
                d.agent_ms = (d.agent_ms as f64 * mine as f64 / all_turns as f64).round() as u64;
            }
        }
    }
    // Tiempo por agente para la tabla.
    for a in &mut agents {
        a.active_ms = if a.detected_only {
            None
        } else if with_data <= 1 {
            Some(data.agent_ms)
        } else {
            Some(by_agent(&a.id).iter().map(|x| x.active_ms).sum())
        };
    }
    agents.sort_by(|a, b| {
        b.input
            .cmp(&a.input)
            .then(b.turns.cmp(&a.turns))
            .then_with(|| a.id.cmp(&b.id))
    });
    models.sort_by(|a, b| {
        b.input
            .cmp(&a.input)
            .then(b.output.cmp(&a.output))
            .then_with(|| a.model.cmp(&b.model))
    });
    for p in [
        Provider::Anthropic,
        Provider::Google,
        Provider::OpenAi,
        Provider::Other,
    ] {
        let v: u64 = models
            .iter()
            .filter(|m| m.provider == p)
            .map(|m| m.input)
            .sum();
        if v > 0 {
            s.providers.push((p, v));
        }
    }
    s.providers.sort_by_key(|(_, v)| std::cmp::Reverse(*v));
    s.active_days = s.days.iter().filter(|d| d.turns > 0).count() as u32;
    let mut best = 0;
    for (wd, row) in s.heat.iter().enumerate() {
        for (h, v) in row.iter().enumerate() {
            if *v > best {
                best = *v;
                s.peak = Some((wd, h));
            }
        }
    }
    s.agents = agents;
    s.models = models;
    s
}

/// Clic en un agente de la tabla: lo elige; un segundo clic sobre el mismo (o `None` con Esc) lo limpia. Otro agente lo sustituye.
pub fn toggle_filter(cur: Option<&str>, clicked: &str) -> Option<String> {
    (cur != Some(clicked)).then(|| clicked.to_string())
}

/// Deltas de las 4 tarjetas frente al periodo anterior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Deltas {
    pub input: Option<i32>,
    pub output: Option<i32>,
    pub tasks: Option<i32>,
    pub agent: Option<i32>,
    /// El periodo anterior no está cubierto por los datos (Claude Code borra transcripts antiguos): sin porcentaje.
    pub unavailable: bool,
}

/// Fracción mínima de días con actividad del periodo anterior para que su comparación tenga sentido.
const PREV_MIN_COVERAGE: f64 = 0.2;

/// ¿El periodo anterior `prev` (ya resumido sobre su ventana) tiene datos suficientes (≥ 20 % de días con actividad)?
pub fn prev_covered(prev: &Summary) -> bool {
    let n = prev.days.len().max(1) as f64;
    f64::from(prev.active_days) / n >= PREV_MIN_COVERAGE
}

/// Deltas frente a un periodo anterior resumido: sin cobertura → `unavailable` y ningún porcentaje.
pub fn deltas_for(cur: &Totals, prev: &Summary) -> Deltas {
    if prev_covered(prev) {
        deltas(cur, &prev.totals)
    } else {
        Deltas {
            unavailable: true,
            ..Deltas::default()
        }
    }
}

pub fn deltas(cur: &Totals, prev: &Totals) -> Deltas {
    Deltas {
        input: delta_pct(cur.input, prev.input),
        output: delta_pct(cur.output, prev.output),
        tasks: delta_pct(u64::from(cur.tasks), u64::from(prev.tasks)),
        agent: delta_pct(cur.agent_ms, prev.agent_ms),
        unavailable: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_proto::{UsageActive, UsageBucket, UsageSession};

    /// 2026-11-20 (viernes) 12:00 UTC.
    fn now() -> u64 {
        (local_day_of(2026, 11, 20) * DAY_MS + 12 * HOUR_MS) as u64
    }
    fn local_day_of(y: i64, m: u32, d: u32) -> i64 {
        // inverso de `civil` por búsqueda: el algoritmo de Hinnant hacia atrás
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
        let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }
    fn h(day: i64, hour: i64) -> u32 {
        (day * 24 + hour) as u32
    }
    #[allow(clippy::too_many_arguments)]
    fn bucket(
        hh: u32,
        agent: &str,
        model: &str,
        input: u64,
        output: u64,
        cc: u64,
        cr: u64,
        turns: u64,
    ) -> UsageBucket {
        UsageBucket {
            h: hh,
            agent: agent.into(),
            model: model.into(),
            input,
            output,
            cache_create: cc,
            cache_read: cr,
            turns,
        }
    }
    fn fixture() -> UsageData {
        let d = local_day_of(2026, 11, 20);
        UsageData {
            buckets: vec![
                bucket(h(d, 12), "claude", "claude-opus-5-5", 100, 50, 200, 700, 4),
                bucket(h(d, 13), "claude", "claude-opus-5-5", 10, 5, 0, 90, 1),
                bucket(h(d - 1, 18), "claude", "claude-fable-5-2", 40, 20, 0, 0, 2),
                bucket(h(d - 1, 18), "codex", "gpt-6-2-astra", 300, 80, 0, 0, 3),
                bucket(h(d - 2, 2), "claude", "<unknown>", 5, 1, 0, 0, 1),
                bucket(h(d - 40, 9), "claude", "claude-opus-5-5", 999, 999, 0, 0, 9),
            ],
            active: vec![
                UsageActive {
                    h: h(d, 12),
                    ms: 600_000,
                },
                UsageActive {
                    h: h(d - 1, 18),
                    ms: 300_000,
                },
            ],
            sessions: vec![
                UsageSession {
                    id: "a".into(),
                    agent: "claude".into(),
                    active_ms: 700_000,
                    turns: 7,
                    ..Default::default()
                },
                UsageSession {
                    id: "b".into(),
                    agent: "codex".into(),
                    active_ms: 200_000,
                    turns: 3,
                    ..Default::default()
                },
            ],
            tasks: 2,
            turns: 14,
            agent_ms: 900_000,
            wall_ms: 700_000,
            max_concurrency: 2,
            ..Default::default()
        }
    }

    #[test]
    fn formato_de_numeros_en_espanol() {
        assert_eq!(fmt_int(1110), "1.110");
        assert_eq!(fmt_int(999), "999");
        assert_eq!(fmt_int(1_234_567), "1.234.567");
        assert_eq!(fmt_tokens(11_600_000_000), "11,6 mil M");
        assert_eq!(fmt_tokens(61_300_000), "61,3 M");
        assert_eq!(fmt_tokens(22_900), "22,9 mil");
        assert_eq!(fmt_tokens(1110), "1.110");
        assert_eq!(fmt_tokens(447_000_000), "447 M");
        assert_eq!(fmt_tokens(10_000_000_000), "10 mil M");
        assert_eq!(fmt_tokens(0), "0");
        assert_eq!(fmt_tokens(5_900_000), "5,9 M");
        // el redondeo no produce «1000 M»
        assert_eq!(fmt_tokens(999_960_000), "1 mil M");
        assert_eq!(fmt_tokens(999_960), "1 M");
        assert_eq!(fmt_dur(347 * HOUR_MS as u64), "347 h");
        assert_eq!(fmt_dur(33_120_000), "9,2 h");
        assert_eq!(fmt_dur(23 * 60_000), "23 min");
        assert_eq!(fmt_dur(1_000), "<1 min");
        assert_eq!(fmt_pct(97.6), "98 %");
        assert_eq!(fmt_bytes(1_288_490_189), "1,2 GB");
        assert_eq!(fmt_bytes(356_515_840), "340 MB");
        assert_eq!(fmt_bytes(2048), "2 KB");
        assert_eq!(fmt_delta(578), "+578 %");
        assert_eq!(fmt_delta(-12), "−12 %");
    }

    #[test]
    fn delta_con_periodo_anterior_vacio_o_tope() {
        assert_eq!(delta_pct(10, 0), None);
        assert_eq!(delta_pct(150, 100), Some(50));
        assert_eq!(delta_pct(50, 100), Some(-50));
        assert_eq!(delta_pct(1_000_000, 1), Some(999));
        assert_eq!(delta_pct(0, 100), Some(-100));
    }

    #[test]
    fn fechas_y_dias_de_la_semana() {
        let d = local_day_of(2026, 11, 20);
        assert_eq!(civil(d), (2026, 11, 20));
        assert_eq!(weekday(d), 4, "2026-11-20 es viernes");
        assert_eq!(weekday(0), 3, "1970-01-01 fue jueves");
        assert_eq!(fmt_day(local_day_of(2026, 10, 23)), "23 oct");
        assert_eq!(range_label(local_day_of(2026, 10, 23), d), "23 oct – hoy");
        assert_eq!(range_label(d, d), "hoy");
        assert_eq!(civil(local_day_of(2024, 2, 29)), (2024, 2, 29));
    }

    #[test]
    fn proveedor_por_prefijo_y_etiqueta_de_modelo() {
        assert_eq!(provider_of("claude-opus-5-5"), Provider::Anthropic);
        assert_eq!(provider_of("gemini-4-argon-high"), Provider::Google);
        assert_eq!(provider_of("models/gemini-3"), Provider::Google);
        assert_eq!(provider_of("gpt-6.2-astra"), Provider::OpenAi);
        assert_eq!(provider_of("o3-mini"), Provider::OpenAi);
        assert_eq!(provider_of("opus-x"), Provider::Other);
        assert_eq!(provider_of("grok-4.7-build"), Provider::Other);
        assert_eq!(provider_of(""), Provider::Other);
        assert_eq!(model_label("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_label("claude-haiku-4-5-20251001"), "Haiku 4.5");
        assert_eq!(model_label("claude-3-5-sonnet-20241022"), "Sonnet 3.5");
        assert_eq!(model_label("gpt-6.2-astra"), "gpt-6.2-astra");
        assert_eq!(agent_name("claude"), "Claude Code");
        assert_eq!(agent_name("opencode"), "Opencode");
    }

    #[test]
    fn ventanas_de_peticion_alineadas_a_la_medianoche_local() {
        let off = -180; // UTC-3
        let (cur, prev) = requests(Range::D7, now(), off);
        let today = local_day(now() as i64, off);
        assert_eq!(cur.since_ms as i64, day_start_ms(today - 6, off));
        assert_eq!(cur.until_ms, 0);
        let prev = prev.unwrap();
        assert_eq!(prev.until_ms, cur.since_ms);
        assert_eq!(prev.since_ms as i64, day_start_ms(today - 13, off));
        assert_eq!((cur.since_ms as i64 - prev.since_ms as i64), 7 * DAY_MS);
        // medianoche local = 03:00 UTC
        assert_eq!(cur.since_ms as i64 % DAY_MS, 3 * HOUR_MS);
        let (all, none) = requests(Range::All, now(), off);
        assert_eq!((all.since_ms, all.range.as_str()), (0, "all"));
        assert!(none.is_none(), "con «Todo» no hay delta");
        assert_eq!(Range::parse("90d"), Some(Range::D90));
        assert_eq!(Range::parse("x"), None);
        assert_eq!(Tab::parse("work"), Some(Tab::Work));
    }

    #[test]
    fn kpis_del_fixture_coinciden_con_el_calculo_esperado() {
        let off = 0;
        let today = local_day(now() as i64, off);
        let s = summarize(&fixture(), None, Span::current(Range::D30, today), off);
        // el bucket de hace 40 días queda fuera de los 30 días
        assert_eq!(s.totals.input, (100 + 200 + 700) + (10 + 90) + 40 + 300 + 5);
        assert_eq!(s.totals.cache_read, 790);
        assert_eq!(s.totals.output, 50 + 5 + 20 + 80 + 1);
        assert_eq!(s.totals.turns, 4 + 1 + 2 + 3 + 1);
        assert_eq!((s.totals.tasks, s.totals.agent_ms), (2, 900_000));
        assert_eq!(
            (s.totals.wall_ms, s.totals.max_conc),
            (Some(700_000), Some(2))
        );
        assert!((s.totals.cache_pct().unwrap() - 790. / 1445. * 100.).abs() < 1e-9);
        assert_eq!(s.totals.out_per_turn(), Some(156 / 11));
        assert_eq!(s.days.len(), 30);
        assert_eq!(s.days.last().unwrap().day, today);
        let hoy = s.days.last().unwrap();
        assert_eq!(
            (hoy.input, hoy.output, hoy.turns, hoy.agent_ms),
            (1100, 55, 5, 600_000)
        );
        let ayer = &s.days[28];
        assert_eq!((ayer.input, ayer.output, ayer.turns), (340, 100, 5));
        assert_eq!(s.active_days, 3);
        assert_eq!(s.first_day, today - 29);
    }

    #[test]
    fn agregacion_por_hora_y_dia_de_la_semana_con_zona_horaria() {
        let today = local_day_of(2026, 11, 20);
        // UTC: viernes 12 h tiene 4 turnos, viernes 13 h 1; jueves 18 h: 5; miércoles 2 h: 1
        let s = summarize(&fixture(), None, Span::current(Range::D30, today), 0);
        assert_eq!(s.heat[4][12], 4);
        assert_eq!(s.heat[4][13], 1);
        assert_eq!(s.heat[3][18], 5);
        assert_eq!(s.heat[2][2], 1);
        assert_eq!(s.peak, Some((3, 18)));
        assert_eq!(s.peak_label().as_deref(), Some("jue 18 h"));
        assert_eq!(s.heat.iter().flatten().sum::<u64>(), s.totals.turns);
        // UTC-3: el miércoles 02:00 UTC es martes 23:00 local; el viernes 12 h UTC, 09 h local
        let s = summarize(&fixture(), None, Span::current(Range::D30, today), -180);
        assert_eq!(s.heat[1][23], 1);
        assert_eq!(s.heat[4][9], 4);
        assert_eq!(s.heat.iter().flatten().sum::<u64>(), s.totals.turns);
        // UTC+9: el jueves 18 h UTC es viernes 03 h local (otro día de la semana y otra hora)
        let s = summarize(&fixture(), None, Span::current(Range::D30, today), 540);
        assert_eq!(s.heat[4][21], 4);
        assert_eq!(s.heat[4][3], 5);
    }

    #[test]
    fn heat_level_cubre_0_a_4_y_es_monotono() {
        assert_eq!(heat_level(0, 10), 0);
        assert_eq!(heat_level(5, 0), 0);
        assert_eq!(heat_level(1, 1000), 1);
        assert_eq!(heat_level(1000, 1000), 4);
        let mut prev = 0;
        for v in 0..=100 {
            let l = heat_level(v, 100);
            assert!(l >= prev && l <= 4);
            prev = l;
        }
    }

    #[test]
    fn modelos_proveedores_y_fila_de_mas() {
        let today = local_day_of(2026, 11, 20);
        let s = summarize(&fixture(), None, Span::current(Range::D30, today), 0);
        assert_eq!(s.models[0].label, "Opus 5.5");
        assert_eq!(s.models[0].input, 1100);
        assert_eq!(
            s.models
                .iter()
                .map(|m| m.provider)
                .filter(|p| *p == Provider::Other)
                .count(),
            1,
            "el modelo desconocido va a «Otros»"
        );
        let prov = |p: Provider| s.providers.iter().find(|x| x.0 == p).map(|x| x.1);
        assert_eq!(prov(Provider::Anthropic), Some(1100 + 40), "opus + fable");
        assert_eq!(
            (
                prov(Provider::OpenAi),
                prov(Provider::Other),
                prov(Provider::Google)
            ),
            (Some(300), Some(5), None)
        );
        assert_eq!(s.providers[0].0, Provider::Anthropic, "mayor primero");
        let (top, more) = s.models_top(2);
        assert_eq!(top.len(), 2);
        let more = more.unwrap();
        assert_eq!(more.label, format!("{} más", s.models.len() - 2));
        assert_eq!(
            more.input,
            s.models[2..].iter().map(|m| m.input).sum::<u64>()
        );
        assert!(s.models_top(10).1.is_none());
    }

    #[test]
    fn filtro_por_agente_acota_kpis_graficos_y_tablas_pero_no_la_lista_de_agentes() {
        let today = local_day_of(2026, 11, 20);
        let span = Span::current(Range::D30, today);
        let all = summarize(&fixture(), None, span, 0);
        let c = summarize(&fixture(), Some("codex"), span, 0);
        assert_eq!(
            (c.totals.input, c.totals.output, c.totals.turns),
            (300, 80, 3)
        );
        assert_eq!((c.totals.tasks, c.totals.agent_ms), (1, 200_000));
        assert_eq!(
            (c.totals.wall_ms, c.totals.max_conc),
            (None, None),
            "el helper no da wall/concurrencia por agente"
        );
        assert_eq!(c.models.len(), 1);
        assert_eq!(c.models[0].label, "gpt-6-2-astra");
        assert_eq!(c.days[28].input, 300);
        assert_eq!(c.days.last().unwrap().input, 0);
        assert_eq!(c.heat[3][18], 3);
        // la tabla de agentes no cambia con el filtro y está ordenada por entrada
        assert_eq!(c.agents, all.agents);
        assert_eq!(
            all.agents.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["claude", "codex"]
        );
        assert_eq!(all.agents[1].active_ms, Some(200_000));
        let cl = summarize(&fixture(), Some("claude"), span, 0);
        assert_eq!(cl.totals.tasks, 1);
        assert_eq!(cl.totals.agent_ms, 700_000);
        assert_eq!(cl.totals.input + c.totals.input, all.totals.input);
    }

    #[test]
    fn clic_en_agente_filtra_segundo_clic_limpia_y_otro_agente_sustituye() {
        let f = toggle_filter(None, "claude");
        assert_eq!(f.as_deref(), Some("claude"));
        assert_eq!(
            toggle_filter(f.as_deref(), "claude"),
            None,
            "segundo clic limpia"
        );
        assert_eq!(
            toggle_filter(f.as_deref(), "codex").as_deref(),
            Some("codex")
        );
    }

    #[test]
    fn un_solo_agente_con_filtro_usa_los_totales_completos() {
        let mut d = fixture();
        d.buckets.retain(|b| b.agent == "claude");
        d.sessions.retain(|s| s.agent == "claude");
        let today = local_day_of(2026, 11, 20);
        let s = summarize(&d, Some("claude"), Span::current(Range::D30, today), 0);
        assert_eq!(s.totals.tasks, 2);
        assert_eq!(s.totals.wall_ms, Some(700_000));
        assert_eq!(s.agents[0].active_ms, Some(900_000));
    }

    #[test]
    fn agentes_detectados_sin_datos_aparecen_atenuados_y_sin_codex_gemini_no_hay_errores() {
        let mut d = fixture();
        d.buckets.retain(|b| b.agent == "claude");
        d.detected = vec!["gemini".into(), "claude".into()];
        let today = local_day_of(2026, 11, 20);
        let s = summarize(&d, None, Span::current(Range::D30, today), 0);
        assert_eq!(s.agents.len(), 2);
        let g = s.agents.iter().find(|a| a.id == "gemini").unwrap();
        assert!(g.detected_only && g.active_ms.is_none() && g.input == 0);
        // sin datos en absoluto
        let e = summarize(
            &UsageData::default(),
            None,
            Span::current(Range::D7, today),
            0,
        );
        assert!(e.is_empty() && e.agents.is_empty() && e.models.is_empty() && e.peak.is_none());
        assert_eq!(e.days.len(), 7);
        assert_eq!(e.heat_max(), 0);
    }

    #[test]
    fn todo_empieza_en_el_primer_dia_con_datos_y_deltas_entre_periodos() {
        let today = local_day_of(2026, 11, 20);
        let all = summarize(&fixture(), None, Span::current(Range::All, today), 0);
        assert_eq!(all.first_day, today - 40);
        assert_eq!(all.days.len(), 41);
        assert_eq!(all.totals.turns, 4 + 1 + 2 + 3 + 1 + 9);
        assert_eq!(
            range_label(all.first_day, today),
            format!("{} – hoy", fmt_day(today - 40))
        );
        // delta frente al periodo anterior de 7 días: el bucket de hace 40 días cae en otro rango
        let cur = summarize(&fixture(), None, Span::current(Range::D7, today), 0).totals;
        let prev_span = Span::previous(Range::D7, today).unwrap();
        assert_eq!((prev_span.lo, prev_span.hi), (today - 13, today - 7));
        let prev_d = UsageData {
            buckets: vec![bucket(
                h(today - 10, 5),
                "claude",
                "claude-opus-5-5",
                400,
                100,
                0,
                0,
                1,
            )],
            tasks: 1,
            agent_ms: 300_000,
            ..Default::default()
        };
        let prev = summarize(&prev_d, None, prev_span, 0).totals;
        let dl = deltas(&cur, &prev);
        assert_eq!(dl.input, delta_pct(cur.input, 400));
        assert_eq!(dl.tasks, Some(100));
        assert_eq!(dl.agent, Some(200));
        assert!(Span::previous(Range::All, today).is_none());
        // periodo anterior vacío: sin delta
        assert_eq!(deltas(&cur, &Totals::default()), Deltas::default());
    }

    #[test]
    fn periodo_anterior_sin_cobertura_no_muestra_porcentaje() {
        let today = local_day_of(2026, 11, 20);
        let cur = summarize(&fixture(), None, Span::current(Range::D30, today), 0).totals;
        let span = Span::previous(Range::D30, today).unwrap();
        // un solo día con actividad de 30 (3 %): +999 % engañoso -> sin porcentaje
        let one = UsageData {
            buckets: vec![bucket(
                h(span.hi, 5),
                "claude",
                "claude-opus-5-5",
                1,
                1,
                0,
                0,
                1,
            )],
            tasks: 1,
            ..Default::default()
        };
        let p = summarize(&one, None, span, 0);
        assert!(!prev_covered(&p));
        let d = deltas_for(&cur, &p);
        assert!(
            d.unavailable
                && d.input.is_none()
                && d.output.is_none()
                && d.tasks.is_none()
                && d.agent.is_none()
        );
        // sin ningún dato: igual
        assert!(deltas_for(&cur, &summarize(&UsageData::default(), None, span, 0)).unavailable);
        // 6 de 30 días con actividad (20 %): se compara
        let six = UsageData {
            buckets: (0..6)
                .map(|i| {
                    bucket(
                        h(span.hi - i, 5),
                        "claude",
                        "claude-opus-5-5",
                        100,
                        10,
                        0,
                        0,
                        1,
                    )
                })
                .collect(),
            tasks: 6,
            agent_ms: 60_000,
            ..Default::default()
        };
        let p = summarize(&six, None, span, 0);
        assert!(prev_covered(&p));
        let d = deltas_for(&cur, &p);
        assert!(!d.unavailable && d.input.is_some());
    }

    #[test]
    fn datos_corruptos_no_desbordan() {
        // hora absurda (año 9999) y h = u32::MAX caen fuera del rango sin pánico; un rango «Todo» no crece sin límite
        let today = local_day_of(2026, 11, 20);
        let mut d = fixture();
        d.buckets
            .push(bucket(u32::MAX, "claude", "m", u64::MAX / 4, 1, 0, 0, 1));
        d.buckets.push(bucket(0, "claude", "m", 1, 1, 0, 0, 1));
        let s = summarize(&d, None, Span::current(Range::All, today), 0);
        assert!(s.days.len() as i64 <= MAX_DAYS);
        assert!(s.totals.turns >= 1);
    }
}
