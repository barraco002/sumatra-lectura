//! Daemon residente: hilo de mensajes con el gancho `WH_MOUSE_LL` y los
//! atajos globales. El callback del gancho SOLO clasifica el clic
//! (WindowFromPoint + clases) y entrega (x, y, HWNDs) por un canal `mpsc`:
//! ni I/O, ni extracción, ni esperas dentro — vuelve en microsegundos, así
//! Windows ya no tiene motivo para desinstalar el gancho en silencio (el
//! parche Python de reinstalar cada 60 s desaparece; queda reinstalación
//! solo tras reanudar de suspensión y a petición desde la bandeja).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DefWindowProcW, DestroyWindow, GetAncestor, GetClassNameW, GetCursorPos,
    GetMessageW, PostQuitMessage, RegisterClassW, SetWindowsHookExW, TranslateMessage,
    DispatchMessageW, PostMessageW, UnhookWindowsHookEx, WindowFromPoint, GA_ROOT, HHOOK, MSG,
    WINDOW_STYLE, WNDCLASSW, WM_DESTROY, WM_HOTKEY, WM_POWERBROADCAST, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_TIMER, WM_USER, WH_MOUSE_LL,
};
use windows::core::{PCWSTR, w};

pub const WM_TRAYICON: u32 = crate::bandeja::WM_TRAYICON;

const CLASE_DAEMON: &str = "SumatraLibraDaemon";
const HOTKEY_COPIAR: i32 = 1;
const HOTKEY_INDICE: i32 = 2;
const HOTKEY_TEMA: i32 = 3;
const VK_C: u32 = 0x43;
const VK_T: u32 = 0x54;
const VK_D: u32 = 0x44;

#[derive(Debug)]
pub enum Tarea {
    /// `gen`: número de clic aceptado; `desde`: GetTickCount64 al aceptarlo.
    Anticlick { x: i32, y: i32, arbol: usize, raiz: usize, gen: u64, desde: u64 },
    CopiarIndice,
}

static TX_TAREAS: OnceLock<SyncSender<Tarea>> = OnceLock::new();

struct HookSeguro(HHOOK);
// SAFETY: el HHOOK se instala/desinstala siempre con este Mutex tomado.
unsafe impl Send for HookSeguro {}
unsafe impl Sync for HookSeguro {}

static HOOK: Mutex<Option<HookSeguro>> = Mutex::new(None);
static TRAGAR_SUBIDA: AtomicBool = AtomicBool::new(false);
/// Raíz (ventana de Sumatra) cuya bajada se tragó: la subida solo se traga
/// si se suelta sobre esa misma ventana. Soltar encima de otro programa le
/// devuelve su clic (antes se le robaba y su menú no abría).
static TRAGAR_RAIZ: AtomicUsize = AtomicUsize::new(0);
/// Gancho de teclado de respaldo: solo existe si otro programa tiene alguno
/// de nuestros atajos. Entonces el atajo funciona igual, pero solo con
/// Sumatra en primer plano (el otro programa lo conserva en todo lo demás).
static HOOK_TECLADO: Mutex<Option<HookSeguro>> = Mutex::new(None);
/// Bits (1 << (id-1)) de los atajos que van por el gancho de teclado.
static ATAJOS_POR_GANCHO: AtomicU32 = AtomicU32::new(0);
/// Tecla cuyo atajo se atendió: se tragan su autorrepetición y su subida.
static TECLA_TRAGADA: AtomicU32 = AtomicU32::new(0);
static MENU_ABIERTO: AtomicBool = AtomicBool::new(false);
/// Cuándo (GetTickCount64, ms) se marcó el menú abierto: si la marca supera
/// `MENU_CADUCA_MS` sin que nadie la limpie, se da por perdida (trabajador
/// caído, mensaje no entregado) y el clic derecho vuelve a funcionar.
static MENU_DESDE: AtomicU64 = AtomicU64::new(0);
const MENU_CADUCA_MS: u64 = 20_000;
/// Número del último clic aceptado por el gancho. Solo quien lleva el número
/// vigente puede liberar `MENU_ABIERTO`: así un menú viejo que se cierra (o
/// una tarea vieja que falla) no desbloquea el de un clic más reciente.
static GENERACION: AtomicU64 = AtomicU64::new(0);
/// Serializa los cambios de tema (escriben el archivo de ajustes de Sumatra).
static TEMA_EN_CURSO: Mutex<()> = Mutex::new(());
/// Pausa pedida desde la bandeja: el gancho deja pasar todo.
static PAUSADO: AtomicBool = AtomicBool::new(false);
/// Temporizador de mantenimiento: reinstala el gancho cada minuto. Windows
/// retira en silencio un WH_MOUSE_LL si una vez tarda demasiado (p. ej. con el
/// equipo muy cargado) y no avisa; reinstalarlo es barato e idempotente.
const TIMER_GANCHO: usize = 7;
const TIMER_GANCHO_MS: u32 = 60_000;
/// Vigía de ventanas de Sumatra colgadas (libros enormes, sobre todo EPUB).
/// Va en un hilo propio que duerme entre vueltas, no con WM_TIMER: con el
/// daemon ocioso el aviso no salía en 2 de 3 pruebas (2026-12-11; salía si
/// algo le mandaba mensajes al daemon). Con el hilo salió 3 de 3.
const VIGIA_INTERVALO: std::time::Duration = std::time::Duration::from_secs(3);
/// Tras cuánto sin responder se ofrece cerrarla.
const COLGADA_AVISO_MS: u64 = 20_000;
/// Cuánto tiene que responder seguida una ventana para dar por terminado el
/// episodio. Mientras maqueta un libro enorme Sumatra atiende mensajes de vez
/// en cuando: un «responde» suelto reiniciaba la cuenta y el aviso no llegaba.
const COLGADA_RECUPERADA_MS: u64 = 10_000;
/// Estado de una ventana de Sumatra que dejó de responder.
struct Episodio {
    desde: u64,
    ultima_colgada: u64,
    ofrecido: bool,
}
static COLGADAS: Mutex<Option<std::collections::HashMap<usize, Episodio>>> = Mutex::new(None);
static WM_TASKBAR_CREADA: AtomicU32 = AtomicU32::new(0);
/// Gancho de foco (HWINEVENTHOOK como usize; 0 = sin gancho): el
/// mantenimiento lo reinstala si al arrancar falló.
static HOOK_FOCO: AtomicUsize = AtomicUsize::new(0);
/// Atajos que no se pudieron registrar al arrancar (otro programa los tenía):
/// el mantenimiento los reintenta cada minuto.
static ATAJOS_PENDIENTES: Mutex<Vec<(i32, u32, &'static str)>> = Mutex::new(Vec::new());
/// El hilo trabajador sigue vivo. Si muere, el daemon se relanza a sí mismo:
/// sin él cada clic derecho iría al menú nativo con la bandeja en verde.
static TRABAJADOR_VIVO: AtomicBool = AtomicBool::new(false);
static RELANZAR_AL_SALIR: AtomicBool = AtomicBool::new(false);

struct GuardiaTrabajador;
impl Drop for GuardiaTrabajador {
    fn drop(&mut self) {
        TRABAJADOR_VIVO.store(false, Ordering::Relaxed);
    }
}

fn ahora_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

fn liberar_menu(gen: u64) {
    if GENERACION.load(Ordering::Relaxed) == gen {
        MENU_ABIERTO.store(false, Ordering::Relaxed);
    }
}

/// Pausa o reinicio desde la bandeja: nada pendiente debe sobrevivir.
fn limpiar_menu_pendiente() {
    MENU_ABIERTO.store(false, Ordering::Relaxed);
    TRAGAR_SUBIDA.store(false, Ordering::Relaxed);
    PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// Trabajo de disco (tema, verificar) fuera del hilo del gancho: si este hilo
/// se bloquea, Windows puede retirar el WH_MOUSE_LL en silencio.
fn en_segundo_plano(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err() {
            avisar_error("Algo falló en segundo plano (error interno, detalle en el log).".into());
        }
    });
}

