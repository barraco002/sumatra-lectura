//! Anexo técnico: presets default/papel/noche con cirugía mínima.
//! `default` = perfil exacto capturado; papel/noche solo tocan
//! Theme + DocumentColorsFollowTheme (+ ergonomía solo con flags).

use sumatra_libra::temas::{self, OpcionesTema, TemaKind};

/// Serializa los tests que tocan `SUMATRA_LIBRA_TEMA_DEFAULT`: la variable
/// es del proceso y el harness corre los tests en paralelo.
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Perfil tipo el real del usuario (3.7): temas propios, FileStates, prefs.
const AJUSTES: &str = "# For documentation, see https://www.sumatrapdfreader.org/settings/settings3-7.html\n\nTheme = Material claro\nLastLightTheme = Material claro\nLastDarkTheme = Dark\nDocumentColorsFollowTheme = smart\nMainWindowBackground = #f7f9ff\nSelectionToolbar = false\nShowCaption = true\nFixedPageUI [\n\tTextColor = #000000\n\tBackgroundColor = #ffffff\n\tSelectionColor = #7bacff\n\tInvertColors = false\n\tHideScrollbars = true\n]\nEBookUI [\n\tFontName = Sitka Text\n\tFontSize = 12\n]\nThemes [\n\t[\n\t\tName = Material claro\n\t\tTextColor = #111111\n\t]\n\t[\n\t\tName = Material oscuro\n\t\tTextColor = #eeeeee\n\t]\n\t[\n\t\tName = Substack\n\t\tTextColor = #222222\n\t]\n]\nFileStates [\n\t[\n\t\tFilePath = C:\\libros\\uno.epub\n\t\tPageNo = bm:2:3:4\n\t\tPageCount = 0\n\t]\n]\nUiLanguage = es\n";

fn nombres_temas(t: &str) -> Vec<String> {
    temas::leer_lista(t, "Themes")
        .iter()
        .filter_map(|e| e.iter().find(|(k, _)| k == "Name").map(|(_, v)| v.clone()))
        .collect()
}

fn tiene_scrollbars_top(t: &str) -> bool {
    t.lines().any(|l| l.starts_with("Scrollbars ="))
}

fn tiene_scrollbars_en_bloque(t: &str) -> bool {
    t.lines().any(|l| l.starts_with("\tScrollbars ="))
}

#[test]
fn papel_solo_toca_theme_y_smart() {
    let t = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Papel, &OpcionesTema::default());
    assert!(t.contains("Theme = Light Warm"), "{t}");
    assert!(t.contains("DocumentColorsFollowTheme = smart"));
    // Nada más cambia: historial, temas, prefs y ergonomía intactos.
    assert!(t.contains("\t\tFilePath = C:\\libros\\uno.epub\n\t\tPageNo = bm:2:3:4"), "FileStates intacto");
    assert_eq!(nombres_temas(&t), nombres_temas(AJUSTES), "sin entradas nuevas en Themes");
    assert!(t.contains("SelectionToolbar = false"));
    assert!(t.contains("ShowCaption = true"));
    assert!(t.contains("\tSelectionColor = #7bacff"));
    assert!(!tiene_scrollbars_top(&t), "sin Scrollbars sin flag");
    assert!(!tiene_scrollbars_en_bloque(&t), "sin Scrollbars dentro de FixedPageUI");
    assert!(t.contains("\tFontName = Sitka Text"), "EBookUI intacto");
    assert!(t.contains("LastDarkTheme = Dark"), "LastDarkTheme no se toca");
}

#[test]
fn noche_usa_dark_nativo() {
    let t = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Noche, &OpcionesTema::default());
    assert!(t.contains("Theme = Dark"), "{t}");
    assert!(t.contains("DocumentColorsFollowTheme = smart"));
    assert_eq!(nombres_temas(&t), nombres_temas(AJUSTES));
    assert!(t.contains("\t\tFilePath = C:\\libros\\uno.epub"));
}

#[test]
fn default_restaura_snapshot_sin_revertir_filestates() {
    // Snapshot: el perfil original. Actual: papel aplicado + otro libro leído.
    let mut actual = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Papel, &OpcionesTema::default());
    actual = actual.replace("uno.epub", "dos.epub");
    let t = temas::aplicar_preset(&actual, AJUSTES, TemaKind::Default, &OpcionesTema::default());
    assert!(t.contains("Theme = Material claro"), "{t}");
    assert!(t.contains("dos.epub"), "el historial actual NO se revierte al snapshot");
    assert!(!t.contains("uno.epub"));
    assert!(t.contains("UiLanguage = es"));
}

