# BEG-118 — Coste completo de la suite de puertas (tres costes por nivel)

Generado en la corrida 1 (2026-12-18T16:00:55.153Z) con `node lab/042-puertas/run-puertas.mjs --coste <ruta>` (nivel pedido: todo).
Equipo: bazzite-rubentxu, Intel(R) Xeon(R) CPU E5-2682 v4 @ 2.50GHz (64 núcleos), Node v25.9.0, cargo 1.99.0 (5f94df478 2026-08-27).

Mediciones de este equipo en esta corrida; no son tiempos de referencia de otra máquina.

Tres costes por nivel (BEG-118): preparación = fases previas al proceso (deriva de contratos en puro + descubrimiento aplicado a ese nivel + comprobación del binario atribuida a integración); ejecución = suma de los cuerpos medidos con `performance.now()` (BEG-106); espera = muro del proceso `node --test` menos la suma de cuerpos, acotada a >= 0 (carga de módulos, cola del planificador y cierre).
Si la suma de cuerpos supera el muro del proceso, el exceso es solape por paralelismo (columna aparte) y la suma de los tres costes supera el muro del nivel en ese exceso: se declara, no se oculta.
La compilación Rust («cargo build») no la paga este runner: se mide aparte (véase BEG-118-VERIFICACION.md) y no entra en la preparación de abajo.
Pirámide objetivo de la auditoría: puros 30 s, replay semántico 30 s (sin nivel separado en este runner), integración seleccionada 2 min, integración completa 5 min, UAT bajo demanda (sin presupuesto).

## Tres costes por nivel frente a la pirámide objetivo

| Nivel | Preparación (ms) | Ejecución (ms) | Espera (ms) | Suma tres costes (ms) | Muro del nivel (ms) | Solape (ms) | Objetivo pirámide (ms) | Veredicto |
|---|---|---|---|---|---|---|---|---|
| puro | 223 | 118.18 | 130.82 | 472 | 474 | 0 | 30000 | cumple |
| integracion | 40 | 772.337 | 0 | 812.337 | 749 | 24.337 | 300000 | cumple |
| conjunto (puro + integración) | 263 | 890.517 | 130.82 | 1284.337 | 1223 | 24.337 | 330000 | cumple |

## Totales por nivel frente a la pirámide (ejecución BEG-106)

Cada duración del ranking es el tiempo del cuerpo de la prueba medido por el preload `medir-tiempos.mjs`.
La suma de costes individuales no es el muro del nivel: los ficheros corren en paralelo, así que la suma lo puede superar.

| Nivel | Pirámide | Suma de costes (ms) | Muro del nivel (ms) | Objetivo (ms) | Frente a la suma de tres | Con coste |
|---|---|---|---|---|---|---|
| puro | puros | 118.18 | 474 | 30000 | cumple | 53/53 |
| integracion | integración completa | 772.337 | 749 | 300000 | cumple | 19/19 |
| conjunto (puro + integración) | conjunto (puro + integración) | 890.517 | 1223 | 330000 | cumple | 72/72 |

## Ranking de coste descendente (72 pruebas medidas)

