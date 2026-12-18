# BEG-141 — Verificación: proyección semántica mínima autorizada para la inferencia

- Base: `9126283` · Rama: `feat/beg-141-proyeccion`
  (worktree `beg-141`; sin push; `begira-home` y otros
  worktrees intactos; `src/decision_compare.rs` solo leído
  y `src/system2.rs` intacto).
- Commit de código: `772177e feat(beg-141): proyección
  semántica mínima autorizada por sesión para inferencia`,
  y este commit de documentación.
- Entorno: `rustc 1.99.0 (b940084d7 2026-09-28)`,
  Linux 7.3.6-ogc4.1.fc45.x86_64, 2026-12-18.
  Target fresco `CARGO_TARGET_DIR=$PWD/target-beg141` con
  `TMPDIR=/dev/shm/beg141`, retirado al terminar.

## Qué se construyó (`src/capsule.rs` + `src/decision.rs`)

- **`Capsule::project_semantics(reference, level, basis,
  authorization)`** (nuevo, aditivo): por pregunta y solo
  para el item referenciado emite categoría cerrada, estado
  cerrado y, en errores, descripción redactada de plantilla
  fija con tokens de un vocabulario cerrado (18 tokens) y
  la duración medida conservada. Ningún texto libre del
  origen viaja: ni nombre de la operación, servicio,
  enlaces de dominio, ids de entidad, campos de factor ni
  detalle; lo no reconocible degrada a genérico declarado
  (`error.generic`, `entity.other`, …).
- **`SessionExpansionAuthorization::for_session`**:
  ampliar la referencia exige la autorización específica de
  la sesión de la cápsula. Sin ella, con otra sesión, con
  nivel/base cruzados, con referencia no resuelta, para un
  item de otro sujeto o sobre la cota, solo viajan la
  referencia y su etiqueta (`expanded:false` + motivo
  cerrado). Con la identidad no verificable se suprime la
  afirmación de atribución (`unknown`).
- **`decision::projected_payload(batch, capsule,
  authorization)`**: el sobre de salida con la proyección
  por pregunta; una cápsula de otra revisión que la
  esperada degrada a opaco (`revision_no_coincide`) y una
  pregunta sin contexto declara `sin_contexto`.
  `evaluate`/`evaluate_bounded` y el payload actual de
  `decision_compare` no cambian; el nivel/base se conservan
  del item (proyectar nunca verifica). Contrato público en
  las cabeceras de ambos módulos; el transporte que lo
  consuma es BEG-142.

## Coste medido (prueba permanente)

`referencia_desconocida_y_cota_de_proyeccion` midió
(`--nocapture`, perfil de test de esta máquina):

```
MEDICION proyeccion bytes=470 detalle_item_bytes=862 resumen_bytes=479
```

La proyección de un error pesa 470 B frente a 862 B del
item completo con detalle, y queda bajo la cota dura
`MAX_PROJECTION_BYTES = 1024` (sobre ella se degrada a
solo referencia). El término dominante es el texto de la
base registrada, ya presente en el payload opaco actual.

## Verificación ejecutada (comandos exactos)

1. `TMPDIR=/dev/shm/beg141 CARGO_TARGET_DIR=$PWD/target-beg141 cargo test --locked --no-default-features --bin begira -- capsule:: decision:: garantias::`
   → **45 passed, 0 failed, 0 ignored** (648 filtered out;
   finished in 0.34 s). Por módulo: `capsule::` 14 (6
   previas + 8 nuevas), `decision::` 23 (19 previas + 4
   nuevas), `garantias::` 8. Casos de exclusión nuevos:
   secreto con centinela en nombre/servicio/enlaces/campos
   del origen (`proyeccion_token_cerrado_y_secreto_del_origen_excluido`),
   item de otro sujeto (`proyeccion_de_otro_sujeto_no_recibe_semantica`,
   `payload_otro_sujeto_y_no_referenciados_excluidos`) y
   referencia sin autorización o con otra sesión
   (`sin_autorizacion_solo_viaja_la_referencia`,
   `payload_sin_autorizacion_solo_referencia`). La primera
   corrida no compiló por un sombreado en mis propias
   pruebas nuevas; corregido y repetido con este resultado.
2. Extra (se leyó el contrato de `decision_compare`):
   mismo comando con `-- decision_compare::`
   → **7 passed, 0 failed** (686 filtered out): el payload
   actual no cambia.
3. `node lab/042-puertas/run-puertas.mjs --nivel puro`
   → **estado ok: 53 aprobadas, 0 fallidas, 0 bloqueadas**
   (duración 477 ms, `ultima-corrida.json`).
4. `node lab/042-puertas/run-puertas.mjs --comprobar-unidades`
   → selección, evaluación y ejecución cuadran por
   separado (corrida al añadir este fichero).

**NOT_RUN (no es PASS):** la suite completa del binario
(693 pruebas; corren 45 + 7 por los filtros), el nivel
`integracion` de las puertas y `system2::`/`perception::`
(no tocados; sus tipos no cambian). El transporte Jev real
sigue siendo BEG-142.

## Límites declarados

- La semántica de error es deliberadamente pobre: solo
  tokens de un vocabulario cerrado de 18 palabras; una
  clase de error nueva degrada a `error.generic`. Es el
  precio de no copiar texto libre del origen.
- Los items `absent` no son referenciables desde una
  pregunta válida hoy (`CapsuleContextRef` exige nivel
  clasificado); la API de proyección sí los representa
  (`coverage`/`evidence` ausentes) para consumidores que
  la usen directamente. Por esa vía, una pregunta que
  declare nivel/base cruzados degrada a solo referencia.
- La proyección incluye el texto visible de la base
  registrada (`basis`), como el payload opaco actual: es
  la descripción del registro, nunca texto del llamante.
- `projected_payload` no valida el lote (igual que
  `jev_payload`): la validación sigue siendo de
  `DecisionBatch::validate` en `evaluate`/`evaluate_bounded`.
  Proyectar no concede permiso ni verifica nada (BEG-119).
