#!/usr/bin/env bash
DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)" || exit 1
exec "$DIR/wtune" --player --windowed "$@"
