# WTune 0.2.0-beta.6

## Conversiones

Haz clic derecho sobre la canción o pulsa B y selecciona el formato de destino. Las pistas y listas convertidas desde la interfaz se guardan en `output/`. Si el ejecutable se llama `WTune.AppImage`, encontrarás la carpeta en `WTune.AppImage.home/output/`. El nombre del directorio .home sigue el del ejecutable. El programa crea la carpeta al convertir y deja los archivos anteriores en su sitio. Desde la terminal sigue siendo posible indicar una ruta de salida explícita.

## SC68 para Atari ST y Amiga

Abre el archivo .sc68 directamente, también si contiene datos comprimidos con gzip. WTune muestra las subpistas y permite convertirlas por separado. El proceso wt-sc68 usa libsc68, file68 y unice68. Emula el 68000 y reproduce un recorrido por pista. Los archivos que necesitan rutinas externas ausentes en el motor pueden fallar. La prueba incluye dos pistas distintas con YM2149 y dos con Paula.

## ZSM para Commander X16

El lector de ZSM v1 reproduce las 16 voces de VERA PSG, el YM2151 y muestras PCM con la tabla de instrumentos de Furnace. Incluye repetición por desplazamiento, panorámica y cambios de velocidad PCM. Las ampliaciones de hardware y las órdenes externas de sincronización se omiten. No abre directamente proyectos .fur.

## Cómo probarlo

Descomprime el paquete de ejemplos y arrastra la carpeta al reproductor. Baja el volumen antes de reproducir estos tonos sintéticos. Deberías ver nueve pistas en seis archivos. Las dos pistas de cada SC68 tienen tonos diferentes. Prueba la conversión de una pista mientras suena otra y revisa `output/`.

Con el proyecto compilado, ejecuta `python3 tools/tests/beta6.py dist/wtune`. La prueba exporta cada pista a WAV, comprueba los niveles y compara las subpistas. También prueba cinco entradas ZSM dañadas. Usa `tools/tests/contexto.sh` para comprobar los controles y la ruta de conversión. Estas pruebas no miden la fidelidad respecto al hardware original.
