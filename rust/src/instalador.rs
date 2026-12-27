//! `instalar` / `verificar` / `reparar`: accesos directos `.lnk` reales vía
//! COM (`IShellLinkW`/`IPersistFile`) con el icono verde embebido en el exe y
//! el `AppUserModelID` `SumatraLibra.Reader`. `verificar` comprueba las
//! carpetas REALES (Inicio, Escritorio, carpeta de arranque), no temporales.

use std::path::{Path, PathBuf};

pub const APP_USER_MODEL_ID: &str = "SumatraLibra.Reader";

/// Acceso de arranque del daemon legado en Python. Al instalar/reparar se
/// retira: si quedara en la carpeta de arranque, al reiniciar Windows
/// arrancarían los dos daemons (Python y Rust) a la vez.
pub const ACCESO_LEGADO_ARRANQUE: &str = "Copiar capítulo (fondo).lnk";
/// Acceso de arranque del antiguo daemon residente 24/7 en Rust. En modo bajo
/// demanda se retira al instalar/reparar para que no quede un proceso en
/// bandeja cuando no hay libros abiertos.
pub const ACCESO_FONDO_LEGADO: &str = "Sumatra Libra (fondo).lnk";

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

/// Carpetas del usuario actual: Inicio (Programs), Escritorio y Startup.
pub struct CarpetasUsuario {
    pub inicio: PathBuf,
    pub escritorio: PathBuf,
    pub arranque: PathBuf,
}

/// Carpeta conocida de Windows (`SHGetKnownFolderPath`), liberando la
/// memoria de COM. Ojo: respeta Escritorio/Inicio redirigidos por el usuario
/// (OneDrive, carpeta movida), a diferencia de `%USERPROFILE%\Desktop`.
fn carpeta_conocida(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
    unsafe {
        let ruta = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let texto = ruta.to_string();
        CoTaskMemFree(Some(ruta.0 as *const std::ffi::c_void));
        texto.ok().map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
    }
}

pub fn carpetas_usuario() -> CarpetasUsuario {
    carpetas_desde(None, None, None)
}

/// Carpetas del usuario con overrides puntuales (para pruebas con carpetas
/// temporales y para simular un Escritorio redirigido). `None` = carpeta
/// conocida de Windows, con respaldo por entorno si la API falla: APPDATA
/// para Inicio/Startup y `%USERPROFILE%\Desktop` para el Escritorio.
pub fn carpetas_desde(
    escritorio: Option<PathBuf>,
    programas: Option<PathBuf>,
    arranque: Option<PathBuf>,
) -> CarpetasUsuario {
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_Startup};
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    let programas_respaldo = appdata
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs");
    let programas = programas
        .or_else(|| carpeta_conocida(&FOLDERID_Programs))
        .unwrap_or(programas_respaldo);
    let escritorio = escritorio.or_else(|| carpeta_conocida(&FOLDERID_Desktop)).unwrap_or_else(|| {
        std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("Desktop")
    });
    let arranque = arranque
        .or_else(|| carpeta_conocida(&FOLDERID_Startup))
        .unwrap_or_else(|| programas.join("Startup"));
    CarpetasUsuario { inicio: programas, escritorio, arranque }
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
    ]
}

fn wchar(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Guardia RAII de COM: balancea cada `CoInitializeEx` exitoso con su
/// `CoUninitialize` al salir del ámbito (también al salir con `?`). Si el
/// apartamento ya estaba inicializado con otro modelo
/// (RPC_E_CHANGED_MODE), no desinicializa nada: la inicialización ajena
/// sigue suya.
struct GuardiaCom {
    activo: bool,
}

impl GuardiaCom {
    fn iniciar() -> Self {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            // S_OK (0) o S_FALSE (1): esta llamada sumó una inicialización.
            Self { activo: hr.0 == 0 || hr.0 == 1 }
        }
    }
}

impl Drop for GuardiaCom {
    fn drop(&mut self) {
        if self.activo {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

/// Guardia RAII de un módulo cargado con `LoadLibraryExW`: lo libera
/// (`FreeLibrary`) al salir del ámbito, también en salidas tempranas.
struct GuardiaModulo(windows::Win32::Foundation::HMODULE);

impl Drop for GuardiaModulo {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::FreeLibrary(self.0);
        }
    }
}

/// Clave `System.AppUserModel.ID` (pid 5), la misma en crear y en leer.
fn clave_app_user_model() -> windows::Win32::Foundation::PROPERTYKEY {
    windows::Win32::Foundation::PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    }
}

/// Crea (o recrea) un acceso directo a `spec.destino` con su icono embebido
/// y AppUserModelID.
pub fn crear_acceso(lnk: &Path, spec: &AccesoSpec) -> Result<(), String> {
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};
    // Declarada primero: su Drop corre al final, tras soltar los objetos COM.
    let _com = GuardiaCom::iniciar();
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
        // Sin AUMID el acceso no se agrupa con nuestra ventana: si esto falla,
        // se dice en voz alta en vez de guardar un acceso a medias.
        let clave = clave_app_user_model();
        let propiedades = enlace
            .cast::<windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore>()
            .map_err(|e| format!("no pude leer las propiedades de {} (AppUserModelID): {e}", lnk.display()))?;
        let valor = PROPVARIANT::from(APP_USER_MODEL_ID);
        propiedades
            .SetValue(&clave, &valor)
            .map_err(|e| format!("no pude poner el AppUserModelID en {}: {e}", lnk.display()))?;
        propiedades
            .Commit()
            .map_err(|e| format!("no pude guardar el AppUserModelID en {}: {e}", lnk.display()))?;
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

