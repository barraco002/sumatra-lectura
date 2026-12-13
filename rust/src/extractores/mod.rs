//! Extracción de índice y texto de capítulos (EPUB, PDF, Markdown, texto y
//! HTML), con paridad frente al copiador Python del kit. Cada formato expone
//! sus `entradas_*` y su `texto_capitulo_*`; aquí viven los tipos comunes.

pub mod epub;
pub mod html;
pub mod pdf;
pub mod texto;

use std::path::{Path, PathBuf};

/// Dónde vive cada entrada del índice dentro del libro.
#[derive(Clone, Debug, PartialEq)]
pub enum Destino {
    /// EPUB: índice en el lomo (≥0 vale; −1 = sin sitio real) y fragmento.
    Spine { indice: i32, fragmento: String },
    /// PDF: página (0-based) del marcador.
    Pagina(u32),
    /// MD/TXT: línea donde empieza el capítulo.
    Linea(usize),
    /// HTML suelto: bloque donde empieza el capítulo.
    Bloque(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entrada {
    pub nivel: u32,
    pub titulo: String,
    pub destino: Destino,
}

impl Entrada {
    pub fn new(nivel: u32, titulo: impl Into<String>, destino: Destino) -> Self {
        Entrada { nivel, titulo: titulo.into(), destino }
    }

    /// Entrada sin sitio real en el libro (no debe cortar capítulos ajenos).
    pub fn sin_sitio(&self) -> bool {
        matches!(self.destino, Destino::Spine { indice, .. } if indice < 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpcionesExtraccion {
    /// Quitar cabeceras/pies repetidos en ≥3 páginas (PDF).
    pub quitar_cabeceras: bool,
    /// Insertar marcadores discretos «[p. N]» entre páginas (PDF).
    pub marcar_paginas: bool,
    /// Unir palabras partidas con guion al final de línea (PDF).
    pub unir_guiones: bool,
}

impl Default for OpcionesExtraccion {
    fn default() -> Self {
        OpcionesExtraccion { quitar_cabeceras: true, marcar_paginas: false, unir_guiones: true }
    }
}

/// El índice como texto plano: una entrada por línea, 2 espacios por nivel.
pub fn a_texto(entradas: &[Entrada]) -> String {
    let mut lineas = Vec::new();
    for e in entradas {
        let titulo = e.titulo.split_whitespace().collect::<Vec<_>>().join(" ");
        if !titulo.is_empty() {
            lineas.push(format!("{}{}", "  ".repeat(e.nivel as usize), titulo));
        }
    }
    lineas.join("\n")
}

/// La primera entrada posterior que cierra el capítulo: misma jerarquía o más
/// arriba. Así, el padre incluye sus secciones; la sección para en la siguiente.
pub fn siguiente_tras<'a>(entradas: &'a [Entrada], i: usize) -> Option<&'a Entrada> {
    entradas[i + 1..].iter().find(|e| e.nivel <= entradas[i].nivel)
}

/// La entrada que cierra la `i`: con `incluir_hijos`, la primera de su nivel o
/// superior (el padre arrastra sus secciones); sin él, la siguiente entrada de
/// cualquier nivel («Copiar solo esta sección»). `valida` descarta entradas
/// sin sitio real, que no deben cortar.
pub fn cierre<'a>(
    entradas: &'a [Entrada],
    i: usize,
    incluir_hijos: bool,
    valida: impl Fn(&Entrada) -> bool,
) -> Option<&'a Entrada> {
    entradas[i + 1..]
        .iter()
        .find(|e| (!incluir_hijos || e.nivel <= entradas[i].nivel) && valida(e))
}

/// Igual, pero saltando las entradas que `valida` rechaza (p. ej. sin sitio:
/// no deben cortar el capítulo).
pub fn siguiente_tras_valida<'a>(
    entradas: &'a [Entrada],
    i: usize,
    valida: impl Fn(&Entrada) -> bool,
) -> Option<&'a Entrada> {
    entradas[i + 1..].iter().find(|e| e.nivel <= entradas[i].nivel && valida(e))
}

