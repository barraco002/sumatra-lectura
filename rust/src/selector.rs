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
    GetCursorPos, GetMessageW, GetParent, GetWindowTextLengthW, GetWindowTextW,
    MSG, PostQuitMessage, RegisterClassW, SendMessageW, SetWindowLongPtrW,
    ShowWindow, TranslateMessage, DispatchMessageW, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW, WM_CREATE,
    WM_DESTROY, WM_SETFONT, SW_SHOW,
};
use windows::core::{PCWSTR, w};

const CLASE_SELECTOR: &str = "SumatraLibraSelector";
const CLASE_PROMPT: &str = "SumatraLibraPrompt";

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

fn elegir_actual(estado: &mut EstadoSelector) {
    let sel = unsafe { SendMessageW(estado.lista, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) }.0;
    if sel >= 0 && (sel as usize) < estado.filtrados.len() {
        estado.elegido = Some(estado.filtrados[sel as usize]);
    } else if !estado.filtrados.is_empty() {
        estado.elegido = Some(estado.filtrados[0]);
    }
}

struct EstadoPrompt {
    texto: Option<String>,
    edit: HWND,
}

struct MangoSeguro(HANDLE);
// SAFETY: el mutex solo se abre/cierra desde el hilo que usa el selector.
unsafe impl Send for MangoSeguro {}
unsafe impl Sync for MangoSeguro {}

static MUTEX_SELECTOR: OnceLock<MangoSeguro> = OnceLock::new();

fn instancia() -> windows::Win32::Foundation::HINSTANCE {
    let m = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) };
    windows::Win32::Foundation::HINSTANCE(m.map(|h| h.0).unwrap_or(std::ptr::null_mut()))
}

fn anchos(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn clase_estatica(nombre: &str) -> PCWSTR {
    let v: &'static [u16] = Box::leak(anchos(nombre).into_boxed_slice());
    PCWSTR(v.as_ptr())
}

fn mutex_selector() -> bool {
    use windows::Win32::System::Threading::CreateMutexW;
    let _ = MUTEX_SELECTOR.get_or_init(|| MangoSeguro(unsafe {
        CreateMutexW(None, false, w!("Local\\SumatraLibraSelectorMutex")).unwrap_or_default()
    }));
    unsafe { GetLastError() }.0 != 183 // ERROR_ALREADY_EXISTS
}

fn registrar_clase(nombre: &str, proc: windows::Win32::UI::WindowsAndMessaging::WNDPROC) -> bool {
    use windows::Win32::Graphics::Gdi::HBRUSH;
    use windows::Win32::UI::WindowsAndMessaging::{IDC_ARROW, LoadCursorW};
    let mut wc: WNDCLASSW = unsafe { std::mem::zeroed() };
    wc.lpfnWndProc = proc;
    wc.hInstance = instancia();
    wc.lpszClassName = clase_estatica(nombre);
    // Fondo y cursor propios: sin ellos los márgenes quedaban sin pintar.
    wc.hbrBackground = HBRUSH((5 + 1) as *mut c_void); // COLOR_WINDOW + 1
    wc.hCursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    // El icono verde del exe (grupo 1, embebido por winres) en la barra de título.
    wc.hIcon = unsafe {
        windows::Win32::UI::WindowsAndMessaging::LoadIconW(Some(instancia()), PCWSTR(1usize as *const u16))
    }
    .unwrap_or_default();
    unsafe { RegisterClassW(&wc) != 0 }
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
    let consulta = crate::limpieza::sin_tildes(&texto_de(estado.edit)).to_lowercase();
    let consulta = consulta.trim();
    estado.filtrados = estado
        .normalizados
        .iter()
        .enumerate()
        .filter(|(_, item)| consulta.is_empty() || item.contains(consulta))
        .map(|(i, _)| i)
        .collect();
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
                        actual.saturating_sub(1)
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
                return LRESULT(0);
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
                    SetWindowSubclass(edit, Some(sub_edit_selector), 1, estado_ptr as usize);
                }
                let mut r = windows::Win32::Foundation::RECT::default();
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut r);
                }
                distribuir(estado, r.right, r.bottom);
                rellenar_lista(estado);
            }
            LRESULT(0)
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
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Selector rápido: elige un índice de `items` (None = Esc o ya había otro).
pub fn elegir(titulo: &str, items: &[String]) -> Option<usize> {
    if !mutex_selector() {
        traer_al_frente(CLASE_SELECTOR);
        return None;
    }
    let _ = registrar_clase(CLASE_SELECTOR, Some(proc_selector));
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
    let titulo_w = anchos(titulo);
    let inst = instancia();
    let mut punto = POINT { x: 0, y: 0 };
    unsafe {
        let _ = GetCursorPos(&mut punto);
    }
    // Más alto si el índice es largo; siempre dentro de la pantalla.
    let (ancho, alto) = (620, if items.len() > 30 { 600 } else { 460 });
    let (pantalla_x, pantalla_y) = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    };
    let x = (punto.x - ancho / 2).clamp(0, (pantalla_x - ancho).max(0));
    let y = (punto.y - 40).clamp(0, (pantalla_y - alto - 48).max(0));
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0x08), // WS_EX_TOPMOST
            clase_estatica(CLASE_SELECTOR),
            PCWSTR(titulo_w.as_ptr()),
            WINDOW_STYLE(0x00CA0000 | 0x0004_0000 | 0x0001_0000), // CAPTION|SYSMENU|MINIMIZEBOX + THICKFRAME|MAXIMIZEBOX
            x,
            y,
            ancho,
            alto,
            None,
            None,
            Some(inst),
            Some(&mut estado as *mut _ as *const c_void),
        )
    }
    .ok()?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        if !estado.edit.is_invalid() {
            let _ = SetFocus(Some(estado.edit));
        }
    }
    traer_al_frente_hwnd(hwnd);
    bucle_mensajes();
    let elegido = estado.elegido;
    soltar_mutex_selector();
    elegido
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
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    PCWSTR::null(),
                    WS_VISIBLE | WS_CHILD | WINDOW_STYLE(0x80),
                    12,
                    14,
                    296,
                    26,
                    Some(hwnd),
                    None,
                    Some(inst),
                    None,
                )
            };
            if let Ok(edit) = edit {
                estado.edit = edit;
                poner_fuente(edit);
                unsafe {
                    SetWindowSubclass(edit, Some(sub_edit_prompt), 1, estado_ptr as usize);
                }
            }
        }
        return LRESULT(0);
    }
    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Prompt corto de una línea (rango de páginas). Enter confirma, Esc cancela.
