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
const ID_ACEPTAR: i32 = 1;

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

fn abrir_en_calibre(visor: &Path, libro: &Path) -> Result<(), String> {
    crate::entorno::lanzar_suelto(visor, &[libro.as_os_str()])
        .map(|_| {
            crate::registro::registrar(&format!("pesado: abierto en calibre {}", libro.display()));
        })
        .map_err(|e| format!("No pude abrir el libro en el visor de calibre: {e}"))
}

/// Texto visible cuando el visor de calibre no arrancó: dice el fallo y
/// deja claro que el libro no quedó abierto en ningún visor.
fn texto_error_calibre(error: &str) -> String {
    format!("{error}\n\nEl libro no quedó abierto en ningún visor.")
}

/// Registra el fallo y lo muestra en un diálogo de un solo botón.
fn avisar_fallo_de_apertura(instruccion: &str, mensaje: &str) {
    crate::registro::registrar(&format!("error: {mensaje}"));
    let _ = dialogo::mostrar(Dialogo {
        titulo: "Sumatra Libra".into(),
        instruccion: instruccion.into(),
        contenido: mensaje.into(),
        botones: vec![Boton { id: ID_ACEPTAR, texto: "Aceptar".into() }],
        por_defecto: ID_ACEPTAR,
        casilla: None,
        pie: None,
        vigilante: None,
    });
}

fn informar_error_calibre(error: &str) {
    avisar_fallo_de_apertura("No pude abrir calibre", &texto_error_calibre(error));
}

/// Relanza Sumatra Libra sobre el PDF elegido en el rescate (solo debe
/// llamarse con la terminación ya confirmada).
fn relanzar_pdf(pdf: &Path) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("No pude localizarme para abrir el PDF «{}»: {e}", nombre(pdf)))?;
    relanzar_pdf_en(&exe, pdf)
}

