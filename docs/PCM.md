# Protocolo WTP1

El cliente ejecuta un programa de confianza por pista. El proceso tiene los permisos del usuario, sin aislamiento. Los archivos convencionales gestionados por libsndfile siguen en el reproductor. El motor recibe la ruta de cada chiptune y puede abrir sus archivos hermanos. No se buscan ejecutables en carpetas de música.

Para probar el protocolo con el mismo reproductor usa lo siguiente.

~~~bash
export WTUNE_DECODER="$(realpath dist/wtune)"
./dist/wtune --info dist/demo/Afterglow.vgm
unset WTUNE_DECODER
~~~

El ejecutable debe aceptar `--formats` para enumerar extensiones y `--wtune-pcm-v1 /ruta/absoluta` para abrir la pista. Se elimina WTUNE_DECODER del entorno del hijo. Los mensajes de diagnóstico van por stderr. Usa stdin y stdout en modo binario y vacía la salida tras cada respuesta.

Los enteros son little-endian. Cada cadena consta de longitud u32 y hasta 65536 bytes UTF-8. Al iniciar se devuelve ERR1 y una cadena de error, o WTP1 seguido de dos u32 (cantidad de subpistas y primera, desde cero) y la ficha. La ficha contiene formato, título, juego, autor y sistema como cadenas. Siguen dos u64 con duración total y duración del bucle en fotogramas de audio (máximo u64 si se desconocen) y un byte que indica si se repite.

| Petición | Respuesta |
|---|---|
| S + índice u32 | Seleccionar subpista y devolver su ficha |
| P + cantidad u32, hasta 65536 | Cantidad u32 y los pares estéreo i16 a 44100 Hz. Una respuesta corta indica fin. |
| R | Reiniciar y responder K |
| L | Saltar al bucle y devolver 1 si se pudo, 0 en otro caso |

El fin de entrada cierra la sesión. El cliente limita las esperas de lectura y escritura a 30 segundos por operación. Véanse [implementación](../crates/wtune/src/pcm.rs) y [prueba de integración](../tools/tests/pcm.sh).

## Uso opcional de un segundo motor

La configuración por defecto ejecuta los auxiliares construidos por compilar.sh. Las 204 extensiones registradas no requieren configurar WTP1. Para usar otro ejecutable de confianza que implemente el protocolo, asigna su ruta absoluta a WTUNE_FALLBACK. El proceso recibe la ruta de cada chiptune rechazado al abrir. Un fallo posterior durante la reproducción no cambia el motor. WTUNE_DECODER tiene prioridad si se configuran ambos. Con solo WTUNE_FALLBACK, --formats muestra la cobertura integrada.
