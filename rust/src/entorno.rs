//! Dónde están SumatraPDF (instalado = entorno diario; la copia del kit =
//! sandbox de pruebas), su configuración y el libro abierto en pantalla.
//! Paridad con `entorno.py` y con la detección del libro abierto que antes
//! hacía el kit Python (hoy integrada en `guardia`/`win32_focus`), sin rutas
//! personales quemadas: todo sale de variables de entorno, el registro o las
//! carpetas estándar de Windows.

use std::path::{Path, PathBuf};

fn ruta_env(nombre: &str) -> Option<PathBuf> {
    std::env::var_os(nombre).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Lanza un proceso que debe sobrevivir a quien lo lanza: sin consola, sin
/// heredar stdin/stdout/stderr y fuera del «job» del padre si el job lo
/// permite. Sin esto, un daemon lanzado desde una terminal o un agente
/// muere en silencio al cerrarse esa sesión (pasó el 2026-12-09).
pub fn lanzar_suelto<S: AsRef<std::ffi::OsStr>>(exe: &Path, args: &[S]) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let preparar = |flags: u32| {
        let mut c = Command::new(exe);
        c.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags);
        c
    };
    // Un job que no deja salir rechaza el flag (acceso denegado): se
    // reintenta dentro del job, que es lo mismo que antes.
    preparar(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB)
        .spawn()
        .or_else(|_| preparar(CREATE_NO_WINDOW).spawn())
}

/// Expande `%VAR%` de una ruta del registro (valores REG_EXPAND_SZ como
/// `%LOCALAPPDATA%\SumatraPDF`): si la variable no existe, se conserva literal.
fn expandir_variables_registro(texto: &str) -> String {
    let chars: Vec<char> = texto.chars().collect();
    let mut salida = String::with_capacity(texto.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(fin) = (i + 1..chars.len()).find(|&j| chars[j] == '%') {
                if fin > i + 1 {
                    let nombre: String = chars[i + 1..fin].iter().collect();
                    if let Some(valor) = std::env::var_os(&nombre) {
                        salida.push_str(&valor.to_string_lossy());
                        i = fin + 1;
                        continue;
                    }
                }
            }
        }
        salida.push(chars[i]);
        i += 1;
    }
    salida
}

pub(crate) fn registro_texto(hkey: windows::Win32::System::Registry::HKEY, ruta: &str, valor: Option<&str>) -> Option<String> {
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ};
    use windows::core::PCWSTR;
    let mut buf = vec![0u16; 16384];
    let mut tam = (buf.len() * 2) as u32;
    let ruta_w: Vec<u16> = ruta.encode_utf16().chain(std::iter::once(0)).collect();
    let valor_w: Vec<u16> = match valor {
        Some(v) => v.encode_utf16().chain(std::iter::once(0)).collect(),
        None => vec![0],
    };
    let r = unsafe {
        RegGetValueW(
            hkey,
            PCWSTR(ruta_w.as_ptr()),
            PCWSTR(valor_w.as_ptr()),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut tam),
        )
    };
    if r.is_ok() {
        let n = (tam as usize / 2).saturating_sub(1).min(buf.len());
        buf.truncate(n);
        let s = String::from_utf16_lossy(&buf);
        let s = expandir_variables_registro(s.trim_end_matches('\0')).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// El Sumatra instalado (`C:\Program Files\SumatraPDF\SumatraPDF.exe` en un
/// equipo típico): `SUMATRA_EXE`, el registro, las carpetas habituales o el PATH.
pub fn sumatra_instalado() -> Option<PathBuf> {
    if let Some(p) = ruta_env("SUMATRA_EXE") {
        if p.is_file() {
            return Some(p);
        }
    }
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let mut candidatos: Vec<PathBuf> = Vec::new();
    for hk in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        if let Some(dir) = registro_texto(hk, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SumatraPDF", Some("InstallLocation")) {
            candidatos.push(Path::new(&dir).join("SumatraPDF.exe"));
        }
        if let Some(p) = registro_texto(hk, r"Software\Microsoft\Windows\CurrentVersion\App Paths\SumatraPDF.exe", None) {
            candidatos.push(PathBuf::from(p));
        }
    }
    // Un SumatraPDF de 32 bits instala su registro bajo WOW6432Node.
    for (ruta, valor) in [
        (r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\SumatraPDF", Some("InstallLocation")),
        (r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths\SumatraPDF.exe", None),
    ] {
        if let Some(dato) = registro_texto(HKEY_LOCAL_MACHINE, ruta, valor) {
            let exe = if valor.is_some() { Path::new(&dato).join("SumatraPDF.exe") } else { PathBuf::from(dato) };
            candidatos.push(exe);
        }
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(base) = ruta_env(var) {
            candidatos.push(base.join("SumatraPDF").join("SumatraPDF.exe"));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            candidatos.push(dir.join("SumatraPDF.exe"));
        }
    }
    candidatos.into_iter().find(|p| p.is_file())
}

/// El ejecutable para leer a diario: el clon `SumatraLibra.exe` (icono
/// verde embebido) si existe junto a la suite; si no, el instalado. El clon
/// no lleva `SumatraPDF-settings.txt` al lado, así que lee el MISMO perfil
/// instalado (%LOCALAPPDATA%): un solo perfil, sin desincronizar.
pub fn sumatra_para_leer() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        let clon = exe.with_file_name("SumatraLibra.exe");
        if clon.is_file() {
            return Some(clon);
        }
    }
    sumatra_instalado()
}

