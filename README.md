# Sumatra Lectura

[English](README.en.md)

Un tema de lectura para [SumatraPDF](https://www.sumatrapdfreader.org) 3.7, en claro y en noche, y una ventana de **Lecturas recientes** con tapas, avance y fechas. Para Windows 10 y 11.

![El primer capítulo del Quijote en Sumatra con el tema claro: página y fondo forman una sola superficie, los encabezados van en azul y el texto en Sitka](docs/capturas/sumatra-claro.png)

Los colores salen del color de acento de Windows con el sistema de color de Material 3, y cumplen el contraste de WCAG 2.2 AA en los dos esquemas. El código de Sumatra no se toca: el tema vive en su archivo de configuración, y la ventana es un programa aparte que lee el historial de Sumatra y el del visor de calibre. Todo queda en tu equipo.

## Qué trae

**Tema para Sumatra** (`tema_sumatra.py`)

- Dos temas, *Material claro* y *Material oscuro*. El botón **Noche** de la barra (o **Shift+I**) cambia de uno a otro y recolorea también las páginas.
- La página y el fondo son una sola superficie: no queda una hoja blanca flotando sobre gris.
- Los EPUB se leen en Sitka Text. El botón **Letra** (**Ctrl+Shift+L**) abre un panel con un párrafo del libro que estás leyendo: el tamaño se elige en una escala de letras A (o con **Ctrl +** y **Ctrl −**), cada fuente aparece escrita en su propia letra, y el interlineado va de «Del libro» a 1,8. Vale para ese libro o para todos.
- Botón **Página** (**Ctrl+Shift+P**): la otra pestaña del mismo panel, con vista previa, para elegir el formato de la hoja (A4, A5, Carta, Libro, Bolsillo…), su ancho, su alto y los márgenes, de ese libro o de todos. Cada cambio se ve al momento y Sumatra conserva la página en la que ibas (`pagina.py`, con el Python de calibre).
- Botón **Índice** (F12), historial con **Alt+H**, Lecturas recientes con **Alt+R**, y búsqueda de la palabra seleccionada en la RAE o en Wikipedia desde el menú contextual.
- Deja **Lecturas recientes** en el menú Inicio de Windows, con su propio ícono.
- Antes de cambiar nada guarda un respaldo de tu configuración; `--deshacer` lo restaura.

**Inicio con tapas enteras** (`inicio.py`)

- Sumatra abre en su pestaña Inicio con los libros recientes. Cada miniatura muestra la tapa completa sobre sus propios colores, en lugar del recorte de la primera página que hace Sumatra.
- Suma al Inicio los libros que leíste en el visor de calibre, cada uno en el lugar que le toca por fecha.

**Lecturas recientes** (`lecturas\`)

- Cada libro con su tapa, título, autor, barra de avance con porcentaje, página («de unas 286» cuando el total es estimado) y las fechas entre las que lo leíste.
- Busca por título o autor sin importar tildes ni mayúsculas, se maneja entera con el teclado y abre el libro en Sumatra donde lo dejaste.
- Puedes quitar un libro de la lista (con Deshacer); si lo vuelves a leer, regresa solo.
- Sigue el modo claro u oscuro de Windows, recuerda su tamaño y posición, y se actualiza sola cuando cierras un libro en Sumatra.

**Sumatra Lectura, aparte del instalado** (`tema_sumatra.py -- --aparte`)

- Una copia del Sumatra instalado, dentro de la carpeta del kit, con el tema en su propia configuración. Tu SumatraPDF de siempre queda como está.
- Tiene su acceso en el menú Inicio con un ícono propio, un libro abierto en el color del tema, para no confundirla con SumatraPDF. El de Lecturas recientes es su pareja: una lista con tapas y avance.
- Empieza con el historial y las tapas del Sumatra instalado; desde ahí cada uno guarda lo suyo. Lecturas recientes y Alt+R abren los libros en Sumatra Lectura, salvo que uses Sumatra Libra: entonces se abren ahí, con su historial.
- Cuando actualizas Sumatra, el acceso pone al día la copia la próxima vez que la abres.

**Copiar capítulo al portapapeles** (`sumatra-libra.exe`)

- Con un libro abierto en Sumatra (EPUB, PDF, Markdown, texto o HTML), **clic derecho sobre un capítulo en el índice** (menú del demonio) copia su texto entero al portapapeles, listo para pegar en Obsidian o Word. Con **Ctrl+Alt+C** se abre el índice en una ventanita para buscarlo por nombre (sin tildes vale).
- Elige un capítulo con secciones y las incluye; elige una sección y para antes del capítulo siguiente. En PDF empieza en el título, no en el borde de la página.
- Con **Ctrl+Alt+T** copias solo la lista de títulos.
- Desde la consola: `sumatra-libra.exe copiar-capitulo [libro] [capitulo]` elige un capítulo y lo copia (con el número 1-based según el índice copia ese capítulo sin ventana); sin `libro` usa el libro abierto en Sumatra. `sumatra-libra.exe copiar-indice` copia solo los títulos del índice.
- Detecta solo el libro que tienes en pantalla, aunque tengas varias ventanas de Sumatra abiertas, y funciona igual con la copia aparte y con el Sumatra instalado.
- Un asistente (`sumatra-libra.exe daemon`) escucha Ctrl+Alt+C/T/D solo mientras Sumatra está al frente. Arranca al abrir un libro con Sumatra Libra y se cierra solo unos segundos después de cerrar la última ventana: sin libros abiertos no queda ningún proceso ni icono en la bandeja. Con `daemon --residente` se queda fijo hasta que pulses «Salir». Si algún día no responde, el acceso «Copiar capítulo» del escritorio lo abre a mano.
- La ventanita de Ctrl+Alt+C muestra los niveles del índice con sangría, cuenta los resultados del filtro («12 de 1.935»), se puede agrandar y acepta doble clic.

**Libros demasiado grandes para Sumatra** (`sumatra-libra.exe`)

- Sumatra maqueta un EPUB (y un FB2 o MOBI/AZW3) entero en memoria antes de dejarte leer: uno de cientos de MB lo deja «No responde» y puede agotar la memoria. Ningún ajuste de Sumatra lo evita.
- Antes de abrir un libro (Abrir con → Sumatra Libra, sus accesos, Lecturas recientes) se mide su texto en milisegundos. Si es demasiado grande, un aviso ofrece el PDF del mismo libro que haya en su carpeta (primero uno con «indice» en el nombre), el visor de calibre o abrirlo igual, con la opción de no volver a preguntar por ese libro.
- Si Sumatra se cuelga igual (por ejemplo, abriste el libro desde su propio Inicio), a los 20 segundos el proceso en segundo plano ofrece cerrarlo y abrir la alternativa. El aviso cuenta los segundos y se cierra solo si Sumatra vuelve a responder.
- `sumatra-libra.exe peso <libro>` dice cuánto texto tiene y si Sumatra lo aguantaría; `verificar` lista los libros pesados de tu historial.

| Noche | Inicio |
|---|---|
| ![El mismo capítulo con el tema oscuro](docs/capturas/sumatra-noche.png) | ![El Inicio de Sumatra con cinco tapas completas](docs/capturas/sumatra-inicio.png) |

| Lecturas recientes, claro | Lecturas recientes, oscuro |
|---|---|
| ![Lista de cinco libros con tapa, autor, barra de avance, páginas y fechas](docs/capturas/lecturas-claro.png) | ![La misma lista en el esquema oscuro](docs/capturas/lecturas-oscuro.png) |

| Búsqueda | Sin resultados |
|---|---|
| ![La búsqueda «miguel» deja dos libros](docs/capturas/lecturas-busqueda.png) | ![Mensaje «Sin resultados» con el botón «Borrar la búsqueda»](docs/capturas/lecturas-sin-resultados.png) |

| Lista vacía | Quitar con deshacer |
|---|---|
| ![Mensaje «Aún no hay lecturas»](docs/capturas/lecturas-vacia.png) | ![Aviso «Quitaste Niebla de la lista» con el botón Deshacer](docs/capturas/lecturas-aviso.png) |

## Requisitos

- Windows 10 u 11.
- **SumatraPDF 3.7 o posterior.** Mientras la 3.7 no salga como estable, está en las [versiones preliminares](https://www.sumatrapdfreader.org/prerelease). Con la 3.6 las páginas no siguen al tema.
- **calibre** para la ventana y el Inicio (probado con la 9.16). Se usan su Python, su Qt y sus `pdfinfo` y `pdftoppm`; no hace falta instalar nada más. El tema se puede aplicar también con cualquier Python 3.

## Instalar

```
git clone https://github.com/barraco002/sumatra-lectura.git
cd sumatra-lectura
calibre-debug -e tema_sumatra.py
calibre-debug -e inicio.py
```

`calibre-debug` viene con calibre. Si no está en el PATH, usa la ruta completa: `"C:\Program Files\Calibre2\calibre-debug.exe"`.

Si prefieres no tocar tu Sumatra, crea **Sumatra Lectura** en lugar del primer paso:

```
calibre-debug -e tema_sumatra.py -- --aparte
calibre-debug -e inicio.py
```

Sumatra relee su configuración al instante, sin cerrarlo. Un libro que ya estaba abierto toma la tipografía nueva cuando lo vuelves a abrir.

Las opciones van después de `--`, porque `calibre-debug` solo le pasa al script lo que sigue a esa marca: `calibre-debug -e tema_sumatra.py -- --oscuro`. Con otro Python no hace falta: `python tema_sumatra.py --oscuro`.

| Opción de `tema_sumatra.py` | Qué hace |
|---|---|
| `--aparte` | crea o pone al día **Sumatra Lectura**, la copia aparte. Si ya existe, el tema se le aplica a ella aunque no pongas la opción, y el Sumatra instalado no se toca |
| `--oscuro` | empieza en el esquema oscuro. Sin esta opción, la primera vez se usa el modo de Windows y después se respeta el que elijas con Noche |
| `--deshacer` | restaura el último respaldo de la configuración y quita el acceso del menú Inicio. Si existe Sumatra Lectura, quita solo eso: su acceso y su carpeta, que queda en `respaldos\` con su historial |
| `--detalle` | imprime cada par de contraste verificado |
| `--forzar` | aplica el tema aunque Sumatra sea anterior a la 3.7 |

**La ventana** se abre desde el menú Inicio de Windows (*Lecturas recientes*) o con **Alt+R** en Sumatra mientras tienes un libro abierto. En el Inicio de Sumatra, Alt+R no hace nada, porque Sumatra solo lanza programas externos sobre un documento. Si tienes Sumatra Lectura, la ventana abre los libros en ella. La primera vez la ventana lee todos tus libros, lo que puede tardar unos segundos si son muchos; después reindexa en unos 30 ms. Si mueves la carpeta del kit, vuelve a aplicar el tema para que los accesos y Alt+R apunten al lugar nuevo.

| Tecla en la ventana | Qué hace |
|---|---|
| Escribir, o **Ctrl+F** | buscar por título o autor |
| **↑ ↓** | moverse por la lista |
| **Entrar** | abrir el libro en Sumatra (también desde el buscador) |
| **Ctrl+Entrar** | mostrarlo en su carpeta |
| **Supr** | quitarlo de la lista |
| **Ctrl+Z** | deshacer lo último que quitaste |
| **F5** | volver a leer el historial |
| **Mayús+F10** o tecla de menú | menú del libro elegido |
| **Esc** | borrar la búsqueda; si está vacía, cerrar |

## Cómo funciona

- **Color.** `tokens.py` toma una semilla, el acento de Windows, y arma paletas tonales con la luminosidad L\* de CIELAB como tono, igual que Material 3. De ahí salen los roles (`primary`, `surface`, `onSurface`, `surfaceContainer`…) para claro y oscuro, y la verificación de 19 pares de contraste por esquema: 4,5:1 para texto y 3:1 para bordes e indicadores. Las pruebas la repiten con ocho semillas, del negro al blanco.
- **Páginas que siguen al tema.** Sumatra 3.7 recolorea las páginas con `DocumentColorsFollowTheme = smart` solo si sus colores de página (`FixedPageUI`) quedan en negro sobre blanco de fábrica, y el tema los deja así. En ese modo se invierten el blanco y el negro pero no los demás colores, por eso los encabezados usan un tono intermedio que se lee en los dos esquemas como texto grande (3:1 o más). Los enlaces toman el color de enlace del tema.
- **Avance.** En los PDF, Sumatra guarda la página y el total, así que el avance es exacto. En los EPUB, la 3.7 guarda una posición dentro de uno de los documentos del libro (`bm:3:…`); el índice pesa cada documento por su tamaño dentro del zip y estima el porcentaje y las páginas. Del visor de calibre se lee la última posición guardada.
- **Rapidez.** Metadatos, tapa y estructura se calculan una vez por versión de cada archivo y se guardan en `lecturas\lecturas.json`. La ventana aparece en menos de un segundo, y el indicador de carga solo se muestra si algo tarda más de 300 ms.
- **Una copia, no un perfil.** Sumatra reconoce sus ventanas por la ruta del ejecutable. Dos perfiles del mismo programa (`-appdata`) se mezclan: un libro enviado a uno se abre en la ventana del otro. Por eso Sumatra Lectura es una copia del ejecutable en modo portátil, con su configuración al lado, y abre sus libros en su propia ventana. Al crearla, su configuración conserva la hora de la original: el índice fecha cada cambio de página con esa hora, y así lo que leíste antes no aparece como leído hoy.

## Accesibilidad y uso

- Contraste WCAG 2.2 AA verificado en ambos esquemas.
- Todo se puede hacer con el teclado, y el anillo de foco aparece al usarlo.
- Los lectores de pantalla anuncian cada fila entera: título, autor, avance y fecha.
- Las animaciones duran entre 150 y 400 ms y se apagan si Windows tiene desactivadas las animaciones.
- Sigue las pautas de uso de escritorio de ISO 9241 y ANSI/HFES 200. Cada acción tiene su atajo, que aparece junto a ella en el menú. La ventana recuerda su tamaño y posición. La barra de título y los menús son los de Windows. Y nada se pierde sin vuelta atrás: la configuración tiene respaldo y quitar un libro se puede deshacer.

Colores con la semilla `#0078D7`, el azul de Windows por defecto:

| Elemento | Rol | Claro | Oscuro |
|---|---|---|---|
| Página y fondo | `surface` | `#f7f9ff` | `#111319` |
| Texto | `onSurface` | `#1a1b21` (16,3:1) | `#e0e2ea` (14,4:1) |
| Barra de herramientas | `surfaceContainer` | `#ebeef5` | `#1e1f25` |
| Pestaña activa | `secondaryContainer` | `#d8e2ff` | `#3c475f` |
| Enlaces | `primary` | `#005fad` (6,2:1) | `#adc6ff` (10,9:1) |

## Defectos conocidos de Sumatra 3.7

Son de la versión preliminar y no se corrigen desde la configuración:

- En el esquema oscuro queda una línea clara de 1 px en el borde derecho de cada página, una columna que Sumatra no recolorea.
- Con el avance activado en el Inicio, debajo de los EPUB aparece la posición interna en bruto (por ejemplo «45:13:58») en vez de un porcentaje.

## Pruebas y capturas

```
calibre-debug -e pruebas\pruebas.py
calibre-debug -e pruebas\demo.py
```

`pruebas.py` corre 31 pruebas en una carpeta temporal, sin tocar tu configuración. calibre ejecuta Python con `-OO`, que elimina las sentencias `assert`, por eso las pruebas comprueban con `comprobar()`. `demo.py` regenera las capturas de la ventana con obras de dominio público. Las pruebas del copiador de capítulos (EPUB, PDF, HTML, texto, selector y rangos de páginas) viven en Rust: `cargo test` en la carpeta `rust\` corre 123 pruebas.

## Variables de entorno

| Variable | Para qué |
|---|---|
| `SUMATRA_EXE` | ruta del `SumatraPDF.exe` instalado, si no se encuentra solo |
| `SUMATRA_AJUSTES` | ruta de `SumatraPDF-settings.txt` |
| `CALIBRE_CONFIG` | carpeta de configuración de calibre |
| `CALIBRE_BIN` | carpeta con `pdfinfo.exe` y `pdftoppm.exe` |
| `CALIBRE_DEBUG` | ruta de `calibre-debug.exe`, para `abrir.vbs` |
| `LECTURAS_DATOS` | carpeta donde guardar `lecturas.json` y las tapas |
| `LECTURAS_ESQUEMA` | `claro` u `oscuro`, para forzar el esquema de la ventana |
| `SUMATRA_LIBRA_EXE` | ruta de `sumatra-libra.exe`, si no está junto al kit (Lecturas recientes lo consulta antes de abrir) |
| `CALIBRE_VIEWER` | ruta de `ebook-viewer.exe`, la alternativa para EPUB demasiado grandes |

## Privacidad

Nada sale de tu equipo. El índice, las tapas, el tamaño de la ventana, los íconos y los respaldos se guardan dentro de esta carpeta (`lecturas\`, `iconos\` y `respaldos\`), igual que Sumatra Lectura con su configuración e historial (`sumatra\`), y `.gitignore` los deja fuera del repositorio. Las únicas conexiones son las que haces tú al buscar una palabra en la RAE o en Wikipedia.

## Licencia

MIT. SumatraPDF y calibre son proyectos independientes, con licencia GPLv3, que este kit solo configura y usa; no tiene relación con sus autores.
