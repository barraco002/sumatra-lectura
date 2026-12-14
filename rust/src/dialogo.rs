//! Diálogo de decisión con el aspecto nativo de Windows (TaskDialog con
//! enlaces de comando, el icono verde y una casilla opcional).
//!
//! `TaskDialogIndirect` solo existe en comctl32 v6, que el exe pide por
//! manifiesto (build.rs). Se busca en tiempo de ejecución, nunca como
//! importación estática: un binario sin manifiesto (las pruebas) cargaría
//! comctl32 v5 y no arrancaría. Sin v6 se cae a un MessageBox equivalente.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::{
    TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDCBF_CANCEL_BUTTON, TDE_CONTENT, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_CALLBACK_TIMER, TDF_USE_COMMAND_LINKS, TDF_USE_HICON_MAIN, TDM_CLICK_BUTTON, TDM_SET_ELEMENT_TEXT,
    TDN_CREATED, TDN_TIMER,
};
use windows::core::{BOOL, HRESULT, PCWSTR};

/// Botón «Cancelar» común (IDCANCEL): también lo devuelve Esc o la X.
pub const CANCELAR: i32 = 2;

pub struct Boton {
    pub id: i32,
    /// Primera línea = texto del botón; lo que siga a un `\n`, su explicación.
    pub texto: String,
}

/// Lo que el vigilante pide en cada tic (unos 4 por segundo).
pub enum Accion {
    Nada,
    /// Cierra el diálogo como si se pulsara Cancelar.
    Cerrar,
    /// Cambia el texto principal (p. ej., el contador de segundos).
    Texto(String),
}

pub struct Dialogo {
    pub titulo: String,
    pub instruccion: String,
    pub contenido: String,
    pub botones: Vec<Boton>,
    pub por_defecto: i32,
    pub casilla: Option<String>,
    pub pie: Option<String>,
    /// Se consulta mientras el diálogo está abierto.
    pub vigilante: Option<Box<dyn FnMut() -> Accion>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Respuesta {
    pub boton: i32,
    pub casilla: bool,
}

fn anchos(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

type FnTaskDialogIndirect = unsafe extern "system" fn(
    *const TASKDIALOGCONFIG,
    *mut i32,
    *mut i32,
    *mut BOOL,
) -> HRESULT;

fn task_dialog_indirect() -> Option<FnTaskDialogIndirect> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    static CACHE: std::sync::OnceLock<Option<FnTaskDialogIndirect>> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| {
        let modulo = unsafe { LoadLibraryW(windows::core::w!("comctl32.dll")) }.ok()?;
        let f = unsafe { GetProcAddress(modulo, windows::core::s!("TaskDialogIndirect")) }?;
        Some(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, FnTaskDialogIndirect>(f) })
    })
}

struct IconoGuard(Option<windows::Win32::UI::WindowsAndMessaging::HICON>);

impl Drop for IconoGuard {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyIcon(h);
            }
        }
    }
}

fn icono_app() -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    use windows::Win32::UI::WindowsAndMessaging::{IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW};
    let modulo = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) }.ok()?;
    let inst = windows::Win32::Foundation::HINSTANCE(modulo.0);
    // MAKEINTRESOURCE(1): codifica el id de recurso 1, no es un puntero real.
    let h = unsafe { LoadImageW(Some(inst), PCWSTR(std::ptr::without_provenance::<u16>(1)), IMAGE_ICON, 32, 32, LR_DEFAULTCOLOR) }.ok()?;
    Some(windows::Win32::UI::WindowsAndMessaging::HICON(h.0))
}

struct Estado {
    vigilante: Option<Box<dyn FnMut() -> Accion>>,
    texto_actual: Vec<u16>,
}

unsafe extern "system" fn callback(hwnd: HWND, msg: u32, _w: WPARAM, _l: LPARAM, datos: isize) -> HRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SendMessageW, SetForegroundWindow, SetWindowPos,
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let estado = unsafe { &*(datos as *const RefCell<Estado>) };
        if msg == TDN_CREATED.0 as u32 {
            // Encima de Sumatra (colgado o no) aunque lo lance el daemon.
            unsafe {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                let _ = SetForegroundWindow(hwnd);
            }
        } else if msg == TDN_TIMER.0 as u32 {
            let accion = match estado.borrow_mut().vigilante.as_mut() {
                Some(v) => v(),
                None => Accion::Nada,
            };
            match accion {
                Accion::Nada => {}
                Accion::Cerrar => unsafe {
                    SendMessageW(hwnd, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(CANCELAR as usize)), Some(LPARAM(0)));
                },
                Accion::Texto(t) => {
                    let mut e = estado.borrow_mut();
                    e.texto_actual = anchos(&t);
                    unsafe {
                        SendMessageW(
                            hwnd,
                            TDM_SET_ELEMENT_TEXT.0 as u32,
                            Some(WPARAM(TDE_CONTENT.0 as usize)),
                            Some(LPARAM(e.texto_actual.as_ptr() as isize)),
                        );
                    }
                }
            }
        }
    }));
    if r.is_err() {
        crate::registro::registrar("error: pánico en el diálogo; sigue abierto");
    }
    HRESULT(0)
}