#[test]
fn ergonomia_solo_con_flags() {
    let opts = OpcionesTema { scrollbars: Some("overlay".into()), seleccion: true };
    let t = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Papel, &opts);
    assert!(t.contains("\nScrollbars = overlay\n"), "{t}");
    assert!(!t.contains("\n\tScrollbars ="), "Scrollbars es top-level, no de FixedPageUI: {t}");
    assert!(t.contains("\tSelectionColor = #66A8C686"));

    // Papel sin flags: ergonomía intacta.
    let t2 = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Noche, &OpcionesTema::default());
    assert!(!tiene_scrollbars_top(&t2));
    assert!(!tiene_scrollbars_en_bloque(&t2));
    assert!(t2.contains("\tSelectionColor = #7bacff"));

    // Default sin flags tras ergonomía: restaura snapshot (sin Scrollbars, color previo).
    let t3 = temas::aplicar_preset(&t, AJUSTES, TemaKind::Default, &OpcionesTema::default());
    assert!(t3.contains("Theme = Material claro"));
    assert!(t3.contains("\tSelectionColor = #7bacff"));
    assert!(!tiene_scrollbars_top(&t3) && !tiene_scrollbars_en_bloque(&t3), "el snapshot no tenía Scrollbars: la línea se quita");
}

#[test]
fn ciclo_default_papel_noche_default() {
    assert_eq!(temas::clasificar(AJUSTES, AJUSTES), TemaKind::Default);
    assert_eq!(TemaKind::Default.siguiente(), TemaKind::Papel);
    let papel = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Papel, &OpcionesTema::default());
    assert_eq!(temas::clasificar(&papel, AJUSTES), TemaKind::Papel);
    assert_eq!(TemaKind::Papel.siguiente(), TemaKind::Noche);
    let noche = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Noche, &OpcionesTema::default());
    assert_eq!(temas::clasificar(&noche, AJUSTES), TemaKind::Noche);
    assert_eq!(TemaKind::Noche.siguiente(), TemaKind::Default);
    // Un tema ajeno del usuario cuenta como estado default para ciclar.
    let substack = AJUSTES.replace("Theme = Material claro", "Theme = Substack");
    assert_eq!(temas::clasificar(&substack, AJUSTES), TemaKind::Default);
}

