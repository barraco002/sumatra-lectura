//! Libros que Sumatra no puede abrir sin colgarse.
//!
//! SumatraPDF 3.7 abre un EPUB (y un FB2) con MuPDF, que maqueta el libro
//! ENTERO en memoria antes de dejar leer o saltar a un capítulo. Medido el
//! 2026-12-11 en esta PC: un EPUB con 44 MB de XHTML abre usando ~435 MB;
//! uno con 244 MB de XHTML (1.887 capítulos) dejó Sumatra «No responde» y sin
//! memoria libre. Ningún ajuste de Sumatra lo evita, así que Sumatra Libra lo
//! mide ANTES de abrir (solo el directorio del ZIP: milisegundos) y ofrece
//! una salida: el PDF hermano, el visor de calibre o abrir igual.
//!
//! Los PDF no entran aquí: Sumatra los dibuja página a página.

use std::path::{Path, PathBuf};

/// Memoria que pide MuPDF por byte de XHTML (435 MB / 43,6 MB medidos).
pub const FACTOR_RAM: u64 = 10;
/// A partir de aquí el libro es pesado aunque sobre memoria: la maquetación
/// entera tarda minutos y bloquea la ventana.
pub const UMBRAL_TEXTO: u64 = 100_000_000;
/// Por debajo de esto nunca se avisa (los libros normales no pasan de 5 MB).
pub const MINIMO_TEXTO: u64 = 25_000_000;
/// Fracción de la memoria libre que se acepta gastar en un solo libro.
const FRACCION_RAM_LIBRE: f64 = 0.6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peso {
    /// Bytes de texto que Sumatra tiene que maquetar (XHTML descomprimido).
    pub texto: u64,
    /// Documentos (capítulos) del libro.
    pub documentos: usize,
}

impl Peso {
    pub fn ram_estimada(&self) -> u64 {
        self.texto.saturating_mul(FACTOR_RAM)
    }
}

