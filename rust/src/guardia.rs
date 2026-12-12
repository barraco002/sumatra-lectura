//! Guardia de libros pesados: antes de abrir (lanzar, recientes, «Abrir
//! con», la ventana de Lecturas recientes) y después, si Sumatra se cuelga
//! igual (el vigía del daemon lanza `rescate`).

use std::cell::Cell;
use std::rc::Rc;
use std::path::{Path, PathBuf};

use crate::dialogo::{self, Accion, Boton, Dialogo};
use crate::pesado::{self, Alternativa};

const ID_PDF: i32 = 101;
const ID_CALIBRE: i32 = 102;
const ID_IGUAL: i32 = 103;
const ID_CERRAR: i32 = 104;
const ID_ESPERAR: i32 = 105;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Abrir este archivo en Sumatra (el pedido o, si se eligió, el PDF).
    Abrir(PathBuf),
    /// Ya se resolvió fuera de Sumatra (calibre) o se canceló: nada más.
    Nada,
}

fn nombre(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn botones_alternativas(alternativas: &[Alternativa], prefijo: &str) -> Vec<Boton> {
    alternativas
        .iter()
        .map(|a| match a {
            Alternativa::Pdf(p) => Boton {
                id: ID_PDF,
                texto: format!(
                    "{prefijo}brir el PDF\n{} — Sumatra dibuja los PDF página a página: abre al instante.",
                    nombre(p)
                ),
            },
            Alternativa::Calibre(_) => Boton {
                id: ID_CALIBRE,
                texto: format!(
                    "{prefijo}brir el libro en el visor de calibre\nLo procesa por capítulos; la primera vez tarda unos minutos."
                ),
            },
        })
        .collect()
}

fn abrir_en_calibre(visor: &Path, libro: &Path) -> bool {
    match crate::entorno::lanzar_suelto(visor, &[libro.as_os_str()]) {
        Ok(_) => {
            crate::registro::registrar(&format!("pesado: abierto en calibre {}", libro.display()));
            true
        }
        Err(e) => {
            crate::registro::registrar(&format!("error: no pude abrir calibre: {e}"));
            false
        }
    }
}

/// Decide qué abrir antes de pasarle `ruta` a Sumatra. Para libros normales
/// no muestra nada y devuelve `Abrir(ruta)` en milisegundos.
pub fn revisar(ruta: &Path) -> Decision {
    let Some(peso) = pesado::medir(ruta) else { return Decision::Abrir(ruta.to_path_buf()) };
    let libre = pesado::ram_libre();
    if !pesado::es_pesado(&peso, libre) || pesado::permitido(ruta) {
        return Decision::Abrir(ruta.to_path_buf());
    }
    crate::registro::registrar(&format!(
        "pesado: {} ({} de texto, {} capítulos, libres {})",
        ruta.display(),
        pesado::tamano_legible(peso.texto),
        peso.documentos,
        libre.map(pesado::tamano_legible).unwrap_or_else(|| "?".into())
    ));
    let alternativas = pesado::alternativas(ruta);
    let mut botones = botones_alternativas(&alternativas, "A");
    botones.push(Boton {
        id: ID_IGUAL,
        texto: "Abrirlo igual en Sumatra\nPuede quedarse sin responder varios minutos o agotar la memoria.".into(),
    });
    let por_defecto = botones.first().map(|b| b.id).unwrap_or(ID_IGUAL);
    let respuesta = dialogo::mostrar(Dialogo {
        titulo: "Sumatra Libra".into(),
        instruccion: format!("«{}» es demasiado grande para Sumatra", nombre(ruta)),
        contenido: pesado::describir(&peso, libre),
        botones,
        por_defecto,
        casilla: Some("No volver a avisar con este libro".into()),
        pie: Some("Un EPUB por volumen, o un PDF, se abren sin problema.".into()),
        vigilante: None,
    });
    let elegido = |id: i32| alternativas.iter().find(|a| matches!((a, id), (Alternativa::Pdf(_), ID_PDF) | (Alternativa::Calibre(_), ID_CALIBRE)));
    match respuesta.boton {
        ID_IGUAL => {
            if respuesta.casilla {
                pesado::permitir(ruta);
            }
            crate::registro::registrar(&format!("pesado: el usuario lo abre igual {}", ruta.display()));
            Decision::Abrir(ruta.to_path_buf())
        }
        id @ (ID_PDF | ID_CALIBRE) => match elegido(id) {
            Some(Alternativa::Pdf(p)) => {
                crate::registro::registrar(&format!("pesado: abro el PDF {}", p.display()));
                Decision::Abrir(p.clone())
            }
            Some(Alternativa::Calibre(visor)) => {
                abrir_en_calibre(visor, ruta);
                Decision::Nada
            }
            None => Decision::Nada,
        },
        _ => {
            crate::registro::registrar(&format!("pesado: cancelado {}", ruta.display()));
            Decision::Nada
        }
    }
}

// ------------------------------------------------------------------ rescate

pub fn pid_de(hwnd: windows::Win32::Foundation::HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

/// Respuesta seguida que cierra solo el aviso de «Sumatra no responde».
const RECUPERADA: std::time::Duration = std::time::Duration::from_secs(5);
/// Respuesta seguida que hace ignorar el clic en «Cerrar Sumatra».
const RECUPERADA_CLIC: std::time::Duration = std::time::Duration::from_secs(2);

pub fn colgada(hwnd: windows::Win32::Foundation::HWND) -> bool {
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsHungAppWindow(hwnd) }.as_bool()
}

fn viva(hwnd: windows::Win32::Foundation::HWND) -> bool {
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)) }.as_bool()
        && crate::win32_focus::es_sumatra(hwnd)
}