fn menu_ocupado() -> bool {
    if !MENU_ABIERTO.load(Ordering::Relaxed) {
        return false;
    }
    if ahora_ms().saturating_sub(MENU_DESDE.load(Ordering::Relaxed)) > MENU_CADUCA_MS {
        MENU_ABIERTO.store(false, Ordering::Relaxed);
        return false;
    }
    true
}

/// Petición de menú al hilo del bucle de mensajes: `TrackPopupMenu` se muestra
/// desde ese hilo (con su cola compartida por AttachThreadInput), igual que
/// en el kit Python; desde el trabajador el teclado no llegaba al menú.
const WM_SHOW_MENU: u32 = WM_USER + 77;
static DAEMON_HWND: AtomicUsize = AtomicUsize::new(0);

struct PendingMenu {
    x: i32,
    y: i32,
    ruta: PathBuf,
    entradas: Vec<crate::extractores::Entrada>,
    indice: usize,
    gen: u64,
    creado: u64,
}

static PENDING_MENU: Mutex<Option<PendingMenu>> = Mutex::new(None);

#[repr(C)]
struct MsllHookStruct {
    pt: POINT,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

fn clase_es(hwnd: HWND, esperada: &str) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    n > 0 && String::from_utf16_lossy(&buf[..n as usize]) == esperada
}

unsafe extern "system" fn proc_hook(codigo: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Camino caliente: solo memoria y dos consultas de clase. Nada de I/O.
    if codigo == 0 {
        if wparam.0 == WM_RBUTTONDOWN as usize && !PAUSADO.load(Ordering::Relaxed) {
            let info = unsafe { &*(lparam.0 as *const MsllHookStruct) };
            let (x, y) = (info.pt.x, info.pt.y);
            let arbol = unsafe { WindowFromPoint(POINT { x, y }) };
            if !arbol.is_invalid() && clase_es(arbol, "SysTreeView32") {
                let raiz = unsafe { GetAncestor(arbol, GA_ROOT) };
                if !raiz.is_invalid() && clase_es(raiz, "SUMATRA_PDF_FRAME") {
                    if menu_ocupado() {
                        // Ya hay un menú en camino: tragar también este clic
                        // para que no asome el menú nativo de Sumatra encima.
                        TRAGAR_RAIZ.store(raiz.0 as usize, Ordering::Relaxed);
                        TRAGAR_SUBIDA.store(true, Ordering::Relaxed);
                        return LRESULT(1);
                    }
                    let gen = GENERACION.load(Ordering::Relaxed) + 1;
                    let desde = ahora_ms();
                    let enviado = TX_TAREAS.get().is_some_and(|tx| {
                        tx.try_send(Tarea::Anticlick {
                            x,
                            y,
                            arbol: arbol.0 as usize,
                            raiz: raiz.0 as usize,
                            gen,
                            desde,
                        })
                        .is_ok()
                    });
                    // Solo se marca y se traga si la tarea llegó al trabajador;
                    // si no (cola llena, trabajador caído) el clic pasa a Sumatra
                    // en vez de dejar el menú bloqueado para siempre.
                    if enviado {
                        GENERACION.store(gen, Ordering::Relaxed);
                        MENU_DESDE.store(desde, Ordering::Relaxed);
                        MENU_ABIERTO.store(true, Ordering::Relaxed);
                        TRAGAR_RAIZ.store(raiz.0 as usize, Ordering::Relaxed);
                        TRAGAR_SUBIDA.store(true, Ordering::Relaxed);
                        return LRESULT(1); // nuestro: que no salga el menú de Sumatra
                    }
                }
            }
        } else if wparam.0 == WM_RBUTTONUP as usize && TRAGAR_SUBIDA.swap(false, Ordering::Relaxed) {
            let info = unsafe { &*(lparam.0 as *const MsllHookStruct) };
            let bajo = unsafe { WindowFromPoint(info.pt) };
            let raiz = if bajo.is_invalid() { 0 } else { unsafe { GetAncestor(bajo, GA_ROOT) }.0 as usize };
            if raiz != 0 && raiz == TRAGAR_RAIZ.load(Ordering::Relaxed) {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, codigo, wparam, lparam) }
}

fn modulo_actual() -> windows::Win32::Foundation::HINSTANCE {
    let m = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) };
    windows::Win32::Foundation::HINSTANCE(m.map(|h| h.0).unwrap_or(std::ptr::null_mut()))
}

