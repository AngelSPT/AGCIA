//! FR-118/120. Las pruebas de corte abren un segundo lector sin flush ni cierre del primero.
use super::tests::{snapshot, sv, turn};
use super::*;
use crate::panel::{ProjectRoot, SessionBook};
use std::fs;

fn disk(dir: &Path) -> Vec<u8> {
    fs::read(dir.join(FILE)).unwrap()
}

fn delivery(dir: &Path) -> String {
    let v: serde_json::Value = serde_json::from_slice(&disk(dir)).unwrap();
    v["sessions"]["s"]["delivery"].as_str().unwrap().into()
}

#[test]
fn reinicio_con_reserva_o_con_escritura_confirmada_no_reenvia() {
    for immediate in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let store = QueueStore::open(dir);
        let view = sv("s", AgentId::Codex, SessionState::Done, false);
        let snap = snapshot(&view);
        let d = if immediate {
            store.begin_immediate("s", "uno").unwrap()
        } else {
            store.enqueue("s", "uno").unwrap();
            assert_eq!(delivery(dir), "pending");
            store.try_on_snapshot(&snap, true).unwrap().pop().unwrap()
        };
        assert_eq!(delivery(dir), "unconfirmed");
        store.enqueue("s", "dos").unwrap();
        let check = || {
            let reopened = QueueStore::open(dir);
            let q = reopened.queue("s").unwrap();
            assert!(q.paused && q.unconfirmed() && !q.in_flight && !q.delivered());
            assert_eq!(q.len(), 2);
            assert_eq!(q.items[0], d.item);
            assert_eq!(q.items[1].text, "dos");
            assert_eq!(reopened.set_paused("s", false), Err(QueueError::Busy));
            assert!(!reopened.resume_all().unwrap());
            assert!(reopened.try_on_snapshot(&snap, true).unwrap().is_empty());
            assert!(!reopened.remove_item("s", d.item.id).unwrap());
            assert_eq!(
                reopened.edit_item("s", d.item.id, "otro"),
                Err(QueueError::Busy)
            );
            assert!(!reopened.move_item("s", 1, 0).unwrap());
        };
        check();
        store.confirm_dispatch("s", d.item.id, &view).unwrap();
        assert!(store.queue("s").unwrap().delivered());
        assert_eq!(delivery(dir), "confirmed");
        check();
        let reopened = QueueStore::open(dir);
        reopened.review("s", d.item.id, true).unwrap();
        assert!(reopened.is_paused("s"));
        assert_eq!(reopened.queue("s").unwrap().items[0].text, "dos");
        assert_eq!(
            reopened.review("s", d.item.id, true),
            Err(QueueError::NotFound)
        );
        reopened.set_paused("s", false).unwrap();
        let second = reopened.try_on_snapshot(&snap, true).unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].item.text, "dos");
    }
}

#[test]
fn antes_de_escribir_vuelve_a_pendiente_y_tras_fallo_parcial_exige_revision() {
    let dir = tempfile::tempdir().unwrap();
    let store = QueueStore::open(dir.path());
    let d = store.begin_immediate("s", "uno").unwrap();
    store.enqueue("s", "dos").unwrap();
    assert!(store.abort_dispatch("s", d.item).unwrap());
    assert_eq!(delivery(dir.path()), "pending");
    let store = QueueStore::open(dir.path());
    let q = store.queue("s").unwrap();
    assert!(q.paused && !q.unconfirmed() && !q.in_flight);
    assert_eq!(q.items[0].text, "uno");
    assert_eq!(q.items[1].text, "dos");
    assert!(store.set_paused("s", false).unwrap());
    let retry = store.on_state("s", SessionState::Done, false).unwrap();
    store.uncertain_dispatch("s", retry.item.id).unwrap();
    assert_eq!(delivery(dir.path()), "unconfirmed");
    let store = QueueStore::open(dir.path());
    assert!(store.queue("s").unwrap().unconfirmed());
    store.review("s", retry.item.id, false).unwrap();
    assert_eq!(delivery(dir.path()), "pending");
    let q = store.queue("s").unwrap();
    assert_eq!(q.len(), 2);
    assert_eq!(q.items[0].text, "uno");
    assert_ne!(q.items[0].id, retry.item.id);
    assert!(q.paused && !q.in_flight);
}

