#!/usr/bin/env bash
# compilar.sh — compilacion portable de WTune.
#
# Reglas del proyecto:
#   * sin sudo y sin instalar nada en el sistema
#   * las dependencias se traen a vendor/ dentro del propio proyecto (jpeg-decoder
#     se incluye para compilar sin red)
#   * si falta algo, se dice claramente y se para; no se adivina
#
# Uso:
#   ./compilar.sh              compila en release y monta dist/
#   ./compilar.sh debug        compila en debug
#   ./compilar.sh test         compila y pasa todas las pruebas
#   ./compilar.sh limpiar      borra target/, dist/ y lo que generan las pruebas
set -uo pipefail

RAIZ="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$RAIZ"

VERDE=$'\033[1;32m'; ROJO=$'\033[1;31m'; AMAR=$'\033[1;33m'; FIN=$'\033[0m'
ok()    { printf '%s[ OK ]%s %s\n'    "$VERDE" "$FIN" "$*"; }
aviso() { printf '%s[AVISO]%s %s\n'   "$AMAR"  "$FIN" "$*"; }
fallo() { printf '%s[FALLO]%s %s\n'   "$ROJO"  "$FIN" "$*" >&2; exit 1; }
paso()  { printf '\n==> %s\n' "$*"; }

comprobar_herramientas() {
  paso "Comprobando herramientas"
  for h in cargo rustc cc c++ cmake python3; do
    command -v "$h" >/dev/null 2>&1 || fallo "falta '$h'. WTune se compila con rustc y cargo."
    ok "$h -> $(command -v "$h")"
  done
  ok "rustc $(rustc --version | cut -d' ' -f2), cargo $(cargo --version | cut -d' ' -f2)"
}

compilar() {
  local perfil="$1"
  paso "Compilando WTune ($perfil)"
  local sin_red=""
  [ -d vendor ] && sin_red="--offline"
  if [ "$perfil" = release ]; then
    # shellcheck disable=SC2086
    cargo build --locked --release $sin_red || fallo "la compilacion ha fallado"
    BIN="target/release/wtune"
  else
    # shellcheck disable=SC2086
    cargo build --locked $sin_red || fallo "la compilacion ha fallado"
    BIN="target/debug/wtune"
  fi
  ./native/build.sh "$(dirname "$BIN")" || fallo "falló la compilación de los motores de audio"
  ok "$BIN ($(du -h "$BIN" | cut -f1))"
}

# Trae SDL3 a dist/lib para que el arbol viaje entero. WTune la carga al
# arrancar (no se enlaza), y mira primero en lib/ junto al programa.
traer_librerias() {
  paso "Trayendo las librerias de ejecucion a dist/lib"
  mkdir -p dist/lib
  cp -RL target/release/lib/. dist/lib/ || fallo "faltan bibliotecas de audio"
  if [ -n "${WTUNE_LIB_DIR:-}" ]; then
    cp -RL "$WTUNE_LIB_DIR"/. dist/lib/ || fallo "No se pudo copiar WTUNE_LIB_DIR"
    return
  fi
  local origen=""
  for c in /usr/lib/libSDL3.so.0 /usr/lib64/libSDL3.so.0 /usr/lib/x86_64-linux-gnu/libSDL3.so.0 /usr/lib/aarch64-linux-gnu/libSDL3.so.0; do
    [ -e "$c" ] && { origen="$c"; break; }
  done
  if [ -z "$origen" ]; then
    aviso "no hay libSDL3.so.0 en esta maquina: dist/ usara la del sistema donde se ejecute"
    aviso "copia tu libSDL3.so.0 en dist/lib/ y el arbol ya sera completo"
    return 0
  fi
  cp -L "$origen" dist/lib/libSDL3.so.0
  ok "libSDL3.so.0 desde $origen ($(du -h dist/lib/libSDL3.so.0 | cut -f1))"
}

montar_dist() {
  paso "Montando el arbol portable en dist/"
  rm -rf dist && mkdir -p dist/logs dist/data
  cp "$BIN" dist/wtune
  cp target/release/wt-arcade target/release/wt-ps2 target/release/wt-retro target/release/wt-pmd target/release/wt-midi target/release/wt-snsf target/release/wt-sc68 dist/ || fallo "faltan motores de audio"
  cp native/ao/COPYING dist/AudioOverload.txt
  cp -r native dist/LICENSES/ || fallo "faltan fuentes de los motores"
  cp -r skins DejaVu.txt SKINS.md Player.sh Menu.sh Ventana.sh LICENSES NOTICE.md docs dist/ || fallo "No se pudieron copiar los recursos"
  cp wtune.example.cfg dist/wtune.cfg || fallo "No se pudo copiar la configuración"
  python3 tools/demo.py dist/demo || fallo "No se pudo generar la demo"
  [ -d data ] && cp -r data/. dist/data/ 2>/dev/null
  cat > dist/README.txt <<'TXT'
WTune - chiptune player

  ./wtune <files or folders>      open the player
  ./wtune --info <files>          say what each file is
  ./wtune --wav out.wav <file>    render a tune to a WAV file
  ./wtune --help                  everything else

Pad: A play, X pause, L1/R1 previous and next, Y repeat mode, B quit.
Settings are kept in wtune.cfg and the log of each run in logs/.
Keep the libraries and resources together. See SKINS.md.
TXT
  traer_librerias
  ok "dist/ listo (mover la carpeta entera a donde se quiera)"
}

# --- pruebas ----------------------------------------------------------------
PRUEBAS_OK=0; PRUEBAS_MAL=0
prueba() { printf '  %s ... ' "$1"; }
bien()   { PRUEBAS_OK=$((PRUEBAS_OK + 1)); printf '%sOK%s  (%s)\n' "$VERDE" "$FIN" "$*"; }
mal()    { PRUEBAS_MAL=$((PRUEBAS_MAL + 1)); printf '%sFALLO%s  (%s)\n' "$ROJO" "$FIN" "$*"; }
# El valor de una clave del resumen de la SDL de pruebas.
del_informe() { grep -m1 "^$2=" "$1" 2>/dev/null | cut -d= -f2-; }

