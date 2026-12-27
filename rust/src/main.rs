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
  (sin argumentos)   abre SumatraPDF instalado y activa el asistente bajo demanda\n\
  daemon [--residente]
                     asistente en segundo plano (por defecto se cierra solo al cerrar\n\
                     Sumatra; --residente lo mantiene fijo hasta «Salir»)\n\
  lanzar [archivo]   abre Sumatra con el perfil verificado\n\
  copiar-capitulo [libro] [capitulo]
                     elige un capítulo y lo copia (selector); con el número
                     1-based copia ese capítulo sin ventana\n\
  copiar-indice      copia solo los títulos del índice\n\
  tema default|papel|noche|alternar|ciclar [--scrollbars=overlay] [--seleccion]\n\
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
  instalar           clon verde + accesos directos + programa aparte (sin daemon 24/7)\n\
  registrar          solo registra «Sumatra Libra» en «Abrir con» (HKCU)\n\
  asegurar           asegura el asistente solo si hay alguna ventana de Sumatra abierta\n\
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
                c"CONOUT$".as_ptr().cast::<u8>(),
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

/// El libro sobre el que operar. Con argumento de ruta explícito: ese archivo
/// si existe, o error con el argumento tal cual si no es un archivo (nunca se
/// cae en silencio al libro abierto en Sumatra: copiaría otro libro). Sin
/// argumento de ruta (nada, o una bandera), el libro abierto ahora.
fn resolver_libro(args: &[String], posicion: usize) -> Result<Option<PathBuf>, String> {
    resolver_con_respaldo(args, posicion, win32_focus::libro_actual)
}

fn resolver_con_respaldo<F: FnOnce() -> Option<PathBuf>>(
    args: &[String],
    posicion: usize,
    respaldo: F,
) -> Result<Option<PathBuf>, String> {
    match args.get(posicion) {
        Some(pedido) if !pedido.starts_with('-') => {
            let ruta = PathBuf::from(pedido);
            if ruta.is_file() {
                Ok(Some(ruta))
            } else {
                Err(pedido.clone())
            }
        }
        _ => Ok(respaldo()),
    }
}

fn comando_ayuda() -> &'static str {
    USO
}

/// Parsea `copiar-capitulo [libro] [capitulo]` en estricto posicional: el
/// primer token es siempre la ruta pedida (None si se omite = el libro
/// abierto en Sumatra; un «2» solitario es ruta, no capítulo) y el segundo,
/// SIN filtrar guiones, el capítulo 1-based validado aquí: `-1`, `--2`, `0`,
/// texto o desbordamiento son error (mensaje listo para avisar), nunca el
/// flujo con selector. Un tercer token también es error de uso.
fn parsear_copiar_capitulo(args: &[String]) -> Result<(Option<String>, Option<usize>), String> {
    match (args.get(1).map(|s| s.as_str()), args.get(2).map(|s| s.as_str())) {
        (None, None) => Ok((None, None)),
        (Some(libro), None) => Ok((Some(libro.to_string()), None)),
        (Some(libro), Some(capitulo)) if args.get(3).is_none() => {
            Ok((Some(libro.to_string()), Some(numero_capitulo(capitulo)?)))
        }
        _ => Err("Uso: copiar-capitulo [libro] [capitulo] (capitulo = número 1-based según el índice).".to_string()),
    }
}

fn numero_capitulo(token: &str) -> Result<usize, String> {
    token
        .parse::<usize>()
        .ok()
        .filter(|&n| n >= 1)
        .ok_or_else(|| format!("«{token}» no es un número de capítulo válido (1-based, según el índice)."))
}

/// Texto (con el título antepuesto por el extractor) del capítulo `n`
/// 1-based del índice de `ruta`: el núcleo de `copiar-capitulo … N`, sin
/// ventana ni portapapeles. Error = mensaje listo para avisar.
fn texto_capitulo_n(ruta: &Path, n: usize) -> Result<String, String> {
    if n == 0 {
        return Err("El número de capítulo es 1-based: el 0 no existe.".to_string());
    }
    let entradas = extractores::entradas_de(ruta)
        .map_err(|e| format!("No se pudo leer el índice de «{}»:\n{e}", ruta.display()))?;
    if n > entradas.len() {
        return Err(format!(
            "«{}» tiene {} entrada(s) en su índice: no hay capítulo {n}.",
            ruta.display(),
            entradas.len()
        ));
    }
    extractores::texto_capitulo(ruta, &entradas, n - 1, &OpcionesExtraccion::default())
        .map_err(|e| format!("No se pudo leer el capítulo {n} de «{}»:\n{e}", ruta.display()))
}

