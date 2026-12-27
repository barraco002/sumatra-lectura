//! Bandeja del sistema: icono verde Sumatra Libra con tooltip y menú. El
//! feedback tras copiar es aquí (aviso globo), nunca silencio. Las variantes
//! de color (verde vivo / ámbar atenuado / rojo sutil) se pintan con el mismo
//! rasterizador del icono.

use std::sync::Mutex;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::core::PCWSTR;

pub const WM_TRAYICON: u32 = windows::Win32::UI::WindowsAndMessaging::WM_USER + 42;
const UID: u32 = 1;

const CMD_ABRIR: u32 = 100;
const CMD_RECIENTES: u32 = 101;
const CMD_TEMA_CLARO: u32 = 102;
const CMD_TEMA_SEPIA: u32 = 103;
const CMD_TEMA_OSCURO: u32 = 104;
const CMD_REINICIAR_GANCHO: u32 = 105;
const CMD_VERIFICAR: u32 = 106;
const CMD_LOG: u32 = 107;
const CMD_SALIR: u32 = 108;
const CMD_PAUSAR: u32 = 109;

static EN_PAUSA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// El menú muestra la casilla «Pausar clic derecho» según este estado.
pub fn marcar_pausa(pausado: bool) {
    EN_PAUSA.store(pausado, std::sync::atomic::Ordering::Relaxed);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComandoBandeja {
    Abrir,
    Recientes,
    Tema(crate::temas::TemaKind),
    Pausar,
    ReiniciarGancho,
    Verificar,
    AbrirLog,
    Salir,
}

struct IconoSeguro(HICON);
// SAFETY: el HICON solo se crea/destruye en el hilo de la bandeja o el del
// bucle de mensajes; el Mutex serializa el acceso entre hilos.
unsafe impl Send for IconoSeguro {}
unsafe impl Sync for IconoSeguro {}

struct EstadoTray {
    hwnd: usize,
    icono: IconoSeguro,
}

static TRAY: Mutex<Option<EstadoTray>> = Mutex::new(None);

fn rellenar(destino: &mut [u16], texto: &str) {
    let limite = destino.len().saturating_sub(1);
    for (i, u) in texto.encode_utf16().take(limite).enumerate() {
        destino[i] = u;
    }
}

/// Crea un HICON de 32×32 desde el rasterizador del icono en la paleta dada.
pub fn hicon_desde_paleta(paleta: crate::icono::Paleta) -> Option<HICON> {
    hicon_desde_paleta_tam(32, paleta)
}

/// Como `hicon_desde_paleta` pero de cualquier tamaño (16 para el icono
/// pequeño de ventana vía WM_SETICON, 32 para la barra de tareas).
pub fn hicon_desde_paleta_tam(tam: u32, paleta: crate::icono::Paleta) -> Option<HICON> {
    use windows::Win32::Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, HBITMAP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};
    use windows::core::BOOL;
    let tam_i = tam as i32;
    let rgba = crate::icono::pintar(tam_i as u32, paleta);
    unsafe {
        let mut info_color: BITMAPINFO = std::mem::zeroed();
        info_color.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: tam_i,
            biHeight: -tam_i,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color = CreateDIBSection(None, &info_color, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        // RGBA -> BGRA en el sitio.
        let destino = std::slice::from_raw_parts_mut(bits as *mut u8, (tam_i * tam_i * 4) as usize);
        for i in 0..(tam_i * tam_i) as usize {
            let s = &rgba[i * 4..i * 4 + 4];
            destino[i * 4] = s[2];
            destino[i * 4 + 1] = s[1];
            destino[i * 4 + 2] = s[0];
            destino[i * 4 + 3] = s[3];
        }
        // La máscara es un DIB de 1 bpp: con biClrUsed=0 GDI lee DOS entradas
        // de paleta (8 bytes). Un BITMAPINFO normal solo trae una (4 bytes) y
        // se leerían 4 bytes de más de la pila.
        #[allow(non_snake_case)]
        #[repr(C)]
        struct BitmapinfoMascara {
            bmiHeader: BITMAPINFOHEADER,
            bmiColors: [windows::Win32::Graphics::Gdi::RGBQUAD; 2],
        }
        let mut info_mascara = BitmapinfoMascara {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: tam_i,
                biHeight: tam_i,
                biPlanes: 1,
                biBitCount: 1,
                biCompression: 0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: std::mem::zeroed(),
        };
        let borrar = |h: HBITMAP| {
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(windows::Win32::Graphics::Gdi::HGDIOBJ(h.0));
        };
        let info_mascara_ptr = (&mut info_mascara as *mut BitmapinfoMascara) as *const BITMAPINFO;
        let Ok(mascara) = CreateDIBSection(None, info_mascara_ptr, DIB_RGB_COLORS, &mut bits, None, 0) else {
            borrar(color);
            return None;
        };
        let desc = ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mascara,
            hbmColor: color,
        };
        let icono = CreateIconIndirect(&desc).ok();
        borrar(color);
        borrar(mascara);
        let icono = icono?;
        let _: HBITMAP = color;
        Some(icono)
    }
}

