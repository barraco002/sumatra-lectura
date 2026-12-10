//! Presets de tema con cirugía mínima sobre `SumatraPDF-settings.txt`
//! (anexo técnico): el aspecto actual del usuario es sagrado.
//!
//! - `default`: el perfil EXACTO capturado la primera vez en
//!   `%LOCALAPPDATA%\SumatraLibra\tema-default.txt` (copia byte a byte).
//!   Volver a `default` solo restaura las claves que los presets gestionan;
//!   jamás revierte `FileStates`, historial ni favoritos.
//! - `papel`: `Theme = Light Warm` (tema nativo de la build 3.7.0.24414,
//!   validado en sandbox: se retiene sin entrada en `Themes`).
//! - `noche`: `Theme = Dark` (nativo, validado igual).
//! Ambos solo añaden `DocumentColorsFollowTheme = smart`.
//!
//! Claves gestionadas (ninguna más): top-level `Theme` y
//! `DocumentColorsFollowTheme`; con flags, `FixedPageUI.Scrollbars` y
//! `FixedPageUI.SelectionColor`. No se toca `SelectionToolbar`,
//! `ShowCaption`, `EBookUI`, atajos, temas del usuario ni márgenes.
//! Validado en sandbox 3.7.0.24414: `Scrollbars = overlay` y
//! `SelectionColor = #66A8C686` (alfa) se retienen; `Scrollbars = smart`
//! lo normaliza la build a `windows`. Las claves inventadas acabarían tras
//! `# Settings below are not recognized by the current version`: aquí no
//! se inventa ninguna.
//!
//! Escritura atómica: temporal en el mismo directorio + `MoveFileExW`
//! con `MOVEFILE_REPLACE_EXISTING`, para que Sumatra recargue en caliente.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TemaKind {
    /// El perfil capturado del usuario, tal cual estaba.
    Default,
    /// Papel cálido nativo (`Light Warm`).
    Papel,
    /// Oscuro nativo (`Dark`).
    Noche,
}

/// Nombre del tema en la configuración para los presets con tema propio.
pub const NOMBRE_PAPEL: &str = "Light Warm";
pub const NOMBRE_NOCHE: &str = "Dark";
/// Verde salvia translúcido para la selección (alfa 0x66 ≈ 40 %).
pub const SELECCION_ALFA: &str = "#66A8C686";

impl TemaKind {
    /// Etiqueta corta del CLI (`tema papel`, …).
    pub fn etiqueta(self) -> &'static str {
        match self {
            TemaKind::Default => "default",
            TemaKind::Papel => "papel",
            TemaKind::Noche => "noche",
        }
    }

    /// Descripción para avisos: «papel (Light Warm)», etc.
    pub fn descripcion(self) -> &'static str {
        match self {
            TemaKind::Default => "default (tu perfil)",
            TemaKind::Papel => "papel (Light Warm)",
            TemaKind::Noche => "noche (Dark)",
        }
    }

    /// Siguiente en el ciclo default → papel → noche → default.
    pub fn siguiente(self) -> TemaKind {
        match self {
            TemaKind::Default => TemaKind::Papel,
            TemaKind::Papel => TemaKind::Noche,
            TemaKind::Noche => TemaKind::Default,
        }
    }
}

/// Ergonomía opcional, solo con flags explícitos del CLI.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpcionesTema {
    /// `FixedPageUI.Scrollbars` (p. ej. `overlay`); None = no tocar.
    pub scrollbars: Option<String>,
    /// Aplicar `FixedPageUI.SelectionColor = #66A8C686`.
    pub seleccion: bool,
}

// ---------------------------------------------------------------- formato

fn lineas_de(texto: &str) -> Vec<String> {
    texto.replace("\r\n", "\n").split('\n').map(|s| s.to_string()).collect()
}

fn hallar_bloque(lineas: &[String], nombre: &str) -> Option<(usize, usize)> {
    let apertura = format!("{nombre} [");
    let ini = lineas.iter().position(|l| l == &apertura)?;
    let fin = (ini + 1..lineas.len()).find(|&i| lineas[i] == "]")?;
    Some((ini, fin))
}