fn instalar_hook() -> bool {
    let hmod = modulo_actual();
    match unsafe {
        SetWindowsHookExW(WH_MOUSE_LL, Some(proc_hook), Some(hmod), 0)
    } {
        Ok(nuevo) => {
            let mut guard = HOOK.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(viejo) = guard.replace(HookSeguro(nuevo)) {
                unsafe {
                    let _ = UnhookWindowsHookEx(viejo.0);
                }
            }
            true
        }
        Err(_) => false,
    }
}

fn desinstalar_hook() {
    let mut guard = HOOK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = guard.take() {
        unsafe {
            let _ = UnhookWindowsHookEx(h.0);
        }
    }
}

#[repr(C)]
struct KbdllHookStruct {
    vk_code: u32,
    scan_code: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

fn sumatra_en_primer_plano() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() {
        return false;
    }
    let raiz = unsafe { GetAncestor(fg, GA_ROOT) };
    !raiz.is_invalid() && clase_es(raiz, "SUMATRA_PDF_FRAME")
}

const ATAJOS: [(i32, u32, &str); 3] = [(HOTKEY_COPIAR, VK_C, "Ctrl+Alt+C"), (HOTKEY_INDICE, VK_T, "Ctrl+Alt+T"), (HOTKEY_TEMA, VK_D, "Ctrl+Alt+D")];

fn bit_atajo(id: i32) -> u32 {
    1u32 << (id - 1)
}

unsafe extern "system" fn proc_teclado(codigo: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // Camino caliente: solo atómicos y estado de teclas. Nada de I/O.
    let mascara = ATAJOS_POR_GANCHO.load(Ordering::Relaxed);
    if codigo == 0 && mascara != 0 {
        let info = unsafe { &*(lparam.0 as *const KbdllHookStruct) };
        let mensaje = wparam.0 as u32;
        let pulsada = |vk: i32| unsafe { GetAsyncKeyState(vk) } < 0;
        if mensaje == 0x0100 || mensaje == 0x0104 {
            // WM_KEYDOWN / WM_SYSKEYDOWN (con Alt llega como SYS)
            if TECLA_TRAGADA.load(Ordering::Relaxed) == info.vk_code {
                return LRESULT(1); // autorrepetición del atajo ya atendido
            }
            for (id, vk, _) in ATAJOS {
                if mascara & bit_atajo(id) != 0
                    && info.vk_code == vk
                    && pulsada(0x11) // Ctrl
                    && pulsada(0x12) // Alt
                    && !pulsada(0x10) // sin Mayús
                    && !pulsada(0x5B)
                    && !pulsada(0x5C)
                    && sumatra_en_primer_plano()
                {
                    let destino = DAEMON_HWND.load(Ordering::Relaxed);
                    if destino != 0 {
                        TECLA_TRAGADA.store(vk, Ordering::Relaxed);
                        let _ = unsafe {
                            PostMessageW(Some(crate::arbol_sumatra::hw(destino)), WM_HOTKEY, WPARAM(id as usize), LPARAM(0))
                        };
                        return LRESULT(1);
                    }
                }
            }
        } else if (mensaje == 0x0101 || mensaje == 0x0105)
            && TECLA_TRAGADA.load(Ordering::Relaxed) == info.vk_code
        {
            TECLA_TRAGADA.store(0, Ordering::Relaxed);
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, codigo, wparam, lparam) }
}

fn instalar_teclado() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::WH_KEYBOARD_LL;
    match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc_teclado), Some(modulo_actual()), 0) } {
        Ok(nuevo) => {
            let mut guard = HOOK_TECLADO.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(viejo) = guard.replace(HookSeguro(nuevo)) {
                unsafe {
                    let _ = UnhookWindowsHookEx(viejo.0);
                }
            }
            true
        }
        Err(_) => false,
    }
}

fn desinstalar_teclado() {
    if let Some(h) = HOOK_TECLADO.lock().unwrap_or_else(|e| e.into_inner()).take() {
        unsafe {
            let _ = UnhookWindowsHookEx(h.0);
        }
    }
}

/// Mutex de instancia única del daemon. None si ya hay otro corriendo.
fn mutex_daemon() -> Option<HANDLE> {
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::System::Threading::CreateMutexW;
    match unsafe { CreateMutexW(None, false, w!("Local\\SumatraLibraDaemonMutex")) } {
        Ok(mango) => {
            if unsafe { GetLastError() }.0 == 183 {
                unsafe {
                    let _ = CloseHandle(mango);
                }
                None
            } else {
                Some(mango)
            }
        }
        Err(_) => None,
    }
}

use windows::Win32::Foundation::CloseHandle;

/// ¿Hay un daemon vivo (mutex presente)?
pub fn daemon_vivo() -> bool {
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
    match unsafe {
        OpenMutexW(
            SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), // SYNCHRONIZE
            false,
            w!("Local\\SumatraLibraDaemonMutex"),
        )
    } {
        Ok(mango) => {
            unsafe {
                let _ = CloseHandle(mango);
            }
            true
        }
        Err(_) => false,
    }
}

/// Si no hay daemon, lo arranca (sin ventana de consola).
/// Si la ventana oculta del daemon no atiende mensajes en 5 s (colgado),
/// cierra ese proceso y devuelve true. Así la vigía puede relanzarlo: el
/// mutex solo dice que existe, no que funciona.
pub fn terminar_si_colgado() -> bool {
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK};
    let clase: Vec<u16> = CLASE_DAEMON.encode_utf16().chain(std::iter::once(0)).collect();
    let Ok(ventana) = (unsafe { FindWindowW(PCWSTR(clase.as_ptr()), PCWSTR::null()) }) else {
        return false;
    };
    let mut resultado = 0usize;
    let responde = unsafe {
        SendMessageTimeoutW(ventana, 0, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 5000, Some(&mut resultado))
    };
    if responde.0 != 0 {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(ventana, Some(&mut pid)) };
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    unsafe {
        let Ok(proceso) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) else {
            return false;
        };
        let ok = TerminateProcess(proceso, 3).is_ok();
        let _ = WaitForSingleObject(proceso, 5000);
        let _ = CloseHandle(proceso);
        ok
    }
}

