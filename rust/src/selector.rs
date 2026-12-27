//! Ventanas Win32 ligeras: el selector de capítulos / lecturas recientes
//! (buscar sin tildes, ↑↓, Enter elige, Esc cierra — paridad con el selector
//! Tk del kit Python) y el prompt de rango de páginas. Instancia única por
//! mutex. El estado viaja en el `lpCreateParams` de `CreateWindowExW` para
//! estar disponible ya en `WM_CREATE`.

use std::ffi::c_void;
use std::sync::OnceLock;
use windows::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetCursorPos, GetMessageW, GetParent, GetWindowTextLengthW, GetWindowTextW, IsWindow,
    MSG, PostQuitMessage, RegisterClassW, SendMessageW, SetWindowLongPtrW,
    ShowWindow, TranslateMessage, DispatchMessageW, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW, WM_CREATE,
    WM_DESTROY, WM_SETFONT, SW_SHOW,
};
use windows::core::{PCWSTR, w};

const CLASE_SELECTOR: &str = "SumatraLibraSelector";
const CLASE_PROMPT: &str = "SumatraLibraPrompt";

// Solo se publica WM_QUIT al destruirse una ventana que estaba dentro de su
// bucle de mensajes. Un WM_CREATE fallido destruye la ventana antes de
// entrar al bucle: si publicara WM_QUIT, el siguiente selector del mismo
// hilo saldría al instante con la ventana viva y el estado ya liberado.
// Por hilo (no global): cada bucle pone su propio flag en su propio hilo.
thread_local! {
    static EN_BUCLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn en_bucle() -> bool {
    EN_BUCLE.with(|c| c.get())
}

fn poner_en_bucle(v: bool) {
    EN_BUCLE.with(|c| c.set(v));
}

const WM_KEYDOWN: u32 = 0x0100;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const LB_ADDSTRING: u32 = 0x0180;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_SETCURSEL: u32 = 0x0186;
const LB_GETCURSEL: u32 = 0x0188;
const LB_GETCOUNT: u32 = 0x018B;

const LBN_SELCHANGE: u32 = 1;
const LBN_DBLCLK: u32 = 2;
const EM_SETCUEBANNER: u32 = 0x1501;
const EM_SETMARGINS: u32 = 0x00D3;
const WM_SIZE: u32 = 0x0005;
const WM_COMMAND: u32 = 0x0111;
const WM_MEASUREITEM: u32 = 0x002C;
const WM_DRAWITEM: u32 = 0x002B;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
const WM_GETMINMAXINFO: u32 = 0x0024;
const WM_SETREDRAW: u32 = 0x000B;

/// Paleta del selector: la del icono verde de Sumatra Libra.
const VERDE: u32 = 0x004F_7D2E; // #2E7D4F en COLORREF (0x00BBGGRR)
const VERDE_SUAVE: u32 = 0x00E2_EFDC; // #DCEFE2
const TEXTO: u32 = 0x001A_1A1A;
const TEXTO_TENUE: u32 = 0x0060_6060;
const ALTO_FILA: u32 = 26;
const MARGEN: i32 = 12;

struct EstadoSelector {
    items: Vec<String>,
    /// `items` sin tildes y en minúsculas, calculados una vez (no en cada tecla).
    normalizados: Vec<String>,
    /// Hay sangrías (índice con niveles): el nivel 0 va en seminegrita.
    hay_niveles: bool,
    filtrados: Vec<usize>,
    elegido: Option<usize>,
    edit: HWND,
    lista: HWND,
    estado: HWND,
}

fn nivel_de(item: &str) -> usize {
    (item.len() - item.trim_start_matches(' ').len()) / 2
}

/// Índices de `normalizados` que casan con la consulta (sin tildes,
/// minúsculas y recortada, igual que al teclear). Consulta vacía = todos.
fn indices_filtrados(normalizados: &[String], consulta: &str) -> Vec<usize> {
    let consulta = crate::limpieza::sin_tildes(consulta).to_lowercase();
    let consulta = consulta.trim();
    normalizados
        .iter()
        .enumerate()
        .filter(|(_, item)| consulta.is_empty() || item.contains(consulta))
        .map(|(i, _)| i)
        .collect()
}

/// Qué entrada se elige dada la posición en la lista visible: la posición
/// válida manda; sin posición (o fuera de rango) cae al primero filtrado.
fn elegido_en_lista(filtrados: &[usize], posicion: Option<usize>) -> Option<usize> {
    match posicion {
        Some(sel) if sel < filtrados.len() => Some(filtrados[sel]),
        _ => filtrados.first().copied(),
    }
}

fn elegir_actual(estado: &mut EstadoSelector) {
    let sel = unsafe { SendMessageW(estado.lista, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) }.0;
    let posicion = if sel >= 0 { Some(sel as usize) } else { None };
    if let Some(elegido) = elegido_en_lista(&estado.filtrados, posicion) {
        estado.elegido = Some(elegido);
    }
}

struct EstadoPrompt {
    texto: Option<String>,
    etiqueta: String,
    edit: HWND,
}

/// Decisión tras mostrar un selector: lo elegido, la cancelación del
/// usuario (Esc) o un fallo al crear la ventana. Mantener `Cancelado` y
/// `Fallo` separados es el punto de 3.3b: cancelar es silencio (código 0)
/// y fallar avisa (código 1 en los comandos CLI).
#[derive(Debug)]
pub enum DecisionSelector<T> {
    Elegido(T),
    Cancelado,
    Fallo(String),
}

/// Mapeo puro `Result<Option<T>, String>` -> `DecisionSelector<T>`, para
/// que los llamadores compartan la misma distinción sin repetirla.
pub fn decision_selector<T>(resultado: Result<Option<T>, String>) -> DecisionSelector<T> {
    match resultado {
        Ok(Some(valor)) => DecisionSelector::Elegido(valor),
        Ok(None) => DecisionSelector::Cancelado,
        Err(e) => DecisionSelector::Fallo(e),
    }
}

fn cerrar_mango(mango: HANDLE) {
    if !mango.is_invalid() {
        unsafe {
            let _ = CloseHandle(mango);
        }
    }
}

/// Guardia RAII del mutex de instancia única, una por llamada a
/// `elegir` o a `pedir_texto`.
/// `Drop` toma mango y cerrador con `take()`: cierra exactamente una vez y
/// el handle nunca se reusa entre llamadas (fuera queda el `OnceLock` con
/// mango ya cerrado de 3.3). El cerrador es inyectable para probarlo sin
/// un handle real.
struct GuardiaSelector {
    mango: Option<HANDLE>,
    al_cerrar: Option<Box<dyn FnOnce(HANDLE)>>,
}

impl GuardiaSelector {
    fn nueva(mango: HANDLE) -> Self {
        GuardiaSelector { mango: Some(mango), al_cerrar: Some(Box::new(cerrar_mango)) }
    }

    #[cfg(test)]
    fn con_cerrador(mango: HANDLE, al_cerrar: impl FnOnce(HANDLE) + 'static) -> Self {
        GuardiaSelector { mango: Some(mango), al_cerrar: Some(Box::new(al_cerrar)) }
    }
}

impl Drop for GuardiaSelector {
    fn drop(&mut self) {
        if let (Some(mango), Some(al_cerrar)) = (self.mango.take(), self.al_cerrar.take()) {
            al_cerrar(mango);
        }
    }
}

enum AdquisicionMutexSelector {
    Guardia(GuardiaSelector),
    YaExiste,
}

fn instancia() -> windows::Win32::Foundation::HINSTANCE {
    let m = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) };
    windows::Win32::Foundation::HINSTANCE(m.map(|h| h.0).unwrap_or(std::ptr::null_mut()))
}

