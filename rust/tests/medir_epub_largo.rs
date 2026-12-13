//! Medición del copiador EPUB con libros largos sintéticos (no corre por defecto):
//!   cargo test --release --test medir_epub_largo -- --ignored --nocapture
//! Referencia (13-12-2026, máquina de pruebas): un capítulo de un XHTML único
//! de 22 MB tardaba ~5,6 s antes de acotar la búsqueda por título y ~0,13 s después.
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;
use sumatra_libra::extractores::{self, OpcionesExtraccion};

const CONTENEDOR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>";

fn crear(nombre: &str, archivos: &[(String, String)]) -> PathBuf {
    let ruta = std::env::temp_dir().join(format!("repro-{nombre}-{}.epub", std::process::id()));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&ruta).unwrap());
    let op = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("META-INF/container.xml", op).unwrap();
    z.write_all(CONTENEDOR.as_bytes()).unwrap();
    for (n, c) in archivos {
        z.start_file(n.as_str(), op).unwrap();
        z.write_all(c.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    ruta
}

/// Libro de n capítulos, uno por archivo, con NCX. `cuerpo(i)` da el XHTML del capítulo.
fn libro(nombre: &str, n: usize, cuerpo: impl Fn(usize) -> String) -> PathBuf {
    let mut man = String::from("<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>");
    let mut spine = String::new();
    let mut nav = String::new();
    let mut archivos = Vec::new();
    for i in 0..n {
        man += &format!("<item id=\"c{i}\" href=\"c{i}.xhtml\" media-type=\"application/xhtml+xml\"/>");
        spine += &format!("<itemref idref=\"c{i}\"/>");
        nav += &format!("<navPoint id=\"n{i}\"><navLabel><text>Capítulo {i}</text></navLabel><content src=\"c{i}.xhtml\"/></navPoint>");
        archivos.push((format!("OEBPS/c{i}.xhtml"), cuerpo(i)));
    }
    archivos.push(("OEBPS/content.opf".into(), format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"2.0\"><metadata/><manifest>{man}</manifest><spine toc=\"ncx\">{spine}</spine></package>")));
    archivos.push(("OEBPS/toc.ncx".into(), format!("<?xml version='1.0' encoding='UTF-8'?><ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\"><head/><docTitle><text>P</text></docTitle><navMap>{nav}</navMap></ncx>")));
    crear(nombre, &archivos)
}

fn xhtml(titulo: &str, cuerpo: &str) -> String {
    format!("<?xml version='1.0' encoding='utf-8'?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{titulo}</title></head><body><h1>{titulo}</h1>{cuerpo}</body></html>")
}

/// Medición: libro largo (800 capítulos de ~40 KB de texto) y uno de un solo archivo enorme.
#[test]
#[ignore]
fn medir_libro_largo() {
    let parrafo = "<p>En un lugar de la Mancha, de cuyo nombre no quiero acordarme, no ha mucho tiempo que vivía un hidalgo de los de lanza en astillero &mdash; adarga antigua, rocín flaco y galgo corredor.</p>";
    let r = libro("largo", 800, |i| xhtml(&format!("Capítulo {i}"), &parrafo.repeat(200)));
    let tam = std::fs::metadata(&r).unwrap().len();
    let mut tiempos = Vec::new();
    for _ in 0..5 {
        let t0 = Instant::now();
        let e = extractores::entradas_de(&r).unwrap();
        let t_ind = t0.elapsed();
        let t1 = Instant::now();
        let txt = extractores::texto_capitulo(&r, &e, 400, &OpcionesExtraccion::default()).unwrap();
        tiempos.push((t_ind, t1.elapsed(), txt.len()));
    }
    println!("LARGO zip={} KB", tam / 1024);
    for (a, b, n) in &tiempos { println!("  indice {:?}  capitulo {:?}  ({} bytes)", a, b, n); }

    // Un solo XHTML de ~25 MB con 300 secciones dentro de un <div> envoltorio;
    // el índice apunta a anclas que no existen (fuerza la búsqueda por título).
    let mut cuerpo = String::from("<?xml version='1.0' encoding='utf-8'?><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title></head><body><div><div>");
    let mut nav = String::new();
    for i in 0..300 {
        cuerpo += &format!("<h2>Sección número {i} del tomo</h2>");
        cuerpo += &parrafo.repeat(400);
        nav += &format!("<navPoint id=\"n{i}\"><navLabel><text>Sección {i} tomo</text></navLabel><content src=\"a.xhtml#falta{i}\"/></navPoint>");
    }
    cuerpo += "</div></div></body></html>";
    let opf = "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"2.0\"><metadata/><manifest><item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/><item id=\"a\" href=\"a.xhtml\" media-type=\"application/xhtml+xml\"/></manifest><spine toc=\"ncx\"><itemref idref=\"a\"/></spine></package>".to_string();
    let ncx = format!("<?xml version='1.0'?><ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\"><head/><docTitle><text>P</text></docTitle><navMap>{nav}</navMap></ncx>");
    println!("UNO-SOLO xhtml={} MB", cuerpo.len() / (1024 * 1024));
    let r2 = crear("unosolo", &[("OEBPS/content.opf".into(), opf), ("OEBPS/toc.ncx".into(), ncx), ("OEBPS/a.xhtml".into(), cuerpo)]);
    for _ in 0..3 {
        let t0 = Instant::now();
        let e = extractores::entradas_de(&r2).unwrap();
        let t_ind = t0.elapsed();
        let t1 = Instant::now();
        let res = extractores::texto_capitulo(&r2, &e, 150, &OpcionesExtraccion::default());
        println!("  indice {:?}  capitulo {:?}  ({})", t_ind, t1.elapsed(), match &res { Ok(t) => format!("{} bytes, empieza «{}»", t.len(), t.chars().take(40).collect::<String>()), Err(e) => e.clone() });
    }
}

#[test]
#[ignore]
fn medir_libro_entero() {
    let parrafo = "<p>En un lugar de la Mancha, de cuyo nombre no quiero acordarme, no ha mucho tiempo que vivía un hidalgo &mdash; adarga antigua.</p>";
    let r = libro("entero", 800, |i| xhtml(&format!("Capítulo {i}"), &parrafo.repeat(200)));
    let mut e = extractores::entradas_de(&r).unwrap();
    for x in e.iter_mut().skip(1) { x.nivel = 1; }
    for _ in 0..3 {
        let t = Instant::now();
        let s = extractores::texto_capitulo(&r, &e, 0, &OpcionesExtraccion::default()).unwrap();
        println!("libro entero: {} MB en {:?}", s.len() / (1024*1024), t.elapsed());
    }
}
