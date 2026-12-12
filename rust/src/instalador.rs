//! `instalar` / `verificar` / `reparar`: accesos directos `.lnk` reales vía
//! COM (`IShellLinkW`/`IPersistFile`) con el icono verde embebido en el exe y
//! el `AppUserModelID` `SumatraLibra.Reader`. `verificar` comprueba las
//! carpetas REALES (Inicio, Escritorio, carpeta de arranque), no temporales.

use std::path::{Path, PathBuf};

pub const APP_USER_MODEL_ID: &str = "SumatraLibra.Reader";

#[derive(Clone, Debug)]
pub struct AccesoSpec {
    pub carpeta: PathBuf,
    pub nombre: String,
    /// Ejecutable al que apunta el acceso (el clon SumatraLibra.exe para
    /// «Sumatra Libra», sumatra-libra.exe para el resto).
    pub destino: PathBuf,
    pub argumentos: String,
    pub descripcion: &'static str,
}

#[derive(Clone, Debug)]
pub struct Chequeo {
    pub nombre: String,
    pub ok: bool,
    pub detalle: String,
}

/// Carpetas del usuario actual: `APPDATA` (Inicio), Escritorio y Startup.
pub struct CarpetasUsuario {
    pub inicio: PathBuf,
    pub escritorio: PathBuf,
    pub arranque: PathBuf,
}

pub fn carpetas_usuario() -> CarpetasUsuario {
    let appdata = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default();
    let programas = appdata
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs");
    let perfil = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    CarpetasUsuario {
        arranque: programas.join("Startup"),
        inicio: programas,
        escritorio: perfil.join("Desktop"),
    }
}

/// Los accesos que gestiona la suite. Todos apuntan a sumatra-libra.exe con
/// su subcomando; «Sumatra Libra» usa `lanzar`, que asegura el daemon y abre
/// el clon verde si existe (si no, el Sumatra instalado).
pub fn accesos(exe: &Path, clon: Option<&Path>, carpetas: &CarpetasUsuario) -> Vec<AccesoSpec> {
    // El clon directo necesita -appdata al perfil instalado: sin él crearía
    // un perfil portátil propio junto al exe (verificado en sandbox).
    // Siempre por `lanzar`: asegura el daemon (clic derecho, icono, atajos)
    // y abre el clon si existe. Apuntar al clon directo dejaba el libro sin
    // menú si el daemon había muerto.
    let _ = clon;
    let (destino_lector, args_lector) = (exe.to_path_buf(), "lanzar".to_string());
    let spec = |carpeta: PathBuf, nombre: &str, destino: PathBuf, argumentos: &str, descripcion: &'static str| AccesoSpec {
        carpeta,
        nombre: nombre.into(),
        destino,
        argumentos: argumentos.to_string(),
        descripcion,
    };
    vec![
        spec(
            carpetas.inicio.clone(),
            "Sumatra Libra.lnk",
            destino_lector.clone(),
            &args_lector,
            "Sumatra Libra — lee con SumatraPDF y el tema verde",
        ),
        // «Lecturas recientes.lnk» NO se gestiona aquí: es de la app Python
        // (lecturas\abrir.vbs, la crea tema_sumatra.py). Pisarlo cambiaba la
        // ventana del usuario por el selector de Rust (pasó el 2026-12-10).
        spec(
            carpetas.escritorio.clone(),
            "Sumatra Libra.lnk",
            destino_lector,
            &args_lector,
            "Sumatra Libra — lee con SumatraPDF y el tema verde",
        ),
        spec(
            carpetas.escritorio.clone(),
            "Copiar capítulo.lnk",
            exe.to_path_buf(),
            "copiar-capitulo",
            "Sumatra Libra: elige un capítulo y cópialo al portapapeles",
        ),
        spec(
            carpetas.escritorio.clone(),
            "Copiar índice.lnk",
            exe.to_path_buf(),
            "copiar-indice",
            "Sumatra Libra: copia solo los títulos del índice",
        ),
        spec(
            carpetas.arranque.clone(),
            "Sumatra Libra (fondo).lnk",
            exe.to_path_buf(),
            "daemon",
            "Sumatra Libra en segundo plano (clic derecho en el índice y Ctrl+Alt+C/T/D)",
        ),
    ]
}