/// Carpeta del perfil instalado (`%LOCALAPPDATA%\SumatraPDF`): la que hay
/// que pasar con `-appdata` al lanzar el clon, para que lea/escriba ESTE
/// perfil y no cree uno portátil junto al ejecutable (verificado en sandbox:
/// sin `-appdata`, cualquier exe fuera de Program Files crea su propio
/// `SumatraPDF-settings.txt` al lado en el primer cierre).
pub fn dir_ajustes_instalado() -> PathBuf {
    let ajustes = sumatra_ajustes(sumatra_instalado().as_deref());
    ajustes
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| ajustes.clone())
}

/// Copia portátil de pruebas junto al kit (`sumatra\SumatraPDF.exe`), si existe.
pub fn sumatra_aparte(kit_dir: Option<&Path>) -> Option<PathBuf> {
    let base = match kit_dir {
        Some(d) => d.to_path_buf(),
        None => std::env::current_exe().ok()?.parent()?.to_path_buf(),
    };
    let exe = base.join("sumatra").join("SumatraPDF.exe");
    let ajustes = base.join("sumatra").join("SumatraPDF-settings.txt");
    if exe.is_file() && ajustes.is_file() {
        Some(exe)
    } else {
        None
    }
}

/// Configuración del Sumatra instalado (el entorno diario de Sumatra Libra),
/// o junto al exe si es la copia portátil. `SUMATRA_AJUSTES` manda.
pub fn sumatra_ajustes(exe: Option<&Path>) -> PathBuf {
    if let Some(p) = ruta_env("SUMATRA_AJUSTES") {
        return p;
    }
    if let Some(exe) = exe {
        let junto = exe.parent().map(|d| d.join("SumatraPDF-settings.txt"));
        if let Some(junto) = junto {
            if junto.is_file() {
                return junto;
            }
        }
    }
    let mut p = ruta_env("LOCALAPPDATA").unwrap_or_default();
    p.push("SumatraPDF");
    p.push("SumatraPDF-settings.txt");
    p
}

/// Todas las configuraciones donde Sumatra pudo guardar el historial: el
/// instalado y, si existe, la copia portátil del kit. En este equipo conviven.
pub fn ajustes_candidatos(kit_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut rutas: Vec<PathBuf> = Vec::new();
    let mut empujar = |p: PathBuf| {
        if !rutas.contains(&p) {
            rutas.push(p);
        }
    };
    if let Some(p) = ruta_env("SUMATRA_AJUSTES") {
        empujar(p);
    }
    empujar(sumatra_ajustes(sumatra_instalado().as_deref()));
    if let Some(aparte) = sumatra_aparte(kit_dir) {
        empujar(sumatra_ajustes(Some(&aparte)));
    }
    rutas
}

pub fn leer_ajustes(ruta: &Path) -> Option<String> {
    let datos = std::fs::read(ruta).ok()?;
    // Como `tema_sumatra.leer` en el kit Python: saltos normalizados a \n.
    Some(decode_text_like_python(&datos).replace("\r\n", "\n").replace('\r', "\n"))
}