/// Antepone el título salvo que el texto ya empiece por él (sin duplicar el
/// encabezado del cuerpo cuando coincide). En PDF el encabezado llega como
/// primera línea (o partido en dos o tres) sin línea en blanco detrás, así
/// que se comparan también las primeras líneas, no solo el primer párrafo.
pub fn con_titulo(titulo: &str, texto: &str) -> String {
    if texto.is_empty() {
        return titulo.to_string();
    }
    use crate::limpieza::normalizar;
    let objetivo = normalizar(titulo);
    let primer_bloque = texto.split("\n\n").next().unwrap_or("");
    let mut mismo = normalizar(primer_bloque) == objetivo;
    if !mismo && !objetivo.is_empty() {
        let mut acumulado = String::new();
        for linea in texto.lines().filter(|l| !l.trim().is_empty()).take(3) {
            if !acumulado.is_empty() {
                acumulado.push(' ');
            }
            acumulado.push_str(linea);
            let n = normalizar(&acumulado);
            if n == objetivo {
                mismo = true;
                break;
            }
            if n.len() >= objetivo.len() {
                break;
            }
        }
    }
    if mismo {
        texto.to_string()
    } else {
        format!("{titulo}\n\n{texto}")
    }
}

fn extension(ruta: &Path) -> String {
    ruta.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Las entradas del índice de un libro, según su formato.
pub fn entradas_de(ruta: &Path) -> Result<Vec<Entrada>, String> {
    match extension(ruta).as_str() {
        "epub" => epub::entradas_epub(ruta),
        "pdf" => pdf::entradas_pdf(ruta),
        "html" | "htm" | "xhtml" => html::entradas_html(ruta),
        "md" | "markdown" | "txt" | "text" => texto::entradas_texto(ruta),
        ext => Err(format!(
            "Este copiador lee EPUB, PDF, Markdown, texto y HTML; «{}» es «{}».",
            ruta.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            if ext.is_empty() { "sin extensión".to_string() } else { format!(".{ext}") }
        )),
    }
}

/// El texto completo de la entrada `i` (con sus subcapítulos).
pub fn texto_capitulo(
    ruta: &Path,
    entradas: &[Entrada],
    i: usize,
    opciones: &OpcionesExtraccion,
) -> Result<String, String> {
    texto_entrada(ruta, entradas, i, true, opciones)
}

/// Solo esta sección, sin subcapítulos (el menú contextual lo ofrece aparte).
pub fn texto_seccion(
    ruta: &Path,
    entradas: &[Entrada],
    i: usize,
    opciones: &OpcionesExtraccion,
) -> Result<String, String> {
    texto_entrada(ruta, entradas, i, false, opciones)
}

fn texto_entrada(
    ruta: &Path,
    entradas: &[Entrada],
    i: usize,
    incluir_hijos: bool,
    opciones: &OpcionesExtraccion,
) -> Result<String, String> {
    match &entradas[i].destino {
        Destino::Pagina(_) => pdf::texto_capitulo_pdf(ruta, entradas, i, incluir_hijos, opciones),
        Destino::Linea(_) => texto::texto_capitulo_texto(ruta, entradas, i, incluir_hijos),
        Destino::Bloque(_) => html::texto_capitulo_html(ruta, entradas, i, incluir_hijos),
        Destino::Spine { .. } => epub::texto_capitulo_epub(ruta, entradas, i, incluir_hijos),
    }
}

/// Texto de las páginas `ini..=fin` (1-based) de un PDF: el respaldo para
/// libros sin índice utilizable.
pub fn texto_rango_paginas(
    ruta: &Path,
    ini: u32,
    fin: u32,
    opciones: &OpcionesExtraccion,
) -> Result<String, String> {
    if extension(ruta) != "pdf" {
        return Err("El rango de páginas solo aplica a PDF.".to_string());
    }
    pdf::texto_paginas(ruta, ini, fin, opciones)
}

pub fn nombre_sin_extension(ruta: &Path) -> String {
    ruta.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Documento".to_string())
}

pub fn ruta_string(p: &Path) -> PathBuf {
    p.to_path_buf()
}

#[cfg(test)]
mod pruebas {
    use super::con_titulo;

    #[test]
    fn el_titulo_no_se_duplica() {
        // EPUB: el encabezado es su propio párrafo.
        assert_eq!(con_titulo("Capítulo 1", "Capítulo 1\n\nTexto."), "Capítulo 1\n\nTexto.");
        // PDF: el encabezado es la primera línea, pegada al cuerpo.
        assert_eq!(con_titulo("Capítulo 21", "Capítulo 21\nLa niña leyó."), "Capítulo 21\nLa niña leyó.");
        // PDF: el encabezado partido en dos líneas.
        assert_eq!(con_titulo("Libro I. El origen", "LIBRO I.\nEl origen\nTexto."), "LIBRO I.\nEl origen\nTexto.");
        // El cuerpo empieza con la misma palabra pero no es el encabezado.
        assert_eq!(con_titulo("Casa", "Casa grande era.\nOtra."), "Casa\n\nCasa grande era.\nOtra.");
        assert_eq!(con_titulo("Título", ""), "Título");
    }
}
