//! Portapapeles CF_UNICODETEXT con reintentos (otros programas lo bloquean a
//! ratos), como `al_portapapeles` del kit Python.

/// CF_UNICODETEXT (el crate 0.101 ya no lo exporta como constante).
const CF_UNICODETEXT: u32 = 13;

pub fn copiar(texto: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

    // Una copia a la vez dentro del propio daemon (menú + Ctrl+Alt+T): si no,
    // la segunda falla con «otro programa usa el portapapeles» siendo nosotros.
    static UNA_A_LA_VEZ: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turno = UNA_A_LA_VEZ.lock().unwrap_or_else(|e| e.into_inner());
    let mut abierto = false;
    for intento in 0..8 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            abierto = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50 * (intento + 1)));
    }
    if !abierto {
        return Err("Otro programa está usando el portapapeles; prueba otra vez.".to_string());
    }
    let resultado = (|| -> Result<(), String> {
        unsafe { EmptyClipboard() }.map_err(|e| format!("no pude vaciar el portapapeles: {e}"))?;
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
        // SetClipboardData quiere el HGLOBAL de GlobalAlloc, no el puntero de
        // GlobalLock (con GMEM_MOVEABLE son valores distintos).
        match unsafe { SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memoria.0))) } {
            Ok(_) => Ok(()),
            Err(e) => {
                let _ = unsafe { GlobalFree(Some(memoria)) };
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
    #[test]
    fn copiar_al_portapapeles_real() {
        // En la sesión de pruebas hay escritorio interactivo: copiar y leer
        // con el propio Win32 verifica el contrato.
        use windows::Win32::Foundation::HGLOBAL;
        use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard};
        use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
        super::copiar("Sumatra Libra — prueba de portapapeles").unwrap();
        unsafe {
            assert!(OpenClipboard(None).is_ok());
            assert!(IsClipboardFormatAvailable(super::CF_UNICODETEXT).is_ok());
            let mango = GetClipboardData(super::CF_UNICODETEXT).unwrap();
            let mango = HGLOBAL(mango.0);
            let puntero = GlobalLock(mango);
            assert!(!puntero.is_null());
            let mut u16s = Vec::new();
            let mut p = puntero as *const u16;
            loop {
                let c = *p;
                if c == 0 {
                    break;
                }
                u16s.push(c);
                p = p.add(1);
            }
            let _ = GlobalUnlock(mango);
            let _ = CloseClipboard();
            assert_eq!(String::from_utf16_lossy(&u16s), "Sumatra Libra — prueba de portapapeles");
        }
    }
}

