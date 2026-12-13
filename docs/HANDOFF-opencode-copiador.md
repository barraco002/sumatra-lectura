Tarea: aplicar y probar en este PC la rama copiador-robusto-y-rapido de Sumatra Libra.

Repo: github.com/barraco002/sumatra-lectura (público). Carpeta local: D:\sumatra-lectura.
Rama a aplicar: copiador-robusto-y-rapido (commits 2afc30d y 4c5cf61, encima de 7f7bfc2 = libra-libros-pesados, PR #1 sin fusionar). main NO se toca.

ESTADO DEL PC (visto el 13-12): D:\sumatra-lectura está en libra-libros-pesados con ~30 archivos modificados SIN commitear (de la noche del 12-12, incluye borrar el copiador viejo de Python), más PLAN-SUMATRA.md y HANDOFF-COPIADOR.md. Esos cambios NO se pueden perder.

REGLAS: no hagas push a GitHub, no toques main, no borres nada fuera de código redundante del proyecto. No rompas temas, atajos ni la configuración visual. Compila y prueba después de cada paso. Si algo falla, para y explica en palabras sencillas (el dueño no programa).

1) RESPALDO (antes de tocar nada)
   cd D:\sumatra-lectura
   git status
   robocopy D:\sumatra-lectura D:\respaldos\sumatra-lectura-2026-12-13 /E /XD target /R:1 /W:1
   git switch -c respaldo-12-12
   git add -A
   git commit -m "WIP del 12-12 (respaldo antes de integrar copiador-robusto-y-rapido)"

2) INTEGRAR LA RAMA
   git fetch origin
   git switch -c integrar-copiador respaldo-12-12
   git merge origin/copiador-robusto-y-rapido
   Si hay conflictos (lo más probable en rust\src\extractores\epub.rs, html.rs, pdf.rs, mod.rs o rust\src\limpieza.rs): resuélvelos a mano conservando AMBAS cosas, lo del 12-12 y lo de la rama. Lo que trae la rama, por archivo:
   - extractores\epub.rs: sustituir_entidades en una pasada (&#38;, &#x3C;, & suelto como en «AT&T», entidades largas o desconocidas y caracteres de control ya no rompen el XML); texto_acotado; ancla_por_titulo prefiere el encabezado h1–h6 a un div envoltorio (antes la copia empezaba en el capítulo anterior). Tests: caracteres_especiales_no_rompen_el_capitulo, el_envoltorio_no_gana_al_encabezado.
   - extractores\html.rs: más entidades con nombre (shy, zwnj, zwj, thinsp, griegas, mayúsculas AMP/LT/GT/QUOT…).
   - limpieza.rs: limpiar_texto quita el carácter nulo (cortaba el portapapeles) y otros controles; unir_guiones entiende la marca de guion de PDFium (U+0002/U+FFFE: antes salía «mez» + salto + «claban»); marcas_a_guion; quitar_repetidos quita también números de página (línea de borde cuyo número avanza con la página en ≥3 páginas; un «Capítulo N» no se toca).
   - extractores\pdf.rs: páginas del medio con una sola llamada a PDFium (texto_de_pagina); marcas de guion; limpieza menor.
   - extractores\mod.rs: con_titulo ya no duplica el título cuando el PDF lo trae como primera línea pegada al cuerpo; tests nuevos.
   - tests\medir_epub_largo.rs: mediciones (#[ignore]).
   Si el 12-12 borró o movió alguno de estos archivos, aplica los cambios donde viva ahora ese código.

3) COMPILAR Y PROBAR
   cd D:\sumatra-lectura\rust
   .\compilar-msvc.ps1 test --release
   (los 2 tests de PDF necesitan pdfium.dll: copia el que está junto al exe instalado a rust\target\release\ o define SUMATRA_LIBRA_PDFIUM_DLL con su ruta)
   .\compilar-msvc.ps1 build --release
   .\compilar-msvc.ps1 test --release --test medir_epub_largo -- --ignored --nocapture
   cd D:\sumatra-lectura ; python pruebas\pruebas.py
   Todo debe pasar. En la nube pasaron 22/22 tests unitarios (PDF incluidos) y el crate entero compila para x86_64-pc-windows-msvc sin errores (18 avisos viejos de BOOL/Result sin usar, ninguno en archivos tocados).

4) MEDIR ANTES DE DESPLEGAR (con el exe viejo y con el nuevo)
   Elige 3 libros reales del historial de Sumatra: un EPUB largo, un EPUB de un solo archivo grande si hay, y un PDF largo con números de página.
   Con el banco: cd D:\sumatra-lectura\rust ; .\compilar-msvc.ps1 run --release --example extraer -- "RUTA\libro.epub" 5   (imprime caracteres y milisegundos; repite en la rama vieja respaldo-12-12 para comparar)
   Anota también la RAM y CPU de sumatra-libra.exe en el Administrador de tareas al copiar.

5) DESPLEGAR
   Averigua qué exe usa el sistema: schtasks /Query /TN "Sumatra Libra vigia" /V /FO LIST  (y/o los accesos del menú Inicio).
   Respalda ese exe en D:\sumatra-lectura\respaldos\libra\sumatra-libra-antes-2026-12-13.exe
   Cierra el daemon (Stop-Process -Name sumatra-libra) y copia rust\target\release\sumatra-libra.exe encima. Deja pdfium.dll donde estaba.
   Relanza con el acceso «Sumatra Libra» (o: sumatra-libra.exe lanzar) y corre: sumatra-libra.exe verificar

6) PRUEBA EN VIVO
   - Clic derecho en el índice de varios libros → «Copiar capítulo» y «Copiar solo esta sección». Pega en el Bloc de notas: empieza en su título, no en el capítulo anterior; no corta a la mitad.
   - Un EPUB con & o símbolos raros (AT&T, &#38;, guiones suaves).
   - PDF: la copia no trae números de página sueltos, ni cabeceras repetidas, ni palabras partidas «mez / claban», y el título no sale dos veces.
   - Copiar rango de páginas en un PDF y «Copiar índice completo».
   - Comprueba que temas, atajos (Ctrl+Alt…), icono de bandeja y el aviso de libros pesados siguen igual.

7) SI ALGO SALE MAL (revertir)
   Stop-Process -Name sumatra-libra ; copia de vuelta respaldos\libra\sumatra-libra-antes-2026-12-13.exe al sitio del exe ; relanza.
   Código: git switch respaldo-12-12 (ahí están intactos los cambios del 12-12). La rama integrar-copiador se puede borrar luego, si el dueño lo aprueba.

8) INFORME FINAL (en español, palabras sencillas, tuteando, nunca voseo): causa de cada fallo, comparativa antes/después (tiempo por capítulo, RAM, CPU), archivos tocados, pruebas corridas y qué falló. No hagas push; pregunta antes.
