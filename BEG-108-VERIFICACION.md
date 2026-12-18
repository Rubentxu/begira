# BEG-108 — Verificación: validar la procedencia completa en las evidencias exportadas

Base `abb86ae`, rama `fix/beg-108-procedencia`. Sin push y sin tocar
`begira-home`. Superficie real localizada: la exportación de hallazgos
(`GET /findings/export` y CLI `finding show`, BEG-025/BEG-053/BEG-088)
en `src/findings.rs` + `src/serve.rs`, y la reproducción de un hecho
guardado (`finding draft`, BEG-027) en `src/main.rs`. Se reutilizan los
ejes actor/medio/gesto de BEG-088 (misma regla única
`ObservedGesture::from_channel_str`) y la distinción de versiones de
BEG-053 (`build`/`begira_version` frente a `app_version`).

## Mecanismo

- `findings::validate_provenance(&SavedFinding)` (exportación) y
  `findings::validate_provenance_json(texto)` (importación) devuelven un
  `ProvenanceVerdict` (`completa` | `parcial` | `invalida` + motivos
  cerrados), siempre como objeto **separado** del artefacto:
  `{"schema":"begira.procedencia/1",...,"artefacto_intacto":true}`.
  La validación no escribe nada (AC3).
- Núcleo invalidante: identidad, `build`, canal reconocido y coherente
  con los ejes explícitos, actor/medio/gesto presentes y en vocabulario,
  instante `created_at_ms > 0`, `begira_version == build` si ambas, y
  canal de `hechos` igual al del sobre si el fragmento está presente.
- Parcial declarable (no se inventa): `version_del_sujeto_no_declarada`
  (`app_version` ausente/nula) y `begira_version_ausente`.
- `GET /findings/export?format=procedencia` (CLI
  `finding show --format procedencia`) emite el veredicto calculado sobre
  el artefacto tal cual está persistido (`FindingStore::read_artefact`),
  sin pasar por `from_json`: un artefacto roto se declara `invalida` con
  motivos en vez de un corrupto genérico, y su fichero no se toca.
  Los formatos `json`/`md` conservan su comportamiento (el artefacto y
  el informe de siempre); el Markdown añade la línea
  `Procedencia de la exportación: completa|parcial|invalida (motivos: …)`.
- `finding draft` valida el artefacto crudo antes de reproducir: si el
  veredicto es `invalida`, sale 1 declarando
  `procedencia_invalida <id> (motivos: …)`, sin borrador y con el
  fichero intacto. La parcialidad no bloquea ni se completa.

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (exportación exige/emite procedencia completa o declara parcial) | Cumple | `validate_provenance` + línea en Markdown; unit `provenance_verdict_complete_partial_and_broken` (completa con `app_version`, parcial `version_del_sujeto_no_declarada` sin ella) |
| AC2 (importación/reproducción: contradictoria o ausente invalida, sin deducción) | Cumple | `validate_provenance_json` no deriva ejes (unit `provenance_verdict_over_artefact_never_derives_or_rewrites`: sin ejes → `actor_ausente`…, actor contradictorio → `canal_no_coincide_con_actor_medio_gesto`, `begira_version`≠`build` → `begira_version_no_coincide`); puerta en `draft` (integración abajo) |
| AC3 (el JSON original jamás se borra ni reescribe) | Cumple | El veredicto es un objeto aparte y la validación no escribe; integración compara los bytes del fichero roto antes/después; demo manual con sha256 idéntico (abajo) |
| DoD (caso completo y caso roto con invalidación declarada) | Cumple | Integración `provenance_verdict_export_draft_gate_and_artefact_intact` (servidor real sin PTY + CLI `show`/`draft`) y demo manual citada |

## Comandos y recuentos

