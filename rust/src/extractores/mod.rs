//! Extracción de índice y texto de capítulos (EPUB, PDF, Markdown, texto y
//! HTML), con paridad frente al copiador Python del kit. Cada formato expone
//! sus `entradas_*` y su `texto_capitulo_*`; aquí viven los tipos comunes.

pub mod epub;
pub mod html;
pub mod pdf;
pub mod texto;

use std::path::Path;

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

/// La entrada que cierra la `i`: con `incluir_hijos`, la primera de su nivel o
/// superior (el padre arrastra sus secciones); sin él, la siguiente entrada de
/// cualquier nivel («Copiar solo esta sección»). `valida` descarta entradas
/// sin sitio real, que no deben cortar.
pub fn cierre(
    entradas: &[Entrada],
    i: usize,
    incluir_hijos: bool,
    valida: impl Fn(&Entrada) -> bool,
) -> Option<&Entrada> {
    if i >= entradas.len() {
        return None;
    }
    if incluir_hijos {
        siguiente_tras_valida(entradas, i, valida)
    } else {
        entradas.get(i + 1..).unwrap_or(&[]).iter().find(|e| valida(e))
    }
}

/// Dónde acaba la entrada `i` con todos sus hijos. Si la hermana siguiente no
/// tiene sitio propio (una «Parte II» que solo agrupa), el corte es la primera
/// entrada con sitio desde ella: saltarla entera copiaba también la parte II.
pub fn siguiente_tras_valida(
    entradas: &[Entrada],
    i: usize,
    valida: impl Fn(&Entrada) -> bool,
) -> Option<&Entrada> {
    if i >= entradas.len() {
        return None;
    }
    let hermana = (i + 1..entradas.len()).find(|&j| entradas[j].nivel <= entradas[i].nivel)?;
    entradas[hermana..].iter().find(|e| valida(e))
}

/// Clave de comparación de títulos: tokens en orden, sin puntuación ni
/// tildes («Capítulo 1.» y «Capítulo 1» son el mismo título aquí).
fn clave_titular(texto: &str) -> String {
    crate::limpieza::sin_tildes(texto)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `clave_titular` sin los tokens puramente numéricos del principio
/// («1. Capítulo 1» compara igual que «Capítulo 1» solo como encabezado).
fn clave_sin_numeracion_inicial(texto: &str) -> String {
    let clave = clave_titular(texto);
    let resto: Vec<&str> = clave
        .split(' ')
        .skip_while(|t| t.chars().all(|c| c.is_ascii_digit()))
        .collect();
    if resto.is_empty() || resto.len() == clave.split(' ').count() {
        clave
    } else {
        resto.join(" ")
    }
}

/// Antepone el título salvo que el texto ya empiece por él (sin duplicar el
/// encabezado del cuerpo cuando coincide). En PDF el encabezado llega como
/// primera línea (o partido en dos o tres) sin línea en blanco detrás, así
/// que se comparan también las primeras líneas, no solo el primer párrafo.
/// La comparación ignora la puntuación y una numeración inicial.
pub fn con_titulo(titulo: &str, texto: &str) -> String {
    if texto.is_empty() {
        return titulo.to_string();
    }
    let objetivo = clave_titular(titulo);
    let primer_bloque = texto.split("\n\n").next().unwrap_or("");
    let mut mismo = clave_titular(primer_bloque) == objetivo
        || (!objetivo.is_empty() && clave_sin_numeracion_inicial(primer_bloque) == objetivo);
    if !mismo && !objetivo.is_empty() {
        let mut acumulado = String::new();
        for linea in texto.lines().filter(|l| !l.trim().is_empty()).take(3) {
            if !acumulado.is_empty() {
                acumulado.push(' ');
            }
            acumulado.push_str(linea);
            let n = clave_titular(&acumulado);
            if n == objetivo || clave_sin_numeracion_inicial(&acumulado) == objetivo {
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
    if entradas.get(i).is_none() {
        return Err("índice de entrada fuera de rango".to_string());
    }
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

#[cfg(test)]
mod pruebas_cierre {
    use super::*;

    #[test]
    fn una_parte_sin_sitio_tambien_cierra_la_anterior() {
        let e = |nivel, titulo: &str, indice| Entrada::new(nivel, titulo, Destino::Spine { indice, fragmento: String::new() });
        let indice = vec![e(0, "Parte I", -1), e(1, "Uno", 0), e(0, "Parte II", -1), e(1, "Dos", 1)];
        let sitio = |x: &Entrada| matches!(x.destino, Destino::Spine { indice, .. } if indice >= 0);
        assert_eq!(cierre(&indice, 0, true, sitio).map(|x| x.titulo.as_str()), Some("Dos"));
        assert_eq!(cierre(&indice, 1, true, sitio).map(|x| x.titulo.as_str()), Some("Dos"));
        assert!(cierre(&indice, 2, true, sitio).is_none());
    }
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
        // Puntuación final del encabezado no lo vuelve otro título.
        assert_eq!(con_titulo("Capítulo 1", "Capítulo 1.\n\nTexto."), "Capítulo 1.\n\nTexto.");
        // Numeración inicial delante del mismo título en el encabezado.
        assert_eq!(con_titulo("Capítulo 1", "1. Capítulo 1\n\nTexto."), "1. Capítulo 1\n\nTexto.");
        assert_eq!(con_titulo("Capítulo 1", "1. Capítulo 1\nTexto."), "1. Capítulo 1\nTexto.");
    }
}
