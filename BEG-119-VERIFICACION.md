# BEG-119 — Verificación: garantías previas a incorporar modelos

Base `7f6779b`, rama `fix/beg-119-garantias`. Sin push y sin tocar
`begira-home`. Batería nueva en `src/garantias.rs` (solo `#[cfg(test)]`,
declarada en `src/main.rs`): una comprobación ejecutable por garantía
de la tabla de la auditoría (sección 6), ejercitando los mecanismos
reales ya construidos —constructores y superficies públicas de
`tabhost`, `turn`, `findings`, `evidence`, `remote` y `wasmrules`—,
sin dobles complacientes. La cobertura fina de cada mecanismo sigue
en los tests de su módulo (reutilizada, no duplicada).

## Veredicto por criterio

| Criterio | Resultado | Evidencia |
|---|---|---|
| AC1 (cada garantía con comprobación ejecutable sobre el mecanismo real) | Cumple | 8 tests `garantias::` (tabla abajo), 8/8 en perfil ligero y completo |
| AC2 (actuar sin consentimiento, exportar fuera de lo aprobado o seguir tras revocar falla cerrado y declarado) | Cumple | Caso negativo explícito por garantía en la misma batería (motivos/razones literales: `gesture-required`, `binding-mismatch`, `canal_no_coincide_con_actor_medio_gesto`, `empty_fragment_selection`, `unexpected-event-keys`, `no-active-grant`, `turn_revoked`, `session_revoked`) |
| AC3 (ausencia de modelo/integración opcional degrada a «no disponible» declarado sin romper núcleo ni puerta) | Cumple con gap declarado | `modelo_opcional_ausente_degrada_sin_romper_el_nucleo`: en ligero `engine_unavailable`; en completo, complemento inválido rechazado con error declarado; tras degradar, `EvidenceWindow` y `TabHostState` operan en la misma corrida. Puerta pura 53/53 sin binario. **Gap:** el producto aún no integra ningún modelo (Dexter, OmniParser u oráculos): la degradación se ejercita sobre el único huésped opcional real (analizador WASM, BEG-033/068); cualquier modelo futuro debe añadir su propia ausencia declarada pasando esta batería |
| DoD (batería completa en verde con negativos demostrados, lista como requisito previo explícito) | Cumple en el presupuesto fijado | 8/8 batería (ambos perfiles) + 60/60 módulos tocados + 3/3 `findings_journey` (procedencia en `serve`/`draft` reales) + 2/2 `tab_host_integration` + puerta pura 53/53. Esta tabla es el requisito previo: ninguna integración de modelos se incorpora sin mantenerla en verde |

## Tabla garantía → comprobación → caso negativo

| Garantía | Comprobación real (`src/garantias.rs`) | Caso negativo (fallo cerrado declarado) |
|---|---|---|
| Consentimiento (observar ≠ actuar, BEG-007/057) | `consentimiento_observar_no_autoriza_actuar`: cambio sin concesión, gesto falso/ausente, observación WebMCP aceptada y `TurnManager::begin_effect` | `no-active-grant` y `gesture-required` sin concesión; delegar tras solo observar: `no_presentation` con `executionsAuthorized:0`; turno sin concesión: `no_turn`; token ajeno: `turn_denied` |
| Alcance (solo sesiones/aplicaciones autorizadas) | `alcance_solo_binding_autorizado`: `TabHostState` con binding exacto e `InvitationStore::validate` | Otra pestaña/origen/documento: `binding-mismatch` (accepted=1, rejected=3); otro destinatario: `recipient_mismatch` |
| Procedencia (BEG-108) | `procedencia_completa_parcial_o_invalida_sin_derivar`: `validate_provenance`/`validate_provenance_json` + línea Markdown; reusa la integración `findings_journey::provenance_verdict_export_draft_gate_and_artefact_intact` (`serve?format=procedencia` + CLI `finding draft` gates) | Canal contradictorio: `invalida` (`canal_no_coincide_con_actor_medio_gesto`); sin ejes al importar: `actor_ausente`/`medio_ausente`/`gesto_ausente` (sin derivar); artefacto intacto (`artefacto_intacto:true`, texto sin cambios) |
| Retención acotada (BEG-109, `RETENCIONES.md`) | `retencion_acotada_con_descarte_declarado`: `EvidenceWindow` de 120 bytes forzada más allá de su cota | `dropped_facts=2`, `dropped_bytes=100`, marca `truncated`/incompleta; hecho sobredimensionado: `OversizedFact` sin tocar el estado |
| Exportación solo aprobada | `exportacion_solo_contenido_aprobado`: `parse_fragment_list` + `assemble_finding` + `to_json`/`to_markdown`/`summary_json` | Lista vacía/desconocida: error; ensamblar sin fragmentos: `empty_fragment_selection`; centinela no autorizado ausente en las tres salidas, `pantalla`/`criterio` `null`, `publicado:false`, `tareas_abiertas:false` |
| Inferencia externa (nada privado sale por defecto) | `inferencia_externa_nada_privado_sale_por_defecto`: cambio con `value` en `TabHostState`, `validate_json`/`list_json` de invitaciones; reusa `findings::module_surface_has_no_network_or_external_processes` y la puerta pura («foco emite tag/role, jamás su valor») | `unexpected-event-keys` con accepted=0 y el secreto ausente de respuesta y estado; token inválido: 403 `invite_invalid`; token jamás presente en validar/listar |
| Revocación (parar revoca) | `revocacion_parar_revoca_nuevas_operaciones`: `revoke` en `TabHostState`, `TurnManager::revoke`, `InvitationStore::revoke_all` | Tras revocar: observación y delegación `no-active-grant`, efecto `turn_revoked`, invitación `session_revoked`; nada nuevo entra (contadores intactos) |
| Modelos opcionales | `modelo_opcional_ausente_degrada_sin_romper_el_nucleo`: `RuleHost::new`/`run` en ambos perfiles + núcleo operativo tras degradar; puerta pura sin binario (53/53) | Ligero: `engine_unavailable` declarado; completo: complemento inválido rechazado con error tipado (≠ `engine_unavailable`), sin pánico ni éxito falso. **Gap:** sin modelo integrado todavía — ver AC3 |