/// Decodifica como el Python del kit: UTF-16 si hay BOM, si no UTF-8 con
/// respaldo cp1252 (y reemplazo al final).
pub fn decode_text_like_python(datos: &[u8]) -> String {
    if datos.starts_with(&[0xFF, 0xFE]) || datos.starts_with(&[0xFE, 0xFF]) {
        let be = datos.starts_with(&[0xFE, 0xFF]);
        let u16s: Vec<u16> = datos
            .as_chunks::<2>().0.iter()
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        return String::from_utf16_lossy(&u16s).trim_start_matches('\u{feff}').to_string();
    }
    let sin_bom = datos.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(datos);
    utf8_con_respaldo_cp1252(sin_bom)
}

/// UTF-8 por tramos: lo válido se conserva tal cual y solo los bytes sueltos
/// inválidos se leen como cp1252. Antes, un único byte ANSI en el archivo
/// hacía releer TODO como cp1252 y, al reescribirlo en UTF-8, cada «ú» ya
/// correcta pasaba a «Ãº» (así nació la entrada duplicada «segÃºn»).
pub fn utf8_con_respaldo_cp1252(datos: &[u8]) -> String {
    let mut salida = String::with_capacity(datos.len());
    for tramo in datos.utf8_chunks() {
        salida.push_str(tramo.valid());
        salida.extend(tramo.invalid().iter().map(|&b| cp1252_char(b)));
    }
    salida
}

/// Un byte cp1252 como carácter (tabla de la zona 0x80–0x9F; el resto es Latin-1).
pub fn cp1252_char(b: u8) -> char {
    match b {
        0x80 => '€', 0x82 => '‚', 0x83 => 'ƒ', 0x84 => '„', 0x85 => '…',
        0x86 => '†', 0x87 => '‡', 0x88 => 'ˆ', 0x89 => '‰', 0x8A => 'Š',
        0x8B => '‹', 0x8C => 'Œ', 0x8E => 'Ž', 0x91 => '‘', 0x92 => '’',
        0x93 => '“', 0x94 => '”', 0x95 => '•', 0x96 => '–', 0x97 => '—',
        0x98 => '˜', 0x99 => '™', 0x9A => 'š', 0x9B => '›', 0x9C => 'œ',
        0x9E => 'ž', 0x9F => 'Ÿ',
        _ => b as char,
    }
}

/// Todas las rutas `FilePath` de un texto de ajustes, en orden.
pub fn rutas_en_ajustes(texto: &str) -> Vec<String> {
    let mut rutas = Vec::new();
    for linea in texto.lines() {
        let t = linea.trim_start();
        if let Some(resto) = t.strip_prefix("FilePath") {
            if let Some(v) = resto.trim_start().strip_prefix('=') {
                rutas.push(v.trim().to_string());
            }
        }
    }
    rutas
}

