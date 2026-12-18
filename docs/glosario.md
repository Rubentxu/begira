# Glosario operativo — Begira (BEG-155)

Definiciones únicas y operativas de los términos que cambian conclusiones
si se confunden. Cada término mapea a un tipo o contrato **real** del
código (verificado símbolo a símbolo en esta oleada) o declara
expresamente que no tiene tipo equivalente. Ningún nombre inventado:
si un término no existe como tipo, se dice y se nombra lo que sí existe.

La autoridad de líneas es el **símbolo** (`fichero:símbolo`); las líneas
citadas son las de la base `565d55e` y derivan si el fichero se mueve.
Este documento no sustituye a `docs/contratos.md` (generado por
`lab/042-puertas/generar-contratos.mjs`, secciones anfitrión↔extensión,
JSON wire y WIT): no lo contradice porque sus tipos del wire no son los
términos epistémicos de aquí. Renombrar un tipo citado obliga a actualizar
esta tabla en el mismo cambio.

## Niveles epistemológicos (la única escala)

Todo dato clasificado declara **un** nivel o su ausencia
(`src/ontology.rs`, cabecera del módulo y `ObservationLevel`):

| Nivel | `ObservationLevel` | Base exigida (BEG-112) | Qué afirma |
|---|---|---|---|
| Observado | `Observed` (`observed`) | `BasisRef::Source` registrada en `BASIS_REGISTRY` | Valor de una fuente autorizada tal como fue recibido/almacenado, sin inferencia. |
| Deducido | `Deduced` (`deduced`) | `BasisRef::Rule` registrada | Inferencia por regla declarada sobre observados. Jamás se exporta como `observed`. |
| Verificado | `Verified` (`verified`) | `BasisRef::Evidence` registrada | Resultado de una verificación con evidencia dentro de la autoridad del verificante; puede valer `false` (se comprobó y no halló evidencia). |
| Ausente | `level: None` (`absent`) | Motivo libre no vacío (`BasisRef::Absent`) | El productor no clasifica esa salida. Nunca debe leerse como observado. |

Reglas que hacen obligatoria la distinción:

- La base no es texto libre: tipo y nivel deben casar y resolver en
  `BASIS_REGISTRY` (`validate_basis`, frontera `export_json`/`export_adapter`).
  Lo inválido se degrada en la frontera a `absent` con motivo
  («invalidado en la frontera de exportación (BEG-112)…») y **jamás** sale
  con el nivel declarado.
- El sobre se versiona (`begira-observation` v1, `OBSERVATION_SCHEMA`):
  un esquema o versión no soportados se declaran con
  `UnsupportedSchema`, nunca se interpretan en silencio.
- Declarar una capacidad ≠ que funcione; autorizar una ejecución ≠
  efecto conseguido. El efecto solo consta como verificado cuando quien
  verificó lo reporta con su base.

## Tabla término → tipo real → nivel

| Término | Tipo o contrato real | Nivel epistemológico |
|---|---|---|
| Observation | `ontology::Classified<T>` / `ClassifiedEntry` vía `ObservationAdapter` | El contenedor; el nivel es **por dato** (`observed`/`deduced`/`verified`/`absent`) |
| Situation | `situation::Situation` / `SituationSnapshot`, vistas `EntityView`/`RelationView` | Cada vista lleva su nivel+base; el módulo es `absent_declared` en el inventario (proyecta vistas propias, no emite observaciones de adaptador) |
| Decision | `decision::DecisionCandidate` vía `DecisionProvider` | **Deducido siempre** (`verified:false`, `permission:false`); forzar otro nivel falla en `validate()` |
| Prediction | `predict::Prediction` vía `Predictor` | **Deducido siempre** (`verified:false`, `evidence:false`); forzar otro nivel falla en `validate()` |
| Hypothesis | `repetition::HypothesisAssessment` (`HypothesisKind`/`HypothesisStance`) | Postura frente a hechos: `apoyada`/`contradicha`/`indeterminada` + `missing_check`; nunca veredicto |
| Finding | `findings::SavedFinding` desde `FindingPreview` | Artefacto guardado solo con fragmentos aprobados; procedencia con veredicto separado (`complete`/`partial`/`broken`) |
| Authorization | `web_delegate::Authorization` (+ régimen de turno en `turn`) | Permiso de **un** despacho; no afirma efecto. El efecto verificado viaja aparte (`effect_verified`) |
| Verification | **Sin tipo `Verification`** (declarado): es el nivel `verified` + `BasisRef::Evidence` registrada y los flujos de reconciliación | Verificado solo con evidencia registrada; sin evidencia no hay verificación, hay ausencia o deducción |
| Coverage | **Cuatro sentidos reales, siempre cualificar** (ver §Coverage) | Depende del sentido; ninguno equivale por sí solo a «caso resuelto» |