fn poner_top(lineas: &mut Vec<String>, clave: &str, valor: &str) {
    let prefijo = format!("{clave} =");
    if let Some(pos) = lineas.iter().position(|l| l.starts_with(&prefijo)) {
        lineas[pos] = format!("{clave} = {valor}");
    } else {
        if lineas.last().map(|l| l.is_empty()).unwrap_or(false) {
            lineas.pop();
        }
        lineas.push(format!("{clave} = {valor}"));
        lineas.push(String::new());
    }
}

fn quitar_top(lineas: &mut Vec<String>, clave: &str) {
    let prefijo = format!("{clave} =");
    if let Some(pos) = lineas.iter().position(|l| l.starts_with(&prefijo)) {
        lineas.remove(pos);
    }
}

fn poner_en(lineas: &mut Vec<String>, bloque: &str, clave: &str, valor: &str) {
    match hallar_bloque(lineas, bloque) {
        Some((ini, fin)) => {
            let prefijo = format!("\t{clave} =");
            if let Some(pos) = (ini + 1..fin).find(|&i| lineas[i].starts_with(&prefijo)) {
                lineas[pos] = format!("\t{clave} = {valor}");
            } else {
                lineas.insert(fin, format!("\t{clave} = {valor}"));
            }
        }
        None => {
            while lineas.last().map(|l| l.is_empty()).unwrap_or(false) {
                lineas.pop();
            }
            lineas.push(format!("{bloque} ["));
            lineas.push(format!("\t{clave} = {valor}"));
            lineas.push("]".to_string());
            lineas.push(String::new());
        }
    }
}

fn quitar_en(lineas: &mut Vec<String>, bloque: &str, clave: &str) {
    if let Some((ini, fin)) = hallar_bloque(lineas, bloque) {
        let prefijo = format!("\t{clave} =");
        if let Some(pos) = (ini + 1..fin).find(|&i| lineas[i].starts_with(&prefijo)) {
            lineas.remove(pos);
        }
    }
}

/// Valor de una clave top-level (`Theme = …`), si está.
pub fn valor_top(texto: &str, clave: &str) -> Option<String> {
    let prefijo = format!("{clave} = ");
    texto
        .lines()
        .find_map(|l| l.strip_prefix(&prefijo))
        .map(|v| v.trim().to_string())
}

/// Valor de una clave dentro de un bloque (`\tClave = …`), si está.
pub fn valor_en(texto: &str, bloque: &str, clave: &str) -> Option<String> {
    let lineas = lineas_de(texto);
    let (ini, fin) = hallar_bloque(&lineas, bloque)?;
    let prefijo = format!("\t{clave} = ");
    (ini + 1..fin)
        .find_map(|i| lineas[i].strip_prefix(&prefijo))
        .map(|v| v.trim().to_string())
}

/// Lee las entradas de una lista con sub-bloques (`Themes`, `Shortcuts`, …).
pub fn leer_lista(texto: &str, bloque: &str) -> Vec<Vec<(String, String)>> {
    let lineas = lineas_de(texto);
    let Some((ini, fin)) = hallar_bloque(&lineas, bloque) else { return Vec::new() };
    let mut entradas = Vec::new();
    let mut i = ini + 1;
    while i < fin {
        if lineas[i] == "\t[" {
            let mut entrada = Vec::new();
            i += 1;
            while i < fin && lineas[i] != "\t]" {
                let l = lineas[i].trim_start();
                if let Some(eq) = l.find(" = ") {
                    entrada.push((l[..eq].to_string(), l[eq + 3..].to_string()));
                }
                i += 1;
            }
            entradas.push(entrada);
        }
        i += 1;
    }
    entradas
}

// ---------------------------------------------------------------- presets