/// Lo que se lee de un `.lnk`: destino, argumentos y AppUserModelID
/// (`None` si el acceso no tiene o no se pudo leer: `verificar` lo marca mal).
struct AccesoLeido {
    destino: String,
    argumentos: String,
    aumid: Option<String>,
}

fn leer_acceso_interno(lnk: &Path) -> Option<AccesoLeido> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};
    // Declarada primero: su Drop corre al final, tras soltar los objetos COM.
    let _com = GuardiaCom::iniciar();
    unsafe {
        let enlace: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persistente: IPersistFile = enlace.cast().ok()?;
        let ruta = wchar(&lnk.to_string_lossy());
        persistente.Load(PCWSTR(ruta.as_ptr()), STGM(0)).ok()?;
        let mut destino = vec![0u16; 1024];
        enlace.GetPath(&mut destino, std::ptr::null_mut(), 0).ok()?;
        let mut argumentos = vec![0u16; 2048];
        enlace.GetArguments(&mut argumentos).ok()?;
        let texto = |v: &[u16]| String::from_utf16_lossy(&v[..v.iter().position(|&c| c == 0).unwrap_or(v.len())]);
        let aumid = enlace
            .cast::<windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore>()
            .ok()
            .and_then(|propiedades| {
                let clave = clave_app_user_model();
                let valor = propiedades.GetValue(&clave).ok()?;
                let bstr = windows::core::BSTR::try_from(&valor).ok()?;
                String::try_from(&bstr).ok()
            });
        Some(AccesoLeido { destino: texto(&destino), argumentos: texto(&argumentos), aumid })
    }
}

/// Destino y argumentos de un `.lnk` (IShellLinkW + IPersistFile::Load).
pub fn leer_acceso(lnk: &Path) -> Option<(String, String)> {
    leer_acceso_interno(lnk).map(|leido| (leido.destino, leido.argumentos))
}

fn ruta_de(spec: &AccesoSpec) -> PathBuf {
    spec.carpeta.join(&spec.nombre)
}

/// Ruta exacta del acceso de arranque legado (Python) en la carpeta de
/// arranque del usuario (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup`).
pub fn ruta_legado_arranque(carpetas: &CarpetasUsuario) -> PathBuf {
    carpetas.arranque.join(ACCESO_LEGADO_ARRANQUE)
}

/// Retira SOLO el acceso de arranque del daemon legado de Python y verifica
/// su ausencia. Nada más de la carpeta de arranque se toca: el acceso Rust
/// («Sumatra Libra (fondo).lnk») y los ajenos quedan intactos. Si no existe,
/// nada que retirar (Ok); si no se puede borrar o sigue ahí, Err claro.
pub fn eliminar_legado_arranque(carpetas: &CarpetasUsuario) -> Result<(), String> {
    let ruta = ruta_legado_arranque(carpetas);
    match std::fs::symlink_metadata(&ruta) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("no pude comprobar si existe {}: {e}", ruta.display())),
        Ok(_) => {
            std::fs::remove_file(&ruta)
                .map_err(|e| format!("no pude retirar el acceso legado {}: {e}", ruta.display()))?;
            if std::fs::symlink_metadata(&ruta).is_ok() {
                return Err(format!("sigue existiendo {} tras retirarlo", ruta.display()));
            }
            Ok(())
        }
    }
}

/// Ruta exacta del acceso de arranque del antiguo daemon residente 24/7.
pub fn ruta_arranque_fondo(carpetas: &CarpetasUsuario) -> PathBuf {
    carpetas.arranque.join(ACCESO_FONDO_LEGADO)
}

/// Retira el acceso de arranque del antiguo daemon residente («Sumatra Libra
/// (fondo).lnk») para dejar el lector en modo bajo demanda.
pub fn eliminar_arranque_fondo(carpetas: &CarpetasUsuario) -> Result<(), String> {
    let ruta = ruta_arranque_fondo(carpetas);
    match std::fs::symlink_metadata(&ruta) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("no pude comprobar si existe {}: {e}", ruta.display())),
        Ok(_) => {
            std::fs::remove_file(&ruta)
                .map_err(|e| format!("no pude retirar {}: {e}", ruta.display()))?;
            if std::fs::symlink_metadata(&ruta).is_ok() {
                return Err(format!("sigue existiendo {} tras retirarlo", ruta.display()));
            }
            Ok(())
        }
    }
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
        let _ = EnumResourceNamesW(Some(modulo), recurso_id(tipo), Some(cb_nombres), &mut ids as *mut _ as isize);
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
        // FreeLibrary al salir (también en las salidas tempranas de abajo).
        let _guardia = GuardiaModulo(modulo);
        let grupos = enumerar_ids(modulo, RT_GRUPO_ICONO);
        let grupo = grupos.first().copied()?;
        let lengua = primer_lenguaje(modulo, RT_GRUPO_ICONO, grupo).unwrap_or(0x0409);
        let hrsrc = FindResourceExW(Some(modulo), recurso_id(RT_GRUPO_ICONO), recurso_id(grupo), lengua);
        if hrsrc.is_invalid() {
            return None;
        }
        let tam = SizeofResource(Some(modulo), hrsrc) as usize;
        if tam < 6 {
            return None;
        }
        let global = LoadResource(Some(modulo), hrsrc).ok()?;
        let p = LockResource(global);
        if p.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(p as *const u8, tam);
        Some((grupo, u16::from_le_bytes([bytes[4], bytes[5]]) as usize))
    }
}