fn anchos(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Adquiere el mutex del selector para esta llamada. Si ya hay otro selector
/// vivo devuelve `YaExiste` (y cierra el mango duplicado que devolvió
/// `CreateMutexW`): el llamador trae el selector existente al frente y
/// responde `Ok(None)`, como hasta ahora. Sin `OnceLock`: cada llamada
/// estrena mango y su `GuardiaSelector` lo cierra una sola vez al salir.
fn adquirir_mutex_selector() -> Result<AdquisicionMutexSelector, String> {
    use windows::Win32::System::Threading::CreateMutexW;
    match unsafe { CreateMutexW(None, false, w!("Local\\SumatraLibraSelectorMutex")) } {
        Err(e) => Err(format!("No se pudo crear el mutex del selector: {e}")),
        Ok(mango) => {
            if unsafe { GetLastError() }.0 == 183 {
                // ERROR_ALREADY_EXISTS: ya hay un selector en este equipo.
                cerrar_mango(mango);
                Ok(AdquisicionMutexSelector::YaExiste)
            } else {
                Ok(AdquisicionMutexSelector::Guardia(GuardiaSelector::nueva(mango)))
            }
        }
    }
}

fn registrar_clase(nombre: &str, proc: windows::Win32::UI::WindowsAndMessaging::WNDPROC) -> Result<(), String> {
    use windows::Win32::Graphics::Gdi::HBRUSH;
    use windows::Win32::UI::WindowsAndMessaging::{IDC_ARROW, LoadCursorW};
    let clase_w = anchos(nombre);
    let mut wc: WNDCLASSW = unsafe { std::mem::zeroed() };
    wc.lpfnWndProc = proc;
    wc.hInstance = instancia();
    wc.lpszClassName = PCWSTR(clase_w.as_ptr());
    // Fondo y cursor propios: sin ellos los márgenes quedaban sin pintar.
    wc.hbrBackground = HBRUSH((5 + 1) as *mut c_void); // COLOR_WINDOW + 1
    wc.hCursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    // El icono verde del exe (grupo 1, embebido por winres) en la barra de título.
    wc.hIcon = unsafe {
        windows::Win32::UI::WindowsAndMessaging::LoadIconW(Some(instancia()), PCWSTR(std::ptr::without_provenance::<u16>(1)))
    }
    .unwrap_or_default();
    if unsafe { RegisterClassW(&wc) != 0 } {
        return Ok(());
    }
    let codigo = unsafe { GetLastError() }.0;
    // 1410 = ERROR_CLASS_ALREADY_EXISTS: en el daemon el prompt se repite en
    // el mismo proceso y la clase ya está registrada; eso es éxito, no fallo.
    if codigo == 1410 {
        Ok(())
    } else {
        Err(format!("No se pudo registrar la clase de ventana «{nombre}»: error {codigo}"))
    }
}

/// Segoe UI 10 pt (normal y seminegrita), creadas una vez por proceso.
fn fuente(seminegrita: bool) -> windows::Win32::Graphics::Gdi::HFONT {
    use windows::Win32::Graphics::Gdi::{
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, FF_SWISS,
        HFONT, OUT_DEFAULT_PRECIS,
    };
    static NORMAL: OnceLock<usize> = OnceLock::new();
    static SEMI: OnceLock<usize> = OnceLock::new();
    let celda = if seminegrita { &SEMI } else { &NORMAL };
    let h = *celda.get_or_init(|| {
        let f = unsafe {
            CreateFontW(
                -14,
                0,
                0,
                0,
                if seminegrita { 600 } else { 400 },
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                w!("Segoe UI"),
            )
        };
        f.0 as usize
    });
    HFONT(h as *mut c_void)
}

fn poner_fuente(hwnd: HWND) {
    let font = fuente(false);
    unsafe {
        SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
    }
}

fn miles(n: usize) -> String {
    crate::pesado::miles(n)
}

fn actualizar_estado(estado: &EstadoSelector) {
    let total = estado.items.len();
    let texto = if estado.filtrados.is_empty() {
        "Sin resultados · Esc cierra".to_string()
    } else if estado.filtrados.len() == total {
        format!("{} entradas · ↑↓ para moverte · Enter elige · Esc cierra", miles(total))
    } else {
        format!("{} de {} · Enter elige · Esc cierra", miles(estado.filtrados.len()), miles(total))
    };
    let t = anchos(&texto);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(estado.estado, PCWSTR(t.as_ptr()));
    }
}