fn relanzar_pdf_en(exe: &Path, pdf: &Path) -> Result<(), String> {
    crate::entorno::lanzar_suelto(exe, &[std::ffi::OsStr::new("lanzar"), pdf.as_os_str()])
        .map(|_| ())
        .map_err(|e| format!("No pude abrir el PDF «{}»: {e}", nombre(pdf)))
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
    // La casilla «No volver a avisar» vale igual si el usuario eligió el PDF
    // o calibre (antes solo se leía en «Abrirlo igual» y se ignoraba).
    if respuesta.casilla && matches!(respuesta.boton, ID_IGUAL | ID_PDF | ID_CALIBRE) {
        pesado::permitir(ruta);
    }
    match respuesta.boton {
        ID_IGUAL => {
            crate::registro::registrar(&format!("pesado: el usuario lo abre igual {}", ruta.display()));
            Decision::Abrir(ruta.to_path_buf())
        }
        id @ (ID_PDF | ID_CALIBRE) => match elegido(id) {
            Some(Alternativa::Pdf(p)) => {
                crate::registro::registrar(&format!("pesado: abro el PDF {}", p.display()));
                Decision::Abrir(p.clone())
            }
            Some(Alternativa::Calibre(visor)) => {
                // Si calibre no arranca se avisa (diálogo y log) y no se abre
                // nada en Sumatra: el usuario eligió calibre, no Sumatra.
                if let Err(e) = abrir_en_calibre(visor, ruta) {
                    informar_error_calibre(&e);
                }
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

/// Termina el proceso y, antes de darlo por muerto, espera a que el
/// sistema confirme que salió de verdad (hasta 5 s). Sin esa espera, quien
/// relanza otra cosa encima (el PDF del rescate) puede pisar al proceso
/// que todavía se está muriendo.
fn terminar(pid: u32) -> Result<(), String> {
    terminar_en(pid, std::time::Duration::from_secs(5))
}

fn terminar_en(pid: u32, espera: std::time::Duration) -> Result<(), String> {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };
    let h =
        unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) }.map_err(|e| format!("OpenProcess: {e}"))?;
    let resultado = (|| {
        unsafe { TerminateProcess(h, 1) }.map_err(|e| format!("TerminateProcess: {e}"))?;
        let ms = u32::try_from(espera.as_millis()).unwrap_or(u32::MAX);
        let r = unsafe { WaitForSingleObject(h, ms) };
        if r != WAIT_OBJECT_0 {
            return Err(format!(
                "la espera tras cerrar el proceso (pid {pid}) no confirmó su terminación ({r:?})"
            ));
        }
        Ok(())
    })();
    unsafe {
        let _ = CloseHandle(h);
    }
    resultado
}

/// El/uno único de `usados`: con varias rutas distintas no se elige ninguna
/// al azar (queda el aviso en el log).
fn elegir_unico(usados: &[PathBuf]) -> Option<PathBuf> {
    let distintas = crate::entorno::distintas(usados);
    match distintas.len() {
        0 => None,
        1 => Some(distintas[0].clone()),
        n => {
            crate::registro::registrar(&format!(
                "aviso: ambigüedad: Restart Manager ve {n} libros abiertos por el mismo proceso ({}); no elijo ninguno",
                distintas.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(" | ")
            ));
            None
        }
    }
}

/// Elige el libro de una ventana con la evidencia disponible, en este orden:
/// 1. la ruta exacta de la línea de comandos del proceso (Abrir con, doble
///    clic, `lanzar`) solo entre las candidatas del título, o sin candidatas
///    si su nombre coincide con el del título (la línea es por proceso, no
///    por ventana: con `-reuse-instance` puede nombrar otro libro abierto
///    en otra pestaña y no debe pisar lo que el título sí dice);
/// 2. una única coincidencia por título, que gana sobre una exacta discrepante;
/// 3. Restart Manager señalando una de las rutas del título, o como respaldo
///    si el título no coincide con nada;
/// 4. con título ambiguo sin desambiguar, ninguno (nunca la primera al azar).
///    Si la exacta discrepa del nombre del título y no coincide con ninguna
///    candidata, no se elige ninguno (queda el aviso en el log). Sin nombre en
///    el título (se colgó antes de poner el libro) la exacta sí vale: es el
///    rescate del colgado previo al título.
fn elegir_libro(
    exacta: Option<&Path>,
    por_titulo: &[PathBuf],
    por_restart_manager: Option<&Path>,
    nombre_titulo: Option<&str>,
) -> Option<PathBuf> {
    let titulos = crate::entorno::distintas(por_titulo);
    // «SumatraPDF» a secas —la ventana colgada antes de nombrar el libro— no
    // es un nombre de archivo: cuenta como sin título.
    let nombre_titulo = nombre_titulo
        .map(str::trim)
        .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case("SumatraPDF"));
    if let Some(exacta) = exacta {
        if titulos.iter().any(|t| crate::entorno::misma_ruta(t, exacta)) {
            if titulos.len() > 1 {
                crate::entorno::marcar_homonimos(exacta, titulos.len());
            }
            return Some(exacta.to_path_buf());
        }
        // Homónimo exacto: la ruta de la línea de comandos tiene el mismo
        // nombre que el título pero no está entre las candidatas. La línea de
        // comandos es por PROCESO (`-reuse-instance` puede traer otro libro):
        // sin Restart Manager señalando un único usado no se distingue
        // «doble clic en B» de «pestaña A abierta en un proceso lanzado con
        // B», así que con candidatas del título manda RM y sin RM, ninguno.
        let homonima = nombre_titulo.is_some_and(|n| n.eq_ignore_ascii_case(&nombre(exacta)));
        if homonima && !titulos.is_empty() {
            match por_restart_manager {
                Some(rm) if crate::entorno::misma_ruta(rm, exacta) => {
                    crate::entorno::marcar_homonimos(exacta, titulos.len() + 1);
                    return Some(exacta.to_path_buf());
                }
                Some(rm) => {
                    if let Some(t) = titulos.iter().find(|t| crate::entorno::misma_ruta(t, rm)) {
                        if titulos.len() > 1 {
                            crate::entorno::marcar_homonimos(t, titulos.len());
                        }
                        return Some(t.clone());
                    }
                    crate::registro::registrar(&format!(
                        "aviso: Restart Manager señala «{}», que no es ni la línea de comandos ni una candidata del título; no elijo ninguno",
                        rm.display()
                    ));
                    return None;
                }
                None => {
                    crate::registro::registrar(&format!(
                        "aviso: ambigüedad: la línea de comandos «{}» se llama igual que el título pero no está entre las candidatas y Restart Manager no desambigua; no elijo ninguno",
                        exacta.display()
                    ));
                    return None;
                }
            }
        }
        if titulos.len() == 1 {
            return Some(titulos[0].clone());
        }
        let discrepante =
            nombre_titulo.is_some_and(|n| !n.eq_ignore_ascii_case(&nombre(exacta)));
        if discrepante {
            crate::registro::registrar(&format!(
                "aviso: la línea de comandos «{}» no coincide con el título «{}» ni con ninguna candidata; no elijo ninguno",
                exacta.display(),
                nombre_titulo.unwrap_or_default()
            ));
            return None;
        }
        if titulos.is_empty() {
            return Some(exacta.to_path_buf());
        }
        // Varias candidatas y la exacta no está entre ellas (su nombre sí
        // coincide): no desambigua; decide Restart Manager más abajo.
    }
    match titulos.len() {
        1 => Some(titulos[0].clone()),
        0 => por_restart_manager.map(|p| p.to_path_buf()),
        n => {
            if let Some(rm) = por_restart_manager {
                if let Some(elegida) = titulos.iter().find(|t| crate::entorno::misma_ruta(t, rm)) {
                    crate::entorno::marcar_homonimos(elegida, n);
                    return Some(elegida.clone());
                }
            }
            crate::registro::registrar(&format!(
                "aviso: ambigüedad: {n} libros coinciden con el título y el proceso no dice cuál está abierto; no elijo ninguno: {}",
                titulos.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(" | ")
            ));
            None
        }
    }
}

