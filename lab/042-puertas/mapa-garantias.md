# BEG-118 — Mapa garantía → comprobaciones

Declaración previa (anterior a cualquier degradación): este mapa se
publica antes de tocar comprobación alguna. Cada garantía de la suite
de puertas (72 casos Node: 53 puros + 19 de integración, manifiesto
`extension/tests/puertas.json`) se asigna a las comprobaciones que la
demuestran. El veredicto distingue tres casos:

- **Única**: se demuestra en un solo nivel/subsistema; nada que degradar.
- **Complementaria**: aparece en más de un nivel, pero cada nivel
  demuestra una capa distinta (emisión en JS frente a aceptación en el
  anfitrión Rust, p. ej.). Se retiene en ambos niveles declarando por qué.
- **Redundante parcial → degradada**: la misma aserción se repite; se
  degrada a un artefacto reutilizable único conservando lo que cada
  prueba aporta de distinto. Ninguna prueba se elimina en silencio.

## Inventario Node (72)

| # | Garantía | Nivel | Comprobaciones | Veredicto |
|---|---|---|---|---|
| G1 | Ningún valor sensible cruza: la observación no emite valores (probe sin valores, route limpia, foco jamás su valor, el value jamás es el nombre, campo excluido sin valor filtrado) y nada llega al anfitrión (doble capa) | puro + integración | puro: `content.test.mjs` (3), `ax-inspect.test.mjs` «sin nombre…», `style-inspect.test.mjs` «campo excluido…». integración: `background.test.mjs` «ningún valor de formulario ni cuerpo de red cruza (doble capa)» | **Complementaria**: puro demuestra no-emisión en el origen; integración demuestra no-recepción en el destino. Retenidas ambas capas. |
| G2 | El manifiesto de producción no pide `debugger` ni `host_permissions` | puro ×3 | `atspi-guide.test.mjs` «guía: el manifiesto…», `ax-inspect.test.mjs` y `style-inspect.test.mjs` «producción intacta: manifiesto…» | **Redundante parcial → degradada**: la aserción sobre `manifest.json` se repite 3 veces (con variantes de forma), pero cada prueba añade una tercera aserción distinta: la guía jamás llama a `focus()`; `content.js` no carga `ax-inspect`; `content.js` no carga `style-inspect`. Se degrada la aserción de manifiesto a un artefacto reutilizable único (`extension/tests/produccion-intacta.mjs`); las tres pruebas se conservan por su tercera aserción. Ahorro de coste declarado ≈ 0 (tres lecturas de un JSON pequeño); la ganancia es una sola definición de la garantía. |
| G3 | Identidad estable de elementos anónimos sin depender del índice; reordenar altera la secuencia; un documento nuevo no hereda la identidad (BEG-093) | puro | `ax-inspect.test.mjs` (AC1, AC2, AC3, veredicto de retorno, escape de tabulación) | **Única** en el nivel puro. |
| G4 | Nombre accesible correcto (aria-labelledby/label, nulo declarado), roles y estados, contexto mínimo, orden de tabulación observable | puro | `ax-inspect.test.mjs` (5) | **Única**. |
| G5 | Nada roba el foco ni anuncia en espurio: panel por teclado sin envoltura y navegar jamás llama a `focus()` (ax); ráfaga idéntica anuncia una vez, pausa/consulta por teclado sin robar foco, vacío nunca se anuncia, teclas ajenas no anuncian (guía) | puro | `ax-inspect.test.mjs` (2), `atspi-guide.test.mjs` (5 de 6) | **Única por subsistema**: son dos garantías homólogas sobre código distinto (`ax-inspect.js` frente a `atspi-guide.js`); no es redundancia. |
| G6 | Token de estilo solo con referencia aplicable y comparable (defecto real, equivalencias px/rem, desigualdad registrada, sin referencia solo propuesta, truncamiento con tolerancia); zoom no desconierte un token | puro | `style-inspect.test.mjs` (7 de token/truncamiento/zoom, incl. BEG-092 AC3) | **Única**, con solape parcial declarado entre «zoom: escala distinta en dos temas no crea desviación» y «zoom BEG-092 AC3: variar solo el zoom no desconierte un token»: entradas distintas (dos temas con escalas frente a un token variando solo zoom), se retienen ambas como regresión BEG-092. |
| G7 | Cascada decidible o incertidumbre sin atribución; el inspector resuelve `em` contra el padre | puro | `style-inspect.test.mjs` (AC1, sin ganadora, AC2) | **Única**. |
| G8 | Inspección correlaciona geometría/estilo/fuente/variante/tema/regla; evidencia visual omitida con excluidos o clip acotado; tema oscuro por clase | puro | `style-inspect.test.mjs` (3) | **Única**. |
| G9 | Clasificación WebMCP sin ejecutar: declarativa con formulario, imperativa con efectos declarados, efectos desconocidos jamás seguros, sin superficie `supported:false`, histórica reconocida, sin `getTools` no enumerable, sustitución emite instantáneas nuevas con contadores a cero | puro | `webmcp-content.test.mjs` (6) | **Complementaria** con G10: puro clasifica/conoce; integración acepta/rechaza en el anfitrión. |
| G10 | Catálogo WebMCP en el anfitrión: instantánea aceptada completa, sustituir invalida la identidad anterior, efectos no declarados rechazados y nada cruza, revocar borra el catálogo | integración | `webmcp.test.mjs` (4) | **Complementaria** con G9. Solape parcial declarado en «sustituir/retirar»: puro demuestra emisión y contadores; integración demuestra invalidación de identidad en el host. Capas distintas: retenidas. |
| G11 | Concesión por gesto y revocación: sin gesto no hay observación (puro); gesto comparte solo esta pestaña/documento, otra pestaña/iframe/origen no hereda, navegación invalida, cambio de origen y cierre revocan, dejar de compartir detiene, reconexión solo con gesto vigente, instantánea reenviada tras confirmar y no recupera vigencia tras parar+navegar (BEG-043) | puro + integración | puro: `background.test.mjs` (2). integración: `background.test.mjs` (10) | **Complementaria**: puro demuestra ausencia sin gesto y el panel; integración demuestra el ciclo completo contra el anfitrión. |
| G12 | Ejecutor web-delegate: identidad concedida coincide y despacha una sola vez, sustituida no despacha, sin superficie no despacha y rechazo es incierto (puro); identidad JS == identidad Rust para la misma instantánea, revocación/navegación/silencio invalidan o bloquean con cero ejecuciones, incierto no se reenvía y reconcilia (integración) | puro + integración | puro: `web-delegate.test.mjs` (3). integración: `web-delegate.test.mjs` (5) | **Complementaria**: la coincidencia de identidad dentro de JS (puro) y la igualdad JS↔Rust entre runtimes (integración) son garantías distintas; la segunda necesita el binario. Retenidas. |
| G13 | Ruta limpia y cambio de ruta por sondeo; parar silencia todo | puro | `content.test.mjs` (2) | **Única** (la parte de ruta de G1 se cuenta en G1). |
| G14 | Panel declarativa/imperativa con degradación | puro | `webmcp.test.mjs` «panel: muestra declarativa/imperativa…»; el panel de observación (origen/documento/capacidades) se cuenta en G11 | **Única** por superficie; sin solape eliminable. |