fn terminar(pid: u32) -> Result<(), String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    let h = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }.map_err(|e| format!("OpenProcess: {e}"))?;
    let r = unsafe { TerminateProcess(h, 1) };
    unsafe {
        let _ = CloseHandle(h);
    }
    r.map_err(|e| format!("TerminateProcess: {e}"))
}

/// El libro de la ventana: historial de Sumatra y, si aún no está ahí, los
/// abiertos por Sumatra Libra.
pub fn libro_de_titulo(titulo: &str) -> Option<PathBuf> {
    crate::entorno::libro_abierto(Some(titulo), None)
        .or_else(|| crate::entorno::ruta_del_titulo(titulo, &pesado::lanzados()))
}

/// El libro de una ventana de Sumatra: por su título y, si no basta, por lo
/// que tiene abierto su proceso.
pub fn libro_de_ventana(hwnd: windows::Win32::Foundation::HWND) -> Option<PathBuf> {
    let titulo = crate::arbol_sumatra::titulo_de_ventana(hwnd).unwrap_or_default();
    libro_de_titulo(&titulo).or_else(|| libro_del_proceso(pid_de(hwnd)))
}

/// El libro que tiene abierto el proceso de Sumatra, sin mirar su ventana:
/// primero su línea de comandos (Abrir con, doble clic, `lanzar`); si lo
/// abrió desde su Inicio, el Administrador de reinicio de Windows dice cuál
/// de los libros del historial tiene abierto.
pub fn libro_del_proceso(pid: u32) -> Option<PathBuf> {
    if let Some(l) = linea_de_comandos(pid).and_then(|c| libro_en_argumentos(&c)) {
        return Some(l);
    }
    let candidatos: Vec<PathBuf> = candidatos_del_historial()
        .into_iter()
        .filter(|p| pesado::medible(p) && std::fs::metadata(p).is_ok_and(|m| m.len() >= 1_000_000))
        .collect();
    // Una sola consulta con todos descarta rápido el caso «ninguno».
    if candidatos.is_empty() || !reinicio::usan(&candidatos).contains(&pid) {
        return None;
    }
    candidatos.into_iter().find(|c| reinicio::usan(std::slice::from_ref(c)).contains(&pid))
}

fn candidatos_del_historial() -> Vec<PathBuf> {
    let mut rutas: Vec<PathBuf> = pesado::lanzados();
    for ajustes in crate::entorno::ajustes_candidatos(None) {
        if let Some(texto) = crate::entorno::leer_ajustes(&ajustes) {
            for r in crate::entorno::rutas_en_ajustes(&texto) {
                let p = PathBuf::from(r);
                if !rutas.iter().any(|x| x.as_os_str().eq_ignore_ascii_case(p.as_os_str())) {
                    rutas.push(p);
                }
            }
        }
    }
    rutas.retain(|p| p.is_file());
    rutas
}

/// Argumentos que son un libro existente (se saltan el exe y opciones como
/// `-appdata <carpeta>`, que no es un archivo).
fn libro_en_argumentos(linea: &str) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::CommandLineToArgvW;
    let ancho: Vec<u16> = linea.encode_utf16().chain(std::iter::once(0)).collect();
    let mut n = 0i32;
    let argv = unsafe { CommandLineToArgvW(windows::core::PCWSTR(ancho.as_ptr()), &mut n) };
    if argv.is_null() {
        return None;
    }
    let mut hallado = None;
    for i in 1..n.max(0) as usize {
        let arg = unsafe { (*argv.add(i)).to_string() }.unwrap_or_default();
        let p = PathBuf::from(&arg);
        if !arg.starts_with('-') && pesado::medible(&p) && p.is_file() {
            hallado = Some(p);
        }
    }
    unsafe {
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(argv as *mut _)));
    }
    hallado
}