/// Coloca edit, lista y línea de estado según el tamaño de la ventana.
fn distribuir(estado: &EstadoSelector, ancho: i32, alto: i32) {
    use windows::Win32::UI::WindowsAndMessaging::MoveWindow;
    let util = (ancho - 2 * MARGEN).max(100);
    let alto_estado = 20;
    let y_lista = MARGEN + 30 + 8;
    let alto_lista = (alto - y_lista - alto_estado - MARGEN - 6).max(60);
    unsafe {
        let _ = MoveWindow(estado.edit, MARGEN, MARGEN, util, 30, true);
        let _ = MoveWindow(estado.lista, MARGEN, y_lista, util, alto_lista, true);
        let _ = MoveWindow(estado.estado, MARGEN, y_lista + alto_lista + 6, util, alto_estado, true);
    }
}

/// Una fila del índice: sangría por nivel, seminegrita en el nivel 0 y la
/// fila elegida con fondo verde suave y barra verde a la izquierda.
fn dibujar_fila(estado: &EstadoSelector, dis: &windows::Win32::UI::Controls::DRAWITEMSTRUCT) {
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateSolidBrush, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW,
        FillRect, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    let fila = dis.itemID as usize;
    let Some(&i) = estado.filtrados.get(fila) else { return };
    let item = &estado.items[i];
    let nivel = nivel_de(item);
    let elegida = dis.itemState.0 & 0x0001 != 0; // ODS_SELECTED
    let hdc = dis.hDC;
    let r = dis.rcItem;
    unsafe {
        let fondo = CreateSolidBrush(COLORREF(if elegida { VERDE_SUAVE } else { 0x00FF_FFFF }));
        FillRect(hdc, &r, fondo);
        let _ = DeleteObject(fondo.into());
        if elegida {
            let barra = CreateSolidBrush(COLORREF(VERDE));
            let rb = RECT { left: r.left, top: r.top + 3, right: r.left + 3, bottom: r.bottom - 3 };
            FillRect(hdc, &rb, barra);
            let _ = DeleteObject(barra.into());
        }
        let negrita = estado.hay_niveles && nivel == 0;
        let previa = SelectObject(hdc, fuente(negrita).into());
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(if nivel >= 2 && !elegida { TEXTO_TENUE } else { TEXTO }));
        let mut rt = RECT { left: r.left + 10 + (nivel as i32) * 18, top: r.top, right: r.right - 6, bottom: r.bottom };
        let mut t: Vec<u16> = item.trim_start().encode_utf16().collect();
        DrawTextW(hdc, &mut t, &mut rt, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
        SelectObject(hdc, previa);
    }
}

fn texto_de(hwnd: HWND) -> String {
    let largo = unsafe { GetWindowTextLengthW(hwnd) };
    if largo <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (largo + 1) as usize];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if n <= 0 {
        return String::new();
    }
    buf.truncate(n as usize);
    String::from_utf16_lossy(&buf)
}