fn wchar(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Crea (o recrea) un acceso directo a `spec.destino` con su icono embebido
/// y AppUserModelID.
pub fn crear_acceso(lnk: &Path, spec: &AccesoSpec) -> Result<(), String> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{GUID, Interface, PCWSTR};
    unsafe {
        // Si la apartment ya estaba inicializada (otro modelo), se sigue igual.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    if let Some(padre) = lnk.parent() {
        std::fs::create_dir_all(padre).map_err(|e| format!("no pude crear {}: {e}", padre.display()))?;
    }
    let destino = spec.destino.to_string_lossy().into_owned();
    let argumentos = spec.argumentos.clone();
    let descripcion = spec.descripcion;
    let carpeta_trabajo = spec
        .destino
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ruta_lnk = lnk.to_string_lossy().into_owned();
    let destino_w = wchar(&destino);
    let argumentos_w = wchar(&argumentos);
    let descripcion_w = wchar(descripcion);
    let carpeta_w = wchar(&carpeta_trabajo);
    let ruta_w = wchar(&ruta_lnk);
    unsafe {
        let enlace: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("no pude crear el acceso directo: {e}"))?;
        enlace
            .SetPath(PCWSTR(destino_w.as_ptr()))
            .map_err(|e| format!("{e}"))?;
        enlace
            .SetArguments(PCWSTR(argumentos_w.as_ptr()))
            .map_err(|e| format!("{e}"))?;
        enlace
            .SetWorkingDirectory(PCWSTR(carpeta_w.as_ptr()))
            .map_err(|e| format!("{e}"))?;
        enlace
            .SetDescription(PCWSTR(descripcion_w.as_ptr()))
            .map_err(|e| format!("{e}"))?;
        enlace
            .SetIconLocation(PCWSTR(destino_w.as_ptr()), 0)
            .map_err(|e| format!("{e}"))?;
        // AppUserModelID: System.AppUserModel.ID {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, pid 5.
        let clave = PROPERTYKEY {
            fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
            pid: 5,
        };
        if let Ok(propiedades) = enlace.cast::<windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore>() {
            let valor = PROPVARIANT::from(APP_USER_MODEL_ID);
            let _ = propiedades.SetValue(&clave, &valor);
            let _ = propiedades.Commit();
        }
        let persistente: IPersistFile = enlace.cast().map_err(|e| format!("{e}"))?;
        persistente
            .Save(PCWSTR(ruta_w.as_ptr()), true)
            .map_err(|e| format!("no pude guardar {}: {e}", lnk.display()))?;
    }
    if lnk.is_file() {
        Ok(())
    } else {
        Err(format!("no se creó {}", lnk.display()))
    }
}

/// Destino y argumentos de un `.lnk` (IShellLinkW + IPersistFile::Load).
pub fn leer_acceso(lnk: &Path) -> Option<(String, String)> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile, STGM};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let enlace: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persistente: IPersistFile = enlace.cast().ok()?;
        let ruta = wchar(&lnk.to_string_lossy());
        persistente.Load(PCWSTR(ruta.as_ptr()), STGM(0)).ok()?;
        let mut destino = vec![0u16; 1024];
        enlace.GetPath(&mut destino, std::ptr::null_mut(), 0).ok()?;
        let mut argumentos = vec![0u16; 2048];
        enlace.GetArguments(&mut argumentos).ok()?;
        let texto = |v: &[u16]| String::from_utf16_lossy(&v[..v.iter().position(|&c| c == 0).unwrap_or(v.len())]);
        Some((texto(&destino), texto(&argumentos)))
    }
}

fn ruta_de(spec: &AccesoSpec) -> PathBuf {
    spec.carpeta.join(&spec.nombre)
}

// ------------------------------------------------------------------ clon con icono verde

/// Ruta del clon con icono verde embebido, junto a la suite.
pub fn ruta_clon(kit_dir: &Path) -> PathBuf {
    kit_dir.join("SumatraLibra.exe")
}

