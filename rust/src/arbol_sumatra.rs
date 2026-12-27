//! El índice de Sumatra es un `SysTreeView32` real: se lee la fila exacta con
//! `TVM_HITTEST`/`TVM_GETITEMW` entre procesos (sin OCR). Paridad con
//! `_ArbolRemoto` + `emparejar_fila` del kit Python, más el menú contextual
//! propio con las cuatro opciones de copia.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(windows)]
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, WPARAM};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::SendMessageTimeoutW;

/// Mensajes Win32 enviados a Sumatra vía `mensaje()` desde el arranque (o
/// desde la última toma/reinicio). Sirve para medir cuántas idas y vueltas
/// cuesta leer el árbol; lo consume el log de rendimiento del trabajador.
static CONTADOR_MENSAJES_WIN32: AtomicU64 = AtomicU64::new(0);

fn incrementar_contador(contador: &AtomicU64) {
    contador.fetch_add(1, Ordering::Relaxed);
}

fn tomar_contador(contador: &AtomicU64) -> u64 {
    contador.swap(0, Ordering::Relaxed)
}

/// Mensajes Win32 enviados hasta ahora (sin reiniciar la cuenta).
pub fn contador_mensajes_win32() -> u64 {
    CONTADOR_MENSAJES_WIN32.load(Ordering::Relaxed)
}

/// Devuelve la cuenta y la deja a cero (para medir una lectura concreta).
pub fn tomar_contador_mensajes_win32() -> u64 {
    tomar_contador(&CONTADOR_MENSAJES_WIN32)
}

/// Deja la cuenta a cero sin devolverla.
pub fn reiniciar_contador_mensajes_win32() {
    CONTADOR_MENSAJES_WIN32.store(0, Ordering::Relaxed);
}

// ------------------------------------------------------------------ puro

/// Normaliza para comparar filas: sin tildes, solo alfanumérico y espacios.
pub fn normalizar_para_ocr(texto: &str) -> String {
    let limpio: String = crate::limpieza::sin_tildes(texto)
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect();
    limpio.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut anterior: Vec<usize> = (0..=b.len()).collect();
    let mut actual = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        actual[0] = i;
        for j in 1..=b.len() {
            let costo = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            actual[j] = (anterior[j] + 1).min(actual[j - 1] + 1).min(anterior[j - 1] + costo);
        }
        std::mem::swap(&mut anterior, &mut actual);
    }
    anterior[b.len()]
}

fn similitud(a: &str, b: &str) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let (ac, bc): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let max = ac.len().max(bc.len()) as f64;
    if max == 0.0 {
        return 1.0;
    }
    1.0 - levenshtein(&ac, &bc) as f64 / max
}

/// La entrada del índice que mejor casa con el texto de la fila pulsada
/// (el lateral trunca títulos largos: se puntúa también contra el prefijo,
/// como `_mejor_coincidencia` del Python; aquí la fila viene exacta del
/// árbol, pero la tolerancia cubre títulos repetidos y filas raíz).
pub fn mejor_coincidencia(texto: &str, titulos: &[String]) -> (Option<usize>, f64) {
    let mut ocr = normalizar_para_ocr(texto);
    let partes: Vec<&str> = ocr.split_whitespace().collect();
    if partes.len() > 1 && partes[0].chars().count() == 1 && partes[1].starts_with(|c: char| c.is_ascii_digit()) {
        ocr = partes[1..].join(" ");
    }
    if ocr.chars().count() < 3 {
        return (None, 0.0);
    }
    let mut mejor: Option<usize> = None;
    let mut mejor_puntos = 0.0f64;
    for (i, titulo) in titulos.iter().enumerate() {
        let tn = normalizar_para_ocr(titulo);
        let mut puntos = similitud(&ocr, &tn);
        if tn.len() > ocr.len() {
            let prefijo: String = tn.chars().take(ocr.chars().count()).collect();
            puntos = puntos.max(similitud(&ocr, &prefijo));
        }
        if tn.starts_with(&ocr) {
            puntos = puntos.max(0.92);
        } else if tn.contains(&ocr) {
            puntos = puntos.max(0.85);
        }
        if puntos > mejor_puntos {
            mejor = Some(i);
            mejor_puntos = puntos;
        }
    }
    if mejor_puntos >= 0.62 {
        (mejor, mejor_puntos)
    } else {
        (None, mejor_puntos)
    }
}

