//! Log rotativo pequeño en `%LOCALAPPDATA%\SumatraLibra\sumatra-libra.log`
//! (nunca en la carpeta del repo). Una línea por suceso: el demonio no tiene
//! consola, así se ve qué pasó.
//!
//! Fallo visible sin ciclos: [`registrar`] devuelve si la línea se escribió.
//! Si no pudo y es el primer fallo tras un éxito, avisa una vez por la
//! bandeja ([`crate::bandeja::aviso`], que no hace nada si el icono aún no
//! está instalado) y no vuelve a avisar hasta que un log vuelva a escribirse:
//! un disco lleno no inunda la bandeja. `bandeja` nunca llama a este módulo,
//! así que el aviso no puede reentrar en el log ni crear recursión; los
//! llamadores que ignoren el retorno siguen compilando igual que antes.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub fn ruta_log() -> PathBuf {
    crate::entorno::carpeta_estado().join("sumatra-libra.log")
}

fn fecha_hora_local() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// Prefijo de la línea de log: fecha y hora locales y PID del proceso,
/// seguidos del mensaje intacto (los consumidores buscan substrings del
/// mensaje, como «copiado», y no deben romperse).
pub fn formatear_linea(fecha_hora: &str, pid: u32, mensaje: &str) -> String {
    format!("{fecha_hora} pid={pid} {mensaje}")
}

/// Tamaño a partir del cual el log rota y se queda una generación (.1).
const LIMITE_LOG_BYTES: u64 = 512 * 1024;

/// Hubo un fallo de escritura ya anunciado por la bandeja y aún sin éxito.
/// Solo se anuncia la primera vez de cada racha (ver la nota del módulo).
static FALLO_LOG_ANUNCIADO: AtomicBool = AtomicBool::new(false);

fn sanitizar(mensaje: &str) -> String {
    // También los \r sueltos: si no, un mensaje puede partir la línea del log.
    mensaje.replace(['\r', '\n'], " | ")
}

fn debe_rotar(len: u64) -> bool {
    len > LIMITE_LOG_BYTES
}

/// Rotación simple: si el log supera 512 KB pasa a ser la generación `.1`
/// (sustituyendo la anterior). Nunca trunca el log en curso: si la .1 no se
/// puede borrar o el renombrado falla (p. ej. abierta en un editor), se sigue
/// añadiendo al archivo entero y las líneas quedan completas; el
/// siguiente intento lo vuelve a intentar. Devuelve false si hacía falta
/// rotar y no se pudo. La línea que se escribe después queda siempre entera.
fn rotar_si_hace_falta(ruta: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(ruta) else {
        return true; // aún no hay log: nada que rotar
    };
    if !debe_rotar(meta.len()) {
        return true;
    }
    let anterior = ruta.with_extension("log.1");
    // En Windows renombrar sobre un destino existente puede fallar: primero
    // se retira la generación anterior (es la que se descarta, entera).
    if std::fs::metadata(&anterior).is_ok() && std::fs::remove_file(&anterior).is_err() {
        return false;
    }
    std::fs::rename(ruta, anterior).is_ok()
}

/// Escribe una línea en `ruta` (creando el padre si hace falta). Devuelve
/// false sin escribir nada si no se puede abrir/escribir; nunca deja la
/// línea a medias a propósito: o va entera con su `\n` o no va.
/// Guarda RAII del mutex nombrado del log: serializa rotar+escribir entre
/// procesos (sin él, dos procesos rotando a la vez podían renombrar el log
/// recién creado a `.1` y perder la generación anterior). Si no se puede
/// tomar, se escribe sin lock (mejor esfuerzo, como hasta ahora).
struct GuardiaLog(Option<windows::Win32::Foundation::HANDLE>);

impl GuardiaLog {
    fn adquirir() -> Self {
        use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject, INFINITE};
        use windows::core::PCWSTR;
        let nombre: Vec<u16> = "Local\\SumatraLibraLog".encode_utf16().chain(std::iter::once(0)).collect();
        let mango = match unsafe { CreateMutexW(None, false, PCWSTR(nombre.as_ptr())) } {
            Ok(m) => m,
            Err(_) => return Self(None),
        };
        match unsafe { WaitForSingleObject(mango, INFINITE) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Self(Some(mango)),
            _ => {
                unsafe {
                    let _ = CloseHandle(mango);
                }
                Self(None)
            }
        }
    }
}

impl Drop for GuardiaLog {
    fn drop(&mut self) {
        if let Some(mango) = self.0 {
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::System::Threading::ReleaseMutex;
            unsafe {
                let _ = ReleaseMutex(mango);
                let _ = CloseHandle(mango);
            }
        }
    }
}

fn registrar_en(ruta: &Path, fecha_hora: &str, pid: u32, mensaje: &str) -> bool {
    let _guardia_log = GuardiaLog::adquirir();
    if let Some(padre) = ruta.parent() {
        if !padre.as_os_str().is_empty() && std::fs::create_dir_all(padre).is_err() {
            return false;
        }
    }
    let _ = rotar_si_hace_falta(ruta);
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(ruta) else {
        return false;
    };
    let original = f.metadata().map(|m| m.len()).unwrap_or(0);
    let linea = formatear_linea(fecha_hora, pid, &sanitizar(mensaje));
    // Una sola escritura con su salto: writeln! hace dos WriteFile y con dos
    // procesos escribiendo a la vez las líneas se podían intercalar.
    let mut datos = linea.into_bytes();
    datos.push(b'\n');
    let ok = f.write_all(&datos).is_ok() && f.flush().is_ok();
    if !ok {
        // Escritura parcial (disco lleno): retirar lo que haya entrado para
        // no dejar la línea a medias en el log.
        let _ = f.set_len(original);
    }
    ok
}

