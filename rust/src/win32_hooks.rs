//! Daemon bajo demanda (y opcionalmente `--residente`): hilo de mensajes con
//! el gancho `WH_MOUSE_LL` y los atajos `Ctrl+Alt+C/T/D` activos solo mientras
//! Sumatra está en primer plano. El callback del gancho SOLO clasifica el clic
//! (WindowFromPoint + clases) y entrega (x, y, HWNDs) por un canal `mpsc`:
//! ni I/O, ni extracción, ni esperas dentro — vuelve en microsegundos. En modo
//! bajo demanda (por defecto), el proceso se cierra solo al cerrarse la última
//! ventana de Sumatra (0 procesos, 0 hooks y 0 icono en bandeja al no leer).

use std::path::{Path, PathBuf};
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
    /// Ctrl+Alt+T: `raiz` es la ventana de Sumatra capturada al pulsar; el
    /// trabajador resuelve el libro sobre ella, no sobre la que esté al
    /// frente cuando la tarea salga de la cola.
    CopiarIndice { raiz: usize },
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
/// Bits por tecla (ver `bit_tecla`) cuyo atajo por gancho ya se atendió: se
/// tragan su autorrepetición y su subida. Por bits, no un solo VK: mantener
/// pulsado Ctrl+Alt+C y pulsar T no debe liberar la autorrepetición de C.
static TECLA_TRAGADA: AtomicU32 = AtomicU32::new(0);
static MENU_ABIERTO: AtomicBool = AtomicBool::new(false);
/// Hay un popup de TrackPopupMenu en pantalla ahora mismo. Mientras dura,
/// ningún mensaje WM_SHOW_MENU reentrante abre otro popup encima, y la
/// caducidad de `MENU_ABIERTO` no desbloquea un clic nuevo (pasados 20 s con
/// el menú abierto a la vista, el segundo clic abría un segundo popup).
static MENU_EN_PANTALLA: AtomicBool = AtomicBool::new(false);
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
/// El gancho falló al instalarse en el último intento y dejó la bandeja en rojo;
/// permite restaurar a verde en cuanto el mantenimiento logre reinstalarlo.
static GANCHO_EN_ERROR: AtomicBool = AtomicBool::new(false);
/// Temporizador de mantenimiento (cada minuto): vigila la salud del hilo
/// trabajador y el gancho de foco. Ya no reinstala `WH_MOUSE_LL` cada minuto
/// de forma ciega; solo lo recupera si falló (`GANCHO_EN_ERROR`) o tras
/// reanudar de suspensión (`WM_POWERBROADCAST`).
const TIMER_GANCHO: usize = 7;
const TIMER_GANCHO_MS: u32 = 60_000;
/// Temporizador corto para esperar a que el botón derecho esté suelto antes
/// de abrir el TrackPopupMenu (ver handler de WM_SHOW_MENU).
const TIMER_MENU_SOLTAR: usize = 9;

fn boton_derecho_pulsado() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // Bit más significativo de GetAsyncKeyState = tecla pulsada ahora.
    (unsafe { GetAsyncKeyState(0x02) } as u16) & 0x8000 != 0 // VK_RBUTTON = 0x02
}
/// Vigía de ventanas de Sumatra colgadas y de auto-cierre en modo bajo demanda.
const VIGIA_INTERVALO: std::time::Duration = std::time::Duration::from_secs(2);
/// Espera inicial al arrancar bajo demanda antes de concluir que Sumatra nunca
/// abrió ventana (cubre EPUBs grandes que tardan varios segundos en dibujarse).
const GRACIA_ARRANQUE_MS: u64 = 15_000;
/// Espera tras cerrarse la última ventana de Sumatra antes de salir del daemon
/// (evita cerrar y relanzar si el usuario cambia rápido de libro).
const GRACIA_CIERRE_MS: u64 = 5_000;
/// Si el daemon corre en modo residente (`--residente`) no se autocierra.
static MODO_RESIDENTE: AtomicBool = AtomicBool::new(false);
/// Señal para detener limpiamente el hilo vigía al salir del bucle principal.
static DETENER_VIGIA: AtomicBool = AtomicBool::new(false);
/// Si los atajos `Ctrl+Alt+C/T/D` están actualmente registrados (solo cuando
/// Sumatra está en primer plano).
static ATAJOS_ACTIVOS: AtomicBool = AtomicBool::new(false);
/// Mensaje interno: cambio de foco notificado desde `win32_focus`.
const WM_FOCO_CAMBIO: u32 = WM_USER + 78;
/// Mensaje interno: auto-cierre limpio porque ya no quedan ventanas de Sumatra.
const WM_AUTOCIERRE: u32 = WM_USER + 79;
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
/// Inicio (ms, GetTickCount64) de la tarea que el trabajador atiende ahora;
/// 0 = no hay tarea. Junto a `ULTIMO_LATIDO` permite detectar una tarea
/// bloqueada aunque el hilo siga vivo.
static TAREA_DESDE: AtomicU64 = AtomicU64::new(0);
/// Último latido del trabajador: se marca al empezar y al terminar cada tarea.
static ULTIMO_LATIDO: AtomicU64 = AtomicU64::new(0);
/// Tope de una tarea del trabajador en producción (las pruebas usan otro).
const TAREA_LIMITE_MS: u64 = 60_000;

struct GuardiaTrabajador;
impl Drop for GuardiaTrabajador {
    fn drop(&mut self) {
        TRABAJADOR_VIVO.store(false, Ordering::Relaxed);
    }
}

fn ahora_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// Línea de una sola pieza para el log de rendimiento: etiqueta, tiempos por
/// etapa en ms y mensajes Win32 de la lectura. Se arma siempre en el hilo
/// trabajador (nunca en el callback del gancho) y solo se anota al terminar
/// la etapa medida; su coste es tres lecturas de reloj por tarea.
fn linea_rendimiento(etiqueta: &str, etapas_ms: &[(&str, u128)], mensajes_win32: u64) -> String {
    let mut linea = format!("rendimiento {etiqueta}:");
    for (nombre, ms) in etapas_ms {
        linea.push_str(&format!(" {nombre}={ms}ms"));
    }
    linea.push_str(&format!(" mensajes_win32={mensajes_win32}"));
    linea
}