El detalle operativo de cada término sigue; la tabla es el resumen que
debe bastar para no cambiar conclusiones al leer una salida.

## Observation — dato clasificado

- **Tipo real:** `Classified<T>` (`src/ontology.rs:Classified`, línea base
  405) y su entrada de exportación `ClassifiedEntry` (505), producidas por
  un `ObservationAdapter` (708) y exportadas por `export_json` /
  `export_adapter` (694, 717) tras la frontera BEG-112.
- **Definición operativa:** un valor + nivel (`ObservationLevel`, 82) +
  base tipada (`BasisRef`, 141: fuente/regla/evidencia registradas o
  motivo de ausencia). Sin nivel declarado válido, el dato sale `absent`:
  la superficie visible nunca muestra un nivel sin sostén.
- **Confusión que evita:** un dato sin clasificar (o degradado en la
  frontera) no es «casi observado»: es ausente declarado. Tests:
  `ontology::tests::deduced_never_rendered_as_observed`,
  `ontology::tests::frontier_rejects_invalid_without_manual_validate`.

## Situation — proyección vigente con procedencia

- **Tipo real:** `Situation` (`src/situation.rs:675`) y su
  `SituationSnapshot` (546); cada entidad/relación vigente es una
  `EntityView` (212) / `RelationView` (241) con `level` y `basis`
  validados en la ingesta con la misma frontera BEG-112.
- **Definición operativa:** estado incremental por identidad observada
  con revisión monótona: solo reemplaza una revisión mayor; duplicada,
  tardía o en conflicto se declara y no toca lo vigente. Una vista solo
  es vigente mientras está en el snapshot; la pérdida de cobertura de
  su única fuente la retira (y retira relaciones que la usan).
- **Nivel:** el de cada vista (observado/deducido/verificado según su
  base registrada `situation.*`). El módulo figura `absent_declared` en
  `ADAPTER_INVENTORY`: proyecta vistas propias ya validadas, no emite
  observaciones de adaptador.
- **Confusión que evita:** «la situación dice X» sin nivel/base es
  incompleto; y un delta fuera de ventana no es parcial silencioso:
  declara `historia_incompleta` / `revision_futura`.

## Decision — candidato probabilístico deducido

- **Tipo real:** `DecisionCandidate` (`src/decision.rs:483`) producido por
  un `DecisionProvider` (454) tras `evaluate` (615); identidad del
  proveedor registrada como `decision.<proveedor>@v<versión>` en
  `BASIS_REGISTRY`.
- **Definición operativa:** estimación tipada (booleano, elección,
  puntuación o localización) con distribución, calibración declarada o
  honestamente desconocida (`Calibration::Unknown`, jamás inventada),
  revisión, TTL y coste. Se descarta si la revisión es vieja, caducó o
  no coincide con el sobre; la abstención por pregunta se cuenta y no
  rompe el lote.
- **Nivel:** deducido **siempre**. `validate()` rechaza todo candidato
  que no sea `Deduced` con base de regla del proveedor (`nivel_no_deducido`
  / `base_no_corresponde`); su JSON declara `verified:false` y
  `permission:false`. Una decisión nunca es hecho verificado ni permiso.
- **Confusión que evita:** «el proveedor respondió» ≠ «está comprobado»
  ni ≠ «puede ejecutarse». Test: `decision::tests::abstencion_no_rompe_al_evaluador`
  y el contraste `nivel_no_deducido` en sus pruebas de validación.

## Prediction — anticipación deducida, nunca evidencia

- **Tipo real:** `Prediction` (`src/predict.rs:290`) producido por un
  `Predictor` (263); baseline real `EwmaCusumPredictor` (392) y doble
  etiquetado `JepaDoublePredictor` (532), con bases
  `predict.ewma-cusum@v1` / `predict.jepa-double@v1` registradas.
