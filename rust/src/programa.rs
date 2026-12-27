//! «Sumatra Libra» como programa propio de Windows (solo HKCU, sin admin):
//! sale en «Abrir con», en Aplicaciones predeterminadas y en la barra de
//! tareas con su icono verde, aparte del SumatraPDF amarillo.
//!
//! Abrir un libro con él ejecuta `sumatra-libra.exe lanzar "%1"`: asegura el
//! daemon (clic derecho en el índice → «Copiar capítulo») y abre el clon
//! verde con el perfil compartido. No cambia el programa predeterminado: eso
//! en Windows 10/11 solo lo puede elegir el usuario.

use std::path::Path;

use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::core::PCWSTR;

pub const PROGID: &str = "SumatraLibra.Libro";
pub const NOMBRE: &str = "Sumatra Libra";
const EXE_APLICACION: &str = "sumatra-libra.exe";

/// Tipos de libro (los de SumatraPDF sin las imágenes sueltas).
pub const EXTENSIONES: &[&str] = &[
    ".pdf", ".epub", ".mobi", ".azw", ".azw3", ".azw4", ".prc", ".fb2", ".fb2z", ".djvu", ".xps", ".oxps",
    ".chm", ".cbz", ".cbr", ".cb7", ".cbt",
];

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Escribe un valor REG_SZ (`nombre` None = valor por defecto) creando la clave.
fn poner(subclave: &str, nombre: Option<&str>, valor: &str) -> Result<(), String> {
    let sub = w(subclave);
    let mut clave = HKEY::default();
    let r = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut clave,
            None,
        )
    };
    if r.is_err() {
        return Err(format!("no pude crear HKCU\\{subclave}: {r:?}"));
    }
    let nombre_w = nombre.map(w);
    let datos: Vec<u8> = w(valor).iter().flat_map(|c| c.to_le_bytes()).collect();
    let r = unsafe {
        RegSetValueExW(
            clave,
            match &nombre_w {
                Some(n) => PCWSTR(n.as_ptr()),
                None => PCWSTR::null(),
            },
            None,
            REG_SZ,
            Some(&datos),
        )
    };
    unsafe {
        let _ = RegCloseKey(clave);
    }
    if r.is_err() {
        return Err(format!("no pude escribir HKCU\\{subclave}\\{}: {r:?}", nombre.unwrap_or("(predeterminado)")));
    }
    Ok(())
}

pub fn comando_abrir(exe: &Path) -> String {
    format!("\"{}\" lanzar \"%1\"", exe.display())
}

/// Registra el programa bajo `base` (en uso real, `Software`; las pruebas
/// usan una rama propia que luego borran).
pub fn registrar_en(base: &str, exe: &Path, icono: &Path) -> Result<(), String> {
    let comando = comando_abrir(exe);
    let icono_txt = format!("\"{}\",0", icono.display());
    let clases = format!("{base}\\Classes");

    // ProgID: tipo de archivo «Libro (Sumatra Libra)» con el icono verde.
    let progid = format!("{clases}\\{PROGID}");
    poner(&progid, None, "Libro (Sumatra Libra)")?;
    poner(&format!("{progid}\\DefaultIcon"), None, &icono_txt)?;
    poner(&format!("{progid}\\shell\\open"), Some("FriendlyAppName"), NOMBRE)?;
    poner(&format!("{progid}\\shell\\open\\command"), None, &comando)?;

    // Entrada de aplicación: el nombre que muestra «Abrir con».
    let app = format!("{clases}\\Applications\\{EXE_APLICACION}");
    poner(&app, Some("FriendlyAppName"), NOMBRE)?;
    poner(&format!("{app}\\DefaultIcon"), None, &icono_txt)?;
    poner(&format!("{app}\\shell\\open\\command"), None, &comando)?;

    // Capacidades: lo que lista Aplicaciones predeterminadas.
    let capacidades = format!("{base}\\SumatraLibra\\Capabilities");
    poner(&capacidades, Some("ApplicationName"), NOMBRE)?;
    poner(
        &capacidades,
        Some("ApplicationDescription"),
        "SumatraPDF con tema verde y «Copiar capítulo» en el índice",
    )?;
    poner(&capacidades, Some("ApplicationIcon"), &icono_txt)?;
    for ext in EXTENSIONES {
        poner(&format!("{app}\\SupportedTypes"), Some(ext), "")?;
        poner(&format!("{clases}\\{ext}\\OpenWithProgids"), Some(PROGID), "")?;
        poner(&format!("{capacidades}\\FileAssociations"), Some(ext), PROGID)?;
    }
    poner(
        &format!("{base}\\RegisteredApplications"),
        Some(NOMBRE),
        &format!("{base}\\SumatraLibra\\Capabilities"),
    )?;
    Ok(())
}