/// Qué entrada del índice del libro es la fila pulsada: manda la posición si
/// el texto normalizado es exactamente el de esa fila con el desfase supuesto
/// (títulos repetidos), y si no se busca por texto. Antes bastaba similitud
/// 0,9: con una fila omitida a mitad de índice (un marcador con URI que
/// `entradas_pdf` descarta pero Sumatra sí muestra), una posición antes de la
/// omisión daba `propio_idx` corrido 1 hacia atrás y «Capítulo 10» (0,90 de
/// similitud con «Capítulo 9») copiaba el capítulo vecino.
pub fn emparejar_fila(texto_fila: &str, posicion: usize, total_filas: usize, titulos: &[String]) -> Option<usize> {
    let fila = normalizar_para_ocr(texto_fila);
    let desfase = total_filas as i64 - titulos.len() as i64;
    if (0..=3).contains(&desfase) {
        let propio_idx = posicion as i64 - desfase;
        if propio_idx >= 0 && (propio_idx as usize) < titulos.len() {
            let propio = normalizar_para_ocr(&titulos[propio_idx as usize]);
            if !fila.is_empty() && fila == propio {
                return Some(propio_idx as usize);
            }
        }
    }
    mejor_coincidencia(texto_fila, titulos).0
}

/// Posición de `objetivo` en un recorrido de items, o `None` si no aparece
/// entre los primeros `limite`. Deja de consumir el iterador en cuanto lo
/// encuentra: el resto del árbol ni se recorre (memoria O(1), sin `Vec`).
fn posicion_en<I: Iterator<Item = usize>>(items: I, objetivo: usize, limite: usize) -> Option<usize> {
    items.take(limite).position(|item| item == objetivo)
}

// ------------------------------------------------------------------ remoto

/// `TVM_GETCOUNT` de CommCtrl (`TV_FIRST` = 0x1100, +5): nº de items del árbol.
const TVM_GETCOUNT: u32 = 0x1105;
const TVM_GETNEXTITEM: u32 = 0x110A;
const TVM_HITTEST: u32 = 0x1111;
const TVM_GETITEMW: u32 = 0x113E;
const TVGN_ROOT: usize = 0;
const TVGN_NEXT: usize = 1;
const TVGN_PARENT: usize = 3;
const TVGN_CHILD: usize = 4;
const TVIF_TEXT: u32 = 0x0001;
const TVIF_HANDLE: u32 = 0x0010;

#[repr(C)]
struct TvHittestInfo {
    pt: POINT,
    flags: u32,
    h_item: *mut c_void,
}

#[repr(C)]
struct TvItemW {
    mask: u32,
    h_item: *mut c_void,
    state: u32,
    state_mask: u32,
    psz_text: *mut u16,
    cch_text_max: i32,
    i_image: i32,
    i_selected_image: i32,
    c_children: i32,
    l_param: isize,
}

/// Habla con el SysTreeView32 de Sumatra, que vive en otro proceso: reserva
/// memoria allí y le manda los mensajes estándar del árbol.
pub struct ArbolRemoto {
    hwnd: HWND,
    proceso: HANDLE,
    memoria: *mut c_void,
    /// Un SendMessageTimeoutW venció con un mensaje que lleva este bloque
    /// remoto: Sumatra puede seguir usándolo. No se libera (se fuga 4 KB
    /// hasta que cierre Sumatra) para no provocarle una violación de acceso.
    no_liberar: std::cell::Cell<bool>,
}