- **Definición operativa:** valor futuro a un horizonte declarado con
  intervalo, incertidumbre, revisión de entrada y paso objetivo. Queda
  pendiente archivada y solo se puntúa contra la observación posterior
  (error firmado/absoluto, dentro/fuera del intervalo); sin pares
  archivados no hay métrica afirmada (`n=0` declarado). Ante deriva,
  historia insuficiente u horizonte excesivo se abstiene declarado.
- **Nivel:** deducido **siempre** (`verified:false`, `evidence:false`);
  `validate()` rechaza `verified` o base de evidencia. Predecir no comprueba.
- **Confusión que evita:** «hay predicción» ≠ «va a pasar» ni ≠
  «está verificado». Tests: `predict::tests::deriva_detectada_abstiene_sin_extrapolar`,
  `predict::tests::observacion_sin_pendiente_no_fabrica_score`.

## Hypothesis — postura contrastable frente a hechos

- **Tipo real:** `HypothesisAssessment` (`src/repetition.rs:465`) con
  `HypothesisKind` (415: gesto previsto, envío único pendiente,
  confirmaciones de negocio distintas, feedback ausente) y
  `HypothesisStance` (445).
- **Definición operativa:** para un grupo de repeticiones, hechos que
  la apoyan y que la contradicen, interpretación y la
  `comprobacion_que_falta`: la comprobación ejecutable que decidiría.
  La postura es `apoyada_por_los_hechos`, `contradicha_por_los_hechos`
  o `indeterminada_con_los_hechos`; ninguna se emite como conclusión.
- **Nivel:** evaluación deducida sobre hechos observados, con
  vocabulario propio (el módulo `repetition` es `absent_declared` en el
  inventario). «Apoyada» no es «verificada»: falta su comprobación.
- **Hueco declarado:** no hay un único tipo `Hypothesis` transversal.
  En hallazgos viaja como hipótesis **pendientes**
  (`FindingPreview.hipotesis_pendientes`, `Vec<String>`,
  `src/findings.rs:342`), sin postura tipada. Son dos hogares reales y
  distintos; no deben mezclarse al citar.

## Finding — artefacto guardado por elección explícita

- **Tipo real:** `SavedFinding` (`src/findings.rs:660`), construido por
  `assemble_finding` (700) desde una `FindingPreview` (323) revisada;
  esquema persistido `begira.finding/1` (`SCHEMA`, 105).
- **Definición operativa:** un hallazgo nace como previsualización
  (paso, canal, criterio, hechos, hipótesis pendientes, reproducción,
  marcas) y solo se guarda con los fragmentos de la lista cerrada
  `Fragment` (116) que la persona elige; el resto queda registrado como
  omitido, nunca como contenido. Guardar exige la revisión efímera del
  conjunto exacto aprobado: si algo cambia, se rechaza y se re-aprueba.
- **Nivel:** el módulo `findings` es `absent_declared` (informe y
  persistencia desde fragmentos cerrados; no emite observaciones de
  adaptador). La procedencia exportada lleva veredicto **separado** del
  artefacto (`ProvenanceVerdict`, 1106): `complete`, parcial declarado
  con motivo, o roto — validar nunca reescribe el JSON ni completa por
  deducción lo que falta (p. ej. versión del sujeto no declarada).
- **Confusión que evita:** «está guardado» ≠ «está comprobado» ni ≠
  «procedencia completa». Un finding parcial es parcial declarado.
  Test: `findings::tests::provenance_verdict_complete_partial_and_broken`.

## Authorization — permiso de un único intento

- **Tipo real:** `Authorization` (`src/web_delegate.rs:118`), emitida por
  `WebDelegateManager::authorize` (565) tras presentación exacta y sí
  explícito; en terminal, el régimen equivalente es la concesión de
  turno (`TurnManager`, `src/turn.rs`) con efecto `BeginEffect` (365).
- **Definición operativa:** revalida token, documento/identidad y
  generación vigentes y autoriza **un** despacho (web) o cada efecto
  revalidando destino, acción, revisión y primer plano (turno). El
  segundo despacho se rechaza; lo incierto no se reenvía: se reconcilia
  observando. Sin presentación ni sí explícito no hay concesión.
- **Nivel:** es un permiso acotado y efímero, no un nivel epistémico y
  no un resultado. Que algo esté autorizado no afirma que el efecto
  ocurriera: el efecto consta aparte en `DelegateRecord.effect_verified`
  (`Option<bool>`, `src/web_delegate.rs:159`; `None` hasta verificar).
