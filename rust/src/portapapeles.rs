//! Portapapeles CF_UNICODETEXT con reintentos (otros programas lo bloquean a
//! ratos), como `al_portapapeles` del kit Python.

/// CF_UNICODETEXT (el crate 0.101 ya no lo exporta como constante).
const CF_UNICODETEXT: u32 = 13;

/// Texto actual del portapapeles (clipboard ya abierto por quien llama),
/// acotado por `GlobalSize`: un dato externo sin terminador no debe leerse
/// fuera de su bloque global.
fn leer_texto_actual() -> Option<String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{GetClipboardData, IsClipboardFormatAvailable};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    unsafe {
        IsClipboardFormatAvailable(CF_UNICODETEXT).ok()?;
        let mango = HGLOBAL(GetClipboardData(CF_UNICODETEXT).ok()?.0);
        let puntero = GlobalLock(mango) as *const u16;
        if puntero.is_null() {
            return None;
        }
        let total = GlobalSize(mango) / 2;
        let slice = std::slice::from_raw_parts(puntero, total);
        let fin = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        let texto = String::from_utf16_lossy(&slice[..fin]);
        let _ = GlobalUnlock(mango);
        Some(texto)
    }
}

/// Vuelve a dejar `texto` en el portapapeles (clipboard abierto): el rescate
/// cuando `SetClipboardData` del texto nuevo falla DESPUÉS de vaciar, para
/// no dejar al usuario sin lo que tenía copiado. Mejor esfuerzo silencioso.
fn restaurar_texto(texto: &str) {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::SetClipboardData;
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    let mut datos: Vec<u16> = texto.encode_utf16().collect();
    datos.push(0);
    let bytes = unsafe { std::slice::from_raw_parts(datos.as_ptr() as *const u8, datos.len() * 2) };
    let Ok(memoria) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }) else { return };
    let puntero = unsafe { GlobalLock(memoria) };
    if puntero.is_null() {
        let _ = unsafe { GlobalFree(Some(memoria)) };
        return;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), puntero as *mut u8, bytes.len());
        let _ = GlobalUnlock(memoria);
    }
    if unsafe { SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memoria.0))) }.is_err() {
        let _ = unsafe { GlobalFree(Some(memoria)) };
    }
}

pub fn copiar(texto: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

    // Una copia a la vez dentro del propio daemon (menú + Ctrl+Alt+T): si no,
    // la segunda falla con «otro programa usa el portapapeles» siendo nosotros.
    static UNA_A_LA_VEZ: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turno = UNA_A_LA_VEZ.lock().unwrap_or_else(|e| e.into_inner());
    // 1) Preparar el bloque global ANTES de vaciar el portapapeles: si falla
    // la memoria, lo que el usuario tenía copiado se queda intacto.
    let mut datos: Vec<u16> = texto.encode_utf16().collect();
    datos.push(0);
    let bytes = unsafe { std::slice::from_raw_parts(datos.as_ptr() as *const u8, datos.len() * 2) };
    let memoria = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }
        .map_err(|e| format!("sin memoria para el portapapeles: {e}"))?;
    let puntero = unsafe { GlobalLock(memoria) };
    if puntero.is_null() {
        let _ = unsafe { GlobalFree(Some(memoria)) };
        return Err("Windows no me dejó escribir en el portapapeles".to_string());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), puntero as *mut u8, bytes.len());
        let _ = GlobalUnlock(memoria);
    }
    // 2) Abrir el portapapeles con reintentos (otros programas lo bloquean).
    let mut abierto = false;
    for intento in 0..8 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            abierto = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50 * (intento + 1)));
    }
    if !abierto {
        let _ = unsafe { GlobalFree(Some(memoria)) };
        return Err("Otro programa está usando el portapapeles; prueba otra vez.".to_string());
    }
    let resultado = (|| -> Result<(), String> {
        // 3) Capturar lo que había, vaciar y entregar. SetClipboardData toma
        // la propiedad de la memoria solo si devuelve Ok; si falla tras el
        // vaciado, se restaura el texto previo en vez de dejar el
        // portapapeles vacío.
        let previo = leer_texto_actual();
        if let Err(e) = unsafe { EmptyClipboard() } {
            let _ = unsafe { GlobalFree(Some(memoria)) };
            return Err(format!("no pude vaciar el portapapeles: {e}"));
        }
        // SetClipboardData quiere el HGLOBAL de GlobalAlloc, no el puntero de
        // GlobalLock (con GMEM_MOVEABLE son valores distintos).
        match unsafe { SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memoria.0))) } {
            Ok(_) => Ok(()),
            Err(e) => {
                let _ = unsafe { GlobalFree(Some(memoria)) };
                if let Some(t) = &previo {
                    restaurar_texto(t);
                }
                Err(format!("Windows no aceptó el texto en el portapapeles: {e}"))
            }
        }
    })();
    unsafe {
        let _ = CloseClipboard();
    }
    resultado
}

#[cfg(test)]
mod pruebas {
    /// Texto actual del portapapeles (None si no hay texto), acotado por
    /// GlobalSize vía el helper de producción.
    fn leer() -> Option<String> {
        use windows::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
        unsafe {
            OpenClipboard(None).ok()?;
            let texto = super::leer_texto_actual();
            let _ = CloseClipboard();
            texto
        }
    }

    #[test]
    fn copiar_al_portapapeles_real() {
        // En la sesión de pruebas hay escritorio interactivo: copiar y leer
        // con el propio Win32 verifica el contrato. Lo que el usuario tenía
        // copiado se devuelve al final (las pruebas corren en su PC).
        let previo = leer();
        super::copiar("Sumatra Libra — prueba de portapapeles").unwrap();
        let leido = leer();
        if let Some(t) = &previo {
            let _ = super::copiar(t);
        }
        assert_eq!(leido.as_deref(), Some("Sumatra Libra — prueba de portapapeles"));
    }
}
