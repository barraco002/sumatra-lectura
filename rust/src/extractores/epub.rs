//! EPUB: índice por nav (EPUB 3) o NCX (EPUB 2), con respaldo por documentos
//! del lomo. Paridad con `entradas_epub`/`_extraer_epub` del kit Python:
//! entidades HTML sin DTD, hrefs resueltos desde el nav, DRM detectado, y
//! cortes por título del cuerpo cuando el índice no coincide con él.

use super::{Entrada, Destino, con_titulo};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

type Nodo<'a> = roxmltree::Node<'a, 'a>;

fn local<'x>(nodo: Nodo<'x>) -> &'x str {
    nodo.tag_name().name()
}

fn attr_local<'x>(nodo: Nodo<'x>, nombre: &str) -> Option<&'x str> {
    nodo.attributes()
        .find(|a| a.name() == nombre)
        .map(|a| a.value())
}

fn hijos<'x>(nodo: Nodo<'x>, nombre: &str) -> Vec<Nodo<'x>> {
    nodo.children().filter(|c| c.is_element() && local(*c) == nombre).collect()
}

fn primer_hijo<'x>(nodo: Nodo<'x>, nombre: &str) -> Option<Nodo<'x>> {
    nodo.children().find(|c| c.is_element() && local(*c) == nombre)
}

fn texto_de(nodo: Nodo<'_>) -> String {
    texto_acotado(nodo, usize::MAX).unwrap_or_default()
}

/// Como `texto_de`, pero se rinde (None) en cuanto el texto pasa de `max`
/// bytes: buscar un título no necesita leer entero un `<div>` que envuelve
/// medio libro.
fn texto_acotado(nodo: Nodo<'_>, max: usize) -> Option<String> {
    let mut s = String::new();
    let mut padre_previo = None;
    for d in nodo.descendants() {
        if d.is_element() && local(d) == "br" {
            // <br> dentro de un encabezado: «La sombra<br/>del viento» no
            // debe pegarse en «sombradel».
            if padre_previo.is_some() && !s.is_empty() && !s.ends_with(char::is_whitespace) {
                s.push(' ');
            }
            if s.len() > max {
                return None;
            }
            continue;
        }
        if d.is_text() {
            let t = d.text().unwrap_or("");
            // `<span>Fundamentos<span>Lo que hay…</span></span>` salía
            // «FundamentosLo que hay…»: entre textos de etiquetas distintas
            // va un espacio si el nuevo empieza en mayúscula (no parte
            // palabras como `<em>pala</em>bra`) o en dígito tras una letra
            // («<span>Capítulo</span><span>1</span>»).
            let padre = d.parent().map(|p| p.id());
            let primero = t.chars().next();
            let separar = primero.is_some_and(|c| {
                c.is_uppercase()
                    || (c.is_ascii_digit() && s.chars().last().is_some_and(|p| p.is_alphabetic()))
            });
            if padre_previo.is_some() && padre != padre_previo && !s.ends_with(char::is_whitespace) && separar {
                s.push(' ');
            }
            s.push_str(t);
            padre_previo = padre;
            if s.len() > max {
                return None;
            }
        }
    }
    Some(s.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Decodifica el XML de un EPUB tolerando entidades HTML que el XML no define
/// (muchos EPUB válidos usan el DTD de XHTML: `&nbsp;`, `&mdash;`…). Se
/// sustituyen por su carácter antes de parsear; las cinco propias de XML no
/// se tocan. Respeta el `encoding` declarado y el BOM UTF-16.
pub fn preparar_xml(datos: &[u8]) -> String {
    sustituir_entidades(&decodificar_bytes_xml(datos))
}

/// Parsea un texto ya preparado con `preparar_xml`. roxmltree presta del
/// texto: quien llama conserva el `String` mientras use el documento (antes
/// se filtraba con `Box::leak`, una fuga permanente en el daemon residente).
///
/// Se admite el DOCTYPE: casi todo EPUB 3 abre cada XHTML con
/// `<!DOCTYPE html>`, y roxmltree, por defecto, rechaza cualquier documento
/// con DTD; el capítulo se saltaba en silencio y solo se copiaba el título.
/// Sin resolver de entidades externas no se lee nada de fuera del archivo,
/// roxmltree trae su propia defensa contra la expansión de entidades
/// («billion laughs») y el tope de nodos acota la memoria.
pub fn parse_xml(texto: &str) -> Result<roxmltree::Document<'_>, String> {
    // 500.000 nodos ya son decenas de megas de estructura; un capítulo real
    // usa unos miles. El tope de 5M permitía que un XHTML de 16 MB con 4M de
    // `<a/>` consumiera >300 MB de RAM antes de parsear nada útil.
    let opciones = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: 500_000, ..Default::default() };
    roxmltree::Document::parse_with_options(texto, opciones).map_err(|e| format!("XML no válido: {e}"))
}

fn decodificar_bytes_xml(datos: &[u8]) -> String {
    // UTF-16 con BOM (LE o BE): la misma lógica que el resto del programa.
    if datos.starts_with(&[0xFF, 0xFE]) || datos.starts_with(&[0xFE, 0xFF]) {
        return crate::entorno::decode_text_like_python(datos);
    }
    // UTF-16 sin BOM: «<» seguido o precedido de un byte cero. Así el
    // `encoding` declarado ni se puede leer como ASCII, por eso va antes.
    if datos.starts_with(&[0x3C, 0x00]) || datos.starts_with(&[0x00, 0x3C]) {
        let be = datos[0] == 0;
        let u16s: Vec<u16> = datos
            .as_chunks::<2>().0.iter()
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    // ¿encoding declarado en los primeros 300 bytes?
    let cabecera = String::from_utf8_lossy(&datos[..datos.len().min(300)]).to_lowercase();
    if let Some(p) = cabecera.find("encoding") {
        let resto = &cabecera[p + "encoding".len()..];
        let nombre: String = resto
            .trim_start()
            .trim_start_matches('=')
            .trim()
            .trim_start_matches(['"', '\''])
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect();
        let n = nombre.to_lowercase();
        if n.contains("utf-16") {
            let u16s: Vec<u16> = datos.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            return String::from_utf16_lossy(&u16s);
        }
        // Etiqueta declarada: decodifica con su codificación real
        // (windows-1251, iso-8859-7, shift_jis…), no todo como cp1252, que
        // en ruso/griego producía mojibake latino legible pero falso.
        if let Some(enc) = encoding_rs::Encoding::for_label(nombre.as_bytes()) {
            let sin_bom = datos.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(datos);
            return enc.decode(sin_bom).0.into_owned();
        }
        if n.contains("iso-8859") || n.contains("windows-125") || n.contains("latin") {
            return datos.iter().map(|&b| crate::entorno::cp1252_char(b)).collect();
        }
    }
    // Sin declaración fiable: UTF-8, y los bytes sueltos que no lo sean (EPUB
    // viejos en windows-1252 que dicen ser UTF-8) como cp1252, no como U+FFFD.
    crate::entorno::utf8_con_respaldo_cp1252(datos.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(datos))
}

/// ¿Admite XML 1.0 este carácter? Fuera quedan los de control salvo
/// tabulador y saltos, y U+FFFE/U+FFFF.
fn caracter_xml_valido(c: char) -> bool {
    !matches!(c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')
}

/// Escribe un carácter ya decodificado de modo que el XML siga siendo válido.
fn empujar_escapado(salida: &mut String, c: char) {
    match c {
        '&' => salida.push_str("&amp;"),
        '<' => salida.push_str("&lt;"),
        '>' => salida.push_str("&gt;"),
        '"' => salida.push_str("&quot;"),
        '\'' => salida.push_str("&apos;"),
        c if !caracter_xml_valido(c) => salida.push(' '),
        c => salida.push(c),
    }
}

/// Deja el texto en XML que roxmltree acepte sin perder caracteres:
/// - entidades HTML con nombre (`&nbsp;`, `&mdash;`, `&forall;`) pasan a su
///   carácter, escapado si es `&`, `<`, `>` o comillas;
/// - las numéricas (`&#38;`, `&#x3C;`) también se decodifican y escapan: antes
///   `&#38;` se volvía un `&` suelto y el capítulo entero fallaba;
/// - una entidad desconocida se conserva como texto literal escapado
///   (`&amp;forall;`), no se borra el símbolo en silencio;
/// - un `&` que no abre ninguna entidad («AT&T», «Barnes & Noble») pasa a `&amp;`;
/// - los caracteres de control que XML prohíbe (salto de página, `U+0001`) pasan
///   a espacio, también los que llegan como `&#1;`;
/// - el contenido de `<![CDATA[` … `]]>` se copia tal cual (solo se limpian
///   los controles prohibidos).
///
/// Recorre el texto una sola vez y sin copiarlo a un `Vec<char>` (con un
/// capítulo de 20 MB eso eran 80 MB de más por copia).
/// Tope de salida de `sustituir_entidades`: un `&` suelto pasa a `&amp;`
/// (5 bytes por byte de entrada) y sin freno un XHTML de 62 MB de `&` llegaba
/// a ~586 MB de working set antes de fallar o arrancar. 64 MiB es de sobra
/// para cualquier documento real (el límite de lectura por entrada es 32 MiB).
const TOPE_SALIDA_XML: usize = 64 * 1024 * 1024;

fn sustituir_entidades(texto: &str) -> String {
    sustituir_entidades_limitada(texto, TOPE_SALIDA_XML)
}

fn sustituir_entidades_limitada(texto: &str, tope: usize) -> String {
    const XML: &[&str] = &["amp", "lt", "gt", "quot", "apos"];
    // El nombre de entidad HTML más largo tiene 31 letras; por encima de
    // esto no se busca en la tabla (se conserva literal), pero el barrido
    // hasta el `;` no tiene tope: una entidad larga no debe quedarse como
    // `&amp;NombreLargo;` visible por accidente del tope anterior.
    const MAX_NOMBRE: usize = 32;
    let mut salida = String::with_capacity(texto.len() + texto.len() / 64);
    let mut resto = texto;
    while let Some(p) = resto.find(|c: char| c == '&' || (c < ' ' && !matches!(c, '\t' | '\n' | '\r')) || c == '\u{fffe}' || c == '\u{ffff}') {
        if salida.len() > tope {
            // Presupuesto de salida agotado: cortar aquí (XML incompleto →
            // `parse_xml` dará error limpio) en vez de seguir inflando RAM.
            return salida;
        }
        // ¿Estamos dentro de un CDATA abierto en este tramo? Entonces el
        // tramo hasta `]]>` va verbatim (un `&` ahí es texto, no entidad).
        let previo = &resto[..p];
        if let Some(cs) = previo.rfind("<![CDATA[") {
            if !previo[cs..].contains("]]>") {
                match resto[p..].find("]]>") {
                    Some(fin) => {
                        let hasta = p + fin + 3;
                        for c in resto[..hasta].chars() {
                            salida.push(if caracter_xml_valido(c) { c } else { ' ' });
                        }
                        resto = &resto[hasta..];
                        continue;
                    }
                    None => {
                        for c in resto.chars() {
                            salida.push(if caracter_xml_valido(c) { c } else { ' ' });
                        }
                        resto = "";
                        break;
                    }
                }
            }
        }
        salida.push_str(previo);
        let c = resto[p..].chars().next().unwrap_or(' ');
        if c != '&' {
            salida.push(' ');
            resto = &resto[p + c.len_utf8()..];
            continue;
        }
        let tras = &resto[p + 1..];
        let mut largo = 0usize;
        for (i, ch) in tras.char_indices() {
            if ch.is_ascii_alphanumeric() || (i == 0 && ch == '#') {
                largo = i + ch.len_utf8();
            } else {
                break;
            }
        }
        if largo > 0 && tras[largo..].starts_with(';') {
            let nombre = &tras[..largo];
            if XML.contains(&nombre) {
                salida.push('&');
                salida.push_str(nombre);
                salida.push(';');
            } else if nombre.len() <= MAX_NOMBRE {
                match super::html::decodificar_entidad(&format!("&{nombre};")) {
                    Some(s) => {
                        for c in s.chars() {
                            empujar_escapado(&mut salida, c);
                        }
                    }
                    None => {
                        // Desconocida: conservarla como literal visible.
                        salida.push_str("&amp;");
                        salida.push_str(nombre);
                        salida.push(';');
                    }
                }
            } else {
                salida.push_str("&amp;");
                salida.push_str(nombre);
                salida.push(';');
            }
            resto = &tras[largo + 1..];
        } else {
            salida.push_str("&amp;");
            resto = tras;
        }
    }
    salida.push_str(resto);
    salida
}

fn abrir(ruta: &Path) -> Result<ZipArchive<std::fs::File>, String> {
    let f = std::fs::File::open(ruta).map_err(|e| format!("no pude abrir «{}»: {e}", ruta.display()))?;
    ZipArchive::new(f).map_err(|e| format!("«{}» no es un EPUB legible: {e}", ruta.display()))
}

fn leer_archivo(z: &mut ZipArchive<std::fs::File>, nombre: &str) -> Result<Vec<u8>, String> {
    let mut entrada = z
        .by_name(nombre)
        .map_err(|_| format!("falta «{nombre}» dentro del EPUB"))?;
    // Un archivo interno descomunal (EPUB dañado o malicioso) agotaría la
    // memoria del daemon residente; ningún capítulo real se acerca a esto.
    const TOPE: u64 = 32 * 1024 * 1024;
    if entrada.size() > TOPE {
        return Err(format!("«{nombre}» dentro del EPUB es demasiado grande ({} MB)", entrada.size() / (1024 * 1024)));
    }
    let mut datos = Vec::new();
    entrada
        .read_to_end(&mut datos)
        .map_err(|e| format!("no pude leer «{nombre}»: {e}"))?;
    Ok(datos)
}

fn contiene(z: &mut ZipArchive<std::fs::File>, nombre: &str) -> bool {
    z.by_name(nombre).is_ok()
}

/// Decodifica %XX de un href (percent-encoding) como bytes UTF-8.
pub fn percent_decodificar(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut salida: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 3 <= bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                salida.push(v);
                i += 3;
                continue;
            }
        }
        salida.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&salida).into_owned()
}

