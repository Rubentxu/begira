# BEG-144 — Verificación: presupuesto común de atención

Presupuesto único por clase de operación —observación básica
continua, percepción neuronal selectiva, decisión semántica
agrupada y razonamiento profundo excepcional— con límites
declarados por el llamante, denegación/degradación declarada
al agotarse y la clase básica/determinista operando siempre.
Módulo nuevo `src/attention.rs` (registrado en `src/main.rs`
y en `lab/042-puertas/mapa-impacto.json`), cableado mínimo en
la puerta de percepción (BEG-132/BEG-147), en las vías de
decisión inmediata y acotada (BEG-127/BEG-140) y reflejado
por clase en la salud (BEG-122) y en el informe por seam
(BEG-143). Sin tocar `src/decision_compare.rs` (BEG-151) ni
los presupuestos de la pirámide de pruebas (BEG-118). Sin
push.

- Base: `f554dba` · Rama: `feat/beg-144-presupuesto`
  (worktree `beg-144`, sin tocar `begira-home` ni otros
  worktrees).
- Código: `e3f9a62 feat(beg-144): presupuesto común de
  atención por clase con degradación declarada` y este
  commit de documentación.
- Corrida atribuida a `e3f9a62`, entorno linux/x86_64,
  perfil de pruebas con target fresco propio
  (`target-beg144`, retirado tras las corridas). Las cifras
  de pared del informe por seam siguen siendo las de BEG-143
  con su atribución; aquí solo se fijan cotas de política
  declaradas, no umbrales medidos en otra máquina.

## Veredicto por criterio

| Criterio | Veredicto | Evidencia |
|---|---|---|
| AC1 — Límites por clase; al agotarse, denegación/degradación declarada, nunca consumo ilimitado silencioso | **Cumple** | `AttentionBudget::try_charge` cobra antes de ejecutar y deniega cerrado (`presupuesto_atencion_agotado` + clase/coste/usado/límite) sin llamar a nadie. Defectos costosos finitos (neuronal 64, semántica 64, profunda 4) probados en `attention::defectos_costosos_son_finitos_y_declarados` y `cobro_hasta_el_limite_y_denegacion_declarada`. Cableado: percepción degrada a ausente declarado sin llamar al doble (`atencion_neuronal_a_cero_deniega_y_semantica_sigue`); decisión inmediata y acotada devuelven el motivo sin invocar al proveedor ni lanzar el hilo (`atencion_semantica_a_cero_deniega_sin_llamar`, `atencion_sobre_via_acotada_deniega_sin_hilo`). |
| AC2 — Lo básico y las reglas deterministas siguen con lo neuronal/semántico agotado | **Cumple** | La clase `basica_continua` admite siempre (su límite es techo informativo; `denegadas` siempre 0). Prueba explícita con todo lo costoso a cero: el motor Reflex emite candidatos cobrando solo la básica (`attention::reglas_deterministas_siguen_con_presupuesto_costoso_a_cero`); la vía semántica que cubre resuelve en percepción sin tocar el libro neuronal (mismo test de percepción); en el seam, Reflex mide igual (salidas 4, errores 0, básica 10) mientras percepción y decisión deniegan (`seam_measure::atencion_a_cero_deniega_costoso_y_mide_determinista`). |
| AC3 — Consumo por clase por sesión, visible junto a la salud (BEG-122) | **Cumple** | Una foto por clase (usado/límite/restante/admitidas/denegadas) viaja en `attention` de la explicación de salud (presente si el llamante la aporta; ausente declarado `sin_productor` si no) y en `atencion` del informe por seam, con un solo libro compartido en `informe_completo`. Probado en `health::atencion_aportada_viaja_junto_a_la_salud` (sin cambiar la proyección de 4 fuentes) y `seam_measure::atencion_compartida_acumula_clases_del_informe` (reps=2: básica 10, semántica 6, neuronal 2, profunda 0/4). El supervisor posee su libro de sesión y lo refleja en `GET /v1/health` (integración `health_explain` en verde). |
| DoD — Evidencia atribuida (NOT_RUN ≠ PASS), pruebas con coste y límites, contrato en cabecera | **Cumple** | 13 pruebas nuevas (6 en `attention::`, 2 en `decision::`, 2 en `perception::`, 1 en `health::`, 2 en `seam_measure::`) registrando coste cobrado y denegaciones; contrato público completo en la cabecera de `attention.rs` (clases, límites por defecto, semántica de cobro, libro por sesión, fuera de alcance). El informe por seam conserva `not_run_es_pass:false` y veredicto `informe_con_not_run` con huecos: este cambio no convierte ningún `NOT_RUN` en PASS. |

## Límites declarados

| Clase | Defecto | Deniega al agotarse |
|---|---|---|
| `basica_continua` (CPU, eventos, reglas deterministas, telemetría) | 1.000.000 (techo informativo) | **Nunca**: admite y registra siempre |
| `percepcion_neuronal` (OCR/OmniParser/Dexter) | 64 unidades | Sí: ausente declarado, sin llamar |
| `decision_semantica` (Jev y clasificadores, por lote) | 64 unidades | Sí: error cerrado, sin invocar al proveedor |
| `razonamiento_profundo` (agentes ACP, excepcional) | 4 unidades | Sí: `AttentionDenied` de libro (sin seam ACP cableado aún) |