/// Deja solo las etapas que llegaron a medirse, en el orden dado: los fallos
/// a mitad de camino anotan lo que tardó lo intentado (`Some`) y omiten lo
/// que nunca se intentó (`None`), sin inventar ceros.
fn etapas_rendimiento(etapas: &[(&'static str, Option<u128>)]) -> Vec<(&'static str, u128)> {
    etapas.iter().filter_map(|(nombre, ms)| ms.map(|v| (*nombre, v))).collect()
}

fn liberar_menu_en(gen: u64, generacion: &AtomicU64, menu_abierto: &AtomicBool) {
    if generacion.load(Ordering::Relaxed) == gen {
        menu_abierto.store(false, Ordering::Relaxed);
    }
}

fn liberar_menu(gen: u64) {
    let _l = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    liberar_menu_en(gen, &GENERACION, &MENU_ABIERTO);
}

/// Libera el menú tras un pánico solo si la tarea/mensaje llevaba la generación
/// vigente. `None` (p. ej. `CopiarIndice`) no toca ningún menú: no es suyo.
fn liberar_tras_panico(gen_tarea: Option<u64>, generacion: &AtomicU64, menu_abierto: &AtomicBool) {
    if let Some(gen) = gen_tarea {
        liberar_menu_en(gen, generacion, menu_abierto);
    }
}

/// Cierra el menú por caducidad solo si `gen` (leída antes de mirar el reloj)
/// sigue siendo la vigente; devuelve si el menú sigue ocupado. Que la
/// generación haya cambiado en medio significa que hay un menú más nuevo:
/// no se cierra y sigue ocupado.
fn caducar_menu_si_vigente(
    gen: u64,
    ahora: u64,
    caduca_ms: u64,
    generacion: &AtomicU64,
    menu_desde: &AtomicU64,
    menu_abierto: &AtomicBool,
) -> bool {
    if generacion.load(Ordering::Relaxed) == gen
        && ahora.saturating_sub(menu_desde.load(Ordering::Relaxed)) > caduca_ms
    {
        liberar_menu_en(gen, generacion, menu_abierto);
    }
    menu_abierto.load(Ordering::Relaxed)
}

/// Publica el estado del menú: primero la generación, abierta al final.
fn publicar_menu(
    gen: u64,
    desde: u64,
    generacion: &AtomicU64,
    menu_desde: &AtomicU64,
    menu_abierto: &AtomicBool,
) {
    generacion.store(gen, Ordering::Relaxed);
    menu_desde.store(desde, Ordering::Relaxed);
    menu_abierto.store(true, Ordering::Relaxed);
}

/// Publica el estado ANTES de enviar la tarea y solo revierte si el envío
/// falla y la generación sigue siendo la propia. Publicar después dejaba
/// una ventana en la que una tarea que terminaba al instante no podía
/// liberar su menú (su generación aún no era la vigente) y este quedaba
/// bloqueado hasta `MENU_CADUCA_MS`.
fn publicar_y_enviar(
    gen: u64,
    desde: u64,
    generacion: &AtomicU64,
    menu_desde: &AtomicU64,
    menu_abierto: &AtomicBool,
    enviar: impl FnOnce() -> bool,
) -> bool {
    publicar_menu(gen, desde, generacion, menu_desde, menu_abierto);
    if enviar() {
        true
    } else {
        liberar_menu_en(gen, generacion, menu_abierto);
        false
    }
}

/// Cerrojo del estado `(GENERACION, MENU_DESDE, MENU_ABIERTO)` en producción.
/// Con atómicos independientes y `Relaxed`, un trabajador podía pasar el
/// chequeo `GENERACION == gen` de un menú viejo, quedar suspendido, y al
/// reanudar apagar `MENU_ABIERTO` sobre un clic nuevo ya publicado.
/// Secciones críticas de solo unas instrucciones atómicas (sin I/O).
static MENU_LOCK: Mutex<()> = Mutex::new(());

/// Sube la generación (las tareas viejas quedan invalidadas) y cierra el menú.
fn invalidar_tareas(generacion: &AtomicU64, menu_abierto: &AtomicBool) -> u64 {
    let nueva = generacion.fetch_add(1, Ordering::Relaxed) + 1;
    menu_abierto.store(false, Ordering::Relaxed);
    nueva
}

/// Pausa o reinicio desde la bandeja: nada pendiente debe sobrevivir.
fn limpiar_menu_pendiente() {
    let _l = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    invalidar_tareas(&GENERACION, &MENU_ABIERTO);
    TRAGAR_SUBIDA.store(false, Ordering::Relaxed);
    PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner()).take();
}

// Latido primero al empezar y tarea a cero primero al terminar: el vigía
// nunca ve una tarea a medias.
fn marcar_inicio_tarea(ahora: u64, tarea_desde: &AtomicU64, ultimo_latido: &AtomicU64) {
    ultimo_latido.store(ahora, Ordering::Relaxed);
    tarea_desde.store(ahora, Ordering::Relaxed);
}

fn marcar_fin_tarea(ahora: u64, tarea_desde: &AtomicU64, ultimo_latido: &AtomicU64) {
    tarea_desde.store(0, Ordering::Relaxed);
    ultimo_latido.store(ahora, Ordering::Relaxed);
}

fn tarea_bloqueada(tarea_desde: &AtomicU64, ultimo_latido: &AtomicU64, ahora: u64, limite_ms: u64) -> bool {
    let desde = tarea_desde.load(Ordering::Relaxed);
    if desde == 0 {
        return false;
    }
    let latido = ultimo_latido.load(Ordering::Relaxed);
    ahora.saturating_sub(desde) > limite_ms
        || (latido != 0 && ahora.saturating_sub(latido) > limite_ms)
}

struct EstadoAutoCierre {
    inicio_ms: u64,
    vio_ventana: bool,
    sin_ventanas_desde: Option<u64>,
}

impl EstadoAutoCierre {
    fn nuevo(inicio_ms: u64) -> Self {
        Self { inicio_ms, vio_ventana: false, sin_ventanas_desde: None }
    }
}

fn supervisar_autocierre_estado(
    estado: &mut EstadoAutoCierre,
    residente: bool,
    hay_ventanas: bool,
    ocupado: bool,
    ahora: u64,
    gracia_arranque_ms: u64,
    gracia_cierre_ms: u64,
) -> bool {
    if residente {
        return false;
    }
    if hay_ventanas {
        estado.vio_ventana = true;
        estado.sin_ventanas_desde = None;
        return false;
    }
    if ocupado {
        estado.sin_ventanas_desde = None;
        return false;
    }
    if estado.vio_ventana {
        let desde = *estado.sin_ventanas_desde.get_or_insert(ahora);
        ahora.saturating_sub(desde) >= gracia_cierre_ms
    } else {
        ahora.saturating_sub(estado.inicio_ms) >= gracia_arranque_ms
    }
}

fn daemon_ocupado() -> bool {
    menu_ocupado() || TAREA_DESDE.load(Ordering::Relaxed) != 0 || TAREAS_FUERA.load(Ordering::Relaxed) != 0
}

/// Trabajos lanzados fuera del hilo trabajador (opciones del menú como copiar
/// PDF largo o el prompt de páginas abierto, y trabajos de tema/verificar).
/// Sin esto `daemon_ocupado` devolvía false y el vigía mataba el daemon a los
/// 5 s de cerrarse Sumatra con un diálogo o copia a medias.
static TAREAS_FUERA: AtomicUsize = AtomicUsize::new(0);

struct GuardiaFuera;
impl GuardiaFuera {
    fn nueva() -> Self {
        TAREAS_FUERA.fetch_add(1, Ordering::SeqCst);
        Self
    }
}
impl Drop for GuardiaFuera {
    fn drop(&mut self) {
        TAREAS_FUERA.fetch_sub(1, Ordering::SeqCst);
    }
}

/// La bandeja se instala siempre en verde: aquí se corrige si está en pausa o
/// si el gancho falló, para no anunciar un estado sano que no lo es.
fn pintar_estado() {
    if PAUSADO.load(Ordering::Relaxed) {
        crate::bandeja::cambiar_paleta(crate::icono::Paleta::Atenuado);
    } else if GANCHO_EN_ERROR.load(Ordering::Relaxed) {
        crate::bandeja::cambiar_paleta(crate::icono::Paleta::Error);
    }
}

fn pid_de_ventana(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

fn desregistrar_atajos(hwnd: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
    if !ATAJOS_ACTIVOS.swap(false, Ordering::Relaxed) {
        return;
    }
    unsafe {
        for (id, _, _) in ATAJOS {
            let _ = UnregisterHotKey(Some(hwnd), id);
        }
    }
    ATAJOS_POR_GANCHO.store(0, Ordering::Relaxed);
    ATAJOS_PENDIENTES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    // Una tecla tragada cuyo key-up iba por el gancho se quedaría atascada
    // y el siguiente key-down de esa tecla se tragaría sin Ctrl+Alt.
    TECLA_TRAGADA.store(0, Ordering::Relaxed);
    desinstalar_teclado();
}

fn activar_atajos_si_sumatra(hwnd: HWND, primera_vez: bool) {
    if ATAJOS_ACTIVOS.load(Ordering::Relaxed) {
        return;
    }
    ATAJOS_ACTIVOS.store(true, Ordering::Relaxed);
    *ATAJOS_PENDIENTES.lock().unwrap_or_else(|e| e.into_inner()) = ATAJOS.to_vec();
    registrar_atajos(hwnd, primera_vez);
}

/// ¿Hay al menos una ventana principal de Sumatra abierta ahora?
pub fn hay_ventanas_sumatra() -> bool {
    !ventanas_sumatra().is_empty()
}

/// Vigilar solo que el hilo exista no basta: una tarea bloqueada con el hilo
/// vivo también manda relanzar el daemon.
fn supervision_exige_relanzamiento(
    trabajador_vivo: bool,
    tarea_desde: &AtomicU64,
    ultimo_latido: &AtomicU64,
    ahora: u64,
    limite_ms: u64,
) -> bool {
    !trabajador_vivo || tarea_bloqueada(tarea_desde, ultimo_latido, ahora, limite_ms)
}

/// Trabajo de disco (tema, verificar) fuera del hilo del gancho: si este hilo
/// se bloquea, Windows puede retirar el WH_MOUSE_LL en silencio.
fn en_segundo_plano(f: impl FnOnce() + Send + 'static) {
    let guardia = GuardiaFuera::nueva();
    std::thread::spawn(move || {
        let _guardia = guardia;
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err() {
            avisar_error("Algo falló en segundo plano (error interno, detalle en el log).".into());
        }
    });
}

fn menu_ocupado() -> bool {
    if MENU_EN_PANTALLA.load(Ordering::Relaxed) {
        return true;
    }
    let _l = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !MENU_ABIERTO.load(Ordering::Relaxed) {
        return false;
    }
    let gen = GENERACION.load(Ordering::Relaxed);
    caducar_menu_si_vigente(gen, ahora_ms(), MENU_CADUCA_MS, &GENERACION, &MENU_DESDE, &MENU_ABIERTO)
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
                    if MENU_EN_PANTALLA.load(Ordering::Relaxed) {
                        // Ya hay un popup abierto: el clic derecho tiene que
                        // llegar a Windows para que el bucle modal de
                        // TrackPopupMenu lo vea «fuera» y cierre el menú. Si
                        // se tragara, el menú se quedaría abierto.
                        return unsafe { CallNextHookEx(None, codigo, wparam, lparam) };
                    }
                    if menu_ocupado() {
                        // Ya hay un menú en camino: tragar también este clic
                        // para que no asome el menú nativo de Sumatra encima.
                        TRAGAR_RAIZ.store(raiz.0 as usize, Ordering::Relaxed);
                        TRAGAR_SUBIDA.store(true, Ordering::Relaxed);
                        return LRESULT(1);
                    }
                    let _l = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    let gen = GENERACION.fetch_add(1, Ordering::Relaxed) + 1;
                    let desde = ahora_ms();
                    // El estado se publica antes del envío (y se revierte solo
                    // si falla y sigue siendo propio): ver `publicar_y_enviar`.
                    let enviado = TX_TAREAS.get().is_some_and(|tx| {
                        publicar_y_enviar(gen, desde, &GENERACION, &MENU_DESDE, &MENU_ABIERTO, || {
                            tx.try_send(Tarea::Anticlick {
                                x,
                                y,
                                arbol: arbol.0 as usize,
                                raiz: raiz.0 as usize,
                                gen,
                                desde,
                            })
                            .is_ok()
                        })
                    });
                    // Solo se traga la subida si la tarea llegó al trabajador;
                    // si no (cola llena, trabajador caído) el clic pasa a Sumatra
                    // en vez de dejar el menú bloqueado para siempre.
                    if enviado {
                        TRAGAR_RAIZ.store(raiz.0 as usize, Ordering::Relaxed);
                        TRAGAR_SUBIDA.store(true, Ordering::Relaxed);
                        return LRESULT(1); // nuestro: que no salga el menú de Sumatra
                    }
                }
            }
        } else if wparam.0 == WM_RBUTTONUP as usize && TRAGAR_SUBIDA.load(Ordering::Relaxed) {
            let info = unsafe { &*(lparam.0 as *const MsllHookStruct) };
            let bajo = unsafe { WindowFromPoint(info.pt) };
            let raiz = if bajo.is_invalid() { 0 } else { unsafe { GetAncestor(bajo, GA_ROOT) }.0 as usize };
            let en_proceso = raiz != 0 && raiz == TRAGAR_RAIZ.load(Ordering::Relaxed)
                || MENU_ABIERTO.load(Ordering::Relaxed)
                || MENU_EN_PANTALLA.load(Ordering::Relaxed);
            TRAGAR_SUBIDA.store(false, Ordering::Relaxed);
            if en_proceso {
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

/// Bit de `TECLA_TRAGADA` para una tecla de atajo (0 si no lo es).
fn bit_tecla(vk: u32) -> u32 {
    match vk {
        VK_C => 1,
        VK_T => 2,
        VK_D => 4,
        _ => 0,
    }
}

unsafe extern "system" fn proc_teclado(codigo: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // Camino caliente: solo atómicos y estado de teclas. Nada de I/O.
    let mascara = ATAJOS_POR_GANCHO.load(Ordering::Relaxed);
    if codigo == 0 && mascara != 0 {
        let info = unsafe { &*(lparam.0 as *const KbdllHookStruct) };
        let mensaje = wparam.0 as u32;
        let pulsada = |vk: i32| unsafe { GetAsyncKeyState(vk) } < 0;
        let bit = bit_tecla(info.vk_code);
        if mensaje == 0x0100 || mensaje == 0x0104 {
            // WM_KEYDOWN / WM_SYSKEYDOWN (con Alt llega como SYS)
            if bit != 0 && TECLA_TRAGADA.load(Ordering::Relaxed) & bit != 0 {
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
                        // Solo se marca y se traga si el mensaje llegó: si
                        // PostMessageW falla, la tecla sigue su camino.
                        if unsafe {
                            PostMessageW(Some(crate::arbol_sumatra::hw(destino)), WM_HOTKEY, WPARAM(id as usize), LPARAM(0))
                        }
                        .is_ok()
                        {
                            TECLA_TRAGADA.fetch_or(bit, Ordering::Relaxed);
                            return LRESULT(1);
                        }
                    }
                }
            }
        } else if (mensaje == 0x0101 || mensaje == 0x0105) && bit != 0 && TECLA_TRAGADA.load(Ordering::Relaxed) & bit != 0 {
            TECLA_TRAGADA.fetch_and(!bit, Ordering::Relaxed);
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
    TECLA_TRAGADA.store(0, Ordering::Relaxed);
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

fn spawn_sin_consola(exe: &Path, args: &[&str]) {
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
    // Solo un pánico atendiendo WM_SHOW_MENU puede liberar un menú, y solo
    // el del pendiente capturado al llegar: liberar la generación vigente
    // ante cualquier mensaje (temporizador, bandeja, foco) desbloqueaba un
    // menú aún pendiente que no tenía nada que ver con el mensaje roto.
    let gen_pendiente = if msg == WM_SHOW_MENU {
        PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.gen)
    } else {
        None
    };
    match std::panic::catch_unwind(|| unsafe { proc_daemon_interno(hwnd, msg, wparam, lparam) }) {
        Ok(r) => r,
        Err(_) => {
            liberar_tras_panico(gen_pendiente, &GENERACION, &MENU_ABIERTO);
            if msg == WM_SHOW_MENU {
                MENU_EN_PANTALLA.store(false, Ordering::Relaxed);
            }
            crate::registro::registrar(&format!("error: pánico atendiendo el mensaje 0x{msg:X}; el daemon sigue"));
            LRESULT(0)
        }
    }
}

unsafe fn proc_daemon_interno(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            // Doble guarda: nunca actuar sobre atajos si Sumatra no está al frente.
            if !sumatra_en_primer_plano() {
                desregistrar_atajos(hwnd);
                return LRESULT(0);
            }
            match wparam.0 as i32 {
                HOTKEY_COPIAR => {
                    if let Ok(exe) = std::env::current_exe() {
                        spawn_sin_consola(&exe, &["copiar-capitulo"]);
                    }
                }
                HOTKEY_INDICE => {
                    if let Some(tx) = TX_TAREAS.get() {
                        // La ventana se captura AL PULSAR: si el trabajador
                        // está ocupado y el usuario cambia de ventana antes
                        // de que la tarea salga de la cola, el índice copiado
                        // sigue siendo el del libro que tenía delante.
                        let raiz = crate::win32_focus::hwnd_actual().map(|h| h.0 as usize).unwrap_or(0);
                        let _ = tx.try_send(Tarea::CopiarIndice { raiz });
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
                // Misma marca que el menú del índice: si mientras tanto llega
                // un WM_SHOW_MENU posteado, espera a que se cierre el menú de
                // la bandeja en vez de abrir un TrackPopupMenu anidado.
                if !MENU_EN_PANTALLA.swap(true, Ordering::Relaxed) {
                    let comando = crate::bandeja::mostrar_menu(hwnd, punto.x, punto.y);
                    MENU_EN_PANTALLA.store(false, Ordering::Relaxed);
                    if PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                        let _ = unsafe { PostMessageW(Some(hwnd), WM_SHOW_MENU, WPARAM(0), LPARAM(0)) };
                    }
                    if let Some(comando) = comando {
                        manejar_comando_bandeja(hwnd, comando);
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_GANCHO => {
            if !crate::bandeja::instalada() && crate::bandeja::instalar(hwnd).is_ok() {
                crate::registro::registrar("bandeja: icono repuesto (mantenimiento)");
                pintar_estado();
            }
            // Solo intenta recuperar el gancho si previamente falló; sin rotarlo cada minuto.
            if !PAUSADO.load(Ordering::Relaxed) && GANCHO_EN_ERROR.load(Ordering::Relaxed) && instalar_hook() {
                GANCHO_EN_ERROR.store(false, Ordering::Relaxed);
                crate::bandeja::cambiar_paleta(crate::icono::Paleta::Verde);
                crate::registro::registrar("bandeja: gancho recuperado (mantenimiento)");
            }
            if HOOK_FOCO.load(Ordering::Relaxed) == 0 {
                let h = crate::win32_focus::instalar();
                if !h.is_invalid() {
                    HOOK_FOCO.store(h.0 as usize, Ordering::Relaxed);
                    crate::registro::registrar("gancho de foco instalado (mantenimiento)");
                }
            }
            if sumatra_en_primer_plano() {
                if ATAJOS_ACTIVOS.load(Ordering::Relaxed) {
                    registrar_atajos(hwnd, false);
                } else {
                    activar_atajos_si_sumatra(hwnd, false);
                }
            } else if ATAJOS_ACTIVOS.load(Ordering::Relaxed) {
                desregistrar_atajos(hwnd);
            }
            if supervision_exige_relanzamiento(
                TRABAJADOR_VIVO.load(Ordering::Relaxed),
                &TAREA_DESDE,
                &ULTIMO_LATIDO,
                ahora_ms(),
                TAREA_LIMITE_MS,
            ) {
                crate::registro::registrar(if tarea_bloqueada(&TAREA_DESDE, &ULTIMO_LATIDO, ahora_ms(), TAREA_LIMITE_MS) {
                    "error: una tarea del trabajador superó el límite; relanzo el daemon"
                } else {
                    "error: el hilo trabajador murió; relanzo el daemon"
                });
                RELANZAR_AL_SALIR.store(true, Ordering::Relaxed);
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        x if x == WM_FOCO_CAMBIO => {
            let es_sumatra = wparam.0 != 0;
            if es_sumatra {
                activar_atajos_si_sumatra(hwnd, false);
            } else {
                let nueva = crate::arbol_sumatra::hw(lparam.0 as usize);
                let es_propia = !nueva.is_invalid() && pid_de_ventana(nueva) == std::process::id();
                // Fuera de Sumatra (o de nuestras ventanas) los atajos se
                // sueltan también si hay un menú pendiente: si no, Ctrl+Alt+C
                // en otra app se lo comería nuestro WM_HOTKEY.
                if !es_propia {
                    desregistrar_atajos(hwnd);
                }
            }
            LRESULT(0)
        }
        x if x == WM_AUTOCIERRE => {
            crate::registro::registrar("daemon: sin ventanas de Sumatra; salgo (modo bajo demanda)");
            RELANZAR_AL_SALIR.store(false, Ordering::Relaxed);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        x if x != 0 && x == WM_TASKBAR_CREADA.load(Ordering::Relaxed) => {
            // Explorer se reinició: la bandeja perdió nuestro icono.
            crate::bandeja::quitar();
            let _ = crate::bandeja::instalar(hwnd);
            pintar_estado();
            crate::registro::registrar("bandeja: icono repuesto tras reiniciarse Explorer");
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            // PBT_APMRESUMEAUTOMATIC (0x12): tras suspensión/hibernación el
            // gancho puede haberse perdido; solo entonces se reinstala. Si
            // falla, se marca el error para que el mantenimiento lo reintente
            // (antes el fallo se ignoraba y el clic derecho quedaba muerto).
            if wparam.0 == 0x12 && !PAUSADO.load(Ordering::Relaxed) {
                if instalar_hook() {
                    GANCHO_EN_ERROR.store(false, Ordering::Relaxed);
                    crate::bandeja::cambiar_paleta(crate::icono::Paleta::Verde);
                    crate::registro::registrar("gancho reinstalado tras reanudar");
                } else {
                    GANCHO_EN_ERROR.store(true, Ordering::Relaxed);
                    crate::bandeja::cambiar_paleta(crate::icono::Paleta::Error);
                    crate::registro::registrar("error: no pude reinstalar el gancho tras reanudar");
                }
                // El gancho de teclado (atajos ocupados) y el de foco pudieron
                // perderse igual: sus handles viejos en HOOK_TECLADO/HOOK_FOCO
                // harían creer que siguen vivos y el mantenimiento no los
                // repondría nunca. Se desinstalan y se reinstalan si existían.
                if HOOK_TECLADO.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                    desinstalar_teclado();
                    if !instalar_teclado() {
                        crate::registro::registrar("error: no pude reinstalar el gancho de teclado tras reanudar");
                    }
                }
                if HOOK_FOCO.load(Ordering::Relaxed) != 0 {
                    let viejo = HOOK_FOCO.swap(0, Ordering::Relaxed);
                    unsafe {
                        let _ = windows::Win32::UI::Accessibility::UnhookWinEvent(
                            windows::Win32::UI::Accessibility::HWINEVENTHOOK(viejo as *mut core::ffi::c_void),
                        );
                    }
                    let h = crate::win32_focus::instalar();
                    if !h.is_invalid() {
                        HOOK_FOCO.store(h.0 as usize, Ordering::Relaxed);
                        crate::registro::registrar("gancho de foco reinstalado tras reanudar");
                    } else {
                        crate::registro::registrar("error: no pude reinstalar el gancho de foco tras reanudar");
                    }
                }
            }
            LRESULT(1)
        }
        WM_TIMER if wparam.0 == TIMER_MENU_SOLTAR => {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), TIMER_MENU_SOLTAR);
                let _ = PostMessageW(Some(hwnd), WM_SHOW_MENU, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        x if x == WM_SHOW_MENU => {
            // Nunca abrir TrackPopupMenu con el botón derecho AÚN pulsado. En
            // un libro rápido (índice en ~10 ms) el trabajador terminaba antes
            // de que el usuario soltara el botón: el RBUTTONUP caía encima del
            // popup nuevo, cerraba nuestro menú (eleccion=0) y despertaba el
            // menú nativo de Sumatra (visto en vivo 2026-12-27 en 3.7.0.26156).
            // Se espera por timer de 40 ms sin bloquear la cola; tope 4 s.
            if boton_derecho_pulsado() {
                let espera = ahora_ms().saturating_sub(MENU_DESDE.load(Ordering::Relaxed));
                if espera < 4_000 {
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(hwnd), TIMER_MENU_SOLTAR, 40, None);
                    }
                } else {
                    crate::registro::registrar("menu ctx: botón derecho seguía pulsado tras 4 s; cancelo este menú");
                    limpiar_menu_pendiente();
                }
                return LRESULT(0);
            }
            // Menú contextual en el hilo del bucle (el del mensaje): aquí el
            // teclado llega al TrackPopupMenu como en el kit Python.
            if MENU_EN_PANTALLA.swap(true, Ordering::Relaxed) {
                // Ya hay un popup en pantalla: este mensaje llegó reentrante
                // durante TrackPopupMenu. El pendiente se queda depositado y
                // se vuelve a pedir al cerrar el actual (abajo).
                return LRESULT(0);
            }
            let pendiente = PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(p) = pendiente {
                let gen = p.gen;
                if GENERACION.load(Ordering::Relaxed) != gen {
                    // Caducó o lo invalidó una pausa/reinicio mientras
                    // esperaba: este menú ya no sale, y el nuevo no es este.
                    MENU_EN_PANTALLA.store(false, Ordering::Relaxed);
                    return LRESULT(0);
                }
                let titulo = p.entradas.get(p.indice).map(|e| e.titulo.clone()).unwrap_or_default();
                // En pausa (pedida mientras se leía el libro) el menú ya no sale.
                let eleccion = if PAUSADO.load(Ordering::Relaxed) {
                    Ok(None)
                } else {
                    crate::arbol_sumatra::mostrar_menu(p.x, p.y, &titulo)
                };
                match eleccion {
                    Ok(Some(opcion)) => {
                        let guardia = GuardiaFuera::nueva();
                        std::thread::spawn(move || {
                            let _guardia = guardia;
                            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ejecutar_opcion_menu(p, opcion))).is_err() {
                                avisar_error("Algo falló copiando ese capítulo (error interno, detalle en el log).".into());
                            }
                        });
                    }
                    Ok(None) => {}
                    Err(e) => avisar_error(e),
                }
                MENU_EN_PANTALLA.store(false, Ordering::Relaxed);
                liberar_menu(gen);
                // Si mientras tanto se depositó otro pendiente, pedirlo ahora.
                if PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                    let _ = unsafe {
                        windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd), WM_SHOW_MENU, WPARAM(0), LPARAM(0))
                    };
                }
            } else {
                MENU_EN_PANTALLA.store(false, Ordering::Relaxed);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            desregistrar_atajos(hwnd);
            crate::win32_focus::quitar_notificacion_foco();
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
/// frena el bucle del daemon). Devuelve `true` si hay al menos una ventana de
/// Sumatra abierta.
fn vigilar_colgadas() -> bool {
    let ahora = ahora_ms();
    let ventanas = ventanas_sumatra();
    let hay_ventanas = !ventanas.is_empty();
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
    hay_ventanas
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
                GANCHO_EN_ERROR.store(!ok, Ordering::Relaxed);
                crate::bandeja::cambiar_paleta(if ok { crate::icono::Paleta::Verde } else { crate::icono::Paleta::Error });
                avisar_ok("Clic derecho en el índice activo otra vez".to_string());
            }
        }
        C::ReiniciarGancho => {
            PAUSADO.store(false, Ordering::Relaxed);
            limpiar_menu_pendiente();
            crate::bandeja::marcar_pausa(false);
            if instalar_hook() {
                GANCHO_EN_ERROR.store(false, Ordering::Relaxed);
                crate::bandeja::cambiar_paleta(crate::icono::Paleta::Verde);
                avisar_ok("Gancho del índice reinstalado".to_string());
            } else {
                GANCHO_EN_ERROR.store(true, Ordering::Relaxed);
                pintar_estado();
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

fn abrir_con_shellexecute(ruta: &Path) {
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
/// Clave de la caché de índices: ruta normalizada + tamaño + `mtime`. Si
/// cambia cualquier componente, el índice guardado ya no sirve.
#[derive(Clone, PartialEq)]
struct ClaveEntradas {
    ruta: String,
    tamano: u64,
    modificado: std::time::SystemTime,
}

struct EntradaCacheada {
    clave: ClaveEntradas,
    entradas: Vec<crate::extractores::Entrada>,
}

/// Caché de una sola entrada para el índice del último libro leído: el
/// trabajador pide el mismo EPUB en cada clic y releer su ZIP era la etapa
/// lenta de 2.1. Vive solo en el proceso daemon; los subcomandos de un solo
/// uso ni la necesitan ni la comparten.
struct CacheEntradas {
    entrada: Mutex<Option<EntradaCacheada>>,
}

impl CacheEntradas {
    const fn nueva() -> Self {
        CacheEntradas { entrada: Mutex::new(None) }
    }

    /// Devuelve el índice de `ruta`: el guardado si la clave sigue igual o,
    /// si no, lo que lea `cargar`. Un error de `cargar` no se guarda nunca.
    fn obtener<F>(
        &self,
        ruta: &Path,
        cargar: F,
    ) -> Result<Vec<crate::extractores::Entrada>, String>
    where
        F: FnOnce(&Path) -> Result<Vec<crate::extractores::Entrada>, String>,
    {
        // Sin tamaño/mtime no hay clave fiable: se lee siempre y no se guarda.
        let Some(clave) = clave_de_entradas(ruta) else {
            return cargar(ruta);
        };
        let mut guard = self.entrada.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(guardada) = guard.as_ref().filter(|g| g.clave == clave) {
            return Ok(guardada.entradas.clone());
        }
        // El Mutex se mantiene durante la lectura: el trabajador es el único
        // llamador hoy, y así dos llamadas simultáneas no leen el mismo libro.
        // `cargar` nunca vuelve a esta caché, así que no hay reentrada.
        let entradas = cargar(ruta)?;
        // Si el archivo cambió mientras se leía, lo leído no corresponde a la
        // clave calculada: se devuelve, pero no se guarda bajo esa clave.
        if clave_de_entradas(ruta).as_ref() == Some(&clave) {
            *guard = Some(EntradaCacheada { clave, entradas: entradas.clone() });
        }
        Ok(entradas)
    }
}

static CACHE_ENTRADAS: CacheEntradas = CacheEntradas::nueva();

/// Ruta para la clave: absoluta y sin distinguir mayúsculas, como
/// `entorno::misma_ruta` en Windows. `canonicalize` resuelve además `.`/`..`
/// y enlaces cuando el archivo existe; si no, se antepone el directorio actual.
fn ruta_normalizada_para_cache(ruta: &Path) -> String {
    let absoluta = std::fs::canonicalize(ruta).unwrap_or_else(|_| {
        if ruta.is_absolute() {
            ruta.to_path_buf()
        } else {
            std::env::current_dir().map(|cwd| cwd.join(ruta)).unwrap_or_else(|_| ruta.to_path_buf())
        }
    });
    absoluta.to_string_lossy().replace('/', "\\").to_ascii_lowercase()
}

fn clave_de_entradas(ruta: &Path) -> Option<ClaveEntradas> {
    let meta = std::fs::metadata(ruta).ok()?;
    Some(ClaveEntradas {
        ruta: ruta_normalizada_para_cache(ruta),
        tamano: meta.len(),
        modificado: meta.modified().ok()?,
    })
}

/// `entradas_de` con la caché del daemon. El cargador se inyecta para poder
/// contar lecturas en las pruebas sin abrir libros de verdad.
fn entradas_cacheadas(
    ruta: &Path,
    cargar: impl FnOnce(&Path) -> Result<Vec<crate::extractores::Entrada>, String>,
) -> Result<Vec<crate::extractores::Entrada>, String> {
    CACHE_ENTRADAS.obtener(ruta, cargar)
}

fn entradas_de_cacheadas(ruta: &Path) -> Result<Vec<crate::extractores::Entrada>, String> {
    entradas_cacheadas(ruta, crate::extractores::entradas_de)
}

fn menu_nativo(arbol: HWND, x: i32, y: i32) {
    use windows::Win32::UI::WindowsAndMessaging::WM_CONTEXTMENU;
    let punto = ((x as u32 & 0xFFFF) | ((y as u32 & 0xFFFF) << 16)) as isize;
    unsafe {
        let _ = PostMessageW(Some(arbol), WM_CONTEXTMENU, WPARAM(arbol.0 as usize), LPARAM(punto));
    }
}

fn tarea_anticlick(x: i32, y: i32, arbol_usize: usize, raiz_usize: usize, gen: u64) -> bool {
    let raiz = crate::arbol_sumatra::hw(raiz_usize);
    // Rendimiento por etapas (línea base 2.1): tres relojes en este hilo
    // trabajador, sin tocar el callback del gancho. Cada salida temprana
    // anota lo medido hasta el fallo (sin sesgo de supervivencia): la línea
    // de éxito es la misma, con las tres etapas.
    let t_resolver = std::time::Instant::now();
    crate::arbol_sumatra::reiniciar_contador_mensajes_win32();
    // Guarda de título legible; la identificación en sí es la de 1.3
    // (línea de comandos exacta primero, título solo si desambigua y
    // Restart Manager acotado a las candidatas del título), no una
    // composición título-o-proceso que copie otro libro con título ambiguo.
    let ruta = crate::arbol_sumatra::titulo_de_ventana(raiz)
        .and_then(|titulo| crate::guardia::libro_de_ventana_con_titulo(raiz, &titulo));
    let Some(ruta) = ruta else {
        crate::registro::registrar(&linea_rendimiento(
            "anticlick",
            &etapas_rendimiento(&[
                ("resolver_libro", Some(t_resolver.elapsed().as_millis())),
                ("leer_entradas", None),
                ("leer_arbol", None),
            ]),
            crate::arbol_sumatra::tomar_contador_mensajes_win32(),
        ));
        avisar_error("No he podido saber qué libro es este.\nAbre el libro en Sumatra y pulsa de nuevo.".into());
        return false;
    };
    let resolver_libro_ms = t_resolver.elapsed().as_millis();
    let t_entradas = std::time::Instant::now();
    let entradas = match entradas_de_cacheadas(&ruta) {
        Ok(e) => e,
        Err(e) => {
            crate::registro::registrar(&linea_rendimiento(
                "anticlick",
                &etapas_rendimiento(&[
                    ("resolver_libro", Some(resolver_libro_ms)),
                    ("leer_entradas", Some(t_entradas.elapsed().as_millis())),
                    ("leer_arbol", None),
                ]),
                crate::arbol_sumatra::tomar_contador_mensajes_win32(),
            ));
            avisar_error(format!("No se pudo leer el índice de «{}»:\n{e}", ruta.display()));
            return false;
        }
    };
    let leer_entradas_ms = t_entradas.elapsed().as_millis();
    let arbol = crate::arbol_sumatra::hw(arbol_usize);
    crate::arbol_sumatra::reiniciar_contador_mensajes_win32();
    let t_arbol = std::time::Instant::now();
    let fila = match crate::arbol_sumatra::ArbolRemoto::new(arbol) {
        Ok(remoto) => {
            let f = remoto.fila_en(x, y);
            drop(remoto);
            f
        }
        Err(e) => {
            crate::registro::registrar(&linea_rendimiento(
                "anticlick",
                &etapas_rendimiento(&[
                    ("resolver_libro", Some(resolver_libro_ms)),
                    ("leer_entradas", Some(leer_entradas_ms)),
                    ("leer_arbol", Some(t_arbol.elapsed().as_millis())),
                ]),
                crate::arbol_sumatra::tomar_contador_mensajes_win32(),
            ));
            avisar_error(e);
            return false;
        }
    };
    crate::registro::registrar(&linea_rendimiento(
        "anticlick",
        &[
            ("resolver_libro", resolver_libro_ms),
            ("leer_entradas", leer_entradas_ms),
            ("leer_arbol", t_arbol.elapsed().as_millis()),
        ],
        crate::arbol_sumatra::tomar_contador_mensajes_win32(),
    ));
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
    // Un clic ya superado por otro (pausa, reinicio o un clic más nuevo) no
    // publica su menú: sustituiría al del clic vigente.
    {
        let _l = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if GENERACION.load(Ordering::Relaxed) != gen {
            return false;
        }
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
        // libro lento no debe hacer que un segundo clic pise a este. Y el menú
        // vuelve a quedar ocupado bajo el mismo cerrojo.
        MENU_DESDE.store(ahora_ms(), Ordering::Relaxed);
        MENU_ABIERTO.store(true, Ordering::Relaxed);
    }
    let destino = DAEMON_HWND.load(Ordering::Relaxed);
    let enviado = destino != 0
        && unsafe { PostMessageW(Some(crate::arbol_sumatra::hw(destino)), WM_SHOW_MENU, WPARAM(0), LPARAM(0)) }.is_ok();
    if !enviado {
        {
            let _l = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            PENDING_MENU.lock().unwrap_or_else(|e| e.into_inner()).take();
            liberar_menu_en(gen, &GENERACION, &MENU_ABIERTO);
        }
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
            let t_extraer = std::time::Instant::now();
            let resultado = if incluir_hijos {
                crate::extractores::texto_capitulo(&ruta, &entradas, indice, &opciones)
            } else {
                crate::extractores::texto_seccion(&ruta, &entradas, indice, &opciones)
            };
            crate::registro::registrar(&linea_rendimiento(
                if incluir_hijos { "copiar-capitulo" } else { "copiar-seccion" },
                &[("extraer", t_extraer.elapsed().as_millis())],
                0,
            ));
            match resultado {
                Ok(texto) if !texto.trim().is_empty() && texto.trim() != titulo.trim() => {
                    entregar(texto, &ruta, &titulo);
                }
                Ok(_) => avisar_error(format!("«{titulo}» no trae texto legible.\nSu entrada del índice no apunta a contenido copiable.")),
                Err(e) => avisar_error(format!("No se pudo leer el capítulo de «{}»:\n{e}", ruta.display())),
            }
        }
        O::CopiarRangoPaginas => {
            // 3.3b: Esc = Cancelado (silencio, sin copiar, como hasta ahora);
            // Err de creación = Fallo visible y tampoco se copia nada.
            let rango_texto = match crate::selector::decision_selector(crate::selector::pedir_texto("Copiar rango de páginas", "Páginas (ej. 12-30):")) {
                crate::selector::DecisionSelector::Elegido(t) => Some(t),
                crate::selector::DecisionSelector::Cancelado => None,
                crate::selector::DecisionSelector::Fallo(e) => {
                    avisar_error(e);
                    None
                }
            };
            if let Some(rango_texto) = rango_texto { match parsear_rango(&rango_texto) {
                Some((ini, fin)) => {
                    let t_extraer = std::time::Instant::now();
                    let rango = crate::extractores::texto_rango_paginas(&ruta, ini, fin, &opciones);
                    crate::registro::registrar(&linea_rendimiento(
                        "copiar-rango",
                        &[("extraer", t_extraer.elapsed().as_millis())],
                        0,
                    ));
                    match rango {
                        Ok(texto) if !texto.trim().is_empty() => {
                            entregar(texto, &ruta, &format!("páginas {ini}-{fin}"));
                        }
                        Ok(_) => avisar_error("Ese rango de páginas no trae texto legible.".into()),
                        Err(e) => avisar_error(e),
                    }
                }
                None => avisar_error("No entendí el rango: escribe algo como 12-30.".into()),
            } }
        }
        O::CopiarIndiceCompleto => {
            let t_extraer = std::time::Instant::now();
            let texto = crate::extractores::a_texto(&entradas);
            crate::registro::registrar(&linea_rendimiento(
                "copiar-indice",
                &[("extraer", t_extraer.elapsed().as_millis())],
                0,
            ));
            if texto.is_empty() {
                avisar_error("Este libro no trae índice de capítulos.".into());
            } else if let Err(e) = crate::portapapeles::copiar(&texto) {
                avisar_error(format!("No se pudo copiar al portapapeles:\n{e}"));
            } else {
                let n = texto.lines().count();
                avisar_ok(texto_confirmacion_copiar_indice(n, &ruta));
            }
        }
    }
}

/// «12-30», «12–30» o «12» → (ini, fin) 1-based.
pub fn parsear_rango(texto: &str) -> Option<(u32, u32)> {
    let limpio = texto.trim().replace(['–', '—'], "-").replace(' ', "");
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

/// Resuelve el libro de un Ctrl+Alt+T sobre la ventana capturada al pulsar
/// (`raiz`), con el mismo resolvedor que el anticlick (`guardia`): nunca
/// sobre la ventana que esté al frente cuando el trabajador atienda la
/// tarea. Sin raíz capturada no hay libro que resolver: no se cae en
/// silencio al libro actual.
fn ruta_copiar_indice_desde(
    raiz: usize,
    resolver: impl FnOnce(HWND) -> Option<PathBuf>,
) -> Option<PathBuf> {
    if raiz == 0 {
        None
    } else {
        resolver(crate::arbol_sumatra::hw(raiz))
    }
}

/// Confirmación de «índice copiado»: nombra siempre el archivo, no solo el
/// conteo (la nota de homónimos sigue añadiendo la ruta completa cuando
/// hubo varios libros con el mismo nombre).
fn texto_confirmacion_copiar_indice(n: usize, ruta: &Path) -> String {
    let nombre = ruta
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ruta.display().to_string());
    format!(
        "Índice copiado: {n} entradas\n{nombre}{}",
        crate::entorno::nota_homonimos(ruta)
    )
}

fn tarea_copiar_indice(raiz: usize) {
    let t_resolver = std::time::Instant::now();
    let Some(ruta) = ruta_copiar_indice_desde(raiz, crate::guardia::libro_de_ventana) else {
        crate::registro::registrar(&linea_rendimiento(
            "copiar-indice",
            &etapas_rendimiento(&[
                ("resolver_libro", Some(t_resolver.elapsed().as_millis())),
                ("leer_entradas", None),
                ("extraer", None),
            ]),
            0,
        ));
        avisar_error("No he podido saber qué libro tienes abierto en Sumatra.\nAbre el libro y vuelve a pulsar Ctrl+Alt+T.".into());
        return;
    };
    let resolver_libro_ms = t_resolver.elapsed().as_millis();
    let t_entradas = std::time::Instant::now();
    let entradas = match entradas_de_cacheadas(&ruta) {
        Ok(e) => e,
        Err(e) => {
            crate::registro::registrar(&linea_rendimiento(
                "copiar-indice",
                &etapas_rendimiento(&[
                    ("resolver_libro", Some(resolver_libro_ms)),
                    ("leer_entradas", Some(t_entradas.elapsed().as_millis())),
                    ("extraer", None),
                ]),
                0,
            ));
            avisar_error(format!("No se pudo leer el índice de «{}»:\n{e}", ruta.display()));
            return;
        }
    };
    let leer_entradas_ms = t_entradas.elapsed().as_millis();
    let t_extraer = std::time::Instant::now();
    let texto = crate::extractores::a_texto(&entradas);
    crate::registro::registrar(&linea_rendimiento(
        "copiar-indice",
        &[
            ("resolver_libro", resolver_libro_ms),
            ("leer_entradas", leer_entradas_ms),
            ("extraer", t_extraer.elapsed().as_millis()),
        ],
        0,
    ));
    if texto.is_empty() {
        avisar_error("Este libro no trae índice de capítulos.".into());
        return;
    }
    match crate::portapapeles::copiar(&texto) {
        Ok(()) => avisar_ok(texto_confirmacion_copiar_indice(texto.lines().count(), &ruta)),
        Err(e) => avisar_error(format!("No se pudo copiar al portapapeles:\n{e}")),
    }
}

fn bucle_trabajador(rx: Receiver<Tarea>) {
    let _guardia = GuardiaTrabajador;
    while let Ok(tarea) = rx.recv() {
        marcar_inicio_tarea(ahora_ms(), &TAREA_DESDE, &ULTIMO_LATIDO);
        // Generación de la tarea antes de que el closure la consuma: si entra en
        // pánico, solo se libera su propio menú (`CopiarIndice` no tiene).
        let gen_tarea = match &tarea {
            Tarea::Anticlick { gen, .. } => Some(*gen),
            Tarea::CopiarIndice { .. } => None,
        };
        // Un libro raro que haga entrar en pánico al extractor no debe matar
        // el hilo: sin él, cada clic derecho posterior se perdería en silencio.
        let resultado = std::panic::catch_unwind(|| match tarea {
            Tarea::Anticlick { x, y, arbol, raiz, gen, desde } => {
                // Un clic que esperó en la cola más de lo razonable, que llegó
                // con el clic derecho en pausa o cuya generación invalidó una
                // pausa/reinicio, se descarta: su menú saldría fuera de
                // contexto, quizá con otro libro delante.
                let vigente = !PAUSADO.load(Ordering::Relaxed)
                    && GENERACION.load(Ordering::Relaxed) == gen
                    && ahora_ms().saturating_sub(desde) <= MENU_CADUCA_MS;
                // Si el menú quedó pendiente, lo libera el hilo del bucle
                // cuando el menú se cierra; si no hubo menú, se libera aquí.
                if !vigente || !tarea_anticlick(x, y, arbol, raiz, gen) {
                    liberar_menu(gen);
                }
            }
            Tarea::CopiarIndice { raiz } => tarea_copiar_indice(raiz),
        });
        marcar_fin_tarea(ahora_ms(), &TAREA_DESDE, &ULTIMO_LATIDO);
        if resultado.is_err() {
            liberar_tras_panico(gen_tarea, &GENERACION, &MENU_ABIERTO);
            avisar_error("Algo falló leyendo ese libro (error interno, detalle en el log).".into());
        }
    }
}

// ------------------------------------------------------------------ bucle principal

/// Ejecuta el daemon en modo bajo demanda (se cierra solo al cerrar Sumatra).
pub fn daemon() -> i32 {
    daemon_con_modo(false)
}

/// Ejecuta el daemon: `residente = false` (por defecto) se cierra solo al no
/// quedar ventanas de Sumatra; `residente = true` se queda abierto hasta «Salir».
/// Devuelve 0 = cerrado limpio, 1 = ya había otro daemon.
pub fn daemon_con_modo(residente: bool) -> i32 {
    let Some(mango_mutex) = mutex_daemon() else {
        crate::registro::registrar("daemon: ya hay otra instancia; salgo sin tocar nada");
        return 1;
    };
    MODO_RESIDENTE.store(residente, Ordering::Relaxed);
    DETENER_VIGIA.store(false, Ordering::Relaxed);
    ATAJOS_ACTIVOS.store(false, Ordering::Relaxed);
    RELANZAR_AL_SALIR.store(false, Ordering::Relaxed);
    // Todo pánico queda en el log: si el daemon muere, que se sepa por qué.
    let previo = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        crate::registro::registrar(&format!("pánico: {info}"));
        previo(info);
    }));
    let (tx, rx) = std::sync::mpsc::sync_channel::<Tarea>(64);
    let _ = TX_TAREAS.set(tx);
    TRABAJADOR_VIVO.store(true, Ordering::Relaxed);
    ULTIMO_LATIDO.store(ahora_ms(), Ordering::Relaxed);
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
    crate::win32_focus::registrar_notificacion_foco(hwnd, WM_FOCO_CAMBIO);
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
    std::thread::spawn(move || {
        let mut autocierre = EstadoAutoCierre::nuevo(ahora_ms());
        while !DETENER_VIGIA.load(Ordering::Relaxed) {
            std::thread::sleep(VIGIA_INTERVALO);
            if DETENER_VIGIA.load(Ordering::Relaxed) {
                break;
            }
            let hay_ventanas = vigilar_colgadas();
            if supervisar_autocierre_estado(
                &mut autocierre,
                MODO_RESIDENTE.load(Ordering::Relaxed),
                hay_ventanas,
                daemon_ocupado(),
                ahora_ms(),
                GRACIA_ARRANQUE_MS,
                GRACIA_CIERRE_MS,
            ) {
                let destino = DAEMON_HWND.load(Ordering::Relaxed);
                if destino != 0 {
                    let _ = unsafe {
                        PostMessageW(
                            Some(crate::arbol_sumatra::hw(destino)),
                            WM_AUTOCIERRE,
                            WPARAM(0),
                            LPARAM(0),
                        )
                    };
                }
                break;
            }
        }
    });
    let gancho_ok = instalar_hook();
    if !gancho_ok {
        GANCHO_EN_ERROR.store(true, Ordering::Relaxed);
        crate::registro::registrar("daemon: no pude vigilar el clic derecho en el índice");
    }
    let _ = crate::bandeja::instalar(hwnd);
    pintar_estado();

    crate::registro::registrar(&format!(
        "daemon en marcha (pid {}, modo {}), gancho: {gancho_ok}",
        std::process::id(),
        if residente { "residente" } else { "bajo demanda" }
    ));
    if sumatra_en_primer_plano() {
        activar_atajos_si_sumatra(hwnd, true);
    }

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
    DETENER_VIGIA.store(true, Ordering::Relaxed);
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
    if RELANZAR_AL_SALIR.load(Ordering::Relaxed) && (residente || hay_ventanas_sumatra()) {
        if let Ok(exe) = std::env::current_exe() {
            if residente {
                let _ = crate::entorno::lanzar_suelto(&exe, &["daemon", "--residente"]);
            } else {
                let _ = crate::entorno::lanzar_suelto(&exe, &["daemon"]);
            }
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
fn exe_de_comando(comando: &str) -> Option<PathBuf> {
    let t = comando.trim();
    if let Some(resto) = t.strip_prefix('"') {
        resto.split('"').next().map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from)
    } else {
        t.split_whitespace().next().filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

/// ¿Conviene mover la asociación «Abrir con» al exe que está corriendo?
/// SOLO si el exe actualmente registrado ya no existe en disco (el kit se
/// movió). Si el comando apunta a otro exe válido (un build de pruebas o una
/// copia distinta), NO se toca: antes cualquier daemon lanzado desde otro
/// directorio sobrescribía el registro real del usuario (visto en vivo).
fn conviene_reubicar_registro(comando_registrado: Option<&str>) -> bool {
    let Some(comando) = comando_registrado else { return false };
    match exe_de_comando(comando) {
        Some(p) => !p.is_file(),
        None => false,
    }
}

fn reparar_registro_si_se_movio() {
    let Ok(exe) = std::env::current_exe() else { return };
    if !crate::programa::existe() || crate::programa::registrado(&exe) {
        return;
    }
    let comando = crate::programa::ruta_comando_registrado();
    if !conviene_reubicar_registro(comando.as_deref()) {
        return;
    }
    match crate::instalador::registrar_programa(&exe) {
        Ok(()) => crate::registro::registrar(&format!("«Abrir con» actualizado a {}", exe.display())),
        Err(e) => crate::registro::registrar(&format!("error: no pude actualizar «Abrir con»: {e}")),
    };
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn finalizacion_inmediata_durante_el_envio_desbloquea_sin_esperar_la_caducidad() {
        let generacion = AtomicU64::new(0);
        let menu_desde = AtomicU64::new(0);
        let menu_abierto = AtomicBool::new(false);
        let gen = 1;
        // El trabajador puede terminar en el acto (entrega inmediata): su
        // liberación ocurre dentro del propio envío. Con el estado publicado
        // antes de enviar, esa liberación sí ve su generación y desbloquea
        // ya, sin esperar a que expire `MENU_CADUCA_MS` (20 s).
        let enviado = publicar_y_enviar(gen, 1000, &generacion, &menu_desde, &menu_abierto, || {
            liberar_menu_en(gen, &generacion, &menu_abierto);
            true
        });
        assert!(enviado);
        assert_eq!(generacion.load(Ordering::Relaxed), gen);
        assert_eq!(menu_desde.load(Ordering::Relaxed), 1000);
        assert!(
            !menu_abierto.load(Ordering::Relaxed),
            "debió desbloquearse ya, sin esperar MENU_CADUCA_MS"
        );
    }

    #[test]
    fn si_el_envio_falla_solo_revierte_lo_propio() {
        // Envío fallido con la generación propia: se revierte el menú.
        let generacion = AtomicU64::new(0);
        let menu_desde = AtomicU64::new(0);
        let menu_abierto = AtomicBool::new(false);
        let enviado = publicar_y_enviar(1, 1000, &generacion, &menu_desde, &menu_abierto, || false);
        assert!(!enviado);
        assert!(!menu_abierto.load(Ordering::Relaxed));

        // Envío fallido pero la generación ya no es la propia (pausa/reinicio
        // o un clic más nuevo en medio): no se toca el menú ajeno.
        let generacion = AtomicU64::new(0);
        let menu_desde = AtomicU64::new(0);
        let menu_abierto = AtomicBool::new(false);
        let enviado = publicar_y_enviar(1, 1000, &generacion, &menu_desde, &menu_abierto, || {
            generacion.store(2, Ordering::Relaxed);
            menu_abierto.store(true, Ordering::Relaxed);
            false
        });
        assert!(!enviado);
        assert_eq!(generacion.load(Ordering::Relaxed), 2);
        assert!(menu_abierto.load(Ordering::Relaxed));
    }

    #[test]
    fn invalidar_impide_que_una_tarea_vieja_libere_el_menu_nuevo() {
        let generacion = AtomicU64::new(0);
        let menu_desde = AtomicU64::new(0);
        let menu_abierto = AtomicBool::new(false);
        publicar_menu(1, 1000, &generacion, &menu_desde, &menu_abierto);
        assert!(menu_abierto.load(Ordering::Relaxed));

        let nueva = invalidar_tareas(&generacion, &menu_abierto);
        assert_eq!(nueva, 2);
        assert!(!menu_abierto.load(Ordering::Relaxed));

        publicar_menu(nueva, 2000, &generacion, &menu_desde, &menu_abierto);
        liberar_menu_en(1, &generacion, &menu_abierto); // tarea vieja
        assert!(menu_abierto.load(Ordering::Relaxed), "la tarea vieja no debe liberar el menú nuevo");
        liberar_menu_en(nueva, &generacion, &menu_abierto);
        assert!(!menu_abierto.load(Ordering::Relaxed));
    }

    #[test]
    fn tarea_bloqueada_superando_limite_corto_exige_relanzar_aunque_el_hilo_viva() {
        let tarea_desde = AtomicU64::new(0);
        let ultimo_latido = AtomicU64::new(0);
        let limite = 50; // ms: corto a propósito en la prueba

        marcar_inicio_tarea(1000, &tarea_desde, &ultimo_latido);
        assert_eq!(tarea_desde.load(Ordering::Relaxed), 1000);
        assert_eq!(ultimo_latido.load(Ordering::Relaxed), 1000);
        assert!(!tarea_bloqueada(&tarea_desde, &ultimo_latido, 1049, limite));
        assert!(!supervision_exige_relanzamiento(true, &tarea_desde, &ultimo_latido, 1049, limite));

        // Aunque el hilo trabajador siga vivo, una tarea que supera el
        // límite debe mandar relanzar el daemon.
        assert!(tarea_bloqueada(&tarea_desde, &ultimo_latido, 1051, limite));
        assert!(supervision_exige_relanzamiento(true, &tarea_desde, &ultimo_latido, 1051, limite));

        marcar_fin_tarea(2000, &tarea_desde, &ultimo_latido);
        assert_eq!(tarea_desde.load(Ordering::Relaxed), 0);
        assert_eq!(ultimo_latido.load(Ordering::Relaxed), 2000);
        assert!(!tarea_bloqueada(&tarea_desde, &ultimo_latido, 999_999, limite));
        assert!(!supervision_exige_relanzamiento(true, &tarea_desde, &ultimo_latido, 999_999, limite));
        // Sin hilo trabajador sí se relanza, como hasta ahora.
        assert!(supervision_exige_relanzamiento(false, &tarea_desde, &ultimo_latido, 999_999, limite));
    }

    #[test]
    fn panico_de_tarea_vieja_no_cierra_el_menu_de_una_generacion_nueva() {
        let generacion = AtomicU64::new(0);
        let menu_desde = AtomicU64::new(0);
        let menu_abierto = AtomicBool::new(false);
        publicar_menu(1, 1000, &generacion, &menu_desde, &menu_abierto);
        // El menú de la generación 1 expiró y ya se publicó uno nuevo.
        publicar_menu(2, 25_000, &generacion, &menu_desde, &menu_abierto);

        liberar_tras_panico(Some(1), &generacion, &menu_abierto);
        assert!(menu_abierto.load(Ordering::Relaxed), "el pánico viejo no debe cerrar el menú nuevo");

        // `CopiarIndice` no tiene generación: su pánico tampoco cierra un menú ajeno.
        liberar_tras_panico(None, &generacion, &menu_abierto);
        assert!(menu_abierto.load(Ordering::Relaxed));

        // La generación vigente sí se libera al entrar en pánico su tarea.
        liberar_tras_panico(Some(2), &generacion, &menu_abierto);
        assert!(!menu_abierto.load(Ordering::Relaxed));
    }

    #[test]
    fn caducidad_no_cierra_el_menu_de_una_generacion_nueva() {
        let generacion = AtomicU64::new(0);
        let menu_desde = AtomicU64::new(0);
        let menu_abierto = AtomicBool::new(false);
        publicar_menu(1, 1000, &generacion, &menu_desde, &menu_abierto);
        let gen_vista = 1; // generación leída al empezar a mirar si caducó
        // Mientras tanto se publicó un menú nuevo, todavía fresco.
        publicar_menu(2, 25_000, &generacion, &menu_desde, &menu_abierto);

        let ocupado = caducar_menu_si_vigente(gen_vista, 26_000, MENU_CADUCA_MS, &generacion, &menu_desde, &menu_abierto);
        assert!(ocupado);
        assert!(menu_abierto.load(Ordering::Relaxed));

        // Caducada la vigencia propia, sí se cierra.
        let ocupado = caducar_menu_si_vigente(2, 46_000, MENU_CADUCA_MS, &generacion, &menu_desde, &menu_abierto);
        assert!(!ocupado);
        assert!(!menu_abierto.load(Ordering::Relaxed));

        // Sin caducar, el menú sigue ocupado.
        publicar_menu(3, 50_000, &generacion, &menu_desde, &menu_abierto);
        assert!(caducar_menu_si_vigente(3, 60_000, MENU_CADUCA_MS, &generacion, &menu_desde, &menu_abierto));
        assert!(menu_abierto.load(Ordering::Relaxed));
    }

    #[test]
    fn linea_rendimiento_lista_etapas_y_mensajes() {
        let linea = linea_rendimiento(
            "anticlick",
            &[("resolver_libro", 3), ("leer_entradas", 10), ("leer_arbol", 25)],
            137,
        );
        assert_eq!(
            linea,
            "rendimiento anticlick: resolver_libro=3ms leer_entradas=10ms leer_arbol=25ms mensajes_win32=137"
        );
        let extraer = linea_rendimiento("copiar-capitulo", &[("extraer", 42)], 0);
        assert_eq!(extraer, "rendimiento copiar-capitulo: extraer=42ms mensajes_win32=0");
    }

    #[test]
    fn etapas_rendimiento_deja_solo_las_medianas_en_orden() {
        // Fallo al resolver: solo consta la etapa intentada, con lo que tardó.
        let parcial = etapas_rendimiento(&[
            ("resolver_libro", Some(7)),
            ("leer_entradas", None),
            ("leer_arbol", None),
        ]);
        assert_eq!(
            linea_rendimiento("anticlick", &parcial, 0),
            "rendimiento anticlick: resolver_libro=7ms mensajes_win32=0"
        );
        // Fallo al leer entradas: resolver + entradas, sin leer_arbol.
        let parcial = etapas_rendimiento(&[
            ("resolver_libro", Some(3)),
            ("leer_entradas", Some(50_000)),
            ("leer_arbol", None),
        ]);
        assert_eq!(
            linea_rendimiento("anticlick", &parcial, 0),
            "rendimiento anticlick: resolver_libro=3ms leer_entradas=50000ms mensajes_win32=0"
        );
        // Sin ninguna etapa medida no se inventa ninguna.
        assert!(etapas_rendimiento(&[("resolver_libro", None)]).is_empty());
    }

    // -- Caché de índices (2.3b): una entrada, clave ruta+tamaño+mtime. --
    fn archivo_cache(nombre: &str, contenido: &[u8]) -> PathBuf {
        let ruta = std::env::temp_dir().join(format!("sumatra-libra-cache-{nombre}-{}.epub", std::process::id()));
        std::fs::write(&ruta, contenido).unwrap();
        ruta
    }

    fn fijar_mtime_cache(ruta: &std::path::Path, cuando: std::time::SystemTime) {
        let f = std::fs::OpenOptions::new().write(true).open(ruta).unwrap();
        f.set_times(std::fs::FileTimes::new().set_modified(cuando)).unwrap();
    }

    fn entradas_cache_prueba(titulo: &str) -> Vec<crate::extractores::Entrada> {
        vec![crate::extractores::Entrada::new(
            0,
            titulo,
            crate::extractores::Destino::Spine { indice: 0, fragmento: String::new() },
        )]
    }

    /// Cargador que cuenta sus llamadas y titula según la llamada: si una
    /// segunda lectura devuelve «carga-1» sin contar, vino de la caché.
    fn cargador_contando(
        llamadas: &std::sync::Arc<AtomicUsize>,
    ) -> impl FnOnce(&std::path::Path) -> Result<Vec<crate::extractores::Entrada>, String> {
        let llamadas = std::sync::Arc::clone(llamadas);
        move |_ruta| {
            let n = llamadas.fetch_add(1, Ordering::Relaxed) + 1;
            Ok(entradas_cache_prueba(&format!("carga-{n}")))
        }
    }

    #[test]
    fn segunda_lectura_con_la_misma_clave_no_vuelve_a_leer_el_libro() {
        let ruta = archivo_cache("misma-clave", b"contenido");
        fijar_mtime_cache(&ruta, std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000));
        let cache = CacheEntradas::nueva();
        let llamadas = std::sync::Arc::new(AtomicUsize::new(0));

        let mut primera = cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 1);
        assert_eq!(primera, entradas_cache_prueba("carga-1"));
        // Tocar lo devuelto no debe tocar lo guardado: copia propia.
        primera.push(crate::extractores::Entrada::new(
            0,
            "extra",
            crate::extractores::Destino::Spine { indice: 1, fragmento: String::new() },
        ));

        let segunda = cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 1, "la segunda lectura debió venir de la caché");
        assert_eq!(segunda, entradas_cache_prueba("carga-1"));

        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn cambiar_el_tamano_recarga_aunque_el_mtime_sea_el_mismo() {
        let ruta = archivo_cache("cambia-tamano", b"12345");
        let t0 = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fijar_mtime_cache(&ruta, t0);
        let cache = CacheEntradas::nueva();
        let llamadas = std::sync::Arc::new(AtomicUsize::new(0));

        cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 1);

        // Otro tamaño, pero el mtime se repone al mismo instante.
        std::fs::write(&ruta, b"123456789").unwrap();
        fijar_mtime_cache(&ruta, t0);

        let segunda = cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 2, "distinto tamaño debió recargar");
        assert_eq!(segunda, entradas_cache_prueba("carga-2"));

        // Y la clave nueva ya quedó cacheada.
        cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 2);

        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn cambiar_el_mtime_recarga_aunque_el_tamano_sea_el_mismo() {
        let ruta = archivo_cache("cambia-mtime", b"12345");
        let t0 = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fijar_mtime_cache(&ruta, t0);
        let cache = CacheEntradas::nueva();
        let llamadas = std::sync::Arc::new(AtomicUsize::new(0));

        cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 1);

        // Mismo tamaño y contenido; solo se mueve el mtime.
        fijar_mtime_cache(&ruta, t0 + std::time::Duration::from_secs(60));

        let segunda = cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 2, "distinto mtime debió recargar");
        assert_eq!(segunda, entradas_cache_prueba("carga-2"));

        // Y la clave nueva ya quedó cacheada.
        cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 2);

        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn un_error_no_se_cachea_y_la_siguiente_llamada_reintenta() {
        let ruta = archivo_cache("error-no-cachea", b"contenido");
        fijar_mtime_cache(&ruta, std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000));
        let cache = CacheEntradas::nueva();
        let llamadas = std::sync::Arc::new(AtomicUsize::new(0));

        let fallo = {
            let llamadas = std::sync::Arc::clone(&llamadas);
            move |_ruta: &std::path::Path| {
                llamadas.fetch_add(1, Ordering::Relaxed);
                Err("fallo de prueba".to_string())
            }
        };
        assert_eq!(cache.obtener(&ruta, fallo).unwrap_err(), "fallo de prueba");
        assert_eq!(llamadas.load(Ordering::Relaxed), 1);

        // La siguiente llamada reintenta el cargador (no repite el error guardado).
        let ok = cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 2, "tras un error debió reintentar");
        assert_eq!(ok, entradas_cache_prueba("carga-2"));

        // Y el éxito sí quedó cacheado.
        cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 2);

        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn una_ruta_distinta_recarga_y_desplaza_a_la_anterior() {
        let ruta_a = archivo_cache("ruta-a", b"mismo contenido");
        let ruta_b = archivo_cache("ruta-b", b"mismo contenido");
        let t0 = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fijar_mtime_cache(&ruta_a, t0);
        fijar_mtime_cache(&ruta_b, t0);
        let cache = CacheEntradas::nueva();
        let llamadas = std::sync::Arc::new(AtomicUsize::new(0));

        cache.obtener(&ruta_a, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 1);

        // Mismo tamaño y mtime: solo cambia la ruta.
        cache.obtener(&ruta_b, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 2, "otra ruta debió recargar");

        // La caché guarda una sola entrada: volver a la primera recarga.
        cache.obtener(&ruta_a, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 3, "la entrada anterior ya fue desplazada");

        cache.obtener(&ruta_a, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 3);

        let _ = std::fs::remove_file(&ruta_a);
        let _ = std::fs::remove_file(&ruta_b);
    }

    #[test]
    fn una_ruta_con_otras_mayusculas_usa_la_misma_entrada() {
        let ruta = archivo_cache("con-MAYUSCULAS", b"contenido");
        fijar_mtime_cache(&ruta, std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000));
        let otra_forma = PathBuf::from(ruta.to_string_lossy().to_uppercase());
        let cache = CacheEntradas::nueva();
        let llamadas = std::sync::Arc::new(AtomicUsize::new(0));

        cache.obtener(&ruta, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 1);

        cache.obtener(&otra_forma, cargador_contando(&llamadas)).unwrap();
        assert_eq!(llamadas.load(Ordering::Relaxed), 1, "Windows no distingue estas rutas");

        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn copiar_indice_resuelve_sobre_la_raiz_capturada_al_pulsar() {
        // Ctrl+Alt+T: la raíz se captura al pulsar y el trabajador resuelve
        // sobre ESA ventana aunque para cuando se atiende la tarea el foco
        // ya haya saltado a otro libro.
        let raiz_a = 0xA001usize;
        let libro_a = PathBuf::from(r"D:\libros-a\LibroA.epub");
        let ruta = ruta_copiar_indice_desde(raiz_a, |hw| {
            assert_eq!(hw.0 as usize, raiz_a, "debió resolver sobre la ventana capturada al pulsar");
            Some(libro_a.clone())
        });
        assert_eq!(ruta, Some(libro_a.clone()));
        // Sin ventana capturada no se consulta al resolvedor: nunca se cae
        // en silencio al libro que esté al frente cuando se atiende la cola.
        let ruta = ruta_copiar_indice_desde(0, |_hw| panic!("sin raíz capturada no debió resolver nada"));
        assert_eq!(ruta, None);

        // La confirmación nombra el archivo copiado, no solo cuántas entradas.
        let texto = texto_confirmacion_copiar_indice(3, Path::new(r"D:\libros\Mi Libro.epub"));
        assert!(texto.contains("3 entradas"), "falta el conteo: {texto}");
        assert!(texto.contains("Mi Libro.epub"), "falta el nombre del archivo: {texto}");
    }

    #[test]
    fn parsear_rango_casos() {
        // G11: casos exactos del parser del prompt de rango.
        assert_eq!(parsear_rango("12-30"), Some((12, 30)));
        assert_eq!(parsear_rango("12\u{2013}30"), Some((12, 30))); // en-dash
        assert_eq!(parsear_rango(" 12 - 30 "), Some((12, 30)));
        assert_eq!(parsear_rango("12"), Some((12, 12)));
        assert_eq!(parsear_rango("0"), None);
        assert_eq!(parsear_rango("30-12"), None);
        assert_eq!(parsear_rango("abc"), None);
        assert_eq!(parsear_rango("12-"), None);
    }

    #[test]
    fn autocierre_bajo_demanda_espera_gracia_y_respeta_modo_residente() {
        // Sin ver ventana aún: respeta gracia de arranque (15 s).
        let mut st = EstadoAutoCierre::nuevo(1_000);
        assert!(!supervisar_autocierre_estado(&mut st, false, false, false, 15_999, 15_000, 5_000));
        assert!(supervisar_autocierre_estado(&mut st, false, false, false, 16_000, 15_000, 5_000));

        // Tras ver una ventana y cerrarse: espera gracia de cierre (5 s).
        let mut st = EstadoAutoCierre::nuevo(1_000);
        assert!(!supervisar_autocierre_estado(&mut st, false, true, false, 2_000, 15_000, 5_000));
        assert!(!supervisar_autocierre_estado(&mut st, false, false, false, 10_000, 15_000, 5_000));
        assert!(!supervisar_autocierre_estado(&mut st, false, false, false, 14_999, 15_000, 5_000));
        assert!(supervisar_autocierre_estado(&mut st, false, false, false, 15_000, 15_000, 5_000));

        // Si el daemon está ocupado (copiando / menú abierto), no se cierra y reinicia la gracia.
        let mut st = EstadoAutoCierre::nuevo(1_000);
        assert!(!supervisar_autocierre_estado(&mut st, false, true, false, 2_000, 15_000, 5_000));
        assert!(!supervisar_autocierre_estado(&mut st, false, false, true, 10_000, 15_000, 5_000));
        assert!(!supervisar_autocierre_estado(&mut st, false, false, false, 14_000, 15_000, 5_000));
        assert!(supervisar_autocierre_estado(&mut st, false, false, false, 19_000, 15_000, 5_000));

        // En modo residente nunca se autocierra.
        let mut st = EstadoAutoCierre::nuevo(1_000);
        assert!(!supervisar_autocierre_estado(&mut st, true, false, false, 999_999, 15_000, 5_000));
    }

    #[test]
    fn reubicar_registro_solo_si_el_exe_registrado_ya_no_existe() {
        assert_eq!(
            exe_de_comando(r#""C:\kit con espacios\sumatra-libra.exe" lanzar "%1""#).as_deref(),
            Some(std::path::Path::new(r"C:\kit con espacios\sumatra-libra.exe"))
        );
        assert_eq!(
            exe_de_comando(r"C:\kit\sumatra-libra.exe lanzar %1").as_deref(),
            Some(std::path::Path::new(r"C:\kit\sumatra-libra.exe"))
        );
        assert_eq!(exe_de_comando("   ").as_deref(), None);
        let f = std::env::temp_dir().join(format!("libra-reg-existe-{}.exe", std::process::id()));
        std::fs::write(&f, b"MZ").unwrap();
        let cmd = format!("\"{}\" lanzar \"%1\"", f.display());
        assert!(!conviene_reubicar_registro(Some(&cmd)));
        assert!(!conviene_reubicar_registro(None));
        assert!(conviene_reubicar_registro(Some(
            r#""C:\carpeta-inexistente-libra-xyz\sumatra-libra.exe" lanzar "%1""#
        )));
        let _ = std::fs::remove_file(&f);
    }
}
