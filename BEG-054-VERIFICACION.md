# BEG-054 — Evidencia reproducible para revisor independiente

Alcance ACP honesto: ausencia, declaración vacía y capacidades explícitas
se distinguen en la negociación, el resumen final y cada petición de permiso.
Ningún resultado de esta nota debe usarse como oráculo: los comandos de abajo
reproducen cada caso desde cero con el doble fiel de tests/fixtures/acp_stub.py
(proceso Python separado, agente ACP v1 de prueba, etiquetado como doble).

## Vocabulario nuevo (declarado en src/acp.rs, solo _meta de Begira)

- external_declaration: absent | empty | declared
- observer_scope: unknown | declared_external_capabilities | verified_strict_observer
- observer_limit: agent_external_capabilities_unknown:declaration_absent |
  agent_external_capabilities_unknown:no_verified_guarantee |
  agent_external_capability_not_isolated:<cap> (una por capacidad)
- observer_basis: fundamento visible de la etiqueta estricta
- reading_alternative: acp_proposal_result_presentation_with_permission_gating

La etiqueta estricta exige a la vez: externalCapabilities=[] explícito,
_meta "begira.strictObserverGuarantee": true, ninguna capacidad ni transporte
anunciado y protocolo compatible. Begira no inspecciona el interior del
agente ni crea aislamiento de sistema operativo (fuera de alcance).

## Comandos (desde la raíz del worktree)

    CARGO_TARGET_DIR=$PWD/target cargo build
    ./target/debug/begira acp --prompt "explica el fallo" --timeout-ms 5000 -- python3 tests/fixtures/acp_stub.py
    ./target/debug/begira acp --prompt "explica el fallo" --timeout-ms 5000 -- python3 tests/fixtures/acp_stub.py external_empty=1
    ./target/debug/begira acp --prompt "explica el fallo" --timeout-ms 5000 -- python3 tests/fixtures/acp_stub.py external_empty=1 strict_guarantee=1
    ./target/debug/begira acp --prompt "explica el fallo" --timeout-ms 5000 -- python3 tests/fixtures/acp_stub.py external=terminal,filesystem
    CARGO_TARGET_DIR=$PWD/target cargo test --test acp_client absent_empty_and_verified_declarations_are_distinguished

## Antes del arreglo (base 9d61fc7, declaración ausente)

Negociación y resumen final: "strict_observer":true, "observer_limit":[],
sin campos de alcance. La petición de permiso no mostraba alcance alguno.
Los tests nuevos fallaban: negociación unitaria
(parsed sin declaración -> strict_observer) e
absent_empty_and_verified_declarations_are_distinguished en rojo.

## Después del arreglo (salidas reales, campos de alcance)

Ausente: strict_observer:false, external_declaration:"absent",
observer_scope:"unknown",
observer_limit:["agent_external_capabilities_unknown:declaration_absent"],
observer_basis:[], reading_alternative presente; igual en permission_request.

Vacía explícita sin garantía: strict_observer:false,
external_declaration:"empty", observer_scope:"unknown",
observer_limit:["agent_external_capabilities_unknown:no_verified_guarantee"],
observer_basis:["agent_declared_no_external_capabilities"].

Vacía explícita con garantía: strict_observer:true,
observer_scope:"verified_strict_observer", observer_limit:[],
observer_basis:["agent_declared_no_external_capabilities",
"agent_declared_strict_observer_guarantee",
"begira_offers_no_filesystem_or_terminal_to_agent"].

Capacidades explícitas: strict_observer:false,
external_declaration:"declared",
observer_scope:"declared_external_capabilities",
observer_limit:["agent_external_capability_not_isolated:terminal",
"agent_external_capability_not_isolated:filesystem"],
reading_alternative presente y turno completado con propuesta y permiso
presentados (sin degradar en silencio).
Garantía con capacidades declaradas (contradicción): no estricto, límite
por capacidad, turno completado.

## Suite

CARGO_TARGET_DIR=$PWD/target cargo test — verde tras el arreglo
(29 resultados ok, 0 fallos; acp_client 9/9 incluidos los 3 casos nuevos
y el de contradicción).