/// Recorrido perezoso del árbol en el mismo orden que el antiguo `filas()`:
/// raíz, primer hijo, siguiente hermano, ancestros… Genera un item por
/// `next()` sin acumular ninguno; si un mensaje falla guarda el error y deja
/// de generar (quien lo consume debe revisar `error` si no encontró el objetivo).
struct IteradorItems<'a> {
    arbol: &'a ArbolRemoto,
    actual: Option<usize>,
    iniciado: bool,
    error: Option<String>,
}

impl<'a> IteradorItems<'a> {
    fn nuevo(arbol: &'a ArbolRemoto) -> Self {
        IteradorItems { arbol, actual: None, iniciado: false, error: None }
    }
}

impl Iterator for IteradorItems<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        if self.error.is_some() {
            return None;
        }
        let siguiente = if self.iniciado {
            self.arbol.siguiente_visible(self.actual?)
        } else {
            self.iniciado = true;
            self.arbol.siguiente(TVGN_ROOT, 0)
        };
        match siguiente {
            Ok(Some(item)) => {
                self.actual = Some(item);
                Some(item)
            }
            Ok(None) => {
                self.actual = None;
                None
            }
            Err(error) => {
                self.actual = None;
                self.error = Some(error);
                None
            }
        }
    }
}

const OFF_TEXTO: usize = 1024;
const OFF_ITEM: usize = 256;
const OFF_GOLPE: usize = 0;

