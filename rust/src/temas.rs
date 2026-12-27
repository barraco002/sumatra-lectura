//! Presets de tema con cirugía mínima sobre `SumatraPDF-settings.txt`
//! (anexo técnico): el aspecto actual del usuario es sagrado.
//!
//! - `default`: el perfil EXACTO capturado la primera vez en
//!   `%LOCALAPPDATA%\SumatraLibra\tema-default.txt` (copia byte a byte).
//!   Volver a `default` solo restaura las claves que los presets gestionan;
//!   jamás revierte `FileStates`, historial ni favoritos.
//! - `papel`: `Theme = Light Warm` (tema nativo de la build 3.7.0.24414,
//!   validado en sandbox: se retiene sin entrada en `Themes`).
//! - `noche`: el tema oscuro del usuario (`LastDarkTheme`, si está en
//!   `Themes`) o, si no tiene, `Theme = Dark` (nativo, validado igual).
//!   Ambos solo añaden `DocumentColorsFollowTheme = smart`.
//!
//! Si el usuario cambia de tema por su cuenta, el snapshot se recaptura
//! antes del siguiente cambio: `default` es siempre su tema de ahora.
//!
//! Claves gestionadas (ninguna más): top-level `Theme`,
//! `DocumentColorsFollowTheme` y (con flags) `Scrollbars`; dentro de
//! `FixedPageUI`, `HideScrollbars` y `SelectionColor`. No se toca
//! `SelectionToolbar`, `ShowCaption`, `EBookUI`, atajos, temas del usuario
//! ni márgenes. Validado en la build 3.7.0.24414: `Scrollbars` es clave
//! top-level (`Scrollbars = overlay` se retiene con `HideScrollbars = false`;
//! `Scrollbars = smart` lo normaliza a `windows`) y `SelectionColor = #66A8C686`
//! (alfa) se retiene. Las claves inventadas acabarían tras
//! `# Settings below are not recognized by the current version`: aquí no
//! se inventa ninguna.
//!
//! Escritura atómica: temporal en el mismo directorio + `MoveFileExW`
//! con `MOVEFILE_REPLACE_EXISTING`, para que Sumatra recargue en caliente.
//!
//! Serialización entre procesos (contrato compartido con el Python de la
//! tarea 1.7): el named mutex `Local\SumatraLibraAjustes` se mantiene en
//! captura, lectura, transformación y reemplazo; antes de escribir se
//! releen los bytes crudos y se comparan con los que se transformaron,
//! con hasta 3 intentos totales. Sumatra no toma ese mutex, así que la
//! comparación también protege de escrituras suyas en mitad de la operación.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HANDLE;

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

/// Nombre del named mutex que serializa los cambios de ajustes entre
/// procesos (namespace `Local`, mismo usuario/sesión). El Python de la
/// tarea 1.7 debe abrir exactamente este nombre: `Local\SumatraLibraAjustes`.
pub const NOMBRE_MUTEX_AJUSTES: &str = "Local\\SumatraLibraAjustes";

/// Intentos totales al aplicar un tema (1 inicial + reintentos) cuando los
/// bytes crudos cambian entre la lectura/transformación y la escritura.
/// Python (1.7) usa el mismo número: 3 intentos totales, luego error sin
/// reemplazar.
pub const INTENTOS_MAXIMOS: usize = 3;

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
            TemaKind::Noche => "noche",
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
    /// Top-level `Scrollbars` (p. ej. `overlay`); None = no tocar.
    pub scrollbars: Option<String>,
    /// Aplicar `FixedPageUI.SelectionColor = #66A8C686`.
    pub seleccion: bool,
}

// ------------------------------------------------------- exclusión mutua

/// Guarda RAII del named mutex de ajustes: se crea (o se abre si ya existe)
/// y se espera sin timeout hasta adquirirlo; al caer, lo libera y cierra el
/// handle. `WAIT_ABANDONED` (el dueño anterior murió teniéndolo) también
/// cuenta como adquirido. Cualquier fallo de creación/espera es `Err`:
/// jamás se escribe ajustes «a pelo», sin exclusión.
struct GuardiaAjustes {
    mango: HANDLE,
}

impl GuardiaAjustes {
    fn adquirir() -> Result<Self, String> {
        use windows::Win32::Foundation::{CloseHandle, GetLastError, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject, INFINITE};
        use windows::core::PCWSTR;
        let nombre: Vec<u16> = NOMBRE_MUTEX_AJUSTES.encode_utf16().chain(std::iter::once(0)).collect();
        // CreateMutexW devuelve Ok igual si el mutex ya existía: el handle
        // sirve para esperar, no hace falta distinguir «creado» de «abierto».
        let mango = unsafe { CreateMutexW(None, false, PCWSTR(nombre.as_ptr())) }
            .map_err(|e| format!("no pude crear el bloqueo de ajustes ({NOMBRE_MUTEX_AJUSTES}): {e}"))?;
        match unsafe { WaitForSingleObject(mango, INFINITE) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self { mango }),
            otro => {
                let codigo = unsafe { GetLastError() }.0;
                let _ = unsafe { CloseHandle(mango) };
                Err(format!(
                    "no pude esperar el bloqueo de ajustes ({NOMBRE_MUTEX_AJUSTES}) (resultado {}, error {codigo})",
                    otro.0
                ))
            }
        }
    }
}

impl Drop for GuardiaAjustes {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::ReleaseMutex;
        unsafe {
            let _ = ReleaseMutex(self.mango);
            let _ = CloseHandle(self.mango);
        }
    }
}

// ---------------------------------------------------------------- formato

fn lineas_de(texto: &str) -> Vec<String> {
    texto.replace("\r\n", "\n").split('\n').map(|s| s.to_string()).collect()
}

const MARCADOR_NO_RECONOCIDAS: &str = "# Settings below are not recognized";

/// Posición de la línea marcador: lo que va de ahí en adelante lo ignora
/// Sumatra (se conserva, pero no se busca ni se edita).
fn indice_marcador(lineas: &[String]) -> usize {
    lineas
        .iter()
        .position(|l| l.starts_with(MARCADOR_NO_RECONOCIDAS))
        .unwrap_or(lineas.len())
}