fn nid_base(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = UID;
    nid
}

/// Añade el icono verde a la bandeja (NIM_ADD).
pub fn instalar(hwnd: HWND) -> Result<(), String> {
    use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD};
    let icono = hicon_desde_paleta(crate::icono::Paleta::Verde)
        .ok_or_else(|| "no pude crear el icono de la bandeja".to_string())?;
    let mut nid = nid_base(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = icono;
    rellenar(&mut nid.szTip, "Sumatra Libra — Activo");
    let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    if !ok.as_bool() {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
            let _ = DestroyIcon(icono);
        }
        return Err("Windows no aceptó el icono en la bandeja".to_string());
    }
    let previo = TRAY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(EstadoTray { hwnd: hwnd.0 as usize, icono: IconoSeguro(icono) });
    if let Some(viejo) = previo {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
            let _ = DestroyIcon(viejo.icono.0);
        }
    }
    Ok(())
}

/// ¿Está nuestro icono en la bandeja? (falso tras un NIM_ADD fallido).
pub fn instalada() -> bool {
    TRAY.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// Cambia la variante de color del icono (verde/ámbar/rojo).
pub fn cambiar_paleta(paleta: crate::icono::Paleta) {
    use windows::Win32::UI::Shell::{NIF_ICON, NIM_MODIFY};
    let mut guard = TRAY.lock().unwrap_or_else(|e| e.into_inner());
    let Some(estado) = guard.as_mut() else { return };
    let Some(nuevo) = hicon_desde_paleta(paleta) else { return };
    let mut nid = nid_base(crate::arbol_sumatra::hw(estado.hwnd));
    nid.uFlags = NIF_ICON;
    nid.hIcon = nuevo;
    // Si Explorer no acepta el cambio (ocupado, reiniciándose), el icono
    // viejo sigue siendo suyo: no se destruye; se destruye el nuevo.
    if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool() {
        drop(guard);
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
            let _ = DestroyIcon(nuevo);
        }
        return;
    }
    let viejo = std::mem::replace(&mut estado.icono, IconoSeguro(nuevo));
    drop(guard);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
        let _ = DestroyIcon(viejo.0);
    }
}

/// Aviso globo discreto tras una copia (o error con su causa exacta).
pub fn aviso(titulo: &str, texto: &str, es_error: bool) {
    use windows::Win32::UI::Shell::{NIF_INFO, NIM_MODIFY, NOTIFY_ICON_INFOTIP_FLAGS};
    let guard = TRAY.lock().unwrap_or_else(|e| e.into_inner());
    let Some(estado) = guard.as_ref() else { return };
    let mut nid = nid_base(crate::arbol_sumatra::hw(estado.hwnd));
    nid.uFlags = NIF_INFO;
    nid.szInfo.fill(0);
    nid.szInfoTitle.fill(0);
    rellenar(&mut nid.szInfo, texto);
    rellenar(&mut nid.szInfoTitle, titulo);
    // NIIF_INFO = 1, NIIF_ERROR = 3 (el campo es una enumeración, no máscara).
    nid.dwInfoFlags = NOTIFY_ICON_INFOTIP_FLAGS(if es_error { 3 } else { 1 });
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// Quita el icono (NIM_DELETE) destruyendo el HICON.
pub fn quitar() {
    use windows::Win32::UI::Shell::NIM_DELETE;
    let mut guard = TRAY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(estado) = guard.take() {
        let mut nid = nid_base(crate::arbol_sumatra::hw(estado.hwnd));
        nid.uFlags = windows::Win32::UI::Shell::NOTIFY_ICON_DATA_FLAGS(0);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
            let _ = DestroyIcon(estado.icono.0);
        }
    }
}