/// Línea de comandos de otro proceso (NtQueryInformationProcess, clase 60:
/// ProcessCommandLineInformation, Windows 8.1 o posterior).
fn linea_de_comandos(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(h: HANDLE, clase: u32, buf: *mut u8, largo: u32, devuelto: *mut u32) -> i32;
    }
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut devuelto = 0u32;
    let st = unsafe { NtQueryInformationProcess(h, 60, buf.as_mut_ptr(), buf.len() as u32, &mut devuelto) };
    unsafe {
        let _ = CloseHandle(h);
    }
    if st < 0 {
        return None;
    }
    // UNICODE_STRING { Length: u16, MaximumLength: u16, Buffer: *const u16 }
    let largo = u16::from_ne_bytes([buf[0], buf[1]]) as usize / 2;
    let puntero = usize::from_ne_bytes(buf[8..16].try_into().ok()?) as *const u16;
    let inicio = buf.as_ptr() as usize;
    let p = puntero as usize;
    if p < inicio || p + largo * 2 > inicio + buf.len() {
        return None;
    }
    let chars = unsafe { std::slice::from_raw_parts(puntero, largo) };
    Some(String::from_utf16_lossy(chars))
}

/// Administrador de reinicio (rstrtmgr.dll): qué procesos tienen abiertos
/// unos archivos. Es lo que usa Windows para «el archivo está en uso».
mod reinicio {
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;

    #[repr(C)]
    struct InfoProceso {
        pid: u32,
        inicio: [u32; 2],
        nombre: [u16; 256],
        servicio: [u16; 64],
        tipo: u32,
        estado: u32,
        sesion: u32,
        reiniciable: i32,
    }

    #[link(name = "rstrtmgr")]
    extern "system" {
        fn RmStartSession(sesion: *mut u32, banderas: u32, clave: *mut u16) -> u32;
        fn RmRegisterResources(
            sesion: u32,
            n_archivos: u32,
            archivos: *const *const u16,
            n_apps: u32,
            apps: *const u8,
            n_servicios: u32,
            servicios: *const *const u16,
        ) -> u32;
        fn RmGetList(sesion: u32, necesarios: *mut u32, n: *mut u32, info: *mut InfoProceso, motivos: *mut u32) -> u32;
        fn RmEndSession(sesion: u32) -> u32;
    }

    pub fn usan(archivos: &[PathBuf]) -> Vec<u32> {
        let anchos: Vec<Vec<u16>> =
            archivos.iter().map(|p| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()).collect();
        let punteros: Vec<*const u16> = anchos.iter().map(|a| a.as_ptr()).collect();
        let mut sesion = 0u32;
        let mut clave = [0u16; 33];
        if unsafe { RmStartSession(&mut sesion, 0, clave.as_mut_ptr()) } != 0 {
            return Vec::new();
        }
        let mut pids = Vec::new();
        unsafe {
            if RmRegisterResources(sesion, punteros.len() as u32, punteros.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) == 0 {
                let mut info: Vec<InfoProceso> = (0..64).map(|_| std::mem::zeroed()).collect();
                let (mut necesarios, mut n, mut motivos) = (0u32, info.len() as u32, 0u32);
                if RmGetList(sesion, &mut necesarios, &mut n, info.as_mut_ptr(), &mut motivos) == 0 {
                    pids.extend(info.iter().take(n as usize).map(|i| i.pid));
                }
            }
            RmEndSession(sesion);
        }
        pids
    }
}