fn rellenar_lista(estado: &mut EstadoSelector) {
    estado.filtrados = indices_filtrados(&estado.normalizados, &texto_de(estado.edit));
    unsafe {
        // Sin repintar fila a fila: con 1.800 entradas el parpadeo se notaba.
        SendMessageW(estado.lista, WM_SETREDRAW, Some(WPARAM(0)), Some(LPARAM(0)));
        SendMessageW(estado.lista, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for &i in &estado.filtrados {
            let texto = anchos(&estado.items[i]);
            SendMessageW(estado.lista, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(texto.as_ptr() as isize)));
        }
        if !estado.filtrados.is_empty() {
            SendMessageW(estado.lista, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        }
        SendMessageW(estado.lista, WM_SETREDRAW, Some(WPARAM(1)), Some(LPARAM(0)));
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(estado.lista), None, true);
    }
    actualizar_estado(estado);
}

unsafe extern "system" fn sub_edit_selector(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    refdata: usize,
) -> LRESULT {
    let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    let estado = unsafe { &mut *(refdata as *mut EstadoSelector) };
    let principal = unsafe { GetParent(hwnd) }.unwrap_or_default();
    if msg == WM_KEYDOWN {
        match wparam.0 as u32 {
            VK_UP | VK_DOWN => unsafe {
                let actual = SendMessageW(estado.lista, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
                let total = SendMessageW(estado.lista, LB_GETCOUNT, Some(WPARAM(0)), Some(LPARAM(0))).0;
                if total > 0 {
                    let nuevo = if wparam.0 as u32 == VK_UP {
                        (actual - 1).max(0)
                    } else {
                        (actual + 1).min(total - 1)
                    };
                    SendMessageW(estado.lista, LB_SETCURSEL, Some(WPARAM(nuevo as usize)), Some(LPARAM(0)));
                }
                return LRESULT(0);
            },
            VK_RETURN => unsafe {
                elegir_actual(estado);
                let _ = DestroyWindow(principal);
                return LRESULT(0);
            },
            VK_ESCAPE => unsafe {
                let _ = DestroyWindow(principal);
                return LRESULT(0);
            },
            _ => {}
        }
        return res;
    }
    res
}

unsafe extern "system" fn proc_selector(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, WS_CHILD, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL};
    let estado_de = |h: HWND| -> Option<&mut EstadoSelector> {
        let p = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) } as *mut EstadoSelector;
        if p.is_null() { None } else { Some(unsafe { &mut *p }) }
    };
    match msg {
        WM_CREATE => {
            let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            let estado_ptr = cs.lpCreateParams as *mut EstadoSelector;
            if estado_ptr.is_null() {
                return LRESULT(-1); // sin estado no hay selector: Err arriba
            }
            // Ya aquí: WM_MEASUREITEM/WM_DRAWITEM pueden llegar antes de que
            // CreateWindowExW vuelva.
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, estado_ptr as isize) };
            let estado = unsafe { &mut *estado_ptr };
            let inst = instancia();
            let crear = |clase: PCWSTR, estilo: WINDOW_STYLE, ex: u32| unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(ex),
                    clase,
                    PCWSTR::null(),
                    WS_VISIBLE | WS_CHILD | estilo,
                    0,
                    0,
                    10,
                    10,
                    Some(hwnd),
                    None,
                    Some(inst),
                    None,
                )
            };
            // EDIT con ES_AUTOHSCROLL y borde 3D; LISTBOX con LBS_NOTIFY |
            // LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT.
            let edit = crear(w!("EDIT"), WS_TABSTOP | WINDOW_STYLE(0x80), 0x200);
            let lista = crear(w!("LISTBOX"), WS_VSCROLL | WS_TABSTOP | WINDOW_STYLE(0x0001 | 0x0010 | 0x0040 | 0x0100), 0x200);
            let linea = crear(w!("STATIC"), WINDOW_STYLE(0), 0);
            if let (Ok(edit), Ok(lista), Ok(linea)) = (edit, lista, linea) {
                estado.edit = edit;
                estado.lista = lista;
                estado.estado = linea;
                poner_fuente(edit);
                poner_fuente(lista);
                poner_fuente(linea);
                let total = estado.items.len();
                let guia = anchos(&format!("Escribe para filtrar entre {} entradas…", miles(total)));
                unsafe {
                    SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(guia.as_ptr() as isize)));
                    SendMessageW(edit, EM_SETMARGINS, Some(WPARAM(3)), Some(LPARAM((8 | (8 << 16)) as isize)));
                    let _ = SetWindowSubclass(edit, Some(sub_edit_selector), 1, estado_ptr as usize);
                }
                let mut r = windows::Win32::Foundation::RECT::default();
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r);
                }
                distribuir(estado, r.right, r.bottom);
                rellenar_lista(estado);
                return LRESULT(0);
            }
            // -1 en WM_CREATE aborta CreateWindowExW: `elegir` lo ve como Err.
            LRESULT(-1)
        }
        WM_SIZE => {
            if let Some(estado) = estado_de(hwnd) {
                if !estado.edit.is_invalid() {
                    let ancho = (lparam.0 & 0xFFFF) as i32;
                    let alto = ((lparam.0 >> 16) & 0xFFFF) as i32;
                    distribuir(estado, ancho, alto);
                }
            }
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mmi = unsafe { &mut *(lparam.0 as *mut windows::Win32::UI::WindowsAndMessaging::MINMAXINFO) };
            mmi.ptMinTrackSize = POINT { x: 380, y: 260 };
            LRESULT(0)
        }
        WM_MEASUREITEM => {
            let mis = unsafe { &mut *(lparam.0 as *mut windows::Win32::UI::Controls::MEASUREITEMSTRUCT) };
            mis.itemHeight = ALTO_FILA;
            LRESULT(1)
        }
        WM_DRAWITEM => {
            let dis = unsafe { &*(lparam.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT) };
            if let Some(estado) = estado_de(hwnd) {
                if dis.hwndItem == estado.lista {
                    dibujar_fila(estado, dis);
                    return LRESULT(1);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CTLCOLORSTATIC => {
            use windows::Win32::Foundation::COLORREF;
            use windows::Win32::Graphics::Gdi::{GetSysColorBrush, HDC, SYS_COLOR_INDEX, SetBkMode, SetTextColor, TRANSPARENT};
            let hdc = HDC(wparam.0 as *mut c_void);
            unsafe {
                SetTextColor(hdc, COLORREF(TEXTO_TENUE));
                SetBkMode(hdc, TRANSPARENT);
                LRESULT(GetSysColorBrush(SYS_COLOR_INDEX(5)).0 as isize) // COLOR_WINDOW
            }
        }
        WM_COMMAND => {
            let aviso = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if let Some(estado) = estado_de(hwnd) {
                // EN_CHANGE: cubre teclear, borrar y pegar (WM_CHAR no veía el pegado).
                if HWND(lparam.0 as *mut c_void) == estado.edit && aviso == 0x0300 {
                    rellenar_lista(estado);
                    return LRESULT(0);
                }
                if HWND(lparam.0 as *mut c_void) == estado.lista {
                    if aviso == LBN_DBLCLK {
                        elegir_actual(estado);
                        unsafe {
                            let _ = DestroyWindow(hwnd);
                        }
                    } else if aviso == LBN_SELCHANGE {
                        // El foco vuelve al buscador: Enter y la escritura siguen funcionando.
                        unsafe {
                            let _ = SetFocus(Some(estado.edit));
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if en_bucle() {
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Crea la ventana principal (selector o prompt) con `WS_EX_TOPMOST`. Es el
/// paso falible factorizado de 3.3b: si `CreateWindowExW` falla —clase no
/// registrada o un `WM_CREATE` que devuelve -1 por no poder crear los hijos—
/// devuelve `Err` con el mensaje listo para avisar, nunca un silencio.
#[allow(clippy::too_many_arguments)]
fn crear_ventana_principal(
    clase: &str,
    titulo: &str,
    estilo: WINDOW_STYLE,
    x: i32,
    y: i32,
    ancho: i32,
    alto: i32,
    estado: *const c_void,
) -> Result<HWND, String> {
    let clase_w = anchos(clase);
    let titulo_w = anchos(titulo);
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0x08), // WS_EX_TOPMOST
            PCWSTR(clase_w.as_ptr()),
            PCWSTR(titulo_w.as_ptr()),
            estilo,
            x,
            y,
            ancho,
            alto,
            None,
            None,
            Some(instancia()),
            Some(estado),
        )
    }
    .map_err(|e| format!("No se pudo crear la ventana «{titulo}» ({clase}): {e}"))
}

/// Selector rápido: elige un índice de `items`.
/// `Ok(Some(i))` = elección, `Ok(None)` = Esc o ya había otro selector (se
/// trae al frente), `Err(_)` = no se pudo crear la ventana/clase.
pub fn elegir(titulo: &str, items: &[String]) -> Result<Option<usize>, String> {
    // La guardia vive hasta el final de la llamada: su Drop cierra el mutex
    // exactamente una vez, también si la creación de la ventana falla.
    let _guardia = match adquirir_mutex_selector()? {
        AdquisicionMutexSelector::YaExiste => {
            // El mutex es compartido con el prompt de páginas: traer al frente
            // la ventana que de verdad esté abierta, sea de esta clase o de la otra.
            traer_al_frente_de_estas(&[CLASE_SELECTOR, CLASE_PROMPT]);
            return Ok(None);
        }
        AdquisicionMutexSelector::Guardia(guardia) => guardia,
    };
    registrar_clase(CLASE_SELECTOR, Some(proc_selector))?;
    let mut estado = EstadoSelector {
        items: items.to_vec(),
        normalizados: items.iter().map(|i| crate::limpieza::sin_tildes(i).to_lowercase()).collect(),
        hay_niveles: items.iter().any(|i| i.starts_with(' ')),
        filtrados: Vec::new(),
        elegido: None,
        edit: HWND::default(),
        lista: HWND::default(),
        estado: HWND::default(),
    };
    let mut punto = POINT { x: 0, y: 0 };
    unsafe {
        let _ = GetCursorPos(&mut punto);
    }
    // Más alto si el índice es largo; siempre dentro de la pantalla.
    let (ancho, alto) = (620, if items.len() > 30 { 600 } else { 460 });
    let zona = unsafe {
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromPoint(punto, MONITOR_DEFAULTTONEAREST), &mut info);
        info.rcWork // el monitor del cursor, sin la barra de tareas
    };
    let x = (punto.x - ancho / 2).clamp(zona.left, (zona.right - ancho).max(zona.left));
    let y = (punto.y - 40).clamp(zona.top, (zona.bottom - alto).max(zona.top));
    let hwnd = crear_ventana_principal(
        CLASE_SELECTOR,
        titulo,
        WINDOW_STYLE(0x00CA0000 | 0x0004_0000 | 0x0001_0000), // CAPTION|SYSMENU|MINIMIZEBOX + THICKFRAME|MAXIMIZEBOX
        x,
        y,
        ancho,
        alto,
        &mut estado as *mut _ as *const c_void,
    )?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        if !estado.edit.is_invalid() {
            let _ = SetFocus(Some(estado.edit));
        }
    }
    traer_al_frente_hwnd(hwnd);
    bucle_mensajes(hwnd);
    Ok(estado.elegido)
}

unsafe extern "system" fn sub_edit_prompt(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    refdata: usize,
) -> LRESULT {
    let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    if msg == WM_KEYDOWN {
        let estado = unsafe { &mut *(refdata as *mut EstadoPrompt) };
        match wparam.0 as u32 {
            VK_RETURN => {
                let t = texto_de(hwnd);
                if !t.trim().is_empty() {
                    estado.texto = Some(t);
                }
                let _ = unsafe { DestroyWindow(GetParent(hwnd).unwrap_or_default()) };
                return LRESULT(0);
            }
            VK_ESCAPE => {
                let _ = unsafe { DestroyWindow(GetParent(hwnd).unwrap_or_default()) };
                return LRESULT(0);
            }
            _ => {}
        }
    }
    res
}

unsafe extern "system" fn proc_prompt(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{WS_CHILD, WS_VISIBLE};
    if msg == WM_CREATE {
        let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        let estado_ptr = cs.lpCreateParams as *mut EstadoPrompt;
        if !estado_ptr.is_null() {
            let estado = unsafe { &mut *estado_ptr };
            let inst = instancia();
            let edit = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0x200), // WS_EX_CLIENTEDGE
                    w!("EDIT"),
                    PCWSTR::null(),
                    WS_VISIBLE | WS_CHILD | WINDOW_STYLE(0x80),
                    12,
                    12,
                    296,
                    28,
                    Some(hwnd),
                    None,
                    Some(inst),
                    None,
                )
            };
            if let Ok(edit) = edit {
                estado.edit = edit;
                poner_fuente(edit);
                let guia = anchos(&estado.etiqueta);
                unsafe {
                    SendMessageW(edit, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(guia.as_ptr() as isize)));
                    SendMessageW(edit, EM_SETMARGINS, Some(WPARAM(3)), Some(LPARAM((8 | (8 << 16)) as isize)));
                    let _ = SetWindowSubclass(edit, Some(sub_edit_prompt), 1, estado_ptr as usize);
                }
                return LRESULT(0);
            }
            // -1 en WM_CREATE aborta CreateWindowExW: `pedir_texto` lo ve como Err.
            return LRESULT(-1);
        }
        return LRESULT(-1);
    }
    if msg == WM_DESTROY {
        if en_bucle() {
            unsafe { PostQuitMessage(0) };
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Prompt corto de una línea (rango de páginas). Enter confirma, Esc cancela.
/// `Ok(Some(t))` = texto, `Ok(None)` = Esc, Enter vacío o ya había un
/// selector/prompt abierto (se trae el prompt existente al frente, como en
/// `elegir`), `Err(_)` = no se pudo crear la ventana/clase.
pub fn pedir_texto(titulo: &str, etiqueta: &str) -> Result<Option<String>, String> {
    // El mismo mutex de instancia única que `elegir`: sin él, dos prompts
    // (p. ej. dos clics en «Copiar rango de páginas») abrían dos ventanas.
    let _guardia = match adquirir_mutex_selector()? {
        AdquisicionMutexSelector::YaExiste => {
            traer_al_frente_de_estas(&[CLASE_PROMPT, CLASE_SELECTOR]);
            return Ok(None);
        }
        AdquisicionMutexSelector::Guardia(guardia) => guardia,
    };
    registrar_clase(CLASE_PROMPT, Some(proc_prompt))?;
    let mut estado = EstadoPrompt { texto: None, etiqueta: etiqueta.to_string(), edit: HWND::default() };
    let mut punto = POINT { x: 0, y: 0 };
    unsafe {
        let _ = GetCursorPos(&mut punto);
    }
    let hwnd = crear_ventana_principal(
        CLASE_PROMPT,
        titulo,
        WINDOW_STYLE(0x00CA0000),
        (punto.x - 160).max(0),
        (punto.y - 20).max(0),
        336,
        88,
        &mut estado as *mut _ as *const c_void,
    )?;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut estado as *mut _ as isize);
        let _ = ShowWindow(hwnd, SW_SHOW);
        if !estado.edit.is_invalid() {
            let _ = SetFocus(Some(estado.edit));
        }
    }
    traer_al_frente_hwnd(hwnd);
    bucle_mensajes(hwnd);
    Ok(estado.texto)
}

fn bucle_mensajes(hwnd: HWND) {
    poner_en_bucle(true);
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        // 0 = WM_QUIT; -1 = error (con as_bool() el -1 giraría sin fin).
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if r == 0 || r == -1 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    poner_en_bucle(false);
    // Si se salió por un WM_QUIT ajeno o un error (no por cerrarse la
    // ventana), se destruye aquí: nunca queda una ventana viva con
    // GWLP_USERDATA apuntando al estado ya liberado de quien llamó. Como
    // EN_BUCLE ya es false, su WM_DESTROY no publica otro WM_QUIT.
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        if let Err(e) = unsafe { DestroyWindow(hwnd) } {
            crate::registro::registrar(&format!(
                "error: no pude destruir la ventana del selector ({p:?}) al salir del bucle: {e}",
                p = hwnd.0
            ));
        }
    }
}