fn extension(ruta: &Path) -> String {
    ruta.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// ¿Es de un formato que Sumatra maqueta entero (y que `medir` sabe medir)?
pub fn medible(ruta: &Path) -> bool {
    matches!(extension(ruta).as_str(), "epub" | "fb2" | "fbz" | "fb2z" | "mobi" | "azw" | "azw3" | "prc")
        || nombre_minusculas(ruta).ends_with(".fb2.zip")
}

/// Mide el libro sin descomprimir nada: suma los tamaños que declara el
/// directorio central del ZIP para los (X)HTML. None = no aplica o no se
/// pudo leer (en ese caso se abre como siempre).
pub fn medir(ruta: &Path) -> Option<Peso> {
    match extension(ruta).as_str() {
        "epub" => {
            let archivo = std::fs::File::open(ruta).ok()?;
            let mut z = zip::ZipArchive::new(archivo).ok()?;
            let mut texto = 0u64;
            let mut documentos = 0usize;
            // `by_index_raw` lee solo la cabecera de la entrada: no descomprime.
            for i in 0..z.len() {
                let Ok(e) = z.by_index_raw(i) else { continue };
                let Ok(n) = e.name().map(|n| n.to_ascii_lowercase()) else { continue };
                if n.ends_with(".xhtml") || n.ends_with(".html") || n.ends_with(".htm") {
                    documentos += 1;
                    texto = texto.saturating_add(e.size());
                }
            }
            Some(Peso { texto, documentos })
        }
        "fb2" => {
            let tam = std::fs::metadata(ruta).ok()?.len();
            Some(Peso { texto: tam, documentos: 1 })
        }
        // FB2 comprimido: lo que pesa el .fb2 de dentro.
        "fbz" | "fb2z" | "zip"
            if extension(ruta) == "fbz" || extension(ruta) == "fb2z" || nombre_minusculas(ruta).ends_with(".fb2.zip") =>
        {
            let mut z = zip::ZipArchive::new(std::fs::File::open(ruta).ok()?).ok()?;
            let mut texto = 0u64;
            for i in 0..z.len() {
                let Ok(e) = z.by_index_raw(i) else { continue };
                if e.name().is_ok_and(|n| n.to_ascii_lowercase().ends_with(".fb2")) {
                    texto = texto.saturating_add(e.size());
                }
            }
            Some(Peso { texto, documentos: 1 })
        }
        // Sumatra también maqueta entero un MOBI/AZW3. El registro 0 de la
        // base PalmDB dice cuánto texto descomprimido tiene.
        "mobi" | "azw" | "azw3" | "prc" => {
            let mut cabecera = [0u8; 86];
            let mut f = std::fs::File::open(ruta).ok()?;
            std::io::Read::read_exact(&mut f, &mut cabecera).ok()?;
            let texto = texto_palmdoc(&cabecera, &mut f)?;
            Some(Peso { texto, documentos: 1 })
        }
        _ => None,
    }
}

fn nombre_minusculas(ruta: &Path) -> String {
    ruta.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Largo del texto de un PalmDB (MOBI): cabecera de 78 bytes, luego la lista
/// de registros (8 bytes cada uno, el primero con su posición); el registro 0
/// empieza con compresión (2), nada (2) y el largo del texto (4, big-endian).
fn texto_palmdoc(cabecera: &[u8; 86], f: &mut std::fs::File) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    if &cabecera[60..68] != b"BOOKMOBI" && &cabecera[60..68] != b"TEXtREAd" {
        return None;
    }
    let inicio = u32::from_be_bytes(cabecera[78..82].try_into().ok()?) as u64;
    f.seek(SeekFrom::Start(inicio)).ok()?;
    let mut r0 = [0u8; 8];
    f.read_exact(&mut r0).ok()?;
    Some(u32::from_be_bytes(r0[4..8].try_into().ok()?) as u64)
}

/// Memoria física libre ahora mismo, en bytes.
pub fn ram_libre() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut estado = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut estado) }.ok()?;
    Some(estado.ullAvailPhys)
}

/// ¿Conviene avisar antes de abrirlo en Sumatra?
pub fn es_pesado(peso: &Peso, libre: Option<u64>) -> bool {
    if peso.texto < MINIMO_TEXTO {
        return false;
    }
    if peso.texto >= UMBRAL_TEXTO {
        return true;
    }
    match libre {
        Some(l) => peso.ram_estimada() as f64 > l as f64 * FRACCION_RAM_LIBRE,
        None => false,
    }
}

/// «244 MB», «2,4 GB» (decimal, como el Explorador muestra «MB» al usuario).
pub fn tamano_legible(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0).replace('.', ",")
    } else if mb >= 1.0 {
        format!("{:.0} MB", mb)
    } else {
        format!("{} KB", (bytes as f64 / 1e3).ceil() as u64)
    }
}