- **Confusión que evita:** «autorizado» ≠ «ejecutado» ≠ «verificado».
  Tests: `web_delegate::tests::presentation_shows_intention_origin_and_effect_before_grant`,
  `web_delegate::tests::unknown_effects_are_never_presented_as_safe`.

## Verification — nivel verificado, sin tipo propio (declarado)

- **Hueco expreso:** **no existe** un tipo `Verification` en el código
  (sin `struct`/`enum Verification` en `src/`). Inventarlo aquí sería
  falso. Lo que sí existe y hace el trabajo:
  - el nivel `ObservationLevel::Verified` con `BasisRef::Evidence`
    registrada (`src/ontology.rs`): solo exporta como `verified` si la
    evidencia resuelve en `BASIS_REGISTRY`; en caso contrario la
    frontera lo degrada a `absent` (jamás `verified` con texto libre);
  - los campos y flujos de reconciliación: `effect_verified` en
    delegación web (`complete`/`reconcile` con la condición observada,
    nunca con la palabra de la herramienta), reconciliación de efectos
    inciertos en turno (`applied`/`not_applied` observados en pantalla),
    y la regla de pregunta `perception.outcome_verify` (base registrada:
    verificar por señal visual si el resultado esperado es el visible,
    solo bajo demanda).
- **Definición operativa:** comprobar con evidencia dentro de la
  autoridad de quien verifica y declararlo con su base. El veredicto
  puede ser «comprobado y no presente» (`verified` con valor `false`):
  eso sí es verificación; lo ausente declarado no lo es.
- **Confusión que evita:** «hay una base registrada» ≠ «se verificó»:
  el registro tipa la referencia; la verificación es el acto con
  evidencia que la invoca. Y al revés: `verified:false` en Decision/
  Prediction no es «verificado en falso», es «esto nunca se presenta
  como verificado».

## Coverage — cuatro sentidos; siempre cualificar

«Cobertura» sin apellido es ambigua en este código. Los únicos sentidos
reales son:

1. **Clasificación (inventario):** `ontology::Coverage` (`src/ontology.rs:723`):
   `Classified` (la salida real va clasificada, hoy `obi` y `webmcp`) o
   `AbsentDeclared` (con decisión y motivo por adaptador en
   `ADAPTER_INVENTORY`, 761). Afirma nivel de clasificación, nada más.
2. **Fuente presente (situación):** `situation::SourceCoverage` /
   `SourceStatus::{Feeding,Missing}` (`src/situation.rs:295,276`). Una
   fuente `missing` retira lo afirmado solo por ella; el regreso no
   resucita nada sin evento nuevo de revisión mayor.
3. **Portal (Wayland):** `wayland::ProbeReport.coverage`
   (`src/wayland.rs:591`, sonda `probe_portal` 669): `"present"` significa
   únicamente «el portal respondió al Ping por D-Bus». Su propio informe
   lo sentencia: «portal presente no es captura: sin consentimiento del
   portal no hay frame». La cobertura **visual** es otra cosa:
   `WaylandWatch::coverage_active()` (283), que exige consentimiento
   vigente para el sello; sin él no entra ningún frame.
4. **Vía semántica (percepción):** donde DOM/AX, AT-SPI o WebMCP cubren
   el objetivo, la vía especializada no se consulta (coste cero,
   contado); sin modelo, la ruta es `absent_declared` con motivo y la
   vía semántica sigue operando (`src/perception.rs`, cabecera BEG-132).

En los cuatro sentidos, cobertura presente de un mecanismo no convierte
un caso parcial en resuelto (ver confusiones).

## Las tres confusiones que cambian conclusiones

### 1. Detectar un portal no es tener cobertura visual

`probe_portal()` comprueba sesión, bus y Ping al portal Desktop; no pide
captura ni consentimiento. `coverage: "present"` + `portal_ping: true`
es todo lo que afirma. Cobertura visual exige además grant vigente
(`Consent::Granted`) y frames aceptados del sello consentido; sin grant
los frames se rechazan contados. Respaldos ejecutables:
`wayland::tests::sonda_declara_cobertura_sin_fingir_captura` (presente ⇒
ping; ausente ⇒ motivo; el JSON incluye «sin consentimiento del portal
no hay frame») y `wayland::tests::sin_consentimiento_no_hay_frame`.