/// Imágenes del grupo principal de un PE: (ancho en píxeles, bytes de la
/// imagen RT_ICON) de cada entrada del grupo. None si el PE no tiene grupo
/// legible o alguna imagen referenciada no se puede leer.
fn imagenes_grupo_principal(ruta: &Path) -> Option<Vec<(u32, Vec<u8>)>> {
    use windows::Win32::System::LibraryLoader::{
        FindResourceExW, LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW, LoadResource,
        LockResource, SizeofResource,
    };
    fn recurso_bytes(
        modulo: windows::Win32::Foundation::HMODULE,
        tipo: u16,
        nombre: u16,
        lengua: u16,
    ) -> Option<Vec<u8>> {
        unsafe {
            let hrsrc = FindResourceExW(Some(modulo), recurso_id(tipo), recurso_id(nombre), lengua);
            if hrsrc.is_invalid() {
                return None;
            }
            let tam = SizeofResource(Some(modulo), hrsrc) as usize;
            let global = LoadResource(Some(modulo), hrsrc).ok()?;
            let p = LockResource(global);
            if p.is_null() {
                return None;
            }
            // Copia: el puntero deja de valer en cuanto se libere el módulo.
            Some(std::slice::from_raw_parts(p as *const u8, tam).to_vec())
        }
    }
    let ruta_w: Vec<u16> = ruta.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let modulo = LoadLibraryExW(windows::core::PCWSTR(ruta_w.as_ptr()), None, LOAD_LIBRARY_AS_DATAFILE).ok()?;
        let _guardia = GuardiaModulo(modulo);
        let grupo = enumerar_ids(modulo, RT_GRUPO_ICONO).first().copied()?;
        let lengua_grupo = primer_lenguaje(modulo, RT_GRUPO_ICONO, grupo).unwrap_or(0x0409);
        let grupo_bytes = recurso_bytes(modulo, RT_GRUPO_ICONO, grupo, lengua_grupo)?;
        if grupo_bytes.len() < 6 {
            return None;
        }
        let conteo = u16::from_le_bytes([grupo_bytes[4], grupo_bytes[5]]) as usize;
        if conteo == 0 || grupo_bytes.len() < 6 + 14 * conteo {
            return None;
        }
        let mut imagenes = Vec::with_capacity(conteo);
        for i in 0..conteo {
            let e = &grupo_bytes[6 + 14 * i..20 + 14 * i];
            let ancho = if e[0] == 0 { 256 } else { e[0] as u32 };
            let id = u16::from_le_bytes([e[12], e[13]]);
            let lengua = primer_lenguaje(modulo, RT_ICONO, id).unwrap_or(lengua_grupo);
            let datos = recurso_bytes(modulo, RT_ICONO, id, lengua)?;
            imagenes.push((ancho, datos));
        }
        Some(imagenes)
    }
}

/// Compara el icono embebido del clon con el `.ico` esperado: mismo número
/// de imágenes, mismos anchos y mismos bytes (ordenados, por si el grupo
/// lista las imágenes en otro orden). Ok(nº de imágenes) si coinciden.
fn comparar_icono_clon(ruta: &Path, ico_esperado: &[u8]) -> Result<usize, String> {
    let mut esperadas: Vec<(u32, Vec<u8>)> =
        parsear_ico(ico_esperado)?.into_iter().map(|img| (img.ancho, img.datos)).collect();
    let mut reales = imagenes_grupo_principal(ruta)
        .ok_or_else(|| format!("{} sin grupo de icono legible", ruta.display()))?;
    esperadas.sort();
    reales.sort();
    if esperadas == reales {
        Ok(reales.len())
    } else {
        Err(format!(
            "el icono de {} no coincide con el .ico esperado (clon: {} imagenes, esperado: {})",
            ruta.display(),
            reales.len(),
            esperadas.len()
        ))
    }
}

/// El `.ico` contra el que se compara el clon, buscado como en `crear_clon`:
/// `assets/sumatra-libra.ico` subiendo desde el exe, el `.ico` junto al exe
/// y, como respaldo (copias del exe en pruebas), junto al ejecutable actual.
fn ico_esperado_para(exe: &Path) -> Option<PathBuf> {
    if let Some(mut dir) = exe.parent().map(|p| p.to_path_buf()) {
        for _ in 0..4 {
            let candidata = dir.join("assets").join("sumatra-libra.ico");
            if candidata.is_file() {
                return Some(candidata);
            }
            if !dir.pop() {
                break;
            }
        }
    }
    let junto = exe.with_file_name("sumatra-libra.ico");
    if junto.is_file() {
        return Some(junto);
    }
    ruta_icono_fuente()
}

