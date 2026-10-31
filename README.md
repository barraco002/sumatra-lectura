# Sumatra Lectura

[English](README.en.md)

Un tema de lectura para [SumatraPDF](https://www.sumatrapdfreader.org) 3.7, en claro y en noche, y una ventana de **Lecturas recientes** con tapas, avance y fechas. Para Windows 10 y 11.

![El primer capítulo del Quijote en Sumatra con el tema claro: página y fondo forman una sola superficie, los encabezados van en azul y el texto en Sitka](docs/capturas/sumatra-claro.png)

Los colores salen del color de acento de Windows con el sistema de color de Material 3, y cumplen el contraste de WCAG 2.2 AA en los dos esquemas. El código de Sumatra no se toca: el tema vive en su archivo de configuración, y la ventana es un programa aparte que lee el historial de Sumatra y el del visor de calibre. Todo queda en tu equipo.

## Qué trae

**Tema para Sumatra** (`tema_sumatra.py`)

- Dos temas, *Material claro* y *Material oscuro*. El botón **Noche** de la barra (o **Shift+I**) cambia de uno a otro y recolorea también las páginas.
- La página y el fondo son una sola superficie: no queda una hoja blanca flotando sobre gris.
- Los EPUB se leen en Sitka Text, con interlineado de 1,6, párrafos separados y sin justificar. Los encabezados van en Segoe UI y las citas llevan una barra lateral.
- Botón **Índice** (F12), historial con **Alt+H**, Lecturas recientes con **Alt+R**, y búsqueda de la palabra seleccionada en la RAE o en Wikipedia desde el menú contextual.
- Deja **Lecturas recientes** en el menú Inicio de Windows.
- Antes de cambiar nada guarda un respaldo de tu configuración; `--deshacer` lo restaura.

**Inicio con tapas enteras** (`inicio.py`)

- Sumatra abre en su pestaña Inicio con los libros recientes. Cada miniatura muestra la tapa completa sobre sus propios colores, en lugar del recorte de la primera página que hace Sumatra.
- Suma al Inicio los libros que leíste en el visor de calibre, cada uno en el lugar que le toca por fecha.

**Lecturas recientes** (`lecturas\`)

- Cada libro con su tapa, título, autor, barra de avance con porcentaje, página («de unas 286» cuando el total es estimado) y las fechas entre las que lo leíste.
- Busca por título o autor sin importar tildes ni mayúsculas, se maneja entera con el teclado y abre el libro en Sumatra donde lo dejaste.
- Puedes quitar un libro de la lista (con Deshacer); si lo vuelves a leer, regresa solo.
- Sigue el modo claro u oscuro de Windows, recuerda su tamaño y posición, y se actualiza sola cuando cierras un libro en Sumatra.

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

Sumatra relee su configuración al instante, sin cerrarlo. Un libro que ya estaba abierto toma la tipografía nueva cuando lo vuelves a abrir.

| Opción de `tema_sumatra.py` | Qué hace |
|---|---|
| `--oscuro` | empieza en el esquema oscuro. Sin esta opción, la primera vez se usa el modo de Windows y después se respeta el que elijas con Noche |
| `--deshacer` | restaura el último respaldo de la configuración y quita el acceso del menú Inicio |
| `--detalle` | imprime cada par de contraste verificado |
| `--forzar` | aplica el tema aunque Sumatra sea anterior a la 3.7 |

**La ventana** se abre desde el menú Inicio de Windows (*Lecturas recientes*) o con **Alt+R** en Sumatra mientras tienes un libro abierto. En el Inicio de Sumatra, Alt+R no hace nada, porque Sumatra solo lanza programas externos sobre un documento. La primera vez la ventana lee todos tus libros, lo que puede tardar unos segundos si son muchos; después reindexa en unos 30 ms. Si mueves la carpeta del kit, vuelve a aplicar el tema para que el acceso y Alt+R apunten al lugar nuevo.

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

`pruebas.py` corre 16 pruebas en una carpeta temporal, sin tocar tu configuración. calibre ejecuta Python con `-OO`, que elimina las sentencias `assert`, por eso las pruebas comprueban con `comprobar()`. `demo.py` regenera las capturas de la ventana con obras de dominio público.

## Variables de entorno

| Variable | Para qué |
|---|---|
| `SUMATRA_EXE` | ruta de `SumatraPDF.exe`, si no se encuentra sola |
| `SUMATRA_AJUSTES` | ruta de `SumatraPDF-settings.txt` |
| `CALIBRE_CONFIG` | carpeta de configuración de calibre |
| `CALIBRE_BIN` | carpeta con `pdfinfo.exe` y `pdftoppm.exe` |
| `CALIBRE_DEBUG` | ruta de `calibre-debug.exe`, para `abrir.vbs` |
| `LECTURAS_DATOS` | carpeta donde guardar `lecturas.json` y las tapas |
| `LECTURAS_ESQUEMA` | `claro` u `oscuro`, para forzar el esquema de la ventana |

## Privacidad

Nada sale de tu equipo. El índice, las tapas, el tamaño de la ventana y los respaldos se guardan dentro de esta carpeta (`lecturas\` y `respaldos\`), y `.gitignore` los deja fuera del repositorio. Las únicas conexiones son las que haces tú al buscar una palabra en la RAE o en Wikipedia.

## Licencia

MIT. SumatraPDF y calibre son proyectos independientes, con licencia GPLv3, que este kit solo configura y usa; no tiene relación con sus autores.