probar() {
  command -v cc >/dev/null 2>&1 || fallo "las pruebas necesitan un compilador de C (cc) para la SDL de mentira"
  local py=""
  for c in python3 python; do command -v "$c" >/dev/null 2>&1 && { py="$c"; break; }; done
  [ -n "$py" ] || fallo "las pruebas necesitan python3 para hacer las canciones de prueba"

  paso "Pruebas de los chips, los formatos y la lista"
  local sin_red=""
  [ -d vendor ] && sin_red="--offline"
  local salida
  # shellcheck disable=SC2086
  salida="$(cargo test --release $sin_red 2>&1)"
  local pasadas falladas
  pasadas="$(printf '%s\n' "$salida" | awk '/^test result:/ {n += $4} END {print n+0}')"
  falladas="$(printf '%s\n' "$salida" | grep -cE '^test .* FAILED$')"
  prueba "pruebas de cargo"
  if printf '%s\n' "$salida" | grep -qE '^test result: FAILED|^error' || [ "${pasadas:-0}" -eq 0 ]; then
    mal "$falladas fallada(s)"
    printf '%s\n' "$salida" | grep -E 'FAILED|panicked|^error' | cut -c1-300 | head -20
  else
    bien "$pasadas pasada(s)"
  fi

  paso "Pruebas del programa, con una SDL de mentira"
  cc -O2 -fPIC -shared -std=gnu99 -Wall -Wextra -o tools/sdl3-stub/libSDL3.so.0 tools/sdl3-stub/sdl3_stub.c \
    || fallo "no se pudo compilar la SDL de mentira"
  local t="dist/.pruebas"
  rm -rf "$t" && mkdir -p "$t/lib" "$t/musica"
  cp "$BIN" "$t/wtune" && cp tools/sdl3-stub/libSDL3.so.0 "$t/lib/"
  "$py" tools/tests/generar_musica.py "$t/musica" >/dev/null || fallo "no se han podido hacer las canciones de prueba"
  local m; m="$(cd "$t/musica" && pwd)"
  local w; w="$(cd "$t" && pwd)/wtune"

  prueba "--info dice que es cada fichero y por que no se toca el que no"
  local inf; inf="$("$w" --info "$m" 2>&1)"; local cod=$?
  if [ $cod -eq 0 ] \
     && printf '%s\n' "$inf" | grep -q 'format:   PSG (AY-3-8910, 50 Hz)' \
     && printf '%s\n' "$inf" | grep -q 'author:   Año Ñu' \
     && printf '%s\n' "$inf" | grep -q 'length:   0:01 (1.00 s), loops' \
     && printf '%s\n' "$inf" | grep -q 'VGM para YMF271' \
     && ! printf '%s\n' "$inf" | grep -q 'caratula'; then
    bien "3 que valen, 2 con su porque, la caratula fuera"
  else
    mal "codigo $cod"; printf '%s\n' "$inf" | head -30
  fi

  prueba "--wav vuelca la cancion entera, con sus notas"
  "$w" --wav "$t/bajada.wav" "$m/02 bajada.vgm" >/dev/null 2>&1; cod=$?
  local medido; medido="$("$py" tools/tests/medir_wav.py "$t/bajada.wav" 8 2>&1)"
  # La melodia baja de do a do. Las notas son las que da el chip, que solo
  # tiene divisores enteros: 3579545 / (32 x N) con N = 214, 226, 254, 285,
  # 320, 339, 381 y 428.
  if [ $cod -eq 0 ] && [ "$medido" = "1.60 s | 523 495 440 392 350 330 294 261" ]; then
    bien "$medido Hz"
  else
    mal "codigo $cod: '$medido'"
  fi

  prueba "--wav --seconds corta donde se le dice"
  "$w" --wav "$t/corta.wav" --seconds 0.5 "$m/01 Escala.psg" >/dev/null 2>&1
  medido="$("$py" tools/tests/medir_wav.py "$t/corta.wav" 1 2>&1 | cut -d'|' -f1)"
  if [ "$medido" = "0.50 s " ]; then bien "0.50 s"; else mal "'$medido'"; fi

  prueba "sin nada que tocar lo dice y sale con error"
  "$w" --wav "$t/nada.wav" "$m/05 roto.vgm" >/dev/null 2>"$t/nada.txt"; cod=$?
  "$w" --opcion-que-no-existe >/dev/null 2>>"$t/nada.txt"; local cod2=$?
  if [ $cod -eq 1 ] && [ $cod2 -eq 2 ] && [ ! -e "$t/nada.wav" ] && grep -q 'no hay nada que se pueda reproducir' "$t/nada.txt"; then
    bien "codigos 1 y 2"
  else
    mal "codigos $cod y $cod2"
  fi

  # El reproductor de verdad, sin pantalla: el sonido «se oye» mas rapido
  # para que la lista entera pase en un momento. En las dos pruebas que
  # cuentan los cortes de sonido va solo ocho veces mas rapido (en las
  # demas, veinte): a veinte, la decima de segundo que hay encolada son 5 ms
  # de verdad, y un tropiezo de la maquina de pruebas ya contaba como corte.
  prueba "toca la lista entera seguida, sin cortes, y se para al final"
  rm -rf "$t/logs" "$t/wtune.cfg"
  WTUNE_STUB_SPEED=8 WTUNE_STUB_REPORT="$t/r1.txt" WTUNE_STUB_PPM="$t/p1.ppm" \
    WTUNE_STUB_QUIT_AFTER=2500 LC_ALL=es_ES.UTF-8 "$w" "$m" >"$t/s1.txt" 2>&1; cod=$?
  local bytes; bytes="$(del_informe "$t/r1.txt" audio_bytes)"
  # 1,3 s + 1,6 s + 1 s y su vuelta (1 s mas) = 4,9 s = 864360 bytes.
  if [ $cod -eq 0 ] && [ "$(del_informe "$t/r1.txt" fallos)" = 0 ] \
     && [ "${bytes:-0}" -gt 855000 ] && [ "${bytes:-0}" -lt 873000 ] \
     && grep -q 'la cancion da la vuelta (1 de 1)' "$t/s1.txt" \
     && grep -q 'fin de la lista' "$t/s1.txt" \
     && grep -q '3 cancion(es) empezadas' "$t/s1.txt" && grep -q ' 0 corte(s) de sonido' "$t/s1.txt" \
     && [ "$(del_informe "$t/r1.txt" textura)" = 1280x720 ] && [ "$(del_informe "$t/r1.txt" destino)" = "0,0,1280,720" ] \
     && grep -q '^language = auto' "$t/wtune.cfg" && ls "$t"/logs/wtune-*.log >/dev/null 2>&1; then
    bien "$bytes bytes de sonido, 3 canciones, 0 cortes, cfg y registro escritos"
  else
    mal "codigo $cod, $bytes bytes, fallos de la SDL: $(del_informe "$t/r1.txt" fallos)"; grep -E 'WARN|ERROR|FALLO' "$t/s1.txt" | cut -c1-200 | head
  fi

  prueba "sin igualar y con el volumen a tope, a la tarjeta llega lo mismo que vuelca --wav"
  printf 'normalize = no\n' > "$t/wtune.cfg"
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/r1b.txt" WTUNE_STUB_AUDIO="$t/a1.raw" WTUNE_STUB_QUIT_AFTER=900 \
    "$w" "$m/01 Escala.psg" >"$t/s1b.txt" 2>&1
  "$w" --wav "$t/escala.wav" "$m/01 Escala.psg" >/dev/null 2>&1
  if "$py" tools/tests/medir_wav.py --empieza-igual "$t/escala.wav" "$t/a1.raw" >/dev/null 2>&1 \
     && grep -q 'igualar las canciones bajas: no' "$t/s1b.txt"; then
    bien "la cancion entera, muestra a muestra"
  else
    mal "el sonido del reproductor no coincide con el del volcado"
  fi

  prueba "una cancion que suena baja se sube sola, sin llegar al tope"
  rm -f "$t/wtune.cfg"
  "$py" tools/tests/generar_musica.py --volumen "$t/flojas" >/dev/null || fallo "no se han podido hacer las canciones de prueba"
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/rv.txt" WTUNE_STUB_AUDIO="$t/av.raw" WTUNE_STUB_QUIT_AFTER=4000 \
    "$w" "$t/flojas/floja.psg" >"$t/sv.txt" 2>&1; cod=$?
  "$w" --wav "$t/floja.wav" "$t/flojas/floja.psg" >/dev/null 2>&1
  local pico_wav pico_tarjeta
  pico_wav="$("$py" tools/tests/medir_wav.py --pico "$t/floja.wav" 2>&1)"
  pico_tarjeta="$("$py" tools/tests/medir_wav.py --pico "$t/av.raw" 2>&1)"
  # Y ya desde el principio: la cancion espera a su medida en vez de empezar
  # baja y subir despues. Se mira el primer cuarto de segundo.
  local pico_inicio
  pico_inicio="$(head -c 44100 "$t/av.raw" > "$t/av-inicio.raw"; "$py" tools/tests/medir_wav.py --pico "$t/av-inicio.raw" 2>&1)"
  # Tal como viene no pasa de 2000; igualada tiene que salir por lo menos al
  # triple, y sin tocar el tope.
  if [ $cod -eq 0 ] && [ "${pico_inicio:-0}" -gt $((pico_wav * 2)) ] && [ "$(del_informe "$t/rv.txt" fallos)" = 0 ] && grep -q "floja.psg': nivel .* -> se sube x" "$t/sv.txt" \
     && [ "${pico_wav:-99999}" -lt 2000 ] && [ "${pico_tarjeta:-0}" -gt $((pico_wav * 3)) ] && [ "${pico_tarjeta:-99999}" -lt 32000 ] \
     && grep -q '^normalize = yes' "$t/wtune.cfg" && grep -q '^volume = 100' "$t/wtune.cfg"; then
    bien "pico de $pico_wav tal como viene, de $pico_tarjeta en la tarjeta (de $pico_inicio ya en el primer cuarto de segundo)"
  else
    mal "codigo $cod: pico $pico_wav en el WAV, $pico_tarjeta en la tarjeta y $pico_inicio en su primer cuarto de segundo"; grep -E 'volumen|WARN|ERROR' "$t/sv.txt" | cut -c1-200 | head
  fi

  prueba "el volumen se baja desde el menu, se oye mas bajo y se recuerda"
  printf 'normalize = no\n' > "$t/wtune.cfg"
  # START abre el menu; abajo x6 hasta «Volumen»; izquierda x4: del 100 al 80.
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/rw.txt" WTUNE_STUB_AUDIO="$t/aw.raw" WTUNE_STUB_PPM="$t/pw.ppm" \
    WTUNE_STUB_PAD="30:6,40:12,50:12,60:12,70:12,80:12,90:12,100:13,110:13,120:13,130:13,140:6" WTUNE_STUB_QUIT_AFTER=4000 \
    "$w" "$t/flojas/floja.psg" >"$t/sw.txt" 2>&1; cod=$?
  # Lo ultimo que sono (el final del volcado) va al 80 %: 0,64 de lo que es.
  # (Se compara con el final del volcado, no con su pico, que esta al
  # arrancar el tono.)
  local pico_final
  pico_final="$(tail -c 40000 "$t/aw.raw" > "$t/aw-final.raw"; "$py" tools/tests/medir_wav.py --pico "$t/aw-final.raw" 2>&1)"
  pico_wav="$(tail -c 40000 "$t/floja.wav" > "$t/floja-final.raw"; "$py" tools/tests/medir_wav.py --pico "$t/floja-final.raw" 2>&1)"
  if [ $cod -eq 0 ] && [ "$(del_informe "$t/rw.txt" fallos)" = 0 ] && grep -q 'volumen: 80 %' "$t/sw.txt" && grep -q '^volume = 80' "$t/wtune.cfg" \
     && [ "${pico_final:-0}" -gt $((pico_wav * 58 / 100)) ] && [ "${pico_final:-99999}" -lt $((pico_wav * 70 / 100)) ]; then
    bien "al 80 %: pico de $pico_final (de $pico_wav), guardado en wtune.cfg"
  else
    mal "codigo $cod: pico final $pico_final de $pico_wav"; grep -E 'volumen|mando|WARN|ERROR' "$t/sw.txt" | cut -c1-200 | head; cat "$t/wtune.cfg"
  fi

  prueba "el mando: elegir, tocar, repetir y pausa (Pulse)"
  echo "skin = WTune Pulse" > "$t/wtune.cfg"
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/r2.txt" WTUNE_STUB_PPM="$t/p2.ppm" \
    WTUNE_STUB_PAD="30:12,40:12,60:0,200:3,260:2" WTUNE_STUB_QUIT_AFTER=300 LC_ALL=es_ES.UTF-8 "$w" "$m" >"$t/s2.txt" 2>&1; cod=$?
  local pantalla; pantalla="$("$py" tools/tests/medir_wav.py --colores "$t/p2.ppm" 2>&1)"
  # En la pantalla tienen que estar el ambar de la pausa y el verde de la
  # cancion que suena.
  if [ $cod -eq 0 ] && [ "$(del_informe "$t/r2.txt" fallos)" = 0 ] \
     && grep -q "empieza 3 de 5: 'Vuelta'" "$t/s2.txt" && grep -q 'repetir: one' "$t/s2.txt" && grep -q '\] pausa' "$t/s2.txt" \
     && [ "$(del_informe "$t/r2.txt" audio_clears)" = 1 ] && grep -q '^repeat = one' "$t/wtune.cfg" \
     && printf '%s' "$pantalla" | grep -q 'ambar' && printf '%s' "$pantalla" | grep -q 'verde'; then
    bien "cursor a la tercera, A la toca, Y repite la cancion (guardado), X pausa; $pantalla"
  else
    mal "codigo $cod; pantalla: $pantalla"; grep -E 'toca|WARN|ERROR|FALLO' "$t/s2.txt" | cut -c1-200 | head
  fi

  prueba "B sale, y lo recordado vuelve la vez siguiente"
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/r3.txt" WTUNE_STUB_PAD="40:1" WTUNE_STUB_QUIT_AFTER=5000 \
    "$w" --lang en --windowed "$m/01 Escala.psg" >"$t/s3.txt" 2>&1; cod=$?
  local sondeos; sondeos="$(del_informe "$t/r3.txt" sondeos)"
  if [ $cod -eq 0 ] && [ "${sondeos:-9999}" -lt 60 ] && grep -q 'repeat=one' "$t/s3.txt" \
     && grep -q 'idioma de la pantalla: En' "$t/s3.txt" && [ "$(del_informe "$t/r3.txt" win_flags)" = 0x20 ]; then
    bien "sale al sondeo $sondeos, repeat=one leido, en ingles y en ventana"
  else
    mal "codigo $cod, sondeos $sondeos"
  fi

  prueba "Full HD: textura nativa y panel centrado"
  printf 'fullscreen = yes\n' >> "$t/wtune.cfg"
  WTUNE_STUB_SPEED=4 WTUNE_STUB_REPORT="$t/hd.txt" WTUNE_STUB_WINDOW=1920x1080 WTUNE_STUB_QUIT_AFTER=80 "$w" "$m" >"$t/hd.log" 2>&1
  if [ $? -eq 0 ] && [ "$(del_informe "$t/hd.txt" fallos)" = 0 ] && [ "$(del_informe "$t/hd.txt" textura)" = 1600x900 ] && [ "$(del_informe "$t/hd.txt" destino)" = "160,90,1600,900" ]; then
    bien "1600x900, sin ampliar"
  else
    mal "revisar hd.txt"
  fi

  prueba "sin mando y en una pantalla de 4K: teclado, letra nitida"
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/r4.txt" WTUNE_STUB_NO_PAD=1 WTUNE_STUB_WINDOW=3840x2160 WTUNE_STUB_QUIT_AFTER=80 \
    "$w" "$m" >"$t/s4.txt" 2>&1; cod=$?
  if [ $cod -eq 0 ] && [ "$(del_informe "$t/r4.txt" fallos)" = 0 ] && [ "$(del_informe "$t/r4.txt" textura)" = 1600x900 ] \
     && [ "$(del_informe "$t/r4.txt" destino)" = "320,180,3200,1800" ] && grep -q 'no hay ningun mando' "$t/s4.txt"; then
    bien "1600x900 ampliado x2, sin mando"
  else
    mal "codigo $cod, textura $(del_informe "$t/r4.txt" textura), destino $(del_informe "$t/r4.txt" destino)"
  fi

  prueba "sin canciones: abre, lo dice en pantalla y no suena nada"
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/r5.txt" WTUNE_STUB_PAD="20:0,30:10,40:2" WTUNE_STUB_QUIT_AFTER=80 \
    "$w" >"$t/s5.txt" 2>&1; cod=$?
  if [ $cod -eq 0 ] && [ "$(del_informe "$t/r5.txt" fallos)" = 0 ] && [ "$(del_informe "$t/r5.txt" audio_bytes)" = 0 ] \
     && [ "$(del_informe "$t/r5.txt" presents)" -ge 1 ]; then
    bien "0 bytes de sonido, botones sin efecto"
  else
    mal "codigo $cod"
  fi

  # Los formatos que traen un programa (NES, Game Boy) y los volcados de
  # Atari ST.
  mkdir -p "$t/programas"
  "$py" tools/tests/generar_musica.py --programas "$t/programas" >/dev/null || fallo "no se han podido hacer las canciones de prueba"
  local pr; pr="$(cd "$t/programas" && pwd)"

  prueba "--info de un juego entero: cuantas canciones lleva dentro"
  inf="$("$w" --info "$pr" 2>&1)"; cod=$?
  if [ $cod -eq 0 ] && [ "$(printf '%s\n' "$inf" | grep -c 'tunes:    2')" = 2 ] \
     && printf '%s\n' "$inf" | grep -q 'format:   NSF (2A03)' && printf '%s\n' "$inf" | grep -q 'format:   GBS (Game Boy)' \
     && printf '%s\n' "$inf" | grep -q 'format:   YM3 (YM2149)' && printf '%s\n' "$inf" | grep -q 'game:     Juego de Bolsillo' \
     && [ "$(printf '%s\n' "$inf" | grep -c '^/')" = 3 ]; then
    bien "NSF y GBS con 2 canciones cada uno, YM3"
  else
    mal "codigo $cod"; printf '%s\n' "$inf" | head -30
  fi

  prueba "NES: el programa corre en el 6502 y cada cancion suena a su nota"
  "$w" --wav "$t/nes1.wav" --seconds 1 "$pr/01 nes.nsf" >/dev/null 2>&1
  "$w" --wav "$t/nes2.wav" --tune 2 "$pr/01 nes.nsf" >/dev/null 2>&1; cod=$?
  local n1 n2
  n1="$("$py" tools/tests/medir_wav.py "$t/nes1.wav" 1 2>&1)"
  n2="$("$py" tools/tests/medir_wav.py "$t/nes2.wav" 4 2>&1)"
  # La segunda, entera: suena 2,1 s (lo que dura su nota) y se corta sola a
  # los 4 s de silencio. De sus cuatro tramos, el primero es la nota.
  if [ $cod -eq 0 ] && [ "$n1" = "1.00 s | 440" ] && [ "$(printf '%s' "${n2%% *}" | cut -c1-3)" = "6.2" ] && [ "$(printf '%s' "$n2" | cut -d' ' -f4)" = 881 ]; then
    bien "440 Hz y 881 Hz; la segunda se corta sola a los ${n2%% *} s"
  else
    mal "codigo $cod: '$n1' y '$n2'"
  fi

  prueba "Game Boy: banco, RST, reparto a la izquierda y su nota"
  "$w" --wav "$t/gb.wav" --seconds 0.2 "$pr/02 gameboy.gbs" >/dev/null 2>&1; cod=$?
  n1="$("$py" tools/tests/medir_wav.py "$t/gb.wav" 1 2>&1)"
  if [ $cod -eq 0 ] && [ "$n1" = "0.20 s | 440" ] && "$py" tools/tests/medir_wav.py --derecha-callada "$t/gb.wav" >/dev/null 2>&1; then
    bien "$n1 Hz, y nada por la derecha"
  else
    mal "codigo $cod: '$n1'"
  fi

  prueba "--tune fuera de lo que lleva el fichero lo dice"
  "$w" --wav "$t/no.wav" --tune 3 "$pr/01 nes.nsf" >/dev/null 2>"$t/no.txt"; cod=$?
  if [ $cod -eq 1 ] && [ ! -e "$t/no.wav" ] && grep -q 'lleva 2 cancion' "$t/no.txt"; then bien "codigo 1"; else mal "codigo $cod"; fi

  prueba "el reproductor: cada cancion de dentro es una entrada y se cortan solas"
  rm -f "$t/wtune.cfg"
  WTUNE_STUB_SPEED=8 WTUNE_STUB_REPORT="$t/r6.txt" WTUNE_STUB_QUIT_AFTER=14000 LC_ALL=es_ES.UTF-8 "$w" "$pr" >"$t/s6.txt" 2>&1; cod=$?
  if [ $cod -eq 0 ] && [ "$(del_informe "$t/r6.txt" fallos)" = 0 ] \
     && grep -q "empieza 2 de 5: 'Juego de Prueba - 2/2'" "$t/s6.txt" && grep -q "empieza 4 de 5: 'Juego de Bolsillo - 2/2'" "$t/s6.txt" \
     && [ "$(grep -c 'se corta porque se ha callado' "$t/s6.txt")" = 4 ] && grep -q "empieza 5 de 5: '03 atari' (YM3" "$t/s6.txt" \
     && grep -q 'fin de la lista' "$t/s6.txt" && grep -q '5 cancion(es) empezadas' "$t/s6.txt" && grep -q ' 0 corte(s) de sonido' "$t/s6.txt"; then
    bien "5 entradas de 3 ficheros, 4 cortadas por silencio, 0 cortes de sonido"
  else
    mal "codigo $cod"; grep -E 'toca|WARN|ERROR|FALLO|cierre' "$t/s6.txt" | cut -c1-200 | head -20
  fi

  prueba "un modulo de Amiga: lo que dura y su nota"
  "$py" tools/tests/generar_musica.py --modulos "$t/modulos" >/dev/null || fallo "no se han podido hacer las canciones de prueba"
  inf="$("$w" --info "$t/modulos/amiga.mod" 2>&1)"
  "$w" --wav "$t/amiga.wav" "$t/modulos/amiga.mod" >/dev/null 2>&1; cod=$?
  n1="$("$py" tools/tests/medir_wav.py "$t/amiga.wav" 1 2>&1)"
  if [ $cod -eq 0 ] && [ "$n1" = "0.96 s | 436" ] && printf '%s\n' "$inf" | grep -q 'format:   MOD (M.K., 4 canales)' \
     && printf '%s\n' "$inf" | grep -q 'title:    Cancion de prueba' && printf '%s\n' "$inf" | grep -q 'length:   0:00 (0.96 s)'; then
    bien "$n1 Hz"
  else
    mal "codigo $cod: '$n1'"; printf '%s\n' "$inf" | head
  fi

  prueba "un AHX y un HVL: lo que duran y su nota"
  local mal_ahx=""
  for f in ahx hvl; do
    inf="$("$w" --info "$t/modulos/amiga.$f" 2>&1)"
    "$w" --wav "$t/amiga.$f.wav" --seconds 1 "$t/modulos/amiga.$f" >/dev/null 2>&1 || mal_ahx="$mal_ahx $f(no-vuelca)"
    n1="$("$py" tools/tests/medir_wav.py "$t/amiga.$f.wav" 1 2>&1)"
    # La nota 25 con la nota 1 de la lista: el periodo 0x358 del Amiga entre
    # las cuatro muestras del triangulo, o sea 1036 Hz.
    case "$n1" in
      *"| 103"[0-9]) : ;;
      *) mal_ahx="$mal_ahx $f(suena a '$n1')" ;;
    esac
    printf '%s\n' "$inf" | grep -q 'length:   0:00 (0.96 s), loops' || mal_ahx="$mal_ahx $f(dura otra cosa)"
    printf '%s\n' "$inf" | grep -q 'system:   Amiga' || mal_ahx="$mal_ahx $f(sin sistema)"
  done
  printf '%s\n' "$("$w" --info "$t/modulos/amiga.hvl" 2>&1)" | grep -q '6 canales' || mal_ahx="$mal_ahx hvl(sin sus canales)"
  if [ -z "$mal_ahx" ]; then
    bien "los dos a 1036 Hz, 0.96 s"
  else
    mal "$mal_ahx"
  fi

  prueba "un QSF: la placa Q-Sound de Capcom tocando su voz"
  inf="$("$w" --info "$t/modulos/capcom.qsf" 2>&1)"
  "$w" --wav "$t/capcom.wav" --seconds 1 "$t/modulos/capcom.qsf" >/dev/null 2>&1; cod=$?
  n1="$("$py" tools/tests/medir_wav.py "$t/capcom.wav" 1 2>&1)"
  # El chip va a 24038 Hz y la onda son 32 muestras: 751 Hz.
  if [ $cod -eq 0 ] && [ "$n1" = "1.00 s | 751" ] \
     && printf '%s\n' "$inf" | grep -q 'format:   QSF (Capcom Q-Sound)' \
     && printf '%s\n' "$inf" | grep -q 'game:     Juego Q-Sound'; then
    bien "$n1 Hz"
  else
    mal "codigo $cod: '$n1'"; printf '%s\n' "$inf" | head
  fi

  prueba "los VGM de recreativa: siete chips, cada uno a su nota"
  "$py" tools/tests/generar_arcades.py "$t/arcades" >/dev/null \
    || mal "no se pudieron generar los VGM de recreativa"
  mal_arc=""
  while read -r nombre hz; do
    [ -n "$nombre" ] || continue
    "$w" --wav "$t/$nombre.wav" --seconds 1 "$t/arcades/$nombre" >/dev/null 2>&1 \
      || { mal_arc="$mal_arc ${nombre%%.vgm}(no-vuelca)"; continue; }
    medido="$("$py" tools/tests/medir_wav.py "$t/$nombre.wav" 1 2>&1)"
    sale="${medido##*| }"
    # Un uno por ciento de margen, que la onda no cae en muestras enteras.
    if [ "$sale" -lt "$((hz - hz / 100 - 3))" ] || [ "$sale" -gt "$((hz + hz / 100 + 3))" ] 2>/dev/null; then
      mal_arc="$mal_arc ${nombre%%.vgm}($sale en vez de $hz)"
    fi
  done <<EOF