/// En qué preset está la configuración actual, comparado con el snapshot:
/// el tema capturado manda (si el snapshot ya era Dark, Dark es `default`).
pub fn clasificar(actual: &str, snapshot: &str) -> TemaKind {
    let tema_actual = valor_top(actual, "Theme");
    let tema_snapshot = valor_top(snapshot, "Theme");
    if let (Some(a), Some(s)) = (&tema_actual, &tema_snapshot) {
        if a == s {
            return TemaKind::Default;
        }
    }
    match tema_actual.as_deref() {
        Some(NOMBRE_PAPEL) => TemaKind::Papel,
        Some(NOMBRE_NOCHE) => TemaKind::Noche,
        _ => TemaKind::Default,
    }
}

fn fijar_top(lineas: &mut Vec<String>, clave: &str, valor: Option<&str>) {
    match valor {
        Some(v) => poner_top(lineas, clave, v),
        None => quitar_top(lineas, clave),
    }
}

fn fijar_en(lineas: &mut Vec<String>, bloque: &str, clave: &str, valor: Option<&str>) {
    match valor {
        Some(v) => poner_en(lineas, bloque, clave, v),
        None => quitar_en(lineas, bloque, clave),
    }
}

/// Aplica un preset tocando SOLO las claves gestionadas. El resto del texto
/// (historial, favoritos, temas propios, EBookUI, atajos) queda byte a byte.
pub fn aplicar_preset(actual: &str, snapshot: &str, kind: TemaKind, opts: &OpcionesTema) -> String {
    let mut lineas = lineas_de(actual);
    match kind {
        TemaKind::Papel => {
            poner_top(&mut lineas, "Theme", NOMBRE_PAPEL);
            poner_top(&mut lineas, "DocumentColorsFollowTheme", "smart");
        }
        TemaKind::Noche => {
            poner_top(&mut lineas, "Theme", NOMBRE_NOCHE);
            poner_top(&mut lineas, "DocumentColorsFollowTheme", "smart");
        }
        TemaKind::Default => {
            let tema = valor_top(snapshot, "Theme");
            fijar_top(&mut lineas, "Theme", tema.as_deref());
            let smart = valor_top(snapshot, "DocumentColorsFollowTheme");
            fijar_top(&mut lineas, "DocumentColorsFollowTheme", smart.as_deref());
        }
    }
    // Ergonomía: con flags manda el flag; sin flags, `default` restaura el
    // snapshot y papel/noche no tocan nada. Con --scrollbars=overlay hay que
    // poner además HideScrollbars=false, o las barras nunca se mostrarán;
    // al volver a `default` ese valor también se restaura del snapshot.
    match &opts.scrollbars {
        Some(v) => {
            poner_en(&mut lineas, "FixedPageUI", "Scrollbars", v);
            if v.eq_ignore_ascii_case("overlay") {
                poner_en(&mut lineas, "FixedPageUI", "HideScrollbars", "false");
            }
        }
        None if kind == TemaKind::Default => {
            let v = valor_en(snapshot, "FixedPageUI", "Scrollbars");
            fijar_en(&mut lineas, "FixedPageUI", "Scrollbars", v.as_deref());
            let oculta = valor_en(snapshot, "FixedPageUI", "HideScrollbars");
            fijar_en(&mut lineas, "FixedPageUI", "HideScrollbars", oculta.as_deref());
        }
        None => {}
    }
    if opts.seleccion {
        poner_en(&mut lineas, "FixedPageUI", "SelectionColor", SELECCION_ALFA);
    } else if kind == TemaKind::Default {
        let v = valor_en(snapshot, "FixedPageUI", "SelectionColor");
        fijar_en(&mut lineas, "FixedPageUI", "SelectionColor", v.as_deref());
    }
    let mut salida = lineas.join("\n");
    if !salida.ends_with('\n') {
        salida.push('\n');
    }
    salida
}

/// Ruta del snapshot del perfil `default` (sobreescribible para pruebas).
pub fn ruta_snapshot() -> PathBuf {
    if let Some(p) = std::env::var_os("SUMATRA_LIBRA_TEMA_DEFAULT") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    crate::entorno::carpeta_estado().join("tema-default.txt")
}

