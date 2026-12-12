#![windows_subsystem = "windows"]
//! Sumatra Libra: binario único silencioso. Sin subcomando abre Sumatra;
//! con subcomando de consola adjunta la consola del padre para responder
//! (verificar/reparar/tema) sin flashes en el uso GUI.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sumatra_libra::entorno;
use sumatra_libra::extractores::{self, OpcionesExtraccion};
use sumatra_libra::{
    guardia, instalador, pesado, portapapeles, recientes, registro, selector, temas, win32_focus, win32_hooks,
};

const USO: &str = "Sumatra Libra (sumatra-libra.exe)\n\
\n\
  (sin argumentos)   abre SumatraPDF instalado y asegura el daemon\n\
  daemon             demonio residente (bandeja, clic derecho, Ctrl+Alt+C/T/D)\n\
  lanzar [archivo]   abre Sumatra con el perfil verificado\n\
  copiar-capitulo    elige un capítulo y lo copia (selector)\n\
  copiar-indice      copia solo los títulos del índice\n\
  tema default|papel|noche|ciclar [--scrollbars=overlay] [--seleccion]\n\
                     default = tu perfil capturado tal cual; papel (Light Warm)\n\
                     y noche (Dark) son opcionales; Ctrl+Alt+D cicla en caliente\n\
  tema guardar-default  recaptura tu perfil actual como default (manual)\n\
  recientes          selector rápido de lecturas recientes\n\
  revisar <libro>    antes de abrirlo: si es demasiado grande para Sumatra,\n\
                     pregunta qué hacer. Sale 0 = ábrelo, 3 = abre la ruta que\n\
                     imprime (el PDF elegido), 1 = ya resuelto o cancelado\n\
  peso <libro>       cuánto texto tiene y si Sumatra lo aguantaría\n\
  libro-de-proceso <pid>  qué libro tiene abierto ese Sumatra\n\
  rescate <hwnd> [s] ofrece cerrar una ventana de Sumatra colgada (la usa el vigía)\n\
  instalar           clon verde + accesos directos + programa aparte en Windows\n\
  registrar          solo registra «Sumatra Libra» en «Abrir con» (HKCU)\n\
  asegurar           relanza el daemon si no está vivo (lo usa la tarea vigía)\n\
  clon               crea SumatraLibra.exe (copia del instalado con icono verde)\n\
  verificar          diagnostica la máquina real (OK/FALLO por ítem)\n\
  reparar            corrige lo que verificar encuentre mal\n";

#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(proceso: u32) -> i32;
    fn CreateFileA(
        nombre: *const u8,
        acceso: u32,
        compartir: u32,
        seguridad: *mut core::ffi::c_void,
        creacion: u32,
        flags: u32,
        plantilla: *mut core::ffi::c_void,
    ) -> *mut core::ffi::c_void;
    fn SetStdHandle(cual: u32, mango: *mut core::ffi::c_void) -> i32;
    fn GetStdHandle(cual: u32) -> *mut core::ffi::c_void;
}

fn adjuntar_consola() {
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
        // Un proceso GUI nace sin handles estándar válidos: tras adjuntar,
        // std seguiría escribiendo a un handle nulo. Se reabre CONOUT$ SOLO
        // si el handle actual no sirve (si viene redirigido a un archivo,
        // se respeta tal cual).
        let generico_escribir: u32 = 0x4000_0000;
        let compartir_lectura_escritura: u32 = 0x3;
        let abrir_existente: u32 = 3;
        for cual in [0xFFFF_FFF5u32, 0xFFFF_FFF4u32] {
            // STD_OUTPUT_HANDLE = -11, STD_ERROR_HANDLE = -12 (como u32).
            let actual = GetStdHandle(cual);
            if !actual.is_null() && actual as isize != -1 {
                continue;
            }
            let mango = CreateFileA(
                b"CONOUT$\0".as_ptr(),
                generico_escribir,
                compartir_lectura_escritura,
                std::ptr::null_mut(),
                abrir_existente,
                0,
                std::ptr::null_mut(),
            );
            if !mango.is_null() && mango as isize != -1 {
                SetStdHandle(cual, mango);
            }
        }
    }
}