| # | Coste (ms) | Nivel | Fichero | Prueba | Estado |
|---|---|---|---|---|---|
| 1 | 330.481 | integracion | background.test.mjs | BEG-043 AC1: la lista inmediata pre-concesión llega al anfitrión tras confirmar | aprobada |
| 2 | 79.865 | integracion | background.test.mjs | BEG-043 AC3: tras parar y navegar la instantánea no recupera vigencia y ejecuciones en cero | aprobada |
| 3 | 48.612 | integracion | background.test.mjs | BEG-043 AC2: reconexión reenvía la instantánea vigente sin cambio de página | aprobada |
| 4 | 46.667 | integracion | webmcp.test.mjs | sustituir por el mismo nombre invalida la identidad anterior; retirar invalida todo | aprobada |
| 5 | 36.879 | integracion | webmcp.test.mjs | revocar borra el catálogo activo (tumbas revocadas) y sin concesión no hay catálogo | aprobada |
| 6 | 33.314 | integracion | webmcp.test.mjs | instantánea aceptada: catálogo con identidad, marco, formulario y efectos | aprobada |
| 7 | 32.863 | integracion | background.test.mjs | gesto explícito comparte solo esta pestaña y su documento | aprobada |
| 8 | 27.425 | integracion | background.test.mjs | cambio de origen y cierre de pestaña revocan al instante | aprobada |
| 9 | 24.666 | integracion | webmcp.test.mjs | efectos no declarados se rechazan (nunca «seguro» por defecto) y nada cruza | aprobada |
| 10 | 15.718 | integracion | background.test.mjs | reconexión del anfitrión: la concesión se reenvía solo con gesto vigente | aprobada |
| 11 | 15.292 | integracion | web-delegate.test.mjs | identidad JS == identidad Rust para la misma instantánea | aprobada |
| 12 | 15.176 | integracion | background.test.mjs | ningún valor de formulario ni cuerpo de red cruza (doble capa) | aprobada |
| 13 | 14.556 | integracion | background.test.mjs | navegación invalida referencias antiguas (tabs.onUpdated loading) | aprobada |
| 14 | 13.655 | integracion | background.test.mjs | otra pestaña, iframe, otro origen y otro documento no heredan | aprobada |
| 15 | 13.498 | integracion | background.test.mjs | dejar de compartir detiene al observador y al anfitrión | aprobada |
| 16 | 7.238 | puro | style-inspect.test.mjs | inspección correlaciona geometría, estilo, fuente, variante, tema y regla | aprobada |
| 17 | 6.756 | integracion | web-delegate.test.mjs | anfitrión: revocación antes de ejecutar deja cero ejecuciones | aprobada |
| 18 | 5.743 | integracion | web-delegate.test.mjs | anfitrión: silencio bloquea la concesión y deja cero escrituras | aprobada |
| 19 | 5.592 | integracion | web-delegate.test.mjs | anfitrión: navegación invalida la ejecución pendiente | aprobada |
| 20 | 5.579 | integracion | web-delegate.test.mjs | anfitrión: incierto no se reenvía y reconcilia por observación | aprobada |
| 21 | 5.002 | puro | webmcp-content.test.mjs | clasifica declarativa con formulario e imperativa con efectos declarados, sin ejecutar | aprobada |
| 22 | 4.869 | puro | content.test.mjs | probe describe origen, documento y capacidades sin valores | aprobada |
| 23 | 4.819 | puro | style-inspect.test.mjs | zoom: escala e innerWidth distintos en dos temas no crean desviación | aprobada |
| 24 | 4.775 | puro | style-inspect.test.mjs | cascada BEG-092: sin ganadora decidible hay incertidumbre y ninguna atribución | aprobada |
| 25 | 4.388 | puro | web-delegate.test.mjs | ejecutor: identidad concedida coincide y despacha una sola vez | aprobada |
| 26 | 4.251 | puro | style-inspect.test.mjs | cascada BEG-092 AC1: con .base y #titulo la ganadora es #titulo, no la perdedora | aprobada |
| 27 | 3.908 | puro | style-inspect.test.mjs | truncamiento: medición con tolerancia y recorte exigido | aprobada |
| 28 | 3.76 | puro | ax-inspect.test.mjs | nombre: aria-labelledby une las fuentes en orden | aprobada |
| 29 | 3.619 | puro | background.test.mjs | sin gesto no hay observación ni mensajes al anfitrión | aprobada |
| 30 | 3.359 | puro | web-delegate.test.mjs | ejecutor: sin superficie no despacha; rechazo de executeTool es incierto | aprobada |
| 31 | 3.041 | puro | style-inspect.test.mjs | token: defecto solo con referencia aplicable y desviación real | aprobada |
| 32 | 2.982 | puro | atspi-guide.test.mjs | guía: ráfaga idéntica anuncia una sola vez y cuenta el resto | aprobada |
| 33 | 2.955 | puro | style-inspect.test.mjs | zoom BEG-092 AC3: variar solo el zoom no convierte ni desconierte un token | aprobada |
| 34 | 2.745 | puro | webmcp.test.mjs | panel: muestra declarativa/imperativa, formulario, efectos y degradación | aprobada |
| 35 | 2.587 | puro | style-inspect.test.mjs | em BEG-092 AC2: el inspector resuelve el em contra el padre y sin padre no afirma | aprobada |
| 36 | 2.362 | puro | ax-inspect.test.mjs | sin nombre: null declarado y el value jamás es el nombre | aprobada |
| 37 | 2.21 | puro | webmcp-content.test.mjs | superficie histórica en navigator se reconoce como tal | aprobada |
| 38 | 2.202 | puro | content.test.mjs | route lleva solo pathname, nombres de clave y hash-ruta limpia | aprobada |
| 39 | 2.087 | puro | ax-inspect.test.mjs | tabulación observable: tabindex>0 primero; -1, disabled y oculto fuera | aprobada |
| 40 | 2.064 | puro | webmcp-content.test.mjs | sin superficie: supported:false y la observación básica sigue emitiendo | aprobada |
| 41 | 2.038 | puro | style-inspect.test.mjs | token: sin referencia identificable solo propuesta y sin medida pendiente | aprobada |
| 42 | 2.035 | puro | style-inspect.test.mjs | campo excluido en la región: visual omitida y ningún valor filtrado | aprobada |
| 43 | 1.952 | puro | style-inspect.test.mjs | sin referencia en la página: propuesta, jamás defecto | aprobada |
| 44 | 1.852 | puro | style-inspect.test.mjs | token: equivalencia px/rem con raíz 16 solo cuando propiedad y contexto permiten | aprobada |
| 45 | 1.767 | puro | style-inspect.test.mjs | tema oscuro por clase en la raíz | aprobada |
| 46 | 1.764 | puro | style-inspect.test.mjs | control negativo sin truncamiento: geometría limpia y token conforme | aprobada |
| 47 | 1.695 | puro | background.test.mjs | panel: muestra origen, documento, capacidades y cobertura (AC#1) | aprobada |
| 48 | 1.673 | puro | ax-inspect.test.mjs | panel real: navegar jamás llama a focus() sobre las opciones | aprobada |
| 49 | 1.671 | puro | webmcp-content.test.mjs | sustitución y retirada emiten instantáneas nuevas; contadores a cero | aprobada |
| 50 | 1.608 | puro | web-delegate.test.mjs | ejecutor: sustituida tras el permiso no despacha (identidad distinta) | aprobada |
| 51 | 1.605 | puro | content.test.mjs | foco en un control emite tag/role, jamás su valor | aprobada |
| 52 | 1.479 | puro | ax-inspect.test.mjs | nombre: aria-label gana al contenido; <label> nombra al input | aprobada |
| 53 | 1.474 | puro | content.test.mjs | cambio de ruta detectado por sondeo; parar silencia todo | aprobada |
| 54 | 1.47 | puro | ax-inspect.test.mjs | roles implícitos y explícito; estados focused/disabled/checked | aprobada |
| 55 | 1.351 | puro | webmcp-content.test.mjs | sin anotaciones afirmativas los efectos son desconocidos, nunca seguros | aprobada |
| 56 | 1.334 | puro | style-inspect.test.mjs | token: desigualdad comparable registra regla, variante y dimensión | aprobada |
| 57 | 1.292 | puro | atspi-guide.test.mjs | guía: pausa por teclado detiene anuncios sin mover el foco | aprobada |
| 58 | 1.279 | puro | style-inspect.test.mjs | evidencia visual: omitida con excluidos, clip acotado si no | aprobada |
| 59 | 1.264 | puro | ax-inspect.test.mjs | BEG-093 AC2: reordenar anónimos altera la secuencia; sustituir informa identidad nueva | aprobada |
| 60 | 1.259 | puro | ax-inspect.test.mjs | escape de tabulación: primer id fuera del diálogo | aprobada |
| 61 | 1.217 | puro | ax-inspect.test.mjs | BEG-093 AC1: identidad anónima estable y sin depender del índice | aprobada |
| 62 | 1.205 | puro | ax-inspect.test.mjs | panel por teclado: flechas/Home/End/Enter sin envoltura | aprobada |
| 63 | 1.197 | puro | ax-inspect.test.mjs | contexto mínimo: fieldset con leyenda como contenedor | aprobada |
| 64 | 1.138 | puro | atspi-guide.test.mjs | guía: consulta por teclado no roba el foco ni repite sola | aprobada |
| 65 | 1.138 | puro | ax-inspect.test.mjs | BEG-093 AC3: un documento nuevo no hereda la identidad del anterior | aprobada |
| 66 | 1.136 | puro | webmcp-content.test.mjs | superficie sin getTools: apoyada pero no enumerable, sin inventar herramientas | aprobada |
| 67 | 1.061 | puro | ax-inspect.test.mjs | veredicto de retorno: vuelve/no vuelve y orden conservado | aprobada |
| 68 | 1.007 | puro | atspi-guide.test.mjs | guía: vacío nunca se anuncia ni se inventa | aprobada |
| 69 | 0.974 | puro | atspi-guide.test.mjs | guía: teclas ajenas a la guía no anuncian | aprobada |
| 70 | 0.413 | puro | atspi-guide.test.mjs | guía: el manifiesto de producción sigue sin debugger ni host_permissions | aprobada |
| 71 | 0.333 | puro | ax-inspect.test.mjs | producción intacta: manifiesto sin debugger ni host_permissions | aprobada |
| 72 | 0.276 | puro | style-inspect.test.mjs | producción intacta: manifiesto sin debugger ni host_permissions | aprobada |

## Sin coste: bloqueadas o no ejecutadas (0, coste cero declarado)

| Nivel | Fichero | Prueba | Estado | Motivo |
|---|---|---|---|---|
| — | — | — | — | sin pruebas en esta situación |