/// Une una ruta relativa del zip desde una carpeta base, normalizando `.`/`..`.
/// Un href con `/` inicial es relativo a la raíz del ZIP (sin base) y las
/// `\` de productores viejos actúan como separador. NO corta en `#`: aquí
/// recibimos la ruta ya separada de su fragmento (y un archivo del ZIP puede
/// llamarse «cap#1.xhtml» tras decodificar `%23`).
pub fn ruta_zip(base: &str, href: &str) -> String {
    let href = href.replace('\\', "/");
    let mut partes: Vec<&str> = Vec::new();
    if !href.starts_with('/') && !base.is_empty() {
        partes.extend(base.split('/').filter(|p| !p.is_empty() && *p != "."));
    }
    for p in href.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                partes.pop();
            }
            otro => partes.push(otro),
        }
    }
    partes.join("/")
}

/// Ruta dentro del ZIP a partir de un `href` crudo del índice/manifiesto:
/// corta el fragmento ANTES de percent-decodificar (para que `%23` sea un
/// `#` del nombre de archivo, no el inicio de un fragmento inexistente).
fn ruta_de_href(base: &str, href: &str) -> String {
    let sin_fragmento = href.split('#').next().unwrap_or("");
    ruta_zip(base, &percent_decodificar(sin_fragmento))
}

struct Manifiesto {
    base_opf: String,
    por_id: HashMap<String, (String, String)>,
    /// Ids en orden de manifiesto: el respaldo por nav sigue ese orden (como
    /// MuPDF), no el de un HashMap.
    orden: Vec<String>,
    spine: Vec<String>,
    toc_id: Option<String>,
}

fn manifiesto_y_spine(z: &mut ZipArchive<std::fs::File>) -> Result<Manifiesto, String> {
    let txt_contenedor = preparar_xml(&leer_archivo(z, "META-INF/container.xml")?);
    let contenedor = parse_xml(&txt_contenedor)?;
    let ruta_opf = contenedor
        .descendants()
        .find(|e| e.is_element() && local(*e) == "rootfile")
        .and_then(|e| attr_local(e, "full-path"))
        .ok_or("el EPUB no dice dónde está su índice (container.xml)")?
        .to_string();
    let txt_opf = preparar_xml(&leer_archivo(z, &ruta_opf)?);
    let opf = parse_xml(&txt_opf)?;
    let mut por_id: HashMap<String, (String, String)> = HashMap::new();
    let mut orden: Vec<String> = Vec::new();
    let mut spine: Vec<String> = Vec::new();
    let mut toc_id = None;
    for e in opf.descendants() {
        if !e.is_element() {
            continue;
        }
        match local(e) {
            "item" => {
                if let Some(id) = attr_local(e, "id") {
                    if !por_id.contains_key(id) {
                        orden.push(id.to_string());
                    }
                    por_id.insert(
                        id.to_string(),
                        (
                            attr_local(e, "href").unwrap_or("").to_string(),
                            attr_local(e, "properties").unwrap_or("").to_string(),
                        ),
                    );
                }
            }
            "spine" => {
                toc_id = attr_local(e, "toc").map(|s| s.to_string());
                spine = hijos(e, "itemref")
                    .iter()
                    .filter_map(|r| attr_local(*r, "idref").map(|s| s.to_string()))
                    .collect();
            }
            _ => {}
        }
    }
    let base_opf = ruta_opf.rsplit_once('/').map(|(b, _)| b.to_string()).unwrap_or_default();
    Ok(Manifiesto { base_opf, por_id, orden, spine, toc_id })
}

/// ¿El EPUB cifra capítulos (DRM)? La ofuscación de fuentes también usa
/// encryption.xml y es normal: solo cuenta si afecta a XHTML/HTML.
fn tiene_drm(z: &mut ZipArchive<std::fs::File>) -> bool {
    if !contiene(z, "META-INF/encryption.xml") {
        return false;
    }
    let Ok(datos) = leer_archivo(z, "META-INF/encryption.xml") else { return false };
    let txt = preparar_xml(&datos);
    let Ok(doc) = parse_xml(&txt) else { return false };
    doc.descendants().any(|e| {
        e.is_element()
            && attr_local(e, "URI")
                .map(|u| {
                    let u = u.to_lowercase();
                    u.ends_with(".xhtml") || u.ends_with(".html") || u.ends_with(".htm")
                })
                .unwrap_or(false)
    })
}

fn resolver(base: &str, href: &str) -> (String, String) {
    let (ruta, fragmento) = match href.split_once('#') {
        Some((r, f)) => (r, f.to_string()),
        None => (href, String::new()),
    };
    let ruta_dec = percent_decodificar(ruta);
    let interna = if ruta_dec.is_empty() { String::new() } else { ruta_zip(base, &ruta_dec) };
    (interna, percent_decodificar(&fragmento))
}