fn anchos(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Equivalente al MessageBoxTimeout del kit Python (aviso que se cierra solo).
/// FFI directo: el crate `windows` 0.101 ya no lo expone.
fn avisar(mensaje: &str, titulo: &str) {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxTimeoutW(
            hwnd: *mut core::ffi::c_void,
            texto: *const u16,
            titulo: *const u16,
            tipo: u32,
            lenguaje: u16,
            milisegundos: u32,
        ) -> i32;
    }
    registro::registrar(&format!("aviso: {mensaje}"));
    let texto = anchos(mensaje);
    let titulo_w = anchos(titulo);
    const MB_OK: u32 = 0;
    const MB_ICONINFORMATION: u32 = 0x40;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;
    unsafe {
        MessageBoxTimeoutW(
            std::ptr::null_mut(),
            texto.as_ptr(),
            titulo_w.as_ptr(),
            MB_OK | MB_SETFOREGROUND | MB_ICONINFORMATION,
            0,
            2500,
        );
    }
}

fn entregar(texto: &str, ruta: &Path, titulo: &str) -> bool {
    let limpio = sumatra_libra::limpieza::limpiar_texto(texto);
    match portapapeles::copiar(&limpio) {
        Ok(()) => {
            avisar(
                &format!(
                    "Copiado «{titulo}»\n{} caracteres · {}{}",
                    limpio.chars().count(),
                    ruta.display(),
                    entorno::nota_homonimos(ruta)
                ),
                "Sumatra Libra",
            );
            true
        }
        Err(e) => {
            avisar(&format!("No se pudo copiar al portapapeles:\n{e}"), "Sumatra Libra");
            false
        }
    }
}

fn asegurar_ruta(args: &[String], posicion: usize) -> Option<PathBuf> {
    args.get(posicion)
        .filter(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

fn resolver_libro(args: &[String], posicion: usize) -> Option<PathBuf> {
    asegurar_ruta(args, posicion).or_else(win32_focus::libro_actual)
}

fn comando_ayuda() -> &'static str {
    USO
}

fn cmd_lanzar(args: &[String]) -> u8 {
    // AppUserModelID dedicado: el proceso y, sobre todo, los accesos directos.
    let app_id = anchos(instalador::APP_USER_MODEL_ID);
    unsafe {
        #[link(name = "shell32")]
        extern "system" {
            fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
        }
        SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr());
    }
    win32_hooks::asegurar_daemon();
    // Prefiere el clon SumatraLibra.exe (icono verde embebido, mismo perfil);
    // sin clon, el instalado de Program Files (el daemon lo pinta con WM_SETICON).
    let Some(exe) = entorno::sumatra_para_leer() else {
        avisar("No encuentro SumatraPDF instalado.\nInstálalo o define SUMATRA_EXE con su ruta.", "Sumatra Libra");
        return 1;
    };
    // El clon sin -appdata crearía un perfil portátil propio junto al exe;
    // con -appdata usa el perfil instalado compartido (verificado).
    let mut argumentos: Vec<std::ffi::OsString> = Vec::new();
    if exe.file_name().map(|n| n == "SumatraLibra.exe").unwrap_or(false) {
        argumentos.push("-appdata".into());
        argumentos.push(entorno::dir_ajustes_instalado().into_os_string());
    }
    match asegurar_ruta(args, 1) {
        Some(archivo) => match guardia::revisar(&archivo) {
            guardia::Decision::Abrir(elegido) => {
                pesado::anotar_lanzado(&elegido);
                argumentos.push(elegido.into_os_string());
            }
            guardia::Decision::Nada => return 0,
        },
        None => {
            if let Some(pedido) = args.get(1) {
                avisar(&format!("No encuentro el libro:\n{pedido}"), "Sumatra Libra");
                return 1;
            }
        }
    }
    match entorno::lanzar_suelto(&exe, &argumentos) {
        Ok(_) => 0,
        Err(e) => {
            avisar(&format!("No pude abrir SumatraPDF:\n{e}"), "Sumatra Libra");
            1
        }
    }
}

