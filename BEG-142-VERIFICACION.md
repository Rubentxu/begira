# BEG-142 — Verificación: transporte Jev real y comparativa del corpus

Rama: `feat/beg-142-jev-real` (base `501d31b`). Ámbito tocado:
`src/decision_compare.rs`, `Cargo.toml`, `Cargo.lock`. Sin tocar
`src/capsule.rs`, `src/system2.rs`, `begira-home` ni otros worktrees;
sin push. Veredicto global: **NOT_RUN contra el proveedor real en
este entorno** (sin endpoint, sin credenciales y sin opt-in del
operador); el transporte y la comparativa quedan cableados y
probados en local. NOT_RUN no es PASS en ningún sitio de este
documento.

## Sondeo del entorno (sin instalar nada, sin red)

- Variables Jev/TypeSafe en el entorno: **ausentes** las seis
  comprobadas (`JEV_ENDPOINT`, `JEV_API_KEY`, `JEV_TOKEN`,
  `TYPESAFE_ENDPOINT`, `TYPESAFE_API_KEY`, y por construcción las
  nuevas `BEGIRA_JEV_*`): `JevRealConfig::from_env()` devuelve
  `sin_endpoint`. No hay contrato Jev configurado por el operador
  en esta máquina; no se inventa ninguno.
- Registro de cargo local (caché, sin red): cliente HTTP
  síncrono completo disponible — `ureq 3.5.2`, `ureq-proto 0.7.1`,
  `rustls 0.23.46`, `ring 0.17.14`, `webpki-roots 0.26.11`,
  `rustls-webpki 0.103.17` y el resto del subárbol. Se descartó
  `reqwest` (async: exigiría runtime tokio en un contrato síncrono)
  y `native-tls`/`openssl` (enlace nativo innecesario).
- Resolución offline de la feature nueva: **aditiva**. `Cargo.lock`
  suma 25 paquetes del subárbol ureq/rustls sin subir la versión de
  ningún paquete existente (`git diff Cargo.lock`: solo altas).

## Qué quedó cableado de verdad (código)

- `HttpJevTransport` (BEG-142): HTTP/TLS real con `ureq`+rustls
  **solo tras la feature opt-in `jev-real`** (desactivada por
  defecto). Sin la feature el tipo existe pero `configured()` y
  `es_real()` son `false` y `send` falla cerrado con
  `transporte_no_configurado`: el adaptador queda en `NotRun`
  aunque haya endpoint y credencial. Reds: sin cookies/gzip,
  redirecciones desactivadas, respuesta acotada a
  `MAX_JEV_RESPONSE_BYTES` (256 KiB), plazos por llamada
  configurables (100..=60000 ms, defecto 10000).
- `JevRealConfig::from_env()` / `from_parts(...)`: lee
  `BEGIRA_JEV_ENDPOINT`, `BEGIRA_JEV_API_KEY` y
  `BEGIRA_JEV_TIMEOUT_MS`. Motivos cerrados en orden:
  `sin_endpoint`, `endpoint_invalido`, `sin_credenciales`,
  `credencial_invalida`, `timeout_invalido`. HTTPS obligatorio
  salvo `http` a loopback; sin userinfo/query/fragmento. La
  credencial vive solo en el transporte (sin getter, `Debug`
  redactado) y viaja en `Authorization: Bearer`, nunca en el
  payload. Errores de `send` cerrados: `transporte_no_configurado`,
  `http_error`, `plazo_agotado`, `respuesta_excedida`,
  `conexion_error`; en `decide` degradan a abstención total.
- `JevAdapter::desde_config_real(...)`: credencial y endpoint
  presentes desde la configuración validada, pero el **opt-in
  sigue siendo explícito** (`with_opt_in(true)`): el entorno no
  autoriza por sí solo. `JevAdapter::with_semantic_projection(...)`
  instala la fuente de BEG-141: con ella `decide` envía
  `projected_payload` (proyección mínima autorizada); sin ella,
  el `jev_payload` opaco de BEG-128. Sin cambio de semántica en
  `evaluate`/`evaluate_bounded`/`projected_payload` de
  `src/decision.rs` (solo se consumen).
- `run_corpus_bounded(...)`: el corpus por la vía acotada de
  BEG-140 (`evaluate_bounded`, presupuesto real por lote) con
  lotes de `batch_size`; descartes derivados por lote (la suma
  answered+abstained+discarded es siempre el total).
  `TimingProvider` pasa a `Mutex`+atómicos y `JevAdapter.calls`
  a atómico para poder correr en el trabajador de BEG-140 sin
  cambiar ninguna API ni resultado de BEG-128.
- `comparativa_jev(...)`: locales de BEG-128 (`run_corpus`) +
  Jev unitario (28 lotes de 1) + Jev agrupado (lotes de hasta
  `MAX_QUESTIONS_PER_BATCH`), cada modo con su medición de p95
  declarada/de pared, coste y llamadas. Estado `measured_real`
  solo si el transporte declara `es_real()`; los dobles quedan
  en `measured_double` (`evaluacion_es_real` los excluye).
  Sin `Ready`, ambas métricas Jev son `NotRun` con el motivo del
  adaptador, nulls y cero llamadas. `jev_metrics(...)` sigue
  sin ejecutar (declarado en su doc): con adaptador listo dice
  `ready_sin_correr`, nunca PASS.

## Comparativa: NOT_RUN real y medición con doble etiquetado

