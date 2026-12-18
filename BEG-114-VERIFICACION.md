# BEG-114 — Verificación (replay por niveles desde los fixtures)

- Base: `347d65a` · Rama: `fix/beg-114-replay` (worktree `beg-114`, sin push)
- Commits: `cdc477f feat(beg-114): replay por niveles y cruce de contadores`,
  `818b109 test(beg-114): cruce AC3 y mutación semántica en verificación`
  y este commit de documentación.
- Referencia previa: `bash lab/105-sesion-fixture/verificar_beg105.sh`
  en verde sobre la base (salida 0, «BEG-105 OK») antes de tocar código.

## Veredicto por AC

### AC1 — Nivel por evento, sin disfrazar el artefacto ✅

La salida (`resultado-reproduccion.json`, schema
`begira.sesion-reproduccion/1`) etiqueta cada evento con
`nivel_alcanzado` ∈ {`validacion_de_artefacto`, `replay_semantico`,
`replay_funcional`}, sus tres veredictos por nivel y
`replay_funcional.alcanzado=false` siempre en este arnés. Resumen
del fixture real: 1 artefacto + 3 semántico + 0 funcional, PASS,
4 eventos, 8 checks (4 de veredicto + 4 de nivel honesto).

| seq | evento | nivel | semántico |
|---|---|---|---|
| 1 | `puerta-pura-capturada` | `validacion_de_artefacto` | no alcanzado (declarado, abajo) |
| 2 | `hallazgo-exportado-beg058` | `replay_semantico` | `gesto_observado()` VALIDO |
| 3 | `escenario-vinculado-beg058` | `replay_semantico` | `validar_vinculo()` VALIDO |
| 4 | `regresion-beg058` | `replay_semantico` | `validar_vinculo()` PASS (solo vínculo) |

La declaración del resultado dice expresamente que la validación
de artefacto «nunca se presenta como reproducción de comportamiento».

### AC2 — Mutación en regla de producción hace fallar el semántico ✅

Paso 7 de `verificar_beg105.sh`: mutación temporal en
`validar_vinculo()` de `lab/026-regresion/run_regression.py`
(identidad `fijado != hallazgo.get("id")` → `==`, único golpe).
Resultado observado, con el artefacto del seq 3 intacto
(`validacion_de_artefacto.coincide=true`):

```
veredicto=DIVERGENCIA … primer_divergente=(3, 'escenario-vinculado-beg058',
  'replay_semantico', 'payload.vinculo (validar_vinculo)')
primer_evento_divergente: … motivos: ["identidad_no_coincidente: el escenario
  fija 'finding-658820-…' y el hallazgo exportado es 'finding-658820-…'"]
```

Restauración: backup previo, `trap` en `cleanup()` y re-verificación
(`cmp` + sha256 `8a70454df8f0…` antes/después idénticos), tras lo
cual la reproducción vuelve a PASS (código 0). `git diff` sobre
`run_regression.py` queda vacío: producción intacta.

### AC3 — Cruce de contadores en el nivel artefacto ✅

`reproducir_puerta` exige, con estado `ok` y 0 fallidas/bloqueadas,
`aprobadas==ejecutadas==planificadas` en declarados, en sumas por
fichero y por fichero. Paso 6: copia con `aprobadas=ejecutadas=40`
y `planificadas=53` (sumas coherentes con lo declarado, huella
actualizada) → `DIVERGENCIA` en seq 1, campo
`payload.niveles.puro.cruce_contadores`, nivel
`validacion_de_artefacto`. Las 13 planificadas nunca ejecutadas ya
no pasan aunque las sumas cuadren.

### AC4 — Semántico reutilizando producción, sin copias ✅ (con declaraciones)

`reproducir_sesion.py` importa en proceso
`lab/026-regresion/run_regression.py` (vía `importlib`, sin lanzar
su `main` ni Playwright) y llama las mismas funciones que el
ejecutor BEG-058 usa para emitir su veredicto previo:
`gesto_observado()` (seq 2) y `validar_vinculo()` (seq 3 y vínculo
embebido del seq 4). Sin reimplementación en el arnés.

Declarado por criterio, sin simular:

- **Puerta (seq 1): semántico no alcanzado.** La regla vive inline
  en `ejecutarNivel()` de `lab/042-puertas/run-puertas.mjs`, sin
  exportación (`main()` corre al cargar) y acoplada a lanzar
  `node --test`/cargo; reutilizarla exige extraerla de producción.
  La puerta pura verde del paso 5 es referencia del estado actual,
  no replay del fixture.
- **Hallazgo Rust: no invocado.** `validate_provenance_json`
  (`src/findings.rs`) es reutilizable vía `begira finding draft`
  (BEG-108), pero este arnés es puro sin binario ni subprocesos;
  se declara en la salida del seq 2. El criterio ejercitado es
  `gesto_observado()` (espejo Python que BEG-058 mantiene de
  `ObservedGesture::from_channel_str`).
- **Funcional (seq 4 checks/PASS y todo navegador): fuera de
  alcance** (BEG-026/BEG-058), etiquetado no alcanzado.

## DoD ✅

Fixture BEG-105 reproducido etiquetado por niveles (PASS, 4 eventos),
mutación de regla fallando el nivel semántico (seq 3, artefacto
intacto, revertida) y `verificar_beg105.sh` en verde completo:
pasos 1 recaptura idéntica, 2 PASS, 3 divergencia seq 4 (artefacto),
4 rechazos previos (código 2), 5 puerta pura código 0, 6 cruce AC3
(código 1, seq 1), 7 mutación (código 1, seq 3) + restauración +
PASS. Códigos 0/1/2 conservados.

**Qué cambió respecto a la verificación anterior y por qué:**
checks 4→8 (nuevos checks de nivel honesto, AC1), asserts de nivel
en los pasos 2–3, y pasos 6–7 nuevos (AC3 y AC2/AC4). Nada del
comportamiento previo (recaptura, rechazo, divergencia, puerta
pura) se relajó.

## Comandos

```bash
export TMPDIR="$PWD/.tmp-beg114"   # /tmp al 100 %; temporal en el worktree
bash lab/105-sesion-fixture/verificar_beg105.sh   # salida 0
python3 lab/105-sesion-fixture/reproducir_sesion.py  # PASS, resumen_niveles 1/3/0
```

Sin push, sin tocar `begira-home` ni producción
(`run_regression.py` restaurado byte a byte).