#[test]
fn snapshot_y_escritura_atomica_en_temporal() {
    let _candado_env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("sumatra-libra-anexo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ruta = dir.join("SumatraPDF-settings.txt");
    let snapshot = dir.join("tema-default.txt");
    std::env::set_var("SUMATRA_LIBRA_TEMA_DEFAULT", &snapshot);
    std::fs::write(&ruta, AJUSTES).unwrap();

    // Primera captura: guarda el perfil actual tal cual.
    temas::capturar_default(&ruta).unwrap();
    assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), AJUSTES);

    // Aplicar papel no sobrescribe el snapshot.
    let aplicadas = temas::aplicar_en(&ruta, TemaKind::Papel, &OpcionesTema::default()).unwrap();
    assert_eq!(aplicadas, TemaKind::Papel);
    assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), AJUSTES);
    let crudo = std::fs::read(&ruta).unwrap();
    assert!(crudo.starts_with(&[0xEF, 0xBB, 0xBF]), "BOM como Sumatra");
    assert!(crudo.windows(2).any(|w| w == b"\r\n"), "CRLF como Sumatra");
    let leido = sumatra_libra::entorno::leer_ajustes(&ruta).unwrap();
    assert!(leido.contains("Theme = Light Warm"), "{leido}");
    assert!(leido.contains("\t\tFilePath = C:\\libros\\uno.epub"));

    // Ciclar: papel -> noche -> default (restaura Material claro).
    assert_eq!(temas::ciclar_en(&ruta, &OpcionesTema::default()).unwrap(), TemaKind::Noche);
    assert_eq!(temas::ciclar_en(&ruta, &OpcionesTema::default()).unwrap(), TemaKind::Default);
    let leido = sumatra_libra::entorno::leer_ajustes(&ruta).unwrap();
    assert!(leido.contains("Theme = Material claro"), "{leido}");
    assert!(!dir.read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".tmp")), "sin temporales huérfanos");

    // guardar-default (manual) SÍ recaptura sobre el snapshot, a diferencia
    // de la captura automática de aplicar/ciclar (probado arriba).
    std::fs::write(&snapshot, "snapshot viejo").unwrap();
    temas::capturar_default(&ruta).unwrap();
    assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), "snapshot viejo");
    let destino = temas::guardar_default(&ruta).unwrap();
    assert_eq!(destino, snapshot);
    assert_eq!(
        std::fs::read_to_string(&snapshot).unwrap(),
        std::fs::read_to_string(&ruta).unwrap(),
        "el snapshot queda como el ajustes actual"
    );
    std::env::remove_var("SUMATRA_LIBRA_TEMA_DEFAULT");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn overlay_ajusta_hide_scrollbars_y_default_lo_restaura() {
    // Con --scrollbars=overlay explícito, Scrollbars es top-level y HideScrollbars
    // pasa a false o las barras overlay nunca se mostrarían (el fixture trae true).
    let opts = OpcionesTema { scrollbars: Some("overlay".into()), seleccion: false };
    let t = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Papel, &opts);
    assert!(t.contains("\nScrollbars = overlay\n"), "{t}");
    assert!(!t.contains("\n\tScrollbars ="), "{t}");
    assert!(t.contains("\tHideScrollbars = false"), "{t}");

    // Sin flag: HideScrollbars intacto.
    let t2 = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Papel, &OpcionesTema::default());
    assert!(t2.contains("\tHideScrollbars = true"));
    assert!(!tiene_scrollbars_top(&t2) && !tiene_scrollbars_en_bloque(&t2));

    // Otro valor (--scrollbars=smart/windows) NO toca HideScrollbars.
    let opts_smart = OpcionesTema { scrollbars: Some("smart".into()), seleccion: false };
    let t3 = temas::aplicar_preset(AJUSTES, AJUSTES, TemaKind::Papel, &opts_smart);
    assert!(t3.contains("\nScrollbars = smart\n"));
    assert!(!tiene_scrollbars_en_bloque(&t3));
    assert!(t3.contains("\tHideScrollbars = true"));

    // Al volver a default sin flags: HideScrollbars vuelve al del snapshot.
    let t4 = temas::aplicar_preset(&t, AJUSTES, TemaKind::Default, &OpcionesTema::default());
    assert!(t4.contains("Theme = Material claro"));
    assert!(t4.contains("\tHideScrollbars = true"), "{t4}");
    assert!(!tiene_scrollbars_top(&t4) && !tiene_scrollbars_en_bloque(&t4));
}

#[test]
fn scrollbars_top_level_existente_se_actualiza_y_se_restaura_antes_de_no_reconocidas() {
    let con_scrollbars = format!(
        "Scrollbars = windows\n{AJUSTES}\n# Settings below are not recognized by the current version\n"
    );
    let opts = OpcionesTema { scrollbars: Some("overlay".into()), seleccion: false };
    let t = temas::aplicar_preset(&con_scrollbars, &con_scrollbars, TemaKind::Papel, &opts);
    assert!(t.contains("Scrollbars = overlay\n"), "{t}");
    assert!(!t.contains("Scrollbars = windows"), "{t}");
    assert!(!t.contains("\n\tScrollbars ="), "{t}");

    // Clave nueva insertada antes de la línea de no reconocidos.
    let sin_scrollbars = format!("{AJUSTES}\n# Settings below are not recognized by the current version\n");
    let t_nuevo = temas::aplicar_preset(&sin_scrollbars, &sin_scrollbars, TemaKind::Papel, &opts);
    let pos_scroll = t_nuevo.find("Scrollbars = overlay").expect("debe insertar Scrollbars");
    let pos_marca = t_nuevo.find("# Settings below are not recognized").unwrap();
    assert!(pos_scroll < pos_marca, "Scrollbars debe quedar antes del marcador de no reconocidos:\n{t_nuevo}");

    // Default restaura Scrollbars = windows del snapshot.
    let t_def = temas::aplicar_preset(&t, &con_scrollbars, TemaKind::Default, &OpcionesTema::default());
    assert!(t_def.contains("Scrollbars = windows\n"), "{t_def}");
}