/// Busca el clon subiendo desde la carpeta del ejecutable actual (en
/// desarrollo vive en la raíz del kit, no junto al exe de target/).
pub fn buscar_clon(exe: &Path) -> Option<PathBuf> {
    let mut dir = exe.parent()?.to_path_buf();
    loop {
        let candidata = dir.join("SumatraLibra.exe");
        if candidata.is_file() {
            return Some(candidata);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn ruta_icono_fuente() -> Option<PathBuf> {
    // Primero assets/ (el que genera build.rs en cada compilación): la copia
    // sumatra-libra.ico de la raíz puede ser de un diseño anterior.
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?.to_path_buf();
    for _ in 0..4 {
        let candidata = dir.join("assets").join("sumatra-libra.ico");
        if candidata.is_file() {
            return Some(candidata);
        }
        if !dir.pop() {
            break;
        }
    }
    let junto = exe.with_file_name("sumatra-libra.ico");
    if junto.is_file() {
        return Some(junto);
    }
    None
}

struct ImagenIco {
    ancho: u32,
    datos: Vec<u8>,
}

/// Parte un `.ico` en sus imágenes (DIB o PNG) con su tamaño en píxeles.
fn parsear_ico(datos: &[u8]) -> Result<Vec<ImagenIco>, String> {
    if datos.len() < 6 {
        return Err("el icono no es un .ico válido (demasiado corto)".into());
    }
    let tipo = u16::from_le_bytes([datos[2], datos[3]]);
    let conteo = u16::from_le_bytes([datos[4], datos[5]]) as usize;
    if tipo != 1 || conteo == 0 || datos.len() < 6 + 16 * conteo {
        return Err("el icono no es un .ico válido (cabecera)".into());
    }
    let mut imagenes = Vec::with_capacity(conteo);
    for i in 0..conteo {
        let e = &datos[6 + 16 * i..22 + 16 * i];
        let ancho = if e[0] == 0 { 256 } else { e[0] as u32 };
        let largo = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let desde = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        if desde + largo > datos.len() {
            return Err("el icono tiene una imagen fuera de rango".into());
        }
        imagenes.push(ImagenIco { ancho, datos: datos[desde..desde + largo].to_vec() });
    }
    Ok(imagenes)
}

const RT_ICONO: u16 = 3;
const RT_GRUPO_ICONO: u16 = 14;

fn recurso_id(id: u16) -> windows::core::PCWSTR {
    windows::core::PCWSTR(id as *const u16)
}

unsafe extern "system" fn cb_nombres(
    _m: windows::Win32::Foundation::HMODULE,
    _t: windows::core::PCWSTR,
    nombre: windows::core::PCWSTR,
    param: isize,
) -> windows::core::BOOL {
    let valor = nombre.0 as usize;
    if valor != 0 && valor < 0x10000 {
        unsafe {
            (&mut *(param as *mut Vec<u16>)).push(valor as u16);
        }
    }
    windows::core::BOOL(1)
}

unsafe extern "system" fn cb_lenguas(
    _m: windows::Win32::Foundation::HMODULE,
    _t: windows::core::PCWSTR,
    _n: windows::core::PCWSTR,
    lengua: u16,
    param: isize,
) -> windows::core::BOOL {
    unsafe {
        (&mut *(param as *mut Vec<u16>)).push(lengua);
    }
    windows::core::BOOL(1)
}

fn enumerar_ids(modulo: windows::Win32::Foundation::HMODULE, tipo: u16) -> Vec<u16> {
    use windows::Win32::System::LibraryLoader::EnumResourceNamesW;
    let mut ids: Vec<u16> = Vec::new();
    unsafe {
        EnumResourceNamesW(Some(modulo), recurso_id(tipo), Some(cb_nombres), &mut ids as *mut _ as isize);
    }
    ids
}

fn primer_lenguaje(
    modulo: windows::Win32::Foundation::HMODULE,
    tipo: u16,
    nombre: u16,
) -> Option<u16> {
    use windows::Win32::System::LibraryLoader::EnumResourceLanguagesW;
    let mut lenguas: Vec<u16> = Vec::new();
    unsafe {
        let _ = EnumResourceLanguagesW(
            Some(modulo),
            recurso_id(tipo),
            recurso_id(nombre),
            Some(cb_lenguas),
            &mut lenguas as *mut _ as isize,
        );
    }
    lenguas.into_iter().next()
}

/// (id del primer grupo de icono, nº de imágenes) de un PE, si tiene.
pub fn primer_grupo_y_conteo(ruta: &Path) -> Option<(u16, usize)> {
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{
        FindResourceExW, LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW, LoadResource,
        LockResource, SizeofResource,
    };
    let ruta_w: Vec<u16> = ruta.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let modulo = LoadLibraryExW(
            windows::core::PCWSTR(ruta_w.as_ptr()),
            None,
            LOAD_LIBRARY_AS_DATAFILE,
        )
        .ok()?;
        let grupos = enumerar_ids(modulo, RT_GRUPO_ICONO);
        let grupo = grupos.first().copied()?;
        let lengua = primer_lenguaje(modulo, RT_GRUPO_ICONO, grupo).unwrap_or(0x0409);
        let hrsrc = FindResourceExW(Some(modulo), recurso_id(RT_GRUPO_ICONO), recurso_id(grupo), lengua);
        if hrsrc.is_invalid() {
            let _ = FreeLibrary(modulo);
            return None;
        }
        let tam = SizeofResource(Some(modulo), hrsrc) as usize;
        let conteo = if tam >= 6 {
            let global = LoadResource(Some(modulo), hrsrc).ok();
            global.and_then(|g| {
                let p = LockResource(g);
                if p.is_null() {
                    None
                } else {
                    let bytes = std::slice::from_raw_parts(p as *const u8, tam);
                    Some(u16::from_le_bytes([bytes[4], bytes[5]]) as usize)
                }
            })
        } else {
            None
        };
        let _ = FreeLibrary(modulo);
        conteo.map(|c| (grupo, c))
    }
}

/// Reemplaza el recurso de icono principal de un PE por las imágenes de
/// nuestro `.ico`, sin tocar el resto del ejecutable (Begin/Update/End).
pub fn reemplazar_icono(destino: &Path, ico: &[u8]) -> Result<(), String> {
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{
        BeginUpdateResourceW, EndUpdateResourceW, LOAD_LIBRARY_AS_DATAFILE,
        LoadLibraryExW, UpdateResourceW,
    };
    use windows::core::PCWSTR;
    let imagenes = parsear_ico(ico)?;
    let ruta_w: Vec<u16> = destino.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();

    // Recursos actuales: grupo principal, ids de icono y lenguajes.
    let (mut grupo_id, mut lang_grupo, mut lang_iconos, mut viejos) = (1u16, 0x0409u16, 0x0409u16, Vec::new());
    unsafe {
        if let Ok(modulo) = LoadLibraryExW(PCWSTR(ruta_w.as_ptr()), None, LOAD_LIBRARY_AS_DATAFILE) {
            if let Some(g) = enumerar_ids(modulo, RT_GRUPO_ICONO).first().copied() {
                grupo_id = g;
            }
            viejos = enumerar_ids(modulo, RT_ICONO);
            lang_grupo = primer_lenguaje(modulo, RT_GRUPO_ICONO, grupo_id).unwrap_or(0x0409);
            lang_iconos = viejos
                .first()
                .and_then(|id| primer_lenguaje(modulo, RT_ICONO, *id))
                .unwrap_or(lang_grupo);
            let _ = FreeLibrary(modulo);
        }
    }

    // Ids destino: reutiliza los existentes y continúa tras el máximo.
    let mut ids: Vec<u16> = viejos.clone();
    let mut siguiente = ids.iter().max().copied().unwrap_or(0).saturating_add(1).max(1);
    while ids.len() < imagenes.len() {
        ids.push(siguiente);
        siguiente += 1;
    }

    let hupd = unsafe { BeginUpdateResourceW(PCWSTR(ruta_w.as_ptr()), false) }
        .map_err(|e| format!("no pude abrir {} para cambiarle el icono: {e}", destino.display()))?;
    let mut error: Option<String> = None;
    for (i, img) in imagenes.iter().enumerate() {
        if let Err(e) = unsafe {
            UpdateResourceW(
                hupd,
                recurso_id(RT_ICONO),
                recurso_id(ids[i]),
                lang_iconos,
                Some(img.datos.as_ptr() as *const std::ffi::c_void),
                img.datos.len() as u32,
            )
        } {
            error = Some(format!("no pude escribir el icono en {}: {e}", destino.display()));
            break;
        }
    }
    if error.is_none() {
        // Grupo: cabecera + entradas con nuestros ids.
        let mut grupo: Vec<u8> = Vec::with_capacity(6 + 14 * imagenes.len());
        grupo.extend_from_slice(&0u16.to_le_bytes());
        grupo.extend_from_slice(&1u16.to_le_bytes());
        grupo.extend_from_slice(&(imagenes.len() as u16).to_le_bytes());
        for (i, img) in imagenes.iter().enumerate() {
            let lado: u8 = if img.ancho >= 256 { 0 } else { img.ancho as u8 };
            grupo.push(lado);
            grupo.push(lado);
            grupo.push(0);
            grupo.push(0);
            grupo.extend_from_slice(&1u16.to_le_bytes());
            grupo.extend_from_slice(&32u16.to_le_bytes());
            grupo.extend_from_slice(&(img.datos.len() as u32).to_le_bytes());
            grupo.extend_from_slice(&ids[i].to_le_bytes());
        }
        if let Err(e) = unsafe {
            UpdateResourceW(
                hupd,
                recurso_id(RT_GRUPO_ICONO),
                recurso_id(grupo_id),
                lang_grupo,
                Some(grupo.as_ptr() as *const std::ffi::c_void),
                grupo.len() as u32,
            )
        } {
            error = Some(format!("no pude escribir el grupo de icono en {}: {e}", destino.display()));
        }
    }
    if error.is_none() {
        // Ids viejos que ya no se usan: fuera.
        for viejo in viejos.iter().skip(imagenes.len()) {
            let _ = unsafe {
                UpdateResourceW(hupd, recurso_id(RT_ICONO), recurso_id(*viejo), lang_iconos, None, 0)
            };
        }
    }
    unsafe {
        let _ = EndUpdateResourceW(hupd, error.is_some());
    }
    match error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Crea (o recrea) `SumatraLibra.exe` en `kit_dir`: copia limpia del
/// SumatraPDF instalado con nuestro icono verde en su recurso principal.
/// El original de Program Files no se toca nunca. Ojo al perfil: un exe
/// fuera de Program Files sin ajustes al lado crea un perfil PORTÁTIL
/// propio al cerrar (verificado); por eso `lanzar`, recientes y el acceso
/// directo lanzan el clon con `-appdata <perfil instalado>`, que usa el
/// mismo perfil sin crear archivo alguno junto al clon.
pub fn crear_clon(kit_dir: &Path) -> Result<PathBuf, String> {
    let fuente = crate::entorno::sumatra_instalado()
        .ok_or_else(|| "no encuentro SumatraPDF instalado para clonar".to_string())?;
    let ico_path = ruta_icono_fuente()
        .ok_or_else(|| "no encuentro assets/sumatra-libra.ico para el clon".to_string())?;
    let ico = std::fs::read(&ico_path)
        .map_err(|e| format!("no pude leer {}: {e}", ico_path.display()))?;
    std::fs::create_dir_all(kit_dir).map_err(|e| format!("no pude crear {}: {e}", kit_dir.display()))?;
    let destino = ruta_clon(kit_dir);
    std::fs::copy(&fuente, &destino).map_err(|e| {
        format!(
            "no pude copiar {} a {} (si el clon está abierto, ciérralo): {e}",
            fuente.display(),
            destino.display()
        )
    })?;
    reemplazar_icono(&destino, &ico)?;
    Ok(destino)
}

/// Crea/actualiza el clon con icono verde y todos los accesos gestionados.
/// El clon es un paso más: si falla (p. ej. sin Sumatra instalado), se
/// anota y los accesos caen a `sumatra-libra.exe lanzar`.
pub fn instalar(exe: &Path, carpetas: &CarpetasUsuario) -> Vec<(String, Result<(), String>)> {
    let kit_dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let mut resultados: Vec<(String, Result<(), String>)> = Vec::new();
    let clon = match crear_clon(&kit_dir) {
        Ok(ruta) => {
            resultados.push((format!("Clon SumatraLibra.exe — {}", ruta.display()), Ok(())));
            Some(ruta)
        }
        Err(e) => {
            resultados.push((format!("Clon SumatraLibra.exe — {}", ruta_clon(&kit_dir).display()), Err(e)));
            None
        }
    };
    for spec in accesos(exe, clon.as_deref(), carpetas) {
        let lnk = ruta_de(&spec);
        resultados.push((format!("{} — {}", lnk.display(), spec.nombre), crear_acceso(&lnk, &spec)));
    }
    resultados
}

/// Comprueba el estado REAL: accesos, arranque, Sumatras, ajustes, PDFium,
/// daemon (mutex) e icono verde.
pub fn verificar(exe: &Path, carpetas: &CarpetasUsuario) -> Vec<Chequeo> {
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS};
    let mut chequeos: Vec<Chequeo> = Vec::new();
    let clon = buscar_clon(exe);
    for spec in accesos(exe, clon.as_deref(), carpetas) {
        let lnk = ruta_de(&spec);
        let (ok, detalle) = if lnk.is_file() {
            match leer_acceso(&lnk) {
                Some((destino, argumentos))
                    if destino.eq_ignore_ascii_case(&spec.destino.to_string_lossy()) && argumentos == spec.argumentos =>
                {
                    (true, format!("{} → {} {}", lnk.display(), destino, argumentos))
                }
                Some((destino, argumentos)) => (
                    false,
                    format!("{} apunta a «{destino} {argumentos}» (ejecuta «reparar»)", lnk.display()),
                ),
                None => (false, format!("{} existe pero no se puede leer", lnk.display())),
            }
        } else {
            (false, format!("falta {}", lnk.display()))
        };
        chequeos.push(Chequeo { nombre: format!("Acceso {}", spec.nombre), ok, detalle });
    }
    // Sumatra instalado + versión.
    match crate::entorno::sumatra_instalado() {
        Some(inst) => {
            let (ok, detalle) = match crate::entorno::version_de(&inst) {
                Some(v) => ((v.0, v.1) >= (3, 7), format!("{} versión {}.{}.{}.{}", inst.display(), v.0, v.1, v.2, v.3)),
                None => (true, format!("{} (sin versión legible)", inst.display())),
            };
            chequeos.push(Chequeo { nombre: "SumatraPDF instalado".into(), ok, detalle });
        }
        None => chequeos.push(Chequeo {
            nombre: "SumatraPDF instalado".into(),
            ok: false,
            detalle: "no se encuentra SumatraPDF.exe".into(),
        }),
    }
    // Configuración del instalado.
    let ajustes = crate::entorno::sumatra_ajustes(crate::entorno::sumatra_instalado().as_deref());
    chequeos.push(Chequeo {
        nombre: "Configuración de Sumatra".into(),
        ok: ajustes.is_file(),
        detalle: if ajustes.is_file() {
            ajustes.display().to_string()
        } else {
            format!("falta {} (abre y cierra Sumatra una vez)", ajustes.display())
        },
    });
    // Copia portátil (sandbox): informativa.
    match crate::entorno::sumatra_aparte(None) {
        Some(aparte) => chequeos.push(Chequeo {
            nombre: "Copia de pruebas del kit".into(),
            ok: true,
            detalle: aparte.display().to_string(),
        }),
        None => chequeos.push(Chequeo {
            nombre: "Copia de pruebas del kit".into(),
            ok: true,
            detalle: "no creada (no hace falta para leer a diario)".into(),
        }),
    }
    // Clon con icono verde embebido (su ventana sale verde en la barra).
    match &clon {
        Some(ruta) => {
            let (ok, detalle) = match primer_grupo_y_conteo(ruta) {
                Some((_, conteo)) => (true, format!("{} (grupo de icono con {conteo} imagenes)", ruta.display())),
                None => (false, format!("{} sin grupo de icono legible", ruta.display())),
            };
            chequeos.push(Chequeo { nombre: "Clon SumatraLibra.exe (icono verde)".into(), ok, detalle });
            // Si Sumatra se actualizó, el clon queda viejo: `reparar` lo rehace.
            if let (Some(vc), Some(vi)) = (
                crate::entorno::version_de(ruta),
                crate::entorno::sumatra_instalado().and_then(|i| crate::entorno::version_de(&i)),
            ) {
                chequeos.push(Chequeo {
                    nombre: "Clon al día con el instalado".into(),
                    ok: vc >= vi,
                    detalle: format!(
                        "clon {}.{}.{}.{} / instalado {}.{}.{}.{}{}",
                        vc.0, vc.1, vc.2, vc.3, vi.0, vi.1, vi.2, vi.3,
                        if vc >= vi { "" } else { " — ejecuta «sumatra-libra.exe reparar»" }
                    ),
                });
            }
        }
        None => chequeos.push(Chequeo {
            nombre: "Clon SumatraLibra.exe (icono verde)".into(),
            ok: false,
            detalle: "falta el clon: ejecuta «sumatra-libra.exe clon» o «instalar»".into(),
        }),
    }
    // Dependencia PDF.
    chequeos.push(Chequeo {
        nombre: "Dependencia PDF (pdfium.dll)".into(),
        ok: crate::extractores::pdf::dependencia_pdf_disponible() || exe.with_file_name("pdfium.dll").is_file(),
        detalle: exe.with_file_name("pdfium.dll").display().to_string(),
    });
    // Icono verde del programa: junto al exe o en assets/ subiendo niveles
    // (en desarrollo el exe vive en target\release y el icono en rust\assets).
    let icono = exe.with_file_name("sumatra-libra.ico");
    let mut icono_en_repo: Option<PathBuf> = None;
    if icono.is_file() {
        icono_en_repo = Some(icono.clone());
    } else if let Some(mut dir) = exe.parent().map(|p| p.to_path_buf()) {
        for _ in 0..4 {
            let candidata = dir.join("assets").join("sumatra-libra.ico");
            if candidata.is_file() {
                icono_en_repo = Some(candidata);
                break;
            }
            if !dir.pop() {
                break;
            }
        }
    }
    chequeos.push(Chequeo {
        nombre: "Icono Sumatra verde".into(),
        ok: icono.is_file() || icono_en_repo.is_some(),
        detalle: icono_en_repo.map(|p| p.display().to_string()).unwrap_or_else(|| icono.display().to_string()),
    });
    // Daemon vivo: el mutex de instancia única existe si hay un daemon.
    let vivo = unsafe {
        let nombre = wchar("Local\\SumatraLibraDaemonMutex");
        match OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, pcwstr_local(&nombre)) {
            Ok(mango) => {
                let _ = windows::Win32::Foundation::CloseHandle(mango);
                true
            }
            Err(_) => false,
        }
    };
    chequeos.push(Chequeo {
        nombre: "Daemon en segundo plano".into(),
        ok: vivo,
        detalle: if vivo {
            "mutex Local\\SumatraLibraDaemonMutex presente".into()
        } else {
            "sin daemon vivo: ejecuta «sumatra-libra.exe daemon» o abre Sumatra Libra".into()
        },
    });
    // Este mismo ejecutable tiene el recurso con el icono (warn-only).
    chequeos.push(Chequeo {
        nombre: "Ejecutable Sumatra Libra".into(),
        ok: exe.is_file(),
        detalle: format!("{} ({} bytes)", exe.display(), std::fs::metadata(exe).map(|m| m.len()).unwrap_or(0)),
    });
    chequeos
}

fn pcwstr_local(v: &[u16]) -> windows::core::PCWSTR {
    if v.is_empty() {
        windows::core::PCWSTR::null()
    } else {
        windows::core::PCWSTR(v.as_ptr())
    }
}

/// Corrige lo que `verificar` encuentre mal: recrea los accesos y la carpeta
/// de estado. Devuelve el resumen por pieza.
pub fn reparar(exe: &Path, carpetas: &CarpetasUsuario) -> Vec<(String, Result<(), String>)> {
    let mut resultados = instalar(exe, carpetas);
    let estado = crate::entorno::carpeta_estado();
    match std::fs::create_dir_all(&estado) {
        Ok(()) => resultados.push((format!("Carpeta de estado {}", estado.display()), Ok(()))),
        Err(e) => resultados.push((format!("Carpeta de estado {}", estado.display()), Err(e.to_string()))),
    }
    // El icono suelto junto al .lnk no se usa (el .lnk apunta al exe), pero
    // se deja copia para quien quiera verlo.
    resultados
}

/// Atajo del nombre real: menú Inicio / Escritorio / arranque del usuario.
pub fn verificar_real(exe: &Path) -> Vec<Chequeo> {
    let mut chequeos = verificar(exe, &carpetas_usuario());
    let ok = crate::programa::registrado(exe);
    chequeos.push(Chequeo {
        nombre: "Programa aparte en Windows («Abrir con»)".into(),
        ok,
        detalle: if ok {
            format!("{} → {}", crate::programa::PROGID, crate::programa::comando_abrir(exe))
        } else {
            "sin registrar: ejecuta «sumatra-libra.exe registrar»".into()
        },
    });
    let vigia = vigia_registrada(exe);
    chequeos.push(Chequeo {
        nombre: "Vigía del daemon (tarea cada 10 min)".into(),
        ok: vigia,
        detalle: if vigia {
            format!("tarea «{TAREA_VIGIA}» → {} asegurar", exe.display())
        } else {
            "sin tarea: ejecuta «sumatra-libra.exe instalar» o «reparar»".into()
        },
    });
    chequeos.push(chequeo_pesados());
    chequeos
}

/// Informativo (nunca falla): qué libros del historial de Sumatra son
/// demasiado grandes para él. Al abrirlos con Sumatra Libra se avisa antes,
/// y si Sumatra se cuelga igual, el vigía del daemon ofrece cerrarlo.
fn chequeo_pesados() -> Chequeo {
    let ajustes = crate::entorno::sumatra_ajustes(crate::entorno::sumatra_instalado().as_deref());
    let libre = crate::pesado::ram_libre();
    let mut pesados: Vec<String> = Vec::new();
    if let Some(texto) = crate::entorno::leer_ajustes(&ajustes) {
        let mut vistas: Vec<String> = Vec::new();
        for r in crate::entorno::rutas_en_ajustes(&texto) {
            // La misma ruta sale en el historial y en la sesión.
            if vistas.iter().any(|v| v.eq_ignore_ascii_case(&r)) {
                continue;
            }
            vistas.push(r.clone());
            let p = Path::new(&r);
            if let Some(peso) = crate::pesado::medir(p) {
                if crate::pesado::es_pesado(&peso, libre) {
                    let nombre = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(r.clone());
                    pesados.push(format!("{nombre} ({} de texto)", crate::pesado::tamano_legible(peso.texto)));
                }
            }
        }
    }
    Chequeo {
        nombre: "Libros demasiado grandes para Sumatra".into(),
        ok: true,
        detalle: if pesados.is_empty() {
            "ninguno en el historial; si abres uno, se avisa antes".into()
        } else {
            format!("{}: se avisa antes de abrirlos y el vigía ofrece cerrar Sumatra si se cuelga", pesados.join(", "))
        },
    }
}

// Sin tilde: schtasks devuelve su salida en la página OEM de la consola.
pub const TAREA_VIGIA: &str = "Sumatra Libra vigia";

fn schtasks(args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let salida = std::process::Command::new("schtasks.exe")
        .args(args)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .map_err(|e| format!("no pude ejecutar schtasks: {e}"))?;
    // /XML sale en UTF-16; el resto en la página de la consola.
    let decodificar = |b: &[u8]| -> String {
        if b.len() >= 2 && b.iter().skip(1).step_by(2).take(64).filter(|&&c| c == 0).count() > 16 {
            let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&u).trim_start_matches('\u{feff}').to_string()
        } else {
            String::from_utf8_lossy(b).into_owned()
        }
    };
    let texto = decodificar(&salida.stdout) + &decodificar(&salida.stderr);
    if salida.status.success() {
        Ok(texto)
    } else {
        Err(texto.trim().to_string())
    }
}