impl ArbolRemoto {
    pub fn new(hwnd: HWND) -> Result<ArbolRemoto, String> {
        use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx};
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
        };
        use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let proceso = unsafe {
            OpenProcess(
                PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_QUERY_INFORMATION,
                false,
                pid,
            )
        }
        .map_err(|_| "No puedo hablar con Sumatra (¿está abierto como administrador?).".to_string())?;
        if !es_64bits(proceso) {
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(proceso) };
            return Err("Este Sumatra es de 32 bits; hace falta el de 64.".to_string());
        }
        let memoria = unsafe {
            VirtualAllocEx(
                proceso,
                None,
                4096,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if memoria.is_null() {
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(proceso) };
            return Err("Sumatra no me deja memoria para leer el índice.".to_string());
        }
        Ok(ArbolRemoto { hwnd, proceso, memoria, no_liberar: std::cell::Cell::new(false) })
    }

    pub fn cerrar(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Memory::{MEM_RELEASE, VIRTUAL_FREE_TYPE, VirtualFreeEx};
        if !self.memoria.is_null() {
            if !self.no_liberar.get() {
                unsafe {
                    let _ = VirtualFreeEx(self.proceso, self.memoria, 0, VIRTUAL_FREE_TYPE(MEM_RELEASE.0));
                }
            }
            self.memoria = std::ptr::null_mut();
        }
        if !self.proceso.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.proceso);
            }
            self.proceso = HANDLE::default();
        }
    }

    fn escribir(&self, desplazamiento: usize, datos: &[u8]) -> Result<(), String> {
        use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
        let destino = unsafe { self.memoria.add(desplazamiento) };
        unsafe {
            WriteProcessMemory(self.proceso, destino, datos.as_ptr() as *const c_void, datos.len(), None)
        }
        .map_err(|_| "No pude escribir en Sumatra.".to_string())
    }

    /// Serializa campo a campo en un búfer puesto a cero (los bytes de
    /// relleno de la estructura no se leen: leer padding es UB en Rust).
    fn escribir_golpe(&self, golpe: &TvHittestInfo) -> Result<(), String> {
        use std::mem::offset_of;
        let mut buf = [0u8; std::mem::size_of::<TvHittestInfo>()];
        {
            let mut poner = |off: usize, datos: &[u8]| buf[off..off + datos.len()].copy_from_slice(datos);
            poner(offset_of!(TvHittestInfo, pt.x), &golpe.pt.x.to_ne_bytes());
            poner(offset_of!(TvHittestInfo, pt.y), &golpe.pt.y.to_ne_bytes());
            poner(offset_of!(TvHittestInfo, flags), &golpe.flags.to_ne_bytes());
            poner(offset_of!(TvHittestInfo, h_item), &(golpe.h_item as usize).to_ne_bytes());
        }
        self.escribir(OFF_GOLPE, &buf)
    }

    fn escribir_item(&self, peticion: &TvItemW) -> Result<(), String> {
        use std::mem::offset_of;
        let mut buf = [0u8; std::mem::size_of::<TvItemW>()];
        {
            let mut poner = |off: usize, datos: &[u8]| buf[off..off + datos.len()].copy_from_slice(datos);
            poner(offset_of!(TvItemW, mask), &peticion.mask.to_ne_bytes());
            poner(offset_of!(TvItemW, h_item), &(peticion.h_item as usize).to_ne_bytes());
            poner(offset_of!(TvItemW, state), &peticion.state.to_ne_bytes());
            poner(offset_of!(TvItemW, state_mask), &peticion.state_mask.to_ne_bytes());
            poner(offset_of!(TvItemW, psz_text), &(peticion.psz_text as usize).to_ne_bytes());
            poner(offset_of!(TvItemW, cch_text_max), &peticion.cch_text_max.to_ne_bytes());
            poner(offset_of!(TvItemW, i_image), &peticion.i_image.to_ne_bytes());
            poner(offset_of!(TvItemW, i_selected_image), &peticion.i_selected_image.to_ne_bytes());
            poner(offset_of!(TvItemW, c_children), &peticion.c_children.to_ne_bytes());
            poner(offset_of!(TvItemW, l_param), &peticion.l_param.to_ne_bytes());
        }
        self.escribir(OFF_ITEM, &buf)
    }

    fn leer(&self, desplazamiento: usize, destino: &mut [u8]) -> Result<(), String> {
        use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
        let origen = unsafe { self.memoria.add(desplazamiento) };
        unsafe {
            ReadProcessMemory(self.proceso, origen, destino.as_mut_ptr() as *mut c_void, destino.len(), None)
        }
        .map_err(|_| "No pude leer de Sumatra.".to_string())
    }

    fn mensaje(&self, mensaje: u32, wparam: usize, lparam: isize) -> Result<usize, String> {
        self.mensaje_en(mensaje, wparam, lparam, false)
    }

    /// Como `mensaje`, pero para mensajes cuyo `lparam` apunta a nuestro
    /// bloque remoto: si vencen, Sumatra puede seguir usándolo tras el
    /// timeout, así que el bloque no debe liberarse (ver `no_liberar`). En
    /// los mensajes escalares (GETNEXTITEM/GETCOUNT) no hace falta.
    fn mensaje_remoto(&self, mensaje: u32, wparam: usize, lparam: isize) -> Result<usize, String> {
        self.mensaje_en(mensaje, wparam, lparam, true)
    }

    fn mensaje_en(&self, mensaje: u32, wparam: usize, lparam: isize, remoto: bool) -> Result<usize, String> {
        use windows::Win32::UI::WindowsAndMessaging::SMTO_ABORTIFHUNG;
        incrementar_contador(&CONTADOR_MENSAJES_WIN32);
        let mut resultado: usize = 0;
        let r = unsafe {
            SendMessageTimeoutW(
                self.hwnd,
                mensaje,
                WPARAM(wparam),
                LPARAM(lparam),
                SMTO_ABORTIFHUNG,
                1500,
                Some(&mut resultado),
            )
        };
        if r.0 == 0 {
            if remoto {
                self.no_liberar.set(true);
            }
            return Err("Sumatra no responde.".to_string());
        }
        Ok(resultado)
    }

    fn siguiente(&self, banderas: usize, item: usize) -> Result<Option<usize>, String> {
        let r = self.mensaje(TVM_GETNEXTITEM, banderas, item as isize)?;
        Ok(if r == 0 { None } else { Some(r) })
    }

    /// El item que sigue a `it` en el orden del recorrido completo del árbol:
    /// su primer hijo; si no tiene, el siguiente hermano de `it` o del ancestro
    /// más cercano que lo tenga. `None` si `it` era el último.
    fn siguiente_visible(&self, it: usize) -> Result<Option<usize>, String> {
        if let Some(hijo) = self.siguiente(TVGN_CHILD, it)? {
            return Ok(Some(hijo));
        }
        let mut actual = Some(it);
        while let Some(cur) = actual {
            if let Some(hermano) = self.siguiente(TVGN_NEXT, cur)? {
                return Ok(Some(hermano));
            }
            actual = self.siguiente(TVGN_PARENT, cur)?;
        }
        Ok(None)
    }

    /// El item bajo el punto de pantalla (x, y), o None.
    pub fn item_en(&self, x: i32, y: i32) -> Result<Option<usize>, String> {
        use windows::Win32::Graphics::Gdi::ScreenToClient;
        let mut punto = POINT { x, y };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut punto);
        }
        let golpe = TvHittestInfo { pt: punto, flags: 0, h_item: std::ptr::null_mut() };
        self.escribir_golpe(&golpe)?;
        self.mensaje_remoto(TVM_HITTEST, 0, (self.memoria as usize + OFF_GOLPE) as isize)?;
        let mut bytes = [0u8; std::mem::size_of::<usize>()];
        self.leer(OFF_GOLPE + std::mem::offset_of!(TvHittestInfo, h_item), &mut bytes)?;
        let h_item = usize::from_ne_bytes(bytes) as *mut c_void;
        Ok(if h_item.is_null() { None } else { Some(h_item as usize) })
    }

    pub fn texto(&self, item: usize) -> Result<String, String> {
        let peticion = TvItemW {
            mask: TVIF_TEXT | TVIF_HANDLE,
            h_item: item as *mut c_void,
            state: 0,
            state_mask: 0,
            psz_text: unsafe { self.memoria.add(OFF_TEXTO) } as *mut u16,
            cch_text_max: 512,
            i_image: 0,
            i_selected_image: 0,
            c_children: 0,
            l_param: 0,
        };
        self.escribir_item(&peticion)?;
        self.escribir(OFF_TEXTO, &vec![0u8; 1024])?;
        let ok = self.mensaje_remoto(TVM_GETITEMW, 0, (self.memoria as usize + OFF_ITEM) as isize)?;
        if ok == 0 {
            return Err("No pude leer el texto de la fila del índice (TVM_GETITEMW devolvió 0).".to_string());
        }
        let mut datos = vec![0u8; 1024];
        self.leer(OFF_TEXTO, &mut datos)?;
        let u16s: Vec<u16> = datos
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let fin = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
        Ok(String::from_utf16_lossy(&u16s[..fin]))
    }

    /// (texto de la fila, su posición en el árbol, nº total de filas) bajo (x, y).
    /// El recorrido se detiene al encontrar el item (sin materializarlo todo) y
    /// el total sale de `TVM_GETCOUNT`, no de contar el recorrido.
    pub fn fila_en(&self, x: i32, y: i32) -> Result<Option<(String, usize, usize)>, String> {
        let Some(item) = self.item_en(x, y)? else { return Ok(None) };
        let mut iterador = IteradorItems::nuevo(self);
        let posicion = posicion_en(&mut iterador, item, 50_000);
        if let Some(error) = iterador.error.take() {
            return Err(error);
        }
        let Some(posicion) = posicion else { return Ok(None) };
        let total = self.mensaje(TVM_GETCOUNT, 0, 0)?;
        Ok(Some((self.texto(item)?, posicion, total)))
    }
}