pub fn asegurar_daemon() {
    if daemon_vivo() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        spawn_sin_consola(&exe, &["daemon"]);
    }
}

fn spawn_sin_consola(exe: &PathBuf, args: &[&str]) {
    let _ = crate::entorno::lanzar_suelto(exe, args);
}

fn ajustes_instalado() -> PathBuf {
    crate::entorno::sumatra_ajustes(crate::entorno::sumatra_instalado().as_deref())
}

fn avisar_ok(texto: String) {
    crate::registro::registrar(&texto);
    crate::bandeja::aviso("Sumatra Libra", &texto, false);
}

fn avisar_error(texto: String) {
    crate::registro::registrar(&format!("error: {texto}"));
    crate::bandeja::aviso("Sumatra Libra", &texto, true);
}

/// Un pánico no puede cruzar `extern "system"` (abortaría el proceso): se
/// atrapa, se anota y el daemon sigue.
unsafe extern "system" fn proc_daemon(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match std::panic::catch_unwind(|| unsafe { proc_daemon_interno(hwnd, msg, wparam, lparam) }) {
        Ok(r) => r,
        Err(_) => {
            MENU_ABIERTO.store(false, Ordering::Relaxed);
            crate::registro::registrar(&format!("error: pánico atendiendo el mensaje 0x{msg:X}; el daemon sigue"));
            LRESULT(0)
        }
    }
}

unsafe fn proc_daemon_interno(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
    match msg {
        WM_HOTKEY => {
            match wparam.0 as i32 {
                HOTKEY_COPIAR => {
                    if let Ok(exe) = std::env::current_exe() {
                        spawn_sin_consola(&exe, &["copiar-capitulo"]);
                    }
                }
                HOTKEY_INDICE => {
                    if let Some(tx) = TX_TAREAS.get() {
                        let _ = tx.try_send(Tarea::CopiarIndice);
                    }
                }
                HOTKEY_TEMA => en_segundo_plano(|| {
                    let _turno = TEMA_EN_CURSO.lock().unwrap_or_else(|e| e.into_inner());
                    let ruta = ajustes_instalado();
                    match crate::temas::ciclar_en(&ruta, &crate::temas::OpcionesTema::default()) {
                        Ok(kind) => avisar_ok(format!("Tema Sumatra Libra: {}", kind.descripcion())),
                        Err(e) => avisar_error(e),
                    }
                }),
                _ => {}
            }
            LRESULT(0)
        }
        x if x == WM_TRAYICON => {
            let msg_raton = lparam.0 as u32 & 0xFFFF;
            if msg_raton == WM_RBUTTONUP || msg_raton == 0x007B {
                let mut punto = POINT { x: 0, y: 0 };
                unsafe {
                    let _ = GetCursorPos(&mut punto);
                }
                if let Some(comando) = crate::bandeja::mostrar_menu(hwnd, punto.x, punto.y) {
                    manejar_comando_bandeja(hwnd, comando);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_GANCHO => {
            if !crate::bandeja::instalada() && crate::bandeja::instalar(hwnd).is_ok() {
                crate::registro::registrar("bandeja: icono repuesto (mantenimiento)");
                if PAUSADO.load(Ordering::Relaxed) {
                    crate::bandeja::cambiar_paleta(crate::icono::Paleta::Atenuado);
                }
            }
            if !PAUSADO.load(Ordering::Relaxed) && !instalar_hook() {
                crate::registro::registrar("error: no pude reinstalar el gancho (mantenimiento)");
                crate::bandeja::cambiar_paleta(crate::icono::Paleta::Error);
            }
            if HOOK_FOCO.load(Ordering::Relaxed) == 0 {
                let h = crate::win32_focus::instalar();
                if !h.is_invalid() {
                    HOOK_FOCO.store(h.0 as usize, Ordering::Relaxed);
                    crate::registro::registrar("gancho de foco instalado (mantenimiento)");
                }
            }
            registrar_atajos(hwnd, false);
            if !TRABAJADOR_VIVO.load(Ordering::Relaxed) {
                crate::registro::registrar("error: el hilo trabajador murió; relanzo el daemon");
                RELANZAR_AL_SALIR.store(true, Ordering::Relaxed);
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        x if x != 0 && x == WM_TASKBAR_CREADA.load(Ordering::Relaxed) => {
            // Explorer se reinició: la bandeja perdió nuestro icono.
            crate::bandeja::quitar();
            let _ = crate::bandeja::instalar(hwnd);
            if PAUSADO.load(Ordering::Relaxed) {
                crate::bandeja::cambiar_paleta(crate::icono::Paleta::Atenuado);
            }
            crate::registro::registrar("bandeja: icono repuesto tras reiniciarse Explorer");
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            // PBT_APMRESUMEAUTOMATIC (0x12): tras suspensión/hibernación el
            // gancho puede haberse perdido; solo entonces se reinstala.
            if wparam.0 == 0x12 && !PAUSADO.load(Ordering::Relaxed) {
                if instalar_hook() {
                    crate::registro::registrar("gancho reinstalado tras reanudar");
                }
            }
            LRESULT(1)
        }
        x if x == WM_SHOW_MENU => {
            // Menú contextual en el hilo del bucle (el del mensaje): aquí el
            // teclado llega al TrackPopupMenu como en el kit Python.
            let pendiente = PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(p) = pendiente {
                let gen = p.gen;
                let titulo = p.entradas.get(p.indice).map(|e| e.titulo.clone()).unwrap_or_default();
                // En pausa (pedida mientras se leía el libro) el menú ya no sale.
                let eleccion = if PAUSADO.load(Ordering::Relaxed) {
                    Ok(None)
                } else {
                    crate::arbol_sumatra::mostrar_menu(p.x, p.y, &titulo)
                };
                match eleccion {
                    Ok(Some(opcion)) => {
                        std::thread::spawn(move || {
                            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ejecutar_opcion_menu(p, opcion))).is_err() {
                                avisar_error("Algo falló copiando ese capítulo (error interno, detalle en el log).".into());
                            }
                        });
                    }
                    Ok(None) => {}
                    Err(e) => avisar_error(e),
                }
                liberar_menu(gen);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_COPIAR);
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_INDICE);
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_TEMA);
            }
            crate::bandeja::quitar();
            desinstalar_hook();
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Ventanas principales de Sumatra abiertas ahora.
fn ventanas_sumatra() -> Vec<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    unsafe extern "system" fn una(h: HWND, datos: LPARAM) -> windows::core::BOOL {
        let lista = unsafe { &mut *(datos.0 as *mut Vec<HWND>) };
        if crate::win32_focus::es_sumatra(h) {
            lista.push(h);
        }
        windows::core::BOOL(1)
    }
    let mut lista: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(una), LPARAM(&mut lista as *mut _ as isize));
    }
    lista
}

