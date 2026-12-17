# Puertas de prueba Node (BEG-042)

Los 58 casos de `extension/tests/*.test.mjs` se dividen en dos niveles
declarados en [`puertas.json`](puertas.json), sin recortar ninguno:

| Nivel | Casos | Necesita binario |
|---|---|---|
| puro | 42 | no |
| integración | 16 | sí (`begira tab-host` real) |

Los ficheros íntegramente puros son `atspi-guide`, `ax-inspect`,
`content`, `style-inspect` y `webmcp-content`. Los ficheros mixtos son
`background` (2 puros + 7 de integración), `web-delegate` (3 + 5) y
`webmcp` (1 + 4); la selección por nivel se hace por nombre de caso
según el manifiesto.

Antes de ejecutar cada nivel, el ejecutor descubre los nombres
reales de los casos que registra cada fichero del nivel y los
compara con la unión puro+integración declarada para ese fichero
en el manifiesto, además de comprobar que no haya ficheros
`*.test.mjs` fuera del manifiesto. El descubrimiento carga cada
fichero con el preload
[`descubrir-nombres.mjs`](../../lab/042-puertas/descubrir-nombres.mjs)
bajo `--import`: envuelve `test`/`it`, anota cada nombre registrado
y los registra como omitidos, sin ejecutar ningún cuerpo. Si un
caso se añade, se renombra o se borra sin actualizar el manifiesto
—o aparece un fichero nuevo—, la corrida se marca fallida con
código 1 y un mensaje que nombra la divergencia, antes de ejecutar
el nivel: ni siquiera el conteo ejecutado llega a aprobar una
adición no declarada. El conteo por fichero tras la ejecución se
sigue comprobando como segunda guarda. Verificado en Node v25.9.0:
filtrar con `--test-name-pattern` o `--test-skip-pattern` no
enumera los casos omitidos en la salida TAP de esta versión, por
eso el descubrimiento captura el registro en tiempo de carga.

## Comandos (desde la raíz del repo)

```sh
# Puro + integración. La integración comprueba el binario una vez:
node lab/042-puertas/run-puertas.mjs

# Solo el nivel rápido (funciona sin compilar el host):
node lab/042-puertas/run-puertas.mjs --nivel puro

# Caso sin host: la integración termina bloqueada al instante,
# sin compilar nada ni esperar por caso:
node lab/042-puertas/run-puertas.mjs --sin-host

# Cinco corridas del mismo cambio (comparación por nivel):
node lab/042-puertas/run-puertas.mjs --veces 5
```

Códigos de salida: `0` todo lo ejecutado aprueba; `1` fallo real o
divergencia con el manifiesto detectada en el descubrimiento (el
primer fallo útil detiene la corrida: si falla el nivel puro, la
integración ni siquiera arranca); `2` integración bloqueada por host
ausente (ningún caso del nivel cuenta como fallo ni como éxito).

El binario se resuelve una sola vez por corrida: `BEGIRA_BIN` si está
fijado; si no, `target/debug/begira`; si no, el target-dir que declara
`cargo metadata`. Los tests dependientes también comprobaban el
binario una vez por proceso a través de
[`host-bin.mjs`](host-bin.mjs).

Cada corrida guarda por nivel número de pruebas, bloqueos y duración
en `lab/042-puertas/corridas.jsonl`, y sustituye
`lab/042-puertas/ultima-corrida.json`. La compilación fría y caliente
de Rust se mide por separado con:

```sh
node lab/042-puertas/medir-compilacion.mjs --con-test
```

Los números guardados son de la máquina donde se corrió (declarado en
cada informe), no tiempos de referencia de otra máquina.