impl Drop for ArbolRemoto {
    fn drop(&mut self) {
        self.cerrar();
    }
}

// SAFETY: el acceso remoto se usa desde un solo hilo trabajador a la vez.
unsafe impl Send for ArbolRemoto {}

fn es_64bits(proceso: HANDLE) -> bool {
    // IsWow64Process: true = proceso de 32 bits sobre Windows de 64. El
    // proceso actual debe ser de 64 bits (los tamaños de las estructuras
    // remotas son los de x64); si IsWow64Process falla, no se da por bueno.
    use windows::Win32::System::Threading::IsWow64Process;
    if std::mem::size_of::<usize>() != 8 {
        return false;
    }
    let mut wow = windows::core::BOOL(0);
    match unsafe { IsWow64Process(proceso, &mut wow) } {
        Ok(()) => !wow.as_bool(),
        Err(_) => false,
    }
}

/// Título de la ventana de Sumatra («archivo.epub - [Título] - SumatraPDF»).
pub fn titulo_de_ventana(hwnd: HWND) -> Option<String> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW};
    let largo = unsafe { GetWindowTextLengthW(hwnd) };
    if largo <= 0 {
        return None;
    }
    let mut buf = vec![0u16; (largo + 1) as usize];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    Some(String::from_utf16_lossy(&buf))
}