/// Candidatas del título juntando las dos fuentes de nombres (historial de
/// Sumatra y libros lanzados por Sumatra Libra), sin elegir ninguna: si
/// entre las dos aparece otro homónimo, la ambigüedad se ve igual.
/// Filtra primero por título en memoria para hacer `is_file()` solo sobre
/// las 1-2 rutas coincidentes y no sobre todo el historial.
fn candidatas_del_titulo(titulo: &str) -> Vec<PathBuf> {
    let mut rutas = crate::entorno::rutas_del_historial_crudas(None);
    rutas.extend(pesado::lanzados());
    let mut coincidentes = crate::entorno::coincidencias_del_titulo(titulo, &rutas);
    coincidentes.retain(|p| p.is_file());
    coincidentes
}

/// El libro de una ventana de Sumatra: el título manda (una coincidencia
/// única gana siempre); la ruta exacta de la línea de comandos de su proceso
/// solo desambigua entre candidatas del título o vale sin candidatas si su
/// nombre coincide con el del título; y Restart Manager queda como respaldo
/// o desambiguación cuando ninguno de los dos decide.
pub fn libro_de_ventana(hwnd: windows::Win32::Foundation::HWND) -> Option<PathBuf> {
    let titulo = crate::arbol_sumatra::titulo_de_ventana(hwnd).unwrap_or_default();
    libro_de_ventana_con_titulo(hwnd, &titulo)
}

pub fn libro_de_ventana_con_titulo(hwnd: windows::Win32::Foundation::HWND, titulo: &str) -> Option<PathBuf> {
    let pid = pid_de(hwnd);
    let exacta = libro_por_linea_de_comandos(pid);
    let por_titulo = candidatas_del_titulo(titulo);
    let nombre_titulo = crate::entorno::nombre_en_titulo(titulo)
        .filter(|n| !n.eq_ignore_ascii_case("SumatraPDF"));
    // Restart Manager solo cuando hace falta: nunca con título único (manda
    // el título) ni con una exacta que ya decide (entre las candidatas, o
    // sin candidatas con el nombre del título coincidiendo o ausente); sí
    // hace falta sin exacta válida que decida y sin título único, también
    // cuando la exacta no está entre varias candidatas del título.
    let titulos = crate::entorno::distintas(&por_titulo);
    let exacta_en_titulos = exacta
        .as_deref()
        .is_some_and(|e| titulos.iter().any(|t| crate::entorno::misma_ruta(t, e)));
    let exacta_valida_sin_candidatas = titulos.is_empty()
        && exacta.as_deref().is_some_and(|e| {
            nombre_titulo
                .as_deref()
                .is_none_or(|n| n.eq_ignore_ascii_case(&nombre(e)))
        });
    let exacta_discrepante = !exacta_en_titulos
        && titulos.len() != 1
        && exacta.as_deref().is_some_and(|e| {
            nombre_titulo
                .as_deref()
                .is_some_and(|n| !n.eq_ignore_ascii_case(&nombre(e)))
        });
    // Homónima exacta fuera de las candidatas: hace falta RM aunque solo
    // haya una candidata (la línea de comandos es por proceso, no por
    // pestaña). RM debe poder señalar también la exacta: se le añade como
    // candidata más, o nunca podría desambiguar a su favor.
    let exacta_homonima_fuera = !titulos.is_empty()
        && !exacta_en_titulos
        && exacta.as_deref().is_some_and(|e| {
            nombre_titulo
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(&nombre(e)))
        });
    let hace_falta_rm = exacta_homonima_fuera
        || (titulos.len() != 1 && !exacta_en_titulos && !exacta_valida_sin_candidatas && !exacta_discrepante);
    let respaldo = if hace_falta_rm {
        if !titulos.is_empty() {
            let mut candidatos = titulos.clone();
            if exacta_homonima_fuera {
                if let Some(e) = &exacta {
                    candidatos.push(e.clone());
                }
            }
            libro_por_restart_manager_en(pid, &candidatos)
        } else {
            libro_por_restart_manager(pid)
        }
    } else {
        None
    };
    elegir_libro(
        exacta.as_deref(),
        &por_titulo,
        respaldo.as_deref(),
        nombre_titulo.as_deref(),
    )
}

