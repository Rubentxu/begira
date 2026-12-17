#!/usr/bin/env bash
# BEG-007 — Registra el anfitrión Native Messaging de Begira para
# Chromium en Linux (solo nivel de usuario, sin sudo):
#   ~/.config/google-chrome/NativeMessagingHosts/com.begira.tab.json
#   ~/.config/chromium/NativeMessagingHosts/com.begira.tab.json (si existe el perfil)
#
# Uso:
#   cargo build --release
#   extension/install-host.sh [--bin RUTA_BEGIRA] [--extension-id ID]
#
# Sin --extension-id se escribe un marcador visible que Chromium
# rechazará hasta sustituirlo por el ID real (chrome://extensions,
# modo desarrollador, «Cargar extensión descomprimida» sobre esta
# carpeta extension/). El script imprime el paso exacto.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN=""
EXT_ID="${BEGIRA_EXTENSION_ID:-}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bin) BIN="${2:?--bin necesita una ruta}"; shift 2 ;;
    --extension-id) EXT_ID="${2:?--extension-id necesita un ID}"; shift 2 ;;
    -h|--help) sed -n '2,16p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "install-host: argumento no reconocido: $1 (usa --help)" >&2; exit 2 ;;
  esac
done

if [[ -z "$BIN" ]]; then
  BIN="$(command -v begira || true)"
fi
if [[ -z "$BIN" || ! -x "$BIN" ]]; then
  for candidate in "$SCRIPT_DIR/../target/release/begira" "$SCRIPT_DIR/../target/debug/begira"; do
    if [[ -x "$candidate" ]]; then BIN="$candidate"; break; fi
  done
fi
if [[ -z "$BIN" || ! -x "$BIN" ]]; then
  echo "install-host: no encuentro un binario begira ejecutable." >&2
  echo "  Igualo uno: cargo build --release   (o pasa --bin RUTA)" >&2
  exit 1
fi
# Chromium exige ruta absoluta en el manifiesto del anfitrión.
BIN="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"

if [[ -n "$EXT_ID" ]]; then
  ALLOWED_ORIGIN="chrome-extension://$EXT_ID/"
else
  ALLOWED_ORIGIN="chrome-extension://REPLACE-WITH-EXTENSION-ID/"
  echo "install-host: SIN --extension-id: quedará un marcador que debes sustituir." >&2
fi

write_manifest() {
  local dir="$1"
  mkdir -p "$dir"
  local out="$dir/com.begira.tab.json"
  if command -v python3 >/dev/null 2>&1; then
    BEGIRA_BIN="$BIN" ALLOWED_ORIGIN="$ALLOWED_ORIGIN" python3 - "$out" <<'PY'
import json, os, sys
manifest = {
    "name": "com.begira.tab",
    "description": "Begira: compartir en lectura solo la pestaña elegida (Native Messaging).",
    "path": os.environ["BEGIRA_BIN"],
    "type": "stdio",
    "allowed_origins": [os.environ["ALLOWED_ORIGIN"]],
}
with open(sys.argv[1], "w", encoding="utf-8") as fh:
    json.dump(manifest, fh, indent=2)
    fh.write("\n")
PY
  else
    # Sin python3: escape mínimo de comillas y barras invertidas.
    local esc_bin="${BIN//\\/\\\\}"; esc_bin="${esc_bin//\"/\\\"}"
    local esc_origin="${ALLOWED_ORIGIN//\\/\\\\}"; esc_origin="${esc_origin//\"/\\\"}"
    printf '{\n  "name": "com.begira.tab",\n  "description": "Begira: compartir en lectura solo la pestaña elegida (Native Messaging).",\n  "path": "%s",\n  "type": "stdio",\n  "allowed_origins": ["%s"]\n}\n' \
      "$esc_bin" "$esc_origin" > "$out"
  fi
  chmod 0644 "$out"
  echo "instalado: $out  (path=$BIN)"
}

write_manifest "$HOME/.config/google-chrome/NativeMessagingHosts"
if [[ -d "$HOME/.config/chromium" ]]; then
  write_manifest "$HOME/.config/chromium/NativeMessagingHosts"
fi

if [[ -z "$EXT_ID" ]]; then
  cat >&2 <<'EOF'
install-host: paso siguiente (obligatorio para que Chrome acepte el anfitrión):
  1. Abre chrome://extensions y activa «Modo de desarrollador».
  2. «Cargar extensión descomprimida» → elige la carpeta extension/ de este repo.
  3. Copia el ID (32 letras) y reejecuta:
       extension/install-host.sh --extension-id <ID>
  4. Recarga la extensión si Chrome la tenía abierta.
EOF
fi
echo "install-host: listo. Prueba: abre una pestaña http(s), pulsa el icono de Begira y «Compartir esta pestaña»."