#[test]
fn error_de_disco_no_despacha_ni_pierde_mutaciones_anteriores() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let store = QueueStore::open(dir);
    let first = store.enqueue("s", "uno").unwrap();
    let saved = disk(dir);
    let view = sv("s", AgentId::Claude, SessionState::Done, false);
    let snap = snapshot(&view);
    // Corte reproducible aun como root: el temporal ahora es una carpeta.
    let tmp = dir.join(format!("{FILE}.tmp"));
    fs::create_dir(&tmp).unwrap();
    assert_eq!(
        store.begin_immediate("otro", "nuevo"),
        Err(QueueError::Persistence)
    );
    assert!(store.queue("otro").is_none());
    assert_eq!(
        store.edit_item("s", first, "cambio"),
        Err(QueueError::Persistence)
    );
    assert_eq!(store.reassign("s", "otro"), Err(QueueError::Persistence));
    assert_eq!(
        store.try_on_snapshot(&snap, true),
        Err(QueueError::Persistence)
    );
    let q = store.queue("s").unwrap();
    assert!(q.paused && !q.in_flight && !q.unconfirmed());
    assert_eq!(q.items[0].text, "uno");
    assert_eq!(disk(dir), saved);

    fs::remove_dir(&tmp).unwrap();
    store.set_paused("s", false).unwrap();
    let d = store.try_on_snapshot(&snap, true).unwrap().pop().unwrap();
    fs::create_dir(&tmp).unwrap();
    assert_eq!(
        store.confirm_dispatch("s", d.item.id, &view),
        Err(QueueError::Persistence)
    );
    for book in [store.snapshot(), QueueStore::open(dir).snapshot()] {
        let q = book.queue("s").unwrap();
        assert!(q.paused && q.unconfirmed());
        assert_eq!(q.items[0], d.item);
    }
    assert_eq!(
        store.review("s", d.item.id, true),
        Err(QueueError::Persistence)
    );
    assert!(store.queue("s").unwrap().unconfirmed());
    assert_eq!(store.total_items(), 1);
}

#[test]
fn version_uno_se_lee_sin_reescritura_y_reasignar_conserva_texto_orden_y_pausa() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let old = br#"{"version":1,"sessions":{"old":{"paused":false,"items":[{"id":8,"text":"uno"},{"id":9,"text":"dos"}]}}}"#;
    fs::write(dir.join(FILE), old).unwrap();
    let store = QueueStore::open(dir);
    assert_eq!(disk(dir), old);
    let before = store.queue("old").unwrap();
    assert!(before.paused && !before.unconfirmed());
    store.enqueue("occupied", "tres").unwrap();
    assert_eq!(store.reassign("old", "occupied"), Err(QueueError::Busy));
    assert_eq!(store.reassign("old", ""), Err(QueueError::BadSession));
    assert_eq!(store.queue("old").unwrap(), before);
    store.reassign("old", "new").unwrap();
    let reopened = QueueStore::open(dir);
    assert_eq!(reopened.queue("new").unwrap(), before);
    assert!(reopened.queue("old").is_none());
    assert_eq!(reopened.total_items(), 3);
    reopened.set_paused("new", false).unwrap();
    let d = reopened.on_state("new", SessionState::Done, false).unwrap();
    assert_eq!(reopened.reassign("new", "otro"), Err(QueueError::Busy));
    reopened.uncertain_dispatch("new", d.item.id).unwrap();
    assert_eq!(reopened.reassign("new", "otro"), Err(QueueError::Busy));
    let q = reopened.queue("new").unwrap();
    assert!(q.paused && q.unconfirmed());
    assert_eq!(q.items, before.items);
    reopened.review("new", d.item.id, false).unwrap();
    reopened.reassign("new", "otro").unwrap();
    let q = reopened.queue("otro").unwrap();
    assert!(q.paused && !q.unconfirmed());
    assert_eq!(q.items[0].text, "uno");
    assert_eq!(q.items[1].text, "dos");
}

#[test]
fn un_acuse_sin_correspondencia_valida_exige_revision() {
    let dir = tempfile::tempdir().unwrap();
    let store = QueueStore::open(dir.path());
    let d = store.begin_immediate("s", "uno").unwrap();
    let wrong = sv("otra", AgentId::Codex, SessionState::Done, false);
    assert_eq!(
        store.confirm_dispatch("s", d.item.id, &wrong),
        Err(QueueError::BadSession)
    );
    let q = store.queue("s").unwrap();
    assert!(q.paused && q.unconfirmed());
    assert_eq!(q.items[0], d.item);
    assert_eq!(delivery(dir.path()), "unconfirmed");
}