fn entradas_nav(raiz: Nodo<'_>) -> Vec<(u32, String, String)> {
    let navs: Vec<Nodo<'_>> = raiz.descendants().filter(|e| e.is_element() && local(*e) == "nav").collect();
    if navs.is_empty() {
        return Vec::new();
    }
    let elegido = navs
        .iter()
        .find(|n| {
            attr_local(**n, "type")
                .map(|t| t.split_whitespace().any(|x| x == "toc"))
                .unwrap_or(false)
        })
        .copied()
        .unwrap_or(navs[0]);
    let Some(ol) = primer_hijo(elegido, "ol") else { return Vec::new() };
    let mut entradas = Vec::new();
    recorrer_nav(ol, 0, &mut entradas);
    entradas
}

fn recorrer_nav(ol: Nodo<'_>, nivel: u32, salida: &mut Vec<(u32, String, String)>) {
    // Tope de profundidad: un nav patológicamente anidado no debe desbordar
    // la pila del daemon (los índices reales anidan unas pocas decenas).
    if nivel > 64 {
        return;
    }
    for li in hijos(ol, "li") {
        let enlace = li
            .children()
            .find(|c| c.is_element() && (local(*c) == "a" || local(*c) == "span"));
        let (titulo, mut href) = match enlace {
            Some(a) => (
                texto_de(a),
                attr_local(a, "href").unwrap_or("").to_string(),
            ),
            None => (String::new(), String::new()),
        };
        // Si un `<span>` ocupa el principio del `<li>`, buscar el primer `<a>`
        // con href entre los hijos directos (no dentro de sub-`<ol>`).
        if href.is_empty() {
            if let Some(a) = hijos(li, "a").into_iter().find(|a| !attr_local(*a, "href").unwrap_or("").is_empty()) {
                href = attr_local(a, "href").unwrap_or("").to_string();
            }
        }
        if !titulo.is_empty() {
            salida.push((nivel, titulo, href));
        }
        if let Some(sub) = primer_hijo(li, "ol") {
            recorrer_nav(sub, nivel + 1, salida);
        }
    }
}

fn entradas_ncx(raiz: Nodo) -> Vec<(u32, String, String)> {
    let Some(mapa) = raiz.descendants().find(|e| e.is_element() && local(*e) == "navMap") else {
        return Vec::new();
    };
    let mut entradas = Vec::new();
    recorrer_ncx(mapa, 0, &mut entradas);
    entradas
}

fn recorrer_ncx(padre: Nodo<'_>, nivel: u32, salida: &mut Vec<(u32, String, String)>) {
    if nivel > 64 {
        return;
    }
    for punto in hijos(padre, "navPoint") {
        let titulo = primer_hijo(punto, "navLabel").map(texto_de).unwrap_or_default();
        let href = primer_hijo(punto, "content")
            .and_then(|c| attr_local(c, "src"))
            .unwrap_or("")
            .to_string();
        if !titulo.is_empty() {
            salida.push((nivel, titulo, href));
        }
        recorrer_ncx(punto, nivel + 1, salida);
    }
}

/// Entradas del índice con su sitio en el libro: nivel, título, documento del
/// lomo y ancla.
pub fn entradas_epub(ruta: &Path) -> Result<Vec<Entrada>, String> {
    let mut z = abrir(ruta)?;
    if tiene_drm(&mut z) {
        return Err("el EPUB está protegido con DRM y no deja leer su texto".to_string());
    }
    let man = manifiesto_y_spine(&mut z)?;
    let mut por_ruta: HashMap<String, i32> = HashMap::new();
    for (i, idref) in man.spine.iter().enumerate() {
        if let Some((href, _)) = man.por_id.get(idref) {
            por_ruta.insert(ruta_de_href(&man.base_opf, href), i as i32);
        }
    }
    // El mismo orden que Sumatra 3.7 (MuPDF con su parche 0119): primero el
    // NCX que nombra `<spine toc>`; el nav de EPUB 3 solo si el NCX falta, no
    // se lee o sale vacío. Así cada fila del árbol de Sumatra es la misma
    // entrada aquí (con 11 «Notas» iguales, emparejar por texto copiaría
    // otras). Antes iba primero el nav y solo cuadraba porque el DOCTYPE lo
    // hacía fallar.
    let mut crudas: Vec<(u32, String, String)> = Vec::new();
    let mut base_indice = man.base_opf.clone();
    if let Some(id_ncx) = &man.toc_id {
        if let Some((href, _)) = man.por_id.get(id_ncx) {
            let ruta_ncx = ruta_de_href(&man.base_opf, href);
            if let Ok(datos) = leer_archivo(&mut z, &ruta_ncx) {
                let txt = preparar_xml(&datos);
                if let Ok(doc) = parse_xml(&txt) {
                    crudas = entradas_ncx(doc.root());
                    if !crudas.is_empty() {
                        base_indice = ruta_ncx
                            .rsplit_once('/')
                            .map(|(b, _)| b.to_string())
                            .unwrap_or_default();
                    }
                }
            }
        }
    }
    if crudas.is_empty() {
        // En orden de manifiesto (determinista), no en el orden de un HashMap.
        for id in &man.orden {
            let Some((href, props)) = man.por_id.get(id) else { continue };
            if props.split_whitespace().any(|p| p == "nav") {
                let ruta_nav = ruta_de_href(&man.base_opf, href);
                if let Ok(datos) = leer_archivo(&mut z, &ruta_nav) {
                    let txt = preparar_xml(&datos);
                    if let Ok(doc) = parse_xml(&txt) {
                        crudas = entradas_nav(doc.root());
                        if !crudas.is_empty() {
                            base_indice = ruta_nav
                                .rsplit_once('/')
                                .map(|(b, _)| b.to_string())
                                .unwrap_or_default();
                            break;
                        }
                    }
                }
            }
        }
    }
    if !crudas.is_empty() {
        return Ok(crudas
            .into_iter()
            .map(|(nivel, titulo, href)| {
                let (interna, fragmento) = resolver(&base_indice, &href);
                let spine = por_ruta.get(&interna).copied().unwrap_or(-1);
                Entrada::new(nivel, titulo, Destino::Spine { indice: spine, fragmento })
            })
            .collect());
    }
    // Sin índice usable: manda el encabezado del cuerpo de cada documento.
    let mut entradas = Vec::new();
    for (i, idref) in man.spine.iter().enumerate() {
        let Some((href, _)) = man.por_id.get(idref) else { continue };
        let interna = ruta_de_href(&man.base_opf, href);
        let Ok(datos) = leer_archivo(&mut z, &interna) else { continue };
        let txt = preparar_xml(&datos);
        let Ok(doc) = parse_xml(&txt) else { continue };
        let mut titulo = String::new();
        for e in doc.descendants() {
            if e.is_element() && matches!(local(e), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                let t = texto_de(e);
                if !t.is_empty() {
                    titulo = t;
                    break;
                }
            }
        }
        if titulo.is_empty() {
            if let Some(t) = doc.descendants().find(|e| e.is_element() && local(*e) == "title") {
                titulo = texto_de(t);
            }
        }
        entradas.push(Entrada::new(
            0,
            if titulo.is_empty() { format!("Sección {}", i + 1) } else { titulo },
            Destino::Spine { indice: i as i32, fragmento: String::new() },
        ));
    }
    Ok(entradas)
}

const BLOQUES_XHTML: &[&str] = &[
    "p", "h1", "h2", "h3", "h4", "h5", "h6", "li", "blockquote", "pre", "tr", "td", "th",
    "figcaption", "dt", "dd", "caption", "div", "section", "article",
];

struct EstadoExtraccion {
    activo: bool,
    parar: bool,
    trozos: Vec<String>,
    actual: String,
}

impl EstadoExtraccion {
    fn cerrar(&mut self) {
        let texto = self.actual.split_whitespace().collect::<Vec<_>>().join(" ");
        if !texto.is_empty() {
            self.trozos.push(texto);
        }
        self.actual.clear();
    }
}

fn extraer_texto(doc: &roxmltree::Document, ancla_ini: Option<roxmltree::NodeId>, ancla_fin: Option<roxmltree::NodeId>) -> String {
    let mut estado = EstadoExtraccion { activo: ancla_ini.is_none(), parar: false, trozos: Vec::new(), actual: String::new() };
    recorrer(doc.root(), &mut estado, ancla_ini, ancla_fin, 0);
    estado.cerrar();
    estado.trozos.join("\n\n")
}

fn recorrer(nodo: Nodo<'_>, estado: &mut EstadoExtraccion, ancla_ini: Option<roxmltree::NodeId>, ancla_fin: Option<roxmltree::NodeId>, profundidad: usize) {
    if estado.parar || profundidad > 256 {
        // Tope de anidamiento: un XHTML patológico no debe desbordar la
        // pila del daemon. A esa profundidad ya no se baja.
        return;
    }
    if let Some(fin) = ancla_fin {
        if nodo.id() == fin {
            estado.activo = false;
            estado.parar = true;
            return;
        }
    }
    if let Some(ini) = ancla_ini {
        if nodo.id() == ini {
            estado.activo = true;
        }
    }
    if nodo.is_text() {
        if estado.activo {
            estado.actual.push_str(nodo.text().unwrap_or(""));
        }
        return;
    }
    if !nodo.is_element() {
        for hijo in nodo.children() {
            recorrer(hijo, estado, ancla_ini, ancla_fin, profundidad + 1);
            if estado.parar {
                break;
            }
        }
        return;
    }
    let tag = local(nodo);
    if matches!(tag, "script" | "style" | "head") {
        return;
    }
    if tag == "br" {
        if estado.activo {
            estado.cerrar();
        }
        return;
    }
    let es_bloque = BLOQUES_XHTML.contains(&tag);
    if es_bloque && estado.activo {
        estado.cerrar();
    }
    for hijo in nodo.children() {
        recorrer(hijo, estado, ancla_ini, ancla_fin, profundidad + 1);
        if estado.parar {
            break;
        }
    }
    if es_bloque && estado.activo {
        estado.cerrar();
    }
}