/// La ruta exacta con la que se abrió el proceso de Sumatra, si su línea de
/// comandos trae un libro existente (Abrir con, doble clic, `lanzar`).
fn libro_por_linea_de_comandos(pid: u32) -> Option<PathBuf> {
    linea_de_comandos(pid).and_then(|c| libro_en_argumentos(&c))
}

fn libro_por_restart_manager_en(pid: u32, candidatos: &[PathBuf]) -> Option<PathBuf> {
    if candidatos.is_empty() || !reinicio::usan(candidatos).contains(&pid) {
        return None;
    }
    let usados: Vec<PathBuf> = candidatos
        .iter()
        .filter(|c| reinicio::usan(std::slice::from_ref(c)).contains(&pid))
        .cloned()
        .collect();
    elegir_unico(&usados)
}

/// Lo que el Administrador de reinicio de Windows ve abierto por el proceso
/// entre los libros del historial: sirve si abrió el libro desde el Inicio
/// de Sumatra (su línea de comandos no lo trae). Es una vía separada de la
/// identidad exacta por línea de comandos, no la misma cosa.
fn libro_por_restart_manager(pid: u32) -> Option<PathBuf> {
    let candidatos: Vec<PathBuf> = candidatos_del_historial()
        .into_iter()
        .filter(|p| pesado::medible(p) && std::fs::metadata(p).is_ok_and(|m| m.len() >= 1_000_000))
        .collect();
    libro_por_restart_manager_en(pid, &candidatos)
}

/// El libro que tiene abierto el proceso de Sumatra, sin mirar su ventana:
/// primero su línea de comandos; si lo abrió desde su Inicio, el
/// Administrador de reinicio dice cuál de los libros del historial tiene
/// abierto (y si ve varios, ninguno al azar).
pub fn libro_del_proceso(pid: u32) -> Option<PathBuf> {
    libro_por_linea_de_comandos(pid).or_else(|| libro_por_restart_manager(pid))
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

fn es_archivo_lectura(ruta: &Path) -> bool {
    if pesado::medible(ruta) {
        return true;
    }
    let ext = ruta
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "pdf"
            | "djvu"
            | "xps"
            | "oxps"
            | "chm"
            | "cbz"
            | "cbr"
            | "cb7"
            | "cbt"
            | "md"
            | "markdown"
            | "txt"
            | "text"
            | "html"
            | "htm"
            | "xhtml"
    )
}

/// Argumentos que son un libro existente (se saltan el exe y opciones como
/// `-appdata <carpeta>`, que no es un archivo).
/// Flags de Sumatra que llevan un valor a continuación: su valor NO es un
/// libro aunque tenga extensión de libro (`-search "notas.txt"`, `-pwd`,
/// `-print-to`, `-page`, `-appdata`…).
fn es_flag_con_valor(flag: &str) -> bool {
    let f = flag.to_ascii_lowercase();
    matches!(
        f.as_str(),
        "-appdata" | "-page" | "-p" | "-nameddest" | "-named-dest" | "-view" | "-viewmode" | "-zoom"
            | "-scroll" | "-print-to" | "-print-settings" | "-search" | "-pwd" | "-l" | "-lang"
            | "-ui-lang" | "-bg-color" | "-appcolor"
    )
}