/// Una pasada del vigía: lleva la cuenta de cuánto lleva colgada cada
/// ventana y, a los 20 s, lanza `rescate` (proceso aparte: su diálogo no
/// frena el bucle del daemon). Una vez por episodio: si vuelve a responder,
/// la cuenta se borra y un cuelgue posterior vuelve a avisar.
fn vigilar_colgadas() {
    let ahora = ahora_ms();
    let ventanas = ventanas_sumatra();
    let mut lanzar: Vec<(usize, u64)> = Vec::new();
    let mut nuevas: Vec<usize> = Vec::new();
    {
        let mut guard = COLGADAS.lock().unwrap_or_else(|e| e.into_inner());
        let mapa = guard.get_or_insert_with(Default::default);
        mapa.retain(|h, _| ventanas.iter().any(|v| v.0 as usize == *h));
        for v in ventanas {
            let clave = v.0 as usize;
            if crate::guardia::colgada(v) {
                let e = mapa.entry(clave).or_insert_with(|| {
                    nuevas.push(clave);
                    Episodio { desde: ahora, ultima_colgada: ahora, ofrecido: false }
                });
                e.ultima_colgada = ahora;
                if !e.ofrecido && ahora.saturating_sub(e.desde) >= COLGADA_AVISO_MS {
                    e.ofrecido = true;
                    lanzar.push((clave, (ahora - e.desde) / 1000));
                }
            } else if mapa
                .get(&clave)
                .is_some_and(|e| ahora.saturating_sub(e.ultima_colgada) >= COLGADA_RECUPERADA_MS)
            {
                mapa.remove(&clave);
            }
        }
    }
    for h in nuevas {
        crate::registro::registrar(&format!("vigía: ventana 0x{h:X} dejó de responder; cuento"));
    }
    for (h, s) in lanzar {
        crate::registro::registrar(&format!("vigía: ventana 0x{h:X} sin responder hace {s} s"));
        if let Ok(exe) = std::env::current_exe() {
            let (hs, ss) = (h.to_string(), s.to_string());
            spawn_sin_consola(&exe, &["rescate", &hs, &ss]);
        }
    }
}

fn manejar_comando_bandeja(hwnd: HWND, comando: crate::bandeja::ComandoBandeja) {
    use crate::bandeja::ComandoBandeja as C;
    match comando {
        C::Abrir => {
            if let Ok(exe) = std::env::current_exe() {
                spawn_sin_consola(&exe, &["lanzar"]);
            }
        }
        C::Recientes => {
            if let Ok(exe) = std::env::current_exe() {
                spawn_sin_consola(&exe, &["recientes"]);
            }
        }
        C::Tema(kind) => en_segundo_plano(move || {
            let _turno = TEMA_EN_CURSO.lock().unwrap_or_else(|e| e.into_inner());
            let ruta = ajustes_instalado();
            match crate::temas::aplicar_en(&ruta, kind, &crate::temas::OpcionesTema::default()) {
                Ok(_) => avisar_ok(format!("Tema Sumatra Libra: {}", kind.descripcion())),
                Err(e) => avisar_error(e),
            }
        }),
        C::Pausar => {
            let pausar = !PAUSADO.load(Ordering::Relaxed);
            PAUSADO.store(pausar, Ordering::Relaxed);
            limpiar_menu_pendiente();
            crate::bandeja::marcar_pausa(pausar);
            if pausar {
                desinstalar_hook();
                crate::bandeja::cambiar_paleta(crate::icono::Paleta::Atenuado);
                avisar_ok("Clic derecho en pausa: Sumatra usa su menú normal".to_string());
            } else {
                let ok = instalar_hook();
                crate::bandeja::cambiar_paleta(if ok { crate::icono::Paleta::Verde } else { crate::icono::Paleta::Error });
                avisar_ok("Clic derecho en el índice activo otra vez".to_string());
            }
        }
        C::ReiniciarGancho => {
            PAUSADO.store(false, Ordering::Relaxed);
            limpiar_menu_pendiente();
            crate::bandeja::marcar_pausa(false);
            if instalar_hook() {
                crate::bandeja::cambiar_paleta(crate::icono::Paleta::Verde);
                avisar_ok("Gancho del índice reinstalado".to_string());
            } else {
                avisar_error("No pude reinstalar el gancho del índice".to_string());
            }
        }
        C::Verificar => en_segundo_plano(|| {
            let exe = std::env::current_exe().unwrap_or_default();
            let chequeos = crate::instalador::verificar_real(&exe);
            let ok = chequeos.iter().filter(|c| c.ok).count();
            for c in &chequeos {
                crate::registro::registrar(&format!("verificar {} {} — {}", if c.ok { "OK" } else { "FALLO" }, c.nombre, c.detalle));
            }
            if ok == chequeos.len() {
                avisar_ok(format!("Verificar: {ok}/{} OK", chequeos.len()));
            } else {
                avisar_error(format!("Verificar: {ok}/{} OK (detalle en el log)", chequeos.len()));
            }
        }),
        C::AbrirLog => {
            let log = crate::registro::ruta_log();
            if let Some(padre) = log.parent() {
                let _ = std::fs::create_dir_all(padre);
            }
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(&log);
            abrir_con_shellexecute(&log);
        }
        C::Salir => unsafe {
            let _ = DestroyWindow(hwnd);
        },
    }
}

fn abrir_con_shellexecute(ruta: &PathBuf) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;
    let ruta_w: Vec<u16> = ruta.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(ruta_w.as_ptr()), None, None, SW_SHOW);
    }
}