$("$py" tools/tests/generar_arcades.py "$t/arcades")
EOF
  if [ -z "$mal_arc" ]; then
    bien "GA20, K053260, C140, X1-010, uPD7759, K054539 y MultiPCM"
  else
    mal "$mal_arc"
  fi

  # WTune abierto solo: la biblioteca, el explorador de carpetas y el menu.
  prueba "biblioteca: entrar en una carpeta de musica, tocar una cancion y volver"
  rm -rf "$t/logs"; printf 'language = es\nmusic = %s\n' "$m" > "$t/wtune.cfg"
  # A entra en la carpeta; abajo y A toca la segunda; B vuelve a la biblioteca.
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/r7.txt" WTUNE_STUB_PPM="$t/p7.ppm" \
    WTUNE_STUB_PAD="30:0,50:12,70:0,200:1" WTUNE_STUB_QUIT_AFTER=260 "$w" >"$t/s7.txt" 2>&1; cod=$?
  pantalla="$("$py" tools/tests/medir_wav.py --colores "$t/p7.ppm" 2>&1)"
  if [ $cod -eq 0 ] && [ "$(del_informe "$t/r7.txt" fallos)" = 0 ] \
     && grep -q 'biblioteca: 1 carpeta(s) de musica' "$t/s7.txt" && grep -q "empieza 2 de 5: 'Bajada'" "$t/s7.txt" \
     && printf '%s' "$pantalla" | grep -q 'acento' && printf '%s' "$pantalla" | grep -q 'carpeta-o-nota' \
     && ls "$t"/logs/wtune-20[0-9][0-9]-[01][0-9]-[0-3][0-9]_[0-2][0-9]-[0-5][0-9]-[0-5][0-9]-*.log >/dev/null 2>&1; then
    bien "suena 'Bajada' desde la biblioteca; el registro lleva la fecha en el nombre"
  else
    mal "codigo $cod; pantalla: $pantalla"; grep -E 'toca|hojeo|WARN|ERROR|FALLO' "$t/s7.txt" | cut -c1-200 | head; ls "$t/logs"
  fi

  prueba "sin carpetas: A abre el explorador y X anade la carpeta elegida"
  rm -rf "$t/casa" "$t/wtune.cfg"; mkdir -p "$t/casa/Documentos" "$t/casa/Musica/chip" "$t/casa/.oculta"
  cp "$m/01 Escala.psg" "$t/casa/Musica/"
  local casa; casa="$(cd "$t/casa" && pwd)"
  # A abre el explorador en la carpeta del usuario; baja a «Musica» (detras
  # de «subir» y de «Documentos»), entra con A y la elige con X.
  HOME="$casa" WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/r8.txt" WTUNE_STUB_PPM="$t/p8.ppm" \
    WTUNE_STUB_PAD="30:0,50:12,70:12,90:0,110:2" WTUNE_STUB_QUIT_AFTER=160 LC_ALL=es_ES.UTF-8 "$w" >"$t/s8.txt" 2>&1; cod=$?
  if [ $cod -eq 0 ] && [ "$(del_informe "$t/r8.txt" fallos)" = 0 ] \
     && grep -q "explorador abierto en '$casa'" "$t/s8.txt" \
     && grep -q "carpeta de musica anadida: '$casa/Musica' (1 cancion(es) a la vista)" "$t/s8.txt" \
     && grep -qx "music = $casa/Musica" "$t/wtune.cfg"; then
    bien "music = .../casa/Musica guardado en wtune.cfg"
  else
    mal "codigo $cod"; grep -E 'hojeo|WARN|ERROR|FALLO' "$t/s8.txt" | cut -c1-200 | head; cat "$t/wtune.cfg" 2>/dev/null
  fi

  prueba "el explorador se abre donde se dejo, y una carpeta se quita eligiendola de la lista"
  # La carpeta anadida esta en «casa»: aunque HOME sea ahora otra, el
  # explorador (START, abajo, A) se abre ahi; B lo cierra. Luego se entra en
  # la carpeta de musica (A) y, desde dentro, START, abajo x2 hasta «Quitar
  # una carpeta...», A abre la lista con el cursor en ella y A la quita.
  if grep -qx "browse = $casa" "$t/wtune.cfg"; then
    HOME="$t" WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/r8b.txt" \
      WTUNE_STUB_PAD="30:6,40:12,50:0,70:1,90:0,110:6,120:12,130:12,140:0,160:0" WTUNE_STUB_QUIT_AFTER=220 LC_ALL=es_ES.UTF-8 "$w" >"$t/s8b.txt" 2>&1; cod=$?
    if [ $cod -eq 0 ] && [ "$(del_informe "$t/r8b.txt" fallos)" = 0 ] && grep -q "explorador abierto en '$casa'" "$t/s8b.txt" \
       && grep -q "carpeta de musica quitada de la biblioteca: '$casa/Musica'" "$t/s8b.txt" && ! grep -q '^music = ' "$t/wtune.cfg" \
       && [ -f "$casa/Musica/01 Escala.psg" ]; then
      bien "abierto en .../casa y no en HOME; la carpeta, quitada desde dentro de ella (en el disco sigue)"
    else
      mal "codigo $cod"; grep -E 'hojeo|mando|WARN|ERROR' "$t/s8b.txt" | cut -c1-200 | head -20; cat "$t/wtune.cfg"
    fi
  else
    mal "al anadir la carpeta no se guardo donde estaba el explorador"; cat "$t/wtune.cfg"
  fi
  printf 'language = auto\nmusic = %s\n' "$casa/Musica" > "$t/wtune.cfg"

  prueba "las carpetas con su caratula: la rejilla, moverse por ella y entrar"
  "$py" tools/tests/generar_musica.py --caratulas "$t/juegos" >/dev/null || fallo "no se han podido hacer las caratulas de prueba"
  local j; j="$(cd "$t/juegos" && pwd)"
  cp "$t/wtune.cfg" "$t/wtune.cfg.antes"
  printf 'language = es\nview = covers\nmusic = %s\n' "$j" > "$t/wtune.cfg"
  # A entra en la carpeta de musica: dos juegos en rejilla. Se saca la
  # pantalla ahi (el primer programa se cierra) y luego, en otro, derecha
  # pasa al segundo juego, A entra y A reproduce su cancion.
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/rc.txt" WTUNE_STUB_PPM="$t/pc.ppm" \
    WTUNE_STUB_PAD="30:0" WTUNE_STUB_QUIT_AFTER=3000 "$w" >"$t/sc.txt" 2>&1; cod=$?
  local magenta; magenta="$("$py" tools/tests/medir_wav.py --tiene ff00ff "$t/pc.ppm" 2>&1)"
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/rc2.txt" WTUNE_STUB_PPM="$t/pc2.ppm" \
    WTUNE_STUB_PAD="30:0,60:14,90:0,400:0" WTUNE_STUB_QUIT_AFTER=3000 "$w" >"$t/sc2.txt" 2>&1; local cod2=$?
  local magenta2; magenta2="$("$py" tools/tests/medir_wav.py --tiene ff00ff "$t/pc2.ppm" 2>&1)"
  # La caratula es de 300x200: en su casilla de 96 queda de 96x64 = 6144 puntos de diseño y 24576 píxeles.
  if [ $cod -eq 0 ] && [ $cod2 -eq 0 ] && [ "$(del_informe "$t/rc.txt" fallos)" = 0 ] && [ "$(del_informe "$t/rc2.txt" fallos)" = 0 ] \
     && grep -q "Cover.png': 300x200 -> 96x64" "$t/sc.txt" && [ "$magenta" = 24576 ] \
     && grep -q "a tocar: \[\"$j/Juego Uno\"\]" "$t/sc2.txt" && grep -q "empieza 1 de 1" "$t/sc2.txt"; then
    bien "la caratula entera en la rejilla ($magenta puntos); derecha, A y A reproducen el segundo juego"
  else
    mal "codigos $cod y $cod2; puntos de la caratula: $magenta y $magenta2"; grep -E 'caratula|tocar|WARN|ERROR' "$t/sc.txt" "$t/sc2.txt" | cut -c1-220 | head
  fi
  mv "$t/wtune.cfg.antes" "$t/wtune.cfg"

  prueba "dejando apretada la derecha la cancion avanza deprisa; un toque pasa a la siguiente"
  cp "$t/wtune.cfg" "$t/wtune.cfg.rapido"
  printf 'normalize = no\n' > "$t/wtune.cfg"
  # La cancion floja dura 8 s (uno de verdad, a ocho veces la velocidad).
  # Con la derecha apretada desde el principio, a los 350 ms de verdad (casi
  # 3 s de cancion) empieza a ir cuatro veces mas deprisa: a la tarjeta
  # llegan esos 3 s y la cuarta parte de los otros 5 (unos 750000 bytes).
  WTUNE_STUB_SPEED=8 WTUNE_STUB_REPORT="$t/rf.txt" WTUNE_STUB_PAD="20-9000:14" WTUNE_STUB_QUIT_AFTER=6000 \
    "$w" "$t/flojas/floja.psg" >"$t/sf.txt" 2>&1; cod=$?
  bytes="$(del_informe "$t/rf.txt" audio_bytes)"
  # Y un toque corto, con dos canciones, pasa a la segunda sin avanzar deprisa.
  WTUNE_STUB_SPEED=8 WTUNE_STUB_REPORT="$t/rf2.txt" WTUNE_STUB_PAD="60:14" WTUNE_STUB_QUIT_AFTER=400 \
    "$w" "$m/01 Escala.psg" "$m/02 bajada.vgm" >"$t/sf2.txt" 2>&1; cod2=$?
  if [ $cod -eq 0 ] && [ $cod2 -eq 0 ] && [ "$(del_informe "$t/rf.txt" fallos)" = 0 ] && grep -q 'avance rapido (x4): empieza' "$t/sf.txt" \
     && [ "${bytes:-0}" -gt 600000 ] && [ "${bytes:-9999999}" -lt 900000 ] && grep -q 'termina a los 8.0 s' "$t/sf.txt" \
     && grep -q "empieza 2 de 2: 'Bajada'" "$t/sf2.txt" && ! grep -q 'avance rapido' "$t/sf2.txt"; then
    bien "8 s de cancion en $bytes bytes de sonido (entera son 1411200); con un toque, la siguiente"
  else
    mal "codigos $cod y $cod2, $bytes bytes"; grep -E 'toca|WARN|ERROR' "$t/sf.txt" "$t/sf2.txt" | cut -c1-200 | head
  fi
  mv "$t/wtune.cfg.rapido" "$t/wtune.cfg"

  prueba "las barras del ecualizador en vez de la onda, mientras suena"
  cp "$t/wtune.cfg" "$t/wtune.cfg.antes"
  printf 'skin = WTune Pulse\nvisual = bars\nnormalize = no\n' > "$t/wtune.cfg"
  # La pantalla se saca con la cancion sonando: a ocho veces la velocidad,
  # el segundo y pico de la escala dura bastante mas que 150 sondeos.
  WTUNE_STUB_SPEED=8 WTUNE_STUB_REPORT="$t/rb.txt" WTUNE_STUB_PPM="$t/pb.ppm" WTUNE_STUB_QUIT_AFTER=150 \
    "$w" "$m/01 Escala.psg" >"$t/sb.txt" 2>&1; cod=$?
  local verdes_barras; verdes_barras="$("$py" tools/tests/medir_wav.py --tiene 4ad97a "$t/pb.ppm" 2>&1)"
  printf 'skin = WTune Pulse\nvisual = wave\nnormalize = no\n' > "$t/wtune.cfg"
  WTUNE_STUB_SPEED=8 WTUNE_STUB_PPM="$t/po.ppm" WTUNE_STUB_QUIT_AFTER=150 "$w" "$m/01 Escala.psg" >/dev/null 2>&1
  local verdes_onda; verdes_onda="$("$py" tools/tests/medir_wav.py --tiene 4ad97a "$t/po.ppm" 2>&1)"
  # Una barra llena pinta muchos mas puntos verdes que la linea de la onda.
  if [ $cod -eq 0 ] && [ "$(del_informe "$t/rb.txt" fallos)" = 0 ] && grep -q 'visual=bars' "$t/sb.txt" \
     && [ "${verdes_barras:-0}" -gt $((${verdes_onda:-99999} + 300)) ]; then
    bien "$verdes_barras puntos verdes con las barras, $verdes_onda con la onda"
  else
    mal "codigo $cod: $verdes_barras puntos verdes con las barras y $verdes_onda con la onda"
  fi
  mv "$t/wtune.cfg.antes" "$t/wtune.cfg"

  prueba "WTune Hi-Fi: carátula, instrumentos y cambio a Pulse con el mando"
  cp "$t/wtune.cfg" "$t/wtune.cfg.hifi"
  printf 'skin = WTune Hi-Fi\nnormalize = no\n' > "$t/wtune.cfg"
  "$py" tools/demo.py "$t/hifi"
  WTUNE_STUB_WINDOW=1280x800 WTUNE_STUB_SPEED=4 WTUNE_STUB_PPM="$t/hi.ppm" WTUNE_STUB_QUIT_AFTER=500 "$w" "$t/hifi" >"$t/hi.txt" 2>&1
  local pixels; pixels="$("$py" tools/tests/medir_wav.py --tiene 75f5ff "$t/hi.ppm")"
  WTUNE_STUB_SPEED=8 WTUNE_STUB_PAD="20:6,40:12,60:12,80:12,100:12,120:12,140:12,160:12,180:12,200:12,210:12,220:12,230:14,245:6" WTUNE_STUB_QUIT_AFTER=260 "$w" "$t/hifi" >"$t/hi2.txt" 2>&1
  if grep -q 'cover.png.*96x96' "$t/hi.txt" && [ "${pixels:-0}" -gt 100 ] && grep -qx 'skin = WTune Pulse' "$t/wtune.cfg"; then
    bien "carátula 96x96, visor encendido y selección guardada"
  else
    mal "revisar hi.txt, hi2.txt y hi.ppm"
  fi
  mv "$t/wtune.cfg.hifi" "$t/wtune.cfg"

  prueba "el menu: cambiar el idioma, quitar la carpeta y salir"
  # START abre el menu; abajo x8 hasta «Idioma» y A; START lo cierra y lo
  # vuelve a abrir; abajo x2 hasta «Quitar» y A; START, abajo x11 hasta
  # «Salir» (ya sin «Quitar») y A.
  WTUNE_STUB_SPEED=20 WTUNE_STUB_REPORT="$t/r9.txt" \
    WTUNE_STUB_PAD="30:6,40:12,50:12,60:12,70:12,80:12,90:12,100:12,110:12,120:0,130:6,140:6,150:12,160:12,170:0,190:6,200:12,210:12,220:12,230:12,240:12,250:12,260:12,270:12,280:12,290:12,300:12,310:0" \
    WTUNE_STUB_QUIT_AFTER=5000 LC_ALL=es_ES.UTF-8 "$w" >"$t/s9.txt" 2>&1; cod=$?
  sondeos="$(del_informe "$t/r9.txt" sondeos)"
  if [ $cod -eq 0 ] && [ "${sondeos:-9999}" -lt 340 ] && grep -q 'idioma de la pantalla: En' "$t/s9.txt" \
     && grep -q "carpeta de musica quitada de la biblioteca: '$casa/Musica'" "$t/s9.txt" \
     && grep -qx 'language = en' "$t/wtune.cfg" && ! grep -q '^music = ' "$t/wtune.cfg" && [ -f "$casa/Musica/01 Escala.psg" ]; then
    bien "en ingles, sin la carpeta (que en el disco sigue) y cerrado desde el menu al sondeo $sondeos"
  else
    mal "codigo $cod, sondeos $sondeos"; grep -E 'hojeo|idioma|WARN|ERROR' "$t/s9.txt" | cut -c1-200 | head; cat "$t/wtune.cfg"
  fi

  printf '\n'
  prueba "Player.sh abre sin carpeta ni sonido y Menu.sh fuerza biblioteca"
  cp Player.sh Menu.sh "$t/"
  printf 'startup = menu\n' > "$t/wtune.cfg"
  WTUNE_STUB_QUIT_AFTER=50 WTUNE_STUB_REPORT="$t/directo.txt" "$t/Player.sh" >"$t/player.log" 2>&1
  printf 'startup = player\n' > "$t/wtune.cfg"
  WTUNE_STUB_QUIT_AFTER=50 "$t/Menu.sh" >"$t/menu.log" 2>&1
  if grep -q 'vista inicial: Sonando' "$t/player.log" && grep -q 'vista inicial: Biblioteca' "$t/menu.log" && grep -qx 'audio_bytes=0' "$t/directo.txt"; then
    bien "cada acceso abre la pantalla correcta"
  else
    mal "revisar player.log y menu.log"
  fi

  prueba "inicio directo con music/ carga la lista y espera a A"
  mkdir -p "$t/music"
  cp "$m/01 Escala.psg" "$t/music/"
  WTUNE_STUB_QUIT_AFTER=50 WTUNE_STUB_REPORT="$t/parado.txt" "$w" >"$t/parado.log" 2>&1
  WTUNE_STUB_QUIT_AFTER=90 WTUNE_STUB_PAD="30:0" WTUNE_STUB_REPORT="$t/tocando.txt" "$w" >"$t/tocando.log" 2>&1
  if grep -q 'vista inicial: Sonando' "$t/parado.log" && grep -q 'lista hecha: 1 entrada' "$t/parado.log" && grep -qx 'audio_bytes=0' "$t/parado.txt" && grep -q 'empieza 1 de 1' "$t/tocando.log" && [ "$(del_informe "$t/tocando.txt" audio_bytes)" -gt 0 ]; then
    bien "una pista en espera y reproducción al pulsar A"
  else
    mal "revisar parado.log y tocando.log"
  fi

  prueba "F11 cambia el modo y conserva la preferencia al reiniciar"
  printf 'fullscreen = yes\nstartup = player\n' > "$t/wtune.cfg"
  WTUNE_STUB_F11=1 WTUNE_STUB_QUIT_AFTER=60 WTUNE_STUB_REPORT="$t/f11.txt" "$w" >"$t/f11.log" 2>&1
  WTUNE_STUB_QUIT_AFTER=50 WTUNE_STUB_REPORT="$t/reabrir.txt" "$w" >"$t/reabrir.log" 2>&1
  if grep -qx 'fullscreen = no' "$t/wtune.cfg" && grep -qx 'win_flags=0x20' "$t/f11.txt" && grep -qx 'win_flags=0x20' "$t/reabrir.txt"; then
    bien "ventana redimensionable guardada"
  else
    mal "no se recuperó la ventana"
  fi
  prueba "soltar varias carpetas con espacios carga una cola temporal"
  mkdir -p "$t/Disco A/sub" "$t/Disco B" "$t/Vacia"
  cp "$m/01 Escala.psg" "$t/Disco A/sub/"
  cp "$m/02 bajada.vgm" "$t/Disco B/"
  cp "$t/wtune.cfg" "$t/antes-drop.cfg"
  WTUNE_STUB_DROP="$t/Disco A" WTUNE_STUB_DROP2="$t/Disco B" WTUNE_STUB_QUIT_AFTER=180 WTUNE_STUB_REPORT="$t/drop.txt" "$w" >"$t/drop.log" 2>&1
  if grep -q 'Lista soltada: 2 pistas' "$t/drop.log" && grep -q 'empieza 1 de 2' "$t/drop.log" && [ "$(del_informe "$t/drop.txt" audio_bytes)" -gt 0 ] && cmp -s "$t/antes-drop.cfg" "$t/wtune.cfg"; then
    bien "reproducción inmediata sin modificar la biblioteca"
  else
    mal "falló la carga de carpetas"
  fi
  prueba "una carpeta vacía no interrumpe la canción"
  WTUNE_STUB_DROP="$t/Vacia" WTUNE_STUB_QUIT_AFTER=160 WTUNE_STUB_REPORT="$t/vacia.txt" "$w" "$m/02 bajada.vgm" >"$t/vacia.log" 2>&1
  if grep -q 'se conserva la lista' "$t/vacia.log" && [ "$(del_informe "$t/vacia.txt" audio_bytes)" -gt 30000 ] && grep -q '1 cancion(es) empezadas' "$t/vacia.log"; then
    bien "se mantuvo el audio"
  else
    mal "se interrumpió la reproducción"
  fi

  if [ "$PRUEBAS_MAL" -eq 0 ]; then
    ok "$PRUEBAS_OK prueba(s) pasadas, ninguna fallada"
  else
    fallo "$PRUEBAS_MAL prueba(s) falladas de $((PRUEBAS_OK + PRUEBAS_MAL))"
  fi
}

case "${1:-release}" in
  release) comprobar_herramientas; compilar release; montar_dist ;;
  debug)   comprobar_herramientas; compilar debug ;;
  test)    comprobar_herramientas; compilar release; probar ;;
  limpiar)
    paso "Limpiando"
    rm -rf "$RAIZ/target" "$RAIZ/dist" "$RAIZ/tools/sdl3-stub/libSDL3.so.0"
    ok "target/, dist/ y la SDL de mentira, borrados"
    ;;
  *) fallo "orden desconocida: '$1'. Usa: release (por omision), debug, test o limpiar" ;;
esac