Reusos sin duplicar (ya cubren su garantía en su módulo):
consentimiento/delegación en `tabhost::tests` y `web_delegate::tests`;
alcance en `atspi::tests::sello_exacto_acepta_solo_app_y_ventana_elegidas`
y `mcp_stdio::two_scopes_do_not_cross`; procedencia en
`findings::tests::provenance_verdict_*` y la integración citada;
retención en las cinco cotas de BEG-109 (`RETENCIONES.md`) y
`correlation::retention_is_bounded_under_mass_ingest`; exportación
en `findings::tests::unauthorized_sentinel_never_reaches_exports_list_or_disk`;
revocación en `turn::tests::revocacion_entre_dos_acciones_y_no_aplicado`
y `web_delegate::tests::revocation_before_execution_blocks_and_counts_zero`.

## Comandos y recuentos

Entorno: `TMPDIR=/dev/shm/beg119tmp` (`/tmp` al 100%) y
`CARGO_TARGET_DIR=$PWD/target-b119` (directorio de compilación
retirado tras las corridas, sin tocar nada ajeno).

```
cargo test --locked --no-default-features --bin begira garantias::   # 8 passed; 0 failed
cargo test --locked --bin begira garantias::                         # 8 passed; 0 failed (perfil completo, wasmtime)
cargo test --locked --no-default-features --bin begira -- tabhost:: turn:: findings:: evidence:: remote::  # 60 passed; 0 failed
cargo test --locked --no-default-features --test findings_journey --test tab_host_integration  # 3 passed + 2 passed
node lab/042-puertas/run-puertas.mjs --nivel puro --sin-registro     # puro: estado=ok 53/53 aprobadas, 0 fallidas, 0 bloqueadas
```

Warnings en la compilación de tests: 4 preexistentes en ficheros no
tocados (`pipelinek.rs`, `jsonwire.rs`, `tabhost.rs`); ninguno en
`src/garantias.rs` ni en el cambio de `src/main.rs`.

## Límites declarados

- La batería ejercita los mecanismos reales por sus superficies de
  módulo (los mismos constructores que usa el binario); el camino
  HTTP/CLI completo de procedencia ya lo cubre
  `findings_journey` (reutilizado arriba, no duplicado). No se
  añadieron dobles ni un arnés nuevo de servidor.
- «Inferencia externa» se ejercita sobre las superficies reales que
  podrían filtrar (valores observados, tokens, publicación de
  hallazgos): no existe ninguna ruta de inferencia/LLM en el
  producto; si un modelo futuro la abre, debe pasar esta batería y
  la degradación de AC3 antes de incorporarse.
- No se ha corrido la suite completa de integración (presupuesto
  acotado a batería + módulos tocados + las dos integraciones que
  reutiliza la tabla); la puerta pura sí corrió completa (53/53).