Recuento: 53 puros + 19 integración = 72, todos asignados (G1..G14).

## Lado Rust (`cargo test`, fuera del runner de puertas)

La suite Rust (unitarias en `src/` y 29 ficheros en `tests/`) demuestra
garantías de librería abajo e integración de socket/PTY/UAT arriba
(p. ej. `tests/pressure_beg031.rs`, `tests/uat_journey.rs`,
`tests/webmcp_catalog_integration.rs`). Ese solape librería↔integración
es por diseño (la unidad fija el contrato; la integración fija el
transporte) y **no se elimina en BEG-118**: queda declarado como
complementario, igual que G9/G10. Concentrar su mapa garantía a
garantía exigiría inventariar ~miles de aserciones Rust; se fija como
siguiente paso, no se simula aquí.

## Pirámide objetivo de la auditoría frente a niveles reales

| Nivel auditoría | Objetivo | Nivel real equivalente | Estado en BEG-118 |
|---|---|---|---|
| Puros | 30 s | `puro` (53 Node sin binario) | Medido (tres costes). |
| Replay semántico | 30 s | Sin nivel separado en el runner; la lógica pura Node actúa como replay sin host | Declarado no separado; no se inventa un nivel. |
| Integración seleccionada | 2 min | `integracion` con `--ficheros/--diff` (BEG-110) | Medido con `--ficheros src/webmcp.rs`. |
| Integración completa | 5 min | `integracion` sin recorte (19) | Medido. |
| UAT / distribución | bajo demanda | `cargo test` (`uat_journey.rs` y otros) | Declarado bajo demanda, sin presupuesto; no entra en la corrida de puertas. |

## Degradación aplicada (declarada antes de tocar nada)

1. **G2**: aserción de manifiesto triplicada → artefacto reutilizable
   único `extension/tests/produccion-intacta.mjs`. Se conservan las
   tres pruebas (cada una conserva su tercera aserción distinta) y los
   conteos (53 + 19 = 72) no cambian. Ninguna cobertura se pierde:
   el artefacto afirma la conjunción de las tres formas actuales
   (sin `debugger` en `permissions` ni `host_permissions`, y
   `host_permissions` ausente).
2. **Ninguna otra redundancia se elimina**: G1, G9/G10, G11 y G12 son
   complementarias por capa (declarado arriba); eliminar la capa
   superior perdería la garantía de destino/host y eliminar la
   inferior perdería el desplazamiento hacia abajo que pide la
   auditoría. Quedan retenidas con motivo, no por omisión.