fn buscar_ancla(doc: &roxmltree::Document, fragmento: &str) -> Option<roxmltree::NodeId> {
    if fragmento.is_empty() {
        return None;
    }
    doc.descendants()
        .find(|e| e.is_element() && (attr_local(*e, "id") == Some(fragmento) || attr_local(*e, "name") == Some(fragmento)))
        .map(|e| e.id())
}

/// El elemento que es el comienzo de esta entrada, buscado por su texto
/// (el título del índice y el encabezado del cuerpo no siempre coinciden).
fn ancla_por_titulo(doc: &roxmltree::Document, titulo: &str) -> Option<roxmltree::NodeId> {
    use crate::limpieza::{normalizar, tokens};
    let objetivo = normalizar(titulo);
    let tokens_obj = tokens(titulo);
    if objetivo.is_empty() || tokens_obj.is_empty() {
        return None;
    }
    // Un encabezado real mide poco más que su título. Un elemento mucho más
    // largo (el `<div>` que envuelve el libro, un párrafo entero) no es el
    // comienzo del capítulo aunque contenga sus palabras: antes ganaba con
    // puntuación 1,0 y la copia empezaba en el capítulo equivocado; además,
    // leer su texto entero por cada elemento hacía tardar segundos en libros
    // de un solo archivo grande.
    let max = titulo.len() * 3 + 120;
    const ENCABEZADOS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];
    let mut mejor: Option<roxmltree::NodeId> = None;
    let mut mejor_score = 0.0f64;
    for (n_grupo, grupo) in [ENCABEZADOS, &["p", "div", "strong", "b"][..]].into_iter().enumerate() {
        // Se prefieren los encabezados (como dice el kit Python): si uno ya
        // se parece lo bastante, un párrafo o `<div>` no le quita el sitio.
        if n_grupo == 1 && mejor_score >= 0.6 {
            break;
        }
        for e in doc.descendants() {
            if !e.is_element() || !grupo.contains(&local(e)) {
                continue;
            }
            // Un contenedor de bloques (un `<div>` con encabezados o párrafos
            // dentro) no es un título, aunque reúna sus palabras.
            if n_grupo == 1
                && e.descendants().skip(1).any(|d| d.is_element() && matches!(local(d), "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div"))
            {
                continue;
            }
            let Some(crudo) = texto_acotado(e, max) else { continue };
            let texto_e = normalizar(&crudo);
            if texto_e.is_empty() {
                continue;
            }
            if texto_e == objetivo {
                return Some(e.id());
            }
            let tokens_e = tokens(&crudo);
            if tokens_e.is_empty() {
                continue;
            }
            let comun = tokens_obj.intersection(&tokens_e).count() as f64;
            // F1 (no intersección/mínimo, que daba 1,0 a cualquier subconjunto
            // o superconjunto: «La sombra» ganaba sobre el capítulo completo).
            let score = 2.0 * comun / (tokens_obj.len() + tokens_e.len()) as f64;
            if score > mejor_score {
                mejor_score = score;
                mejor = Some(e.id());
            }
        }
    }
    if mejor_score >= 0.6 { mejor } else { None }
}

fn desde_el_principio(entradas: &[Entrada], i: usize) -> Option<usize> {
    for j in (i + 1)..entradas.len() {
        if entradas[j].nivel <= entradas[i].nivel {
            break;
        }
        if let Destino::Spine { indice, .. } = entradas[j].destino {
            if indice >= 0 {
                return Some(j);
            }
        }
    }
    None
}

fn spine_de(e: &Entrada) -> i32 {
    match e.destino {
        Destino::Spine { indice, .. } => indice,
        _ => -1,
    }
}

fn fragmento_de(e: &Entrada) -> String {
    match &e.destino {
        Destino::Spine { fragmento, .. } => fragmento.clone(),
        _ => String::new(),
    }
}

/// ¿Es `i` la primera entrada del índice que apunta a su documento? Si no
/// lleva ancla, entonces empieza donde empieza el documento (portadas,
/// páginas de «Parte I» sin encabezado de texto…); si otra entrada anterior
/// apunta al mismo documento, hay que separarlas por el título.
fn abre_documento(entradas: &[Entrada], i: usize) -> bool {
    let s = spine_de(&entradas[i]);
    s >= 0 && fragmento_de(&entradas[i]).is_empty() && !entradas[..i].iter().any(|e| spine_de(e) == s)
}

