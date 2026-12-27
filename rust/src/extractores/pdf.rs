//! PDF con PDFium (el motor de Chromium; `pdfium.dll` junto al exe, con el
//! caché de `pdfium-bundled` como respaldo de primer uso). Nada de parsers
//! puros: respetan CMaps, tildes y ligaduras como el lector mismo.
//!
//! Decisiones frente al Python (PyMuPDF): los marcadores válidos mandan; el
//! recorte de la primera/última página busca la línea que contiene TODAS las
//! palabras del título (prefiriendo la grafía exacta y la letra mayor), igual
//! que `_rect_titulo(..., exigir_todo=True)`. Si ninguna línea sola las
//! contiene, se prueba la ventana de 2 líneas consecutivas unidas por un
//! espacio (título partido en dos líneas físicas) y se recorta desde la
//! primera del par. NO se implementan los candidatos parciales del Python
//! (primeros 40 caracteres, primeras 4 palabras, palabra más larga): todos
//! los usos reales exigen todas las palabras. Encima se quitan cabeceras/pies
//! repetidos en ≥3 páginas (salvo títulos del rango) y se unen los guiones
//! de partición.

use super::{Entrada, Destino, OpcionesExtraccion, con_titulo, nombre_sin_extension};
use pdfium_render::prelude::*;
use std::path::Path;