/// Registro real + aviso al Explorador para que refresque iconos y menús.
pub fn registrar(exe: &Path, icono: &Path) -> Result<(), String> {
    registrar_en("Software", exe, icono)?;
    unsafe {
        use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

/// ¿Está registrado y apunta a este exe?
pub fn registrado(exe: &Path) -> bool {
    registrado_en("Software", exe)
}

pub fn registrado_en(base: &str, exe: &Path) -> bool {
    let progid = format!("{base}\\Classes\\{PROGID}\\shell\\open\\command");
    let app = format!("{base}\\Classes\\Applications\\{EXE_APLICACION}\\shell\\open\\command");
    let esperado = comando_abrir(exe);
    let asociaciones = format!("{base}\\SumatraLibra\\Capabilities\\FileAssociations");
    // Sin nombre visible ni icono, «Abrir con» saldría roto aunque el comando
    // apunte bien: también cuentan como registrados.
    let nombres_ok = [
        format!("{base}\\Classes\\{PROGID}\\shell\\open"),
        format!("{base}\\Classes\\Applications\\{EXE_APLICACION}"),
    ]
    .iter()
    .all(|k| crate::entorno::registro_texto(HKEY_CURRENT_USER, k, Some("FriendlyAppName")).as_deref() == Some(NOMBRE));
    let iconos_ok = [
        format!("{base}\\Classes\\{PROGID}\\DefaultIcon"),
        format!("{base}\\Classes\\Applications\\{EXE_APLICACION}\\DefaultIcon"),
    ]
    .iter()
    .all(|k| crate::entorno::registro_texto(HKEY_CURRENT_USER, k, None).is_some());
    [progid, app]
        .iter()
        .all(|k| {
            crate::entorno::registro_texto(HKEY_CURRENT_USER, k, None)
                .is_some_and(|v| v.eq_ignore_ascii_case(&esperado))
        })
        && nombres_ok
        && iconos_ok
        && EXTENSIONES.iter().all(|ext| {
            crate::entorno::registro_texto(HKEY_CURRENT_USER, &asociaciones, Some(ext)).as_deref() == Some(PROGID)
        })
}

/// ¿Se registró alguna vez (aunque sea con otra ruta)?
pub fn existe() -> bool {
    crate::entorno::registro_texto(HKEY_CURRENT_USER, &format!("Software\\Classes\\{PROGID}"), None).is_some()
}

/// El comando actualmente registrado en el ProgID (`... lanzar "%1"`), si existe.
pub fn ruta_comando_registrado() -> Option<String> {
    crate::entorno::registro_texto(
        HKEY_CURRENT_USER,
        &format!("Software\\Classes\\{PROGID}\\shell\\open\\command"),
        None,
    )
}

/// Quita todo lo que `registrar_en` puso bajo `base` (pruebas).
pub fn borrar_rama(base: &str) {
    let b = w(base);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(b.as_ptr()));
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn registrar_y_comprobar_en_rama_de_prueba() {
        let base = format!("Software\\SumatraLibraPruebas\\{}", std::process::id());
        let exe = Path::new(r"D:\kit\sumatra-libra.exe");
        let icono = Path::new(r"D:\kit\SumatraLibra.exe");
        registrar_en(&base, exe, icono).unwrap();
        assert!(registrado_en(&base, exe));
        // Windows no distingue mayúsculas en rutas: la misma ruta con otra
        // caja sigue estando registrada.
        assert!(registrado_en(&base, Path::new(r"d:\KIT\Sumatra-Libra.EXE")));
        assert!(!registrado_en(&base, Path::new(r"D:\otro\sumatra-libra.exe")));
        assert_eq!(
            crate::entorno::registro_texto(
                HKEY_CURRENT_USER,
                &format!("{base}\\SumatraLibra\\Capabilities\\FileAssociations"),
                Some(".epub")
            )
            .as_deref(),
            Some(PROGID)
        );
        borrar_rama("Software\\SumatraLibraPruebas");
        assert!(!registrado_en(&base, exe));
    }
}
