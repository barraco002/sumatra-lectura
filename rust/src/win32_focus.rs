//! Foco fiable: `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` recuerda siempre
//! el último `HWND` real de SumatraPDF, así Ctrl+Alt+C/T/D resuelven el libro
//! correcto aunque el foco haya saltado brevemente a otra ventana.
//!
//! Respaldo de identidad visual: en cuanto el gancho ve una ventana
//! `SUMATRA_PDF_FRAME` (aunque se abriera por doble clic con el
//! `SumatraPDF.exe` oficial, amarillo), le envía `WM_SETICON` con nuestro
//! icono verde (grande 32 para barra de tareas/Alt+Tab, pequeño 16 para el
//! título). Los HICON se crean una vez y viven lo que viva el daemon.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::HICON;

static ULTIMO_SUMATRA: AtomicUsize = AtomicUsize::new(0);
static NOTIFICAR_FOCO_HWND: AtomicUsize = AtomicUsize::new(0);
static NOTIFICAR_FOCO_MSG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Registra una ventana y mensaje para enterarse de cambios de primer plano
/// (`wparam = 1` si Sumatra ganó el foco, `0` si pasó a otra ventana).
pub fn registrar_notificacion_foco(hwnd: HWND, msg: u32) {
    NOTIFICAR_FOCO_MSG.store(msg, Ordering::Relaxed);
    NOTIFICAR_FOCO_HWND.store(hwnd.0 as usize, Ordering::Relaxed);
}

pub fn quitar_notificacion_foco() {
    NOTIFICAR_FOCO_HWND.store(0, Ordering::Relaxed);
}

/// (HWNDs como usize de HICON grande 32, HICON pequeño 16) creados una sola
/// vez y mantenidos vivos durante toda la vida del daemon. Si la creación
/// fallara (p. ej. memoria baja), no se memoriza el fallo: se reintenta.
static ICONOS_VERDES: Mutex<Option<(usize, usize)>> = Mutex::new(None);
static APLICADOS: Mutex<Option<HashSet<(usize, u32)>>> = Mutex::new(None);
/// HWNDs con un intento de icono en marcha (en su propio hilo).
static EN_CURSO: Mutex<Option<HashSet<usize>>> = Mutex::new(None);

fn iconos_verdes() -> Option<(HICON, HICON)> {
    let mut guardia = ICONOS_VERDES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((g, p)) = *guardia {
        return Some((HICON(g as *mut std::ffi::c_void), HICON(p as *mut std::ffi::c_void)));
    }
    use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
    let par = {
        // Primero desde los recursos del propio exe (grupo de icono 1, el
        // embebido por winres): verificado en vivo que WM_SETICON con estos
        // HICON sí repinta la ventana de Sumatra. Respaldo: generados.
        let desde_recursos = (|| -> Option<(usize, usize)> {
            use windows::Win32::UI::WindowsAndMessaging::{IMAGE_ICON, LoadImageW};
            let modulo = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) }.ok()?;
            let inst = windows::Win32::Foundation::HINSTANCE(modulo.0);
            let nombre = windows::core::PCWSTR(std::ptr::without_provenance::<u16>(1));
            let grande = unsafe { LoadImageW(Some(inst), nombre, IMAGE_ICON, 32, 32, Default::default()) }.ok()?;
            match unsafe { LoadImageW(Some(inst), nombre, IMAGE_ICON, 16, 16, Default::default()) } {
                Ok(pequeno) => Some((grande.0 as usize, pequeno.0 as usize)),
                Err(_) => {
                    // No dejar el HICON grande huérfano si falla el pequeño.
                    unsafe {
                        let _ = DestroyIcon(HICON(grande.0));
                    }
                    None
                }
            }
        })();
        desde_recursos.or_else(|| {
            let grande = crate::bandeja::hicon_desde_paleta_tam(32, crate::icono::Paleta::Verde)?;
            match crate::bandeja::hicon_desde_paleta_tam(16, crate::icono::Paleta::Verde) {
                Some(pequeno) => Some((grande.0 as usize, pequeno.0 as usize)),
                None => {
                    unsafe {
                        let _ = DestroyIcon(grande);
                    }
                    None
                }
            }
        })
    };
    if let Some((g, p)) = par {
        crate::registro::registrar(&format!("iconos verdes: big=0x{g:X} small=0x{p:X}"));
        *guardia = Some((g, p));
    }
    par.map(|(g, p)| (HICON(g as *mut std::ffi::c_void), HICON(p as *mut std::ffi::c_void)))
}