pub fn pedir_texto(titulo: &str, _etiqueta: &str) -> Option<String> {
    let _ = registrar_clase(CLASE_PROMPT, Some(proc_prompt));
    let mut estado = EstadoPrompt { texto: None, edit: HWND::default() };
    let titulo_w = anchos(titulo);
    let inst = instancia();
    let mut punto = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut punto);
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0x08),
            clase_estatica(CLASE_PROMPT),
            PCWSTR(titulo_w.as_ptr()),
            WINDOW_STYLE(0x00CA0000),
            (punto.x - 160).max(0),
            (punto.y - 20).max(0),
            320,
            70,
            None,
            None,
            Some(inst),
            Some(&mut estado as *mut _ as *const c_void),
        )
    }
    .ok()?;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut estado as *mut _ as isize);
        ShowWindow(hwnd, SW_SHOW);
        if !estado.edit.is_invalid() {
            let _ = SetFocus(Some(estado.edit));
        }
    }
    bucle_mensajes();
    estado.texto
}

fn bucle_mensajes() {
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
}

fn traer_al_frente(clase: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, SW_RESTORE};
    unsafe {
        if let Ok(hwnd) = FindWindowW(clase_estatica(clase), PCWSTR::null()) {
            if !hwnd.is_invalid() {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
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
        BringWindowToTop(hwnd);
        let _ = SetActiveWindow(hwnd);
        let frontal = GetForegroundWindow();
        // El retorno es el id de HILO (el puntero sería el de proceso).
        let hilo_otro = GetWindowThreadProcessId(frontal, None);
        let propio = windows::Win32::System::Threading::GetCurrentThreadId();
        let unido = hilo_otro != 0
            && hilo_otro != propio
            && windows::Win32::System::Threading::AttachThreadInput(hilo_otro, propio, true).as_bool();
        SetForegroundWindow(hwnd);
        if unido {
            let _ = windows::Win32::System::Threading::AttachThreadInput(hilo_otro, propio, false);
        }
    }
}

fn soltar_mutex_selector() {
    if let Some(mango) = MUTEX_SELECTOR.get() {
        if !mango.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(mango.0);
            }
        }
    }
}
