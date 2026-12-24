# Sumatra Lectura

[Español](README.md)

A reading theme for [SumatraPDF](https://www.sumatrapdfreader.org) 3.7, in light and night versions, plus a **Recent reads** window with covers, progress and dates. For Windows 10 and 11. The interface text is in Spanish.

![The first chapter of Don Quixote in Sumatra with the light theme: page and background form one surface, headings in blue, body text in Sitka](docs/capturas/sumatra-claro.png)

The colors come from your Windows accent color through the Material 3 color system, and they meet WCAG 2.2 AA contrast in both schemes. Sumatra's code is untouched: the theme lives in its settings file, and the window is a separate program that reads Sumatra's history and calibre's viewer history. Everything stays on your computer.

## What's included

**Theme for Sumatra** (`tema_sumatra.py`)

- Two themes, *Material claro* (light) and *Material oscuro* (dark). The **Noche** toolbar button (or **Shift+I**) switches between them and recolors the pages too.
- Page and background are one surface, so there's no white sheet floating on gray.
- EPUBs render in Sitka Text. The **Letra** (type) button (**Ctrl+Shift+L**) opens a panel showing a paragraph from the book you're reading: pick the size on a scale of letter As (or with **Ctrl +** and **Ctrl −**), choose from fonts drawn in their own typeface, and set line spacing from the book's own up to 1.8. It applies to that book or to all of them.
- A **Página** (page) button (**Ctrl+Shift+P**): the other tab of the same panel, with a preview, to pick the page format (A4, A5, Letter, book, pocket…), its width, height and margins, for that book or for all of them. Each change shows at once and Sumatra keeps your reading position (`pagina.py`, run with calibre's Python).
- An **Índice** (contents) toolbar button (F12), history on **Alt+H**, Recent reads on **Alt+R**, and look-ups of the selected word in the RAE dictionary or Wikipedia from the context menu.
- Adds **Lecturas recientes** to the Windows Start menu, with its own icon.
- It backs up your settings before changing anything; `--deshacer` restores the backup.

**Home tab with whole covers** (`inicio.py`)

- Sumatra opens on its Home tab with your recent books. Each thumbnail shows the entire cover over its own colors, instead of Sumatra's crop of the first page.
- Books you read in calibre's viewer are added to the Home tab, each in date order.

**Recent reads** (`lecturas\`)

- Each book with its cover, title, author, a progress bar with percentage, the page ("de unas 286", *of about 286*, when the total is estimated) and the dates you read it between.
- Search by title or author, ignoring accents and case. It's fully usable from the keyboard and opens the book in Sumatra where you left off.
- You can remove a book from the list (with Undo); if you read it again, it comes back on its own.
- Follows Windows light or dark mode, remembers its size and position, and refreshes itself when you close a book in Sumatra.

**Sumatra Lectura, separate from your installed Sumatra** (`tema_sumatra.py -- --aparte`)

- A copy of your installed Sumatra, inside the kit's folder, with the theme in its own settings. Your usual SumatraPDF stays as it is.
- It has its own Start menu entry with its own icon, an open book in the theme color, so it can't be mistaken for SumatraPDF. The Recent reads icon is its companion: a list of covers with progress bars.
- It starts with the installed Sumatra's history and Home covers; from then on each keeps its own. Recent reads and Alt+R open books in Sumatra Lectura, unless you use Sumatra Libra: then they open there, with its history.
- When you update Sumatra, the Start menu entry brings the copy up to date the next time you open it.

**Books too big for Sumatra** (`sumatra-libra.exe`)

- Sumatra lays out a whole EPUB (or FB2, MOBI/AZW3) in memory before you can read it, so one with hundreds of MB of text leaves it "Not responding" and can run out of memory. No Sumatra setting avoids this.
- Before a book opens (Open with → Sumatra Libra, its shortcuts, Recent reads), its text is measured in milliseconds. If it's too big, a dialog offers a PDF of the same book from its folder (one with "indice" in the name first), the calibre viewer, or opening it anyway, with an option to stop asking for that book.
- If Sumatra hangs anyway (say, you opened the book from its own Home tab), after 20 seconds the background process offers to close it and open the alternative. The dialog counts the seconds and closes by itself if Sumatra responds again.
- `sumatra-libra.exe peso <book>` tells how much text a book has and whether Sumatra can take it; `verificar` lists the heavy books in your history.

Screenshots of every state are in the [Spanish README](README.md#qué-trae) and in [`docs/capturas`](docs/capturas).

## Requirements

- Windows 10 or 11.
- **SumatraPDF 3.7 or later.** Until 3.7 is released as stable, get it from the [pre-release builds](https://www.sumatrapdfreader.org/prerelease). With 3.6 the pages don't follow the theme.
- **calibre** for the window and the Home tab (tested with 9.16). The kit uses calibre's Python, Qt, `pdfinfo` and `pdftoppm`, so nothing else needs installing. The theme can also be applied with any Python 3.

## Install

```
git clone https://github.com/barraco002/sumatra-lectura.git
cd sumatra-lectura
calibre-debug -e tema_sumatra.py
calibre-debug -e inicio.py
```

`calibre-debug` ships with calibre. If it isn't on your PATH, use the full path: `"C:\Program Files\Calibre2\calibre-debug.exe"`.

If you'd rather leave your Sumatra alone, create **Sumatra Lectura** instead of the first step:

```
calibre-debug -e tema_sumatra.py -- --aparte
calibre-debug -e inicio.py
```

Sumatra reloads its settings immediately, without restarting. A book that was already open picks up the new typography when you reopen it.

Options go after `--`, because `calibre-debug` only passes the script what follows that marker: `calibre-debug -e tema_sumatra.py -- --oscuro`. With any other Python there's no need: `python tema_sumatra.py --oscuro`.

| `tema_sumatra.py` option | What it does |
|---|---|
| `--aparte` | create or refresh **Sumatra Lectura**, the separate copy. Once it exists, the theme is applied to it even without the option, and the installed Sumatra isn't touched |
| `--oscuro` | start in the dark scheme. Without it, the first run follows Windows and later runs keep whatever you chose with Noche |
| `--deshacer` | restore the latest settings backup and remove the Start menu entry. If Sumatra Lectura exists, it removes only that: its entry and its folder, which is kept in `respaldos\` with its history |
| `--detalle` | print every contrast pair it checks |
| `--forzar` | apply the theme even if Sumatra is older than 3.7 |

**The window** opens from the Windows Start menu (*Lecturas recientes*) or with **Alt+R** in Sumatra while a book is open. On Sumatra's Home tab Alt+R does nothing, because Sumatra only launches external programs on a document. If you have Sumatra Lectura, the window opens books there. The first run reads all your books, which can take a few seconds if there are many; after that it reindexes in about 30 ms. If you move the kit's folder, apply the theme again so the Start menu entries and Alt+R point to the new location.

| Key in the window | What it does |
|---|---|
| Type, or **Ctrl+F** | search by title or author |
| **↑ ↓** | move through the list |
| **Enter** | open the book in Sumatra (from the search box too) |
| **Ctrl+Enter** | show it in its folder |
| **Delete** | remove it from the list |
| **Ctrl+Z** | undo the last removal |
| **F5** | reread the history |
| **Shift+F10** or the Menu key | context menu for the selected book |
| **Esc** | clear the search; if it's empty, close |

## How it works

- **Color.** `tokens.py` takes a seed (the Windows accent) and builds tonal palettes that use CIELAB L\* lightness as tone, as Material 3 does. From those come the roles (`primary`, `surface`, `onSurface`, `surfaceContainer`…) for light and dark, and a check of 19 contrast pairs per scheme: 4.5:1 for text, 3:1 for borders and indicators. The tests repeat the check with eight seeds, from black to white.
- **Pages that follow the theme.** Sumatra 3.7 recolors pages with `DocumentColorsFollowTheme = smart` only while its page colors (`FixedPageUI`) stay at the default black on white, and the theme leaves them that way. That mode swaps black and white but keeps other colors, so headings use a middle tone that reads as large text (3:1 or more) in both schemes. Links take the theme's link color.
- **Progress.** For PDFs, Sumatra stores the page and the page count, so progress is exact. For EPUBs, 3.7 stores a position inside one of the book's documents (`bm:3:…`); the index weighs each document by its size in the zip and estimates the percentage and page numbers. From calibre's viewer it reads the last saved position.
- **Speed.** Metadata, cover and structure are computed once per version of each file and stored in `lecturas\lecturas.json`. The window appears in under a second, and the loading indicator only shows when something takes longer than 300 ms.
- **A copy, not a profile.** Sumatra recognizes its windows by the executable's path. Two profiles of the same program (`-appdata`) get mixed up: a book sent to one opens in the other's window. That's why Sumatra Lectura is a copy of the executable in portable mode, with its settings next to it, and opens its books in its own window. When it's created, its settings file keeps the original's timestamp: the index dates each page change by that time, so what you read before doesn't show up as read today.

## Accessibility and use

- WCAG 2.2 AA contrast checked in both schemes.
- Everything can be done from the keyboard, and the focus ring appears when you use it.
- Screen readers announce each row in full: title, author, progress and date.
- Animations last 150 to 400 ms and turn off when Windows animations are disabled.
- Follows the desktop usability guidance of ISO 9241 and ANSI/HFES 200. Every action has a shortcut, shown next to it in the menu. The window remembers its size and position. The title bar and menus are the Windows ones. And nothing is lost without a way back: settings are backed up, and removing a book can be undone.

Colors for the seed `#0078D7`, the default Windows blue:

| Element | Role | Light | Dark |
|---|---|---|---|
| Page and background | `surface` | `#f7f9ff` | `#111319` |
| Text | `onSurface` | `#1a1b21` (16.3:1) | `#e0e2ea` (14.4:1) |
| Toolbar | `surfaceContainer` | `#ebeef5` | `#1e1f25` |
| Active tab | `secondaryContainer` | `#d8e2ff` | `#3c475f` |
| Links | `primary` | `#005fad` (6.2:1) | `#adc6ff` (10.9:1) |

## Known issues in Sumatra 3.7

These come from the pre-release and can't be fixed from the settings:

- In the dark scheme, a 1 px light line remains on the right edge of each page: a pixel column Sumatra doesn't recolor.
- With reading progress turned on in the Home tab, EPUBs show the raw internal position (for example "45:13:58") instead of a percentage.

## Tests and screenshots

```
calibre-debug -e pruebas\pruebas.py
calibre-debug -e pruebas\demo.py
```

`pruebas.py` runs 31 tests in a temporary folder without touching your settings. calibre runs Python with `-OO`, which strips `assert` statements, so the tests check with `comprobar()`. `demo.py` regenerates the window screenshots using public-domain books. The chapter-copier tests (EPUB, PDF, HTML, text, selector and page ranges) live in Rust: `cargo test` in the `rust\` folder runs 123 tests.

## Environment variables

| Variable | Purpose |
|---|---|
| `SUMATRA_EXE` | path to the installed `SumatraPDF.exe`, if it isn't found automatically |
| `SUMATRA_AJUSTES` | path to `SumatraPDF-settings.txt` |
| `CALIBRE_CONFIG` | calibre's configuration folder |
| `CALIBRE_BIN` | folder with `pdfinfo.exe` and `pdftoppm.exe` |
| `CALIBRE_DEBUG` | path to `calibre-debug.exe`, for `abrir.vbs` |
| `LECTURAS_DATOS` | folder for `lecturas.json` and the covers |
| `LECTURAS_ESQUEMA` | `claro` or `oscuro`, to force the window's scheme |

## Privacy

Nothing leaves your computer. The index, covers, window size, icons and backups are stored inside this folder (`lecturas\`, `iconos\` and `respaldos\`), as is Sumatra Lectura with its settings and history (`sumatra\`), and `.gitignore` keeps them out of the repository. The only network requests are the ones you make by looking up a word in the RAE or Wikipedia.

## License

MIT. SumatraPDF and calibre are independent GPLv3 projects that this kit only configures and uses; it isn't affiliated with their authors.