fn cmd_copiar_capitulo(args: &[String]) -> u8 {
    let Some(ruta) = resolver_libro(args, 1) else {
        avisar("No he podido saber qué libro tienes abierto en Sumatra.\nAbre el libro y vuelve a pulsar Ctrl+Alt+C.", "Sumatra Libra");
        return 1;
    };
    let entradas = match extractores::entradas_de(&ruta) {
        Ok(e) => e,
        Err(e) => {
            avisar(&format!("No se pudo leer el índice de «{}»:\n{e}", ruta.display()), "Sumatra Libra");
            return 1;
        }
    };
    if entradas.is_empty() {
        avisar(&format!("«{}» no trae índice de capítulos.", ruta.display()), "Sumatra Libra");
        return 1;
    }
    let items: Vec<String> = entradas
        .iter()
        .map(|e| format!("{}{}", "  ".repeat(e.nivel as usize), e.titulo))
        .collect();
    let nombre = ruta.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(indice) = selector::elegir(&format!("Copiar capítulo — {nombre}"), &items) else {
        return 0; // Esc: sin copia, sin aviso (como el kit Python)
    };
    let opciones = OpcionesExtraccion::default();
    match extractores::texto_capitulo(&ruta, &entradas, indice, &opciones) {
        Ok(texto) if !texto.trim().is_empty() && texto.trim() != entradas[indice].titulo.trim() => {
            if entregar(&texto, &ruta, &entradas[indice].titulo) { 0 } else { 1 }
        }
        Ok(_) => {
            avisar(&format!("«{}» no trae texto legible.\nSu entrada del índice no apunta a contenido copiable.", entradas[indice].titulo), "Sumatra Libra");
            1
        }
        Err(e) => {
            avisar(&format!("No se pudo leer el capítulo de «{}»:\n{e}", ruta.display()), "Sumatra Libra");
            1
        }
    }
}

fn cmd_copiar_indice(args: &[String]) -> u8 {
    let Some(ruta) = resolver_libro(args, 1) else {
        avisar("No he podido saber qué libro tienes abierto en Sumatra.\nAbre el libro y vuelve a pulsar Ctrl+Alt+T.", "Sumatra Libra");
        return 1;
    };
    let entradas = match extractores::entradas_de(&ruta) {
        Ok(e) => e,
        Err(e) => {
            avisar(&format!("No se pudo leer el índice de «{}»:\n{e}", ruta.display()), "Sumatra Libra");
            return 1;
        }
    };
    let texto = extractores::a_texto(&entradas);
    if texto.is_empty() {
        avisar(&format!("«{}» no trae índice de capítulos.", ruta.display()), "Sumatra Libra");
        return 1;
    }
    match portapapeles::copiar(&texto) {
        Ok(()) => {
            let n = texto.lines().count();
            avisar(&format!("Índice copiado: {n} entradas\n{}", ruta.display()), "Sumatra Libra");
            0
        }
        Err(e) => {
            avisar(&format!("No se pudo copiar al portapapeles:\n{e}"), "Sumatra Libra");
            1
        }
    }
}

fn ruta_ajustes() -> PathBuf {
    entorno::sumatra_ajustes(entorno::sumatra_instalado().as_deref())
}