/// Busca el `pdfium.dll`: variable `SUMATRA_LIBRA_PDFIUM_DLL`, junto al
/// ejecutable (la distribución normal) y, para `cargo test`, en las carpetas
/// padre del binario de pruebas (`target\debug\pdfium.dll`).
fn ruta_pdfium() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("SUMATRA_LIBRA_PDFIUM_DLL") {
        let p = std::path::PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?.to_path_buf();
    for _ in 0..4 {
        let candidata = dir.join("pdfium.dll");
        if candidata.is_file() {
            return Some(candidata);
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

/// Enlaza PDFium con el `pdfium.dll` que acompaña al programa.
fn pdfium() -> Result<&'static Pdfium, String> {
    // Solo se guarda el éxito: si pdfium.dll falta al arrancar el daemon y
    // aparece después, el siguiente PDF lo vuelve a intentar.
    static CACHE: std::sync::OnceLock<Pdfium> = std::sync::OnceLock::new();
    static ENLAZANDO: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if let Some(p) = CACHE.get() {
        return Ok(p);
    }
    let _turno = ENLAZANDO.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = CACHE.get() {
        return Ok(p);
    }
    let dll = ruta_pdfium().ok_or_else(|| {
        "PDFium no está disponible: falta pdfium.dll junto al ejecutable (SUMATRA_LIBRA_PDFIUM_DLL tampoco apunta a uno)".to_string()
    })?;
    let pdfium = Pdfium::bind_to_library(&dll)
        .map(Pdfium::new)
        .map_err(|e| format!("no pude cargar {}: {e}", dll.display()))?;
    Ok(CACHE.get_or_init(|| pdfium))
}

fn pagina_de(marcador: &PdfBookmark, total: i32) -> Option<u32> {
    let mut pagina: Option<i32> = None;
    if let Some(destino) = marcador.destination() {
        pagina = destino.page_index().ok();
    }
    if pagina.is_none() {
        if let Some(accion) = marcador.action() {
            if let Some(ld) = accion.as_local_destination_action() {
                if let Ok(destino) = ld.destination() {
                    pagina = destino.page_index().ok();
                }
            }
        }
    }
    let pagina = pagina?;
    if pagina < 0 || pagina >= total {
        return None;
    }
    Some(pagina as u32)
}

/// Tope de profundidad de marcadores: un PDF patológico con miles de `/First`
/// encadenados desbordaba la pila del hilo trabajador (stack overflow, que
/// `catch_unwind` NO atrapa y tumbaba el daemon).
const MAX_NIVEL_MARCADORES: u32 = 64;
/// Presupuesto de nodos visitados por libro: dos marcadores `/Next` en ciclo
/// (A↔B) no los corta PDFium y sin tope recorren y empujan sin fin hasta OOM.
const MAX_MARCADORES_VISITADOS: usize = 20_000;

fn recorrer_marcadores(
    primero: Option<PdfBookmark>,
    nivel: u32,
    total: i32,
    salida: &mut Vec<Entrada>,
    presupuesto: &mut usize,
) {
    if nivel > MAX_NIVEL_MARCADORES {
        return;
    }
    let mut actual = primero;
    while let Some(marcador) = actual {
        if *presupuesto == 0 {
            break;
        }
        *presupuesto -= 1;
        let titulo = marcador.title().unwrap_or_default();
        let titulo_limpio = titulo.split_whitespace().collect::<Vec<_>>().join(" ");
        if !titulo_limpio.is_empty() {
            if let Some(pagina) = pagina_de(&marcador, total) {
                salida.push(Entrada::new(nivel, titulo_limpio, Destino::Pagina(pagina)));
            }
        }
        recorrer_marcadores(marcador.first_child(), nivel.saturating_add(1), total, salida, presupuesto);
        actual = marcador.next_sibling();
    }
}

struct LineaPagina {
    texto: String,
    /// Fuente mayor de la línea (para preferir encabezados al recortar).
    tamano: f32,
}

/// Líneas de una página agrupando caracteres por la altura de su caja.
fn lineas_de_pagina(documento: &PdfDocument, indice: u32) -> Result<Vec<LineaPagina>, String> {
    let pagina = documento
        .pages()
        .get(indice as PdfPageIndex)
        .map_err(|e| format!("no pude abrir la página {}: {e}", indice + 1))?;
    let texto = pagina.text().map_err(|e| format!("no pude leer la página {}: {e}", indice + 1))?;
    // Las líneas las da el propio motor (FPDFText_GetText): antes las formaba
    // juntando caracteres por `loose_bounds().top()`, y en PDF reales con
    // cajas flojas irregulares o marcas de salto cada palabra/sílaba acababa en
    // su propia línea («Nota\ndel\neditor», «Pr / álogo», «53» partido en
    // «5 / 3»). Así también se conservan las marcas de guion de partición
    // (U+0002 / U+FFFE) de PDFium para `unir_guiones`.
    let mut lineas: Vec<LineaPagina> = texto
        .all()
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| LineaPagina { texto: l.to_string(), tamano: 12.0 })
        .collect();
    // Tamaño de letra aproximado por banda de línea base (`origin_y`), que no
    // varía por ascendentes/descendentes como hace `loose_bounds`. Se usa solo
    // para desempatar encabezados en `linea_del_titulo`.
    let mut bandas: Vec<(f32, f32)> = Vec::new();
    for ch in texto.chars().iter() {
        let s = ch.unicode_string().unwrap_or_default();
        if s.is_empty() || s.trim().is_empty() {
            continue;
        }
        let y = ch.origin().map(|(_, y)| y.value).unwrap_or(0.0);
        let tam = ch.scaled_font_size().value.max(1.0);
        if let Some((_, tmax)) = bandas.iter_mut().find(|(ym, _)| (y - *ym).abs() <= tam * 0.35) {
            if tam > *tmax {
                *tmax = tam;
            }
        } else {
            bandas.push((y, tam));
        }
    }
    // En coordenadas PDF la Y crece hacia arriba: orden de lectura arriba→abajo.
    bandas.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    for (k, l) in lineas.iter_mut().enumerate() {
        if let Some(&(_, tam)) = bandas.get(k) {
            l.tamano = tam;
        }
    }
    Ok(lineas)
}

/// Texto de una página de una sola llamada a PDFium, con sus saltos de
/// línea. Para las páginas del medio, donde no hay título que buscar: ir
/// carácter a carácter (posición y tamaño de letra) es lo que hacía lento
/// copiar un libro entero (≈1 s cada 800 páginas).
fn texto_de_pagina(documento: &PdfDocument, indice: u32) -> Result<String, String> {
    let pagina = documento
        .pages()
        .get(indice as PdfPageIndex)
        .map_err(|e| format!("no pude abrir la página {}: {e}", indice + 1))?;
    let texto = pagina.text().map_err(|e| format!("no pude leer la página {}: {e}", indice + 1))?;
    let todo = texto.all();
    Ok(todo
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n"))
}

/// La línea del título «de verdad»: se evalúan juntas las ventanas de 1 a 3
/// líneas consecutivas que contengan todas las palabras del título. Manda,
/// en orden: grafía exacta de la ventana unida, menos palabras de exceso,
/// ventana más corta, letra mayor y aparición más temprana. (Antes ganaba
/// cualquier línea única candidata aunque el título real viniera partido en
/// dos o tres líneas tras una línea de prosa que casualmente reunía las
/// palabras.)
/// Título y línea comparados sin espacios, puntuación ni guiones: para PDFs
/// donde PDFium pega palabras de un titular con kerning (`ELPRIMER`,
/// `DELCONOCIMIENTO`) o mete una marca de guion dentro de la línea.
fn compactar_titular(texto: &str) -> String {
    crate::limpieza::sin_tildes(texto)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn linea_del_titulo(lineas: &[LineaPagina], titulo: &str, desde: usize) -> Option<usize> {
    use crate::limpieza::{normalizar, tokens};
    let objetivo = tokens(titulo);
    if objetivo.is_empty() {
        return None;
    }
    let titulo_norm = normalizar(titulo);
    struct Candidato {
        exacta: bool,
        exceso: usize,
        ventana: usize,
        tamano: f32,
        idx: usize,
    }
    fn gana(a: &Candidato, b: &Candidato) -> bool {
        if a.exacta != b.exacta {
            return a.exacta;
        }
        if a.exceso != b.exceso {
            return a.exceso < b.exceso;
        }
        if a.ventana != b.ventana {
            return a.ventana < b.ventana;
        }
        match a.tamano.total_cmp(&b.tamano) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => a.idx < b.idx,
        }
    }
    let mut mejor: Option<Candidato> = None;
    for ventana in 1..=3usize {
        if desde + ventana > lineas.len() {
            break;
        }
        for idx in desde..=lineas.len() - ventana {
            let unidas = lineas[idx..idx + ventana]
                .iter()
                .map(|l| l.texto.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let tokens_unidas = tokens(&unidas);
            if !objetivo.iter().all(|t| tokens_unidas.contains(t)) {
                continue;
            }
            let cand = Candidato {
                exacta: normalizar(&unidas) == titulo_norm,
                exceso: tokens_unidas.len().saturating_sub(objetivo.len()),
                ventana,
                tamano: lineas[idx..idx + ventana]
                    .iter()
                    .map(|l| l.tamano)
                    .fold(f32::MIN, f32::max),
                idx,
            };
            if mejor.as_ref().is_none_or(|m| gana(&cand, m)) {
                mejor = Some(cand);
            }
        }
    }
    // Respaldo solo si la comparación estricta no halló ninguna ventana: en
    // titulares con kerning PDFium a veces omite el espacio entre palabras
    // («ELPRIMER», «DELCONOCIMIENTO») y `tokens` ya no reúne las palabras del
    // marcador. Se exige un título largo (>= 15 caracteres compactos) para no
    // confundir una palabra de prosa con un encabezado.
    let compacto_obj = compactar_titular(titulo);
    if mejor.is_none() && compacto_obj.chars().count() >= 15 {
        for ventana in 1..=3usize {
            if desde + ventana > lineas.len() {
                break;
            }
            for idx in desde..=lineas.len() - ventana {
                let unidas = lineas[idx..idx + ventana]
                    .iter()
                    .map(|l| l.texto.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                if compactar_titular(&unidas).contains(&compacto_obj) {
                    let cand = Candidato {
                        exacta: false,
                        exceso: usize::MAX,
                        ventana,
                        tamano: lineas[idx..idx + ventana].iter().map(|l| l.tamano).fold(f32::MIN, f32::max),
                        idx,
                    };
                    if mejor.as_ref().is_none_or(|m| gana(&cand, m)) {
                        mejor = Some(cand);
                    }
                }
            }
        }
    }
    mejor.map(|c| c.idx)
}

fn unir_lineas(lineas: &[LineaPagina], desde: usize, hasta: usize) -> String {
    lineas[desde..hasta.min(lineas.len())]
        .iter()
        .map(|l| l.texto.as_str())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Páginas `ini..=fin` (0-based) ya recortadas/limpias: un texto por página.
#[allow(clippy::too_many_arguments)]
fn paginas_como_textos(
    documento: &PdfDocument,
    total: u32,
    ini: u32,
    fin: u32,
    titulo_ini: Option<&str>,
    titulo_fin: Option<&str>,
    opciones: &OpcionesExtraccion,
    titulos_protegidos: &[String],
) -> Result<Vec<String>, String> {
    let mut planas: Vec<String> = Vec::new();
    for p in ini..=fin.min(total.saturating_sub(1)) {
        let busca_inicio = p == ini && titulo_ini.is_some();
        let busca_cierre = p == fin && titulo_fin.is_some();
        if !busca_inicio && !busca_cierre {
            planas.push(texto_de_pagina(documento, p)?);
            continue;
        }
        let lineas = lineas_de_pagina(documento, p)?;
        let mut desde = 0usize;
        let mut ini_encontrado: Option<usize> = None;
        let mut hasta = lineas.len();
        if p == ini {
            if let Some(t) = titulo_ini {
                if let Some(idx) = linea_del_titulo(&lineas, t, 0) {
                    desde = idx;
                    ini_encontrado = Some(idx);
                }
            }
        }
        if p == fin {
            if let Some(t) = titulo_fin {
                // En la página de cierre que no es la de inicio el título del
                // siguiente puede ser la primera línea: se busca desde 0. Si
                // es la misma página, tras el título propio si apareció; si
                // no apareció (como en el Python), desde el principio.
                let desde_cierre = if p == ini { ini_encontrado.map(|i| i + 1).unwrap_or(0) } else { 0 };
                if let Some(idx) = linea_del_titulo(&lineas, t, desde_cierre) {
                    // Solo recorta si el título del cierre aparece en esta llamada.
                    hasta = idx;
                }
            }
        }
        let texto = unir_lineas(&lineas, desde, hasta);
        planas.push(texto);
    }
    // Cabeceras/pies repetidos entre estas páginas (por líneas borde).
    let limpias = if opciones.quitar_cabeceras && planas.len() >= 3 {
        crate::limpieza::quitar_repetidos(&planas, titulos_protegidos)
    } else {
        planas
    };
    // Palabras partidas a caballo entre páginas: se fusionan los bordes
    // antes de unir guiones por página. Con marcas de página activas no se
    // fusiona (los rótulos [p. N] contarían mal las páginas fusionadas).
    let limpias = if opciones.unir_guiones && !opciones.marcar_paginas {
        crate::limpieza::fusionar_bordes_paginas(&limpias)
    } else {
        limpias
    };
    let mut salida = Vec::new();
    for (n, texto) in limpias.iter().enumerate() {
        if texto.trim().is_empty() {
            continue;
        }
        let mut pagina = texto.clone();
        if opciones.unir_guiones {
            pagina = crate::limpieza::unir_guiones(&pagina);
        } else {
            pagina = crate::limpieza::marcas_a_guion(&pagina);
        }
        if opciones.marcar_paginas {
            pagina = format!("[p. {}]\n{pagina}", ini + n as u32 + 1);
        }
        salida.push(pagina);
    }
    Ok(salida)
}

pub fn entradas_pdf(ruta: &Path) -> Result<Vec<Entrada>, String> {
    let pdfium = pdfium()?;
    let documento = pdfium
        .load_pdf_from_file(ruta, None)
        .map_err(|e| format!("no pude abrir el PDF «{}»: {e}", ruta.display()))?;
    let total = documento.pages().len();
    let mut entradas = Vec::new();
    let mut presupuesto = MAX_MARCADORES_VISITADOS;
    recorrer_marcadores(documento.bookmarks().root(), 0, total, &mut entradas, &mut presupuesto);
    if entradas.is_empty() {
        // Sin marcadores utilizables: el documento entero como una entrada.
        entradas.push(Entrada::new(0, nombre_sin_extension(ruta), Destino::Pagina(0)));
    }
    Ok(entradas)
}

/// Línea con pinta de encabezado entre las primeras de una página (letra
/// claramente mayor que el cuerpo de la página): el corte de rescate cuando
/// el título del marcador siguiente no se localiza por palabras en su
/// página. Sin esto se descartaba la página entera y con ella la cola del
/// capítulo actual que vivía en esa página.
fn linea_corte_por_tipografia(lineas: &[LineaPagina]) -> Option<String> {
    let cuerpo = lineas.iter().map(|l| l.tamano).fold(f32::MAX, f32::min);
    if cuerpo == f32::MAX {
        return None;
    }
    lineas
        .iter()
        .take(4)
        .find(|l| l.tamano > cuerpo * 1.15)
        .map(|l| l.texto.clone())
}

pub fn texto_capitulo_pdf(
    ruta: &Path,
    entradas: &[Entrada],
    i: usize,
    incluir_hijos: bool,
    opciones: &OpcionesExtraccion,
) -> Result<String, String> {
    let ini = match entradas.get(i).and_then(|e| match &e.destino { Destino::Pagina(p) => Some(*p), _ => None }) {
        Some(p) => p,
        None if i >= entradas.len() => return Err("índice de entrada fuera de rango".to_string()),
        None => return Err("la entrada no es de un PDF".into()),
    };
    let pdfium = pdfium()?;
    let documento = pdfium
        .load_pdf_from_file(ruta, None)
        .map_err(|e| format!("no pude abrir el PDF «{}»: {e}", ruta.display()))?;
    let total = documento.pages().len() as u32;
    if ini >= total {
        return Err(format!("la página {} no existe en este PDF ({total} páginas)", ini + 1));
    }
    // Un marcador que apunta a una página ANTERIOR (índice desordenado) no
    // puede cerrar este capítulo: antes se elegía como corte con `fp < ini` y
    // el rango `ini..fp` era vacío, devolviendo solo el título y perdiendo el
    // cuerpo del capítulo. Ahora el cierre debe ser en `ini..total`.
    let fin = super::cierre(entradas, i, incluir_hijos, |e| matches!(e.destino, Destino::Pagina(p) if p >= ini && p < total));
    let protegidos: Vec<String> = entradas[i..].iter().map(|e| e.titulo.clone()).collect();
    let (hasta, titulo_fin_corte): (u32, Option<String>) = match fin {
        None => (total.saturating_sub(1), None),
        Some(f) => {
            let fp = match f.destino { Destino::Pagina(p) => p, _ => unreachable!() };
            if fp == ini {
                // Dos capítulos en la misma página: hay que poder separar por título.
                // Como en el Python, el título propio puede no aparecer (se
                // busca el siguiente desde ahí o desde el principio); solo
                // es error si el título del siguiente no se encuentra.
                let lineas = lineas_de_pagina(&documento, ini)?;
                let li = linea_del_titulo(&lineas, &entradas[i].titulo, 0);
                let desde = li.map(|d| d + 1).unwrap_or(0);
                let lf = linea_del_titulo(&lineas, &f.titulo, desde);
                if lf.is_none() {
                    return Err("no se puede separar este capítulo del siguiente en la misma página (los títulos del marcador no coinciden con los encabezados)".to_string());
                }
                (ini, Some(f.titulo.clone()))
            } else if linea_del_titulo(&lineas_de_pagina(&documento, fp)?, &f.titulo, 0).is_some() {
                (fp, Some(f.titulo.clone()))
            } else if let Some(corte) = linea_corte_por_tipografia(&lineas_de_pagina(&documento, fp)?) {
                // El título del marcador no casa por palabras, pero hay una
                // línea con pinta de encabezado: cortar ahí conserva la
                // cola del capítulo actual en esta página en vez de tirarla.
                (fp, Some(corte))
            } else {
                (fp.saturating_sub(1), None)
            }
        }
    };
    let paginas = paginas_como_textos(
        &documento,
        total,
        ini,
        hasta,
        Some(&entradas[i].titulo),
        titulo_fin_corte.as_deref(),
        opciones,
        &protegidos,
    )?;
    Ok(con_titulo(&entradas[i].titulo, &crate::limpieza::limpiar_texto(&paginas.join("\n\n"))))
}

/// Texto de las páginas `ini..=fin` (1-based, inclusivo) de un PDF.
pub fn texto_paginas(
    ruta: &Path,
    ini_1: u32,
    fin_1: u32,
    opciones: &OpcionesExtraccion,
) -> Result<String, String> {
    if ini_1 == 0 || fin_1 < ini_1 {
        return Err("rango de páginas no válido (usa ini-fin, p. ej. 12-30)".to_string());
    }
    let pdfium = pdfium()?;
    let documento = pdfium
        .load_pdf_from_file(ruta, None)
        .map_err(|e| format!("no pude abrir el PDF «{}»: {e}", ruta.display()))?;
    let total = documento.pages().len() as u32;
    if ini_1 > total {
        return Err(format!("el PDF tiene {total} páginas: la página {ini_1} no existe"));
    }
    let fin = fin_1.min(total);
    let paginas = paginas_como_textos(&documento, total, ini_1 - 1, fin - 1, None, None, opciones, &[])?;
    Ok(crate::limpieza::limpiar_texto(&paginas.join("\n\n")))
}

/// ¿Hay `pdfium.dll` localizable (junto al exe o por la variable de entorno)?
pub fn dependencia_pdf_disponible() -> bool {
    ruta_pdfium().is_some()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fixture(nombre: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join(nombre)
    }

    #[test]
    fn marcadores_y_texto_real() {
        let ruta = fixture("marcadores.pdf");
        if !ruta.is_file() {
            panic!("falta el fixture de pruebas tests/fixtures/marcadores.pdf");
        }
        let entradas = entradas_pdf(&ruta).unwrap();
        let titulos: Vec<&str> = entradas.iter().map(|e| e.titulo.as_str()).collect();
        assert_eq!(titulos, vec!["Portada", "Capítulo dos", "Otra entrada", "Sección"], "{titulos:?}");

        let opciones = OpcionesExtraccion::default();
        let portada = texto_capitulo_pdf(&ruta, &entradas, 0, true, &opciones).unwrap();
        assert!(portada.contains("Página uno."), "{portada}");
        assert!(!portada.contains("Página dos."), "{portada}");

        let cap2 = texto_capitulo_pdf(&ruta, &entradas, 1, true, &opciones).unwrap();
        assert!(cap2.contains("Página dos."), "{cap2}");
        assert!(!cap2.contains("Texto previo al capítulo dos."), "{cap2}");
        assert!(!cap2.contains("Texto de otra entrada."), "{cap2}");

        let otra = texto_capitulo_pdf(&ruta, &entradas, 2, true, &opciones).unwrap();
        assert!(otra.contains("Texto de otra entrada."), "{otra}");
        assert!(otra.contains("Página tres."), "{otra}");
    }

    #[test]
    fn tildes_guiones_cabeceras_y_rango() {
        let ruta = fixture("tildes.pdf");
        if !ruta.is_file() {
            panic!("falta el fixture de pruebas tests/fixtures/tildes.pdf");
        }
        let opciones = OpcionesExtraccion::default();
        let entradas = entradas_pdf(&ruta).unwrap();
        let texto = texto_capitulo_pdf(&ruta, &entradas, 0, true, &opciones).unwrap();
        assert!(texto.contains("psíquica"), "la tilde y el guion de partición: {texto}");
        assert!(!texto.contains("Libro de pruebas"), "cabecera repetida fuera: {texto}");

        let rango = texto_paginas(&ruta, 2, 2, &opciones).unwrap();
        assert!(rango.contains("psíquica"), "{rango}");
        let fuera = texto_paginas(&ruta, 99, 100, &opciones);
        assert!(fuera.is_err());
    }

    #[test]
    fn marcadores_sin_destino_se_descartan() {
        // G2 (P2 mínimo fabricable): «Lejos» (destino perdido al borrar su
        // página) y «Roto» (página −1) vienen en el fixture como −1: no son
        // entradas ni cortan el capítulo «Uno».
        let ruta = fixture("marcadores-invalidos.pdf");
        assert!(ruta.is_file(), "falta el fixture tests/fixtures/marcadores-invalidos.pdf");
        let entradas = entradas_pdf(&ruta).unwrap();
        let titulos: Vec<&str> = entradas.iter().map(|e| e.titulo.as_str()).collect();
        assert_eq!(titulos, vec!["Uno", "Dos"], "{titulos:?}");
        let opciones = OpcionesExtraccion::default();
        let uno = texto_capitulo_pdf(&ruta, &entradas, 0, true, &opciones).unwrap();
        assert!(uno.contains("Cuerpo de Uno."), "{uno}");
        assert!(!uno.contains("Cuerpo de Dos."), "solo corta el «Dos» válido: {uno}");
        let dos = texto_capitulo_pdf(&ruta, &entradas, 1, true, &opciones).unwrap();
        assert!(dos.contains("Cuerpo de Dos."), "{dos}");
    }

    #[test]
    fn prosa_mayuscula_no_roba_el_recorte() {
        // G3 (P3): «La casa…» en prosa no debe confundirse con el título «Casa».
        let ruta = fixture("mayusculas.pdf");
        assert!(ruta.is_file(), "falta el fixture tests/fixtures/mayusculas.pdf");
        let entradas = entradas_pdf(&ruta).unwrap();
        let texto = texto_capitulo_pdf(&ruta, &entradas, 0, true, &OpcionesExtraccion::default()).unwrap();
        assert!(texto.starts_with("Casa"), "{texto}");
        assert!(!texto.contains("La casa"), "{texto}");
    }

    #[test]
    fn titulos_distintos_en_la_misma_pagina() {
        // G4 (P5): el marcador dice «Capítulo 2» y el encabezado «2. Capítulo
        // segundo», en la misma página que el capítulo 1.
        let ruta = fixture("titulos-distintos.pdf");
        assert!(ruta.is_file(), "falta el fixture tests/fixtures/titulos-distintos.pdf");
        let entradas = entradas_pdf(&ruta).unwrap();
        let opciones = OpcionesExtraccion::default();
        let t1 = texto_capitulo_pdf(&ruta, &entradas, 0, true, &opciones).unwrap();
        assert!(t1.contains("Texto del capítulo uno."), "{t1}");
        assert!(!t1.contains("TEXTO DEL CAPÍTULO DOS."), "{t1}");
        let t2 = texto_capitulo_pdf(&ruta, &entradas, 1, true, &opciones).unwrap();
        assert!(t2.contains("TEXTO DEL CAPÍTULO DOS."), "{t2}");
        assert!(!t2.contains("Texto del capítulo uno."), "{t2}");
    }

    #[test]
    fn cola_en_la_pagina_siguiente_se_incluye_recortada() {
        // G5 (P6): la cola del capítulo 1 está en la página donde empieza el 2.
        let ruta = fixture("cola.pdf");
        assert!(ruta.is_file(), "falta el fixture tests/fixtures/cola.pdf");
        let entradas = entradas_pdf(&ruta).unwrap();
        let t = texto_capitulo_pdf(&ruta, &entradas, 0, true, &OpcionesExtraccion::default()).unwrap();
        assert!(t.contains("COLA DEL CAPÍTULO UNO."), "la cola no se pierde: {t}");
        assert!(!t.contains("Cuerpo del capítulo dos."), "ni se cuela el siguiente: {t}");
    }

    #[test]
    fn titulo_partido_en_dos_lineas_recorta() {
        // G6: el título va partido en 2 líneas físicas; la ventana de pares
        // debe recortar desde la primera y no quedarse con el texto previo.
        let ruta = fixture("titulo-partido.pdf");
        assert!(ruta.is_file(), "falta el fixture tests/fixtures/titulo-partido.pdf");
        let entradas = entradas_pdf(&ruta).unwrap();
        let texto = texto_capitulo_pdf(&ruta, &entradas, 0, true, &OpcionesExtraccion::default()).unwrap();
        assert!(texto.contains("Cuerpo del capítulo partido."), "{texto}");
        assert!(!texto.contains("Texto previo al título partido."), "{texto}");
    }

    #[test]
    fn ciclo_de_marcadores_termina_sin_colgarse_ni_crecer_sin_fin() {
        let ruta = fixture("ciclo-marcadores.pdf");
        assert!(ruta.is_file(), "falta fixture ciclo-marcadores.pdf");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let r = entradas_pdf(&ruta);
            let _ = tx.send(r);
        });
        let e = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("ciclo de marcadores colgó la lectura del índice")
            .expect("índice legible pese al ciclo");
        assert!(e.len() <= MAX_MARCADORES_VISITADOS, "acotado por presupuesto: {} entradas", e.len());
    }

    #[test]
    fn marcadores_200_niveles_no_desbordan_la_pila() {
        let ruta = fixture("marcadores-profundos.pdf");
        assert!(ruta.is_file(), "falta fixture marcadores-profundos.pdf");
        let e = entradas_pdf(&ruta).unwrap();
        assert!(e.iter().all(|x| x.nivel <= MAX_NIVEL_MARCADORES), "nivel máximo respetado");
        assert!(e.len() <= (MAX_NIVEL_MARCADORES + 1) as usize);
        let _ = super::super::a_texto(&e);
    }

    #[test]
    fn marcadores_con_paginas_no_monotonas_no_pierden_el_cuerpo() {
        let ruta = fixture("marcadores-desorden.pdf");
        assert!(ruta.is_file(), "falta fixture marcadores-desorden.pdf");
        let e = entradas_pdf(&ruta).unwrap();
        // Buscamos la entrada del «Capitulo Tres» (página 3, más adelante que las demás).
        let idx = e.iter().position(|x| x.titulo.to_lowercase().contains("tres")).expect("marcador Tres");
        let texto = texto_capitulo_pdf(&ruta, &e, idx, true, &OpcionesExtraccion::default()).unwrap();
        assert!(texto.to_uppercase().contains("CUERPO_TRES"), "incluye su cuerpo y no solo el título: {texto}");
        // Índice fuera de rango y página imposible: Err, nunca pánico.
        assert!(texto_capitulo_pdf(&ruta, &e, 99, true, &OpcionesExtraccion::default()).is_err());
        let raros = vec![Entrada::new(0, "Malo", Destino::Pagina(u32::MAX))];
        assert!(texto_capitulo_pdf(&ruta, &raros, 0, true, &OpcionesExtraccion::default()).is_err());
    }

    #[test]
    fn titulo_partido_en_tres_lineas_gana_a_la_prosa() {
        // Una línea de prosa reúne todas las palabras del título, pero el
        // encabezado real (exacto, partido en 3 líneas) debe ganarle.
        let linea = |texto: &str, tamano: f32| LineaPagina { texto: texto.to_string(), tamano };
        let lineas = vec![
            linea("El origen del mundo libro I ayer por la tarde", 9.0),
            linea("LIBRO I", 12.0),
            linea("El origen", 12.0),
            linea("del mundo", 12.0),
            linea("Cuerpo del capítulo.", 9.0),
        ];
        assert_eq!(linea_del_titulo(&lineas, "Libro I El origen del mundo", 0), Some(1));
    }

    #[test]
    fn titular_con_palabras_pegadas_por_pdfium_se_reconoce() {
        // PDF real («Los mitos y los dioses de la India»): PDFium entrega
        // `ELPRIMER OBJETO DELCONOCIMIENTO` sin los espacios del marcador.
        let linea = |texto: &str| LineaPagina { texto: texto.to_string(), tamano: 12.0 };
        let lineas = vec![
            linea("Cuerpo del capítulo anterior."),
            linea("ELPRIMER OBJETO DELCONOCIMIENTO TRASCENDENTE: Kālī, el Poder del"),
            linea("Tiempo, y la Noche-de-la-Eternidad (Māhā-rātrī)"),
            linea("Cuerpo del siguiente."),
        ];
        let titulo = "EL PRIMER OBJETO DEL CONOCIMIENTO TRASCENDENTE: Kālī, el Poder del Tiempo, y la Noche-de-la-Eternidad (Māhā-rātrī)";
        assert_eq!(linea_del_titulo(&lineas, titulo, 0), Some(1));
        // Un título largo que no está en la página no casa por compactación.
        assert_eq!(linea_del_titulo(&lineas, "EL PRIMER OBJETO DEL CONOCIMIENTO TRASCENDENTE: OTRO", 0), None);
    }

    #[test]
    fn corte_por_tipografia_entre_la_cola() {
        let linea = |texto: &str, tamano: f32| LineaPagina { texto: texto.to_string(), tamano };
        // Cola del capítulo anterior (cuerpo) y encabezado grande después.
        let lineas = vec![
            linea("y la historia siguió así.", 10.0),
            linea("CAPÍTULO DOS", 16.0),
            linea("Cuerpo del capítulo dos.", 10.0),
        ];
        assert_eq!(linea_corte_por_tipografia(&lineas).as_deref(), Some("CAPÍTULO DOS"));
        // Sin letra mayor entre las primeras líneas no hay corte inventado.
        let planas = vec![linea("Todo del mismo cuerpo.", 10.0), linea("Sigue igual.", 10.0)];
        assert_eq!(linea_corte_por_tipografia(&planas), None);
        // Un encabezado pasado la cuarta línea ya no sirve de corte aquí.
        let tarde = vec![
            linea("línea uno,", 10.0),
            linea("línea dos,", 10.0),
            linea("línea tres,", 10.0),
            linea("línea cuatro,", 10.0),
            linea("CAPÍTULO DOS", 16.0),
        ];
        assert_eq!(linea_corte_por_tipografia(&tarde), None);
    }
}