/// Pinta la ventana de verde: WM_SETICON grande+pequeño, una vez por HWND.
/// Ojo: si Sumatra está ocupado cargando el libro, un SendMessageTimeout
/// corto aborta y el icono no cambia (verificado en vivo): se espera hasta
/// 1 s sin abortar, se reintenta y solo se marca aplicado si Windows
/// confirma éxito; si no, el próximo evento de foco lo reintenta.
pub fn aplicar_icono(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SEND_MESSAGE_TIMEOUT_FLAGS, SendMessageTimeoutW, WM_SETICON,
    };
    if hwnd.is_invalid() || !es_sumatra(hwnd) {
        return;
    }
    {
        let mut set = APLICADOS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = set.as_mut() {
            // Las ventanas cerradas salen del conjunto: Windows reutiliza los
            // HWND y una ventana nueva con un número viejo se quedaba sin verde.
            // El pid distingue la ventana de otro Sumatra con el mismo número.
            s.retain(|&(h, pid)| {
                let h = crate::arbol_sumatra::hw(h);
                es_sumatra(h) && pid_de(h) == pid
            });
            if s.contains(&(hwnd.0 as usize, pid_de(hwnd))) {
                return;
            }
        }
    }
    let Some((grande, pequeno)) = iconos_verdes() else { return };
    let pid_objetivo = pid_de(hwnd);
    let mut ultimo = (0isize, 0isize);
    for _ in 0..3 {
        // Sumatra pudo cerrarse durante los reintentos y Windows reutilizar el
        // número de HWND: no pintar de verde una ventana ajena (misma clase
        // y mismo PID, revalidados antes de cada envío).
        if !es_sumatra(hwnd) || pid_de(hwnd) != pid_objetivo {
            return;
        }
        let mut r1: usize = 0;
        let mut r2: usize = 0;
        unsafe { windows::Win32::Foundation::SetLastError(windows::Win32::Foundation::WIN32_ERROR(0)) };
        let ok1 = unsafe {
            SendMessageTimeoutW(hwnd, WM_SETICON, WPARAM(1), LPARAM(grande.0 as isize), SEND_MESSAGE_TIMEOUT_FLAGS(0), 1000, Some(&mut r1))
        };
        let err1 = unsafe { windows::Win32::Foundation::GetLastError() }.0;
        if !es_sumatra(hwnd) || pid_de(hwnd) != pid_objetivo {
            return;
        }
        unsafe { windows::Win32::Foundation::SetLastError(windows::Win32::Foundation::WIN32_ERROR(0)) };
        let ok2 = unsafe {
            SendMessageTimeoutW(hwnd, WM_SETICON, WPARAM(0), LPARAM(pequeno.0 as isize), SEND_MESSAGE_TIMEOUT_FLAGS(0), 1000, Some(&mut r2))
        };
        let err2 = unsafe { windows::Win32::Foundation::GetLastError() }.0;
        ultimo = (ok1.0, ok2.0);
        // SendMessageTimeoutW devuelve el LRESULT del mensaje (el icono
        // previo de WM_SETICON, que en una ventana de Sumatra siempre existe).
        // Cuando vence el timeout devuelve 0 y puede no llamar SetLastError
        // (err == 0 porque acabamos de limpiarlo): aceptar «err == 0» daba
        // por aplicado un envío que nunca llegó y cacheaba la ventana para
        // siempre (icono amarillo hasta reiniciar el daemon).
        if ok1.0 != 0 && ok2.0 != 0 {
            APLICADOS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert((hwnd.0 as usize, pid_de(hwnd)));
            crate::registro::registrar(&format!("icono verde aplicado (WM_SETICON) a {:p} big={} err={err1} small={} err={err2}", hwnd.0, ok1.0, ok2.0));
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    crate::registro::registrar(&format!(
        "WM_SETICON sin confirmar en {:p} (big={}, small={}); se reintentará al próximo foco",
        hwnd.0, ultimo.0, ultimo.1
    ));
}

/// Aplica el icono verde a todas las ventanas de Sumatra ya abiertas
/// (al arrancar el daemon, por si Sumatra ya estaba corriendo).
pub fn aplicar_a_todas() {
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    let mut hwnds: Vec<HWND> = Vec::new();
    unsafe extern "system" fn cb(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
        let lista = unsafe { &mut *(param.0 as *mut Vec<HWND>) };
        if super_clase_es(hwnd) {
            lista.push(hwnd);
        }
        windows::core::BOOL(1)
    }
    // El callback necesita la clase; se usa una envoltura local vía fn item.
    fn super_clase_es(hwnd: HWND) -> bool {
        es_sumatra(hwnd)
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut hwnds as *mut _ as isize));
    }
    for h in hwnds {
        aplicar_icono(h);
    }
}