/// Ofrece cerrar una ventana de Sumatra que no responde. Lo lanza el vigía
/// del daemon como proceso aparte (`sumatra-libra.exe rescate <hwnd> <s>`).
pub fn rescatar(hwnd_usize: usize, segundos_previos: u64) -> u8 {
    let hwnd = crate::arbol_sumatra::hw(hwnd_usize);
    if !viva(hwnd) || !colgada(hwnd) {
        return 0;
    }
    let pid = pid_de(hwnd);
    let titulo = crate::arbol_sumatra::titulo_de_ventana(hwnd).unwrap_or_default();
    // Si se colgó antes de poner el libro en el título («SumatraPDF» a secas),
    // se pregunta a Windows qué libro tiene abierto ese proceso.
    let libro = libro_de_titulo(&titulo).or_else(|| libro_del_proceso(pid));
    let peso = libro.as_deref().and_then(pesado::medir);
    let libre = pesado::ram_libre();
    let pesado_de_verdad = peso.as_ref().is_some_and(|p| pesado::es_pesado(p, libre));
    let alternativas = match (&libro, pesado_de_verdad) {
        (Some(l), true) => pesado::alternativas(l),
        _ => Vec::new(),
    };
    crate::registro::registrar(&format!(
        "vigía: Sumatra (pid {pid}) no responde hace {segundos_previos} s con «{}»; ofrezco cerrarlo",
        libro.as_deref().map(nombre).unwrap_or_else(|| titulo.clone())
    ));

    let (libro_c, peso_c) = (libro.clone(), peso.clone());
    let explicar = move |s: u64| -> String {
        let mut t = match &libro_c {
            Some(l) => format!("Lleva {s} s sin responder con «{}» abierto.", nombre(l)),
            None => format!("Lleva {s} s sin responder."),
        };
        if let (Some(p), true) = (&peso_c, pesado_de_verdad) {
            t.push(' ');
            t.push_str(&pesado::describir(p, libre));
        }
        t.push_str("\n\nCerrar Sumatra cierra todas sus pestañas; tu historial no se pierde.");
        t
    };

    let mut botones = botones_alternativas(&alternativas, "Cerrar Sumatra y a");
    botones.push(Boton { id: ID_CERRAR, texto: "Cerrar Sumatra\nTermina el proceso que no responde.".into() });
    botones.push(Boton { id: ID_ESPERAR, texto: "Seguir esperando\nNo vuelvo a preguntar hasta que responda.".into() });
    let por_defecto = if pesado_de_verdad { botones[0].id } else { ID_ESPERAR };

    let inicial = explicar(segundos_previos);
    let inicio = std::time::Instant::now();
    let mut ultimo = segundos_previos;
    // Desde cuándo responde sin cortes. Un «responde» suelto mientras maqueta
    // no cuenta: el aviso se va solo tras RECUPERADA de respuesta seguida.
    let respondiendo: Rc<Cell<Option<std::time::Instant>>> = Rc::new(Cell::new(None));
    let resp_v = respondiendo.clone();
    let vigilante = move || {
        if !viva(hwnd) {
            return Accion::Cerrar; // se cerró: el diálogo sobra
        }
        if colgada(hwnd) {
            resp_v.set(None);
        } else {
            let desde = resp_v.get().unwrap_or_else(std::time::Instant::now);
            resp_v.set(Some(desde));
            if desde.elapsed() >= RECUPERADA {
                return Accion::Cerrar; // volvió a responder de verdad
            }
        }
        let s = segundos_previos + inicio.elapsed().as_secs();
        if s != ultimo {
            ultimo = s;
            return Accion::Texto(explicar(s));
        }
        Accion::Nada
    };
    let respuesta = dialogo::mostrar(Dialogo {
        titulo: "Sumatra Libra".into(),
        instruccion: "Sumatra no responde".into(),
        contenido: inicial,
        botones,
        por_defecto,
        casilla: None,
        pie: Some("Este aviso se cierra solo si Sumatra vuelve a responder.".into()),
        vigilante: Some(Box::new(vigilante)),
    });
    let accion = respuesta.boton;
    if !matches!(accion, ID_PDF | ID_CALIBRE | ID_CERRAR) {
        return 0;
    }
    // Pudo recuperarse mientras el usuario leía: entonces no se cierra nada.
    // Un instante de respuesta no basta (lo pidió el usuario con el aviso
    // delante); hace falta que la ventana responda hace RECUPERADA_CLIC.
    let recuperada = !colgada(hwnd)
        && respondiendo.get().is_some_and(|d| d.elapsed() >= RECUPERADA_CLIC);
    if !viva(hwnd) || recuperada || pid_de(hwnd) != pid {
        crate::registro::registrar("vigía: Sumatra volvió a responder antes de cerrarlo; no hago nada");
        return 0;
    }
    if let Err(e) = terminar(pid) {
        crate::registro::registrar(&format!("error: no pude cerrar Sumatra (pid {pid}): {e}"));
        return 1;
    }
    crate::registro::registrar(&format!("vigía: Sumatra (pid {pid}) cerrado a pedido del usuario"));
    let elegido = alternativas.iter().find(|a| {
        matches!((a, accion), (Alternativa::Pdf(_), ID_PDF) | (Alternativa::Calibre(_), ID_CALIBRE))
    });
    match (elegido, &libro) {
        (Some(Alternativa::Pdf(p)), _) => {
            if let Ok(exe) = std::env::current_exe() {
                let _ = crate::entorno::lanzar_suelto(&exe, &[std::ffi::OsStr::new("lanzar"), p.as_os_str()]);
            }
        }
        (Some(Alternativa::Calibre(visor)), Some(l)) => {
            abrir_en_calibre(visor, l);
        }
        _ => {}
    }
    0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn libro_normal_no_pregunta() {
        let ruta = std::env::temp_dir().join(format!("libra-guardia-{}.txt", std::process::id()));
        std::fs::write(&ruta, b"hola").unwrap();
        assert_eq!(revisar(&ruta), Decision::Abrir(ruta.clone()));
        let _ = std::fs::remove_file(ruta);
    }
}