// ------------------------------------------------------------------ trabajador

fn entregar(texto: String, ruta: &std::path::Path, titulo: &str) -> bool {
    let limpio = crate::limpieza::limpiar_texto(&texto);
    match crate::portapapeles::copiar(&limpio) {
        Ok(()) => {
            crate::registro::registrar(&format!("copiado «{titulo}» ({} car.) de {}", limpio.chars().count(), ruta.display()));
            crate::bandeja::aviso(
                "Sumatra Libra",
                &format!("copiado «{titulo}» ({} car.){}", limpio.chars().count(), crate::entorno::nota_homonimos(ruta)),
                false,
            );
            true
        }
        Err(e) => {
            avisar_error(format!("No se pudo copiar al portapapeles:\n{e}"));
            false
        }
    }
}

/// Pide a Sumatra su menú contextual del índice en (x, y) de pantalla.
fn menu_nativo(arbol: HWND, x: i32, y: i32) {
    use windows::Win32::UI::WindowsAndMessaging::WM_CONTEXTMENU;
    let punto = ((x as u32 & 0xFFFF) | ((y as u32 & 0xFFFF) << 16)) as isize;
    unsafe {
        let _ = PostMessageW(Some(arbol), WM_CONTEXTMENU, WPARAM(arbol.0 as usize), LPARAM(punto));
    }
}

fn tarea_anticlick(x: i32, y: i32, arbol_usize: usize, raiz_usize: usize, gen: u64) -> bool {
    let raiz = crate::arbol_sumatra::hw(raiz_usize);
    let Some(titulo_ventana) = crate::arbol_sumatra::titulo_de_ventana(raiz) else {
        avisar_error("No he podido saber qué libro es este.\nAbre el libro en Sumatra y pulsa de nuevo.".into());
        return false;
    };
    let Some(ruta) = crate::guardia::libro_de_titulo(&titulo_ventana)
        .or_else(|| crate::guardia::libro_del_proceso(crate::guardia::pid_de(raiz)))
    else {
        avisar_error("No he podido saber qué libro es este.\nAbre el libro en Sumatra y pulsa de nuevo.".into());
        return false;
    };
    let entradas = match crate::extractores::entradas_de(&ruta) {
        Ok(e) => e,
        Err(e) => {
            avisar_error(format!("No se pudo leer el índice de «{}»:\n{e}", ruta.display()));
            return false;
        }
    };
    let arbol = crate::arbol_sumatra::hw(arbol_usize);
    let fila = match crate::arbol_sumatra::ArbolRemoto::new(arbol) {
        Ok(remoto) => {
            let f = remoto.fila_en(x, y);
            drop(remoto);
            f
        }
        Err(e) => {
            avisar_error(e);
            return false;
        }
    };
    let (texto_fila, posicion, total) = match fila {
        Ok(Some(f)) => f,
        Ok(None) => {
            // Clic en un hueco del lateral: nada que copiar. La bajada ya se
            // tragó, así que se le pide a Sumatra su propio menú (Expandir
            // todo, Contraer…) en ese punto, como si el clic hubiera pasado.
            crate::registro::registrar("clic derecho en un hueco del índice: menú normal de Sumatra");
            menu_nativo(arbol, x, y);
            return false;
        }
        Err(e) => {
            avisar_error(e);
            return false;
        }
    };
    crate::registro::registrar(&format!("fila «{texto_fila}» posición {posicion}/{total}"));
    let titulos: Vec<String> = entradas.iter().map(|e| e.titulo.clone()).collect();
    let Some(indice) = crate::arbol_sumatra::emparejar_fila(&texto_fila, posicion, total, &titulos) else {
        if crate::limpieza::normalizar(&texto_fila)
            == crate::limpieza::normalizar(&ruta.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
        {
            // La fila del libro entero no es un capítulo: menú normal de Sumatra.
            crate::registro::registrar("clic derecho en la fila del libro: menú normal de Sumatra");
            menu_nativo(arbol, x, y);
        } else {
            avisar_error(format!("«{texto_fila}» no es una entrada del índice de este libro.\n(¿Tienes abierto Favoritos en vez del índice?)"));
        }
        return false;
    };
    // El menú lo muestra el hilo del bucle de mensajes (como en el kit
    // Python): el trabajador deja los datos y pide la ventana por mensaje.
    // Devuelve true si el menú quedó pendiente en el bucle.
    {
        let mut pendiente = PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner());
        // Un menú aún sin mostrar no se pisa (saldría otro menú inesperado al
        // cerrar el primero), salvo que sea viejo: su mensaje se perdió.
        if pendiente
            .as_ref()
            .is_some_and(|p| ahora_ms().saturating_sub(p.creado) <= MENU_CADUCA_MS)
        {
            return false;
        }
        *pendiente = Some(PendingMenu { x, y, ruta: ruta.clone(), entradas: entradas.clone(), indice, gen, creado: ahora_ms() });
    }
    // La caducidad cuenta desde que el menú se pide, no desde el clic: un
    // libro lento no debe hacer que un segundo clic pise a este.
    if GENERACION.load(Ordering::Relaxed) == gen {
        MENU_DESDE.store(ahora_ms(), Ordering::Relaxed);
    }
    let destino = DAEMON_HWND.load(Ordering::Relaxed);
    let enviado = destino != 0
        && unsafe { PostMessageW(Some(crate::arbol_sumatra::hw(destino)), WM_SHOW_MENU, WPARAM(0), LPARAM(0)) }.is_ok();
    if !enviado {
        PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner()).take();
        avisar_error("No pude abrir el menú contextual".into());
    }
    enviado
}