fn codex_event(panel: &mut SessionBook, seq: u64, raw: serde_json::Value) -> bool {
    let event = crate::agents::parse(&agm_proto::HookEvent {
        codex_pid: Some(173),
        seq,
        agent: Some("codex".into()),
        event: "notify".into(),
        session_id: raw["thread-id"].as_str().unwrap().into(),
        cwd: raw["cwd"].as_str().unwrap().into(),
        transcript: None,
        raw,
    });
    panel.apply_hook(&event, seq)
}

#[test]
fn codex_notify_con_dos_prompts_iguales_avanza_una_vez_por_turno() {
    let mut panel = SessionBook::new();
    panel.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/home/a/p".into(),
    }]);
    panel.on_connect();
    let start = include_str!("../../tests/fixtures/codex/SessionStart.json");
    let complete = include_str!("../../tests/fixtures/codex/notify.turn-complete.json");
    let mut raw: serde_json::Value = serde_json::from_str(complete).unwrap();
    let sid = raw["thread-id"].as_str().unwrap().to_owned();
    let text = raw["input-messages"][0].as_str().unwrap().to_owned();
    codex_event(&mut panel, 1, serde_json::from_str(start).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let queue = QueueStore::open(dir.path());
    queue.enqueue(&sid, &text).unwrap();
    queue.enqueue(&sid, &text).unwrap();
    let before = panel.snapshot();
    let first = queue.try_on_snapshot(&before, true).unwrap().pop().unwrap();
    queue
        .confirm_dispatch(&sid, first.item.id, before.live().next().unwrap())
        .unwrap();

    assert!(codex_event(&mut panel, 2, raw.clone()));
    let snap = panel.snapshot();
    assert_ne!(before, snap);
    let second = queue.try_on_snapshot(&snap, true).unwrap();
    assert_eq!(second.len(), 1);
    assert_ne!(second[0].item.id, first.item.id);
    assert_eq!(second[0].item.text, text);
    queue
        .confirm_dispatch(&sid, second[0].item.id, snap.live().next().unwrap())
        .unwrap();

    // Ni repetir la instantánea ni repetir el hook con número nuevo basta.
    for seq in [1, 2, 3] {
        assert!(!codex_event(&mut panel, seq, raw.clone()));
        assert!(queue
            .try_on_snapshot(&panel.snapshot(), true)
            .unwrap()
            .is_empty());
        assert_eq!(queue.total_items(), 1);
    }
    assert!(queue.try_on_snapshot(&before, true).unwrap().is_empty());
    assert!(queue.queue(&sid).unwrap().delivered());
    let persisted = String::from_utf8(disk(dir.path())).unwrap();
    assert!(!persisted.contains("turn-1"));
    assert!(!persisted.contains("Todo revisado"));
    raw["turn-id"] = "turn-2".into();
    assert!(codex_event(&mut panel, 4, raw));
    assert!(queue
        .try_on_snapshot(&panel.snapshot(), true)
        .unwrap()
        .is_empty());
    assert_eq!(queue.total_items(), 0);
    assert_eq!(QueueStore::open(dir.path()).total_items(), 0);
}

#[test]
fn sin_acuse_o_con_evidencia_ambigua_no_se_avanza() {
    let mut book = QueueBook::new();
    let first = book.begin_immediate("s", "uno").unwrap();
    book.enqueue("s", "dos").unwrap();
    let before = sv("s", AgentId::Codex, SessionState::Done, false);
    let mut done = before.clone();
    turn(&mut done, 5, false, Some("uno"));
    done.turn.turn_id = Some([1; 32]);
    assert!(book.on_snapshot(&snapshot(&done), true).is_empty());
    assert_eq!(book.queue_len("s"), 2);
    // Si el evento ya existía al escribir, la repetición no sirve de evidencia.
    book.confirm_dispatch("s", first.item.id, &done).unwrap();
    assert!(book.on_snapshot(&snapshot(&done), true).is_empty());
    let mut later = done.clone();
    later.turn.seq += 1;
    assert!(book.on_snapshot(&snapshot(&later), true).is_empty());
    assert!(book.queue("s").unwrap().delivered());
    later.turn.turn_id = Some([2; 32]);
    let changes: &[fn(&mut SessionView)] = &[
        |v| v.turn.turn_id = None,
        |v| v.turn.prompt = None,
        |v| v.turn.prompt = Some(prompt_hash("de otra persona")),
        |v| v.turn.epoch += 1,
        |v| v.agent = AgentId::Claude,
        |v| v.pid = None,
        |v| v.cwd.push_str("/sub"),
        |v| v.state = SessionState::Error,
        |v| v.state = SessionState::Ended,
        |v| v.external = true,
    ];
    for change in changes {
        let mut b = book.clone();
        let mut v = later.clone();
        change(&mut v);
        assert!(b.on_snapshot(&snapshot(&v), true).is_empty());
        let q = b.queue("s").unwrap();
        assert!(q.paused && q.unconfirmed(), "{v:?}");
        assert_eq!(q.len(), 2);
        assert_eq!(q.items[0], first.item);
    }
    let mut dup = snapshot(&later);
    dup.projects[0].sessions.push(later.clone());
    assert!(book.on_snapshot(&dup, true).is_empty());
    assert!(book.queue("s").unwrap().unconfirmed());
}