### 2. Tener un modelo configurado no es haberlo comprobado

Un proveedor doble etiquetado (`decision.ocr-double@v1`,
`decision.omniparser-double@v1`, `decision.dexter-double@v1`,
`predict.jepa-double@v1`, bases `voice.*-double`) ocupa el mismo
contrato que un modelo real y su salida es candidata **deducida** con
`double:true`: ejercita el arnés, no acredita el modelo. Sin runtime ni
pesos, la sonda declara `NOT_RUN` por componente — jamás un PASS:
percepción sin modelo real (`probe_adapters`, OmniParser/Dexter reales
NOT_RUN) y JEPA real NOT_RUN tras el doble (criterio de adopción
falsable `evaluate_adoption`, `src/predict.rs:1344`, sin cumplir ⇒ no
sustituye al baseline). Que la base exista en `BASIS_REGISTRY` solo
significa «la referencia está registrada», no «el modelo corrió».
Respaldos: `perception::tests::probe_declara_not_run_por_adaptador`,
`predict::tests::sonda_jepa_declara_doble_not_run_y_adopcion`,
`predict::tests::doble_deducido_etiquetado_jamas_presentado_como_real`.
`NOT_RUN` no es PASS: es la medida honesta de «no ejecutado».

### 3. Una respuesta parcial no es un caso resuelto

Parcial y pendiente son estados declarados, no sinónimos de resuelto:

- Por canal: un canal sin prueba en la versión queda `pendiente`
  aunque los demás funcionen (`channel_compare`); el veredicto es solo
  resumen, la autoridad es el estado por canal. Incluye el canal agente
  en silencio (`pendiente_silencio`) y el `lector` sin intento
  (`pendiente`, jamás fingido probado).
- Por operación: `accepted` (un 202) aislado queda
  `OperationState::Pending` para siempre hasta otro hecho; aceptado no
  es confirmado (`correlation`).
- Por pregunta/serie: la abstención (decisión o predicción) no emite
  candidato y deja la regla intacta, contada; no es un «sí» débil.
- Por artefacto/historia: procedencia `partial` con motivo (findings),
  delta `historia_incompleta` fuera de ventana (situation), marca no
  completa en ventana de evidencia: todo se declara, nada se completa
  en silencio.

Respaldos: `channel_compare::tests::canal_sin_prueba_queda_pendiente_aunque_otros_funcionen`,
`correlation::tests::isolated_acceptance_stays_pending_without_any_clock`,
`decision::tests::abstencion_no_rompe_al_evaluador`,
`findings::tests::provenance_verdict_complete_partial_and_broken`.

### Otras equivalencias falsas frecuentes (una línea)

- Deducido ≠ observado: la exportación emite siempre su nivel real
  (`ontology::tests::deduced_never_rendered_as_observed`).
- Base inválida ≠ verificado «casi»: la frontera degrada a `absent`
  con motivo (`frontier_rejects_invalid_without_manual_validate`).
- Herramienta anunciada ≠ ejecutada: `AgentToolEvidence` separa
  `anunciada` (catálogo) de `ejecuciones` (contador observado);
  anunciada sin ejecutar jamás cuenta como éxito (`channel_compare`).
- Autorizar ≠ efecto: ver §Authorization (`effect_verified` aparte).

## Huecos declarados (sin inventar tipos)

- `Verification` no tiene tipo propio: es nivel + evidencia registrada +
  flujos de reconciliación (§Verification).
- `Hypothesis` no está unificado: tipado en `repetition`, pendientes
  como texto en `findings` (§Hypothesis).
- `Coverage` está sobrecargado a propósito en cuatro sentidos (§Coverage):
  citar siempre el sentido completo (`coverage` de inventario, de
  fuente, de portal o semántica).
- Situation, Finding, Decision, Prediction, Hypothesis y Authorization
  viven en vocabularios propios `absent_declared` como adaptadores de
  observación: se citan por su tipo, no como observaciones clasificadas.
- Este glosario se mantiene a mano: si un tipo citado se renombra, el
  glosario diverge hasta corregirlo. En esta oleada no se mecaniza su
  generación desde el código; `docs/contratos.md` sigue generándose y
  su puerta (`--check`, nivel puro) debe pasar sin cambios para afirmar
  que el glosario aplicado no diverge de los contratos reales.