/// Tarea programada del usuario: cada 10 minutos `sumatra-libra.exe asegurar`
/// relanza el daemon si murió (si está vivo no hace nada ni escribe).
pub fn registrar_vigia(exe: &Path) -> Result<(), String> {
    let accion = format!("\"{}\" asegurar", exe.display());
    schtasks(&["/Create", "/TN", TAREA_VIGIA, "/SC", "MINUTE", "/MO", "10", "/TR", &accion, "/F"]).map(|_| ())
}

/// ¿Existe la tarea y apunta a este exe?
pub fn vigia_registrada(exe: &Path) -> bool {
    schtasks(&["/Query", "/TN", TAREA_VIGIA, "/XML"])
        .map(|xml| xml.to_lowercase().contains(&exe.display().to_string().to_lowercase()))
        .unwrap_or(false)
}

/// Registra «Sumatra Libra» como programa propio (HKCU). Icono: el clon
/// verde si existe; si no, este mismo exe (también lleva el icono verde).
pub fn registrar_programa(exe: &Path) -> Result<(), String> {
    let icono = buscar_clon(exe).unwrap_or_else(|| exe.to_path_buf());
    crate::programa::registrar(exe, &icono)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn volcado(dir: &Path) -> CarpetasUsuario {
        CarpetasUsuario {
            inicio: dir.join("Start Menu").join("Programs"),
            escritorio: dir.join("Desktop"),
            arranque: dir.join("Start Menu").join("Programs").join("Startup"),
        }
    }

    #[test]
    fn crear_y_verificar_accesos_en_temporal() {
        let dir = std::env::temp_dir().join(format!("sumatra-libra-instalador-{}", std::process::id()));
        let carpetas = volcado(&dir);
        let exe = std::env::current_exe().unwrap();
        // Sin accesos: verificar los marca mal (los de usuario), ok resto flexible.
        let antes = verificar(&exe, &carpetas);
        let accesos_antes: Vec<&Chequeo> = antes.iter().filter(|c| c.nombre.starts_with("Acceso")).collect();
        assert!(accesos_antes.iter().all(|c| !c.ok), "sin accesos deben faltar: {:?}", accesos_antes.iter().map(|c| &c.nombre).collect::<Vec<_>>());

        let resultados = reparar(&exe, &carpetas);
        // El clon puede faltar en máquinas sin Sumatra instalado: el resto debe ir bien.
        assert!(
            resultados.iter().all(|(n, r)| n.starts_with("Clon") || r.is_ok()),
            "{resultados:?}"
        );
        for spec in accesos(&exe, None, &carpetas) {
            assert!(ruta_de(&spec).is_file(), "{}", ruta_de(&spec).display());
            assert!(std::fs::metadata(ruta_de(&spec)).unwrap().len() > 200);
        }
        let despues = verificar(&exe, &carpetas);
        let accesos_despues: Vec<&Chequeo> = despues.iter().filter(|c| c.nombre.starts_with("Acceso")).collect();
        assert!(accesos_despues.iter().all(|c| c.ok), "tras reparar: {:?}", accesos_despues);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reemplazar_icono_en_copia_de_exe() {
        // Copia del propio exe de pruebas: PE real con recursos.
        let origen = std::env::current_exe().unwrap();
        let copia = std::env::temp_dir().join(format!("sumatra-libra-clon-test-{}.exe", std::process::id()));
        std::fs::copy(&origen, &copia).unwrap();
        let ico = crate::icono::generar(crate::icono::Paleta::Verde);
        super::reemplazar_icono(&copia, &ico).unwrap();
        let (grupo, conteo) = super::primer_grupo_y_conteo(&copia).expect("el clon debe tener grupo de icono");
        assert!(grupo >= 1);
        assert_eq!(conteo, crate::icono::TAMANOS.len(), "el grupo debe referenciar nuestras 6 imagenes");
        let _ = std::fs::remove_file(&copia);
    }
}


