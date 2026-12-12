// El generador del icono vive en src/icono.rs (sin dependencias del crate).
include!("src/icono.rs");

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let ruta = std::path::Path::new(&manifest).join("assets").join("sumatra-libra.ico");
    if let Some(padre) = ruta.parent() {
        let _ = std::fs::create_dir_all(padre);
    }
    // El .ico bueno lo genera assets/generar_icono.py (Pillow, lienzo 1024 +
    // Lanczos) y se embebe tal cual. Solo si no existe (checkout limpio sin
    // Pillow) se genera aquí desde src/icono.rs, con la misma geometría.
    // SUMATRA_LIBRA_REGENERAR_ICO=1 fuerza el de Rust.
    let desde_python = ruta.is_file() && std::env::var_os("SUMATRA_LIBRA_REGENERAR_ICO").is_none();
    if !desde_python {
        let imagenes: Vec<(u32, Vec<u8>)> = TAMANOS
            .iter()
            .map(|&t| (t, icono_bytes(t, Paleta::Verde)))
            .collect();
        let datos = escribir_ico(&imagenes);
        if std::fs::read(&ruta).map(|a| a != datos).unwrap_or(true) {
            std::fs::write(&ruta, &datos).expect("no pude escribir el icono");
        }
    }
    println!("cargo:rerun-if-changed=src/icono.rs");
    println!("cargo:rerun-if-changed=assets/sumatra-libra.ico");

    let mut res = winres::WindowsResource::new();
    // En equipos con el SDK fuera de la ruta clásica (registro), se puede
    // apuntar con SUMATRA_LIBRA_RC_DIR a la carpeta bin\<sdkver>\x64 de rc.exe.
    if let Ok(rc_dir) = std::env::var("SUMATRA_LIBRA_RC_DIR") {
        if !rc_dir.is_empty() {
            res.set_toolkit_path(&rc_dir);
        }
    }
    // comctl32 v6: controles con el estilo actual de Windows (selector) y
    // TaskDialog (aviso de libros pesados). Sin cambiar el modo de PPP: el
    // gancho del índice trabaja con coordenadas de pantalla tal como están.
    res.set_manifest(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="SumatraLibra" version="1.0.0.0" processorArchitecture="*"/>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>"#,
    );
    res.set_icon(ruta.to_string_lossy().as_ref())
        .set("ProductName", "Sumatra Libra")
        .set("FileDescription", "Sumatra Libra — lectura y copia de capítulos para SumatraPDF")
        .set("CompanyName", "Sumatra Libra");
    if let Err(e) = res.compile() {
        panic!("winres no pudo embeber el icono: {e}");
    }
}