pub fn miles(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Explicación en una o dos frases para el diálogo.
pub fn describir(peso: &Peso, libre: Option<u64>) -> String {
    let donde = if peso.documentos > 1 { format!(" en {} capítulos", miles(peso.documentos)) } else { String::new() };
    let mut s = format!(
        "Tiene {} de texto{donde}. Sumatra lo maqueta entero en memoria antes de dejarte leer: \
         necesitaría unos {}",
        tamano_legible(peso.texto),
        tamano_legible(peso.ram_estimada())
    );
    match libre {
        Some(l) => s.push_str(&format!(" y ahora hay {} libres.", tamano_legible(l))),
        None => s.push('.'),
    }
    s
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Alternativa {
    /// Un PDF del mismo libro junto al EPUB.
    Pdf(PathBuf),
    /// El visor de calibre (procesa el EPUB capítulo a capítulo).
    Calibre(PathBuf),
}

/// PDF hermanos: «X-con-indice.pdf» primero, luego «X.pdf», luego cualquier
/// «X*.pdf» de la misma carpeta.
pub fn pdf_hermanos(ruta: &Path) -> Vec<PathBuf> {
    // Con ruta relativa sin carpeta («libro.epub») parent() es Some("") y
    // read_dir("") falla: el directorio actual es ".".
    let dir = ruta.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let Some(stem) = ruta.file_stem() else { return Vec::new() };
    let stem = stem.to_string_lossy().to_lowercase();
    // En «libro.fb2.zip» el file_stem es «libro.fb2»: el libro es «libro».
    let raiz = stem.strip_suffix(".fb2").unwrap_or(&stem).to_string();
    let mut encontrados: Vec<(u8, PathBuf)> = Vec::new();
    let Ok(lectura) = std::fs::read_dir(dir) else { return Vec::new() };
    for e in lectura.flatten() {
        let p = e.path();
        if !p.is_file() || extension(&p) != "pdf" {
            continue;
        }
        let Some(stem) = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()) else { continue };
        if !stem.starts_with(&raiz) {
            continue;
        }
        let resto = &stem[raiz.len()..];
        let prioridad = if resto.contains("indice") || resto.contains("índice") {
            0
        } else if resto.is_empty() {
            1
        } else {
            2
        };
        encontrados.push((prioridad, p));
    }
    encontrados.sort();
    encontrados.into_iter().map(|(_, p)| p).collect()
}

/// El visor de calibre instalado, si lo hay.
pub fn visor_calibre() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CALIBRE_VIEWER").map(PathBuf::from) {
        if p.is_file() {
            return Some(p);
        }
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
            for carpeta in ["Calibre2", "Calibre"] {
                let p = base.join(carpeta).join("ebook-viewer.exe");
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

pub fn alternativas(ruta: &Path) -> Vec<Alternativa> {
    let mut v: Vec<Alternativa> = pdf_hermanos(ruta).into_iter().take(1).map(Alternativa::Pdf).collect();
    // El visor de calibre abre los mismos libros de texto que aquí se miden
    // (incluidos los .fb2z y .fb2.zip, que antes se quedaban sin alternativa).
    if medible(ruta) {
        if let Some(c) = visor_calibre() {
            v.push(Alternativa::Calibre(c));
        }
    }
    v
}

// ------------------------------------------------------------ «no volver a avisar»

fn ruta_permitidos() -> PathBuf {
    crate::entorno::carpeta_estado().join("pesados-permitidos.txt")
}

/// Clave del libro: ruta + tamaño (si el archivo cambia, se vuelve a avisar).
fn clave(ruta: &Path) -> String {
    let tam = std::fs::metadata(ruta).map(|m| m.len()).unwrap_or(0);
    format!("{}|{tam}", ruta.display()).to_lowercase()
}

pub fn permitido(ruta: &Path) -> bool {
    let c = clave(ruta);
    std::fs::read_to_string(ruta_permitidos())
        .map(|t| t.lines().any(|l| l.trim() == c))
        .unwrap_or(false)
}

pub fn permitir(ruta: &Path) {
    permitir_en(&ruta_permitidos(), ruta);
}

/// Como `permitir` pero con ruta de archivo explícita (seam para pruebas).
/// Asegura el salto de línea previo: si el archivo existente no terminaba en
/// `\n` (editado a mano), la entrada nueva no se pegaba a la anterior.
fn permitir_en(destino: &Path, ruta: &Path) {
    if let Some(p) = destino.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let mut texto = std::fs::read_to_string(destino).unwrap_or_default();
    let c = clave(ruta);
    if !texto.lines().any(|l| l.trim() == c) {
        if !texto.is_empty() && !texto.ends_with('\n') {
            texto.push('\n');
        }
        texto.push_str(&c);
        texto.push('\n');
        let _ = std::fs::write(destino, texto);
    }
}

// ------------------------------------------------------------ libros lanzados

fn ruta_lanzados() -> PathBuf {
    crate::entorno::carpeta_estado().join("lanzados.txt")
}

/// Anota un libro abierto por Sumatra Libra: el vigía de ventanas colgadas
/// lo encuentra aunque Sumatra aún no lo haya guardado en su historial.
pub fn anotar_lanzado(ruta: &Path) {
    let destino = ruta_lanzados();
    if let Some(p) = destino.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let nueva = ruta.display().to_string();
    let mut lineas: Vec<String> = std::fs::read_to_string(&destino)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.eq_ignore_ascii_case(&nueva))
        .map(str::to_string)
        .collect();
    lineas.insert(0, nueva);
    lineas.truncate(50);
    let _ = std::fs::write(&destino, lineas.join("\n") + "\n");
}

/// Los libros anotados por `anotar_lanzado`, el más reciente primero.
pub fn lanzados() -> Vec<PathBuf> {
    std::fs::read_to_string(ruta_lanzados())
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Write;

    fn epub_de(nombre: &str, capitulos: usize, bytes_por_capitulo: usize) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("libra-pesado-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let ruta = dir.join(nombre);
        let f = std::fs::File::create(&ruta).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let op = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("mimetype", op).unwrap();
        z.write_all(b"application/epub+zip").unwrap();
        let relleno = "a".repeat(bytes_por_capitulo);
        for i in 0..capitulos {
            z.start_file(format!("OEBPS/c{i}.xhtml"), op).unwrap();
            z.write_all(relleno.as_bytes()).unwrap();
        }
        z.start_file("OEBPS/estilo.css", op).unwrap();
        z.write_all(b"p{}").unwrap();
        z.finish().unwrap();
        ruta
    }

    #[test]
    fn mide_el_texto_descomprimido_sin_contar_css() {
        let ruta = epub_de("medir.epub", 3, 1000);
        let p = medir(&ruta).unwrap();
        assert_eq!(p, Peso { texto: 3000, documentos: 3 });
        assert_eq!(p.ram_estimada(), 30_000);
    }

    #[test]
    fn umbrales() {
        let chico = Peso { texto: 5_000_000, documentos: 40 };
        let medio = Peso { texto: 44_000_000, documentos: 200 };
        let enorme = Peso { texto: 244_000_000, documentos: 1887 };
        assert!(!es_pesado(&chico, Some(100)));
        assert!(!es_pesado(&medio, Some(3_200_000_000)));
        assert!(es_pesado(&medio, Some(500_000_000)));
        assert!(es_pesado(&enorme, Some(64_000_000_000)));
        assert!(es_pesado(&enorme, None));
    }

    #[test]
    fn textos_legibles() {
        assert_eq!(tamano_legible(243_608_467), "244 MB");
        assert_eq!(tamano_legible(2_436_084_670), "2,4 GB");
        assert_eq!(tamano_legible(2_521), "3 KB");
        assert_eq!(miles(1887), "1.887");
        assert_eq!(miles(36241), "36.241");
        assert_eq!(miles(12), "12");
        let d = describir(&Peso { texto: 243_608_467, documentos: 1887 }, Some(3_200_000_000));
        assert!(d.contains("244 MB") && d.contains("1.887") && d.contains("2,4 GB") && d.contains("3,2 GB"), "{d}");
    }

    #[test]
    fn pdf_hermano_con_indice_primero() {
        let ruta = epub_de("OBRA.epub", 1, 10);
        let dir = ruta.parent().unwrap();
        for n in ["OBRA.pdf", "OBRA-con-indice.pdf", "OTRA.pdf"] {
            std::fs::write(dir.join(n), b"%PDF").unwrap();
        }
        let h = pdf_hermanos(&ruta);
        assert_eq!(h.len(), 2);
        assert!(h[0].ends_with("OBRA-con-indice.pdf"));
        assert!(h[1].ends_with("OBRA.pdf"));
    }

    #[test]
    fn mide_mobi_por_su_cabecera() {
        let mut datos = vec![0u8; 78 + 8 + 2];
        datos[60..68].copy_from_slice(b"BOOKMOBI");
        datos[76..78].copy_from_slice(&1u16.to_be_bytes());
        datos[78..82].copy_from_slice(&88u32.to_be_bytes());
        datos.extend_from_slice(&[0, 2, 0, 0]);
        datos.extend_from_slice(&123_456_789u32.to_be_bytes());
        let ruta = std::env::temp_dir().join(format!("libra-peso-{}.azw3", std::process::id()));
        std::fs::write(&ruta, &datos).unwrap();
        let peso = medir(&ruta).unwrap();
        let _ = std::fs::remove_file(&ruta);
        assert_eq!(peso.texto, 123_456_789);
        assert!(es_pesado(&peso, Some(u64::MAX)));
        let otro = std::env::temp_dir().join(format!("libra-peso-{}.mobi", std::process::id()));
        std::fs::write(&otro, vec![0u8; 200]).unwrap();
        assert!(medir(&otro).is_none(), "sin firma BOOKMOBI no se mide");
        let _ = std::fs::remove_file(&otro);
    }

    #[test]
    fn permitir_en_archivo_sin_salto_final_no_pega_entradas() {
        let dir = std::env::temp_dir().join(format!("libra-permitir-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let destino = dir.join("pesados-permitidos.txt");
        let a = PathBuf::from(r"C:\libros\Uno.epub");
        let b = PathBuf::from(r"C:\libros\Dos.epub");
        std::fs::write(&destino, "c:\\libros\\otro.epub|100").unwrap();
        permitir_en(&destino, &a);
        permitir_en(&destino, &b);
        let t = std::fs::read_to_string(&destino).unwrap();
        let lineas: Vec<&str> = t.lines().collect();
        assert_eq!(lineas.len(), 3, "tres líneas separadas: {t:?}");
        assert_eq!(lineas[1], clave(&a));
        assert_eq!(lineas[2], clave(&b));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mide_fb2z_y_conserva_fbz() {
        let dir = std::env::temp_dir().join(format!("libra-pesado-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let crear = |nombre: &str, bytes: usize| -> PathBuf {
            let ruta = dir.join(nombre);
            let f = std::fs::File::create(&ruta).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let op = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            z.start_file("interior.fb2", op).unwrap();
            z.write_all("a".repeat(bytes).as_bytes()).unwrap();
            z.finish().unwrap();
            ruta
        };
        // Un `.fb2z` con 25 MB declarados de FB2: medible, medido y pesado
        // con los umbrales existentes (25 MB × 10 = 250 MB de RAM estimada).
        let ruta = crear("libro.fb2z", 25_000_000);
        assert!(medible(&ruta), ".fb2z debe ser medible");
        let peso = medir(&ruta).expect(".fb2z debe medirse");
        assert_eq!(peso, Peso { texto: 25_000_000, documentos: 1 });
        assert!(es_pesado(&peso, Some(100_000_000)));
        let _ = std::fs::remove_file(&ruta);
        // `fbz` y `.fb2.zip` siguen midiéndose como antes.
        for nombre in ["libro.fbz", "libro.fb2.zip"] {
            let r = crear(nombre, 1234);
            assert!(medible(&r), "{nombre} debe seguir siendo medible");
            assert_eq!(medir(&r).unwrap().texto, 1234, "{nombre}");
            let _ = std::fs::remove_file(&r);
        }
        // Un .fb2.zip pesado también ofrece el PDF hermano (la raíz del PDF
        // es «solo», no «solo.fb2»).
        let fb2zip = crear("solo.fb2.zip", 25_000_000);
        std::fs::write(dir.join("solo.pdf"), b"%PDF").unwrap();
        let hs = pdf_hermanos(&fb2zip);
        assert!(
            hs.iter().any(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("solo.pdf"))),
            "{hs:?}"
        );
        assert!(alternativas(&fb2zip).iter().any(|a| matches!(a, Alternativa::Pdf(_))));
        let _ = std::fs::remove_file(&fb2zip);
    }
}
