//! Banco de extracción: `extraer <libro> <capítulo 1-based>` imprime los
//! caracteres y el tiempo de entradas+texto (sin selector ni portapapeles).
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ruta = PathBuf::from(&args[1]);
    let Some(capitulo) = args.get(2).and_then(|s| s.parse::<usize>().ok()).filter(|&n| n >= 1) else {
        eprintln!("uso: extraer <libro> <capítulo 1-based (>=1)>");
        std::process::exit(2);
    };
    let t0 = Instant::now();
    let entradas = sumatra_libra::extractores::entradas_de(&ruta).unwrap();
    let texto = sumatra_libra::extractores::texto_capitulo(
        &ruta,
        &entradas,
        capitulo - 1, // >= 1 garantizado arriba
        &sumatra_libra::extractores::OpcionesExtraccion::default(),
    )
    .unwrap();
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!("{} caracteres en {:.1} ms", texto.chars().count(), ms);
}