/// `-page N` tras el libro (lo usa «Lecturas recientes» con lo leído en
/// calibre): se pasa a Sumatra solo si N es un número de página válido.
fn pagina_pedida(args: &[String]) -> Vec<std::ffi::OsString> {
    let n = args
        .iter()
        .position(|a| a == "-page")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|&n| n >= 1);
    n.map(|n| vec!["-page".into(), n.to_string().into()]).unwrap_or_default()
}

/// Valor válido para `Scrollbars` en Sumatra 3.7 (el mismo que documenta la ayuda).
fn valor_scrollbars_valido(v: &str) -> bool {
    matches!(v.to_ascii_lowercase().as_str(), "overlay" | "windows" | "smart")
}

/// Ruta del libro de `lanzar [archivo]` buscando el primer posicional de
/// `args[1..]` y saltando flags y los valores de `-page`. Antes miraba solo
/// `args[1]`: `lanzar -page 12 libro.epub` decía «No encuentro el libro: -page».
/// `Ok(None)` = ningún posicional (abre Sumatra normal); `Err(tok)` = el
/// usuario dio una ruta que no existe (error, nunca caer al libro abierto).
fn ruta_libro_lanzar(args: &[String]) -> Result<Option<PathBuf>, String> {
    let mut i = 1usize;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-page" {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        let p = PathBuf::from(a);
        return if p.is_file() { Ok(Some(p)) } else { Err(a.to_string()) };
    }
    Ok(None)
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
    match ruta_libro_lanzar(args) {
        Ok(Some(archivo)) => match guardia::revisar(&archivo) {
            guardia::Decision::Abrir(elegido) => {
                pesado::anotar_lanzado(&elegido);
                // `-page N` solo cuando se abre el libro pedido: si la guardia
                // cambió a un PDF hermano, la página del EPUB no le aplica.
                if elegido == archivo {
                    argumentos.extend(pagina_pedida(args));
                }
                argumentos.push(elegido.into_os_string());
            }
            guardia::Decision::Nada => return 0,
        },
        Ok(None) => {}
        Err(pedido) => {
            avisar(&format!("No encuentro el libro:\n{pedido}"), "Sumatra Libra");
            return 1;
        }
    }
    // Después de la guardia: si el aviso de libro pesado espera respuesta, el
    // daemon se cansaría de no ver ninguna ventana y saldría antes de tiempo.
    win32_hooks::asegurar_daemon();
    match entorno::lanzar_suelto(&exe, &argumentos) {
        Ok(_) => 0,
        Err(e) => {
            avisar(&format!("No pude abrir SumatraPDF:\n{e}"), "Sumatra Libra");
            1
        }
    }
}

