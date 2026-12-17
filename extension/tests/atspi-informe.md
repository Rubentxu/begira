# BEG-014 — Adaptador AT-SPI acotado, guía por teclado y contraste del árbol

## Qué se construyó y dónde vive

| Pieza | Archivo | Rol |
|---|---|---|
| Núcleo puro (sin I/O) | `src/atspi.rs` | Sello exacto app+ventana, descarte contado, pérdida de cobertura registrada, anunciador con pausa/consulta/deduplicación, contraste árbol↔recorrido tipado |
| Lector real del bus | `extension/tests/atspi-adapter.py` | Lee pyatspi de la sesión, aplica el mismo sello, emite JSON con cobertura y descartes |
| Guía del panel (QA) | `extension/atspi-guide.js` | Pausa `p` y consulta `?`/`h` sin `focus()`, ráfaga idéntica anunciada una vez |
| Montaje de ensayo | `extension/tests/atspi-ensayo-gtk.py` | Ventana GTK con botón enfocado con nombre, botón sin nombre y entrada |
| Tests automáticos | `src/atspi.rs`, `extension/tests/atspi_adapter_test.py`, `extension/tests/atspi-guide.test.mjs` | Advergos puros y con fakes, separados de la garantía humana |

Decisión de implementación: Rust std no habla D-Bus AT-SPI sin
dependencias nuevas y el producto solo admite wasmtime (BEG-033);
por eso el lector vive como herramienta QA versionada en Python
(pyatspi) y las reglas del acotado viven puras en Rust, donde
`cargo test` las cubre. La extensión en producción no cambia:
sigue sin `debugger` ni `host_permissions` (BEG-007 intacto) y
`atspi-guide.js` no se declara en el manifiesto.

## Corrida real contra el árbol (automatizada, sin escucha)

Detalle en `atspi-evidencia.txt`. Resumen: con el ensayo abierto,
el árbol leído acotado al sello (`python3` +
`Begira ensayo AT-SPI BEG-014`) reporta el botón
«Abrir diálogo correcto» con `focused=true`, el botón sin etiqueta
con `name=null` (ausencia declarada) y 4 aplicaciones del sistema
descartadas y contadas. Al cerrar el ensayo, la misma orden
devuelve `coverage=app_gone`, `exit=3` y árbol vacío. Con otra
ventana en el sello, `coverage=window-mismatch`.

Contraste fuente declarada ↔ árbol AT-SPI (sin discrepancias):

| Elemento | Fuente (ensayo) | Árbol leído | Veredicto |
|---|---|---|---|
| Botón principal | etiqueta «Abrir diálogo correcto», foco agarrado | `button`, ese nombre, `focused=true` | coincide |
| Botón sin etiqueta | sin nombre accesible | `button`, `name=null` | ausencia en ambos |
| Entrada | placeholder, sin nombre accesible | `text`, `name=null` | ausencia en ambos |
| Otras apps | fuera del ensayo | enumeradas, descartadas (4) | nunca en el árbol |

Límite declarado: Chrome de Flatpak, en dos intentos con perfil
QA aislado en `/tmp`, no publicó árbol en el bus AT-SPI anfitrión;
el contraste DOM/CDP↔AT-SPI del montaje web no fue ejecutable y
no se declara hecho (el de BEG-009 por CDP sigue vigente).

## Advergos ejecutados (automáticos)

- Otra aplicación: descartada y contada, sus nodos nunca llegan
  (fakes en Python, puro en Rust, corrida real con 4 descartes).
- Pérdida de cobertura al cerrar la app / retirar el permiso:
  registrada como `app_gone`; tras ella, ni el sello correcto se
  acepta (Rust) y el lector emite árbol vacío (real + fakes).
- Pausa por teclado (`p`): detiene anuncios automáticos (contados
  como `suppressedPaused`) sin llamar a `focus()` ni mover
  `document.activeElement` (espía en el test JS).
- Consulta por teclado (`?`/`h`): responde lo actual incluso en
  pausa, sin robar el foco; lo consultado no se repite solo.
- Ráfaga de 5 anuncios idénticos: 1 entregado, 4 suprimidos.
- App sin AT-SPI / sin registro: `app_gone` / `registry_absent`
  declaradas, árbol vacío, cero datos inventados.

## Garantía humana PENDIENTE (no ejecutada, no fingida)

Falta la pasada de una persona ciega con Orca en Wayland
confirmando lo que realmente escucha. Que Orca esté instalado o
corra en el montaje automatizado no equivale a esa confirmación,
igual que la inyección sintética no sustituyó el gesto manual de
BEG-007. Sin captura de audio y sin conformidad WCAG declarada,
el procedimiento que la cerraría es:

1. Abrir el ensayo GTK (y, si el bus lo permite, el panel web de
   BEG-009) con Orca activo en esta sesión Wayland.
2. Recorrer con Orca hasta el botón «Abrir diálogo correcto» y
   anotar literalmente nombre, rol y anuncio oídos; repetir con
   el botón sin nombre y con la entrada.
3. Contrastar lo anotado contra la columna «Árbol leído» de la
   tabla anterior: toda diferencia nombre/foco/anuncio se declara
   como discrepancia (el núcleo `contrast` de `src/atspi.rs`
   tipifica nombre/rol/foco; el anuncio oído lo aporta la persona).
4. Probar la guía solo con teclado: `p` pausa (sin que la tarea
   observada pierda su foco), `?` consulta lo actual, y comprobar
   que un cambio repetido no se anuncia en bucle.
5. Adjuntar la anotación firmada de la persona a esta evidencia y
   solo entonces marcar el criterio #2 y el DoD como cumplidos.

Hasta entonces: criterios #1 y #3 quedan cubiertos por tests
automáticos; el #2 y el DoD quedan **pendientes declarados**,
separados de esos tests en esta misma carpeta.

## Cómo reproducir

```
python3 extension/tests/atspi_adapter_test.py
node --test extension/tests/atspi-guide.test.mjs
CARGO_TARGET_DIR=$PWD/target cargo test --bin begira atspi
setsid -f python3 extension/tests/atspi-ensayo-gtk.py
python3 extension/tests/atspi-adapter.py --app python3 \
    --window "Begira ensayo AT-SPI BEG-014" --max-nodes 60
```
