# BEG-106 — Coste individual de la suite de puertas

Generado en la corrida 1 (2026-12-18T15:12:39.402Z) con `node lab/042-puertas/run-puertas.mjs --coste <ruta>` (nivel pedido: todo).
Equipo: bazzite-rubentxu, Intel(R) Xeon(R) CPU E5-2682 v4 @ 2.50GHz (64 núcleos), Node v25.9.0, cargo 1.99.0 (5f94df478 2026-08-27).

Mediciones de este equipo en esta corrida; no son tiempos de referencia de otra máquina.

Cada duración es el tiempo del cuerpo de la prueba medido con `performance.now()` por el preload `medir-tiempos.mjs`.
La suma de costes individuales no es el muro del nivel: los ficheros corren en paralelo, así que la suma lo puede superar.
El presupuesto de la pirámide se compara contra la suma; el muro se declara en su columna.

## Totales por nivel frente a la pirámide

| Nivel | Pirámide | Suma de costes (ms) | Muro del nivel (ms) | Presupuesto (ms) | Frente a la suma | Con coste |
|---|---|---|---|---|---|---|
| puro | básico | 124.359 | 491 | 30000–90000 | por debajo | 53/53 |
| integracion | medio | 772.556 | 760 | 120000–300000 | por debajo | 19/19 |
| conjunto (puro + integración) | pesado | 896.915 | 1251 | 300000–900000 | por debajo | 72/72 |

## Ranking de coste descendente (72 pruebas medidas)

