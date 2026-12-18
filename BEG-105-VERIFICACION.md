# BEG-105 — Verificación: sesión capturada como fixture determinista

Base `abb86ae`, rama `fix/beg-105-fixture`. Reproducible con
`bash lab/105-sesion-fixture/verificar_beg105.sh` (temporal dentro
de `lab/105-sesion-fixture/`, no en `/tmp`). Formato y mecanismo en
[`lab/105-sesion-fixture/README.md`](lab/105-sesion-fixture/README.md);
evidencia máquina en
[`lab/105-sesion-fixture/resultado-reproduccion.json`](lab/105-sesion-fixture/resultado-reproduccion.json).

## Veredicto por AC/DoD

| Criterio | Veredicto | Evidencia |
|---|---|---|
| AC1: sesión exportada reproducida desde fixture versionado, sin navegador real, mismo veredicto registrado | **PASS** (alcance declarado abajo) | `reproducir_sesion.py` (stdlib puro, `navegador_lanzado=false`) sobre `sesion-fixture.json` (`begira.sesion-fixture/1`): 4/4 eventos coinciden y global reproducido `PASS` == registrado `PASS`, salida 0 |
| AC2: diferencia declarada con el primer evento divergente, sin alterar el fixture | **PASS** | Copia mutada (evento 4, `checks[3].ok=false`, huella actualizada): `DIVERGENCIA`, `primer_evento_divergente={seq:4, id:regresion-beg058, campo:"payload.checks[3].ok ('huella del documento inicial idéntica en dos perfiles limpios')", esperado:PASS, obtenido:FAIL}`, eventos 1–3 coinciden, salida 1; sha256 del fixture original idéntico antes/después |
| AC3: fixture declara origen, versión y canal por evento; incompleto rechazado antes de ejecutar | **PASS** | Los 4 eventos declaran `origen{ruta,selector,sha256_fichero_fuente}`, `version` y `canal{actor,medio,gesto}` BEG-088. 4 casos incompletos (sin versión, sin `canal.gesto`, sin origen, payload manipulado sin actualizar `huella_payload`) → `RECHAZADO_INCOMPLETO`, `eventos_ejecutados=0`, salida 2 en los cuatro |
| DoD: reproducción de sesión real capturada + divergencia provocada, con evidencia en el repo | **PASS** | Captura real de hoy: corrida pura 53/53 versionada en `lab/105-sesion-fixture/capturas/puerta-pura-capturada.json` + pareja hallazgo/escenario/regresión real BEG-058 de `lab/026-regresion/`; divergencia provocada en el paso 3 de `verificar_beg105.sh`; recaptura byte a byte idéntica al fixture versionado (`cmp`) |

## Comandos y recuentos observados

```bash
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro \
  --informe lab/105-sesion-fixture/capturas/puerta-pura-capturada.json
# BEG-042 corrida 1 — nivel=puro
# puro: estado=ok planificadas=53 ejecutadas=53 aprobadas=53
#       fallidas=0 bloqueadas=0 (8 ficheros, generado_en 2026-12-18T15:11:22.730Z)
python3 lab/105-sesion-fixture/capturar_sesion.py
# fixture_id=beg105-sesion-puerta-026-058-1 eventos=4 veredicto_registrado_global=PASS
python3 lab/105-sesion-fixture/reproducir_sesion.py   # salida 0
# veredicto=PASS eventos=4 primer_divergente=None navegador_lanzado=false
bash lab/105-sesion-fixture/verificar_beg105.sh       # salida 0, pasos 1–5 OK
```

- Reproducción compatible: seq 1 `puerta-pura-capturada` PASS→PASS,
  seq 2 `hallazgo-exportado-beg058` VALIDO→VALIDO, seq 3
  `escenario-vinculado-beg058` VALIDO→VALIDO, seq 4
  `regresion-beg058` PASS→PASS. Checks del resultado de
  reproducción: 4/4. Payload de regresión embebido: 11 checks,
  11 ok, `hallazgo.sin_cambios=true`.
- Fixture versionado sha256:
  `b5189e516be029b90287198f16b1e515fd71ce75410d9538b2ab65e222430bfa`
  (antes == después en el resultado y por `sha256sum` externo en el
  script). Huellas de payload por evento:
  `b9877b04029da2b441b787aa99ab3201f33b2ce40c6d52747c20ecfb8f0b55a0` (seq 1),
  `bfa0151d6b351bff4fd8bfcba5748df69072025b8323bf39274c3258a7705d8b` (seq 2),
  `36b918e8843151085bfbc3126e70d385d83fa34f1b062ea2623f3d73ded3f9b2` (seq 3),
  `0f2364c3d912d7811fddbe394dbd683bf7215e7c7905e9abf1ade4977724dfd6` (seq 4).
- Fuentes al capturar (sha256 del fichero):
  puerta capturada `5d411745c7f8141cb31b93b86d3f051ed07d0e336f8c35530a866ee870e63205`,
  hallazgo `abd4b6ecb3f4d13499fbdd4b4eea17ef309a928efdd587d3f63fcdd3c080006c`,
  escenario `5fb497bf5c568ca81c3f98a35faac434f34f012b5b78d818545b44b989d5c30c`,
  resultado de regresión `2bfc13d37a53ae6d7c114f508cf3a0006ffdd7fe461184d9dc5b3f2f68d9a45d`.
- Rechazos previos (todos salida 2, `eventos_ejecutados=0`):
  `evento[1]: sin_version`; `evento[0]: canal_gesto_no_reconocido:None`;
  `evento[2]: sin_origen`;
  `evento[1]: huella_payload_no_coincide_con_el_payload`.
- Referencia en el paso 5 del script: puerta pura actual verde
  53/53 (`--sin-registro`, no escribe `corridas.jsonl`), salida 0.
  Sin cambios en Rust ni en `lab/026-regresion/` ni en
  `lab/042-puertas/`: solo se añaden ficheros nuevos.

## Límites declarados (no simulados)

- **No existe exportación de sesión completa en el producto**
  (búsqueda en `src/`: la exportación es por hallazgo,
  `begira.finding/1`). El fixture compone categorías ya exportadas
  —puerta BEG-042, hallazgo/escenario/regresión BEG-058— enlazadas
  por identidad, paso y actor/medio/gesto como en BEG-058; es el
  alcance mínimo honesto definido para esta tarea. Cuando haya
  exportación nativa de sesión, el formato deberá migrar a ella.
- La reproducción es **pura sobre los payloads capturados**: no
  reejecuta la puerta ni abre el navegador de BEG-026/BEG-058. Por
  eso AC1 «sin navegador real» se cumple por construcción, pero
  este replay no prueba que las páginas sigan comportándose igual;
  esa evidencia sigue siendo el ejecutor con navegador de BEG-058.
- El evento puerta es una captura real de hoy (53/53), pero su
  canal es **derivado** con la regla única del repo para
  `operator` (operator/terminal/teclado): la puerta no registra
  gesto observado.
- El hallazgo/regresión embebidos son los artefactos sintéticos de
  laboratorio de BEG-058 (caso `locate-project`/paso
  `confirm-folder`, fingerprint `finding-658820-1797583944292619291-0`,
  corrida de regresión registrada en la revisión `b85c5aa`), no un
  defecto de campo ni una corrida de navegador nueva.
- `/tmp` estaba al 100% en este entorno: captura y verificación
  usaron `TMPDIR`/temporales dentro del worktree; no se borró nada
  ajeno.