/// Registra un suceso en el log. Devuelve true si la línea se escribió (en
/// `cfg(test)` no se escribe nada a propósito, para no ensuciar el log real,
/// y se devuelve true: no es un fallo). Ante un fallo real se avisa por la
/// bandeja una vez por racha, como documenta el módulo.
pub fn registrar(mensaje: &str) -> bool {
    // Las pruebas unitarias no ensucian el log real del usuario.
    if cfg!(test) {
        return true;
    }
    let ok = registrar_en(
        &ruta_log(),
        &fecha_hora_local(),
        std::process::id(),
        mensaje,
    );
    if ok {
        FALLO_LOG_ANUNCIADO.store(false, Ordering::Relaxed);
    } else if !FALLO_LOG_ANUNCIADO.swap(true, Ordering::Relaxed) {
        crate::bandeja::aviso(
            "Sumatra Libra",
            "No pude escribir el log (sumatra-libra.log); este aviso se repite solo si el log vuelve a funcionar y a fallar.",
            true,
        );
    }
    ok
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn linea_de_log_lleva_fecha_pid_y_mensaje_intacto() {
        let linea = formatear_linea("2026-12-12 03:04:05", 4242, "copiado «X» (10 car.) de Y");
        assert!(linea.starts_with("2026-12-12 03:04:05"), "{linea}");
        assert!(linea.contains("pid=4242"), "{linea}");
        // El mensaje queda intacto tras el prefijo: los consumidores del log
        // buscan substrings como «copiado» y no deben romperse.
        assert!(linea.ends_with("copiado «X» (10 car.) de Y"), "{linea}");
    }

    fn dir_temporal(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("sumatra-libra-registro-{}-{nombre}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("crear el dir temporal");
        dir
    }

    #[test]
    fn rotacion_solo_pasado_el_umbral() {
        assert!(!debe_rotar(LIMITE_LOG_BYTES));
        assert!(debe_rotar(LIMITE_LOG_BYTES + 1));
    }

    #[test]
    fn registrar_en_escribe_una_linea_sin_saltos() {
        let dir = dir_temporal("una-linea");
        let ruta = dir.join("prueba.log");
        assert!(registrar_en(&ruta, "2026-12-12 03:04:05", 4242, "hola\nmundo"));
        let contenido = std::fs::read_to_string(&ruta).expect("leer el log");
        assert_eq!(contenido, "2026-12-12 03:04:05 pid=4242 hola | mundo\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn registrar_en_sanitiza_retorno_de_carro() {
        let dir = dir_temporal("cr");
        let ruta = dir.join("prueba.log");
        assert!(registrar_en(&ruta, "2026-12-12 03:04:05", 1, "uno\rdos\r\ntres"));
        let contenido = std::fs::read_to_string(&ruta).expect("leer el log");
        assert_eq!(contenido, "2026-12-12 03:04:05 pid=1 uno | dos |  | tres\n");
        assert_eq!(contenido.lines().count(), 1, "todo en una sola línea: {contenido:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotacion_deja_una_generacion_completa() {
        let dir = dir_temporal("rotacion");
        let ruta = dir.join("prueba.log");
        let linea_relleno = "2026-12-12 03:04:05 pid=1 relleno relleno relleno";
        let mut viejo = String::new();
        while (viejo.len() as u64) <= LIMITE_LOG_BYTES {
            viejo.push_str(linea_relleno);
            viejo.push('\n');
        }
        std::fs::write(&ruta, &viejo).expect("escribir el log viejo");
        // Una generación anterior ya ocupada debe ser sustituida, no truncar.
        let anterior = ruta.with_extension("log.1");
        std::fs::write(&anterior, "generacion anterior\n").expect("escribir la .1");
        assert!(registrar_en(&ruta, "2026-12-12 03:04:06", 7, "tras rotar"));
        let generacion = std::fs::read_to_string(&anterior).expect("leer la .1");
        assert_eq!(generacion, viejo);
        assert!(generacion.ends_with('\n'));
        assert!(
            generacion.lines().all(|l| l.starts_with("2026-12-12")),
            "ninguna linea de la generación queda truncada"
        );
        assert_eq!(generacion.lines().last(), Some(linea_relleno));
        let nuevo = std::fs::read_to_string(&ruta).expect("leer el log nuevo");
        assert_eq!(nuevo, "2026-12-12 03:04:06 pid=7 tras rotar\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn registrar_en_devuelve_falso_sin_escribir() {
        let dir = dir_temporal("fallo");
        // La ruta del log es un directorio: abrir para añadir falla.
        let ruta_dir = dir.join("no-soy-un-archivo");
        std::fs::create_dir_all(&ruta_dir).expect("crear el dir");
        assert!(!registrar_en(&ruta_dir, "2026-12-12 03:04:05", 1, "hola"));
        // O el padre es un archivo, no una carpeta.
        let padre_archivo = dir.join("padre-archivo");
        std::fs::write(&padre_archivo, "x").expect("escribir el archivo padre");
        assert!(!registrar_en(
            &padre_archivo.join("prueba.log"),
            "2026-12-12 03:04:05",
            1,
            "hola"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn registrar_en_pruebas_no_tiene_efecto() {
        // En cfg(test) registrar no toca el log real y no se anuncia como fallo.
        assert!(registrar("esto no debe escribirse en el log real"));
    }
}