/// Menú contextual de la bandeja. Se llama desde el hilo del bucle de
/// mensajes, con el puntero sobre el icono.
pub fn mostrar_menu(hwnd: HWND, x: i32, y: i32) -> Option<ComandoBandeja> {
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, MF_POPUP, MENU_ITEM_FLAGS, PostMessageW,
        SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    };
    let textos: Vec<Vec<u16>> = [
        "Abrir Sumatra Libra",
        "Lecturas recientes",
        "Cambiar tema",
        "Default (mi perfil)",
        "Papel",
        "Noche",
        "Reiniciar gancho",
        "Verificar estado",
        "Abrir log",
        "Salir",
        "Pausar clic derecho en el índice",
    ]
    .iter()
    .map(|s| s.encode_utf16().chain(std::iter::once(0)).collect())
    .collect();
    let pc = |i: usize| PCWSTR(textos[i].as_ptr());
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let Ok(subtema) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            return None;
        };
        let _ = AppendMenuW(subtema, MENU_ITEM_FLAGS(0), CMD_TEMA_CLARO as usize, pc(3));
        let _ = AppendMenuW(subtema, MENU_ITEM_FLAGS(0), CMD_TEMA_SEPIA as usize, pc(4));
        let _ = AppendMenuW(subtema, MENU_ITEM_FLAGS(0), CMD_TEMA_OSCURO as usize, pc(5));
        let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), CMD_ABRIR as usize, pc(0));
        let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), CMD_RECIENTES as usize, pc(1));
        let _ = AppendMenuW(menu, MF_POPUP, subtema.0 as usize, pc(2));
        let marca = if EN_PAUSA.load(std::sync::atomic::Ordering::Relaxed) {
            windows::Win32::UI::WindowsAndMessaging::MF_CHECKED
        } else {
            MENU_ITEM_FLAGS(0)
        };
        let _ = AppendMenuW(menu, windows::Win32::UI::WindowsAndMessaging::MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, marca, CMD_PAUSAR as usize, pc(10));
        let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), CMD_REINICIAR_GANCHO as usize, pc(6));
        let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), CMD_VERIFICAR as usize, pc(7));
        let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), CMD_LOG as usize, pc(8));
        let _ = AppendMenuW(menu, windows::Win32::UI::WindowsAndMessaging::MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MENU_ITEM_FLAGS(0), CMD_SALIR as usize, pc(9));
        let _ = SetForegroundWindow(hwnd);
        let eleccion = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD, x, y, Some(0), hwnd, None).0;
        let _ = PostMessageW(Some(hwnd), 0, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0));
        // DestroyMenu del menú padre destruye también el submenú adjunto.
        let _ = DestroyMenu(menu);
        match eleccion.max(0) as u32 {
            CMD_ABRIR => Some(ComandoBandeja::Abrir),
            CMD_RECIENTES => Some(ComandoBandeja::Recientes),
            CMD_TEMA_CLARO => Some(ComandoBandeja::Tema(crate::temas::TemaKind::Default)),
            CMD_TEMA_SEPIA => Some(ComandoBandeja::Tema(crate::temas::TemaKind::Papel)),
            CMD_TEMA_OSCURO => Some(ComandoBandeja::Tema(crate::temas::TemaKind::Noche)),
            CMD_PAUSAR => Some(ComandoBandeja::Pausar),
            CMD_REINICIAR_GANCHO => Some(ComandoBandeja::ReiniciarGancho),
            CMD_VERIFICAR => Some(ComandoBandeja::Verificar),
            CMD_LOG => Some(ComandoBandeja::AbrirLog),
            CMD_SALIR => Some(ComandoBandeja::Salir),
            _ => None,
        }
    }
}