/// Captura el perfil actual como `default` si aún no hay snapshot.
/// Nunca sobrescribe uno existente: tu configuración de partida manda.
pub fn capturar_default(ruta: &Path) -> Result<PathBuf, String> {
    let destino = ruta_snapshot();
    if destino.is_file() {
        return Ok(destino);
    }
    guardar_default(ruta)
}

/// Recaptura explícita del perfil actual sobre el snapshot (`tema
/// guardar-default`). Solo la invocación manual sobrescribe; la ruta
/// automática de `aplicar_en`/`ciclar_en` jamás lo hace.
pub fn guardar_default(ruta: &Path) -> Result<PathBuf, String> {
    let destino = ruta_snapshot();
    if let Some(padre) = destino.parent() {
        std::fs::create_dir_all(padre).map_err(|e| format!("no pude crear {}: {e}", padre.display()))?;
    }
    std::fs::copy(ruta, &destino)
        .map_err(|e| format!("no pude guardar tu perfil actual en {}: {e}", destino.display()))?;
    Ok(destino)
}

fn leer_snapshot() -> Result<String, String> {
    let ruta = ruta_snapshot();
    crate::entorno::leer_ajustes(&ruta)
        .ok_or_else(|| format!("no existe tu perfil capturado en {}", ruta.display()))
}

/// Escritura atómica: temporal en el mismo directorio + `MoveFileExW`
/// (`MOVEFILE_REPLACE_EXISTING`), con BOM y CRLF como escribe Sumatra.
pub fn escribir_atomico(ruta: &Path, texto: &str) -> Result<(), String> {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
    use windows::core::PCWSTR;
    let carpeta = ruta.parent().ok_or("la configuración no tiene carpeta")?;
    std::fs::create_dir_all(carpeta).map_err(|e| format!("no pude crear {carpeta:?}: {e}"))?;
    let nombre = ruta
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "SumatraPDF-settings.txt".into());
    let temporal = carpeta.join(format!(".{nombre}.tmp{}", std::process::id()));
    let crlf = texto.replace("\r\n", "\n").replace('\n', "\r\n");
    let resultado = (|| -> Result<(), String> {
        use std::io::Write;
        let mut f = std::fs::File::create(&temporal).map_err(|e| format!("no pude crear el temporal: {e}"))?;
        f.write_all(&[0xEF, 0xBB, 0xBF]).map_err(|e| e.to_string())?;
        f.write_all(crlf.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        let origen: Vec<u16> = temporal.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
        let destino: Vec<u16> = ruta.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { MoveFileExW(PCWSTR(origen.as_ptr()), PCWSTR(destino.as_ptr()), MOVEFILE_REPLACE_EXISTING) }
            .map_err(|e| format!("no pude reemplazar la configuración: {e}"))?;
        Ok(())
    })();
    if resultado.is_err() {
        let _ = std::fs::remove_file(&temporal);
    }
    resultado
}

/// Aplica `kind` capturando antes el perfil actual si es la primera vez.
pub fn aplicar_en(ruta: &Path, kind: TemaKind, opts: &OpcionesTema) -> Result<TemaKind, String> {
    capturar_default(ruta)?;
    let actual = crate::entorno::leer_ajustes(ruta)
        .ok_or_else(|| format!("no existe la configuración de Sumatra en {}", ruta.display()))?;
    let snapshot = leer_snapshot()?;
    let nuevo = aplicar_preset(&actual, &snapshot, kind, opts);
    escribir_atomico(ruta, &nuevo)?;
    Ok(kind)
}

/// Cicla default → papel → noche → default según el estado actual.
pub fn ciclar_en(ruta: &Path, opts: &OpcionesTema) -> Result<TemaKind, String> {
    capturar_default(ruta)?;
    let actual = crate::entorno::leer_ajustes(ruta)
        .ok_or_else(|| format!("no existe la configuración de Sumatra en {}", ruta.display()))?;
    let snapshot = leer_snapshot()?;
    let siguiente = clasificar(&actual, &snapshot).siguiente();
    let nuevo = aplicar_preset(&actual, &snapshot, siguiente, opts);
    escribir_atomico(ruta, &nuevo)?;
    Ok(siguiente)
}
