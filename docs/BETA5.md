# WTune 0.2.0-beta.5

El catálogo pasa de 182 a 191 extensiones reconocidas, además de las listas M3U y M3U8. Algunas son variantes comprimidas o nombres alternativos de un mismo formato.

| Sistema | Qué abrir | Qué dejar en la misma carpeta |
|---|---|---|
| Super Nintendo | .snsf o .minisnsf | Bibliotecas .snsflib con el nombre que indican las etiquetas del archivo |
| Nintendo DS | tema.sseq | tema.sbnk y, si usa muestras, tema.swar o tema.0.swar a tema.3.swar |
| Mega Drive | .xgm, .xgz, .xgm2 o .xgz2 | Las muestras están dentro del archivo |
| MIDI | .mid, .midi, .kar o .rmi | Opcionalmente un SoundFont llamado wtune.sf2 de hasta 16 MiB |

La reproducción y la conversión utilizan el mismo motor. Para exportar una pista, pulsa B o haz clic derecho sobre ella y elige Convertir. El AppImage arranca en ventana. Usa L3 o F11 para cambiar de modo.

## Alcance de las pruebas

Ejecuta `python3 tools/tests/beta5.py dist/wtune` tras compilar. El programa genera sus propios datos, exporta a WAV y comprueba la amplitud del audio. Las pruebas detectan silencio y fallos de lectura. Para evaluar timbres, fundidos y sincronización hacen falta álbumes reales.

- **SNES**. Se prueban un programa sintético con una onda BRR y una miniSNSF que aplica un parche a su biblioteca. El lector comprueba CRC y limita el tamaño de ROM a 8 MiB. El motor wt-snsf contiene código Snes9x para uso personal no comercial. Revisa [los avisos](../NOTICE.md) antes de redistribuir.
- **Nintendo DS**. Se prueba una secuencia con banco de instrumentos. Si conservas el SDAT original, ábrelo directamente para aprovechar las asociaciones de bancos que ya contiene.
- **Mega Drive**. Se selecciona la segunda pista de dos archivos multipista y se prueban PSG, PCM y bloques empaquetados. El lector identifica XGM2 por la firma del archivo. Interpreta el primer recorrido de XGM2 sin repetir el bucle interno ni leer las etiquetas XD3. La precisión de los instrumentos FM y la reproducción a media velocidad requieren más pruebas. Los binarios XGC de controlador quedan fuera.
- **MIDI**. Se admiten SMF 0 y 1 con división por pulsos, RIFF MIDI y el audio de KAR. El banco integrado WTune Chip usa ondas sintéticas. Para instrumentos más naturales, añade tu propio SF2. Quedan fuera las letras sincronizadas, SMPTE y SMF 2.

## Pruebas con el paquete de ejemplo

Descomprime el ZIP en una carpeta y arrástrala completa al reproductor. Conserva los archivos .sbnk y .snsflib junto a las pistas. Baja el volumen antes de reproducir los tonos de prueba. En multi.xgz2 las dos pistas deben sonar a distinta altura.
