# WTune 0.2.0-beta.2 · Arcade y PlayStation 2

Esta compilación de pruebas conserva el arranque en ventana y la carpeta de configuración junto al AppImage. Guárdala en una carpeta nueva con permiso de escritura. Puedes arrastrar carpetas desde Dolphin. Para usar tu configuración anterior copia el contenido de tu carpeta .home a la nueva con el reproductor cerrado.

## Qué probar

1. **Arcade.** Abre un VGM y su VGZ. Comprueba melodía, percusión, canales estéreo y sincronía al final. Las pistas que requieren el motor adicional muestran libvgm en la ficha. Para los casos con bucle este motor utiliza dos pasadas por la sección repetida.
2. **PS2.** Abre un PSF2 o deja el miniPSF2 junto a su biblioteca .psf2lib. Se admite _lib y una secuencia de _lib2 a _lib9, con referencias locales anidadas, hasta 15 bibliotecas distintas y 64 MiB de recursos en total. El lector de archivos asociados admite 16 MiB por biblioteca. Una biblioteca es un recurso, no una pista independiente. Los nombres deben ser locales a la carpeta. Se usan duración y fundido de la pista cuando están presentes.
3. **Audio grabado.** Prueba ADS/SS2 con cabeceras SShd/SSbd, bloques completos y uno o dos canales PCM16LE o ADPCM de PlayStation. Hay variantes con relleno, intercalado especial, bucles y más canales que quedan pendientes.
4. **DOS.** Prueba una captura de registros OPL de DOSBox (.dro).
5. **Exportación.** Con clic derecho o B sobre una canción prueba una pista y después una lista mixta. Comprueba que no falta la parte final.

Para un informe útil, apunta versión, sistema, juego, pista, tiempo del fallo, instrumento afectado y resultado al exportar. Para VGM añade la fila de auditar_vgm.py. Evita adjuntar archivos de terceros sin permiso.

## Alcance de las pruebas

La prueba extended.py genera su propio programa MIPS que configura una voz del SPU2. Compara los PCM obtenidos desde PSF2 y miniPSF2 y comprueba el rechazo si falta la biblioteca. Incluye ADS, SS2, DRO, K007232, MSM5205, cambios de espera y streaming DAC. La prueba chips.py comprueba señal sostenida con once chips más y con las dos variantes Ensoniq. Compara los PCM de VGM y VGZ. Estas pruebas no validan compatibilidad con el catálogo de juegos ni el rendimiento de Steam Deck.

En Linux el lanzador necesita permiso para iniciar dos ejecutables auxiliares junto al binario. Ambos usan seccomp y un límite de memoria. El motor PS2 utiliza emulación de alto nivel de Audio Overload. Los juegos que dependen de llamadas IOP no implementadas pueden dar silencio o fallar. Los motores no requieren descargas en tiempo de ejecución.

## Cambios de la segunda beta

En WTune Hi-Fi el arco y las graduaciones se dibujan en la capa HD con suavizado. Las marcas principales coinciden con los números. La referencia de 0 VU pasa de −18 a −12 dBFS RMS para dar margen a las pistas normalizadas. El audio y el volumen de exportación se mantienen. El eje permanece bajo la tapa en ambos canales. F11 alterna entre ventana y pantalla completa.

El motor wt-arcade incorpora un núcleo PCM experimental para Ensoniq ES5505 y ES5506. Implementa selección por reloj, registros D6 y BE, bloques ROM 90, 32 voces, volumen por canal, interpolación y bucles básicos. Los filtros son aproximados. Faltan modos de paso alto, rampas de filtro, interrupciones y algunas variantes de bancos y bucles. La ROM se interpreta como palabras de 16 bits en orden big endian. La salida se mezcla en estéreo.

Las pruebas usan señales propias de un segundo. En los dos Ensoniq se comprueban también la frecuencia y el balance. YMF278B se prueba por su ruta FM. Quedan por validar el PCM de OPL4 y la fidelidad en bandas sonoras reales.