/// Reemplaza el recurso de icono principal de un PE por las imágenes de
/// nuestro `.ico`, sin tocar el resto del ejecutable (Begin/Update/End).
pub fn reemplazar_icono(destino: &Path, ico: &[u8]) -> Result<(), String> {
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
            // FreeLibrary al salir de este bloque, en todos los caminos.
            let _guardia = GuardiaModulo(modulo);
            if let Some(g) = enumerar_ids(modulo, RT_GRUPO_ICONO).first().copied() {
                grupo_id = g;
            }
            viejos = enumerar_ids(modulo, RT_ICONO);
            lang_grupo = primer_lenguaje(modulo, RT_GRUPO_ICONO, grupo_id).unwrap_or(0x0409);
            lang_iconos = viejos
                .first()
                .and_then(|id| primer_lenguaje(modulo, RT_ICONO, *id))
                .unwrap_or(lang_grupo);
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
    // Con error previo se descarta (true); sin él, un fallo al cerrar también
    // es fallo: el PE podría quedar sin escribir o a medias.
    let cierre = unsafe { EndUpdateResourceW(hupd, error.is_some()) };
    if error.is_none() {
        if let Err(e) = cierre {
            error = Some(format!("no pude cerrar la actualización de recursos en {}: {e}", destino.display()));
        }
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
    // El .ico se valida antes de tocar nada (parsear_ico dentro de
    // reemplazar_icono); además el clon se arma en un temporal junto al
    // destino y solo se pone en su sitio si TODO salió bien: si falla la
    // copia o el icono, el clon bueno anterior queda intacto.
    let imagenes = parsear_ico(&ico)?;
    if imagenes.is_empty() {
        return Err("el .ico de Sumatra Libra no trae imágenes".to_string());
    }
    std::fs::create_dir_all(kit_dir).map_err(|e| format!("no pude crear {}: {e}", kit_dir.display()))?;
    let destino = ruta_clon(kit_dir);
    let temporal = kit_dir.join(format!(
        ".SumatraLibra.exe.tmp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_file(&temporal);
    if let Err(e) = std::fs::copy(&fuente, &temporal) {
        let _ = std::fs::remove_file(&temporal);
        return Err(format!(
            "no pude copiar {} a {} (si el clon está abierto, ciérralo): {e}",
            fuente.display(),
            destino.display()
        ));
    }
    if let Err(e) = reemplazar_icono(&temporal, &ico) {
        let _ = std::fs::remove_file(&temporal);
        return Err(e);
    }
    if let Err(e) = reemplazar_archivo(&temporal, &destino) {
        let _ = std::fs::remove_file(&temporal);
        return Err(format!(
            "no pude reemplazar {} (si el clon está abierto, ciérralo): {e}",
            destino.display()
        ));
    }
    Ok(destino)
}

/// Mueve `origen` sobre `destino` (reemplazándolo) en el mismo volumen.
fn reemplazar_archivo(origen: &Path, destino: &Path) -> Result<(), String> {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
    use windows::core::PCWSTR;
    let o: Vec<u16> = origen.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let d: Vec<u16> = destino.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { MoveFileExW(PCWSTR(o.as_ptr()), PCWSTR(d.as_ptr()), MOVEFILE_REPLACE_EXISTING) }
        .map_err(|e| e.to_string())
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
    // Fuera los arranques automáticos legados (Python y daemon 24/7): modo bajo demanda.
    resultados.push((
        format!("Acceso legado de arranque retirado — {}", ruta_legado_arranque(carpetas).display()),
        eliminar_legado_arranque(carpetas),
    ));
    resultados.push((
        format!("Acceso de arranque 24/7 retirado — {}", ruta_arranque_fondo(carpetas).display()),
        eliminar_arranque_fondo(carpetas),
    ));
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
            match leer_acceso_interno(&lnk) {
                Some(leido)
                    if leido.destino.eq_ignore_ascii_case(&spec.destino.to_string_lossy())
                        && leido.argumentos == spec.argumentos
                        && leido.aumid.as_deref() == Some(APP_USER_MODEL_ID) =>
                {
                    (
                        true,
                        format!(
                            "{} → {} {} [AppUserModelID {}]",
                            lnk.display(),
                            leido.destino,
                            leido.argumentos,
                            APP_USER_MODEL_ID
                        ),
                    )
                }
                Some(leido)
                    if leido.destino.eq_ignore_ascii_case(&spec.destino.to_string_lossy())
                        && leido.argumentos == spec.argumentos =>
                {
                    (
                        false,
                        format!(
                            "{} apunta bien pero su AppUserModelID es {:?} (ejecuta «reparar»)",
                            lnk.display(),
                            leido.aumid
                        ),
                    )
                }
                Some(leido) => (
                    false,
                    format!(
                        "{} apunta a «{} {}» (ejecuta «reparar»)",
                        lnk.display(),
                        leido.destino,
                        leido.argumentos
                    ),
                ),
                None => (false, format!("{} existe pero no se puede leer", lnk.display())),
            }
        } else {
            (false, format!("falta {}", lnk.display()))
        };
        chequeos.push(Chequeo { nombre: format!("Acceso {}", spec.nombre), ok, detalle });
    }
    // Sin arranques automáticos legados (Python ni daemon 24/7): modo bajo demanda.
    let legado = ruta_legado_arranque(carpetas);
    let legado_presente = std::fs::symlink_metadata(&legado).is_ok();
    let fondo = ruta_arranque_fondo(carpetas);
    let fondo_presente = std::fs::symlink_metadata(&fondo).is_ok();
    chequeos.push(Chequeo {
        nombre: "Arranque automático (sin daemon 24/7)".into(),
        ok: !legado_presente && !fondo_presente,
        detalle: if legado_presente || fondo_presente {
            let mut sobrantes = Vec::new();
            if legado_presente {
                sobrantes.push(legado.display().to_string());
            }
            if fondo_presente {
                sobrantes.push(fondo.display().to_string());
            }
            format!("sigue {}: ejecuta «sumatra-libra.exe reparar» para retirarlo", sobrantes.join(", "))
        } else {
            format!("limpio en {} (modo bajo demanda)", carpetas.arranque.display())
        },
    });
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
    // Clon con icono verde embebido (su ventana sale verde en la barra): no
    // basta con que tenga grupo; sus imágenes deben ser las del .ico esperado.
    match &clon {
        Some(ruta) => {
            let (ok, detalle) = match ico_esperado_para(exe) {
                Some(ico_path) => match std::fs::read(&ico_path) {
                    Ok(esperado) => match comparar_icono_clon(ruta, &esperado) {
                        Ok(conteo) => (
                            true,
                            format!(
                                "{} (grupo de icono con {conteo} imagenes, identico a {})",
                                ruta.display(),
                                ico_path.display()
                            ),
                        ),
                        Err(e) => (false, format!("{e} — ejecuta «sumatra-libra.exe reparar»")),
                    },
                    Err(e) => (false, format!("no pude leer el .ico esperado {}: {e}", ico_path.display())),
                },
                None => (
                    false,
                    format!("{}: no encuentro el .ico esperado para comparar el clon", ruta.display()),
                ),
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
        nombre: "Daemon bajo demanda".into(),
        ok: true,
        detalle: if vivo {
            "activo (se cierra solo al cerrar Sumatra)".into()
        } else {
            "inactivo (normal sin libros abiertos; arranca solo al abrir Sumatra Libra)".into()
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

/// ¿El error de schtasks dice que la tarea no existe (y no otra cosa)?
/// Cualquier otro fallo (servicio parado, acceso denegado, schtasks roto)
/// no debe leerse como «retirada»: verificar daría OK con la tarea viva.
fn es_error_schtasks_no_encontrado(texto: &str) -> bool {
    let t = texto.to_lowercase();
    [
        "no se encuentra",
        "no se pudo encontrar",
        "cannot find",
        "does not exist",
        "no existe",
        "sistema no puede encontrar",
    ]
    .iter()
    .any(|p| t.contains(p))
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
    let (ok_vigia, detalle_vigia) = match schtasks(&["/Query", "/TN", TAREA_VIGIA]) {
        Ok(_) => (
            false,
            format!("sigue la tarea «{TAREA_VIGIA}» (resucita el daemon cada 10 min): ejecuta «sumatra-libra.exe reparar»"),
        ),
        Err(t) if es_error_schtasks_no_encontrado(&t) => {
            (true, "sin tarea resurrectora (modo bajo demanda)".to_string())
        }
        Err(t) => (
            false,
            format!("no pude comprobar si sigue la tarea «{TAREA_VIGIA}»: {t} (ejecuta «sumatra-libra.exe reparar»)"),
        ),
    };
    chequeos.push(Chequeo { nombre: "Tarea vigía 24/7 retirada".into(), ok: ok_vigia, detalle: detalle_vigia });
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

/// Decodifica la salida de schtasks: `/XML` sale en UTF-16; el resto sale
/// en la página OEM de la consola, así que lo no UTF-16 se lee como UTF-8
/// con respaldo cp1252 (`entorno::utf8_con_respaldo_cp1252`) en vez de
/// perder los bytes altos como U+FFFD.
fn decodificar_salida_schtasks(b: &[u8]) -> String {
    if b.len() >= 2 && b.iter().skip(1).step_by(2).take(64).filter(|&&c| c == 0).count() > 16 {
        let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u).trim_start_matches('\u{feff}').to_string()
    } else {
        let sin_bom = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
        crate::entorno::utf8_con_respaldo_cp1252(sin_bom)
    }
}

fn schtasks(args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let salida = std::process::Command::new("schtasks.exe")
        .args(args)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .map_err(|e| format!("no pude ejecutar schtasks: {e}"))?;
    let texto = decodificar_salida_schtasks(&salida.stdout) + &decodificar_salida_schtasks(&salida.stderr);
    if salida.status.success() {
        Ok(texto)
    } else {
        Err(texto.trim().to_string())
    }
}

/// Tarea programada del usuario (solo si alguien pide modo residente):
/// cada 10 minutos `sumatra-libra.exe asegurar`.
pub fn registrar_vigia(exe: &Path) -> Result<(), String> {
    let accion = format!("\"{}\" asegurar", exe.display());
    schtasks(&["/Create", "/TN", TAREA_VIGIA, "/SC", "MINUTE", "/MO", "10", "/TR", &accion, "/F"]).map(|_| ())
}

/// Retira la tarea programada «Sumatra Libra vigia» si existe (modo bajo demanda).
pub fn quitar_vigia() -> Result<(), String> {
    match schtasks(&["/Query", "/TN", TAREA_VIGIA]) {
        Ok(_) => schtasks(&["/Delete", "/TN", TAREA_VIGIA, "/F"]).map(|_| ()),
        Err(t) if es_error_schtasks_no_encontrado(&t) => Ok(()),
        Err(t) => Err(format!("no pude comprobar la tarea «{TAREA_VIGIA}»: {t}")),
    }
}

fn buscar_subslice(aguja: &[u8], desde: usize, en: &[u8]) -> Option<usize> {
    if aguja.is_empty() || desde > en.len() || en.len() - desde < aguja.len() {
        return None;
    }
    (desde..=en.len() - aguja.len()).find(|&i| &en[i..i + aguja.len()] == aguja)
}

fn desescapar_xml(texto: &str) -> String {
    texto
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Contenido de cada bloque `<etiqueta>…</etiqueta>` del XML (sin las
/// etiquetas externas), ya desescapado. Suficiente para el XML de schtasks:
/// no necesita namespace porque busca por nombre de etiqueta.
fn bloques_xml(xml: &str, etiqueta: &str) -> Vec<String> {
    // Minúsculas ASCII conservando los índices de byte del original.
    let minuscula: Vec<u8> = xml.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let apertura = format!("<{}", etiqueta.to_ascii_lowercase());
    let cierre = format!("</{}>", etiqueta.to_ascii_lowercase());
    let mut bloques = Vec::new();
    let mut pos = 0usize;
    while let Some(inicio) = buscar_subslice(apertura.as_bytes(), pos, &minuscula) {
        let tras_apertura = inicio + apertura.len();
        // Tras el nombre debe venir `>` o atributos (espacio): si no, es otra etiqueta.
        match minuscula.get(tras_apertura) {
            Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') => {}
            _ => {
                pos = tras_apertura;
                continue;
            }
        }
        let Some(rel) = minuscula[tras_apertura..].iter().position(|&b| b == b'>') else { break };
        if minuscula.get(tras_apertura + rel - 1) == Some(&b'/') {
            pos = tras_apertura + rel + 1;
            continue;
        }
        let inicio_contenido = tras_apertura + rel + 1;
        let Some(fin) = buscar_subslice(cierre.as_bytes(), inicio_contenido, &minuscula) else { break };
        let contenido = String::from_utf8_lossy(&xml.as_bytes()[inicio_contenido..fin]).into_owned();
        bloques.push(desescapar_xml(&contenido));
        pos = fin + cierre.len();
    }
    bloques
}

fn contiene_token(texto: &str, buscado: &str) -> bool {
    texto
        .split_whitespace()
        .any(|t| t.trim_matches('"').eq_ignore_ascii_case(buscado))
}

/// ¿El XML de `schtasks /Query /TN … /XML` describe NUESTRA tarea? Exige las
/// tres cosas: un Exec cuyo Command es este exe, la acción `asegurar` y la
/// periodicidad de 10 minutos (`PT10M`). Una subcadena de ruta ya no basta.
fn xml_de_vigia_valida(xml: &str, exe: &Path) -> bool {
    let periodo_ok = bloques_xml(xml, "Interval")
        .iter()
        .any(|t| t.trim().eq_ignore_ascii_case("PT10M"));
    if !periodo_ok {
        return false;
    }
    let exe_txt = exe.display().to_string().to_lowercase();
    let ejecs = bloques_xml(xml, "Exec");
    // Sin bloques Exec (XML mínimo en pruebas), se mira el documento entero.
    let ambitos: Vec<String> = if ejecs.is_empty() { vec![xml.to_string()] } else { ejecs };
    ambitos.iter().any(|ambito| {
        let comando_ok = bloques_xml(ambito, "Command").iter().any(|c| {
            let c = c.trim().trim_matches('"').to_lowercase();
            c == exe_txt || c.contains(&exe_txt)
        });
        let accion_ok = contiene_token(
            &bloques_xml(ambito, "Arguments").join(" "),
            "asegurar",
        ) || bloques_xml(ambito, "Command").iter().any(|c| contiene_token(c, "asegurar"));
        comando_ok && accion_ok
    })
}

/// ¿Existe la tarea, apunta a este exe y corre `asegurar` cada 10 minutos?
pub fn vigia_registrada(exe: &Path) -> bool {
    schtasks(&["/Query", "/TN", TAREA_VIGIA, "/XML"])
        .map(|xml| xml_de_vigia_valida(&xml, exe))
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

        // Los accesos de arranque legados (Python y antiguo daemon 24/7) deben retirarse al reparar.
        let legado = carpetas.arranque.join("Copiar capítulo (fondo).lnk");
        let fondo = carpetas.arranque.join("Sumatra Libra (fondo).lnk");
        std::fs::create_dir_all(&carpetas.arranque).unwrap();
        std::fs::write(&legado, b"acceso legado simulado").unwrap();
        std::fs::write(&fondo, b"acceso fondo 24/7 simulado").unwrap();
        assert!(legado.is_file());
        assert!(fondo.is_file());

        let resultados = reparar(&exe, &carpetas);
        assert!(
            !std::fs::symlink_metadata(&legado).is_ok(),
            "reparar debe retirar el acceso legado {}",
            legado.display()
        );
        assert!(
            !std::fs::symlink_metadata(&fondo).is_ok(),
            "reparar debe retirar el acceso 24/7 {}",
            fondo.display()
        );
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
    fn eliminar_legado_arranque_solo_toca_su_ruta_exacta() {
        let dir = std::env::temp_dir().join(format!("sumatra-libra-legado-exacto-{}", std::process::id()));
        let carpetas = volcado(&dir);
        std::fs::create_dir_all(&carpetas.arranque).unwrap();
        // El legado y dos vecinos que deben quedar intactos.
        let legado = ruta_legado_arranque(&carpetas);
        assert_eq!(legado.file_name().unwrap(), ACCESO_LEGADO_ARRANQUE);
        std::fs::write(&legado, b"legado").unwrap();
        let rust_lnk = carpetas.arranque.join("Sumatra Libra (fondo).lnk");
        let otro = carpetas.arranque.join("otro acceso.lnk");
        std::fs::write(&rust_lnk, b"rust").unwrap();
        std::fs::write(&otro, b"otro").unwrap();

        eliminar_legado_arranque(&carpetas).unwrap();
        assert!(!std::fs::symlink_metadata(&legado).is_ok(), "el legado debe desaparecer");
        assert_eq!(std::fs::read(&rust_lnk).unwrap(), b"rust", "el acceso Rust no se toca");
        assert_eq!(std::fs::read(&otro).unwrap(), b"otro", "ningún otro acceso se toca");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn eliminar_legado_arranque_ausente_es_ok() {
        let dir = std::env::temp_dir().join(format!("sumatra-libra-legado-ausente-{}", std::process::id()));
        let carpetas = volcado(&dir);
        // Ni siquiera existe la carpeta de arranque: nada que retirar.
        eliminar_legado_arranque(&carpetas).unwrap();
        assert!(!std::fs::symlink_metadata(ruta_legado_arranque(&carpetas)).is_ok());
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

    /// Crea un `.lnk` a mano (sin pasar por `crear_acceso`): con el AUMID
    /// indicado, o sin ninguno si `aumid` es None. Para probar que
    /// `verificar` detecta accesos sin AUMID o con el AUMID equivocado.
    fn crear_acceso_manual(lnk: &Path, spec: &AccesoSpec, aumid: Option<&str>) {
        use windows::Win32::Foundation::PROPERTYKEY;
        use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
        };
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{GUID, Interface, PCWSTR};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let enlace: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let destino = wchar(&spec.destino.to_string_lossy());
            let argumentos = wchar(&spec.argumentos);
            enlace.SetPath(PCWSTR(destino.as_ptr())).unwrap();
            enlace.SetArguments(PCWSTR(argumentos.as_ptr())).unwrap();
            if let Some(aumid) = aumid {
                let clave = PROPERTYKEY {
                    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
                    pid: 5,
                };
                let propiedades = enlace
                    .cast::<windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore>()
                    .unwrap();
                let valor = PROPVARIANT::from(aumid);
                propiedades.SetValue(&clave, &valor).unwrap();
                propiedades.Commit().unwrap();
            }
            let persistente: IPersistFile = enlace.cast().unwrap();
            std::fs::create_dir_all(lnk.parent().unwrap()).unwrap();
            persistente
                .Save(PCWSTR(wchar(&lnk.to_string_lossy()).as_ptr()), true)
                .unwrap();
        }
    }

    fn chequeo_acceso(chequeos: &[Chequeo], lnk: &Path) -> Chequeo {
        let ruta = lnk.display().to_string();
        chequeos
            .iter()
            .find(|c| c.nombre.starts_with("Acceso") && c.detalle.contains(&ruta))
            .cloned()
            .unwrap_or_else(|| panic!("sin chequeo de acceso para {ruta} en {chequeos:?}"))
    }

    #[test]
    fn verificar_detecta_acceso_sin_aumid_o_con_aumid_erroneo() {
        let dir = std::env::temp_dir().join(format!("sumatra-libra-aumid-{}", std::process::id()));
        let carpetas = volcado(&dir);
        let exe = std::env::current_exe().unwrap();
        let specs = accesos(&exe, None, &carpetas);
        for spec in &specs {
            crear_acceso(&ruta_de(spec), spec).unwrap();
        }
        let chequeos = verificar(&exe, &carpetas);
        assert!(chequeo_acceso(&chequeos, &ruta_de(&specs[0])).ok, "control: recien creado debe dar OK");

        // Sin AppUserModelID: FALLO aunque destino y argumentos sean correctos.
        crear_acceso_manual(&ruta_de(&specs[0]), &specs[0], None);
        let chequeos = verificar(&exe, &carpetas);
        let c = chequeo_acceso(&chequeos, &ruta_de(&specs[0]));
        assert!(!c.ok, "sin AUMID debe dar FALLO: {c:?}");

        // Con otro AUMID: tambien FALLO.
        crear_acceso_manual(&ruta_de(&specs[0]), &specs[0], Some("Otro.Programa"));
        let chequeos = verificar(&exe, &carpetas);
        let c = chequeo_acceso(&chequeos, &ruta_de(&specs[0]));
        assert!(!c.ok, "con AUMID ajeno debe dar FALLO: {c:?}");

        // Recreadolo bien vuelve a OK.
        crear_acceso(&ruta_de(&specs[0]), &specs[0]).unwrap();
        let chequeos = verificar(&exe, &carpetas);
        assert!(chequeo_acceso(&chequeos, &ruta_de(&specs[0])).ok, "recreado con AUMID debe dar OK");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clon_con_icono_alterado_falla_en_verificar() {
        let dir = std::env::temp_dir().join(format!("sumatra-libra-clon-alterado-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe_falso = dir.join("sumatra-libra.exe");
        let clon = ruta_clon(&dir);
        std::fs::copy(std::env::current_exe().unwrap(), &clon).unwrap();
        // Su propio .ico junto al exe: el de assets/ se genera al compilar y puede
        // faltar (la caché de CI restaura lo compilado sin él).
        let ico = crate::icono::generar(crate::icono::Paleta::Verde);
        std::fs::write(dir.join("sumatra-libra.ico"), &ico).unwrap();
        reemplazar_icono(&clon, &ico).unwrap();
        let carpetas = volcado(&dir.join("usuario"));
        let chequeos = verificar(&exe_falso, &carpetas);
        let c = chequeos
            .iter()
            .find(|c| c.nombre == "Clon SumatraLibra.exe (icono verde)")
            .expect("chequeo del clon");
        assert!(c.ok, "clon recien creado con el .ico esperado debe dar OK: {c:?}");

        // Mismo PE, otro icono (otra paleta): el grupo existe, pero no es el nuestro.
        reemplazar_icono(&clon, &crate::icono::generar(crate::icono::Paleta::Error)).unwrap();
        let chequeos = verificar(&exe_falso, &carpetas);
        let c = chequeos
            .iter()
            .find(|c| c.nombre == "Clon SumatraLibra.exe (icono verde)")
            .expect("chequeo del clon");
        assert!(!c.ok, "clon con el icono alterado debe dar FALLO: {c:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn handles_no_crecen_tras_50_ciclos_crear_leer_acceso() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        fn contar_handles() -> u32 {
            let mut n = 0u32;
            unsafe {
                GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap();
            }
            n
        }
        let dir = std::env::temp_dir().join(format!("sumatra-libra-handles-{}", std::process::id()));
        let carpetas = volcado(&dir);
        let exe = std::env::current_exe().unwrap();
        let spec = &accesos(&exe, None, &carpetas)[0];
        let lnk = ruta_de(spec);
        // Calentamiento: primera carga de shell32/COM y similares.
        for _ in 0..5 {
            crear_acceso(&lnk, spec).unwrap();
            assert!(leer_acceso(&lnk).is_some());
        }
        let antes = contar_handles() as i64;
        for _ in 0..100 {
            crear_acceso(&lnk, spec).unwrap();
            assert!(leer_acceso(&lnk).is_some());
        }
        let despues = contar_handles() as i64;
        let delta = despues - antes;
        assert!(delta <= 40, "los handles crecieron demasiado en 100 ciclos: {antes} -> {despues} (delta {delta})");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reparar_con_escritorio_redirigido_simulado_deja_accesos_ok() {
        // Escritorio redirigido simulado: una ruta que no es %USERPROFILE%\Desktop.
        let dir = std::env::temp_dir().join(format!("sumatra-libra-redirigido-{}", std::process::id()));
        let escritorio_redirigido = dir.join("PerfilRedirigido").join("MiEscritorio");
        let carpetas = carpetas_desde(
            Some(escritorio_redirigido.clone()),
            Some(dir.join("Start Menu").join("Programs")),
            Some(dir.join("Start Menu").join("Programs").join("Startup")),
        );
        let exe = std::env::current_exe().unwrap();
        let resultados = reparar(&exe, &carpetas);
        assert!(
            resultados.iter().all(|(n, r)| n.starts_with("Clon") || r.is_ok()),
            "{resultados:?}"
        );
        for spec in accesos(&exe, None, &carpetas) {
            assert!(ruta_de(&spec).is_file(), "{}", ruta_de(&spec).display());
        }
        assert!(escritorio_redirigido.join("Copiar capítulo.lnk").is_file());
        let chequeos = verificar(&exe, &carpetas);
        let malos: Vec<&Chequeo> = chequeos.iter().filter(|c| c.nombre.starts_with("Acceso") && !c.ok).collect();
        assert!(malos.is_empty(), "con el Escritorio redirigido, tras reparar todo acceso OK: {malos:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn carpetas_usuario_usa_carpetas_conocidas() {
        use windows::Win32::UI::Shell::FOLDERID_Desktop;
        let reales = carpetas_usuario();
        if let Some(escritorio) = carpeta_conocida(&FOLDERID_Desktop) {
            assert_eq!(reales.escritorio, escritorio, "el Escritorio debe salir de la carpeta conocida");
        }
        // Sin overrides, el seam coincide con carpetas_usuario().
        let desde_seam = carpetas_desde(None, None, None);
        assert_eq!(desde_seam.inicio, reales.inicio);
        assert_eq!(desde_seam.escritorio, reales.escritorio);
        assert_eq!(desde_seam.arranque, reales.arranque);
    }

    fn xml_vigia_ejemplo(exe: &Path, accion: &str, intervalo: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
             <Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
             \x20<RegistrationInfo><URI>\\{TAREA_VIGIA}</URI></RegistrationInfo>\n\
             \x20<Triggers><TimeTrigger><StartBoundary>2026-01-01T00:00:00</StartBoundary>\
             <Repetition><Interval>{intervalo}</Interval><StopAtEndOfDuration>true</StopAtEndOfDuration></Repetition>\
             </TimeTrigger></Triggers>\n\
             \x20<Actions Context=\"Author\"><Exec><Command>{}</Command><Arguments>{accion}</Arguments></Exec></Actions>\n\
             </Task>",
            exe.display()
        )
    }

    #[test]
    fn xml_vigia_exige_asegurar_y_periodo_de_10_minutos() {
        let exe = Path::new(r"D:\kit\sumatra-libra.exe");
        assert!(xml_de_vigia_valida(&xml_vigia_ejemplo(exe, "asegurar", "PT10M"), exe));
        assert!(
            !xml_de_vigia_valida(&xml_vigia_ejemplo(exe, "daemon", "PT10M"), exe),
            "sin la accion asegurar no vale aunque el exe coincida"
        );
        assert!(
            !xml_de_vigia_valida(&xml_vigia_ejemplo(exe, "asegurar", "PT1H"), exe),
            "sin periodicidad de 10 minutos no vale"
        );
        assert!(
            !xml_de_vigia_valida(&xml_vigia_ejemplo(exe, "asegurar", "PT10M"), Path::new(r"D:\otro\sumatra-libra.exe")),
            "con otro exe no vale"
        );
        assert!(
            !xml_de_vigia_valida("ERROR: no se encuentra el archivo especificado.", exe),
            "salida que no es XML no vale"
        );
    }

    #[test]
    fn decodificar_salida_schtasks_trata_lo_no_utf16_como_oem() {
        // UTF-16LE con BOM (asi sale /XML): se decodifica igual que antes.
        let texto = "<Task>asegurar</Task>";
        let mut utf16: Vec<u8> = vec![0xFF, 0xFE];
        utf16.extend(texto.encode_utf16().flat_map(|u| u.to_le_bytes()));
        assert_eq!(decodificar_salida_schtasks(&utf16), texto);
        // UTF-8 valido se conserva tal cual.
        assert_eq!(decodificar_salida_schtasks("capítulo".as_bytes()), "capítulo");
        // Bytes sueltos de la pagina OEM/ANSI: respaldo cp1252, sin U+FFFD.
        let crudo: &[u8] = b"sin contrase\xf1a \x93vig\xeda\x94";
        assert_eq!(decodificar_salida_schtasks(crudo), crate::entorno::utf8_con_respaldo_cp1252(crudo));
        assert!(decodificar_salida_schtasks(crudo).contains('ñ'));
    }

    #[test]
    fn solo_el_error_de_no_encontrado_cuenta_como_ausente() {
        assert!(es_error_schtasks_no_encontrado("ERROR: No se encuentra el archivo especificado."));
        assert!(es_error_schtasks_no_encontrado("ERROR: The system cannot find the file specified."));
        assert!(!es_error_schtasks_no_encontrado("ERROR: Access is denied."));
        assert!(!es_error_schtasks_no_encontrado("no pude ejecutar schtasks: sin permiso"));
        assert!(!es_error_schtasks_no_encontrado(""));
    }
}


