//! Story 46 (FR-35, architecture §9.7): operaciones de archivo `FS_OP` (0x0E) / `FS_RESULT` (0x8E) / `FS_CANCEL` (0x0F).
//! Adaptador del protocolo sobre `agm-fsops` (el motor compartido con Windows local): cola FIFO con un hilo trabajador
//! que nunca es el lector de stdin, cancelable, con progreso ≤ 5/s. Sin shell ni procesos: solo `std::fs`.
//! Sin papelera (S73): borrar es definitivo; la confirmación la pide la UI. El vigilante absorbe las escrituras como
//! cualquier cambio externo: este módulo no reacciona a sus eventos, así que no hay bucles.
use crate::{send, send_error_code, Out};
use agm_fsops::{Opts, Queue};
use agm_proto::*;
use std::sync::{Arc, OnceLock};

static QUEUE: OnceLock<Queue> = OnceLock::new();

fn queue(out: &Out) -> &'static Queue {
    QUEUE.get_or_init(|| {
        let o = out.clone();
        // El helper nunca usa papelera ni acepta orígenes arbitrarios (solo /mnt/<unidad> y allow_src).
        Queue::new(
            Opts::default(),
            Arc::new(move |id, r: FsResult| {
                send(
                    &o,
                    FS_RESULT,
                    id,
                    &serde_json::to_vec(&r).expect("serializar FsResult"),
                )
            }),
        )
    })
}

/// `FS_OP`: encola la petición; el progreso y el final llegan como `FS_RESULT` con el mismo id.
pub fn fs_op(out: &Out, id: u32, payload: &[u8]) {
    let req = match serde_json::from_slice::<FsOpReq>(payload) {
        Ok(r) => r,
        Err(e) => return send_error_code(out, id, format!("FS_OP: JSON inválido: {e}"), CODE_IO),
    };
    if !queue(out).submit(id, req) {
        send_error_code(
            out,
            id,
            format!("FS_OP: ya hay una operación en curso con el id {id}"),
            CODE_IO,
        );
    }
}

/// Cierre del helper (stdin cerrado): cancela lo que quede y espera ≤ 1 s a que se limpien los temporales.
pub fn shutdown() {
    if let Some(q) = QUEUE.get() {
        q.shutdown(std::time::Duration::from_secs(1));
    }
}

/// `FS_CANCEL`: sin respuesta propia (la operación termina con `cancelled`); un id desconocido se ignora.
pub fn fs_cancel(payload: &[u8]) {
    if let (Ok(c), Some(q)) = (serde_json::from_slice::<FsCancel>(payload), QUEUE.get()) {
        q.cancel(c.id);
    }
}