fn hallar_bloque(lineas: &[String], nombre: &str) -> Option<(usize, usize)> {
    let limite = indice_marcador(lineas);
    let apertura = format!("{nombre} [");
    let ini = lineas[..limite].iter().position(|l| l == &apertura)?;
    // Por profundidad de corchetes: si `FixedPageUI [` quedó sin cerrar, la
    // primera línea «]» que haya puede ser la de `EBookUI` y editaríamos
    // (o borraríamos) las claves de otro bloque. Subbloques `\t[`/`\t]` y
    // bloques internos cuentan nivel.
    let mut profundidad = 0i32;
    for (i, l) in lineas.iter().enumerate().take(limite).skip(ini) {
        let t = l.trim();
        if t == "[" || t.ends_with(" [") {
            profundidad += 1;
        } else if t == "]" {
            profundidad -= 1;
            if profundidad <= 0 {
                return if i > ini { Some((ini, i)) } else { None };
            }
        }
    }
    None
}

/// ¿Hay un bloque `bloque` abierto sin cerrar antes del marcador?
fn hay_bloque_abierto(lineas: &[String], bloque: &str) -> bool {
    let limite = indice_marcador(lineas);
    let apertura = format!("{bloque} [");
    let Some(ini) = lineas[..limite].iter().position(|l| l == &apertura) else { return false };
    if hallar_bloque(lineas, bloque).is_some() {
        return false;
    }
    // Cuenta desde ini por si alguno posterior sí cierra.
    let mut profundidad = 0i32;
    for l in &lineas[ini..limite] {
        let t = l.trim();
        if t == "[" || t.ends_with(" [") {
            profundidad += 1;
        } else if t == "]" {
            profundidad -= 1;
            if profundidad <= 0 {
                return false;
            }
        }
    }
    profundidad > 0
}

fn poner_top(lineas: &mut Vec<String>, clave: &str, valor: &str) {
    let limite = indice_marcador(lineas);
    let prefijo = format!("{clave} =");
    if let Some(pos) = lineas[..limite].iter().position(|l| l.starts_with(&prefijo)) {
        lineas[pos] = format!("{clave} = {valor}");
    } else if limite < lineas.len() {
        // Insertar antes del marcador de no reconocidos para que Sumatra 3.7
        // la parsee como clave válida (al final quedaría ignorada).
        lineas.insert(limite, format!("{clave} = {valor}"));
    } else {
        if lineas.last().map(|l| l.is_empty()).unwrap_or(false) {
            lineas.pop();
        }
        lineas.push(format!("{clave} = {valor}"));
        lineas.push(String::new());
    }
}

fn quitar_top(lineas: &mut Vec<String>, clave: &str) {
    let limite = indice_marcador(lineas);
    let prefijo = format!("{clave} =");
    if let Some(pos) = lineas[..limite].iter().position(|l| l.starts_with(&prefijo)) {
        lineas.remove(pos);
    }
}

fn poner_en(lineas: &mut Vec<String>, bloque: &str, clave: &str, valor: &str) {
    let limite = indice_marcador(lineas);
    match hallar_bloque(lineas, bloque) {
        Some((ini, fin)) => {
            let prefijo = format!("\t{clave} =");
            if let Some(pos) = (ini + 1..fin).find(|&i| lineas[i].starts_with(&prefijo)) {
                lineas[pos] = format!("\t{clave} = {valor}");
            } else {
                lineas.insert(fin, format!("\t{clave} = {valor}"));
            }
        }
        None if hay_bloque_abierto(lineas, bloque) => {
            // Ya hay un `bloque [` abierto sin `]`: no anidar un segundo bloque
            // igual dentro del abierto; la clave va al final de ese bloque,
            // antes del marcador (donde Sumatra espera el cierre).
            if limite < lineas.len() {
                lineas.insert(limite, format!("\t{clave} = {valor}"));
            } else {
                while lineas.last().map(|l| l.is_empty()).unwrap_or(false) {
                    lineas.pop();
                }
                lineas.push(format!("\t{clave} = {valor}"));
            }
        }
        None if limite < lineas.len() => {
            // Bloque nuevo ANTES del marcador: después lo ignoraría Sumatra.
            let nuevas = [
                format!("{bloque} ["),
                format!("\t{clave} = {valor}"),
                "]".to_string(),
            ];
            lineas.splice(limite..limite, nuevas);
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

/// Valor de una clave top-level (`Theme = …`), si está en la zona activa.
pub fn valor_top(texto: &str, clave: &str) -> Option<String> {
    let lineas = lineas_de(texto);
    let limite = indice_marcador(&lineas);
    let prefijo = format!("{clave} = ");
    lineas[..limite]
        .iter()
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
        Some(t) if t == NOMBRE_NOCHE || t == nombre_noche(actual) => TemaKind::Noche,
        _ => TemaKind::Default,
    }
}

/// El tema oscuro que aplica `noche`: el que el usuario tiene como
/// `LastDarkTheme` si existe en `Themes`; si no, el `Dark` de fábrica.
pub fn nombre_noche(texto: &str) -> String {
    valor_top(texto, "LastDarkTheme")
        .filter(|n| {
            leer_lista(texto, "Themes").iter().any(|e| e.iter().any(|(k, v)| k == "Name" && v.trim() == n))
        })
        .unwrap_or_else(|| NOMBRE_NOCHE.to_string())
}

/// ¿El tema actual es del usuario (no lo puso ningún preset) y no es el del
/// snapshot? Entonces el snapshot quedó viejo: volver a `default` desde ahí
/// le cambiaría el tema por uno que ya había abandonado.
fn snapshot_viejo(actual: &str, snapshot: &str) -> bool {
    match valor_top(actual, "Theme") {
        Some(a) => {
            a != NOMBRE_PAPEL
                && a != NOMBRE_NOCHE
                && a != nombre_noche(actual)
                && valor_top(snapshot, "Theme").as_deref() != Some(a.as_str())
        }
        None => false,
    }
}

/// Lo último que el kit dejó aplicado en `Theme` (archivo hermano del
/// snapshot, p. ej. `tema-default.aplicado`). Permite detectar que el usuario
/// cambió el tema a mano aunque el nombre elegido coincida con un preset.
fn ruta_tema_aplicado(destino_snapshot: &Path) -> PathBuf {
    destino_snapshot.with_extension("aplicado")
}

fn leer_tema_aplicado(destino_snapshot: &Path) -> Option<String> {
    std::fs::read_to_string(ruta_tema_aplicado(destino_snapshot))
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .filter(|s| !s.is_empty())
}

/// Preset que el kit dejó aplicado la última vez (segunda línea de la
/// anotación; archivos antiguos de una sola línea devuelven None).
fn leer_estado_aplicado(destino_snapshot: &Path) -> Option<TemaKind> {
    let s = std::fs::read_to_string(ruta_tema_aplicado(destino_snapshot)).ok()?;
    match s.lines().nth(1).map(str::trim) {
        Some("default") => Some(TemaKind::Default),
        Some("papel") => Some(TemaKind::Papel),
        Some("noche") => Some(TemaKind::Noche),
        _ => None,
    }
}

/// Estado en el que está el perfil para `ciclar`/`alternar`. Si el tema
/// actual es el que el kit acaba de aplicar (`estado` + `tema`), manda ese
/// estado: así el ciclo default → papel → noche → default no se atasca
/// cuando el `default` del usuario se llama «Dark» (mismo nombre que noche).
fn estado_para_ciclo(actual: &str, snapshot: &str, destino_snapshot: &Path) -> TemaKind {
    if let (Some(est), Some(tema)) = (leer_estado_aplicado(destino_snapshot), leer_tema_aplicado(destino_snapshot)) {
        if valor_top(actual, "Theme").as_deref() == Some(tema.as_str()) {
            return est;
        }
    }
    clasificar(actual, snapshot)
}

/// Anota el tema que se va a dejar aplicado. Devuelve Err si no puede: sin
/// esta anotación, la próxima pasada tomaría el preset recién aplicado por
/// un cambio manual del usuario y lo recapturaría como `default` para
/// siempre. Si el texto aplicado no trae `Theme` (default sin clave), se
/// retira la anotación anterior para que no quede un valor rancio.
fn guardar_tema_aplicado(destino_snapshot: &Path, texto_aplicado: &str, kind: TemaKind) -> Result<(), String> {
    let ruta_aplicado = ruta_tema_aplicado(destino_snapshot);
    match valor_top(texto_aplicado, "Theme") {
        None => match std::fs::remove_file(&ruta_aplicado) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("no pude retirar la anotación de tema aplicado en {}: {e}", ruta_aplicado.display())),
        },
        Some(tema) => {
            let contenido = format!("{tema}\n{}\n", kind.etiqueta());
            let previo = std::fs::read_to_string(&ruta_aplicado).ok();
            if previo.as_deref() == Some(contenido.as_str()) {
                return Ok(());
            }
            escribir_bytes_atomico(&ruta_aplicado, contenido.as_bytes()).map_err(|e| {
                format!("no pude anotar el tema aplicado en {}: {e}", ruta_aplicado.display())
            })
        }
    }
}

