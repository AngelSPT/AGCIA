//! Entrada tipada y fotogramas en memoria. Nunca usar un destino implícito.
use crate::{device, run};
use agm_core::tree::Root;
use std::{
    io::{self, Read},
    time::Duration,
};

const MAX_FRAME: usize = 12 * 1024 * 1024;
const MAX_PIXELS: u64 = 12_000_000;
const TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Clone, Debug)]
pub enum Input {
    Tap(u32, u32),
    Swipe(u32, u32, u32, u32),
    Key(u32),
    Text(String),
}

fn emulator(serial: &str) -> Result<(), String> {
    if serial
        .strip_prefix("emulator-")
        .and_then(|s| s.parse::<u16>().ok())
        .is_some_and(|p| p > 0)
    {
        Ok(())
    } else {
        Err("Selecciona la serie de un emulador Android en ejecución".into())
    }
}
fn check_png(bytes: &[u8]) -> Result<(), String> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR")
        || bytes.len() < 33
        || bytes.len() > MAX_FRAME
    {
        return Err("ADB no devolvió una pantalla PNG válida".into());
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    if w == 0 || h == 0 || w > 8192 || h > 8192 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err("Reduce la resolución del emulador para verlo en AGCIA".into());
    }
    Ok(())
}
pub fn capture(root: &Root, serial: &str) -> Result<Vec<u8>, String> {
    emulator(serial)?;
    let mut cmd = device::adb(root, serial)?;
    cmd.args(["exec-out", "screencap", "-p"]);
    let mut bytes = Vec::new();
    let status = run::process(cmd, Some(TIMEOUT), |out, err| {
        if run::available(err)? > 0 {
            return Err(io::Error::other(
                "Falló la captura ADB. Comprueba la serie y el arranque de Android",
            ));
        }
        let n = run::available(out)?;
        let old = bytes.len();
        if n > MAX_FRAME - old {
            return Err(io::Error::other("La captura excede 12 MiB"));
        }
        bytes.resize(old + n, 0);
        out.read_exact(&mut bytes[old..])?;
        Ok(n)
    })
    .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("Captura ADB · {status}"));
    }
    check_png(&bytes)?;
    Ok(bytes)
}
fn args(input: Input) -> Result<Vec<String>, String> {
    // adb shell concatena los argumentos. Usar únicamente decimales y texto seguro.
    let a=match input{
        Input::Tap(x,y) if x<8192&&y<8192 =>vec!["tap".into(),x.to_string(),y.to_string()],
        Input::Swipe(x,y,u,v) if [x,y,u,v].iter().all(|&p|p<8192) =>vec!["swipe".into(),x.to_string(),y.to_string(),u.to_string(),v.to_string(),"250".into()],
        Input::Key(k) if matches!(k,3|4|7..=16|19..=23|24|25|29..=56|61|62|66|67|82|92|93|111|112|122|123|187)=>vec!["keyevent".into(),k.to_string()],
        Input::Text(s) if !s.is_empty() && s.len()<=128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b" ._@,+-:/".contains(&b)) =>vec!["text".into(),s.replace(' ',"%s")],
        _=>return Err("Entrada no admitida. Para caracteres especiales usa el teclado en pantalla de Android.".into())
    };
    Ok(a)
}
pub fn send(root: &Root, serial: &str, input: Input) -> Result<(), String> {
    emulator(serial)?;
    let a = args(input)?;
    let mut cmd = device::adb(root, serial)?;
    cmd.args(["shell", "input"]).args(a);
    let text = run::run(cmd, TIMEOUT).map_err(|e| e.to_string())?;
    if !text.trim().is_empty() {
        return Err("Android rechazó la entrada".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_emulators_and_typed_events() {
        assert!(emulator("USB1").is_err());
        assert!(emulator("emulator-5554").is_ok());
        assert_eq!(args(Input::Text("a b".into())).unwrap(), ["text", "a%sb"]);
        for s in ["x;exit", "a\nb", "a&b", "%s", "$()", "'"] {
            assert!(args(Input::Text(s.into())).is_err());
        }
        assert!(args(Input::Tap(99999, 1)).is_err());
        assert!(args(Input::Swipe(1, 2, 3, 4)).is_ok());
        assert!(args(Input::Key(26)).is_err());
    }
    #[test]
    fn reject_huge_capture_before_decoding() {
        let mut data = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        data.extend(1920u32.to_be_bytes());
        data.extend(1080u32.to_be_bytes());
        data.extend([0; 9]);
        assert!(check_png(&data).is_ok());
        data[16] = 1;
        assert!(check_png(&data).is_err());
        assert!(check_png(&[]).is_err());
    }
}