#[test]
fn avance_sin_guardar_el_siguiente_no_pierde_el_primero() {
    let dir = tempfile::tempdir().unwrap();
    let store = QueueStore::open(dir.path());
    let d = store.begin_immediate("s", "uno").unwrap();
    store.enqueue("s", "dos").unwrap();
    let mut v = sv("s", AgentId::Codex, SessionState::Done, false);
    store.confirm_dispatch("s", d.item.id, &v).unwrap();
    turn(&mut v, 1, false, Some("uno"));
    v.turn.turn_id = Some([1; 32]);
    fs::create_dir(dir.path().join("queues.json.tmp")).unwrap();
    assert_eq!(
        store.try_on_snapshot(&snapshot(&v), true),
        Err(QueueError::Persistence)
    );
    for book in [store.snapshot(), QueueStore::open(dir.path()).snapshot()] {
        let q = book.queue("s").unwrap();
        assert!(q.paused && q.unconfirmed());
        assert_eq!(q.len(), 2);
        assert_eq!(q.items[0], d.item);
        assert_eq!(q.items[1].text, "dos");
    }
}

#[test]
fn escritores_concurrentes_no_sobrescriben_mutaciones_posteriores() {
    let dir = tempfile::tempdir().unwrap();
    let store = QueueStore::open(dir.path());
    std::thread::scope(|scope| {
        for sid in ["a", "b", "c"] {
            let store = &store;
            scope.spawn(move || {
                for i in 0..4 {
                    store.enqueue(sid, &format!("{sid}-{i}")).unwrap();
                }
            });
        }
    });
    let reopened = QueueStore::open(dir.path());
    assert_eq!(reopened.total_items(), 12);
    for sid in ["a", "b", "c"] {
        assert_eq!(
            store.queue(sid).unwrap().items,
            reopened.queue(sid).unwrap().items
        );
    }
}

#[test]
fn limite_global_se_aplica_a_altas_y_ediciones_contando_escapes_json() {
    // Caso del informe 2.2. El JSON compacto permite conservar 51 × 20 prompts de 8 KiB.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let max = "x".repeat(MAX_PROMPT_BYTES);
    let mut full = QueueBook::new();
    // Preparar los datos por sesión, sin simular mil escrituras independientes en disco.
    for n in 0..51 {
        let mut queue = SessionQueue::default();
        for _ in 0..MAX_ITEMS_PER_SESSION {
            queue.items.push_back(Item {
                id: full.alloc_id(),
                text: max.clone(),
            });
        }
        full.queues.insert(format!("s{n}"), queue);
    }
    let data = full.to_json();
    assert!(data.len() <= MAX_FILE as usize);
    fs::write(&path, &data).unwrap();
    let store = QueueStore::open(dir.path());
    assert_eq!(store.total_items(), 51 * 20);
    assert!(store.warning().is_none());
    // Una edición de 8 KiB de comillas amplía el JSON en 8 KiB pese a tener idéntica longitud.
    let head = store.queue("s0").unwrap().items[0].clone();
    let quoted = "\"".repeat(MAX_PROMPT_BYTES);
    assert_eq!(store.enqueue("otra", &quoted), Err(QueueError::FileFull));
    assert_eq!(
        store.edit_item("s0", head.id, &quoted),
        Err(QueueError::FileFull)
    );
    assert!(store.queue("otra").is_none());
    assert_eq!(store.queue("s0").unwrap().items[0], head);
    assert_eq!(disk(dir.path()), data);
    let small = &max[..MAX_PROMPT_BYTES / 2];
    store.enqueue("otra", small).unwrap();
    assert_eq!(store.enqueue("otra", &max), Err(QueueError::FileFull));
    let reopened = QueueStore::open(dir.path());
    assert!(reopened.warning().is_none());
    assert_eq!(reopened.total_items(), 51 * 20 + 1);
    assert_eq!(reopened.queue("otra").unwrap().items[0].text, small);
}