fn cmd_tema(args: &[String]) -> u8 {
    let ruta = ruta_ajustes();
    // Flags de ergonomía (solo si el usuario los pide): --scrollbars=valor, --seleccion
    let mut opts = temas::OpcionesTema::default();
    let mut pedido: Option<&str> = None;
    let mut i = 1;
    while i < args.len() {
        let a = args[i].as_str();
        if let Some(v) = a.strip_prefix("--scrollbars=") {
            opts.scrollbars = Some(v.to_string());
        } else if a == "--scrollbars" {
            match args.get(i + 1) {
                Some(v) => {
                    opts.scrollbars = Some(v.clone());
                    i += 1;
                }
                None => {
                    println!("--scrollbars necesita un valor (overlay|windows|smart)");
                    return 2;
                }
            }
        } else if a == "--seleccion" || a == "--seleccion-alfa" {
            opts.seleccion = true;
        } else if pedido.is_none() && !a.starts_with('-') {
            pedido = Some(a);
        } else {
            println!("Argumento no reconocido: «{a}» (uso: tema [default|papel|noche|ciclar] [--scrollbars=overlay] [--seleccion])");
            return 2;
        }
        i += 1;
    }
    if pedido == Some("guardar-default") {
        return match temas::guardar_default(&ruta) {
            Ok(destino) => {
                println!("Perfil default guardado en {} (captura manual del ajustes actual)", destino.display());
                0
            }
            Err(e) => {
                println!("No pude guardar el perfil default: {e}");
                2
            }
        };
    }
    let resultado = match pedido {
        Some("default") => temas::aplicar_en(&ruta, temas::TemaKind::Default, &opts),
        Some("papel") => temas::aplicar_en(&ruta, temas::TemaKind::Papel, &opts),
        Some("noche") => temas::aplicar_en(&ruta, temas::TemaKind::Noche, &opts),
        Some("ciclar") | None => temas::ciclar_en(&ruta, &opts),
        Some(otro) => {
            println!("Tema no reconocido: «{otro}» (default|papel|noche|ciclar|guardar-default)");
            return 2;
        }
    };
    match resultado {
        Ok(kind) => {
            println!("Tema Sumatra Libra: {} — aplicado en caliente a {}", kind.descripcion(), ruta.display());
            0
        }
        Err(e) => {
            println!("No pude aplicar el tema: {e}");
            2
        }
    }
}

fn cmd_recientes() -> u8 {
    let lista = recientes::recientes(None);
    if lista.is_empty() {
        avisar("Todavía no hay lecturas recientes en el historial de Sumatra ni de calibre.", "Sumatra Libra");
        return 1;
    }
    let items: Vec<String> = lista.iter().map(recientes::etiqueta).collect();
    let Some(indice) = selector::elegir("Lecturas recientes — Sumatra Libra", &items) else {
        return 0;
    };
    let Some(exe) = entorno::sumatra_para_leer() else {
        avisar("No encuentro SumatraPDF instalado.", "Sumatra Libra");
        return 1;
    };
    win32_hooks::asegurar_daemon();
    let mut argumentos: Vec<std::ffi::OsString> = Vec::new();
    if exe.file_name().map(|n| n == "SumatraLibra.exe").unwrap_or(false) {
        argumentos.push("-appdata".into());
        argumentos.push(entorno::dir_ajustes_instalado().into_os_string());
    }
    match guardia::revisar(&lista[indice].ruta) {
        guardia::Decision::Abrir(elegido) => {
            pesado::anotar_lanzado(&elegido);
            argumentos.push(elegido.into_os_string());
        }
        guardia::Decision::Nada => return 0,
    }
    match entorno::lanzar_suelto(&exe, &argumentos) {
        Ok(_) => 0,
        Err(e) => {
            avisar(&format!("No pude abrir el libro:\n{e}"), "Sumatra Libra");
            1
        }
    }
}