/// Ejecuta la opción elegida en el menú (hilo aparte, ya con el menú cerrado).
fn ejecutar_opcion_menu(pendiente: PendingMenu, opcion: crate::arbol_sumatra::OpcionMenu) {
    let ruta = pendiente.ruta;
    let entradas = pendiente.entradas;
    let indice = pendiente.indice;
    let opciones = crate::extractores::OpcionesExtraccion::default();
    use crate::arbol_sumatra::OpcionMenu as O;
    let titulo = entradas[indice].titulo.clone();
    match opcion {
        O::CopiarCapitulo | O::CopiarSoloSeccion => {
            let incluir_hijos = opcion == O::CopiarCapitulo;
            let resultado = if incluir_hijos {
                crate::extractores::texto_capitulo(&ruta, &entradas, indice, &opciones)
            } else {
                crate::extractores::texto_seccion(&ruta, &entradas, indice, &opciones)
            };
            match resultado {
                Ok(texto) if !texto.trim().is_empty() && texto.trim() != titulo.trim() => {
                    entregar(texto, &ruta, &titulo);
                }
                Ok(_) => avisar_error(format!("«{titulo}» no trae texto legible.\nSu entrada del índice no apunta a contenido copiable.")),
                Err(e) => avisar_error(format!("No se pudo leer el capítulo de «{}»:\n{e}", ruta.display())),
            }
        }
        O::CopiarRangoPaginas => {
            match crate::selector::pedir_texto("Copiar rango de páginas", "Páginas (ej. 12-30):") {
                Some(rango_texto) => match parsear_rango(&rango_texto) {
                    Some((ini, fin)) => {
                        match crate::extractores::texto_rango_paginas(&ruta, ini, fin, &opciones) {
                            Ok(texto) if !texto.trim().is_empty() => {
                                entregar(texto, &ruta, &format!("páginas {ini}-{fin}"));
                            }
                            Ok(_) => avisar_error("Ese rango de páginas no trae texto legible.".into()),
                            Err(e) => avisar_error(e),
                        }
                    }
                    None => avisar_error("No entendí el rango: escribe algo como 12-30.".into()),
                },
                None => {}
            }
        }
        O::CopiarIndiceCompleto => {
            let texto = crate::extractores::a_texto(&entradas);
            if texto.is_empty() {
                avisar_error("Este libro no trae índice de capítulos.".into());
            } else if let Err(e) = crate::portapapeles::copiar(&texto) {
                avisar_error(format!("No se pudo copiar al portapapeles:\n{e}"));
            } else {
                let n = texto.lines().count();
                avisar_ok(format!("Índice copiado: {n} entradas{}", crate::entorno::nota_homonimos(&ruta)));
            }
        }
    }
}

/// «12-30», «12–30» o «12» → (ini, fin) 1-based.
pub fn parsear_rango(texto: &str) -> Option<(u32, u32)> {
    let limpio = texto.trim().replace('–', "-").replace('—', "-").replace(' ', "");
    if limpio.is_empty() {
        return None;
    }
    match limpio.split_once('-') {
        Some((a, b)) => {
            let ini: u32 = a.parse().ok()?;
            let fin: u32 = b.parse().ok()?;
            if ini == 0 || fin < ini {
                None
            } else {
                Some((ini, fin))
            }
        }
        None => {
            let n: u32 = limpio.parse().ok()?;
            if n == 0 { None } else { Some((n, n)) }
        }
    }
}

fn tarea_copiar_indice() {
    let Some(ruta) = crate::win32_focus::libro_actual() else {
        avisar_error("No he podido saber qué libro tienes abierto en Sumatra.\nAbre el libro y vuelve a pulsar Ctrl+Alt+T.".into());
        return;
    };
    let entradas = match crate::extractores::entradas_de(&ruta) {
        Ok(e) => e,
        Err(e) => {
            avisar_error(format!("No se pudo leer el índice de «{}»:\n{e}", ruta.display()));
            return;
        }
    };
    let texto = crate::extractores::a_texto(&entradas);
    if texto.is_empty() {
        avisar_error("Este libro no trae índice de capítulos.".into());
        return;
    }
    match crate::portapapeles::copiar(&texto) {
        Ok(()) => avisar_ok(format!("Índice copiado: {} entradas{}", texto.lines().count(), crate::entorno::nota_homonimos(&ruta))),
        Err(e) => avisar_error(format!("No se pudo copiar al portapapeles:\n{e}")),
    }
}

fn bucle_trabajador(rx: Receiver<Tarea>) {
    let _guardia = GuardiaTrabajador;
    while let Ok(tarea) = rx.recv() {
        // Un libro raro que haga entrar en pánico al extractor no debe matar
        // el hilo: sin él, cada clic derecho posterior se perdería en silencio.
        let resultado = std::panic::catch_unwind(|| match tarea {
            Tarea::Anticlick { x, y, arbol, raiz, gen, desde } => {
                // Un clic que esperó en la cola más de lo razonable, o que
                // llegó con el clic derecho ya en pausa, se descarta: su menú
                // saldría fuera de contexto, quizá con otro libro delante.
                let vigente = !PAUSADO.load(Ordering::Relaxed)
                    && ahora_ms().saturating_sub(desde) <= MENU_CADUCA_MS;
                // Si el menú quedó pendiente, lo libera el hilo del bucle
                // cuando el menú se cierra; si no hubo menú, se libera aquí.
                if !vigente || !tarea_anticlick(x, y, arbol, raiz, gen) {
                    liberar_menu(gen);
                }
            }
            Tarea::CopiarIndice => tarea_copiar_indice(),
        });
        if resultado.is_err() {
            MENU_ABIERTO.store(false, Ordering::Relaxed);
            avisar_error("Algo falló leyendo ese libro (error interno, detalle en el log).".into());
        }
    }
}

// ------------------------------------------------------------------ bucle principal

