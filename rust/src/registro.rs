//! Log rotativo pequeño en `%LOCALAPPDATA%\SumatraLibra\sumatra-libra.log`
//! (nunca en la carpeta del repo). Una línea por suceso: el demonio no tiene
//! consola, así se ve qué pasó.

use std::io::Write;
use std::path::PathBuf;

pub fn ruta_log() -> PathBuf {
    crate::entorno::carpeta_estado().join("sumatra-libra.log")
}

fn hora_local() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}

pub fn registrar(mensaje: &str) {
    // Las pruebas unitarias no ensucian el log real del usuario.
    if cfg!(test) {
        return;
    }
    let ruta = ruta_log();
    if let Some(padre) = ruta.parent() {
        let _ = std::fs::create_dir_all(padre);
    }
    // Rotación simple: a partir de 512 KB se queda una generación (.1).
    if let Ok(meta) = std::fs::metadata(&ruta) {
        if meta.len() > 512 * 1024 {
            let anterior = ruta.with_extension("log.1");
            let _ = std::fs::rename(&ruta, anterior);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&ruta) {
        let _ = writeln!(f, "{} {}", hora_local(), mensaje.replace('\n', " | "));
    }
}