fn cmd_copiar_capitulo(args: &[String]) -> u8 {
    let (pedida, capitulo) = match parsear_copiar_capitulo(args) {
        Ok(pedido) => pedido,
        Err(e) => {
            avisar(&e, "Sumatra Libra");
            return 1;
        }
    };
    let ruta = match pedida {
        Some(p) if PathBuf::from(&p).is_file() => PathBuf::from(p),
        Some(pedido) => {
            avisar(&format!("No encuentro el libro:\n{pedido}"), "Sumatra Libra");
            return 1;
        }
        None => match win32_focus::libro_actual() {
            Some(ruta) => ruta,
            None => {
                avisar("No he podido saber qué libro tienes abierto en Sumatra.\nAbre el libro y vuelve a pulsar Ctrl+Alt+C.", "Sumatra Libra");
                return 1;
            }
        },
    };
    if let Some(n) = capitulo {
        // Capítulo directo (equivalente a `--capitulo N` del kit Python):
        // sin selector, el texto sale de `texto_capitulo_n` y se entrega igual.
        return match texto_capitulo_n(&ruta, n) {
            Ok(texto) => {
                let titulo = texto.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
                if texto.trim().is_empty() || texto.trim() == titulo {
                    avisar(&format!("El capítulo {n} de «{}» no trae texto legible.", ruta.display()), "Sumatra Libra");
                    1
                } else if entregar(&texto, &ruta, titulo) {
                    0
                } else {
                    1
                }
            }
            Err(e) => {
                avisar(&e, "Sumatra Libra");
                1
            }
        };
    }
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
    let indice = match selector::decision_selector(selector::elegir(&format!("Copiar capítulo — {nombre}"), &items)) {
        selector::DecisionSelector::Elegido(i) => i,
        selector::DecisionSelector::Cancelado => return 0, // Esc: sin copia, sin aviso (como el kit Python)
        selector::DecisionSelector::Fallo(e) => {
            avisar(&e, "Sumatra Libra");
            return 1;
        }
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
    let ruta = match resolver_libro(args, 1) {
        Ok(Some(ruta)) => ruta,
        Ok(None) => {
            avisar("No he podido saber qué libro tienes abierto en Sumatra.\nAbre el libro y vuelve a pulsar Ctrl+Alt+T.", "Sumatra Libra");
            return 1;
        }
        Err(pedido) => {
            avisar(&format!("No encuentro el libro:\n{pedido}"), "Sumatra Libra");
            return 1;
        }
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
            if !valor_scrollbars_valido(v) {
                println!("Valor de --scrollbars no válido: «{v}» (usa overlay|windows|smart)");
                return 2;
            }
            opts.scrollbars = Some(v.to_string());
        } else if a == "--scrollbars" {
            match args.get(i + 1) {
                Some(v) if valor_scrollbars_valido(v) => {
                    opts.scrollbars = Some(v.clone());
                    i += 1;
                }
                _ => {
                    // Sin valor, o seguido de otro flag (que se lo comía como
                    // valor y guardaba `Scrollbars = --seleccion`), o valor
                    // inventado: error y no se toca la configuración.
                    println!("--scrollbars necesita un valor (overlay|windows|smart)");
                    return 2;
                }
            }
        } else if a == "--seleccion" || a == "--seleccion-alfa" {
            opts.seleccion = true;
        } else if pedido.is_none() && !a.starts_with('-') {
            pedido = Some(a);
        } else {
            println!("Argumento no reconocido: «{a}» (uso: tema [default|papel|noche|alternar|ciclar] [--scrollbars=overlay] [--seleccion])");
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
        Some("alternar") => temas::alternar_en(&ruta, &opts),
        Some("ciclar") | None => temas::ciclar_en(&ruta, &opts),
        Some(otro) => {
            println!("Tema no reconocido: «{otro}» (default|papel|noche|alternar|ciclar|guardar-default)");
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
    let indice = match selector::decision_selector(selector::elegir("Lecturas recientes — Sumatra Libra", &items)) {
        selector::DecisionSelector::Elegido(i) => i,
        selector::DecisionSelector::Cancelado => return 0, // Esc: silencio, como siempre
        selector::DecisionSelector::Fallo(e) => {
            avisar(&e, "Sumatra Libra");
            return 1;
        }
    };
    let Some(exe) = entorno::sumatra_para_leer() else {
        avisar("No encuentro SumatraPDF instalado.", "Sumatra Libra");
        return 1;
    };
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
    // Después de la guardia: si el aviso de libro pesado espera respuesta, el
    // daemon se cansaría de no ver ninguna ventana y saldría antes de tiempo.
    win32_hooks::asegurar_daemon();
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
        // Sin argumento: 0 («que siga como siempre»). Con un argumento
        // explícito que no es un archivo: 1 y nada por stdout, para que
        // quien llama no confunda «no existe» con «ábrelo».
        return if args.get(1).is_some() { 1 } else { 0 };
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
    match instalador::quitar_vigia() {
        Ok(()) => println!("OK   Tarea «{}» retirada (modo bajo demanda)", instalador::TAREA_VIGIA),
        Err(e) => {
            println!("FALLO Retirar tarea vigía — {e}");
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
    match instalador::quitar_vigia() {
        Ok(()) => println!("OK   Tarea «{}» retirada (modo bajo demanda)", instalador::TAREA_VIGIA),
        Err(e) => println!("FALLO Retirar tarea vigía — {e}"),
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
        "daemon" => {
            let residente = args.iter().skip(1).any(|a| a == "--residente");
            win32_hooks::daemon_con_modo(residente) as u8
        }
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
            if !win32_hooks::hay_ventanas_sumatra() {
                return ExitCode::from(0);
            }
            if win32_hooks::daemon_vivo() && win32_hooks::terminar_si_colgado() {
                registro::registrar("vigía: el daemon no respondía; lo cerré");
            }
            if !win32_hooks::daemon_vivo() {
                registro::registrar("vigía: había Sumatra abierto sin asistente; lo relanzo");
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

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn ruta_explicita_inexistente_no_cae_al_libro_actual() {
        let consultado = Cell::new(false);
        let actual = PathBuf::from(r"D:\abierto-13\Actual.epub");
        let args = vec![
            "copiar-capitulo".to_string(),
            r"D:\no-existe-libra-13.epub".to_string(),
        ];
        let resultado = resolver_con_respaldo(&args, 1, || {
            consultado.set(true);
            Some(actual.clone())
        });
        assert_eq!(resultado, Err(r"D:\no-existe-libra-13.epub".to_string()));
        assert!(!consultado.get(), "no debió consultar el libro abierto");
    }

    #[test]
    fn ruta_explicita_existente_se_usa_sin_respaldo() {
        let ruta = std::env::temp_dir().join(format!("libra-13-{}.epub", std::process::id()));
        std::fs::write(&ruta, b"fixture").unwrap();
        let consultado = Cell::new(false);
        let args = vec!["copiar-indice".to_string(), ruta.to_string_lossy().into_owned()];
        let resultado = resolver_con_respaldo(&args, 1, || {
            consultado.set(true);
            None
        });
        assert_eq!(resultado, Ok(Some(ruta.clone())));
        assert!(!consultado.get());
        let _ = std::fs::remove_file(ruta);
    }

    #[test]
    fn sin_ruta_explicita_se_consulta_el_libro_actual() {
        let actual = PathBuf::from(r"D:\abierto-13\Actual.epub");
        for args in [
            vec!["copiar-capitulo".to_string()],
            vec!["copiar-capitulo".to_string(), "--loquesea".to_string()],
        ] {
            let resultado = resolver_con_respaldo(&args, 1, || Some(actual.clone()));
            assert_eq!(resultado, Ok(Some(actual.clone())));
        }
        let resultado = resolver_con_respaldo(&["copiar-capitulo".to_string()], 1, || None);
        assert_eq!(resultado, Ok(None));
    }

    #[test]
    fn revisar_explicito_inexistente_devuelve_1_y_sin_argumento_0() {
        // `revisar <libro>` con ruta explícita que no es un archivo: 1 y sin
        // stdout (cmd_revisar no imprime en ese camino). Sin argumento: 0,
        // «que siga como siempre». Con un archivo normal: 0.
        assert_eq!(cmd_revisar(&args_de(&["revisar"])), 0);
        assert_eq!(
            cmd_revisar(&args_de(&["revisar", r"D:\sumatra-libra-no-existe-final\libro.epub"])),
            1
        );
        let ruta = md_temporal("revisar");
        assert_eq!(
            cmd_revisar(&["revisar".to_string(), ruta.to_string_lossy().into_owned()]),
            0
        );
        let _ = std::fs::remove_file(ruta);
    }

    fn md_temporal(nombre: &str) -> PathBuf {
        let ruta = std::env::temp_dir()
            .join(format!("sumatra-libra-g1-{nombre}-{}.md", std::process::id()));
        std::fs::write(&ruta, "# Uno\n\nTexto uno.\n\n# Dos\n\nTexto dos.\n").unwrap();
        ruta
    }

    fn args_de(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parsear_copiar_capitulo_casos() {
        // G1: `copiar-capitulo [libro] [capitulo]` (N 1-based opcional).
        assert_eq!(parsear_copiar_capitulo(&args_de(&["copiar-capitulo"])), Ok((None, None)));
        assert_eq!(
            parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "libro.md"])),
            Ok((Some("libro.md".to_string()), None))
        );
        assert_eq!(
            parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "libro.md", "2"])),
            Ok((Some("libro.md".to_string()), Some(2)))
        );
        // Sin atajos: un solo posicional numérico es la RUTA, no el capítulo
        // del libro abierto (la sintaxis estricta es [libro] [capitulo]).
        assert_eq!(
            parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "2"])),
            Ok((Some("2".to_string()), None))
        );
        assert_eq!(
            parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "0"])),
            Ok((Some("0".to_string()), None))
        );
        assert!(parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "libro.md", "0"])).is_err());
        assert!(parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "libro.md", "abc"])).is_err());
        // La posición de capítulo NO se filtra por guiones: crudo a validar.
        assert!(parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "libro.md", "-1"])).is_err());
        assert!(parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "libro.md", "--2"])).is_err());
        // Desbordamiento de usize: error, nunca panic.
        assert!(parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "libro.md", "99999999999999999999999"])).is_err());
        assert!(parsear_copiar_capitulo(&args_de(&["copiar-capitulo", "libro.md", "2", "extra"])).is_err());
    }

    #[test]
    fn texto_capitulo_n_casos() {
        // Sin tocar el portapapeles real: solo el núcleo que produce texto.
        let ruta = md_temporal("texto");
        assert_eq!(texto_capitulo_n(&ruta, 1).unwrap(), "Uno\n\nTexto uno.");
        assert_eq!(texto_capitulo_n(&ruta, 2).unwrap(), "Dos\n\nTexto dos.");
        assert!(texto_capitulo_n(&ruta, 0).is_err(), "N=0 no existe (1-based)");
        assert!(texto_capitulo_n(&ruta, 3).is_err(), "fuera de rango");
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn parsear_y_extraer_juntos() {
        let ruta = md_temporal("combo");
        let args = vec![
            "copiar-capitulo".to_string(),
            ruta.to_string_lossy().into_owned(),
            "2".to_string(),
        ];
        let (pedida, n) = parsear_copiar_capitulo(&args).unwrap();
        assert_eq!(pedida.as_deref(), Some(ruta.to_string_lossy().as_ref()));
        assert_eq!(texto_capitulo_n(&PathBuf::from(pedida.unwrap()), n.unwrap()).unwrap(), "Dos\n\nTexto dos.");
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn scrollbars_invalido_o_flag_vecino_no_se_acepta() {
        assert!(valor_scrollbars_valido("overlay"));
        assert!(valor_scrollbars_valido("windows"));
        assert!(valor_scrollbars_valido("smart"));
        assert!(!valor_scrollbars_valido("banana"));
        assert!(!valor_scrollbars_valido("--seleccion"));
        assert!(!valor_scrollbars_valido(""));
        // `cmd_tema` falla con 2 ANTES de leer o escribir ajustes.
        assert_eq!(cmd_tema(&args_de(&["tema", "papel", "--scrollbars", "--seleccion"])), 2);
        assert_eq!(cmd_tema(&args_de(&["tema", "papel", "--scrollbars=banana"])), 2);
        assert_eq!(cmd_tema(&args_de(&["tema", "papel", "--scrollbars"])), 2);
    }

    #[test]
    fn ruta_libro_lanzar_con_flags_antes_del_libro() {
        let md = md_temporal("lanzar-ruta");
        let s = md.to_string_lossy().into_owned();
        assert_eq!(
            ruta_libro_lanzar(&args_de(&["lanzar", "-page", "12", &s])),
            Ok(Some(md.clone()))
        );
        assert_eq!(
            ruta_libro_lanzar(&args_de(&["lanzar", &s, "-page", "12"])),
            Ok(Some(md.clone()))
        );
        assert_eq!(ruta_libro_lanzar(&args_de(&["lanzar", "-page", "12"])), Ok(None));
        assert_eq!(ruta_libro_lanzar(&args_de(&["lanzar"])), Ok(None));
        assert_eq!(
            ruta_libro_lanzar(&args_de(&["lanzar", r"D:\no-existe-r3-libra.epub"])),
            Err(r"D:\no-existe-r3-libra.epub".to_string())
        );
        let _ = std::fs::remove_file(&md);
    }

    #[test]
    fn la_pagina_solo_se_pasa_si_es_un_numero() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pagina_pedida(&args(&["lanzar", "a.epub", "-page", "12"])), vec!["-page", "12"]);
        assert!(pagina_pedida(&args(&["lanzar", "a.epub"])).is_empty());
        assert!(pagina_pedida(&args(&["lanzar", "a.epub", "-page"])).is_empty());
        assert!(pagina_pedida(&args(&["lanzar", "a.epub", "-page", "0"])).is_empty());
        assert!(pagina_pedida(&args(&["lanzar", "a.epub", "-page", "x"])).is_empty());
    }
}