/// El nombre de archivo tal como lo muestra Sumatra al principio del título
/// de su ventana («nombre.ext - [Título] - SumatraPDF»).
pub fn nombre_en_titulo(titulo: &str) -> Option<String> {
    let sin_programa = titulo.strip_suffix(" - SumatraPDF").unwrap_or(titulo);
    // El propio nombre puede llevar « - [»: vale el corte que deja delante un
    // archivo con extensión; si ninguno, el primero.
    let cortes: Vec<&str> =
        sin_programa.match_indices(" - [").filter(|(i, _)| *i > 0).map(|(i, _)| &sin_programa[..i]).collect();
    let nombre = cortes
        .iter()
        .find(|n| {
            let ext = Path::new(n.trim()).extension().and_then(|e| e.to_str()).unwrap_or("");
            (2..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .or(cortes.first())
        .copied()
        .unwrap_or(sin_programa);
    let nombre = nombre.trim();
    if nombre.is_empty() { None } else { Some(nombre.to_string()) }
}

/// ¿Dos rutas nombran al mismo archivo en Windows? Se comparan por
/// componentes normalizados (separadores `/` y `\` equivalentes, segmentos
/// `.` fuera) y sin distinguir mayúsculas, también fuera de ASCII
/// («Corazón.epub» y «CORAZÓN.EPUB»).
pub(crate) fn misma_ruta(a: &Path, b: &Path) -> bool {
    fn clave(p: &Path) -> String {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
            .join("\\")
    }
    clave(a) == clave(b)
}

/// Las rutas sin duplicados (la misma ruta repetida cuenta una sola vez).
pub(crate) fn distintas(rutas: &[PathBuf]) -> Vec<PathBuf> {
    let mut salida: Vec<PathBuf> = Vec::new();
    for ruta in rutas {
        if !salida.iter().any(|x| misma_ruta(x, ruta)) {
            salida.push(ruta.clone());
        }
    }
    salida
}

/// Todas las rutas distintas de `rutas` que coinciden con el título de
/// ventana dado (por el principio: el autor puede contener guiones y
/// corchetes en el nombre). No elige ninguna: si hay varias, la decisión
/// necesita otra evidencia del proceso (línea de comandos o Restart Manager).
pub fn coincidencias_del_titulo(titulo: &str, rutas: &[PathBuf]) -> Vec<PathBuf> {
    let nombre = nombre_en_titulo(titulo);
    let plano = titulo.to_lowercase();
    let coincidentes: Vec<PathBuf> = rutas
        .iter()
        .filter(|ruta| {
            ruta.file_name()
                .map(|s| s.to_string_lossy().to_lowercase())
                .is_some_and(|base| {
                    nombre.as_ref().is_some_and(|n| n.to_lowercase() == base) || plano.starts_with(&format!("{base} - "))
                })
        })
        .cloned()
        .collect();
    distintas(&coincidentes)
}

/// De qué archivo de `rutas` es el título de ventana dado. Con una sola
/// coincidencia, esa. Con varias distintas, ninguna: el título solo trae el
/// nombre del archivo y elegir la primera del historial operaría sobre otro
/// libro en silencio; queda el aviso en el log y decide el proceso.
pub fn ruta_del_titulo(titulo: &str, rutas: &[PathBuf]) -> Option<PathBuf> {
    let coincidencias = coincidencias_del_titulo(titulo, rutas);
    match coincidencias.len() {
        0 => None,
        1 => {
            marcar_homonimos(&coincidencias[0], 1);
            Some(coincidencias[0].clone())
        }
        n => {
            crate::registro::registrar(&format!(
                "aviso: ambigüedad: {n} libros se llaman igual y el título no dice cuál está abierto; no elijo ninguno: {}",
                coincidencias.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(" | ")
            ));
            None
        }
    }
}

/// Anota cuántos libros homónimos había cuando otra evidencia (la línea de
/// comandos del proceso o Restart Manager) eligió `ruta` entre varios con el
/// mismo nombre; alimenta la nota que ve el usuario al copiar.
pub fn marcar_homonimos(ruta: &Path, cantidad: usize) {
    HOMONIMOS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(ruta.to_path_buf(), cantidad);
}

/// Cuántos libros del historial se llamaban igual cuando se eligió cada ruta.
static HOMONIMOS: std::sync::Mutex<std::collections::BTreeMap<PathBuf, usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Nota para el aviso de copia si esa ruta se eligió entre varios libros con
/// el mismo nombre (el título de Sumatra no dice la carpeta): el usuario ve
/// qué archivo se usó. Vacía en el caso normal.
pub fn nota_homonimos(ruta: &Path) -> String {
    match HOMONIMOS.lock().unwrap_or_else(|e| e.into_inner()).get(ruta) {
        Some(&n) if n > 1 => format!(
            "\nOjo: hay {n} libros con este nombre; usé este:\n{}",
            ruta.display()
        ),
        _ => String::new(),
    }
}

/// Todas las rutas de libros del historial de Sumatra (en orden de ajustes,
/// sin duplicados), sin consultar aún en disco si existen: permite filtrar
/// por nombre en memoria antes de hacer `stat()`.
pub fn rutas_del_historial_crudas(kit_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut rutas: Vec<PathBuf> = Vec::new();
    for ruta_ajustes in ajustes_candidatos(kit_dir) {
        if !ruta_ajustes.is_file() {
            continue;
        }
        if let Some(texto) = leer_ajustes(&ruta_ajustes) {
            for r in rutas_en_ajustes(&texto) {
                let p = PathBuf::from(r);
                if !rutas.iter().any(|x| misma_ruta(x, &p)) {
                    rutas.push(p);
                }
            }
        }
    }
    rutas
}

/// Todas las rutas de libros del historial de Sumatra (en orden de ajustes,
/// sin duplicados y solo las existentes).
pub fn rutas_del_historial(kit_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut rutas = rutas_del_historial_crudas(kit_dir);
    rutas.retain(|p| p.is_file());
    rutas
}

/// Versión de un ejecutable de Windows como (3, 7, 0, 24414), o None.
/// FFI directo contra version.dll (el crate `windows` 0.101 ya no lo expone).
pub fn version_de(exe: &Path) -> Option<(u16, u16, u16, u16)> {
    #[link(name = "version")]
    extern "system" {
        fn GetFileVersionInfoSizeW(nombre: *const u16, salida: *mut u32) -> u32;
        fn GetFileVersionInfoW(nombre: *const u16, _ignorado: u32, tamano: u32, datos: *mut core::ffi::c_void) -> i32;
        fn VerQueryValueW(datos: *const core::ffi::c_void, subbloque: *const u16, salida: *mut *mut core::ffi::c_void, largo: *mut u32) -> i32;
    }
    let ruta: Vec<u16> = exe.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let tam = unsafe { GetFileVersionInfoSizeW(ruta.as_ptr(), std::ptr::null_mut()) };
    if tam == 0 {
        return None;
    }
    let mut datos = vec![0u8; tam as usize];
    let ok = unsafe { GetFileVersionInfoW(ruta.as_ptr(), 0, tam, datos.as_mut_ptr() as *mut _) };
    if ok == 0 {
        return None;
    }
    let raiz: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
    let mut puntero: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut largo: u32 = 0;
    let ok = unsafe { VerQueryValueW(datos.as_ptr() as *const _, raiz.as_ptr(), &mut puntero, &mut largo) };
    if ok == 0 || puntero.is_null() || largo < 52 {
        return None;
    }
    // VS_FIXEDFILEINFO: dwFileVersionMS en el desplazamiento 8, LS en el 12.
    // Lectura sin alinear: el puntero de VerQueryValueW apunta dentro del
    // búfer de bytes y no hay garantía de alineación a 4.
    let base = puntero as *const u8;
    let leer_u32 = |desplazamiento: usize| unsafe { std::ptr::read_unaligned(base.add(desplazamiento) as *const u32) };
    let (ms, ls) = (leer_u32(8), leer_u32(12));
    Some(((ms >> 16) as u16, ms as u16, (ls >> 16) as u16, ls as u16))
}

/// Comando que Sumatra ejecuta con Alt+R («Lecturas recientes»): el propio
/// exe con `recientes`, entrecomillado como espera la configuración.
pub fn comando_recientes(exe: &Path) -> String {
    format!("\"{}\" recientes", exe.display())
}

/// Carpeta de estado de Sumatra Libra: `%LOCALAPPDATA%\SumatraLibra`.
pub fn carpeta_estado() -> PathBuf {
    let mut p = ruta_env("LOCALAPPDATA").unwrap_or_default();
    p.push("SumatraLibra");
    p
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn titulo_con_guiones_y_corchetes() {
        let rutas = vec![
            PathBuf::from(r"D:\libros\raro - [1].epub"),
            PathBuf::from(r"D:\libros\Autora - Libro.epub"),
        ];
        assert_eq!(
            nombre_en_titulo("Historia - [Tomo 1].epub - [Título - [2]] - SumatraPDF").as_deref(),
            Some("Historia - [Tomo 1].epub")
        );
        assert_eq!(
            nombre_en_titulo("Autora - Libro.epub - [Título] - SumatraPDF").as_deref(),
            Some("Autora - Libro.epub")
        );
        assert_eq!(
            ruta_del_titulo("raro - [1].epub - [Título] - SumatraPDF", &rutas),
            Some(rutas[0].clone())
        );
        assert_eq!(
            ruta_del_titulo("Autora - Libro.epub - [Título] - SumatraPDF", &rutas),
            Some(rutas[1].clone())
        );
        assert_eq!(ruta_del_titulo("Otro Libro.epub - [Título] - SumatraPDF", &rutas), None);
        // Mismo nombre en dos carpetas: el título no desambigua; no se elige
        // ninguna al azar (la desambiguación, si existe, la da el proceso).
        let dobles = vec![PathBuf::from(r"D:\nuevo\Libro.epub"), PathBuf::from(r"D:\viejo\Libro.epub")];
        assert_eq!(ruta_del_titulo("Libro.epub - [Título] - SumatraPDF", &dobles), None);
        assert!(nota_homonimos(Path::new(r"D:\otro\Unico.epub")).is_empty());
    }

    #[test]
    fn titulo_con_dos_rutas_distintas_no_elige_ninguna() {
        // Fixture del brief: dos rutas con el mismo basename.
        let dobles = vec![
            PathBuf::from(r"D:\carpeta-a-13\Libro.epub"),
            PathBuf::from(r"D:\carpeta-b-13\Libro.epub"),
        ];
        assert_eq!(
            coincidencias_del_titulo("Libro.epub - [Título] - SumatraPDF", &dobles),
            dobles
        );
        assert_eq!(ruta_del_titulo("Libro.epub - [Título] - SumatraPDF", &dobles), None);
        assert!(nota_homonimos(Path::new(r"D:\carpeta-a-13\Libro.epub")).is_empty());
        // La misma ruta repetida (incluso con otra capitalización) no es ambigua.
        let repetidas = vec![
            PathBuf::from(r"D:\carpeta-a-13\Libro.epub"),
            PathBuf::from(r"d:\CARPETA-A-13\libro.epub"),
        ];
        assert_eq!(
            ruta_del_titulo("Libro.epub - [Título] - SumatraPDF", &repetidas).as_deref(),
            Some(Path::new(r"D:\carpeta-a-13\Libro.epub"))
        );
    }

    #[test]
    fn nota_homonimos_tras_desambiguar() {
        // Cuando otra evidencia (la línea de comandos) elige entre homónimos,
        // la nota de aviso sigue funcionando para la ruta elegida.
        let elegida = Path::new(r"D:\carpeta-b-13\Libro.epub");
        marcar_homonimos(elegida, 2);
        assert!(nota_homonimos(elegida).contains("hay 2 libros"));
        marcar_homonimos(elegida, 1);
        assert!(nota_homonimos(elegida).is_empty());
    }

    #[test]
    fn rutas_en_ajustes_basico() {
        let t = "\t\tFilePath = D:\\libros\\Autora - Libro.epub\n\t\tPageNo = 2\nFilePath = C:\\a.pdf\n";
        assert_eq!(
            rutas_en_ajustes(t),
            vec![r"D:\libros\Autora - Libro.epub".to_string(), r"C:\a.pdf".to_string()]
        );
    }

    #[test]
    fn rutas_iguales_sin_distinguir_mayusculas_ni_tildes() {
        assert!(misma_ruta(Path::new(r"D:\libros\Corazón.epub"), Path::new(r"d:\LIBROS\CORAZÓN.EPUB")));
        assert!(misma_ruta(Path::new(r"D:\Libro.epub"), Path::new(r"d:\libro.EPUB")));
        assert!(!misma_ruta(Path::new(r"D:\a\Libro.epub"), Path::new(r"D:\b\Libro.epub")));
        // Separadores y segmentos «.» no cambian la ruta.
        assert!(misma_ruta(Path::new(r"D:\a\.\Libro.epub"), Path::new("d:/A/Libro.epub")));
        assert!(misma_ruta(Path::new(r"D:\a\\Libro.epub"), Path::new(r"D:\a\Libro.epub")));
    }

    #[test]
    fn expandir_variables_de_registro() {
        std::env::set_var("SUMATRA_LIBRA_VAR_PRUEBA", r"C:\base");
        assert_eq!(
            expandir_variables_registro(r"%SUMATRA_LIBRA_VAR_PRUEBA%\Libro.epub"),
            r"C:\base\Libro.epub"
        );
        // Variable desconocida o sin cerrar: literal, sin pánico ni pérdida.
        assert_eq!(expandir_variables_registro(r"%NO_EXISTE_XYZ%\a"), "%NO_EXISTE_XYZ%\\a");
        assert_eq!(expandir_variables_registro("100% seguro"), "100% seguro");
        std::env::remove_var("SUMATRA_LIBRA_VAR_PRUEBA");
    }

    #[test]
    fn un_byte_ansi_no_estropea_el_utf8_valido() {
        // «según» en UTF-8 + una «ó» suelta en cp1252 (0xF3) más adelante.
        let mut datos = "FilePath = D:\\Autora - Un libro según la autora.epub\nX = ".as_bytes().to_vec();
        datos.push(0xF3);
        datos.extend_from_slice(b"\n");
        let texto = decode_text_like_python(&datos);
        assert!(texto.contains("según la autora"), "{texto}");
        assert!(!texto.contains("Ã"), "{texto}");
        assert!(texto.ends_with("X = ó\n"), "{texto}");
        // UTF-16 BE con BOM.
        let mut be = vec![0xFE, 0xFF];
        for u in "según".encode_utf16() {
            be.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(decode_text_like_python(&be), "según");
    }
}