/// Para quien abre libros por su cuenta (la ventana de Lecturas recientes):
/// el código de salida dice qué hacer y, con 3, la ruta va por stdout.
fn cmd_revisar(args: &[String]) -> u8 {
    let Some(ruta) = asegurar_ruta(args, 1) else {
        return 0; // sin libro que revisar: que siga como siempre
    };
    match guardia::revisar(&ruta) {
        guardia::Decision::Abrir(elegido) if elegido == ruta => 0,
        guardia::Decision::Abrir(otro) => {
            use std::io::Write;
            let mut salida = std::io::stdout();
            let _ = writeln!(salida, "{}", otro.display());
            let _ = salida.flush();
            3
        }
        guardia::Decision::Nada => 1,
    }
}

fn cmd_peso(args: &[String]) -> u8 {
    let Some(ruta) = asegurar_ruta(args, 1) else {
        println!("uso: peso <libro>");
        return 2;
    };
    let libre = pesado::ram_libre();
    match pesado::medir(&ruta) {
        Some(p) => {
            let veredicto = if pesado::es_pesado(&p, libre) { "PESADO: se avisa antes de abrirlo" } else { "normal" };
            println!("{}\n{}\n{veredicto}", ruta.display(), pesado::describir(&p, libre));
            0
        }
        None => {
            println!("{}\nno es un formato que Sumatra maquete entero (PDF, DjVu, cómics…): normal", ruta.display());
            0
        }
    }
}

/// Diagnóstico del vigía: qué libro tiene abierto un proceso de Sumatra.
fn cmd_libro_de_proceso(args: &[String]) -> u8 {
    let Some(pid) = args.get(1).and_then(|a| a.parse::<u32>().ok()) else {
        println!("uso: libro-de-proceso <pid>");
        return 2;
    };
    let t = std::time::Instant::now();
    match guardia::libro_del_proceso(pid) {
        Some(l) => {
            println!("{} ({} ms)", l.display(), t.elapsed().as_millis());
            0
        }
        None => {
            println!("ninguno reconocido ({} ms)", t.elapsed().as_millis());
            1
        }
    }
}

fn cmd_clon() -> u8 {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()))
        .unwrap_or_default();
    match instalador::crear_clon(&dir) {
        Ok(ruta) => {
            println!("Clon creado con icono verde embebido: {}", ruta.display());
            println!("El original de Program Files no se tocó; el clon lee el mismo perfil.");
            0
        }
        Err(e) => {
            println!("No pude crear el clon: {e}");
            1
        }
    }
}

fn cmd_instalar() -> u8 {
    let exe = std::env::current_exe().unwrap_or_default();
    let carpetas = instalador::carpetas_usuario();
    let mut todo_ok = true;
    for (nombre, resultado) in instalador::instalar(&exe, &carpetas) {
        match resultado {
            Ok(()) => println!("OK   {nombre}"),
            Err(e) => {
                println!("FALLO {nombre} — {e}");
                todo_ok = false;
            }
        }
    }
    match instalador::registrar_programa(&exe) {
        Ok(()) => println!("OK   Programa aparte «Sumatra Libra» en «Abrir con»"),
        Err(e) => {
            println!("FALLO Programa aparte — {e}");
            todo_ok = false;
        }
    }
    match instalador::registrar_vigia(&exe) {
        Ok(()) => println!("OK   Tarea «{}» (relanza el daemon si muere)", instalador::TAREA_VIGIA),
        Err(e) => {
            println!("FALLO Tarea vigía — {e}");
            todo_ok = false;
        }
    }
    if todo_ok { 0 } else { 1 }
}

fn cmd_registrar() -> u8 {
    let exe = std::env::current_exe().unwrap_or_default();
    match instalador::registrar_programa(&exe) {
        Ok(()) => {
            println!("OK   «Sumatra Libra» registrado como programa aparte (Abrir con / Aplicaciones predeterminadas)");
            0
        }
        Err(e) => {
            println!("FALLO {e}");
            1
        }
    }
}

fn imprimir_verificar(chequeos: &[instalador::Chequeo]) -> bool {
    let mut todo_ok = true;
    for c in chequeos {
        if c.ok {
            println!("OK    {} — {}", c.nombre, c.detalle);
        } else {
            println!("FALLO {} — {}", c.nombre, c.detalle);
            todo_ok = false;
        }
    }
    todo_ok
}