/// Muestra el diálogo y espera la respuesta (bloquea el hilo que llama).
pub fn mostrar(d: Dialogo) -> Respuesta {
    let Some(f) = task_dialog_indirect() else {
        return respaldo(&d);
    };
    let titulo = anchos(&d.titulo);
    let instruccion = anchos(&d.instruccion);
    let contenido = anchos(&d.contenido);
    let textos: Vec<Vec<u16>> = d.botones.iter().map(|b| anchos(&b.texto)).collect();
    let botones: Vec<TASKDIALOG_BUTTON> = d
        .botones
        .iter()
        .zip(&textos)
        .map(|(b, t)| TASKDIALOG_BUTTON { nButtonID: b.id, pszButtonText: PCWSTR(t.as_ptr()) })
        .collect();
    let casilla = d.casilla.as_deref().map(anchos);
    let pie = d.pie.as_deref().map(anchos);
    let estado = RefCell::new(Estado { vigilante: d.vigilante, texto_actual: Vec::new() });

    let mut cfg = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        ..Default::default()
    };
    let mut banderas = TDF_USE_COMMAND_LINKS | TDF_ALLOW_DIALOG_CANCELLATION | TDF_CALLBACK_TIMER;
    let _icono_guard = IconoGuard(icono_app());
    if let Some(icono) = _icono_guard.0 {
        banderas |= TDF_USE_HICON_MAIN;
        cfg.Anonymous1 = windows::Win32::UI::Controls::TASKDIALOGCONFIG_0 { hMainIcon: icono };
    }
    cfg.dwFlags = banderas;
    cfg.dwCommonButtons = TDCBF_CANCEL_BUTTON;
    cfg.pszWindowTitle = PCWSTR(titulo.as_ptr());
    cfg.pszMainInstruction = PCWSTR(instruccion.as_ptr());
    cfg.pszContent = PCWSTR(contenido.as_ptr());
    cfg.cButtons = botones.len() as u32;
    cfg.pButtons = botones.as_ptr();
    cfg.nDefaultButton = d.por_defecto;
    if let Some(c) = &casilla {
        cfg.pszVerificationText = PCWSTR(c.as_ptr());
    }
    if let Some(p) = &pie {
        cfg.pszFooter = PCWSTR(p.as_ptr());
    }
    cfg.pfCallback = Some(callback);
    cfg.lpCallbackData = &estado as *const _ as isize;

    let mut boton = CANCELAR;
    let mut marcada = BOOL(0);
    let r = unsafe { f(&cfg, &mut boton, std::ptr::null_mut(), &mut marcada) };
    if r.is_err() {
        crate::registro::registrar(&format!("aviso: TaskDialog falló ({r:?}); uso el cuadro simple"));
        let d2 = Dialogo {
            titulo: d.titulo,
            instruccion: d.instruccion,
            contenido: d.contenido,
            botones: d.botones,
            por_defecto: d.por_defecto,
            casilla: None,
            pie: d.pie,
            vigilante: None,
        };
        return respaldo(&d2);
    }
    Respuesta { boton, casilla: marcada.as_bool() }
}

/// Sin TaskDialog: Sí = botón por defecto, No = el último botón, Cancelar.
fn respaldo(d: &Dialogo) -> Respuesta {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDNO, IDYES, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNOCANCEL, MessageBoxW,
    };
    let primero = |id: i32| {
        d.botones
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.texto.lines().next().unwrap_or("").to_string())
            .unwrap_or_default()
    };
    let ultimo = d.botones.last().map(|b| b.id).unwrap_or(CANCELAR);
    let texto = format!(
        "{}\n\n{}\n\nSí: {}\nNo: {}",
        d.instruccion,
        d.contenido,
        primero(d.por_defecto),
        primero(ultimo)
    );
    let t = anchos(&texto);
    let titulo = anchos(&d.titulo);
    let r = unsafe {
        MessageBoxW(
            None,
            PCWSTR(t.as_ptr()),
            PCWSTR(titulo.as_ptr()),
            MB_YESNOCANCEL | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
    let boton = if r == IDYES {
        d.por_defecto
    } else if r == IDNO {
        ultimo
    } else {
        CANCELAR
    };
    Respuesta { boton, casilla: false }
}