/// K-ésimo elemento cuyo texto normalizado coincide exactamente con el
/// título (para entradas repetidas con el mismo título en el mismo XHTML y
/// sin fragmentos, como «Notas» en NCX antiguos).
fn ancla_por_titulo_ocurrencia(doc: &roxmltree::Document, titulo: &str, ocurrencia: usize) -> Option<roxmltree::NodeId> {
    use crate::limpieza::normalizar;
    let objetivo = normalizar(titulo);
    if objetivo.is_empty() {
        return None;
    }
    let max = titulo.len() * 3 + 120;
    doc.descendants()
        .filter(|e| e.is_element() && matches!(local(*e), "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "strong" | "b"))
        .filter(|e| texto_acotado(*e, max).is_some_and(|t| normalizar(&t) == objetivo))
        .nth(ocurrencia)
        .map(|e| e.id())
}

/// Cuántas entradas anteriores a `idx` comparten lomo y título normalizado.
fn ocurrencia_en_lomo(entradas: &[Entrada], idx: usize) -> usize {
    let s = spine_de(&entradas[idx]);
    let obj = crate::limpieza::normalizar(&entradas[idx].titulo);
    entradas[..idx.min(entradas.len())]
        .iter()
        .filter(|e| spine_de(e) == s && crate::limpieza::normalizar(&e.titulo) == obj)
        .count()
}

/// Busca el ancla de una entrada: por fragmento, luego por la ocurrencia
/// correspondiente de su título y por último por similitud de título.
fn ancla_de_entrada(doc: &roxmltree::Document, entradas: &[Entrada], idx: usize) -> Option<roxmltree::NodeId> {
    let e = &entradas[idx];
    buscar_ancla(doc, &fragmento_de(e))
        .or_else(|| ancla_por_titulo_ocurrencia(doc, &e.titulo, ocurrencia_en_lomo(entradas, idx)))
        .or_else(|| ancla_por_titulo(doc, &e.titulo))
}

/// `ini_abre`: `abre_documento` de `entradas[ini_i]`; `fin_j` es el índice de
/// la entrada que cierra (si la hay) en `entradas`.
fn extraer_epub(ruta: &Path, entradas: &[Entrada], ini_i: usize, ini_abre: bool, fin_j: Option<usize>) -> Result<String, String> {
    let ini = &entradas[ini_i];
    let fin_titulo: Option<(&Entrada, bool)> = fin_j.map(|j| {
        let f = &entradas[j];
        (f, abre_documento(entradas, j))
    });
    let fin = fin_titulo;
    let mut z = abrir(ruta)?;
    let man = manifiesto_y_spine(&mut z)?;
    // Alineado con el lomo completo (como `por_ruta` en `entradas_epub`): un
    // `idref` sin entrada en el manifiesto deja hueco en vez de desplazar.
    let documentos: Vec<Option<String>> = man
        .spine
        .iter()
        .map(|r| man.por_id.get(r).map(|(h, _)| ruta_de_href(&man.base_opf, h)))
        .collect();
    let ini_spine = spine_de(ini);
    let ultimo = match fin {
        None => documentos.len() as i32 - 1,
        // El siguiente empieza con su documento: este acaba en el anterior.
        Some((f, true)) if spine_de(f) > ini_spine => spine_de(f) - 1,
        Some((f, _)) => spine_de(f),
    };
    // Si la entrada siguiente del índice apunta a un lomo anterior (p. ej.
    // NCX con «Índice» primero en su navMap pero su XHTML del lomo va tras la
    // portada: pasa en «Alejandro de Macedonia»), esta entrada cubre SU
    // documento del lomo entero: no se corta en un documento anterior.
    let ultimo = if ultimo < ini_spine { ini_spine } else { ultimo };
    let fin_doc = if fin_j.is_some_and(|j| spine_de(&entradas[j]) < ini_spine) { None } else { fin_j };
    let fin = if fin_doc.is_none() { None } else { fin_titulo };
    let mut partes: Vec<String> = Vec::new();
    // Ningún documento del rango se salta en silencio: si falta alguno, la
    // copia saldría incompleta y el error nombra cada omitido y su motivo.
    let mut omitidos: Vec<String> = Vec::new();
    for s in ini_spine..=ultimo {
        if s < 0 || s as usize >= documentos.len() {
            omitidos.push(format!("no se pudo leer el documento {} del lomo: fuera del EPUB", s + 1));
            continue;
        }
        let Some(nombre) = documentos[s as usize].as_ref() else {
            omitidos.push(format!(
                "no se pudo leer «{}»: falta en el manifiesto del EPUB",
                man.spine[s as usize]
            ));
            continue;
        };
        let datos = match leer_archivo(&mut z, nombre) {
            Ok(datos) => datos,
            Err(e) => {
                omitidos.push(e);
                continue;
            }
        };
        let txt = preparar_xml(&datos);
        let doc = match parse_xml(&txt) {
            Ok(doc) => doc,
            // El documento donde empieza el capítulo no se puede saltar: sin
            // él solo quedaría el título y el aviso no diría por qué.
            Err(e) if s == ini_spine => return Err(format!("no se pudo leer «{nombre}»: {e}")),
            Err(e) => {
                omitidos.push(format!("no se pudo leer «{nombre}»: {e}"));
                continue;
            }
        };
        let mut ini_el: Option<roxmltree::NodeId> = None;
        let mut fin_el: Option<roxmltree::NodeId> = None;
        if s == ini_spine && !ini_abre {
            ini_el = ancla_de_entrada(&doc, entradas, ini_i);
        }
        if let Some(j) = fin_doc {
            if s == spine_de(&entradas[j]) {
                fin_el = ancla_de_entrada(&doc, entradas, j);
            }
        }
        if let Some((f, _)) = fin {
            if s == spine_de(f) && fin_el.is_none() {
                if s == ini_spine {
                    return Err("no se puede separar este capítulo del siguiente dentro del mismo documento (los títulos del índice no coinciden con los encabezados)".to_string());
                }
                // Sin ancla del capítulo siguiente no se corta en el primer
                // encabezado que haya: ese corte inventado copiaba texto del
                // capítulo anterior como si fuera el final de este. Error
                // explícito, como el resto de documentos omitidos.
                omitidos.push(format!(
                    "no se pudo leer «{nombre}»: no se encontró el comienzo del capítulo siguiente dentro del documento"
                ));
                continue;
            }
        }
        if s == ini_spine && !ini_abre && ini_el.is_none() {
            // Sin ancla localizada hay que fallar también en el spine 0: con
            // una entrada anterior en el mismo documento, copiar desde su
            // principio duplicaría el capítulo anterior entero.
            return Err("no se encontró el comienzo del capítulo en el documento (su entrada del índice apunta a un ancla que no existe)".to_string());
        }
        if s == ini_spine {
            if let (Some(i_el), Some(f_el)) = (ini_el, fin_el) {
                if fin_doc.is_some_and(|j| s == spine_de(&entradas[j])) {
                    let posicion = |id: roxmltree::NodeId| doc.descendants().position(|n| n.id() == id);
                    if let (Some(pi), Some(pf)) = (posicion(i_el), posicion(f_el)) {
                        if pf <= pi {
                            return Err("el comienzo del capítulo siguiente aparece antes que este capítulo en el documento (índice desordenado)".to_string());
                        }
                    }
                }
            }
        }
        let texto = extraer_texto(&doc, ini_el, fin_el);
        if !texto.is_empty() {
            partes.push(texto);
        }
    }
    if !omitidos.is_empty() {
        return Err(format!(
            "no se pudo completar la copia del capítulo; documentos omitidos: {}",
            omitidos.join("; ")
        ));
    }
    Ok(partes.join("\n\n"))
}

pub fn texto_capitulo_epub(
    ruta: &Path,
    entradas: &[Entrada],
    i: usize,
    incluir_hijos: bool,
) -> Result<String, String> {
    let Some(ini) = entradas.get(i) else {
        return Err("índice de entrada fuera de rango".to_string());
    };
    let fin_j: Option<usize> = if incluir_hijos {
        (i + 1..entradas.len()).find(|&j| entradas[j].nivel <= entradas[i].nivel).and_then(|hermana| {
            entradas[hermana..].iter().position(|e| spine_de(e) >= 0).map(|p| hermana + p)
        })
    } else {
        (i + 1..entradas.len()).find(|&j| spine_de(&entradas[j]) >= 0)
    };
    if spine_de(ini) < 0 {
        // «Solo esta sección» sobre un grupo sin sitio propio («Parte I»): no
        // delegar en el hijo (era el mismo `hijo` que `fin` y copiaba su
        // epígrafe o daba un falso error de orden).
        if !incluir_hijos {
            return Ok(ini.titulo.clone());
        }
        match desde_el_principio(entradas, i) {
            None => return Ok(ini.titulo.clone()),
            Some(hijo) => {
                let texto = extraer_epub(ruta, entradas, hijo, abre_documento(entradas, hijo), fin_j)?;
                return Ok(con_titulo(&ini.titulo, &texto));
            }
        }
    }
    let texto = extraer_epub(ruta, entradas, i, abre_documento(entradas, i), fin_j)?;
    Ok(con_titulo(&ini.titulo, &texto))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn crear_epub(nombre: &str, archivos: &[(&str, &str)]) -> std::path::PathBuf {
        let ruta = std::env::temp_dir().join(format!("sumatra-libra-{nombre}-{}", std::process::id()));
        let f = std::fs::File::create(&ruta).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opciones = SimpleFileOptions::default();
        for (nombre_archivo, contenido) in archivos {
            z.start_file(*nombre_archivo, opciones).unwrap();
            z.write_all(contenido.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        ruta
    }

    const CONTENEDOR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>";

    fn opf_nav() -> String {
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"id\">p</dc:identifier><dc:title>P</dc:title></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"c1\" href=\"c1.xhtml\" media-type=\"application/xhtml+xml\"/></manifest><spine><itemref idref=\"c1\"/></spine></package>".to_string()
    }

    #[test]
    fn nav_anidado_y_textos() {
        let capitulo = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>x</title></head><body><h1>Capítulo 1</h1><p>Texto del capítulo uno.</p><h2 id=\"s\">Sección 1.1</h2><p>Texto de la sección.</p><h3 id=\"d\">Detalle</h3><p>Texto del detalle.</p><h1 id=\"cap2\">Capítulo 2</h1><p>Texto del capítulo dos.</p></body></html>";
        let nav = "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>Nav</title></head><body><nav epub:type=\"toc\"><ol><li><a href=\"c1.xhtml\">Capítulo 1</a><ol><li><a href=\"c1.xhtml#s\">Sección 1.1</a><ol><li><a href=\"c1.xhtml#d\">Detalle</a></li></ol></li></ol></li><li><a href=\"no-existe.xhtml\">Fuera</a></li><li><a href=\"c1.xhtml#cap2\">Capítulo 2</a></li></ol></nav></body></html>";
        let ruta = crear_epub(
            "nav.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", &opf_nav()),
                ("OEBPS/c1.xhtml", capitulo),
                ("OEBPS/nav.xhtml", nav),
            ],
        );
        let entradas = entradas_epub(&ruta).unwrap();
        assert_eq!(
            super::super::a_texto(&entradas),
            "Capítulo 1\n  Sección 1.1\n    Detalle\nFuera\nCapítulo 2"
        );
        let t1 = texto_capitulo_epub(&ruta, &entradas, 0, true).unwrap();
        assert!(t1.contains("Texto del capítulo uno.") && t1.contains("Texto del detalle."), "{t1}");
        assert!(!t1.contains("Texto del capítulo dos."), "{t1}");
        let tsec = texto_capitulo_epub(&ruta, &entradas, 1, true).unwrap();
        assert!(tsec.contains("Texto de la sección.") && !tsec.contains("Texto del capítulo dos."), "{tsec}");
        let tseccion_sola = texto_capitulo_epub(&ruta, &entradas, 1, false).unwrap();
        assert!(tseccion_sola.contains("Texto de la sección.") && !tseccion_sola.contains("Texto del detalle."), "{tseccion_sola}");
        assert!(matches!(entradas[3].destino, Destino::Spine { indice: -1, .. }));
        let _ = std::fs::remove_file(&ruta);
    }

    /// Etiquetas anidadas en una entrada del índice (pasó con la SEP: «FundamentosLo que hay…»).
    #[test]
    fn texto_de_separa_etiquetas_sin_partir_palabras() {
        let doc = parse_xml(
            "<r><span>Fundamentos<span>Lo que hay que leer primero.</span></span><a>pala<em>bra</em> y <em>Otra</em></a></r>",
        )
        .unwrap();
        let raiz = doc.root_element();
        let hijos: Vec<_> = raiz.children().filter(|n| n.is_element()).collect();
        assert_eq!(texto_de(hijos[0]), "Fundamentos Lo que hay que leer primero.");
        assert_eq!(texto_de(hijos[1]), "palabra y Otra");
    }

    /// EPUB 3 normal: cada XHTML abre con `<!DOCTYPE html>` y el índice
    /// apunta a `#top` en el encabezado. roxmltree rechazaba el DOCTYPE, el
    /// documento se saltaba y solo se copiaba el título (fallo real
    /// 2026-12-11 con un libro de 94 entradas). Con NCX y nav a la vez manda
    /// el NCX, como en Sumatra.
    #[test]
    fn xhtml_con_doctype_y_anclas_top() {
        let doc = |titulo: &str, texto: &str| {
            format!("<?xml version='1.0' encoding='utf-8'?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"es\"><head><meta charset=\"utf-8\"/><title>{titulo}</title></head><body><h1 id=\"top\">{titulo}</h1><p>{texto}&nbsp;fin.</p></body></html>")
        };
        let opf = "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"id\">p</dc:identifier><dc:title>P</dc:title></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"pro\" href=\"prologo.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"agr\" href=\"agradecimientos.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/></manifest><spine toc=\"ncx\"><itemref idref=\"pro\"/><itemref idref=\"agr\"/></spine></package>";
        let nav = "<?xml version='1.0' encoding='utf-8'?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>Nav</title></head><body><nav epub:type=\"toc\"><ol><li><a href=\"prologo.xhtml\">Página de copyright</a></li><li><a href=\"prologo.xhtml#top\">Prólogo</a></li><li><a href=\"agradecimientos.xhtml#top\">Agradecimientos</a></li></ol></nav></body></html>";
        // Sumatra muestra el NCX aunque haya nav: el índice debe ser el mismo.
        let ncx = "<?xml version='1.0' encoding='UTF-8'?>\n<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\"><head/><docTitle><text>P</text></docTitle><navMap><navPoint id=\"a\" playOrder=\"1\"><navLabel><text>Prólogo</text></navLabel><content src=\"prologo.xhtml#top\"/></navPoint><navPoint id=\"b\" playOrder=\"2\"><navLabel><text>Agradecimientos</text></navLabel><content src=\"agradecimientos.xhtml#top\"/></navPoint></navMap></ncx>";
        let prologo = doc("Prólogo", "Texto del prólogo");
        let agradecimientos = doc("Agradecimientos", "Texto de los agradecimientos");
        let ruta = crear_epub(
            "doctype.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", opf),
                ("OEBPS/nav.xhtml", nav),
                ("OEBPS/toc.ncx", ncx),
                ("OEBPS/prologo.xhtml", &prologo),
                ("OEBPS/agradecimientos.xhtml", &agradecimientos),
            ],
        );
        let entradas = entradas_epub(&ruta).unwrap();
        assert_eq!(super::super::a_texto(&entradas), "Prólogo\nAgradecimientos");
        let t0 = texto_capitulo_epub(&ruta, &entradas, 0, true).unwrap();
        assert!(t0.starts_with("Prólogo\n\nTexto del prólogo") && t0.ends_with("fin."), "{t0}");
        let t1 = texto_capitulo_epub(&ruta, &entradas, 1, true).unwrap();
        assert!(t1.contains("Texto de los agradecimientos") && !t1.contains("prólogo"), "{t1}");
        let _ = std::fs::remove_file(&ruta);
    }

    /// Caracteres especiales que rompían el XML y dejaban el capítulo sin
    /// copiar («XML no válido»): `&#38;` y `&#x3C;` (se decodificaban a un `&`
    /// o `<` suelto), un `&` suelto («AT&T»), entidades de nombre largo o en
    /// mayúsculas y caracteres de control (salto de página, `&#1;`).
    #[test]
    fn caracteres_especiales_no_rompen_el_capitulo() {
        let casos = [
            ("<p>Simon &#38; Garfunkel, a &#60; b, AT&#x26;T, &#34;cita&#34;.</p>", "Simon & Garfunkel, a < b, AT&T, \"cita\"."),
            ("<p>Barnes & Noble y R&D, también &amp; normal.</p>", "Barnes & Noble y R&D, también & normal."),
            ("<p>x &LT; y &QUOT;z&QUOT; &CounterClockwiseContourIntegral; w</p>", "x < y \"z\""),
            ("<p>uno\u{0C}dos\u{01}tres &#1; cuatro</p>", "uno dos tres"),
        ];
        for (n, (cuerpo, esperado)) in casos.iter().enumerate() {
            let xhtml = format!("<?xml version='1.0' encoding='utf-8'?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title></head><body><h1>Capítulo 1</h1>{cuerpo}</body></html>");
            let ruta = crear_epub(
                &format!("especiales-{n}.epub"),
                &[("META-INF/container.xml", CONTENEDOR), ("OEBPS/content.opf", &opf_nav()), ("OEBPS/c1.xhtml", &xhtml), ("OEBPS/nav.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><nav><ol><li><a href=\"c1.xhtml\">Capítulo 1</a></li></ol></nav></body></html>")],
            );
            let entradas = entradas_epub(&ruta).unwrap();
            let t = texto_capitulo_epub(&ruta, &entradas, 0, true).unwrap();
            assert!(t.contains(esperado), "caso {n}: {t}");
            let _ = std::fs::remove_file(&ruta);
        }
    }

    /// El índice no coincide con el encabezado y un `<div>` envuelve todo el
    /// documento: el `<div>` reunía las palabras del título y ganaba, así que
    /// la copia empezaba en el capítulo anterior. Manda el encabezado.
    #[test]
    fn el_envoltorio_no_gana_al_encabezado() {
        let doc = parse_xml("<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><div><h2>I. El comienzo</h2><p>Habla de la sombra y del viento negro.</p><h2 id=\"dos\">II. La sombra del viento rojo</h2><p>Texto dos.</p></div></body></html>").unwrap();
        let ancla = ancla_por_titulo(&doc, "La sombra del viento negro").unwrap();
        assert_eq!(attr_local(doc.get_node(ancla).unwrap(), "id"), Some("dos"));
    }

    /// Entrada sin ancla que es la primera de su documento y cuyo título no
    /// está como encabezado (página de «Parte I» con imagen o texto suelto):
    /// empieza al principio del documento; antes daba «ancla que no existe».
    /// La parte arrastra sus capítulos; el capítulo acaba donde empieza el
    /// documento siguiente.
    #[test]
    fn documento_entero_sin_encabezado() {
        let opf = "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata/><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"pre\" href=\"pre.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"p1\" href=\"parte1.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"c1\" href=\"c1.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"p2\" href=\"parte2.xhtml\" media-type=\"application/xhtml+xml\"/></manifest><spine><itemref idref=\"pre\"/><itemref idref=\"p1\"/><itemref idref=\"c1\"/><itemref idref=\"p2\"/></spine></package>";
        let nav = "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><ol><li><a href=\"pre.xhtml\">Prefacio</a></li><li><a href=\"parte1.xhtml\">PART I Parte I</a><ol><li><a href=\"c1.xhtml\">Capítulo 1</a></li></ol></li><li><a href=\"parte2.xhtml\">PART II Parte II</a></li></ol></nav></body></html>";
        let cuerpo = |t: &str| format!("<html xmlns=\"http://www.w3.org/1999/xhtml\"><body>{t}</body></html>");
        let ruta = crear_epub(
            "partes.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", opf),
                ("OEBPS/nav.xhtml", nav),
                ("OEBPS/pre.xhtml", &cuerpo("<h1>Prefacio</h1><p>Texto del prefacio.</p>")),
                ("OEBPS/parte1.xhtml", &cuerpo("<div><img src=\"x.png\"/></div><p class=\"parte\">I</p><p>Lema de la primera parte.</p>")),
                ("OEBPS/c1.xhtml", &cuerpo("<h1>Capítulo 1</h1><p>Texto del capítulo uno.</p>")),
                ("OEBPS/parte2.xhtml", &cuerpo("<p>II</p><p>Lema de la segunda parte.</p>")),
            ],
        );
        let entradas = entradas_epub(&ruta).unwrap();
        let parte = texto_capitulo_epub(&ruta, &entradas, 1, true).unwrap();
        assert!(parte.contains("Lema de la primera parte.") && parte.contains("Texto del capítulo uno."), "{parte}");
        assert!(!parte.contains("prefacio") && !parte.contains("segunda parte"), "{parte}");
        let sola = texto_capitulo_epub(&ruta, &entradas, 1, false).unwrap();
        assert!(sola.contains("Lema de la primera parte.") && !sola.contains("capítulo uno"), "{sola}");
        let pre = texto_capitulo_epub(&ruta, &entradas, 0, true).unwrap();
        assert!(pre.contains("Texto del prefacio.") && !pre.contains("Lema"), "{pre}");
        let p2 = texto_capitulo_epub(&ruta, &entradas, 3, true).unwrap();
        assert!(p2.contains("Lema de la segunda parte."), "{p2}");
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn ncx_sin_fragmentos() {
        let opf = opf_nav()
            .replace("id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"", "id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"")
            .replace("<spine>", "<spine toc=\"ncx\">");
        let ncx = "<html xmlns=\"http://www.daisy.org/2005/06/08/dtb/\"><head></head><docTitle><text>P</text></docTitle><navMap><navPoint id=\"n1\"><navLabel><text>Uno</text></navLabel><content src=\"c1.xhtml\"/><navPoint id=\"n2\"><navLabel><text>Dos</text></navLabel><content src=\"c1.xhtml\"/></navPoint></navPoint><navPoint id=\"n3\"><navLabel><text>Tres</text></navLabel><content src=\"c1.xhtml\"/></navPoint></navMap></html>";
        // El NCX real no lleva prefijo <html>; se prueba también así (roxmltree lo acepta como raíz).
        let cuerpo = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Uno</h1><p>Texto de Uno.</p><h2>Dos</h2><p>Texto de Dos.</p><h1>Tres</h1><p>Texto de Tres.</p></body></html>";
        let ruta = crear_epub(
            "ncx.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", &opf),
                ("OEBPS/c1.xhtml", cuerpo),
                ("OEBPS/toc.ncx", ncx),
            ],
        );
        let entradas = entradas_epub(&ruta).unwrap();
        assert_eq!(super::super::a_texto(&entradas), "Uno\n  Dos\nTres");
        let t0 = texto_capitulo_epub(&ruta, &entradas, 0, true).unwrap();
        assert!(t0.contains("Texto de Uno.") && t0.contains("Texto de Dos.") && !t0.contains("Texto de Tres."), "{t0}");
        let t1 = texto_capitulo_epub(&ruta, &entradas, 1, true).unwrap();
        assert!(t1.contains("Texto de Dos.") && !t1.contains("Texto de Tres."), "{t1}");
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn entidades_subcarpeta_sin_indice_drm_y_parte() {
        // Entidades HTML sin DTD.
        let nav = "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><ol><li><a href=\"c1.xhtml\">Cap&iacute;tulo&nbsp;1</a></li></ol></nav></body></html>";
        let ruta = crear_epub(
            "entidades.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", &opf_nav()),
                ("OEBPS/c1.xhtml", "<html><body><h1>Cap&iacute;tulo&nbsp;1</h1><p>Uno&mdash;dos.</p></body></html>"),
                ("OEBPS/nav.xhtml", nav),
            ],
        );
        let e = entradas_epub(&ruta).unwrap();
        assert_eq!(e[0].titulo, "Capítulo 1");
        assert!(texto_capitulo_epub(&ruta, &e, 0, true).unwrap().contains("Uno—dos."));
        let _ = std::fs::remove_file(&ruta);

        // Nav en subcarpeta: hrefs relativos al nav.
        let opf2 = opf_nav().replace("href=\"nav.xhtml\"", "href=\"nav/nav.xhtml\"");
        let nav2 = nav.replace("href=\"c1.xhtml\"", "href=\"../c1.xhtml\"");
        let ruta2 = crear_epub(
            "subcarpeta.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", &opf2),
                ("OEBPS/c1.xhtml", "<html><body><h1>Capítulo 1</h1><p>Texto.</p></body></html>"),
                ("OEBPS/nav/nav.xhtml", &nav2),
            ],
        );
        let e2 = entradas_epub(&ruta2).unwrap();
        assert!(matches!(e2[0].destino, Destino::Spine { indice: 0, .. }));
        assert!(texto_capitulo_epub(&ruta2, &e2, 0, true).unwrap().contains("Texto."));
        let _ = std::fs::remove_file(&ruta2);

        // Sin índice: manda el h1 del cuerpo, no el <title>.
        let opf3 = "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata xmlns:dc=\"http://www.idpf.org/2007/opf\"><dc:title>L</dc:title></metadata><manifest><item id=\"a\" href=\"a.xhtml\" media-type=\"application/xhtml+xml\"/></manifest><spine><itemref idref=\"a\"/></spine></package>";
        let ruta3 = crear_epub(
            "sin-indice.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", opf3),
                ("OEBPS/a.xhtml", "<html><head><title>El libro</title></head><body><h1>Primero</h1><p>Uno.</p></body></html>"),
            ],
        );
        assert_eq!(entradas_epub(&ruta3).unwrap()[0].titulo, "Primero");
        let _ = std::fs::remove_file(&ruta3);

        // DRM en XHTML: error claro. Fuentes ofuscadas: se lee igual.
        let ruta4 = crear_epub(
            "drm.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", opf3),
                ("OEBPS/a.xhtml", "<html><body><h1>Uno</h1></body></html>"),
                ("META-INF/encryption.xml", "<encryption><EncryptedData><CipherData><CipherReference URI=\"OEBPS/a.xhtml\"/></CipherData></EncryptedData></encryption>"),
            ],
        );
        let err = entradas_epub(&ruta4).unwrap_err();
        assert!(err.contains("DRM"), "{err}");
        let ruta5 = crear_epub(
            "fuentes.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", opf3),
                ("OEBPS/a.xhtml", "<html><body><h1>Uno</h1></body></html>"),
                ("META-INF/encryption.xml", "<encryption><EncryptedData><CipherData><CipherReference URI=\"OEBPS/f.otf\"/></CipherData></EncryptedData></encryption>"),
            ],
        );
        assert_eq!(entradas_epub(&ruta5).unwrap()[0].titulo, "Uno");
        let _ = std::fs::remove_file(&ruta4);
        let _ = std::fs::remove_file(&ruta5);

        // «Parte I» (span) sin destino: se copia con su capítulo.
        let nav10 = "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><ol><li><span>Parte I</span><ol><li><a href=\"c1.xhtml\">Capítulo 1</a></li></ol></li></ol></nav></body></html>";
        let ruta10 = crear_epub(
            "parte.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", &opf_nav()),
                ("OEBPS/c1.xhtml", "<html><body><h1>Capítulo 1</h1><p>Texto del capítulo.</p></body></html>"),
                ("OEBPS/nav.xhtml", nav10),
            ],
        );
        let e10 = entradas_epub(&ruta10).unwrap();
        assert!(matches!(e10[0].destino, Destino::Spine { indice: -1, .. })); assert!(matches!(e10[1].destino, Destino::Spine { indice: 0, .. }));
        let t10 = texto_capitulo_epub(&ruta10, &e10, 0, true).unwrap();
        assert!(t10.contains("Parte I") && t10.contains("Texto del capítulo."), "{t10}");
        let _ = std::fs::remove_file(&ruta10);

        // Títulos del índice ≠ encabezados del cuerpo: aun así corta bien.
        let nav13 = "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><ol><li><a href=\"c1.xhtml\">Capítulo 1</a></li><li><a href=\"c1.xhtml\">Capítulo 2</a></li></ol></nav></body></html>";
        let ruta13 = crear_epub(
            "titulos-distintos.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", &opf_nav()),
                ("OEBPS/c1.xhtml", "<html><body><h1>Capítulo 1.</h1><p>Texto uno.</p><h1>2. Capítulo segundo</h1><p>Texto dos.</p></body></html>"),
                ("OEBPS/nav.xhtml", nav13),
            ],
        );
        let e13 = entradas_epub(&ruta13).unwrap();
        let t1 = texto_capitulo_epub(&ruta13, &e13, 0, true).unwrap();
        assert!(t1.contains("Texto uno.") && !t1.contains("Texto dos."), "{t1}");
        let t2 = texto_capitulo_epub(&ruta13, &e13, 1, true).unwrap();
        assert!(t2.contains("Texto dos.") && !t2.contains("Texto uno."), "{t2}");
        let _ = std::fs::remove_file(&ruta13);
    }

    /// Segundo documento del rango seleccionado inválido: no devolver una
    /// copia parcial en `Ok` (Task 1.4); el error nombra el XHTML omitido.
    #[test]
    fn segundo_capitulo_invalido_devuelve_error() {
        let opf = "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata/><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"c1\" href=\"c1.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"c2\" href=\"c2.xhtml\" media-type=\"application/xhtml+xml\"/></manifest><spine><itemref idref=\"c1\"/><itemref idref=\"c2\"/></spine></package>";
        let nav = "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><ol><li><a href=\"c1.xhtml\">Capítulo 1</a></li></ol></nav></body></html>";
        let ruta = crear_epub(
            "invalido-despues.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", opf),
                ("OEBPS/nav.xhtml", nav),
                (
                    "OEBPS/c1.xhtml",
                    "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Capítulo 1</h1><p>Texto del capítulo uno.</p></body></html>",
                ),
                ("OEBPS/c2.xhtml", "<html><body><p>roto"),
            ],
        );
        let entradas = entradas_epub(&ruta).unwrap();
        let err = texto_capitulo_epub(&ruta, &entradas, 0, true).unwrap_err();
        assert!(err.contains("c2.xhtml"), "{err}");
        let _ = std::fs::remove_file(&ruta);
    }

    /// Un encabezado subconjunto del título no debe ganar a uno que lo cubre
    /// entero: con intersección/mínimo ambos daban 1,0 y ganaba el primero.
    #[test]
    fn ancla_subconjunto_no_gana_al_completo() {
        let doc = parse_xml("<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h2 id=\"corto\">La sombra</h2><p>Texto corto.</p><h2 id=\"largo\">La sombra del viento negro y su fortuna</h2><p>Texto largo.</p></body></html>").unwrap();
        let ancla = ancla_por_titulo(&doc, "La sombra del viento negro").unwrap();
        assert_eq!(attr_local(doc.get_node(ancla).unwrap(), "id"), Some("largo"));
    }

    /// `<br>` y fragmentos que empiezan en dígito separan palabras en títulos.
    #[test]
    fn texto_de_separa_br_y_digitos() {
        let doc = parse_xml("<r><h2>La sombra<br/>del viento</h2><span><span>Capítulo</span><span>1</span></span></r>").unwrap();
        let raiz = doc.root_element();
        let hijos: Vec<_> = raiz.children().filter(|n| n.is_element()).collect();
        assert_eq!(texto_de(hijos[0]), "La sombra del viento");
        assert_eq!(texto_de(hijos[1]), "Capítulo 1");
    }

    /// Segunda entrada en el spine 0 sin ancla localizable: error, no copia
    /// desde el principio del documento (duplicaría el capítulo anterior).
    #[test]
    fn titulos_repetidos_en_el_mismo_xhtml_no_se_mezclan() {
        let ruta = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/titulos-repetidos.epub");
        assert!(ruta.is_file(), "falta titulos-repetidos.epub");
        let e = entradas_epub(&ruta).unwrap();
        assert_eq!(e.len(), 2);
        let t0 = texto_capitulo_epub(&ruta, &e, 0, true).unwrap();
        let t1 = texto_capitulo_epub(&ruta, &e, 1, true).unwrap();
        assert!(t0.contains("PRIMERA_NOTA") && !t0.contains("SEGUNDA_NOTA"), "primera nota: {t0}");
        assert!(t1.contains("SEGUNDA_NOTA") && !t1.contains("PRIMERA_NOTA"), "segunda nota: {t1}");
    }

    #[test]
    fn archivo_con_porcentaje_23_se_lee_de_verdad() {
        let ruta = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/nombre-con-hash.epub");
        assert!(ruta.is_file(), "falta nombre-con-hash.epub");
        let e = entradas_epub(&ruta).unwrap();
        assert!(matches!(e[0].destino, Destino::Spine { indice: 0, .. }));
        let t = texto_capitulo_epub(&ruta, &e, 0, true).unwrap();
        assert!(t.contains("TEXTO_HASH"), "{t}");
    }

    #[test]
    fn parte_sin_sitio_solo_seccion_no_roba_texto_del_hijo() {
        let ruta = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/parte-sin-sitio.epub");
        assert!(ruta.is_file(), "falta parte-sin-sitio.epub");
        let e = entradas_epub(&ruta).unwrap();
        assert!(matches!(e[0].destino, Destino::Spine { indice: -1, .. }));
        let sola = texto_capitulo_epub(&ruta, &e, 0, false).unwrap();
        assert!(!sola.contains("EPIGRAFE_ANTES_DEL_H1") && !sola.contains("Cuerpo uno."), "sin texto del hijo: {sola}");
        // Y «con hijos» sí copia la parte con su contenido esperado.
        let con = texto_capitulo_epub(&ruta, &e, 0, true).unwrap();
        assert!(con.contains("EPIGRAFE_ANTES_DEL_H1") || con.contains("Cuerpo uno."), "{con}");
    }

    #[test]
    fn nav_con_span_antes_que_a_conserva_el_enlace() {
        let ruta = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/nav-span-antes-a.epub");
        assert!(ruta.is_file(), "falta nav-span-antes-a.epub");
        let e = entradas_epub(&ruta).unwrap();
        assert_eq!(e[0].titulo, "Titulo en span");
        assert!(matches!(e[0].destino, Destino::Spine { indice: 0, .. }), "tiene sitio en el lomo: {:?}", e[0].destino);
        assert!(texto_capitulo_epub(&ruta, &e, 0, true).unwrap().contains("CUERPO_C1"));
    }

    #[test]
    fn limites_de_memoria_en_entidades_y_nodos() {
        // Presupuesto de salida: muchos '&' no amplifican sin freno.
        let s = sustituir_entidades_limitada(&"&".repeat(2_000), 120);
        assert!(s.len() <= 130, "acotado por el presupuesto: {}", s.len());
        assert!(s.starts_with("&amp;"));
        // Límite de nodos de roxmltree: 500.001 nodos ya no parsean.
        let xml = format!("<r>{}</r>", "<a/>".repeat(500_001));
        assert!(parse_xml(&xml).is_err(), "supera nodes_limit y devuelve Err");
    }

    #[test]
    fn indice_de_entrada_fuera_de_rango_no_paniquea() {
        let ruta = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/nav-span-antes-a.epub");
        assert!(texto_capitulo_epub(&ruta, &[], 0, true).is_err());
        assert!(texto_capitulo_epub(&ruta, &[], 5, false).is_err());
    }

    #[test]
    fn entrada_de_indice_antes_en_nav_que_en_lomo_copia_su_documento() {
        let opf = "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata/><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"p\" href=\"portada.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"i\" href=\"indice.xhtml\" media-type=\"application/xhtml+xml\"/></manifest><spine><itemref idref=\"p\"/><itemref idref=\"i\"/></spine></package>";
        let nav = "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><ol><li><a href=\"indice.xhtml\">Índice</a></li><li><a href=\"portada.xhtml\">Portada</a></li></ol></nav></body></html>";
        let ruta = crear_epub(
            "ncx-desordenado.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", opf),
                ("OEBPS/nav.xhtml", nav),
                ("OEBPS/indice.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Índice</h1><p>Uno Dos Tres, capítulos del libro.</p></body></html>"),
                ("OEBPS/portada.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Portada</h1><p>Solo título de portada.</p></body></html>"),
            ],
        );
        let e = entradas_epub(&ruta).unwrap();
        let t0 = texto_capitulo_epub(&ruta, &e, 0, true).unwrap();
        assert!(t0.contains("Uno Dos Tres") && !t0.contains("Solo título de portada."), "{t0}");
        let _ = std::fs::remove_file(&ruta);
    }

    #[test]
    fn segundo_en_spine_cero_sin_ancla_es_error() {
        let nav = "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><ol><li><a href=\"c1.xhtml\">Capítulo 1</a></li><li><a href=\"c1.xhtml\">Capítulo 2</a></li></ol></nav></body></html>";
        let ruta = crear_epub(
            "segundo-spine0.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", &opf_nav()),
                ("OEBPS/c1.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Uno</h1><p>Texto uno.</p><h1>Dos</h1><p>Texto dos.</p></body></html>"),
                ("OEBPS/nav.xhtml", nav),
            ],
        );
        let entradas = entradas_epub(&ruta).unwrap();
        let err = texto_capitulo_epub(&ruta, &entradas, 1, true).unwrap_err();
        assert!(err.contains("ancla que no existe"), "{err}");
        let _ = std::fs::remove_file(&ruta);
    }

    /// Sin ancla del capítulo siguiente en su documento no se corta en el
    /// primer encabezado que haya: error explícito, no copia con invasión.
    #[test]
    fn fin_sin_ancla_no_inventa_el_corte() {
        let opf = "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\"><metadata/><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"c1\" href=\"c1.xhtml\" media-type=\"application/xhtml+xml\"/><item id=\"c2\" href=\"c2.xhtml\" media-type=\"application/xhtml+xml\"/></manifest><spine><itemref idref=\"c1\"/><itemref idref=\"c2\"/></spine></package>";
        let nav = "<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><body><nav epub:type=\"toc\"><ol><li><a href=\"c1.xhtml\">Uno</a></li><li><a href=\"c2.xhtml#mitad\">Capítulo dos</a></li></ol></nav></body></html>";
        let ruta = crear_epub(
            "fin-sin-ancla.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", opf),
                ("OEBPS/nav.xhtml", nav),
                ("OEBPS/c1.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Uno</h1><p>Texto uno.</p></body></html>"),
                ("OEBPS/c2.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h2>Sección previa</h2><p>Texto previo.</p><h2>Sinónimo</h2><p>Texto dos.</p></body></html>"),
            ],
        );
        let entradas = entradas_epub(&ruta).unwrap();
        let err = texto_capitulo_epub(&ruta, &entradas, 0, true).unwrap_err();
        assert!(err.contains("c2.xhtml"), "{err}");
        let _ = std::fs::remove_file(&ruta);
    }

    /// CDATA se copia verbatim y una entidad desconocida se conserva literal
    /// en vez de borrarse.
    #[test]
    fn cdata_verbatim_y_entidad_desconocida_literal() {
        let ruta = crear_epub(
            "cdata.epub",
            &[
                ("META-INF/container.xml", CONTENEDOR),
                ("OEBPS/content.opf", &opf_nav()),
                ("OEBPS/c1.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>Capítulo 1</h1><p><![CDATA[A & B < C]]> y &forall; z</p></body></html>"),
                ("OEBPS/nav.xhtml", "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><nav><ol><li><a href=\"c1.xhtml\">Capítulo 1</a></li></ol></nav></body></html>"),
            ],
        );
        let entradas = entradas_epub(&ruta).unwrap();
        let t = texto_capitulo_epub(&ruta, &entradas, 0, true).unwrap();
        assert!(t.contains("A & B < C"), "{t}");
        assert!(t.contains("&forall;"), "{t}");
        let _ = std::fs::remove_file(&ruta);
    }
}

