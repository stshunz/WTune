# WTune 1.0.0 · Auditoría técnica de fuentes

21 de diciembre de 2026

## Entrega para GitHub

Publicar únicamente el contenido del directorio WTune del ZIP en un repositorio nuevo, incluidos los archivos ocultos. No incorporar el historial privado. La licencia GPL-3.0-only cubre las aportaciones originales de WTune. Conservar [NOTICE.md](../NOTICE.md), [los créditos](TERCEROS.md), los textos de licencia y las cabeceras de terceros. Esta revisión técnica no certifica derechos de autor ni sustituye una revisión jurídica.

El paquete incluye código, parches, recursos del reproductor y herramientas de compilación y prueba. Se han excluido el lanzador privado, los núcleos GME no utilizados de Gym, Vgm y Ym2612, el directorio de compilación y los ejecutables. Las 16 descargas externas están identificadas por URL y SHA-256 en [sources.lock](../engines/sources.lock). La primera compilación requiere conexión. Preservar el manifiesto y verificar de nuevo cualquier cambio.

## Cobertura comprobada

El registro contiene 202 extensiones de audio. Las pruebas sintéticas verifican que se genera señal en FUR, FTM, EFT, DNM, PSF2, MINIPSF2, SNSF, MINISNSF, INI, QPI, LST y XML sin configurar un decodificador externo. Las últimas cuatro corresponden a perfiles y listas compatibles, no a documentos arbitrarios. Los juegos pueden necesitar archivos auxiliares propios. No se ha comprobado la fidelidad de todos los temas de las 202 extensiones.

Desde la raíz de la copia Git, tras añadir los archivos al índice y con las dependencias del README instaladas, se pueden repetir los controles.

~~~bash
python3 tools/comprobar_fuentes.py
python3 tools/debian_sources.py
bash compilar.sh test
env -u WTUNE_DECODER -u WTUNE_FALLBACK python3 tools/tests/formats202.py dist/wtune
~~~

El comprobador de fuentes inspecciona las rutas del índice y los bytes del directorio de trabajo. También acepta la ruta del ZIP original. No detecta cualquier posible material de terceros. Comprueba el paquete exacto antes de publicarlo.

## AppImage de pruebas excluida

La imagen WTune-202-Pruebas-x86_64.AppImage con SHA-256
`61c5a1c409f3d4ba063fc3662406bb90b66ef140468992e13ec034f4e7eff926`
contiene el reproductor, nueve auxiliares y 34 bibliotecas. El [inventario](debian-sources.json) incluye libmd0, libbsd0 y libgme0. Las 33 bibliotecas sin modificar coinciden con sus paquetes. En SDL3 coincide el identificador ELF 206df046329b2a4dd1b9503423a897a659f33195 y la copia portátil tiene RUNPATH $ORIGIN. El runtime declara fedfad5 y su SHA-256 es
`617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46`.

Para comparar una copia del directorio de bibliotecas usa `python3 tools/debian_sources.py --lib RUTA`. La opción `--download DESTINO` intenta descargar y verificar los 100 ficheros de fuentes Debian inventariados. Las URL pueden cambiar o caducar. El inventario no contiene las fuentes completas.

### Pendiente antes de publicar binarios

- Conservar las fuentes correspondientes a la compilación exacta, incluidas las modificaciones, scripts y runtime, y facilitar su acceso según las licencias. Revisar la [sección 6 de GPLv3](https://www.gnu.org/licenses/gpl-3.0.html#section6). No adjuntar la AppImage de pruebas a la publicación de fuentes.
- Verificar la cadena de permisos del núcleo NEC de WSR y del YM2151 de mdxmini. Los avisos generales de los proyectos no resuelven por sí solos la atribución de cada fichero. Revisar las excepciones de Furnace, en particular las tablas QSound y YM2608 LLE, y el origen y regeneración de los datos Shinonome de PMD.
- Mantener separados wt-quattro (GPL-2.0-only) y wt-pmd (AGPL-3.0-only). Revisar de nuevo la integración si se cambia la comunicación por procesos o el enlace de los auxiliares. No agregar ROM, BIOS, música, perfiles de terceros ni skins comerciales sin autorización.