fn traer_al_frente_de_estas(clases: &[&str]) {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, SW_RESTORE};
    for clase in clases {
        let clase_w = anchos(clase);
        unsafe {
            if let Ok(hwnd) = FindWindowW(PCWSTR(clase_w.as_ptr()), PCWSTR::null()) {
                if !hwnd.is_invalid() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                    return;
                }
            }
        }
    }
}

fn traer_al_frente_hwnd(hwnd: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::SetActiveWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId,
        SetForegroundWindow, SetWindowPos, SWP_NOMOVE, SWP_NOSIZE, HWND_TOPMOST,
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        );
        let _ = BringWindowToTop(hwnd);
        let _ = SetActiveWindow(hwnd);
        let frontal = GetForegroundWindow();
        // El retorno es el id de HILO (el puntero sería el de proceso).
        let hilo_otro = GetWindowThreadProcessId(frontal, None);
        let propio = windows::Win32::System::Threading::GetCurrentThreadId();
        let unido = hilo_otro != 0
            && hilo_otro != propio
            && windows::Win32::System::Threading::AttachThreadInput(hilo_otro, propio, true).as_bool();
        let _ = SetForegroundWindow(hwnd);
        if unido {
            let _ = windows::Win32::System::Threading::AttachThreadInput(hilo_otro, propio, false);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn normalizados_de(items: &[&str]) -> Vec<String> {
        items.iter().map(|i| crate::limpieza::sin_tildes(i).to_lowercase()).collect()
    }

    #[test]
    fn filtro_sin_tildes_y_vacio() {
        // G10: la consulta se normaliza igual que los ítems (sin tildes,
        // minúsculas, sin espacios de borde); vacío = todos.
        let items = normalizados_de(&["Capítulo uno", "Capítulo dos", "Portada"]);
        assert_eq!(indices_filtrados(&items, "capitulo"), vec![0, 1]);
        assert_eq!(indices_filtrados(&items, "CAPÍTULO DOS"), vec![1]);
        assert_eq!(indices_filtrados(&items, ""), vec![0, 1, 2]);
        assert_eq!(indices_filtrados(&items, "  portada "), vec![2]);
    }

    #[test]
    fn filtro_sin_resultados() {
        assert!(indices_filtrados(&normalizados_de(&["Uno"]), "zzz").is_empty());
    }

    #[test]
    fn decision_selector_distigue_cancelacion_de_error() {
        // 3.3b: Esc/cancelar = Ok(None) -> Cancelado (silencio, código 0);
        // fallo de creación = Err -> Fallo (mensaje visible, código 1).
        match decision_selector(Ok(Some(3usize))) {
            DecisionSelector::Elegido(n) => assert_eq!(n, 3),
            otro => panic!("debió ser Elegido(3), fue {otro:?}"),
        }
        match decision_selector(Ok(None::<usize>)) {
            DecisionSelector::Cancelado => {}
            otro => panic!("debió ser Cancelado, fue {otro:?}"),
        }
        match decision_selector::<usize>(Err("sin ventana".to_string())) {
            DecisionSelector::Fallo(e) => assert_eq!(e, "sin ventana"),
            otro => panic!("debió ser Fallo, fue {otro:?}"),
        }
    }

    #[test]
    fn guardia_cierra_exactamente_una_vez() {
        use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
        let cierres = std::sync::Arc::new(AtomicUsize::new(0));
        let contador = std::sync::Arc::clone(&cierres);
        {
            let _guardia = GuardiaSelector::con_cerrador(HANDLE::default(), move |_h| {
                contador.fetch_add(1, AtomicOrdering::Relaxed);
            });
        }
        assert_eq!(cierres.load(AtomicOrdering::Relaxed), 1, "Drop debe cerrar una sola vez");
        // La guardia de producción con handle inválido tampoco debe fallar.
        drop(GuardiaSelector::nueva(HANDLE::default()));
    }

    #[test]
    fn mutex_selector_adquirir_soltar_adquirir_no_reusa_handle_cerrado() {
        // 3.3b: sin crear ventanas, con el mutex real en este proceso:
        // adquirir -> otro intento ve YaExiste -> soltar -> adquirir de nuevo.
        let primera = adquirir_mutex_selector().expect("primer mutex");
        assert!(
            matches!(primera, AdquisicionMutexSelector::Guardia(_)),
            "la primera adquisición debió ser Guardia"
        );
        let segunda = adquirir_mutex_selector().expect("segundo mutex");
        assert!(
            matches!(segunda, AdquisicionMutexSelector::YaExiste),
            "con la primera viva, la segunda debió ver YaExiste"
        );
        // `pedir_texto` comparte este mismo mutex: con la primera viva debe
        // responder Ok(None) al momento (trae el prompt existente al frente
        // si lo hay), sin abrir una segunda ventana ni quedarse en su bucle.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(pedir_texto("Prueba mutex", "Páginas (ej. 12-30):"));
        });
        let resultado = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("pedir_texto debió responder al momento con el mutex tomado, sin abrir ventana");
        assert!(
            matches!(resultado, Ok(None)),
            "con el mutex tomado, pedir_texto debió ser Ok(None), fue {resultado:?}"
        );
        drop(primera);
        // Si el handle cerrado se reusara (OnceLock viejo), esto daría
        // YaExiste o un mango muerto: debe ser una Guardia nueva.
        let tercera = adquirir_mutex_selector().expect("tercer mutex");
        assert!(
            matches!(tercera, AdquisicionMutexSelector::Guardia(_)),
            "tras soltar la primera, debió adquirirse una guardia nueva"
        );
        drop(tercera);
    }

    #[test]
    fn crear_ventana_con_clase_inexistente_es_error_no_cancelacion() {
        // Fallo forzado sin UI: clase no registrada -> Err con mensaje,
        // nunca Ok(None). No se crea ni se muestra ventana alguna.
        let resultado = crear_ventana_principal(
            "SumatraLibraClaseInexistente33b",
            "Prueba",
            WINDOW_STYLE(0),
            0,
            0,
            10,
            10,
            std::ptr::null(),
        );
        let mensaje = resultado.expect_err("clase inexistente debió ser Err");
        assert!(mensaje.contains("SumatraLibraClaseInexistente33b"), "mensaje: {mensaje}");
        assert!(mensaje.contains("No se pudo crear"), "mensaje: {mensaje}");
    }

    #[test]
    fn registrar_clase_dos_veces_es_ok() {
        // En el daemon `pedir_texto` se repite en el mismo proceso: la
        // segunda registración (ERROR_CLASS_ALREADY_EXISTS) es éxito, no Err.
        registrar_clase("SumatraLibraClasePrueba33b", Some(proc_selector)).unwrap();
        registrar_clase("SumatraLibraClasePrueba33b", Some(proc_selector)).unwrap();
    }

    #[test]
    fn seleccion_por_defecto_y_fallback() {
        // Posición válida manda; sin posición o fuera de rango, el primero.
        assert_eq!(elegido_en_lista(&[10, 20], Some(1)), Some(20));
        assert_eq!(elegido_en_lista(&[10, 20], Some(9)), Some(10));
        assert_eq!(elegido_en_lista(&[10, 20], None), Some(10));
        assert_eq!(elegido_en_lista(&[], Some(0)), None);
        assert_eq!(elegido_en_lista(&[], None), None);
    }

    #[test]
    fn wm_create_fallido_no_deja_wm_quit_para_el_siguiente() {
        // Un WM_CREATE que devuelve -1 destruye la ventana antes del bucle:
        // no debe publicar WM_QUIT, o el siguiente selector del hilo saldría
        // al instante con la ventana viva y el estado liberado (UAF).
        registrar_clase(CLASE_SELECTOR, Some(proc_selector)).unwrap();
        let clase = anchos(CLASE_SELECTOR);
        let fallo = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(clase.as_ptr()),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                10,
                10,
                None,
                None,
                Some(instancia()),
                None,
            )
        };
        assert!(fallo.is_err(), "lpCreateParams nulo debe hacer fallar WM_CREATE");
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        let hay = unsafe {
            windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
                &mut msg,
                None,
                0,
                0,
                windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
            )
        };
        assert!(!hay.as_bool(), "no debe quedar WM_QUIT del WM_CREATE fallido en la cola (msg=0x{:X})", msg.message);
    }
}