fn pid_de(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

pub fn clase_de(hwnd: HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

pub fn es_sumatra(hwnd: HWND) -> bool {
    !hwnd.is_invalid() && clase_de(hwnd) == "SUMATRA_PDF_FRAME"
}

pub fn recordar(hwnd: HWND) {
    if es_sumatra(hwnd) {
        ULTIMO_SUMATRA.store(hwnd.0 as usize, Ordering::Relaxed);
        aplicar_icono_en_segundo_plano(hwnd);
    }
}

/// `aplicar_icono` puede esperar hasta ~6 s si Sumatra está cargando; este
/// callback corre en el hilo que también atiende al gancho del ratón, y
/// Windows retira un WH_MOUSE_LL que no responde. Por eso va en otro hilo,
/// uno por ventana como mucho.
fn aplicar_icono_en_segundo_plano(hwnd: HWND) {
    let clave = hwnd.0 as usize;
    {
        let mut en_curso = EN_CURSO.lock().unwrap_or_else(|e| e.into_inner());
        if !en_curso.get_or_insert_with(HashSet::new).insert(clave) {
            return;
        }
    }
    std::thread::spawn(move || {
        // Aunque aplicar_icono entre en pánico, la clave se libera: si no, esa
        // ventana no volvería a recibir el icono en toda la vida del daemon.
        let _ = std::panic::catch_unwind(|| aplicar_icono(crate::arbol_sumatra::hw(clave)));
        if let Some(s) = EN_CURSO.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            s.remove(&clave);
        }
    });
}

pub fn ultimo_hwnd() -> Option<HWND> {
    let v = ULTIMO_SUMATRA.load(Ordering::Relaxed);
    if v == 0 {
        return None;
    }
    let h = crate::arbol_sumatra::hw(v);
    // La ventana recordada puede haberse cerrado (o su número ser ya de otra):
    // entonces se olvida y manda el respaldo de `hwnd_actual`.
    if es_sumatra(h) {
        Some(h)
    } else {
        ULTIMO_SUMATRA.store(0, Ordering::Relaxed);
        None
    }
}

/// El HWND de Sumatra con el que trabajar ahora: el del primer plano si es
/// Sumatra; si no, el último que tuvo el foco; y como último respaldo (los
/// procesos hijos que no instalan el gancho de foco), la primera ventana de
/// Sumatra que haya — el mismo orden que `titulo_ventana_sumatra` en Python.
pub fn hwnd_actual() -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetForegroundWindow,
    };
    let frontal = unsafe { GetForegroundWindow() };
    if es_sumatra(frontal) {
        return Some(frontal);
    }
    if let Some(u) = ultimo_hwnd() {
        return Some(u);
    }
    let encontrada = unsafe { FindWindowW(windows::core::w!("SUMATRA_PDF_FRAME"), windows::core::PCWSTR::null()) };
    match encontrada {
        Ok(h) if !h.is_invalid() => Some(h),
        _ => None,
    }
}

pub fn titulo_actual() -> Option<String> {
    hwnd_actual().and_then(crate::arbol_sumatra::titulo_de_ventana)
}

/// La ruta del libro abierto en la ventana de Sumatra relevante ahora.
pub fn libro_actual() -> Option<std::path::PathBuf> {
    crate::guardia::libro_de_ventana(hwnd_actual()?)
}

/// ¿El aviso es «otra ventana pasó al frente»? EVENT_SYSTEM_FOREGROUND llega
/// siempre con OBJID_WINDOW (0). Antes se comparaba con -4, que es
/// OBJID_CLIENT: ningún aviso pasaba y los atajos dependían del temporizador
/// de un minuto.
fn es_cambio_de_foco(evento: u32, id_objeto: i32) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, OBJID_WINDOW};
    evento == EVENT_SYSTEM_FOREGROUND && id_objeto == OBJID_WINDOW.0
}

unsafe extern "system" fn proc_foreground(
    _hook: HWINEVENTHOOK,
    evento: u32,
    hwnd: HWND,
    id_objeto: i32,
    _id_hijo: i32,
    _pid: u32,
    _hilo: u32,
) {
    if es_cambio_de_foco(evento, id_objeto) && !hwnd.is_invalid() {
        let sumatra = es_sumatra(hwnd);
        if sumatra {
            recordar(hwnd);
        }
        let destino = NOTIFICAR_FOCO_HWND.load(Ordering::Relaxed);
        let msg = NOTIFICAR_FOCO_MSG.load(Ordering::Relaxed);
        if destino != 0 && msg != 0 {
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(crate::arbol_sumatra::hw(destino)),
                    msg,
                    WPARAM(usize::from(sumatra)),
                    LPARAM(hwnd.0 as isize),
                )
            };
        }
    }
}

/// Instala el gancho de foco (vive lo que viva el bucle de mensajes).
pub fn instalar() -> HWINEVENTHOOK {
    use windows::Win32::UI::Accessibility::SetWinEventHook;
    // WINEVENT_OUTOFCONTEXT (0) | WINEVENT_SKIPOWNPROCESS (2)
    unsafe {
        SetWinEventHook(
            3,
            3,
            None,
            Some(proc_foreground),
            0,
            0,
            2,
        )
    }
}

#[cfg(test)]
mod pruebas_foco {
    use super::es_cambio_de_foco;

    #[test]
    fn el_aviso_de_ventana_al_frente_se_atiende() {
        assert!(es_cambio_de_foco(3, 0));
        assert!(!es_cambio_de_foco(3, -4)); // OBJID_CLIENT
        assert!(!es_cambio_de_foco(8, 0));
    }
}