#[cfg(test)]
mod tests {
    use super::decodificar_bytes_xml;

    fn utf16(texto: &str, be: bool, bom: bool) -> Vec<u8> {
        let mut v = Vec::new();
        if bom {
            v.extend(if be { [0xFE, 0xFF] } else { [0xFF, 0xFE] });
        }
        for u in texto.encode_utf16() {
            v.extend(if be { u.to_be_bytes() } else { u.to_le_bytes() });
        }
        v
    }

    #[test]
    fn iso_8859_1_declarado_se_decodifica() {
        let mut datos = b"<?xml version=\"1.0\" encoding=\"iso-8859-1\"?><r>Cap".to_vec();
        datos.push(0xED); // «í» en latin-1: el byte a byte del caso B16.
        datos.extend_from_slice(b"tulo</r>");
        let texto = decodificar_bytes_xml(&datos);
        assert!(texto.contains("Capítulo"), "{texto}");
    }

    #[test]
    fn utf16_be_y_sin_bom_se_decodifican() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><p>Según la autora</p>";
        for (be, bom) in [(true, true), (false, true), (true, false), (false, false)] {
            let texto = decodificar_bytes_xml(&utf16(xml, be, bom));
            assert_eq!(texto.trim_start_matches('\u{feff}'), xml, "be={be} bom={bom}");
        }
    }

    #[test]
    fn windows_1251_declarado_decodifica_en_cirilico() {
        // «Привет» en windows-1251: mandarlo todo a cp1252 daba «Ïðèâåò».
        let mut datos = b"<?xml version=\"1.0\" encoding=\"windows-1251\"?><r>".to_vec();
        datos.extend_from_slice(&[0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]);
        datos.extend_from_slice(b"</r>");
        let texto = decodificar_bytes_xml(&datos);
        assert!(texto.contains("Привет"), "{texto}");
    }

    #[test]
    fn ruta_zip_absoluta_y_backslashes() {
        use super::{ruta_de_href, ruta_zip};
        assert_eq!(ruta_zip("OEBPS", "/OEBPS/c1.xhtml"), "OEBPS/c1.xhtml");
        assert_eq!(ruta_zip("OEBPS", "sub\\c1.xhtml"), "OEBPS/sub/c1.xhtml");
        assert_eq!(ruta_zip("OEBPS", "../c1.xhtml"), "c1.xhtml");
        assert_eq!(ruta_zip("OEBPS", "cap#1.xhtml"), "OEBPS/cap#1.xhtml");
        assert_eq!(ruta_de_href("OEBPS/nav", "../c1.xhtml#frag"), "OEBPS/c1.xhtml");
        assert_eq!(ruta_de_href("OEBPS", "cap%231.xhtml#s"), "OEBPS/cap#1.xhtml");
    }
}