/// El libro en la línea de comandos de un proceso de Sumatra: el PRIMER
/// argumento posicional (no valor de un flag) que sea un archivo de lectura
/// absoluto existente. Gana el primero (antes sobrescribía con el último y
/// «Libro.pdf -search "notas.txt"» devolvía `notas.txt`). Una ruta relativa se
/// descarta en vez de resolverla contra el CWD del daemon (`C:\Windows\System32`).
fn libro_en_argumentos(linea: &str) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::CommandLineToArgvW;
    let ancho: Vec<u16> = linea.encode_utf16().chain(std::iter::once(0)).collect();
    let mut n = 0i32;
    let argv = unsafe { CommandLineToArgvW(windows::core::PCWSTR(ancho.as_ptr()), &mut n) };
    if argv.is_null() {
        return None;
    }
    let mut hallado = None;
    let mut i = 1usize;
    while i < n.max(0) as usize {
        let arg = unsafe { (*argv.add(i)).to_string() }.unwrap_or_default();
        if arg == "--" {
            i += 1;
            continue;
        }
        if arg.starts_with('-') {
            i += if es_flag_con_valor(&arg) { 2 } else { 1 };
            continue;
        }
        let p = PathBuf::from(&arg);
        if p.is_absolute() && es_archivo_lectura(&p) && p.is_file() {
            hallado = Some(p);
            break;
        }
        i += 1;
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
    let resultado = (|| {
        let mut buf = vec![0u8; 64 * 1024];
        for intento in 0..2 {
            let mut devuelto = 0u32;
            let st = unsafe { NtQueryInformationProcess(h, 60, buf.as_mut_ptr(), buf.len() as u32, &mut devuelto) };
            if st >= 0 {
                return Some(buf);
            }
            // STATUS_INFO_LENGTH_MISMATCH (0xC0000004) con longitud indicada:
            // una línea de comandos máxima (32767 u16) + cabecera pasa de 64 KiB.
            if intento == 0 && devuelto > buf.len() as u32 && devuelto <= 4 * 1024 * 1024 {
                buf.resize(devuelto as usize, 0);
                continue;
            }
            return None;
        }
        None
    })();
    unsafe {
        let _ = CloseHandle(h);
    }
    let buf = resultado?;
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
                const ERROR_MORE_DATA: u32 = 234;
                let mut info: Vec<InfoProceso> = (0..64).map(|_| std::mem::zeroed()).collect();
                for _ in 0..2 {
                    let (mut necesarios, mut n, mut motivos) = (0u32, info.len() as u32, 0u32);
                    let r = RmGetList(sesion, &mut necesarios, &mut n, info.as_mut_ptr(), &mut motivos);
                    if r == 0 {
                        let cap = (n as usize).min(info.len());
                        pids.extend(info.iter().take(cap).map(|i| i.pid));
                        break;
                    }
                    // Más de 64 procesos con el archivo abierto: redimensionar.
                    if r != ERROR_MORE_DATA || necesarios == 0 || necesarios as usize > 65_536 || info.len() as u32 == necesarios {
                        break;
                    }
                    info = (0..necesarios).map(|_| std::mem::zeroed()).collect();
                }
            }
            RmEndSession(sesion);
        }
        pids
    }
}