#[test]
fn aplicar_el_mismo_tema_no_escribe_ni_toca_mtime() {
    let _candado_env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("sumatra-libra-anexo-sin-escritura-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ruta = dir.join("SumatraPDF-settings.txt");
    let snapshot = dir.join("tema-default.txt");
    std::env::set_var("SUMATRA_LIBRA_TEMA_DEFAULT", &snapshot);
    std::fs::write(&ruta, AJUSTES).unwrap();
    std::fs::write(&snapshot, AJUSTES).unwrap();

    // Papel aplicado: sí escribe.
    assert_eq!(temas::aplicar_en(&ruta, TemaKind::Papel, &OpcionesTema::default()).unwrap(), TemaKind::Papel);

    // Clavar el mtime en el pasado: si la segunda aplicación escribiera,
    // el mtime saltaría a ahora y se notaría sin depender de relojes.
    let pasado = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let f = std::fs::OpenOptions::new().write(true).open(&ruta).unwrap();
    f.set_times(std::fs::FileTimes::new().set_modified(pasado)).unwrap();
    drop(f);
    let mtime_fijado = std::fs::metadata(&ruta).unwrap().modified().unwrap();
    assert_eq!(mtime_fijado, pasado, "el mtime quedó clavado en el pasado");

    // Mismo tema otra vez: Ok(kind), pero sin escritura (mtime intacto).
    assert_eq!(temas::aplicar_en(&ruta, TemaKind::Papel, &OpcionesTema::default()).unwrap(), TemaKind::Papel);
    let leido = sumatra_libra::entorno::leer_ajustes(&ruta).unwrap();
    assert!(leido.contains("Theme = Light Warm"), "{leido}");
    assert_eq!(
        std::fs::metadata(&ruta).unwrap().modified().unwrap(),
        mtime_fijado,
        "aplicar el tema ya aplicado no debe escribir ni tocar el mtime"
    );

    // Un tema distinto sí escribe: el mtime se mueve desde el pasado.
    assert_eq!(temas::aplicar_en(&ruta, TemaKind::Noche, &OpcionesTema::default()).unwrap(), TemaKind::Noche);
    assert_ne!(
        std::fs::metadata(&ruta).unwrap().modified().unwrap(),
        mtime_fijado,
        "aplicar un tema distinto sí debe escribir"
    );
    let leido = sumatra_libra::entorno::leer_ajustes(&ruta).unwrap();
    assert!(leido.contains("Theme = Dark"), "{leido}");
    assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), AJUSTES, "snapshot intacto");

    std::env::remove_var("SUMATRA_LIBRA_TEMA_DEFAULT");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dos_aplicaciones_concurrentes_dejan_archivo_valido_sin_temporales() {
    let _candado_env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("sumatra-libra-anexo-concurrente-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ruta = dir.join("SumatraPDF-settings.txt");
    let snapshot = dir.join("tema-default.txt");
    std::env::set_var("SUMATRA_LIBRA_TEMA_DEFAULT", &snapshot);
    std::fs::write(&ruta, AJUSTES).unwrap();
    std::fs::write(&snapshot, AJUSTES).unwrap();

    // Dos aplicaciones a la vez (barrera = salida simultánea): ambas deben
    // terminar bien, el archivo final es válido (un tema u otro: gana el
    // último) y conserva FileStates; el snapshot no se toca.
    let barrera = std::sync::Barrier::new(2);
    let resultados: Vec<Result<TemaKind, String>> = std::thread::scope(|s| {
        let a = s.spawn(|| {
            barrera.wait();
            temas::aplicar_en(&ruta, TemaKind::Papel, &OpcionesTema::default())
        });
        let b = s.spawn(|| {
            barrera.wait();
            temas::aplicar_en(&ruta, TemaKind::Noche, &OpcionesTema::default())
        });
        vec![a.join().unwrap(), b.join().unwrap()]
    });
    assert!(resultados.iter().all(Result::is_ok), "ambas aplicaciones deben salir bien: {resultados:?}");

    let leido = sumatra_libra::entorno::leer_ajustes(&ruta).unwrap();
    assert!(leido.contains("\t\tFilePath = C:\\libros\\uno.epub"), "FileStates conservado: {leido}");
    assert!(
        leido.contains("Theme = Light Warm") || leido.contains("Theme = Dark"),
        "un tema válido al final: {leido}"
    );
    assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), AJUSTES, "snapshot intacto");
    assert!(
        !dir.read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".tmp")),
        "sin temporales huérfanos"
    );
    std::env::remove_var("SUMATRA_LIBRA_TEMA_DEFAULT");
    let _ = std::fs::remove_dir_all(&dir);
}

