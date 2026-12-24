//! Acciones que vinculan un artefacto del proyecto con una única serie ADB.
use crate::{
    apk::{self, Apk},
    device, gradle,
};
use agm_core::tree::Root;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Install,
    InstallOpen,
    Open,
    BuildRun,
    Logcat,
    Errors,
}

fn active(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Acquire) {
        return Err(
            "Operación detenida. Comprueba el estado del dispositivo antes de reintentar.".into(),
        );
    }
    Ok(())
}

impl Action {
    pub fn run(
        self,
        root: &Root,
        serial: &str,
        apk: &Apk,
        stop: &AtomicBool,
        mut progress: impl FnMut(String),
    ) -> Result<String, String> {
        active(stop)?;
        apk::validated_path(root, apk)?;
        if matches!(self, Self::Logcat | Self::Errors) {
            return device::logcat(
                root,
                serial,
                &apk.package,
                self == Self::Errors,
                stop,
                progress,
            );
        }
        if self == Self::Open {
            return device::launch(root, serial, &apk.package, stop);
        }
        // No compilar durante minutos para una serie que ya no está disponible.
        device::adb(root, serial)?;
        let rebuilt;
        let target = if self == Self::BuildRun {
            progress(format!("Compilando {} · {}…", apk.module, apk.variant));
            gradle::assemble(root, &apk.module, &apk.variant, stop, &mut progress)?;
            active(stop)?;
            rebuilt = apk::refreshed(root, apk)?;
            &rebuilt
        } else {
            apk
        };
        active(stop)?;
        progress(format!("Instalando {} en {serial}…", target.relative));
        let installed = device::install(root, serial, target, stop)?;
        if self == Self::Install {
            return Ok(installed);
        }
        if stop.load(Ordering::Acquire) {
            return Ok(format!("{installed}\nSe canceló la apertura."));
        }
        progress(format!("{installed}\nAbriendo {}…", target.package));
        let opened = device::launch(root, serial, &target.package, stop)
            .map_err(|why| format!("{installed}\nLa APK se instaló. No se pudo abrir · {why}"))?;
        Ok(format!("{installed}\n{opened}"))
    }
}