/// Ofrece cerrar una ventana de Sumatra que no responde. Lo lanza el vigía
/// del daemon como proceso aparte (`sumatra-libra.exe rescate <hwnd> <s>`).
/// ¿`sigue_ok()` se mantiene cierto de forma continua durante `duracion`?
/// Un instante bueno basta para engañarse (Sumatra da respiros mientras
/// maqueta); se consulta cada 50 ms y a la primera caída devuelve false.
fn responde_sin_cortes<F: FnMut() -> bool>(mut sigue_ok: F, duracion: std::time::Duration) -> bool {
    let inicio = std::time::Instant::now();
    while inicio.elapsed() < duracion {
        if !sigue_ok() {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    sigue_ok()
}

pub fn rescatar(hwnd_usize: usize, segundos_previos: u64) -> u8 {
    let hwnd = crate::arbol_sumatra::hw(hwnd_usize);
    if !viva(hwnd) || !colgada(hwnd) {
        return 0;
    }
    let pid = pid_de(hwnd);
    let titulo = crate::arbol_sumatra::titulo_de_ventana(hwnd).unwrap_or_default();
    // Misma identificación que para copiar: el título manda sobre la ruta
    // exacta del proceso (solo desambigua entre candidatas), y Restart
    // Manager respalda o desambigua si hace falta. Si se colgó antes de
    // poner el libro en el título («SumatraPDF» a secas), decide el proceso.
    let libro = libro_de_ventana(hwnd);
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
            resp_v.set(None);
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
    // Si Sumatra se cerró solo mientras el usuario leía el aviso, no hay nada
    // que terminar ni «recuperación» que valga: la alternativa elegida
    // (PDF/calibre) se abre igual. Por eso `ya_muerta` se mira primero.
    let ya_muerta = !viva(hwnd);
    let recuperada = !ya_muerta
        && !colgada(hwnd)
        && (respondiendo.get().is_some_and(|d| d.elapsed() >= RECUPERADA_CLIC)
            // También si el diálogo fue el MessageBox simple de respaldo (sin
            // timer: `respondiendo` siempre None) o han pasado unos ms desde
            // la última pasada del vigilante: comprobar ahora de forma continua.
            || responde_sin_cortes(|| viva(hwnd) && !colgada(hwnd), RECUPERADA_CLIC));
    if recuperada || (!ya_muerta && pid_de(hwnd) != pid) {
        crate::registro::registrar("vigía: Sumatra volvió a responder antes de cerrarlo; no hago nada");
        return 0;
    }
    if ya_muerta {
        if matches!(accion, ID_PDF | ID_CALIBRE) {
            crate::registro::registrar(&format!("vigía: Sumatra (pid {pid}) ya se había cerrado; abro la alternativa pedida"));
        } else {
            crate::registro::registrar(&format!("vigía: Sumatra (pid {pid}) ya se había cerrado; nada que hacer"));
        }
    } else {
        if let Err(e) = terminar(pid) {
            crate::registro::registrar(&format!("error: no pude cerrar Sumatra (pid {pid}): {e}"));
            avisar_fallo_de_apertura(
                "No pude cerrar Sumatra",
                &format!("{e}\n\nSumatra sigue abierta y sin responder; ciérrala desde el Administrador de tareas."),
            );
            return 1;
        }
        crate::registro::registrar(&format!("vigía: Sumatra (pid {pid}) cerrado a pedido del usuario"));
    }
    let elegido = alternativas.iter().find(|a| {
        matches!((a, accion), (Alternativa::Pdf(_), ID_PDF) | (Alternativa::Calibre(_), ID_CALIBRE))
    });
    // Recién aquí vale abrir la alternativa: `terminar` ya confirmó la
    // muerte del proceso (si no, ya habría salido con 1 arriba). Un fallo
    // al lanzar se avisa y se devuelve 1: nunca un «todo bien» falso.
    match (elegido, &libro) {
        (Some(Alternativa::Pdf(p)), _) => {
            if let Err(e) = relanzar_pdf(p) {
                avisar_fallo_de_apertura("No pude abrir el PDF", &e);
                return 1;
            }
        }
        (Some(Alternativa::Calibre(visor)), Some(l)) => {
            if let Err(e) = abrir_en_calibre(visor, l) {
                informar_error_calibre(&e);
                return 1;
            }
        }
        _ => {}
    }
    0
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn responde_sin_cortes_exige_continuidad() {
        assert!(responde_sin_cortes(|| true, std::time::Duration::from_millis(60)));
        assert!(!responde_sin_cortes(|| false, std::time::Duration::from_millis(60)));
        let inicio = std::time::Instant::now();
        assert!(
            !responde_sin_cortes(|| inicio.elapsed() < std::time::Duration::from_millis(40), std::time::Duration::from_millis(150)),
            "un respiro corto y volver a colgarse no cuenta como recuperación"
        );
    }

    #[test]
    fn libro_en_argumentos_primer_posicional_y_salta_flags_con_valor() {
        let dir = std::env::temp_dir().join(format!("libra-args-r3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let libro = dir.join("Libro.epub");
        let segundo = dir.join("Otro.epub");
        let notas = dir.join("notas.txt");
        std::fs::write(&libro, b"a").unwrap();
        std::fs::write(&segundo, b"b").unwrap();
        std::fs::write(&notas, b"c").unwrap();
        let linea = format!(
            r#""C:\Program Files\SumatraPDF\SumatraPDF.exe" -search "{}" "{}" "{}" -pwd x"#,
            notas.display(),
            libro.display(),
            segundo.display()
        );
        assert_eq!(libro_en_argumentos(&linea).as_deref(), Some(libro.as_path()), "gana el libro posicional, no -search ni el segundo");
        // Libro después de -search: el argumento de -search no se toma por libro.
        let linea2 = format!(r#""C:\SumatraPDF.exe" -search "{}" "{}" -page 3"#, notas.display(), libro.display());
        assert_eq!(libro_en_argumentos(&linea2).as_deref(), Some(libro.as_path()));
        // Ruta relativa: no se resuelve contra nuestro directorio de trabajo.
        assert_eq!(libro_en_argumentos(r#""C:\SumatraPDF.exe" "Libro.epub""#), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn libro_normal_no_pregunta() {
        let ruta = std::env::temp_dir().join(format!("libra-guardia-{}.txt", std::process::id()));
        std::fs::write(&ruta, b"hola").unwrap();
        assert_eq!(revisar(&ruta), Decision::Abrir(ruta.clone()));
        let _ = std::fs::remove_file(ruta);
    }

    #[test]
    fn linea_de_comandos_exacta_solo_desambigua_entre_candidatas_del_titulo() {
        let nuevo = PathBuf::from(r"D:\carpeta-a-linea13\Libro.epub");
        let viejo = PathBuf::from(r"D:\carpeta-b-linea13\Libro.epub");
        let otro = PathBuf::from(r"D:\carpeta-c-linea13\Otro.epub");
        // Exacta entre homónimos del título: gana la exacta.
        assert_eq!(
            elegir_libro(Some(&viejo), &[nuevo.clone(), viejo.clone()], None, Some("Libro.epub")).as_deref(),
            Some(viejo.as_path())
        );
        assert!(crate::entorno::nota_homonimos(&viejo).contains("hay 2 libros"));
        // Una única candidata distinta del título gana sobre una exacta discrepante: la línea de
        // comandos es por proceso (-reuse-instance, otra pestaña) y puede nombrar otro libro.
        assert_eq!(
            elegir_libro(Some(&otro), std::slice::from_ref(&nuevo), None, Some("Libro.epub")).as_deref(),
            Some(nuevo.as_path())
        );
        // Homónimo exacto (mismo nombre que el título) FUERA de las
        // candidatas: la línea de comandos es por proceso, así que sin
        // Restart Manager no se elige; si RM señala la exacta o una
        // candidata, manda esa.
        let exacta_b = PathBuf::from(r"D:\carpeta-b-linea13\Libro.epub");
        assert_eq!(
            elegir_libro(Some(&exacta_b), std::slice::from_ref(&nuevo), Some(&exacta_b), Some("Libro.epub")).as_deref(),
            Some(exacta_b.as_path())
        );
        assert!(crate::entorno::nota_homonimos(&exacta_b).contains("hay 2 libros"));
        assert_eq!(
            elegir_libro(Some(&exacta_b), std::slice::from_ref(&nuevo), Some(&nuevo), Some("Libro.epub")).as_deref(),
            Some(nuevo.as_path())
        );
        assert_eq!(elegir_libro(Some(&exacta_b), std::slice::from_ref(&nuevo), None, Some("Libro.epub")), None);
        // Con varias candidatas y la exacta homónima fuera de ellas: si
        // Restart Manager la señala, gana; si no, no se elige ninguna.
        let tercero = PathBuf::from(r"D:\carpeta-d-linea13\Libro.epub");
        let candidatas = [nuevo.clone(), viejo.clone()];
        assert_eq!(
            elegir_libro(Some(&tercero), &candidatas, Some(&tercero), Some("Libro.epub")).as_deref(),
            Some(tercero.as_path())
        );
        assert_eq!(elegir_libro(Some(&tercero), &candidatas, None, Some("Libro.epub")), None);
        // Sin candidatas y con el nombre del título coincidiendo con la exacta: vale la exacta.
        assert_eq!(
            elegir_libro(Some(&viejo), &[], None, Some("Libro.epub")).as_deref(),
            Some(viejo.as_path())
        );
        // Sin nombre en el título (se colgó antes de poner el libro): la exacta rescata.
        assert_eq!(elegir_libro(Some(&viejo), &[], None, None).as_deref(), Some(viejo.as_path()));
    }

    #[test]
    fn exacta_discrepante_sin_candidata_que_coincida_no_elige_ninguno() {
        let otro = PathBuf::from(r"D:\carpeta-c-linea13\Otro.epub");
        // Sin candidatas y el título nombra otro archivo: la exacta no manda; no se elige ninguno.
        assert_eq!(elegir_libro(Some(&otro), &[], None, Some("Libro.epub")), None);
    }

    #[test]
    fn titulo_unico_se_conserva_y_restart_manager_es_respaldo() {
        let nuevo = PathBuf::from(r"D:\carpeta-a-13\Libro.epub");
        let viejo = PathBuf::from(r"D:\carpeta-b-13\Libro.epub");
        // Coincidencia única por título: se conserva (el respaldo no la pisa).
        assert_eq!(
            elegir_libro(None, std::slice::from_ref(&nuevo), Some(&viejo), Some("Libro.epub")).as_deref(),
            Some(nuevo.as_path())
        );
        // Sin título: Restart Manager como respaldo.
        assert_eq!(elegir_libro(None, &[], Some(&viejo), None).as_deref(), Some(viejo.as_path()));
        assert_eq!(elegir_libro(None, &[], None, None), None);
    }

    #[test]
    fn titulo_ambiguo_solo_lo_desambigua_el_proceso() {
        let nuevo = PathBuf::from(r"D:\carpeta-a-amb13\Libro.epub");
        let viejo = PathBuf::from(r"D:\carpeta-b-amb13\Libro.epub");
        let fuera = PathBuf::from(r"D:\carpeta-c-amb13\Libro.epub");
        let titulos = [nuevo.clone(), viejo.clone()];
        // Sin evidencia del proceso: ninguna al azar.
        assert_eq!(elegir_libro(None, &titulos, None, Some("Libro.epub")), None);
        // Restart Manager señala una de las candidatas: esa.
        assert_eq!(
            elegir_libro(None, &titulos, Some(&viejo), Some("Libro.epub")).as_deref(),
            Some(viejo.as_path())
        );
        assert!(crate::entorno::nota_homonimos(&viejo).contains("hay 2 libros"));
        // Restart Manager señala otra ruta: no desambigua este título.
        assert_eq!(elegir_libro(None, &titulos, Some(&fuera), Some("Libro.epub")), None);
    }

    #[test]
    fn restart_manager_con_varios_usados_no_elige() {
        let a = PathBuf::from(r"D:\carpeta-a-13\Libro.epub");
        let b = PathBuf::from(r"D:\carpeta-b-13\Libro.epub");
        assert_eq!(elegir_unico(std::slice::from_ref(&a)).as_deref(), Some(a.as_path()));
        assert_eq!(elegir_unico(&[a.clone(), a.clone()]).as_deref(), Some(a.as_path()));
        assert_eq!(elegir_unico(&[a, b]), None);
        assert_eq!(elegir_unico(&[]), None);
    }

    #[test]
    fn visor_inexistente_devuelve_error_sin_afirmar_la_apertura() {
        let visor = PathBuf::from(r"D:\sumatra-libra-no-existe\visor-calibre-inexistente.exe");
        let libro = PathBuf::from(r"D:\libros\prueba-15.epub");
        let error = abrir_en_calibre(&visor, &libro)
            .expect_err("un visor que no existe debe dar error, no éxito");
        assert!(error.contains("calibre"), "el error debe nombrar a calibre: {error}");
        let texto = texto_error_calibre(&error);
        assert!(texto.contains("No pude abrir"), "el aviso debe decir que falló: {texto}");
        assert!(
            !texto.contains("abierto en calibre"),
            "el aviso no debe afirmar que se abrió en calibre: {texto}"
        );
    }

    #[test]
    fn terminar_deja_al_hijo_en_no_ejecutandose() {
        use std::os::windows::process::CommandExt;
        // Auxiliar inofensivo («ping» largo): nada que ver con Sumatra.
        let mut hijo = std::process::Command::new("ping")
            .args(["-n", "120", "127.0.0.1"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .expect("el ping auxiliar debe arrancar");
        let pid = hijo.id();
        assert!(
            hijo.try_wait().unwrap().is_none(),
            "el auxiliar debe estar vivo antes de terminarlo"
        );
        terminar(pid).expect("terminar al auxiliar debe confirmar su muerte");
        // Al volver de terminar, el proceso ya no se ejecuta: recién ahí
        // sería seguro relanzar otra cosa en su lugar.
        if !matches!(hijo.try_wait(), Ok(Some(_))) {
            let _ = hijo.kill();
            let _ = hijo.wait();
            panic!("terminar volvió y el auxiliar seguía ejecutándose");
        }
        let _ = hijo.wait();
    }

    #[test]
    fn terminar_pid_invalido_es_error() {
        assert!(terminar(0).is_err(), "un pid inválido no puede darse por terminado");
    }

    #[test]
    fn relanzar_pdf_con_exe_inexistente_es_error() {
        let exe = PathBuf::from(r"D:\sumatra-libra-no-existe\sumatra-libra-inexistente.exe");
        let pdf = PathBuf::from(r"D:\libros\prueba-15.pdf");
        let error = relanzar_pdf_en(&exe, &pdf)
            .expect_err("relanzar con un exe inexistente debe propagar el error");
        assert!(error.contains("PDF"), "el error debe nombrar al PDF: {error}");
        assert!(error.contains("prueba-15.pdf"), "el error debe nombrar el archivo: {error}");
    }

    #[test]
    fn libro_en_argumentos_reconoce_pdf_md_html_y_salta_appdata() {
        let dir = std::env::temp_dir().join(format!("libra-args-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["pdf", "md", "html"] {
            let libro = dir.join(format!("muestra.{ext}"));
            std::fs::write(&libro, b"contenido").unwrap();
            let linea = format!(
                "\"C:\\Program Files\\SumatraPDF\\SumatraPDF.exe\" -appdata \"{}\" \"{}\"",
                dir.display(),
                libro.display()
            );
            assert_eq!(libro_en_argumentos(&linea).as_deref(), Some(libro.as_path()), "ext={ext}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