El llamante declara sus límites con
`AttentionLimits::new(neuronal, semantica, profunda)` (la
básica conserva su techo informativo) o
`AttentionLimits::zero_costly()` para denegar todo lo
costoso. Sin libro cableado rige el límite propio finito de
cada seam (p. ej. el `SharedBudget` de percepción): en
ningún camino hay admisión costosa ilimitada por omisión.
El coste lo declara quien llama (percepción:
`adapter.cost_units()`; decisión: estimación del lote,
1 unidad por pregunta en el seam; Reflex: 1 por llamada al
motor). Un coste declarado 0 admite sin consumir, declarado
en la cabecera y probado en
`attention::coste_cero_declarado_admite_sin_consumir`.

## Puntos cableados y límites honestos de esta entrega

- Percepción: orden semántica-que-cubre (coste cero) →
  lote válido → adaptador → atención neuronal →
  compartido GPU/CPU → `evaluate`. Doble y real cobran la
  misma clase neuronal.
- Decisión: `evaluate_with_attention` y
  `evaluate_bounded_with_attention` cobran antes de llamar;
  las vías sin atención (BEG-127/BEG-140) no cambian.
- Salud e informe: campos nuevos siempre presentes
  (foto o ausente declarado), sin tocar la proyección de
  situación ni el veredicto del informe.
- **No cableados (declarado, no PASS encubierto):** la
  clase profunda no tiene aún seam ACP que la cobre (su
  consumo en los informes es 0 honesto con límite 4); la
  reproducción de voz (BEG-148) y la entrega de deltas
  (BEG-150) no se cablearon — se eligieron los puntos
  mínimos de percepción + decisión + Reflex básico —; el
  libro del supervisor (`serve`) existe con consumo 0
  porque ningún seam del supervisor lo cobra hoy. Jev real,
  modelos reales OmniParser/Dexter, transporte PipeWire y
  escritura PTY siguen `NOT_RUN` en el informe por seam con
  sus motivos de BEG-143.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg144`,
`CARGO_TARGET_DIR=$PWD/target-beg144` (target fresco propio,
retirado tras las corridas), perfil ligero
`--no-default-features --locked`. Recuentos de la corrida
post-commit (`e3f9a62`):

```
cargo test --locked --no-default-features --bin begira -- attention:: seam_measure:: health:: decision:: perception:: voice::
# 93 passed; 0 failed; 676 filtered out
cargo test --locked --no-default-features --bin begira -- capsule:: differential::
# 26 passed; 0 failed (literales de HealthExplanation con attention: None)
cargo test --locked --no-default-features --test health_explain
# 1 passed; 0 failed (GET /v1/health con la foto del libro de sesión)
node lab/042-puertas/run-puertas.mjs --nivel puro
# exit 0 — puro: estado=ok planificadas=53 ejecutadas=53 aprobadas=53 fallidas=0
node lab/042-puertas/run-puertas.mjs --comprobar-unidades
# exit 0 — mapa versionado completo contra git (142 ficheros ejercidos; huecos: ninguno)
```

Prueba explícita de agotamiento (presupuesto neuronal y
semántico en cero, lo costoso denegado declarado y lo
básico/determinista pasando), ejecutada dentro de la
corrida filtrada anterior:
`attention::cero_costoso_deniega_lo_costoso_y_lo_basico_sigue`,
`decision::atencion_semantica_a_cero_deniega_sin_llamar`,
`perception::atencion_neuronal_a_cero_deniega_y_semantica_sigue`
y
`seam_measure::atencion_a_cero_deniega_costoso_y_mide_determinista`
(perc.: salidas 0, errores 2, inferencias del doble 0,
denegadas 2/2 reps; decisión local: salidas 0, errores 2,
denegadas 2; Reflex: salidas 4, errores 0, básica 10,
denegadas básicas 0).

Nota honesta de corrida: la primera compilación con el
target fresco falló por tres literales de
`HealthExplanation` en tests ajenos (`capsule.rs`,
`differential.rs`) sin el campo nuevo; corregidos esos
literales, la corrida anterior pasó completa y se repitió
tras el commit con idéntico resultado (93/93). Los warnings
visibles en la compilación son preexistentes y ajenos al
cambio (import sin uso en tests de `pipelinek.rs`, `mut`
sin uso en `wayland.rs`, `salidas` sin uso en
`medir_voz_sesion` de `seam_measure.rs`, campos muertos de
`tabhost.rs` en el binario sin tests).

No corrido (declarado, no PASS): la suite completa del
binario fuera de los filtros anteriores y el nivel de
integración de las puertas JS; solo se prescribieron y
ejecutaron el nivel puro y `--comprobar-unidades`. Los
ficheros de registro de corrida que el arnés reescribe
(`corridas.jsonl`, `ultima-corrida.json`) se revirtieron:
no forman parte de esta entrega, como en las recientes.