/// Ejecuta el daemon: devuelve el código de salida (0 = cerrado limpio,
/// 1 = ya había otro daemon).
pub fn daemon() -> i32 {
    let Some(mango_mutex) = mutex_daemon() else {
        crate::registro::registrar("daemon: ya hay otra instancia; salgo sin tocar nada");
        return 1;
    };
    // Todo pánico queda en el log: si el daemon muere, que se sepa por qué.
    let previo = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        crate::registro::registrar(&format!("pánico: {info}"));
        previo(info);
    }));
    let (tx, rx) = std::sync::mpsc::sync_channel::<Tarea>(64);
    let _ = TX_TAREAS.set(tx);
    TRABAJADOR_VIVO.store(true, Ordering::Relaxed);
    std::thread::spawn(move || bucle_trabajador(rx));
    reparar_registro_si_se_movio();

    // Ventana oculta dueña de hotkeys y de la bandeja.
    let mut wc: WNDCLASSW = unsafe { std::mem::zeroed() };
    wc.lpfnWndProc = Some(proc_daemon);
    wc.hInstance = modulo_actual();
    let clase_w: Vec<u16> = CLASE_DAEMON.encode_utf16().chain(std::iter::once(0)).collect();
    let clase_w: &'static [u16] = Box::leak(clase_w.into_boxed_slice());
    wc.lpszClassName = PCWSTR(clase_w.as_ptr());
    unsafe {
        RegisterClassW(&wc);
    }
    let hwnd = match unsafe {
        windows::Win32::UI::WindowsAndMessaging::CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            PCWSTR(clase_w.as_ptr()),
            w!("Sumatra Libra"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(modulo_actual()),
            None,
        )
    } {
        Ok(h) => h,
        Err(e) => {
            crate::registro::registrar(&format!("daemon: no pude crear la ventana oculta: {e}"));
            unsafe {
                let _ = CloseHandle(mango_mutex);
            }
            return 1;
        }
    };

    DAEMON_HWND.store(hwnd.0 as usize, Ordering::Relaxed);
    let hook_foco = crate::win32_focus::instalar();
    if hook_foco.is_invalid() {
        crate::registro::registrar("aviso: gancho de foco no instalado; se reintenta cada minuto");
    } else {
        HOOK_FOCO.store(hook_foco.0 as usize, Ordering::Relaxed);
    }
    // En un hilo aparte: con Sumatra ocupado, WM_SETICON puede tardar
    // segundos y este hilo es el que atiende al gancho del ratón.
    std::thread::spawn(crate::win32_focus::aplicar_a_todas);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{RegisterWindowMessageW, SetTimer};
        WM_TASKBAR_CREADA.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        let _ = SetTimer(Some(hwnd), TIMER_GANCHO, TIMER_GANCHO_MS, None);
    }
    std::thread::spawn(|| loop {
        std::thread::sleep(VIGIA_INTERVALO);
        vigilar_colgadas();
    });
    let gancho_ok = instalar_hook();
    if !gancho_ok {
        crate::registro::registrar("daemon: no pude vigilar el clic derecho en el índice");
    }
    let _ = crate::bandeja::instalar(hwnd);

    *ATAJOS_PENDIENTES.lock().unwrap_or_else(|e| e.into_inner()) = ATAJOS.to_vec();
    crate::registro::registrar(&format!(
        "daemon en marcha (pid {}), gancho: {gancho_ok}",
        std::process::id()
    ));
    registrar_atajos(hwnd, true);

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        // 0 = WM_QUIT; -1 = error (con as_bool() el -1 giraría sin fin).
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if r == 0 || r == -1 {
            crate::registro::registrar(&format!(
                "daemon: fin del bucle ({}), pid {}",
                if r == 0 { "WM_QUIT" } else { "error de GetMessageW" },
                std::process::id()
            ));
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    desinstalar_hook();
    desinstalar_teclado();
    unsafe {
        let foco = HOOK_FOCO.swap(0, Ordering::Relaxed);
        if foco != 0 {
            let _ = windows::Win32::UI::Accessibility::UnhookWinEvent(
                windows::Win32::UI::Accessibility::HWINEVENTHOOK(foco as *mut core::ffi::c_void),
            );
        }
        let _ = CloseHandle(mango_mutex);
    }
    if RELANZAR_AL_SALIR.load(Ordering::Relaxed) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = crate::entorno::lanzar_suelto(&exe, &["daemon"]);
        }
    }
    0
}

/// Registra los atajos pendientes. Al arrancar avisa de los que otro
/// programa tiene ocupados; después los reintenta en silencio cada minuto.
fn registrar_atajos(hwnd: HWND, primera_vez: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey};
    let modificadores = HOT_KEY_MODIFIERS(0x4003); // MOD_CONTROL|MOD_ALT|MOD_NOREPEAT
    let mut pendientes = ATAJOS_PENDIENTES.lock().unwrap_or_else(|e| e.into_inner());
    if pendientes.is_empty() {
        return;
    }
    let mut fallidos: Vec<&str> = Vec::new();
    pendientes.retain(|&(id, vk, nombre)| {
        if unsafe { RegisterHotKey(Some(hwnd), id, modificadores, vk) }.is_ok() {
            ATAJOS_POR_GANCHO.fetch_and(!bit_atajo(id), Ordering::Relaxed);
            if !primera_vez {
                crate::registro::registrar(&format!("atajo {nombre} registrado (mantenimiento)"));
            }
            false
        } else {
            ATAJOS_POR_GANCHO.fetch_or(bit_atajo(id), Ordering::Relaxed);
            fallidos.push(nombre);
            true
        }
    });
    // Los atajos ocupados van por el gancho de teclado (solo con Sumatra
    // delante); si ya no queda ninguno, el gancho sobra.
    let hay_gancho = HOOK_TECLADO.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    if ATAJOS_POR_GANCHO.load(Ordering::Relaxed) == 0 {
        if hay_gancho {
            desinstalar_teclado();
        }
    } else if !hay_gancho && !instalar_teclado() {
        crate::registro::registrar("error: no pude instalar el gancho de teclado de respaldo");
    }
    if primera_vez && !fallidos.is_empty() {
        let texto = format!(
            "{} lo tiene otro programa: en Sumatra funciona igual; fuera de Sumatra sigue siendo de ese programa.",
            fallidos.join(", ")
        );
        crate::registro::registrar(&format!("aviso: {texto}"));
        crate::bandeja::aviso("Sumatra Libra", &texto, false);
    }
}

/// Si el kit se movió de carpeta, el «Abrir con» apunta al exe viejo: el
/// daemon lo corrige al arrancar (solo si el programa ya estaba registrado).
fn reparar_registro_si_se_movio() {
    let Ok(exe) = std::env::current_exe() else { return };
    if crate::programa::existe() && !crate::programa::registrado(&exe) {
        match crate::instalador::registrar_programa(&exe) {
            Ok(()) => crate::registro::registrar(&format!("«Abrir con» actualizado a {}", exe.display())),
            Err(e) => crate::registro::registrar(&format!("error: no pude actualizar «Abrir con»: {e}")),
        }
    }
}