Contra Jev real en este entorno: **NOT_RUN** — motivo exacto:
ausencia de endpoint/credencial del operador
(`BEGIRA_JEV_ENDPOINT`/`BEGIRA_JEV_API_KEY` ausentes ⇒
`sin_endpoint`; adaptador por defecto ⇒ `sin_opt_in`). El
bloqueo es de entorno/autorización, no del cableado: el mismo
código, con feature y configuración, ejecuta la comparativa
contra el endpoint que ponga el operador.

Evidencia local (pruebas, `--nocapture`):

- Local BEG-128 (`measured`, coste 0): 28 ítems, answered 17,
  abstained 11, discarded 0; bool 9 (Brier 0.105461, ECE
  0.105444, precisión 1.0, exactitud 0.888889); choice 5
  (exactitud 0.4, Brier 0.892399); score 3 (MAE 30);
  p95 declarado 0 ms.
- NOT_RUN por defecto: `jev_unitario`/`jev_agrupado` =
  `sin_opt_in`, todas las métricas a `null`, 0 llamadas.
- Doble contador (`measured_double`, **no** es Jev: responde
  bool 750 a todo y coste 1/pregunta): unitario = 28 llamadas,
  agrupado = 1 llamada; coste total 28 en ambos modos (el
  agrupamiento no cambia el coste declarado, elimina 27
  llamadas); answered 14, discarded 14 (las choice/score reciben
  un bool y `evaluate` las descarta por clase); p95 declarado
  40 ms en ambos. Esto mide el arnés y el agrupamiento, no la
  calidad de Jev.
- Transporte real en loopback (solo con `jev-real`): servidor
  HTTP/1.1 local real; la petición sale como `POST` con
  `Authorization: Bearer` (la credencial no aparece en el
  cuerpo), el sobre vuelve aplicado por `evaluate` (1 candidata,
  coste 3), un 500 mapea a `http_error` y HTTPS a puerto cerrado
  abstiene todo el lote sin panic.

## Comandos exactos y recuentos (observados)

Con `TMPDIR=/dev/shm/beg142` y `CARGO_TARGET_DIR=$PWD/target-beg142`
(target fresco, retirado tras verificar):

1. `cargo test --locked --no-default-features --bin begira -- decision_compare:: decision:: capsule::`
   → **50 passed; 0 failed** (684 filtered out).
2. `cargo test --locked --no-default-features --features jev-real --bin begira -- decision_compare::`
   → **15 passed; 0 failed** (incluye los 2 tests de socket real
   en loopback y el de feature configurada).
   Sin la feature, `decision_compare::` → **13 passed; 0 failed**
   (incluye `transporte_http_sin_feature_nunca_configurado`).
3. `node lab/042-puertas/run-puertas.mjs --nivel puro`
   → exit 0; puro `estado=ok`, **53/53 aprobadas, 0 fallidas**.
   (Los artefactos de corrida que escribe la puerta se
   revirtieron; no forman parte del cambio.)
4. `node lab/042-puertas/generar-contratos.mjs --check`
   → exit 0 («docs/contratos.md al día»). La superficie de wire
   de BEG-111 no se toca (el payload Jev no cambia de formato;
   solo cambia quién lo transporta); aun así quedó en verde.

## Veredicto por criterio de aceptación

1. **Transporte real HTTP/TLS configurado por el operador;
   sin configuración/credenciales/autorización ⇒ NOT_RUN,
   nunca PASS: CUMPLE el cableado; en este entorno el
   resultado es NOT_RUN.** `HttpJevTransport`+`jev-real` con
   `JevRealConfig` del operador; cascada `sin_opt_in →
   sin_credenciales → sin_endpoint →
   transporte_no_configurado` probada, y sin variables el
   motivo es `sin_endpoint`.
2. **Corpus de 28 contra el proveedor real con comparativa de
   latencia, coste, agrupamiento y acierto frente a BEG-128:
   EJECUTABLE y probado contra doble/loopback; contra Jev real
   NOT_RUN en este entorno.** `comparativa_jev` ejecuta ambos
   agrupamientos por la vía acotada y contrasta con el local;
   faltan endpoint, credenciales y opt-in del operador para
   que sea una medición real (sería `measured_real`).
3. **Payload solo con la proyección mínima autorizada (BEG-141)
   y ningún doble cuenta como real: CUMPLE.** Con fuente
   semántica el payload lleva la proyección BEG-141 (probado:
   `expanded:true` con categoría/estado cerrados, sin texto del
   origen, sin etiqueta, sin credencial; sin autorización,
   `expanded:false`). Todo doble queda en `measured_double`;
   `evaluacion_es_real` solo acepta `measured_real`.

## Límites declarados

- Sin medición real de Jev: ni handshake TLS contra el servidor
  del proveedor, ni latencia/coste/acierto suyos. Las cifras
  «70-500 ms» del proveedor siguen siendo hipótesis suya.
- El arnés usa el reloj lógico monotono de BEG-128: un proveedor
  real debe responder sobre esa línea o sus lotes cuentan como
  descartados por plazo (visible en `discarded`).
- `http` solo se admite a loopback (dobles de laboratorio); el
  endpoint remoto exige `https`. La feature `jev-real` va
  apagada por defecto: compilarla es decisión del operador.
- La vía acotada hereda el límite de BEG-140: el hilo trabajador
  no se puede matar tras un timeout (queda desacoplado hasta que
  `decide` retorna; con `ureq` lo acotan además los plazos del
  transporte).
- El corpus sigue siendo laboratorio (28 situaciones con
  procedencia), no un benchmark de campo de ningún proveedor.