fn cmd_verificar() -> u8 {
    let exe = std::env::current_exe().unwrap_or_default();
    let chequeos = instalador::verificar_real(&exe);
    if imprimir_verificar(&chequeos) { 0 } else { 1 }
}

fn cmd_reparar() -> u8 {
    let exe = std::env::current_exe().unwrap_or_default();
    let carpetas = instalador::carpetas_usuario();
    for (nombre, resultado) in instalador::reparar(&exe, &carpetas) {
        match resultado {
            Ok(()) => println!("OK   {nombre}"),
            Err(e) => println!("FALLO {nombre} — {e}"),
        }
    }
    match instalador::registrar_programa(&exe) {
        Ok(()) => println!("OK   Programa aparte «Sumatra Libra» en «Abrir con»"),
        Err(e) => println!("FALLO Programa aparte — {e}"),
    }
    match instalador::registrar_vigia(&exe) {
        Ok(()) => println!("OK   Tarea «{}»", instalador::TAREA_VIGIA),
        Err(e) => println!("FALLO Tarea vigía — {e}"),
    }
    println!("--- verificar (tras reparar) ---");
    let chequeos = instalador::verificar_real(&exe);
    if imprimir_verificar(&chequeos) { 0 } else { 1 }
}

fn normalizar(cmd: &str) -> &str {
    match cmd {
        "--verificar" => "verificar",
        "--reparar" => "reparar",
        "--tema" => "tema",
        "--instalar" => "instalar",
        "--daemon" => "daemon",
        "--lanzar" => "lanzar",
        otro => otro,
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let primero = args.first().map(|s| normalizar(s)).unwrap_or("");
    let es_consola = matches!(
        primero,
        "verificar" | "reparar" | "tema" | "instalar" | "registrar" | "clon" | "peso" | "libro-de-proceso" | "ayuda" | "--help" | "-h"
    );
    if es_consola {
        adjuntar_consola();
    }
    let codigo: u8 = match primero {
        "daemon" => win32_hooks::daemon() as u8,
        "lanzar" => cmd_lanzar(&args),
        "copiar-capitulo" => cmd_copiar_capitulo(&args),
        "copiar-indice" => cmd_copiar_indice(&args),
        "tema" => cmd_tema(&args),
        "recientes" => cmd_recientes(),
        "revisar" => cmd_revisar(&args),
        "peso" => cmd_peso(&args),
        "libro-de-proceso" => cmd_libro_de_proceso(&args),
        "rescate" => {
            let hwnd = args.get(1).and_then(|a| a.parse::<usize>().ok()).unwrap_or(0);
            let segundos = args.get(2).and_then(|a| a.parse::<u64>().ok()).unwrap_or(0);
            if hwnd == 0 { 2 } else { guardia::rescatar(hwnd, segundos) }
        }
        "instalar" => cmd_instalar(),
        "clon" => cmd_clon(),
        "registrar" => cmd_registrar(),
        "asegurar" => {
            if win32_hooks::daemon_vivo() && win32_hooks::terminar_si_colgado() {
                registro::registrar("vigía: el daemon no respondía; lo cerré");
            }
            if !win32_hooks::daemon_vivo() {
                registro::registrar("vigía: no había daemon; lo relanzo");
                win32_hooks::asegurar_daemon();
            }
            0
        }
        "verificar" => cmd_verificar(),
        "reparar" => cmd_reparar(),
        "ayuda" | "--help" | "-h" => {
            print!("{}", comando_ayuda());
            0
        }
        "" => cmd_lanzar(&args),
        otro => {
            adjuntar_consola();
            println!("Comando no reconocido: «{otro}»\n\n{}", USO);
            2
        }
    };
    ExitCode::from(codigo)
}
