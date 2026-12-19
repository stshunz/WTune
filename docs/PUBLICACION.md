# Preparar GitHub

Extrae el ZIP, abre una terminal dentro de WTune y revisa [NOTICE.md](../NOTICE.md). La propuesta usa un repositorio privado para la revisión inicial. No incluye credenciales. Necesitas Git y, para el último comando, GitHub CLI con una cuenta autenticada.

```bash
git init -b main
git add .
git status --short
git diff --cached --stat
```

Comprueba que se incluyen .github, Cargo.lock, vendor/jpeg-decoder y las capturas. Revisa los archivos antes de enviarlos. Si el descompresor perdió los permisos de Linux, ejecuta

```bash
git update-index --chmod=+x native/build.sh compilar.sh Menu.sh Ventana.sh Player.sh appimage/AppRun appimage/build.sh tools/tests/audio.sh tools/tests/raton.sh tools/auditar_vgm.py
```

Para crear un repositorio nuevo después de revisar los cambios, ejecuta

```bash
git commit -m "WTune para Linux con reproductor, conversión y diagnóstico VGM"
gh repo create WTune --private --source=. --remote=origin --push
```

Si ya tienes un repositorio remoto vacío, sustituye la última orden por `git remote add origin URL_DEL_REPOSITORIO` y `git push -u origin main`. Si ya contiene trabajo anterior, integra los archivos en una rama de ese repositorio y revisa las diferencias.

Antes de hacerlo público, resuelve los puntos de NOTICE, revisa el resultado de Actions y prueba el AppImage en un equipo limpio. Publica el binario, su suma SHA-256 y el código correspondiente en Releases. No subas el directorio personal del AppImage.