| # | Coste (ms) | Nivel | Fichero | Prueba | Estado |
|---|---|---|---|---|---|
| 1 | 329.897 | integracion | background.test.mjs | BEG-043 AC1: la lista inmediata pre-concesión llega al anfitrión tras confirmar | aprobada |
| 2 | 79.299 | integracion | background.test.mjs | BEG-043 AC3: tras parar y navegar la instantánea no recupera vigencia y ejecuciones en cero | aprobada |
| 3 | 47.099 | integracion | webmcp.test.mjs | sustituir por el mismo nombre invalida la identidad anterior; retirar invalida todo | aprobada |
| 4 | 46.867 | integracion | background.test.mjs | BEG-043 AC2: reconexión reenvía la instantánea vigente sin cambio de página | aprobada |
| 5 | 36.146 | integracion | webmcp.test.mjs | revocar borra el catálogo activo (tumbas revocadas) y sin concesión no hay catálogo | aprobada |
| 6 | 32.994 | integracion | webmcp.test.mjs | instantánea aceptada: catálogo con identidad, marco, formulario y efectos | aprobada |
| 7 | 32.659 | integracion | background.test.mjs | gesto explícito comparte solo esta pestaña y su documento | aprobada |
| 8 | 28.778 | integracion | background.test.mjs | cambio de origen y cierre de pestaña revocan al instante | aprobada |
| 9 | 26.206 | integracion | webmcp.test.mjs | efectos no declarados se rechazan (nunca «seguro» por defecto) y nada cruza | aprobada |
| 10 | 16.881 | integracion | background.test.mjs | reconexión del anfitrión: la concesión se reenvía solo con gesto vigente | aprobada |
| 11 | 15.366 | integracion | background.test.mjs | dejar de compartir detiene al observador y al anfitrión | aprobada |
| 12 | 15.23 | integracion | background.test.mjs | navegación invalida referencias antiguas (tabs.onUpdated loading) | aprobada |
| 13 | 15.066 | integracion | web-delegate.test.mjs | identidad JS == identidad Rust para la misma instantánea | aprobada |
| 14 | 14.796 | integracion | background.test.mjs | ningún valor de formulario ni cuerpo de red cruza (doble capa) | aprobada |
| 15 | 13.742 | integracion | background.test.mjs | otra pestaña, iframe, otro origen y otro documento no heredan | aprobada |
| 16 | 6.515 | integracion | web-delegate.test.mjs | anfitrión: revocación antes de ejecutar deja cero ejecuciones | aprobada |
| 17 | 6.406 | puro | style-inspect.test.mjs | inspección correlaciona geometría, estilo, fuente, variante, tema y regla | aprobada |
| 18 | 6.259 | puro | style-inspect.test.mjs | cascada BEG-092: sin ganadora decidible hay incertidumbre y ninguna atribución | aprobada |
| 19 | 5.559 | integracion | web-delegate.test.mjs | anfitrión: incierto no se reenvía y reconcilia por observación | aprobada |
| 20 | 4.859 | integracion | web-delegate.test.mjs | anfitrión: navegación invalida la ejecución pendiente | aprobada |
| 21 | 4.855 | puro | webmcp-content.test.mjs | clasifica declarativa con formulario e imperativa con efectos declarados, sin ejecutar | aprobada |
| 22 | 4.775 | puro | style-inspect.test.mjs | zoom: escala e innerWidth distintos en dos temas no crean desviación | aprobada |
| 23 | 4.624 | puro | style-inspect.test.mjs | truncamiento: medición con tolerancia y recorte exigido | aprobada |
| 24 | 4.597 | integracion | web-delegate.test.mjs | anfitrión: silencio bloquea la concesión y deja cero escrituras | aprobada |
| 25 | 4.419 | puro | web-delegate.test.mjs | ejecutor: identidad concedida coincide y despacha una sola vez | aprobada |
| 26 | 4.359 | puro | webmcp.test.mjs | panel: muestra declarativa/imperativa, formulario, efectos y degradación | aprobada |
| 27 | 4.319 | puro | style-inspect.test.mjs | cascada BEG-092 AC1: con .base y #titulo la ganadora es #titulo, no la perdedora | aprobada |
| 28 | 4.012 | puro | content.test.mjs | probe describe origen, documento y capacidades sin valores | aprobada |
| 29 | 3.962 | puro | ax-inspect.test.mjs | nombre: aria-labelledby une las fuentes en orden | aprobada |
| 30 | 3.603 | puro | background.test.mjs | sin gesto no hay observación ni mensajes al anfitrión | aprobada |
| 31 | 3.576 | puro | web-delegate.test.mjs | ejecutor: sin superficie no despacha; rechazo de executeTool es incierto | aprobada |
| 32 | 3.564 | puro | atspi-guide.test.mjs | guía: ráfaga idéntica anuncia una sola vez y cuenta el resto | aprobada |
| 33 | 3.473 | puro | style-inspect.test.mjs | em BEG-092 AC2: el inspector resuelve el em contra el padre y sin padre no afirma | aprobada |
| 34 | 3.106 | puro | style-inspect.test.mjs | token: defecto solo con referencia aplicable y desviación real | aprobada |
| 35 | 3.018 | puro | style-inspect.test.mjs | zoom BEG-092 AC3: variar solo el zoom no convierte ni desconierte un token | aprobada |
| 36 | 2.822 | puro | ax-inspect.test.mjs | roles implícitos y explícito; estados focused/disabled/checked | aprobada |
| 37 | 2.51 | puro | ax-inspect.test.mjs | panel real: navegar jamás llama a focus() sobre las opciones | aprobada |
| 38 | 2.453 | puro | style-inspect.test.mjs | sin referencia en la página: propuesta, jamás defecto | aprobada |
| 39 | 2.174 | puro | ax-inspect.test.mjs | tabulación observable: tabindex>0 primero; -1, disabled y oculto fuera | aprobada |
| 40 | 2.166 | puro | webmcp-content.test.mjs | superficie histórica en navigator se reconoce como tal | aprobada |
| 41 | 2.081 | puro | content.test.mjs | route lleva solo pathname, nombres de clave y hash-ruta limpia | aprobada |
| 42 | 2.075 | puro | webmcp-content.test.mjs | sin superficie: supported:false y la observación básica sigue emitiendo | aprobada |
| 43 | 2.033 | puro | style-inspect.test.mjs | campo excluido en la región: visual omitida y ningún valor filtrado | aprobada |
| 44 | 2.019 | puro | style-inspect.test.mjs | control negativo sin truncamiento: geometría limpia y token conforme | aprobada |
| 45 | 1.804 | puro | style-inspect.test.mjs | token: sin referencia identificable solo propuesta y sin medida pendiente | aprobada |
| 46 | 1.79 | puro | background.test.mjs | panel: muestra origen, documento, capacidades y cobertura (AC#1) | aprobada |
| 47 | 1.711 | puro | style-inspect.test.mjs | token: equivalencia px/rem con raíz 16 solo cuando propiedad y contexto permiten | aprobada |
| 48 | 1.706 | puro | web-delegate.test.mjs | ejecutor: sustituida tras el permiso no despacha (identidad distinta) | aprobada |
| 49 | 1.685 | puro | style-inspect.test.mjs | tema oscuro por clase en la raíz | aprobada |
| 50 | 1.656 | puro | webmcp-content.test.mjs | sustitución y retirada emiten instantáneas nuevas; contadores a cero | aprobada |
| 51 | 1.584 | puro | content.test.mjs | cambio de ruta detectado por sondeo; parar silencia todo | aprobada |
| 52 | 1.539 | puro | ax-inspect.test.mjs | nombre: aria-label gana al contenido; <label> nombra al input | aprobada |
| 53 | 1.491 | puro | content.test.mjs | foco en un control emite tag/role, jamás su valor | aprobada |
| 54 | 1.473 | puro | ax-inspect.test.mjs | panel por teclado: flechas/Home/End/Enter sin envoltura | aprobada |
| 55 | 1.424 | puro | atspi-guide.test.mjs | guía: pausa por teclado detiene anuncios sin mover el foco | aprobada |
| 56 | 1.358 | puro | style-inspect.test.mjs | token: desigualdad comparable registra regla, variante y dimensión | aprobada |
| 57 | 1.331 | puro | ax-inspect.test.mjs | sin nombre: null declarado y el value jamás es el nombre | aprobada |
| 58 | 1.319 | puro | webmcp-content.test.mjs | sin anotaciones afirmativas los efectos son desconocidos, nunca seguros | aprobada |
| 59 | 1.267 | puro | atspi-guide.test.mjs | guía: consulta por teclado no roba el foco ni repite sola | aprobada |
| 60 | 1.264 | puro | ax-inspect.test.mjs | BEG-093 AC2: reordenar anónimos altera la secuencia; sustituir informa identidad nueva | aprobada |
| 61 | 1.259 | puro | style-inspect.test.mjs | evidencia visual: omitida con excluidos, clip acotado si no | aprobada |
| 62 | 1.234 | puro | ax-inspect.test.mjs | BEG-093 AC1: identidad anónima estable y sin depender del índice | aprobada |
| 63 | 1.196 | puro | webmcp-content.test.mjs | superficie sin getTools: apoyada pero no enumerable, sin inventar herramientas | aprobada |
| 64 | 1.189 | puro | ax-inspect.test.mjs | contexto mínimo: fieldset con leyenda como contenedor | aprobada |
| 65 | 1.167 | puro | ax-inspect.test.mjs | escape de tabulación: primer id fuera del diálogo | aprobada |
| 66 | 1.163 | puro | ax-inspect.test.mjs | BEG-093 AC3: un documento nuevo no hereda la identidad del anterior | aprobada |
| 67 | 1.087 | puro | ax-inspect.test.mjs | veredicto de retorno: vuelve/no vuelve y orden conservado | aprobada |
| 68 | 1.008 | puro | atspi-guide.test.mjs | guía: vacío nunca se anuncia ni se inventa | aprobada |
| 69 | 0.989 | puro | atspi-guide.test.mjs | guía: teclas ajenas a la guía no anuncian | aprobada |
| 70 | 0.372 | puro | atspi-guide.test.mjs | guía: el manifiesto de producción sigue sin debugger ni host_permissions | aprobada |
| 71 | 0.348 | puro | style-inspect.test.mjs | producción intacta: manifiesto sin debugger ni host_permissions | aprobada |
| 72 | 0.282 | puro | ax-inspect.test.mjs | producción intacta: manifiesto sin debugger ni host_permissions | aprobada |

## Sin coste: bloqueadas o no ejecutadas (0, coste cero declarado)

| Nivel | Fichero | Prueba | Estado | Motivo |
|---|---|---|---|---|
| — | — | — | — | sin pruebas en esta situación |
