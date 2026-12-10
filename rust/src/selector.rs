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

const WM_CHAR: u32 = 0x0102;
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

struct EstadoSelector {
    items: Vec<String>,
    filtrados: Vec<usize>,
    elegido: Option<usize>,
    edit: HWND,
    lista: HWND,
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
    let mut wc: WNDCLASSW = unsafe { std::mem::zeroed() };
    wc.lpfnWndProc = proc;
    wc.hInstance = instancia();
    wc.lpszClassName = clase_estatica(nombre);
    unsafe { RegisterClassW(&wc) != 0 }
}

fn poner_fuente(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::{DEFAULT_GUI_FONT, GetStockObject};
    let font = unsafe { GetStockObject(DEFAULT_GUI_FONT) };
    unsafe {
        SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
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
    let consulta = crate::limpieza::sin_tildes(&texto_de(estado.edit));
    estado.filtrados = estado
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| consulta.is_empty() || crate::limpieza::sin_tildes(item).contains(&consulta))
        .map(|(i, _)| i)
        .collect();
    unsafe {
        SendMessageW(estado.lista, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for &i in &estado.filtrados {
            let texto = anchos(&estado.items[i]);
            SendMessageW(estado.lista, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(texto.as_ptr() as isize)));
        }
        if !estado.filtrados.is_empty() {
            SendMessageW(estado.lista, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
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
                let sel = SendMessageW(estado.lista, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
                if (sel as usize) < estado.filtrados.len() {
                    estado.elegido = Some(estado.filtrados[sel as usize]);
                } else if !estado.filtrados.is_empty() {
                    estado.elegido = Some(estado.filtrados[0]);
                }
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
    if msg == WM_CHAR {
        rellenar_lista(estado);
    }
    res
}

unsafe extern "system" fn proc_selector(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{WS_CHILD, WS_VISIBLE, WS_VSCROLL};
    if msg == WM_CREATE {
        let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        let estado_ptr = cs.lpCreateParams as *mut EstadoSelector;
        if !estado_ptr.is_null() {
            let estado = unsafe { &mut *estado_ptr };
            let inst = instancia();
            let edit = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("EDIT"),
                    PCWSTR::null(),
                    WS_VISIBLE | WS_CHILD | WINDOW_STYLE(0x80),
                    8,
                    8,
                    544,
                    26,
                    Some(hwnd),
                    None,
                    Some(inst),
                    None,
                )
            };
            let lista = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("LISTBOX"),
                    PCWSTR::null(),
                    WS_VISIBLE | WS_CHILD | WS_VSCROLL | WINDOW_STYLE(0x0001),
                    8,
                    42,
                    544,
                    360,
                    Some(hwnd),
                    None,
                    Some(inst),
                    None,
                )
            };
            if let (Ok(edit), Ok(lista)) = (edit, lista) {
                estado.edit = edit;
                estado.lista = lista;
                poner_fuente(edit);
                poner_fuente(lista);
                unsafe {
                    SetWindowSubclass(edit, Some(sub_edit_selector), 1, estado_ptr as usize);
                }
                rellenar_lista(estado);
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

/// Selector rápido: elige un índice de `items` (None = Esc o ya había otro).
pub fn elegir(titulo: &str, items: &[String]) -> Option<usize> {
    if !mutex_selector() {
        traer_al_frente(CLASE_SELECTOR);
        return None;
    }
    let _ = registrar_clase(CLASE_SELECTOR, Some(proc_selector));
    let mut estado = EstadoSelector {
        items: items.to_vec(),
        filtrados: Vec::new(),
        elegido: None,
        edit: HWND::default(),
        lista: HWND::default(),
    };
    let titulo_w = anchos(titulo);
    let inst = instancia();
    let mut punto = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut punto);
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0x08), // WS_EX_TOPMOST
            clase_estatica(CLASE_SELECTOR),
            PCWSTR(titulo_w.as_ptr()),
            WINDOW_STYLE(0x00CA0000), // CAPTION|SYSMENU|MINIMIZEBOX
            (punto.x - 280).max(0),
            (punto.y - 30).max(0),
            560,
            440,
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
