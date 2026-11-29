//! `lock_ok` local (story 87b, O1): equivale a `agm_core::diag::LockOk` para crates que no dependen de agm-core.
//! `lock()` que recupera el guard de un mutex envenenado (`PoisonError::into_inner`) en vez de propagar el pánico.
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) trait LockOk<T> {
    fn lock_ok(&self) -> MutexGuard<'_, T>;
}
impl<T> LockOk<T> for Mutex<T> {
    fn lock_ok(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