// ------------------------------------------------------------------ menú

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpcionMenu {
    CopiarCapitulo,
    CopiarSoloSeccion,
    CopiarRangoPaginas,
    CopiarIndiceCompleto,
}

fn titulo_corto(titulo: &str, largo: usize) -> String {
    let t = titulo.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= largo {
        t
    } else {
        let mut s: String = t.chars().take(largo.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

/// Menú emergente junto al cursor con las opciones de copia. El truco de
/// AttachThreadInput es el mismo del kit Python: para que el menú se cierre
/// al pulsar fuera, su ventana debe compartir la cola de entrada con la que
/// está en primer plano.
pub fn mostrar_menu(x: i32, y: i32, titulo: &str) -> Result<Option<OpcionMenu>, String> {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::core::{PCWSTR, w};
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DestroyMenu, DestroyWindow, GetForegroundWindow,
        GetWindowThreadProcessId, PostMessageW, SetForegroundWindow, TrackPopupMenu, MENU_ITEM_FLAGS,
        MF_GRAYED, MF_SEPARATOR, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WINDOW_STYLE,
    };
    let ventana = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0x80), // WS_EX_TOOLWINDOW
            w!("STATIC"),
            w!("Sumatra Libra"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(|e| format!("No pude crear el menú: {e}"))?;
    let menu = match unsafe { CreatePopupMenu() } {
        Ok(m) => m,
        Err(e) => {
            unsafe {
                let _ = DestroyWindow(ventana);
            }
            return Err(format!("No pude crear el menú: {e}"));
        }
    };
    let primer_plano = unsafe { GetForegroundWindow() };
    // OJO: GetWindowThreadProcessId DEVUELVE el id de hilo; el puntero es
    // para el id de proceso. (Con el de proceso, AttachThreadInput da 87.)
    let hilo_otro: u32 = if primer_plano.is_invalid() {
        0
    } else {
        unsafe { GetWindowThreadProcessId(primer_plano, None) }
    };
    let hilo_propio = unsafe { GetCurrentThreadId() };
    // Reintentos breves: el hilo de Sumatra puede estar aún procesando el
    // clic derecho tragado cuando intentamos compartir su cola de entrada.
    // Acotado a 5 × 15 ms (≤ 75 ms, bajo el LowLevelHooksTimeout de Windows) y
    // sin insistir ante errores no transitorios (5 = acceso denegado, 87 = param).
    let mut unido = false;
    let mut err_attach = 0u32;
    if hilo_otro != 0 && hilo_otro != hilo_propio {
        for _ in 0..5 {
            if unsafe { AttachThreadInput(hilo_otro, hilo_propio, true) }.as_bool() {
                unido = true;
                break;
            }
            err_attach = unsafe { windows::Win32::Foundation::GetLastError() }.0;
            if err_attach == 5 || err_attach == 87 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
    let textos_ancho: Vec<Vec<u16>> = [
        titulo_corto(titulo, 48),
        "Copiar capítulo".to_string(),
        "Copiar solo esta sección".to_string(),
        "Copiar rango de páginas...".to_string(),
        "Copiar índice completo".to_string(),
    ]
    .iter()
    .map(|s| s.encode_utf16().chain(std::iter::once(0)).collect())
    .collect();
    let pc = |i: usize| PCWSTR(textos_ancho[i].as_ptr());
    let resultado = (|| -> Result<u32, String> {
        unsafe {
            let _ = SetForegroundWindow(ventana);
            AppendMenuW(menu, MF_GRAYED, 0, pc(0)).map_err(|e| e.to_string())?;
            AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()).map_err(|e| e.to_string())?;
            AppendMenuW(menu, MENU_ITEM_FLAGS(0), 1, pc(1)).map_err(|e| e.to_string())?;
            AppendMenuW(menu, MENU_ITEM_FLAGS(0), 2, pc(2)).map_err(|e| e.to_string())?;
            AppendMenuW(menu, MENU_ITEM_FLAGS(0), 3, pc(3)).map_err(|e| e.to_string())?;
            AppendMenuW(menu, MENU_ITEM_FLAGS(0), 4, pc(4)).map_err(|e| e.to_string())?;
        }
        let eleccion = unsafe {
            TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD,
                x,
                y,
                Some(0),
                ventana,
                None,
            )
        };
        unsafe {
            PostMessageW(Some(ventana), 0, WPARAM(0), LPARAM(0)).ok();
            // KB 135788: el WM_NULL debe despacharse de verdad para que
            // Windows transfiera el foco tras el TrackPopupMenu. Antes se
            // posteaba a `ventana` y acto seguido se destruía `ventana`, que
            // purga de la cola sus mensajes pendientes: nunca llegaba.
            use windows::Win32::UI::WindowsAndMessaging::{
                DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
            };
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, Some(ventana), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(eleccion.0.max(0) as u32)
    })();
    crate::registro::registrar(&format!(
        "menu ctx: fg_thread={hilo_otro} propio={hilo_propio} unido={unido} err={err_attach} eleccion={}",
        resultado.as_ref().map(|v| v.to_string()).unwrap_or_else(|_| "?".into())
    ));
    unsafe {
        if unido {
            let _ = AttachThreadInput(hilo_otro, hilo_propio, false);
        }
        let _ = DestroyMenu(menu);
        let _ = DestroyWindow(ventana);
    }
    let eleccion = resultado?;
    Ok(match eleccion {
        1 => Some(OpcionMenu::CopiarCapitulo),
        2 => Some(OpcionMenu::CopiarSoloSeccion),
        3 => Some(OpcionMenu::CopiarRangoPaginas),
        4 => Some(OpcionMenu::CopiarIndiceCompleto),
        _ => None,
    })
}

pub fn hw(hwnd_usize: usize) -> HWND {
    HWND(hwnd_usize as *mut c_void)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn emparejar_por_posicion_y_texto() {
        let rep: Vec<String> = ["Introducción", "Notas", "Capítulo 1", "Notas", "Capítulo 2"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(emparejar_fila("Notas", 3, 5, &rep), Some(3));
        assert_eq!(emparejar_fila("Notas", 1, 5, &rep), Some(1));
        assert_eq!(emparejar_fila("Capítulo 2", 3, 4, &rep), Some(4));
        assert_eq!(emparejar_fila("Favorito cualquiera", 0, 5, &rep), None);
        // Con fila raíz extra (MD/HTML): desfase 1.
        assert_eq!(emparejar_fila("Capítulo 1", 3, 6, &rep), Some(2));
    }

    #[test]
    fn emparejar_no_elige_vecino_cuando_falta_una_fila_a_mitad() {
        // Árbol con raíz y un marcador extra («Web» con URI) a mitad: las
        // filas tras «Web» van desplazadas 2 respecto a `titulos`, y las de
        // antes van desplazadas 1. «Capítulo 10» debe ir a «Capítulo 10» y
        // no al vecino «Capítulo 9».
        let titulos: Vec<String> = (1..=12).map(|n| format!("Capítulo {n}")).collect();
        // posiciones en el árbol: 0=raíz, 1=Cap1..10=Cap10, 11=Web(extra), 12=Cap11...
        assert_eq!(emparejar_fila("Capítulo 10", 10, 14, &titulos), Some(9));
        assert_eq!(emparejar_fila("Capítulo 5", 5, 14, &titulos), Some(4));
        assert_eq!(emparejar_fila("Capítulo 11", 12, 14, &titulos), Some(10));
    }

    #[test]
    fn contador_de_mensajes_suma_y_se_toma_a_cero() {
        let contador = AtomicU64::new(0);
        incrementar_contador(&contador);
        incrementar_contador(&contador);
        incrementar_contador(&contador);
        assert_eq!(contador.load(Ordering::Relaxed), 3);
        assert_eq!(tomar_contador(&contador), 3);
        assert_eq!(contador.load(Ordering::Relaxed), 0);
        incrementar_contador(&contador);
        assert_eq!(tomar_contador(&contador), 1);
        assert_eq!(contador.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn contador_global_se_reinicia_para_medir_una_lectura() {
        // Serializado: es el único test que toca el contador global y la
        // secuencia reiniciar→incrementar→leer→tomar debe ser atómica frente
        // a otros hilos del arnés (si un test futuro toca el contador global,
        // debe tomar este mismo candado).
        static CERROJO_CONTADOR: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guardia = CERROJO_CONTADOR.lock().unwrap_or_else(|e| e.into_inner());
        reiniciar_contador_mensajes_win32();
        incrementar_contador(&CONTADOR_MENSAJES_WIN32);
        incrementar_contador(&CONTADOR_MENSAJES_WIN32);
        assert_eq!(contador_mensajes_win32(), 2);
        assert_eq!(tomar_contador_mensajes_win32(), 2);
        assert_eq!(contador_mensajes_win32(), 0);
    }

    #[test]
    fn coincidencia_fila_truncada() {
        let titulos: Vec<String> = [
            "Contenido",
            "1. La superficie (yo y consciencia)",
            "La ubicación del yo",
            "2. El poblado interior (los complejos)",
            "La irrupción de los complejos",
            "3. Energía psíquica (teoría de la libido)",
            "4. Las fronteras de la psique (instintos, arquetipos e inconsciente colectivo)",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (i, _) = mejor_coincidencia("V 4. Las fronteras de la psique (instintos, arquetipos", &titulos);
        assert_eq!(i, Some(6));
        let (i, _) = mejor_coincidencia("La irrupcion de los cormplejos", &titulos);
        assert_eq!(i, Some(4));
        let (i, _) = mejor_coincidencia("zz sin relacion alguna", &titulos);
        assert_eq!(i, None);
    }

    #[test]
    fn parada_temprana_no_consume_el_resto_del_recorrido() {
        // Recorrido en orden anidado (preorden): una raíz, sus hijos, la siguiente raíz…
        let recorrido = [10usize, 11, 12, 13, 20, 21, 22];
        let consumidos = std::cell::Cell::new(0usize);
        let iterador = recorrido
            .iter()
            .copied()
            .inspect(|_| consumidos.set(consumidos.get() + 1));
        assert_eq!(posicion_en(iterador, 12, 50_000), Some(2));
        assert_eq!(consumidos.get(), 3, "debe dejar de consumir al encontrar el objetivo");
    }

    #[test]
    fn posicion_en_orden_anidado_y_limite() {
        let recorrido = [10usize, 11, 12, 13, 20, 21, 22];
        assert_eq!(posicion_en(recorrido.iter().copied(), 10, 50_000), Some(0));
        assert_eq!(posicion_en(recorrido.iter().copied(), 20, 50_000), Some(4));
        assert_eq!(posicion_en(recorrido.iter().copied(), 22, 50_000), Some(6));
        assert_eq!(posicion_en(recorrido.iter().copied(), 99, 50_000), None);
        // El límite corta el recorrido igual que el tope de 50.000 de `filas()`.
        let consumidos = std::cell::Cell::new(0usize);
        let iterador = recorrido
            .iter()
            .copied()
            .inspect(|_| consumidos.set(consumidos.get() + 1));
        assert_eq!(posicion_en(iterador, 22, 3), None);
        assert_eq!(consumidos.get(), 3);
    }
}