/// Vuelve la anotación de tema aplicado a su valor anterior (mejor esfuerzo)
/// cuando el reemplazo de ajustes falla después de anotarla.
fn restaurar_tema_aplicado(destino_snapshot: &Path, previo: Option<Vec<u8>>) {
    let ruta_aplicado = ruta_tema_aplicado(destino_snapshot);
    match previo {
        Some(t) => {
            let _ = escribir_bytes_atomico(&ruta_aplicado, &t);
        }
        None => {
            let _ = std::fs::remove_file(&ruta_aplicado);
        }
    }
}

/// El tema actual no es el que el kit dejó aplicado: lo cambió el usuario por
/// su cuenta (aunque se llame Dark o Light Warm, nombres de preset).
fn cambio_manual_de_tema(actual: &str, destino_snapshot: &Path) -> bool {
    let Some(actual_tema) = valor_top(actual, "Theme") else { return false };
    match leer_tema_aplicado(destino_snapshot) {
        Some(aplicado) => actual_tema != aplicado,
        None => false,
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
            poner_top(&mut lineas, "Theme", &nombre_noche(actual));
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
    // snapshot y papel/noche no tocan nada. En Sumatra 3.7 `Scrollbars` es
    // clave top-level; con --scrollbars=overlay hay que poner además
    // `FixedPageUI.HideScrollbars = false`, o las barras nunca se mostrarán;
    // al volver a `default` ambos valores se restauran del snapshot (limpiando
    // cualquier `\tScrollbars` residual dentro de `FixedPageUI`).
    match &opts.scrollbars {
        Some(v) => {
            poner_top(&mut lineas, "Scrollbars", v);
            quitar_en(&mut lineas, "FixedPageUI", "Scrollbars");
            if v.eq_ignore_ascii_case("overlay") {
                poner_en(&mut lineas, "FixedPageUI", "HideScrollbars", "false");
            }
        }
        None if kind == TemaKind::Default => {
            let v = valor_top(snapshot, "Scrollbars");
            fijar_top(&mut lineas, "Scrollbars", v.as_deref());
            quitar_en(&mut lineas, "FixedPageUI", "Scrollbars");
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
/// Toma el mutex de ajustes durante toda la operación.
pub fn capturar_default(ruta: &Path) -> Result<PathBuf, String> {
    capturar_default_bloqueado(ruta, &ruta_snapshot())
}

/// Como `capturar_default` pero con la ruta del snapshot explícita (seam
/// para pruebas) y tomando el mutex de ajustes.
fn capturar_default_bloqueado(ruta: &Path, destino: &Path) -> Result<PathBuf, String> {
    let _guardia = GuardiaAjustes::adquirir()?;
    capturar_default_bajo_mutex(ruta, destino)
}

/// La captura automática, ya con el mutex tomado: solo crea el snapshot si
/// no existe; jamás sobrescribe uno presente.
fn capturar_default_bajo_mutex(ruta: &Path, destino: &Path) -> Result<PathBuf, String> {
    if destino.is_file() {
        return Ok(destino.to_path_buf());
    }
    guardar_default_bajo_mutex(ruta, destino)
}

/// Recaptura explícita del perfil actual sobre el snapshot (`tema
/// guardar-default`). Solo la invocación manual sobrescribe; la ruta
/// automática de `aplicar_en`/`ciclar_en` jamás lo hace. Toma el mismo
/// mutex de ajustes y escribe atómico (temporal + `MoveFileExW`), byte a
/// byte como estaba el archivo de ajustes.
pub fn guardar_default(ruta: &Path) -> Result<PathBuf, String> {
    guardar_default_bloqueado(ruta, &ruta_snapshot())
}

/// Como `guardar_default` pero con la ruta del snapshot explícita (seam
/// para pruebas) y tomando el mutex de ajustes.
fn guardar_default_bloqueado(ruta: &Path, destino: &Path) -> Result<PathBuf, String> {
    let _guardia = GuardiaAjustes::adquirir()?;
    guardar_default_bajo_mutex(ruta, destino)
}

/// La recaptura manual, ya con el mutex tomado: copia los bytes crudos del
/// ajustes al snapshot de forma atómica.
fn guardar_default_bajo_mutex(ruta: &Path, destino: &Path) -> Result<PathBuf, String> {
    if let Some(padre) = destino.parent() {
        std::fs::create_dir_all(padre).map_err(|e| format!("no pude crear {}: {e}", padre.display()))?;
    }
    let datos = std::fs::read(ruta)
        .map_err(|e| format!("no pude guardar tu perfil actual en {}: {e}", destino.display()))?;
    escribir_bytes_atomico(destino, &datos)?;
    Ok(destino.to_path_buf())
}

fn leer_snapshot_en(destino: &Path) -> Result<String, String> {
    crate::entorno::leer_ajustes(destino)
        .ok_or_else(|| format!("no existe tu perfil capturado en {}", destino.display()))
}

/// Bytes tal como los escribe Sumatra: BOM UTF-8 + CRLF.
fn datos_atomico(texto: &str) -> Vec<u8> {
    let crlf = texto.replace("\r\n", "\n").replace('\n', "\r\n");
    let mut datos = vec![0xEF, 0xBB, 0xBF];
    datos.extend_from_slice(crlf.as_bytes());
    datos
}

/// Escritura atómica de texto: temporal en el mismo directorio +
/// `MoveFileExW` (`MOVEFILE_REPLACE_EXISTING`), con BOM y CRLF como
/// escribe Sumatra.
pub fn escribir_atomico(ruta: &Path, texto: &str) -> Result<(), String> {
    escribir_bytes_atomico(ruta, &datos_atomico(texto))
}

/// Crea y sincroniza el temporal en la misma carpeta que `ruta`, con nombre
/// único (PID + contador para que dos hilos del mismo proceso no colisionen
/// si se llama sin el mutex). Quien llama debe reemplazarlo o borrarlo.
fn preparar_temporal(ruta: &Path, datos: &[u8]) -> Result<PathBuf, String> {
    static CONTADOR_TEMPORAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let carpeta = ruta.parent().ok_or("la configuración no tiene carpeta")?;
    std::fs::create_dir_all(carpeta).map_err(|e| format!("no pude crear {carpeta:?}: {e}"))?;
    let nombre = ruta
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "SumatraPDF-settings.txt".into());
    let n = CONTADOR_TEMPORAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporal = carpeta.join(format!(".{nombre}.tmp{}-{n}", std::process::id()));
    let resultado = (|| -> Result<(), String> {
        use std::io::Write;
        let mut f = std::fs::File::create(&temporal).map_err(|e| format!("no pude crear el temporal: {e}"))?;
        f.write_all(datos).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        Ok(())
    })();
    match resultado {
        Ok(()) => Ok(temporal),
        Err(e) => {
            let _ = std::fs::remove_file(&temporal);
            Err(e)
        }
    }
}

/// Reemplaza `ruta` por el temporal ya escrito y sincronizado. Si falla, el
/// temporal lo borra quien llama.
fn reemplazar_temporal(temporal: &Path, ruta: &Path) -> Result<(), String> {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
    use windows::core::PCWSTR;
    let origen: Vec<u16> = temporal.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let destino: Vec<u16> = ruta.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { MoveFileExW(PCWSTR(origen.as_ptr()), PCWSTR(destino.as_ptr()), MOVEFILE_REPLACE_EXISTING) }
        .map_err(|e| format!("no pude reemplazar {}: {e}", ruta.display()))
}

/// Escritura atómica de bytes crudos (la usan el ajustes y la recaptura
/// manual del snapshot, byte a byte): temporal + `MoveFileExW`.
fn escribir_bytes_atomico(ruta: &Path, datos: &[u8]) -> Result<(), String> {
    let temporal = preparar_temporal(ruta, datos)?;
    if let Err(e) = reemplazar_temporal(&temporal, ruta) {
        let _ = std::fs::remove_file(&temporal);
        return Err(e);
    }
    Ok(())
}

/// Aplica `kind` capturando antes el perfil actual si es la primera vez.
/// Mantiene el named mutex de ajustes de principio a fin y, antes de
/// reemplazar, compara los bytes crudos: si otro escritor (Sumatra u otro
/// que no tome el mutex) cambió el archivo entre la transformación y la
/// escritura, retransforma sobre la versión fresca hasta
/// `INTENTOS_MAXIMOS` intentos totales y luego devuelve error sin
/// reemplazar.
pub fn aplicar_en(ruta: &Path, kind: TemaKind, opts: &OpcionesTema) -> Result<TemaKind, String> {
    aplicar_o_ciclar_bloqueado(ruta, &ruta_snapshot(), ModoTema::Fijo(kind, opts), &mut |_| {})
}

/// Cicla default → papel → noche → default según el estado actual, con el
/// mismo mutex y los mismos reintentos que `aplicar_en`.
pub fn ciclar_en(ruta: &Path, opts: &OpcionesTema) -> Result<TemaKind, String> {
    aplicar_o_ciclar_bloqueado(ruta, &ruta_snapshot(), ModoTema::Ciclar(opts), &mut |_| {})
}

/// Alterna entre el tema del usuario y noche (botón «Noche»).
pub fn alternar_en(ruta: &Path, opts: &OpcionesTema) -> Result<TemaKind, String> {
    aplicar_o_ciclar_bloqueado(ruta, &ruta_snapshot(), ModoTema::Alternar(opts), &mut |_| {})
}

/// Qué hacer en `aplicar_o_ciclar_*`: un preset fijo o avanzar el ciclo
/// según el estado leído (en cada intento, sobre el contenido fresco).
#[derive(Clone, Copy)]
enum ModoTema<'a> {
    Fijo(TemaKind, &'a OpcionesTema),
    Ciclar(&'a OpcionesTema),
    /// Entre el tema del usuario y noche, sin pasar por papel (botón «Noche»).
    Alternar(&'a OpcionesTema),
}

/// Aplica/cicla tomando el mutex de ajustes durante toda la operación.
/// `gancho` corre tras transformar cada intento y antes de la comparación
/// de bytes: en producción es un no-op; las pruebas lo usan para simular
/// al escritor concurrente que no toma el mutex.
fn aplicar_o_ciclar_bloqueado(
    ruta: &Path,
    destino_snapshot: &Path,
    modo: ModoTema,
    gancho: &mut dyn FnMut(usize),
) -> Result<TemaKind, String> {
    let _guardia = GuardiaAjustes::adquirir()?;
    aplicar_o_ciclar_bajo_mutex(ruta, destino_snapshot, modo, gancho)
}

/// El bucle ya con el mutex tomado: captura inicial si falta, y por intento
/// lee bytes crudos, lee el snapshot, transforma, relee y compara; solo
/// escribe si los bytes releídos son los mismos que se transformaron. Si el
/// texto transformado es idéntico al actual, devuelve sin escribir.
fn aplicar_o_ciclar_bajo_mutex(
    ruta: &Path,
    destino_snapshot: &Path,
    modo: ModoTema,
    gancho: &mut dyn FnMut(usize),
) -> Result<TemaKind, String> {
    capturar_default_bajo_mutex(ruta, destino_snapshot)?;
    for intento in 1..=INTENTOS_MAXIMOS {
        let bytes_actuales = leer_bytes_ajustes(ruta)?;
        let actual = crate::entorno::decode_text_like_python(&bytes_actuales)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let guardado = leer_snapshot_en(destino_snapshot)?;
        // Con anotación `.aplicado` (kit moderno) manda solo `actual != último
        // aplicado`: la heurística por nombres (`snapshot_viejo`) confundía
        // como «tema propio nuevo» un noche del kit tras cambiar LastDarkTheme
        // y sobrescribía el snapshot del usuario con su tema oscuro. La
        // heurística solo se usa en la primera pasada (sin anotación).
        let recapturar = if leer_tema_aplicado(destino_snapshot).is_some() {
            cambio_manual_de_tema(&actual, destino_snapshot)
        } else {
            snapshot_viejo(&actual, &guardado)
        };
        let snapshot = if recapturar { actual.clone() } else { guardado };
        let estado_base = if recapturar {
            clasificar(&actual, &snapshot)
        } else {
            estado_para_ciclo(&actual, &snapshot, destino_snapshot)
        };
        let (kind, nuevo) = match modo {
            ModoTema::Fijo(kind, opts) => (kind, aplicar_preset(&actual, &snapshot, kind, opts)),
            ModoTema::Ciclar(opts) => {
                let siguiente = estado_base.siguiente();
                (siguiente, aplicar_preset(&actual, &snapshot, siguiente, opts))
            }
            ModoTema::Alternar(opts) => {
                let otro = match estado_base {
                    TemaKind::Noche => TemaKind::Default,
                    _ => TemaKind::Noche,
                };
                (otro, aplicar_preset(&actual, &snapshot, otro, opts))
            }
        };
        // Si hay que escribir, el temporal se crea y sincroniza ANTES de
        // comparar los bytes frescos: si Sumatra (que no toma el mutex) guarda
        // durante esa escritura, la relectura lo detecta y se reintenta. Antes
        // la comparación iba seguida de crear+escribir+sincronizar el temporal,
        // y una escritura de Sumatra en ese hueco se pisaba sin reintento.
        let necesita_escritura = nuevo != actual;
        let temporal = if necesita_escritura {
            Some(preparar_temporal(ruta, &datos_atomico(&nuevo))?)
        } else {
            None
        };
        gancho(intento);
        let intacto = std::fs::read(ruta).map(|frescos| frescos == bytes_actuales).unwrap_or(false);
        if !intacto {
            if let Some(t) = &temporal {
                let _ = std::fs::remove_file(t);
            }
            if intento == INTENTOS_MAXIMOS {
                return Err(format!(
                    "la configuración cambió mientras se aplicaba el tema ({INTENTOS_MAXIMOS} intentos); no se reemplazó {}",
                    ruta.display()
                ));
            }
            continue;
        }
        if recapturar {
            if let Err(e) = escribir_bytes_atomico(destino_snapshot, &bytes_actuales) {
                if let Some(t) = &temporal {
                    let _ = std::fs::remove_file(t);
                }
                return Err(e);
            }
        }
        // Rechequeo justo antes de reemplazar: la escritura del snapshot ha
        // podido dar tiempo a que Sumatra guardara lo suyo, y su guardado no
        // debe pisarse sin reintento.
        if temporal.is_some() {
            let intacto_ahora = std::fs::read(ruta).map(|frescos| frescos == bytes_actuales).unwrap_or(false);
            if !intacto_ahora {
                if let Some(t) = &temporal {
                    let _ = std::fs::remove_file(t);
                }
                if intento == INTENTOS_MAXIMOS {
                    return Err(format!(
                        "la configuración cambió mientras se aplicaba el tema ({INTENTOS_MAXIMOS} intentos); no se reemplazó {}",
                        ruta.display()
                    ));
                }
                continue;
            }
        }
        // La anotación de tema aplicado se persiste ANTES de reemplazar los
        // ajustes y su error aborta sin tocarlos; si el reemplazo falla, se
        // revierte la anotación a su valor anterior.
        let aplicado_previo = std::fs::read(ruta_tema_aplicado(destino_snapshot)).ok();
        if let Err(e) = guardar_tema_aplicado(destino_snapshot, &nuevo, kind) {
            if let Some(t) = &temporal {
                let _ = std::fs::remove_file(t);
            }
            return Err(e);
        }
        // Sin cambio: el texto transformado es idéntico al actual
        // decodificado; no escribir (ni tocar el mtime).
        if let Some(t) = temporal {
            if let Err(e) = reemplazar_temporal(&t, ruta) {
                let _ = std::fs::remove_file(&t);
                restaurar_tema_aplicado(destino_snapshot, aplicado_previo);
                return Err(e);
            }
        }
        return Ok(kind);
    }
    unreachable!("el último intento siempre devuelve Ok o Err")
}

fn leer_bytes_ajustes(ruta: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(ruta)
        .map_err(|_| format!("no existe la configuración de Sumatra en {}", ruta.display()))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};

    const AJUSTES: &str = "Theme = Material claro\nDocumentColorsFollowTheme = smart\nFileStates [\n\t[\n\t\tFilePath = C:\\libros\\uno.epub\n\t\tPageNo = bm:2:3:4\n\t\tPageCount = 0\n\t]\n]\nUiLanguage = es\n";

    fn dir_unico(nombre: &str) -> PathBuf {
        static CONTADOR: AtomicU64 = AtomicU64::new(0);
        let n = CONTADOR.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir()
            .join(format!("sumatra-libra-temas-{nombre}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Escritor ajeno (como Sumatra, que no toma nuestro mutex): inserta una
    /// entrada `FilePath` nueva en `FileStates` escribiendo el archivo tal
    /// cual. Sirve de gancho entre la transformación y la escritura.
    fn insertar_filepath(ruta: &Path, libro: &str) {
        let texto = crate::entorno::leer_ajustes(ruta).expect("ajustes legibles");
        let bloque = format!("\t[\n\t\tFilePath = C:\\libros\\{libro}\n\t\tPageNo = bm:9:9:9\n\t]\n");
        let actualizado = texto.replace("\t]\n]\n", &format!("\t]\n{bloque}]\n"));
        assert!(actualizado != texto, "la inserción debe cambiar el contenido");
        std::fs::write(ruta, actualizado).unwrap();
    }

    fn sin_temporales(dir: &Path) {
        assert!(
            !dir.read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".tmp")),
            "sin temporales huérfanos en {dir:?}"
        );
    }

    #[test]
    fn reintento_conserva_filepath_insertada_entre_transformacion_y_escritura() {
        let dir = dir_unico("reintento");
        let ruta = dir.join("SumatraPDF-settings.txt");
        let snapshot = dir.join("tema-default.txt");
        std::fs::write(&ruta, AJUSTES).unwrap();
        std::fs::write(&snapshot, AJUSTES).unwrap();

        // En el primer intento, otro escritor inserta un FilePath ENTRE la
        // transformación y la escritura: debe detectarse, retransformar
        // sobre la versión fresca y conservar la entrada.
        let ruta_gancho = ruta.clone();
        let intentos = Cell::new(0usize);
        let intentos_ref = &intentos;
        let mut gancho = |intento: usize| {
            intentos_ref.set(intento);
            if intento == 1 {
                insertar_filepath(&ruta_gancho, "insertado.epub");
            }
        };
        let resultado = aplicar_o_ciclar_bloqueado(
            &ruta,
            &snapshot,
            ModoTema::Fijo(TemaKind::Papel, &OpcionesTema::default()),
            &mut gancho,
        );
        assert_eq!(resultado.unwrap(), TemaKind::Papel);
        assert_eq!(intentos.get(), 2, "el primer intento detecta el cambio y hay un segundo");

        let leido = crate::entorno::leer_ajustes(&ruta).unwrap();
        assert!(leido.contains("insertado.epub"), "la entrada insertada se conserva: {leido}");
        assert!(leido.contains("uno.epub"), "la entrada original se conserva: {leido}");
        assert!(leido.contains("Theme = Light Warm"), "el tema se aplicó sobre la versión fresca: {leido}");
        assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), AJUSTES, "snapshot intacto");
        sin_temporales(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tres_intentos_agotados_devuelve_error_sin_reemplazar() {
        let dir = dir_unico("agotados");
        let ruta = dir.join("SumatraPDF-settings.txt");
        let snapshot = dir.join("tema-default.txt");
        std::fs::write(&ruta, AJUSTES).unwrap();
        std::fs::write(&snapshot, AJUSTES).unwrap();

        // El archivo cambia en CADA intento: al agotar los 3 intentos totales
        // debe devolver error y no reemplazar lo último que escribió el otro.
        let ruta_gancho = ruta.clone();
        let intentos = Cell::new(0usize);
        let intentos_ref = &intentos;
        let mut gancho = |intento: usize| {
            intentos_ref.set(intento);
            insertar_filepath(&ruta_gancho, &format!("insertado{intento}.epub"));
        };
        let resultado = aplicar_o_ciclar_bloqueado(
            &ruta,
            &snapshot,
            ModoTema::Fijo(TemaKind::Noche, &OpcionesTema::default()),
            &mut gancho,
        );
        let error = resultado.expect_err("con cambios en cada intento debe agotar y fallar");
        assert!(error.contains("no se reemplazó"), "mensaje claro: {error}");
        assert_eq!(intentos.get(), INTENTOS_MAXIMOS, "exactamente {INTENTOS_MAXIMOS} intentos totales");

        let leido = crate::entorno::leer_ajustes(&ruta).unwrap();
        assert!(leido.contains("insertado3.epub"), "queda la última versión ajena: {leido}");
        assert!(leido.contains("Theme = Material claro"), "el tema NO se aplicó: {leido}");
        assert!(!leido.contains("Theme = Dark"), "el tema NO se aplicó: {leido}");
        assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), AJUSTES, "snapshot intacto");
        sin_temporales(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn captura_no_sobrescribe_y_guardar_manual_sobrescribe_byte_a_byte() {
        let dir = dir_unico("captura");
        let ruta = dir.join("SumatraPDF-settings.txt");
        let snapshot = dir.join("tema-default.txt");
        // Bytes tal cual los escribe Sumatra (BOM UTF-8 + CRLF).
        let original: Vec<u8> = {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(AJUSTES.replace('\n', "\r\n").as_bytes());
            v
        };
        std::fs::write(&ruta, &original).unwrap();

        // Primera captura: copia byte a byte.
        capturar_default_bloqueado(&ruta, &snapshot).unwrap();
        assert_eq!(std::fs::read(&snapshot).unwrap(), original, "la captura es byte a byte");

        // La captura automática jamás sobrescribe un snapshot existente…
        let nuevo: Vec<u8> = b"\xEF\xBB\xBFTheme = Dark\r\nUiLanguage = en\r\n".to_vec();
        std::fs::write(&ruta, &nuevo).unwrap();
        capturar_default_bloqueado(&ruta, &snapshot).unwrap();
        assert_eq!(std::fs::read(&snapshot).unwrap(), original, "la captura automática no sobrescribe");

        // …pero la manual (guardar-default), bajo el mismo mutex, sí: atómica
        // y byte a byte.
        guardar_default_bloqueado(&ruta, &snapshot).unwrap();
        assert_eq!(std::fs::read(&snapshot).unwrap(), nuevo, "guardar-default recaptura byte a byte");
        sin_temporales(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const CON_NOCHE_PROPIA: &str = "Theme = Sumatra Libra\nLastDarkTheme = Sumatra Libra noche\nDocumentColorsFollowTheme = smart\nThemes [\n\t[\n\t\tName = Sumatra Libra\n\t]\n\t[\n\t\tName = Sumatra Libra noche\n\t]\n]\nUiLanguage = es\n";

    /// El usuario cambió de tema después de la primera captura (snapshot con
    /// «Word»): ir a noche y volver debe devolver SU tema de ahora, y noche
    /// es su tema oscuro, no el `Dark` de fábrica.
    #[test]
    fn noche_y_vuelta_respeta_el_tema_actual_y_el_oscuro_propio() {
        let dir = dir_unico("noche-propia");
        let ruta = dir.join("SumatraPDF-settings.txt");
        let snapshot = dir.join("tema-default.txt");
        std::fs::write(&ruta, CON_NOCHE_PROPIA).unwrap();
        std::fs::write(&snapshot, "Theme = Word\nDocumentColorsFollowTheme = off\n").unwrap();
        let opts = OpcionesTema::default();
        let alternar = || aplicar_o_ciclar_bloqueado(&ruta, &snapshot, ModoTema::Alternar(&opts), &mut |_| {}).unwrap();
        let tema = || valor_top(&crate::entorno::leer_ajustes(&ruta).unwrap(), "Theme").unwrap();
        assert_eq!(alternar(), TemaKind::Noche);
        assert_eq!(tema(), "Sumatra Libra noche");
        assert_eq!(alternar(), TemaKind::Default);
        assert_eq!(tema(), "Sumatra Libra");
        let leido = crate::entorno::leer_ajustes(&ruta).unwrap();
        assert_eq!(valor_top(&leido, "DocumentColorsFollowTheme").as_deref(), Some("smart"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sin_tema_oscuro_propio_noche_es_dark() {
        assert_eq!(nombre_noche(AJUSTES), NOMBRE_NOCHE);
        assert_eq!(nombre_noche("LastDarkTheme = Borrado\nThemes [\n]\n"), NOMBRE_NOCHE);
        assert_eq!(nombre_noche(CON_NOCHE_PROPIA), "Sumatra Libra noche");
    }

    #[test]
    fn lo_que_va_tras_el_marcador_no_se_lee_ni_se_escribe() {
        let base = "Theme = Material claro\n# Settings below are not recognized by the current version\nTheme = Dark\nFixedPageUI [\n\tSelectionColor = #111111\n]\n";
        // Una clave huérfana tras el marcador no cuenta: manda la de antes.
        assert_eq!(valor_top(base, "Theme").as_deref(), Some("Material claro"));
        assert_eq!(valor_en(base, "FixedPageUI", "SelectionColor"), None);
        // Bloque nuevo: se inserta ANTES del marcador (después lo ignoraría Sumatra).
        let opts = OpcionesTema { scrollbars: None, seleccion: true };
        let t = aplicar_preset(base, base, TemaKind::Papel, &opts);
        let pos_marcador = t.find(MARCADOR_NO_RECONOCIDAS).unwrap();
        let pos_seleccion = t.find("SelectionColor = #66A8C686").unwrap();
        let pos_bloque = t.find("FixedPageUI [").unwrap();
        assert!(pos_bloque < pos_marcador && pos_seleccion < pos_marcador, "{t}");
        assert_eq!(valor_en(&t, "FixedPageUI", "SelectionColor").as_deref(), Some("#66A8C686"));
        // La cola original (ignorada) se conserva intacta.
        assert!(t.contains("# Settings below are not recognized by the current version\nTheme = Dark\nFixedPageUI [\n\tSelectionColor = #111111\n]\n"), "{t}");
        // Clave top-level nueva también antes del marcador.
        let t2 = aplicar_preset(base, base, TemaKind::Papel, &OpcionesTema { scrollbars: Some("overlay".into()), seleccion: false });
        let pos_scroll = t2.find("Scrollbars = overlay").unwrap();
        assert!(pos_scroll < t2.find(MARCADOR_NO_RECONOCIDAS).unwrap(), "{t2}");
    }

    #[test]
    fn el_temporal_se_prepara_aparte_y_solo_reemplaza_al_final() {
        let dir = dir_unico("temporal");
        let ruta = dir.join("SumatraPDF-settings.txt");
        std::fs::write(&ruta, b"viejo").unwrap();
        let temporal = preparar_temporal(&ruta, b"nuevo").unwrap();
        // Mientras el temporal se escribe/sincroniza, el destino no se toca.
        assert_eq!(std::fs::read(&ruta).unwrap(), b"viejo");
        assert!(temporal.is_file());
        reemplazar_temporal(&temporal, &ruta).unwrap();
        assert_eq!(std::fs::read(&ruta).unwrap(), b"nuevo");
        sin_temporales(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn si_falla_anotar_aplicado_no_toca_ajustes_ni_deja_temporal() {
        let dir = dir_unico("aplicado-falla");
        let ruta = dir.join("SumatraPDF-settings.txt");
        let snapshot = dir.join("tema-default.txt");
        std::fs::write(&ruta, AJUSTES).unwrap();
        std::fs::write(&snapshot, AJUSTES).unwrap();
        // La ruta de la anotación es un directorio: escribirla debe fallar.
        std::fs::create_dir(dir.join("tema-default.aplicado")).unwrap();
        let opts = OpcionesTema::default();
        let resultado = aplicar_o_ciclar_bloqueado(&ruta, &snapshot, ModoTema::Fijo(TemaKind::Papel, &opts), &mut |_| {});
        let error = resultado.expect_err("sin anotación no se debe aplicar el tema en silencio");
        assert!(error.contains("tema aplicado"), "{error}");
        let leido = crate::entorno::leer_ajustes(&ruta).unwrap();
        assert!(leido.contains("Theme = Material claro"), "ajustes intactos: {leido}");
        assert!(!leido.contains("Light Warm"));
        sin_temporales(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cambiar_lastdarktheme_con_noche_puesta_no_pisa_el_snapshot() {
        let dir = dir_unico("lastdarktheme");
        let ruta = dir.join("SumatraPDF-settings.txt");
        let snapshot = dir.join("tema-default.txt");
        let base = "Theme = MiTema\nLastDarkTheme = OscA\nDocumentColorsFollowTheme = smart\nThemes [\n\t[\n\t\tName = MiTema\n\t]\n\t[\n\t\tName = OscA\n\t]\n\t[\n\t\tName = OscB\n\t]\n]\n";
        std::fs::write(&ruta, base).unwrap();
        std::fs::write(&snapshot, base).unwrap();
        let opts = OpcionesTema::default();
        let aplicar = |modo| aplicar_o_ciclar_bloqueado(&ruta, &snapshot, modo, &mut |_| {}).unwrap();
        aplicar(ModoTema::Fijo(TemaKind::Noche, &opts));
        assert_eq!(valor_top(&crate::entorno::leer_ajustes(&ruta).unwrap(), "Theme").as_deref(), Some("OscA"));
        // Cambia LastDarkTheme a OscB mientras sigue puesto OscA: vuelve a default.
        let cambiado = crate::entorno::leer_ajustes(&ruta).unwrap().replace("LastDarkTheme = OscA", "LastDarkTheme = OscB");
        std::fs::write(&ruta, cambiado).unwrap();
        aplicar(ModoTema::Fijo(TemaKind::Default, &opts));
        assert_eq!(
            valor_top(&crate::entorno::leer_ajustes(&ruta).unwrap(), "Theme").as_deref(),
            Some("MiTema"),
            "default restaura MiTema y no recaptura el tema oscuro OscA"
        );
        assert!(crate::entorno::leer_ajustes(&snapshot).unwrap().contains("Theme = MiTema"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ciclo_y_alternar_no_se_atascan_si_default_se_llama_dark() {
        let dir = dir_unico("default-dark");
        let ruta = dir.join("SumatraPDF-settings.txt");
        let snapshot = dir.join("tema-default.txt");
        let base = "Theme = Dark\nDocumentColorsFollowTheme = off\nLastDarkTheme = Dark\n";
        std::fs::write(&ruta, base).unwrap();
        std::fs::write(&snapshot, base).unwrap();
        let opts = OpcionesTema::default();
        let dcft = |_: &str| {
            valor_top(&crate::entorno::leer_ajustes(&ruta).unwrap(), "DocumentColorsFollowTheme")
                .unwrap_or_default()
        };
        // Papel (smart) -> Noche -> Default (debe volver a off, no quedarse en smart).
        aplicar_o_ciclar_bloqueado(&ruta, &snapshot, ModoTema::Fijo(TemaKind::Papel, &opts), &mut |_| {}).unwrap();
        assert_eq!(dcft(""), "smart");
        aplicar_o_ciclar_bloqueado(&ruta, &snapshot, ModoTema::Ciclar(&opts), &mut |_| {}).unwrap();
        assert_eq!(
            valor_top(&crate::entorno::leer_ajustes(&ruta).unwrap(), "Theme").as_deref(),
            Some("Dark")
        );
        aplicar_o_ciclar_bloqueado(&ruta, &snapshot, ModoTema::Ciclar(&opts), &mut |_| {}).unwrap();
        // Tras noche, ciclar va a default: DCFT vuelve a «off» del snapshot.
        assert_eq!(dcft(""), "off", "el ciclo debe pasar por default (off) tras noche, no saltar a papel");
        aplicar_o_ciclar_bloqueado(&ruta, &snapshot, ModoTema::Ciclar(&opts), &mut |_| {}).unwrap();
        assert_eq!(dcft(""), "smart", "desde default cicla a papel (smart)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bloque_sin_cerrar_no_toca_el_bloque_siguiente() {
        let t = "Theme = X\nFixedPageUI [\n\tTextColor = #000000\nEBookUI [\n\tSelectionColor = #123456\n]\n# Settings below are not recognized by the current version\n";
        // FixedPageUI no se cierra en EBookUI: nunca se sobrescribe EBookUI.SelectionColor.
        let salida = aplicar_preset(t, t, TemaKind::Default, &OpcionesTema { scrollbars: None, seleccion: true });
        assert!(salida.contains("\tSelectionColor = #123456"), "EBookUI intacto: {salida}");
        assert_eq!(salida.matches("FixedPageUI [").count(), 1, "no se anida un segundo FixedPageUI: {salida}");
    }

    #[test]
    fn tema_elegido_a_mano_con_nombre_de_preset_se_recaptura() {
        let dir = dir_unico("manual-preset");
        let ruta = dir.join("SumatraPDF-settings.txt");
        let snapshot = dir.join("tema-default.txt");
        std::fs::write(&ruta, AJUSTES).unwrap();
        std::fs::write(&snapshot, AJUSTES).unwrap();
        let opts = OpcionesTema::default();
        let aplicar = |kind| {
            aplicar_o_ciclar_bloqueado(&ruta, &snapshot, ModoTema::Fijo(kind, &opts), &mut |_| {}).unwrap()
        };
        // El kit aplica Papel (queda anotado como último tema aplicado).
        aplicar(TemaKind::Papel);
        // El usuario cambia a mano a «Dark» (nombre del preset Noche).
        let a_mano = crate::entorno::leer_ajustes(&ruta).unwrap().replace("Theme = Light Warm", "Theme = Dark");
        std::fs::write(&ruta, a_mano.clone()).unwrap();
        // «default» debe respetar SU tema de ahora (Dark) y recapturar el snapshot.
        aplicar(TemaKind::Default);
        let leido = crate::entorno::leer_ajustes(&ruta).unwrap();
        assert!(leido.contains("Theme = Dark"), "no debe volver al Material viejo: {leido}");
        assert!(crate::entorno::leer_ajustes(&snapshot).unwrap().contains("Theme = Dark"), "snapshot recapturado");
        sin_temporales(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