Perfil ligero (`--no-default-features --locked`, el de BEG-098; en este
entorno `TMPDIR=/dev/shm/b108tmp` porque `/tmp` está al 100 % y la ruta
del worktree supera el límite de socket Unix, y `CARGO_TARGET_DIR`
propio del worktree porque el compartido reutilizaba binarios de otros
agentes):

- `cargo test --locked --no-default-features --bin begira findings::`
  → **11/11 ok** (9 previos + 2 nuevos de BEG-108).
- `cargo test --locked --no-default-features --test findings_journey`
  → **3/3 ok** (2 previos PTY + 1 nuevo BEG-108).
- `cargo test --locked --no-default-features --test proposal_journey --test parity_cli`
  → **2/2 + 9/9 ok**. Las fixtures manuales de `proposal_journey`
  escribían artefactos sin ejes (forma anterior a BEG-088); ahora
  emiten los ejes coherentes con su `channel` según la regla de BEG-088
  (mismas aserciones; solo cambia la forma del artefacto semilla).
- `node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro`
  → **53/53 ok**, 0 fallidas, 0 bloqueadas.
- `cargo fmt --check`: la base ya diverge de rustfmt en todo el repo
  (diffs preexistentes en ficheros no tocados); no se aplica fmt por
  tarea para no reformatear lo ajeno. Sin warnings nuevos (los 2 del
  perfil ligero son preexistentes en `guide.rs`/`pressure.rs`).

Demo manual (binario real, servidor sin PTY, dos artefactos semilla):

```
sha256 roto antes: a66d780faee2973357077994ef856a79637f4b22135aedbbce3f594124410c6c
show finding-111111-1-0 exit=0: {"schema":"begira.procedencia/1","id":"finding-111111-1-0","veredicto":"completa","completa":true,"motivos":[],"avisos":[],"artefacto_intacto":true}
show finding-222222-1-0 exit=0: {"schema":"begira.procedencia/1","id":"finding-222222-1-0","veredicto":"invalida","completa":false,"motivos":["canal_no_coincide_con_actor_medio_gesto"],"avisos":[],"artefacto_intacto":true}
md: - Procedencia de la exportación: completa
sha256 roto despues: a66d780faee2973357077994ef856a79637f4b22135aedbbce3f594124410c6c
draft roto exit=1: begira finding draft: procedencia_invalida finding-222222-1-0 (motivos: canal_no_coincide_con_actor_medio_gesto) — el hecho no se reproduce; el artefacto queda intacto
propuestas: (sin directorio)
draft bueno exit=0
propuestas: ['proposal-b5a558a1ec8b4741.json']
```

## Límites declarados

- La carga legada de BEG-088 (`from_json` deriva los ejes si faltan los
  tres) **se conserva** para listar/mostrar hallazgos antiguos; lo que
  BEG-108 cambia es que esa deducción ya no vale como procedencia al
  importar/reproducir: el veredicto sobre el artefacto los declara
  ausentes y `draft` no reproduce esos ficheros pre-BEG-088 (antes los
  reproducía derivando). Es el cambio deliberado de AC2.
- `format=json`/`md` sobre un artefacto con la procedencia rota siguen
  rechazando como hasta ahora (`finding_corrupt` vía carga); el detalle
  por motivos vive en `format=procedencia` y en `draft`.
- La parcialidad por versión del sujeto no bloquea `draft` (AC1 ofrece
  «parcial o rechazo» y AC2 invalida el núcleo actor/canal/instante);
  la versión jamás se inventa en ningún caso.
- El ejecutor de laboratorio de BEG-058 (`lab/026-regresion/`) no se ha
  modificado: consume la exportación `json` sin cambios (su forma no
  cambia); la validación unificada vive en el producto y aquí se
  ejercita por HTTP/CLI reales.
- No se ha corrido la suite completa en perfil distribución
  (wasmtime): presupuesto acotado a puerta pura + módulos tocados
  (`findings`, `findings_journey`, `proposal_journey`, `parity_cli`),
  todo en perfil ligero.
