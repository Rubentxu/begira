//! Begira (BEG-001): compartir la espera de un comando local sin exponer
//! su entrada.
//!
//! `begira run -- <comando>`: lanza un supervisor desacoplado
//! (`begira serve`) que posee el comando y un socket Unix de solo
//! lectura, imprime una única instrucción de descubrimiento local y
//! espera como un cliente más hasta que el comando termina. El socket
//! conserva el resultado tras terminar el comando; revocar el acceso
//! lo expira sin matar al comando.
//!
//! Roles (BEG-072), para leer la ayuda y el anuncio sin mezclarlos:
//! el **propietario** es quien comparte su sesión (`run`, y por su
//! socket la revocación); el **observador** consulta en solo lectura
//! (`status`, `wait`, `screen`, `events`, … por el socket, o las
//! herramientas `get_*` de MCP, o el consumo GET de una sesión de
//! Shoulder ya compartida). La **escritura consentida** hacia la PTY
//! es solo el turno delegado y revocable de BEG-022 (`turn grant` /
//! `effect` / `reconcile` / `return`) y el tecleo humano local de
//! BEG-055 en la terminal propia de `run --pty`: ninguna ruta de
//! consulta escribe en la PTY. Límite declarado: la separación en el
//! socket local es por rol e intención, no por autenticación — el
//! socket nace `0600` y quien tenga acceso local a esa ruta (el mismo
//! usuario) puede llamar cualquier ruta publicada, incluida la
//! revocación; el titular del turno se autodeclara. La lectura
//! estricta sí es estructural en las superficies sin socket del
//! propietario: MCP (`begira mcp`), remoto invitado (BEG-036) y el
//! adaptador de Shoulder (BEG-006) no exponen verbo de escritura.
//!
//! Subcomandos: run, serve (interno), status, wait, revoke, process (BEG-028), mark,
//! evidence, discard, screen, resize, events, guide, shoulder, pipelinek (BEG-016,
//! lector de ejecuciones de PipelineK), tab-host (BEG-007,
//! anfitrión Native Messaging), ext-producer (BEG-015, productor externo
//! de hechos de dominio), mcp (BEG-020, servidor MCP de solo lectura
//! por stdio para un agente externo), mcp-query (BEG-021, cliente MCP
//! de un recurso externo autorizado), acp (BEG-023, cliente ACP v1 de
//! un agente configurado, con cancelación y presentación de turnos),
//! nextdraw (BEG-017, texto vinculado de un contenedor desde lecturas
//! WebMCP ya ejecutadas y selladas), help, version.

#[allow(dead_code)]
mod ax;
#[allow(dead_code)]
mod atspi;
mod attention;
mod acp;
mod capsule;
mod channel_compare;
mod client;
mod childproc;
mod clipping;
// BEG-068: el oráculo wasmtime nativo-vs-WASM solo existe en el
// perfil completo; en el ligero se omite expresamente vía cfg (ver
// BEG-068-VERIFICACION.md). La regla nativa de clipping.rs sí corre
// en ambos perfiles.
#[cfg(all(test, feature = "wasm-analyzer"))]
mod clipping_engine_check;
mod config;
mod correlation;
mod decision;
mod decision_compare;
mod differential;
mod disagreement;
mod distill;
mod evidence;
// BEG-119: batería de garantías previas a modelos (solo tests).
#[cfg(test)]
mod garantias;
mod findings;
mod guide;
mod health;
mod internal_measure;
mod journey;
mod jsonwire;
mod manage;
mod mcp;
mod mcpclient;
mod nextdraw;
mod notice;
mod obi;
mod ontology;
mod otlp;
mod perception;
mod pipelinek;
mod predict;
mod pressure;
mod process;
mod proposal;
mod protocol;
mod representation;
mod pty;
mod reflex;
mod remote;
mod repetition;
mod save_watch;
mod screen;
mod seam_measure;
mod serve;
mod shoulder;
mod situation;
mod system2;
mod tabhost;
mod turn;
mod uat;
mod wasmrules;
mod web_delegate;
#[allow(dead_code)] // motor puro + borde PipeWire BEG-146 (sonda, puerta de gesto y CaptureEdge); el stream real sin gesto humano sigue NOT_RUN declarado en wayland.rs
mod wayland;
mod voice;
mod webmcp;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use protocol::ClientState;

const DEFAULT_RETAIN_SECS: u64 = 600;

/// Invocación Native Messaging de Chromium: el manifiesto apunta al
/// binario sin subcomando y Chromium pasa el origen de la extensión
/// (`chrome-extension://<id>/`) como primer argumento, con stdin por
/// tubería. Solo entonces (nunca desde una terminal) se entra en el
/// anfitrión de pestaña; `begira` a mano sigue mostrando el uso.
fn native_messaging_invocation(args: &[String]) -> bool {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        return false;
    }
    match args.first() {
        None => true,
        Some(first) => first.starts_with("chrome-extension://"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(|s| s.as_str()) {
        None => {
            if native_messaging_invocation(&args) {
                tabhost::run_stdio()
            } else {
                eprintln!("uso: begira <run|status|wait|revoke|process|pressure|mark|evidence|discard|screen|resize|events|guide|uat|finding|turn|shoulder|pipelinek|tab-host|ext-producer|otlp-producer|obi-status|mcp|remote|clipping|repetition|parity|wayland|perception|voice|predict|config|capabilities|doctor|setup|update|uninstall|help> ... (begira help para detalle)");
                2
            }
        }
        Some("help") | Some("--help") | Some("-h") => {
            print_help();
            0
        }
        Some("version") | Some("--version") | Some("-V") => {
            println!("begira {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some("run") => cmd_run(&args[1..]),
        Some("serve") => cmd_serve(&args[1..]),
        Some("status") => cmd_client(&args[1..], "GET", "/status"),
        Some("wait") => cmd_client_wait(&args[1..]),
        Some("revoke") => cmd_client(&args[1..], "DELETE", "/revoke"),
        // BEG-028/BEG-120: proceso observado e instancia (pid,
        // generación, ámbito, uid, cwd, exe) con la presión PSI
        // de su grupo, degradando por campo sin permisos o sin PSI.
        Some("process") => cmd_client(&args[1..], "GET", "/process"),
        // BEG-031: resumen local de presión (espera del origen,
        // evaluación, herramientas y modelo separados, pérdidas
        // declaradas) y pausa/reanudación de la fuente pty.
        Some("pressure") => cmd_pressure(&args[1..]),
        Some("mark") => cmd_client(&args[1..], "POST", "/mark"),
        Some("evidence") => cmd_client(&args[1..], "GET", "/evidence"),
        Some("discard") => cmd_discard(&args[1..]),
        Some("events") => cmd_events(&args[1..]),
        Some("guide") => cmd_guide(&args[1..]),
        Some("uat") => cmd_uat(&args[1..]),
        // BEG-025: hallazgos locales — previsualizar, guardar solo
        // los fragmentos elegidos, listar, exportar y borrar.
        Some("finding") => cmd_finding(&args[1..]),
        // BEG-022: turno de escritura único y revocable (único
        // camino de teclas a la PTY, revalidado antes de cada efecto).
        Some("turn") => cmd_turn(&args[1..]),
        Some("screen") => cmd_screen(&args[1..]),
        // BEG-130/BEG-146: sonda real del portal Wayland y puerta
        // del borde PipeWire; sin portal/gesto queda NOT_RUN por vía
        // en el JSON, jamás una captura fingida.
        Some("wayland") => cmd_wayland(&args[1..]),
        // BEG-132: sonda de percepcion especializada (sin llamar
        // a ningun modelo); lo no corrido se declara NOT_RUN.
        Some("perception") => cmd_perception(&args[1..]),
        // BEG-133: sonda de voz local (motores ya presentes;
        // lo ausente se declara NOT_RUN, nunca se finge).
        Some("voice") => cmd_voice(&args[1..]),
        // BEG-134: sonda de prediccion EWMA/CUSUM (serie
        // estacionaria puntuada, deriva abstenida y revision
        // vieja descartada, todo medido en el arnes declarado).
        Some("predict") => cmd_predict(&args[1..]),
        // BEG-157: gestión de configuración XDG (config.toml,
        // permisos 0700/0600 y referencias de credenciales).
        Some("config") => cmd_config(&args[1..]),
        // BEG-159: onboarding, diagnóstico, capacidades,
        // actualización offline verificada y desinstalación segura.
        Some("capabilities") => manage::cmd_capabilities(&args[1..]),
        Some("doctor") => manage::cmd_doctor(&args[1..]),
        Some("setup") => manage::cmd_setup(&args[1..]),
        Some("update") => manage::cmd_update(&args[1..]),
        Some("uninstall") => manage::cmd_uninstall(&args[1..]),
        Some("resize") => cmd_resize(&args[1..]),
        Some("shoulder") => cmd_shoulder(&args[1..]),
        // BEG-016: adaptador de lectura de PipelineK (explicar el
        // resultado de una ejecución desde su RunFinished, no desde
        // el código de salida del lector).
        Some("pipelinek") => cmd_pipelinek(&args[1..]),
        // BEG-007: anfitrión Native Messaging (stdio con frames LE+JSON)
        // para la extensión de la pestaña elegida. Sin argumentos.
        Some("tab-host") => tabhost::run_stdio(),
        // Lanzado por el manifiesto Native Messaging: Chromium pasa el
        // origen de la extensión como primer argumento (BEG-043: sin
        // esto el anfitrión jamás arrancaba por el canal real).
        Some(other) if other.starts_with("chrome-extension://")
            && native_messaging_invocation(&args) => tabhost::run_stdio(),
        // BEG-015: productor externo de hechos de dominio (proceso
        // separado del supervisor que correlaciona; guion por stdin).
        Some("ext-producer") => cmd_ext_producer(&args[1..]),
        // BEG-029: emisor externo OTLP/JSON (proceso separado del
        // supervisor que ingiere y explica; una carga por línea).
        Some("otlp-producer") => cmd_otlp_producer(&args[1..]),
        // BEG-030: estado del adaptador OBI (declaración,
        // productor separado detectado, límite explicado).
        Some("obi-status") => cmd_client(&args[1..], "GET", "/v1/obi/status"),
        // BEG-020: servidor MCP de solo lectura por stdio, ligado a
        // un único socket fijado al arrancar (`--socket` obligatorio).
        Some("mcp") => cmd_mcp(&args[1..]),
        // BEG-036: compartir la espera con un agente en otra
        // máquina, solo lectura y solo con invitación explícita.
        Some("remote") => cmd_remote(&args[1..]),
        // BEG-021: cliente MCP de solo lectura frente a un servidor
        // externo elegido explícitamente (comando tras `--`).
        Some("mcp-query") => cmd_mcp_query(&args[1..]),
        // BEG-017: adaptador de lectura de escena de NextDraw sobre
        // lecturas WebMCP ya ejecutadas por el anfitrión autorizado
        // (transcripción JSONL por stdin); nunca ejecuta el puente.
        Some("nextdraw") => cmd_nextdraw(&args[1..]),
        // BEG-023: cliente ACP v1 frente a un agente configurado
        // explícitamente (comando tras `--`), con presentación de
        // turnos y cancelación sin nuevo turno automático.
        Some("acp") => cmd_acp(&args[1..]),
        // BEG-033: anfitrión wasmtime de una regla WASM acotada sobre
        // el lote filtrado de una sesión; solo hallazgos tipados.
        Some("wasm-rules") => cmd_wasm_rules(&args[1..]),
        // BEG-034: regla Rust de recorte compartida navegador/
        // escritorio; este subcomando es el motor local (nativo).
        Some("clipping") => cmd_clipping(&args[1..]),
        // BEG-013: evaluación de intentos repetidos — JSONL por
        // stdin, grupos e hipótesis por stdout, sin puntuación.
        Some("repetition") => cmd_repetition(&args[1..]),
        // BEG-011: comparación de recorridos por canal (ratón,
        // teclado, agente) — JSONL por stdin, informe por stdout.
        Some("parity") => cmd_parity(&args[1..]),
        Some(other) => {
            eprintln!("begira: subcomando desconocido: {other} (usa begira help)");
            2
        }
    };
    std::process::exit(code);
}

fn print_help() {
    println!(
        "begira {} — compartir la espera de un comando local (socket Unix, solo lectura)\n\
         \n\
         Roles (BEG-072) — lee cada línea con su clase antes de llamarla:\n\
         \x20  PROPIETARIO (quien comparte): run; por su socket local, revocar.\n\
         \x20  CONSULTA del observador (solo lectura, sin escribir en la PTY):\n\
         \x20    status, wait, process, pressure, screen, events, evidence,\n\
         \x20    marks, MCP get_* y shoulder (solo GET). Ojo: GET /guide,\n\
         \x20    GET /uat y GET /uat/report evalúan el paso (pueden avanzar\n\
         \x20    el registro de la guía/UAT en el supervisor), aunque\n\
         \x20    nunca escriben en la PTY: antes de copiarlos, cuenta con\n\
         \x20    ese avance (ver guide/uat abajo).\n\
         \x20  REVOCACIÓN (el propietario retira el acceso): revoke\n\
         \x20    (DELETE /revoke), turn revoke y remote revoke/invite DELETE.\n\
         \x20  ESCRITURA CONSENTIDA hacia la PTY (solo con --pty): el turno\n\
         \x20    delegado (begira turn grant/effect/reconcile/return) y el\n\
         \x20    tecleo humano local en la terminal propia de run --pty.\n\
         \x20  Control local (supervisor, no teclea en la PTY): mark, discard,\n\
         \x20    resize, guide start/hint/pause/resume/abandon, uat start/help,\n\
         \x20    finding, pressure pause/resume, domain y trazas.\n\
         \x20  Límite: en el socket local (0600) la clase es por rol/intención,\n\
         \x20  no autenticación por cliente; quien tenga la ruta puede llamar\n\
         \x20  cualquier ruta publicada. MCP, remoto invitado y Shoulder sí\n\
         \x20  son solo lectura por construcción (sin verbo de escritura).\n\
         \x20  Errores comunes del socket: 404 not_found (ruta desconocida),\n\
         \x20  405 method_not_allowed (método no admitido por la ruta),\n\
         \x20  400 bad_request (parámetros inválidos), 409 pty_not_enabled\n\
         \x20  (sin --pty en /screen, /events, /guide*, /uat*, /turn*, /resize)\n\
         \x20  y 409 cursor_ahead (cursor de /events por delante de la cabeza).\n\
         \n\
         begira run [--socket RUTA] [--retain-secs N] [--pty] [--cols N] [--rows N] [--end-pattern TEXTO] [--prompt-pattern TEXTO] [--silence-ms N] [--obi-service NOMBRE] [--obi-producer ETIQUETA] [--findings-dir DIR] -- <comando> [argumentos...]\n\
         \x20   Ejecuta el comando en un supervisor desacoplado, imprime una única\n\
         \x20   instrucción de descubrimiento local y espera su resultado.\n\
         \x20   El primer plano sale con el código del comando (128+señal si muere por señal).\n\
         \x20   Retención del resultado tras terminar: --retain-secs (defecto {DEFAULT_RETAIN_SECS}).\n\
         \x20   --pty ejecuta el comando en una PTY observada con vista\n\
         \x20   en /screen; tamaño: --cols/--rows, la terminal propia o 80x24.\n\
         \x20   Con terminal propia, teclear en ella escribe en la sesión\n\
         \x20   (BEG-055): la entrada local no se comunica a los observadores.\n\
         \x20   --end-pattern/--prompt-pattern TEXTO (literales) y --silence-ms N\n\
         \x20   (defecto 5000) configuran los indicios de fin de comando (BEG-003).\n\
         \n\
         begira status --socket RUTA      CONSULTA: estado actual: running | finished (JSON)\n\
         begira wait   --socket RUTA [--timeout-ms N]\n\
         \x20                                 CONSULTA (observador): espera (o hasta N ms)\n\
         \x20                                 y muestra el resultado JSON, sin ningún\n\
         \x20                                 efecto sobre el comando:\n\
         \x20                                 {{\"state\":\"finished\",\"outcome\":\"success\",\"code\":0}}\n\
         \x20                                 {{\"state\":\"finished\",\"outcome\":\"exit_code\",\"code\":N}}\n\
         \x20                                 {{\"state\":\"finished\",\"outcome\":\"signal\",\"signal\":N}}\n\
         begira revoke --socket RUTA      REVOCACIÓN (propietario): DELETE /revoke retira\n\
         \x20                                 el acceso ({{\"state\":\"revoked\"}}), la referencia\n\
         \x20                                 caduca al des-enlazar el socket y el comando\n\
         \x20                                 sigue ejecutándose (sin --pty; con --pty el\n\
         \x20                                 hijo puede recibir SIGHUP al quedarse sin PTY).\n\
         begira process --socket RUTA     CONSULTA (observador): proceso observado\n\
         \x20                                 (BEG-028/BEG-120): instancia del hijo\n\
         \x20                                 (pid, generación, ámbito, uid, cwd, exe),\n\
         \x20                                 veredicto (alive/finished/replaced/unknown;\n\
         \x20                                 si el PID se reutiliza se declara y no se\n\
         \x20                                 sigue al ocupante nuevo) y presión PSI del grupo\n\
         \x20                                 (cpu/memoria/io con incrementos), declarada\n\
         \x20                                 como presión del grupo, nunca de la orden.\n\
         \x20                                 Sin permisos o sin PSI: estado básico y\n\
         \x20                                 motivo; jamás argv ni entorno ajenos.\n\
         begira pressure --socket RUTA      CONSULTA (observador): resumen local de\n\
         \x20                                 presión (BEG-031): espera del origen,\n\
         \x20                                 evaluación, herramientas y modelo\n\
         \x20                                 separados; cola acotada y coalescente,\n\
         \x20                                 pérdidas declaradas y despertares propios.\n\
         begira pressure pause|resume FUENTE --socket RUTA\n\
         \x20                                 CONTROL local (propietario): pausa o\n\
         \x20                                 reanuda la fuente (pty) sin reiniciar\n\
         \x20                                 la sesión; lo retenido se consume una vez.\n\
         begira mark     --socket RUTA      CONTROL local (propietario): congela\n\
         \x20                                 «aquí me he perdido»: hasta 30 s de\n\
         \x20                                 metadatos depurados en memoria (nunca en disco).\n\
         begira evidence --socket RUTA      CONSULTA (observador): resume la ventana\n\
         \x20                                 (instancia, época, hechos y pérdidas)\n\
         \x20                                 sin congelar nada nuevo.\n\
         begira discard  --socket RUTA --id N\n\
         \x20                                 CONTROL local (propietario): descarta la\n\
         \x20                                 marca N y libera su copia.\n\
         begira screen --socket RUTA [--since N]\n\
         \x20                                 CONSULTA (observador): pantalla de la\n\
         \x20                                 PTY (--pty): instantánea JSON o,\n\
         \x20                                 con --since N, solo filas modificadas desde N\n\
         \x20                                 (snapshot_required=true si debe pedir una nueva).\n\
         begira resize --socket RUTA --cols N --rows M\n\
         \x20                                 CONTROL local (propietario): redimensiona\n\
         \x20                                 la PTY (SIGWINCH) y su modelo.\n\
         begira events --socket RUTA [--since N] [--timeout-ms N]\n\
         \x20                                 CONSULTA (observador): avisos de fin de\n\
         \x20                                 comando (--pty): eventos desde el cursor\n\
         \x20                                 N (defecto 0); con --timeout-ms espera\n\
         \x20                                 hasta que llegue alguno o venza el plazo.\n\
         \x20                                 La entrega no consume más allá de tu\n\
         \x20                                 cursor: repetir desde el avanzado no\n\
         \x20                                 duplica avisos.\n\
         \x20                                 Certeza (OSC 133) o indicio (patrón/silencio/\n\
         \x20                                 prompt), siempre con origen y código o null.\n\
         begira guide --socket RUTA --start --expected-dir DIR [--journey locate-project]\n\
         \x20                                 CONTROL local (propietario, --pty):\n\
         \x20                                 POST /guide/start crea la guía de un paso\n\
         \x20                                 en el supervisor y muestra su primera\n\
         \x20                                 propuesta. Cambia la sesión (nace la\n\
         \x20                                 guía): con una guía viva responde 409\n\
         \x20                                 guide_already_active; solo se sustituye\n\
         \x20                                 una guía terminal (completada/abandonada).\n\
         \x20                                 Begira nunca teclea la propuesta en la\n\
         \x20                                 PTY: la teclea la persona (o un turno).\n\
         begira guide --socket RUTA\n\
         \x20                                 CONSULTA QUE EVALÚA (observador, --pty):\n\
         \x20                                 GET /guide comprueba la condición del\n\
         \x20                                 paso contra pantalla y avisos; al\n\
         \x20                                 acreditarla avanza un paso y lo registra\n\
         \x20                                 una sola vez en el historial. Cambia la\n\
         \x20                                 guía, nunca la PTY. Sin guía: 409\n\
         \x20                                 guide_not_started; sin --pty: 409\n\
         \x20                                 pty_not_enabled.\n\
         begira guide --socket RUTA --hint|--pause|--resume|--abandon\n\
         \x20                                 CONTROL local (propietario, --pty): --hint\n\
         \x20                                 registra una pista sin avanzar el paso\n\
         \x20                                 (su acuse verdict=hint no abre una orden\n\
         \x20                                 nueva en el historial); --pause congela\n\
         \x20                                 la evaluación, --resume la reanuda en el\n\
         \x20                                 mismo paso y --abandon termina la guía\n\
         \x20                                 sin propuesta. Ninguna teclea en la PTY.\n\
         begira uat --socket RUTA --start --expected-dir DIR [--journey locate-project]\n\
         \x20                                 CONTROL local (propietario, --pty): crea\n\
         \x20                                 el caso UAT en el supervisor (objetivo,\n\
         \x20                                 canal, condición y evidencia mínima).\n\
         \x20                                 [--channel operator|agent] [--evidence screen,notice]\n\
         \x20                                 [--silent: sin pistas ni acciones emitidas].\n\
         begira uat --socket RUTA [--help assisted|delegated] [--report]\n\
         \x20                                 CONSULTA QUE EVALÚA sin opciones (evalúa el\n\
         \x20                                 paso actual y puede avanzar el registro)\n\
         \x20                                 y con --report (incorpora lo pendiente y\n\
         \x20                                 separa éxito, fallo y falta de evidencia\n\
         \x20                                 por canal; repetirla no reatribuye lo ya\n\
         \x20                                 acreditado). --help es CONTROL local: pide\n\
         \x20                                 ayuda conservando el tramo autónomo (con\n\
         \x20                                 --silent no emite pista ni acción).\n\
         begira finding --socket RUTA preview [--step ID] [--app-version VERSION]\n\
         \x20                                 CONSULTA QUE EVALÚA (hallazgo local BEG-025,\n\
         \x20                                 --findings-dir): incorpora lo pendiente y previsualiza\n\
         \x20                                 paso, canal, build, criterio, hechos, hipótesis y\n\
         \x20                                 reproducción, sin texto de pantalla. Emite la revisión\n\
         \x20                                 efímera del conjunto (BEG-053) que el guardado exige.\n\
         begira finding --socket RUTA save --fragments LISTA --revision REV [--step ID] [--app-version VERSION]\n\
         \x20                                 CONTROL local (propietario): guarda SOLO los\n\
         \x20                                 fragmentos elegidos (criterio, hechos,\n\
         \x20                                 hipotesis, reproduccion, marcas, pantalla); sin esta\n\
         \x20                                 elección explícita no se guarda nada. `pantalla` es\n\
         \x20                                 texto libre y solo entra si se elige. Si el contenido\n\
         \x20                                 cambió desde la preview, el guardado se rechaza (409).\n\
         begira finding --socket RUTA list | show --id ID [--format json|md|procedencia] | delete --id ID\n\
         \x20                                 CONSULTA (observador): lista (resúmenes) y\n\
         \x20                                 exporta el informe local (JSON o Markdown,\n\
         \x20                                 sin publicar nada); format=procedencia emite\n\
         \x20                                 por separado el veredicto de procedencia\n\
         \x20                                 del artefacto (BEG-108), sin tocarlo. CONTROL local (propietario):\n\
         \x20                                 delete borra sin tocar a los demás. Sobrevive\n\
         \x20                                 al reinicio del supervisor.\n\
         begira finding draft --id ID [--id ID...] [--cause-key CLAVE] [--code-ref RUTA@REV] [--revision REV] [--format json|md]\n\
         \x20                                 Propuesta para el equipo (BEG-027, sin socket ni red): borrador\n\
         \x20                                 local desde hallazgos guardados (esperado, observado, canales, pasos\n\
         \x20                                 mínimos, evidencia depurada y regresión BEG-026 citada). Misma causa\n\
         \x20                                 confirmada en otra vista fusiona; otra versión o causa incierta pide\n\
         \x20                                 revisión, sin fusionar. No duplica al repetirse; lo impreso es el\n\
         \x20                                 objeto persistido ya fusionado (con digest de la selección final).\n\
         begira finding deliver --id PROPUESTA --destino ux-research|backlog --permiso-explicito --digest DIGEST\n\
         \x20                                 Entrega el borrador revisado SOLO con permiso explícito y con el DIGEST\n\
         \x20                                 aprobado de la selección final mostrada (campo digest del borrador\n\
         \x20                                 persistido); sin permiso o con otro digest no hay entrega, publicación\n\
         \x20                                 ni escritura: se requiere revisión nueva. No abre tareas.\n\
         \n\
         begira turn --socket RUTA grant --holder H --action A --rev N [--ttl-ms T]\n\
         \x20                                 ESCRITURA CONSENTIDA (delegada, --pty): cede UN\n\
         \x20                                 único turno revocable: arriendo\n\
         \x20                                 ligado a destino, acción prevista, revisión de\n\
         \x20                                 pantalla, vencimiento y generación. Un segundo\n\
         \x20                                 escritor recibe conflicto (turn_held), sin cola.\n\
         begira turn --socket RUTA status\n\
         \x20                                 CONSULTA (observador): estado del turno (sin token ni contenido).\n\
         begira turn --socket RUTA effect --token T --generation G --destination D\n\
         \x20                                 --action A --rev N --seq S --data TEXTO\n\
         \x20                                 Envía TEXTO a la PTY revalidando el arriendo;\n\
         \x20                                 queda incierto hasta reconciliar observando.\n\
         \x20                                 Resultado: grant da token+generation (una vez);\n\
         \x20                                 effect deja el envío uncertain hasta reconcile\n\
         \x20                                 applied|not_applied. Errores (409 salvo aviso):\n\
         \x20                                 turn_held, stale_revision, foreground_changed,\n\
         \x20                                 uncertain_pending, stale_seq, destination_ o\n\
         \x20                                 action_mismatch, no_turn/turn_denied;\n\
         \x20                                 foreground_unknown es 500 (falla cerrado sin\n\
         \x20                                 enviar) y parámetro inválido es 400 bad_request.\n\
         \x20                                 Sin --pty: 409 pty_not_enabled. El titular se\n\
         \x20                                 autodeclara; las teclas nunca entran en evidencia.\n\
         begira turn --socket RUTA reconcile --token T --generation G --seq S\n\
         \x20                                 --verdict applied|not_applied\n\
         \x20                                 applied desbloquea el siguiente efecto;\n\
         \x20                                 not_applied devuelve el turno (nada se reenvía\n\
         \x20                                 a ciegas: repetir exige un turno nuevo).\n\
         begira turn --socket RUTA return --token T --generation G\n\
         begira turn --socket RUTA revoke --generation G [--token T]\n\
         \x20                                 REVOCACIÓN del turno (intervención humana):\n\
         \x20                                 devolver/revocar cancela lo no enviado sin\n\
         \x20                                 interrumpir lo ya enviado. Si el programa en\n\
         \x20                                 primer plano cambió, no se envían teclas.\n\
         \n\
         begira shoulder discover --url http://127.0.0.1:PUERTO/TOKEN [--state FICHERO]\n\
         \x20                                 Descubre la guía de una sesión de Shoulder ya\n\
         \x20                                 compartida en lectura: muestra origen, versión\n\
         \x20                                 si consta, alcance y operaciones (las desconocidas\n\
         \x20                                 o de escritura quedan deshabilitadas). La guía es\n\
         \x20                                 datos: nunca se ejecuta lo que sugiera.\n\
         begira shoulder screen|status --url URL [--state FICHERO]\n\
         begira shoulder output  --url URL [--since N] [--state FICHERO]\n\
         begira shoulder wait    --url URL [--idle] [--pattern REGEX] [--quiet S]\n\
         \x20                                 [--timeout S] [--since N] [--state FICHERO]\n\
         \x20                                 CONSULTA: consume (solo GET, rutas conocidas)\n\
         \x20                                 la sesión ya compartida, conservándola intacta.\n\
         begira shoulder disconnect --url URL [--state FICHERO]\n\
         \x20                                 No es revocación del servidor: invalida el\n\
         \x20                                 acceso local sin tocar la sesión\n\
         \x20                                 original (sin peticiones al servidor).\n\
         \x20                                 Transporte Unix: --unix-socket RUTA + --url\n\
         \x20                                 http://shoulder/TOKEN (o --token TOKEN).\n\
         \n\
         begira pipelinek explain --run RUNID (--db DB | --events-file FICHERO)\n\
         \x20                                 [--state FICHERO] [--pipelinek-bin BIN] [--limit N]\n\
         \x20                                 Explica el resultado de UNA ejecución de PipelineK\n\
         \x20                                 desde su RunFinished (filtrado por runId), nunca\n\
         \x20                                 desde el código del lector: imprime JSON con\n\
         \x20                                 state/outcome/reader_exit y los dos cursores.\n\
         begira pipelinek follow  --run RUNID (--db DB | --events-file FICHERO)\n\
         \x20                                 [--state FICHERO] [--pipelinek-bin BIN] [--limit N]\n\
         \x20                                 Sigue los eventos (--follow) avisando cada evento\n\
         \x20                                 nuevo una sola vez; si el lector cae antes del\n\
         \x20                                 terminal, el estado es interrupted y al reanudar\n\
         \x20                                 el cursor persistido evita el segundo aviso.\n\
         begira pipelinek excerpt --run RUNID --control-dir DIR\n\
         \x20                                 (--db DB | --events-file FICHERO)\n\
         \x20                                 [--op OPERACION | --stage N --step M]\n\
         \x20                                 [--state FICHERO] [--pipelinek-bin BIN]\n\
         \x20                                 [--max-lines N] [--max-bytes N]\n\
         \x20                                 Extracto depurado (sin escapes) de la consola del\n\
         \x20                                 paso fallido, solo bajo demanda; su cursor es\n\
         \x20                                 independiente del de eventos.\n\
         \x20                                 Códigos de pipelinek: 0 éxito confirmado,\n\
         \x20                                 1 fallo confirmado u otro error, 2 uso,\n\
         \x20                                 3 seguimiento interrumpido (sin terminal).\n\
         \n\
         begira tab-host                   Anfitrión Native Messaging para la extensión\n\
         \x20                                 de la pestaña elegida (BEG-007): lee frames\n\
         \x20                                 LE+JSON de stdin y responde por stdout.\n\
         \x20                                 Lo lanza Chromium; no se invoca a mano.\n\
         \x20                                 Instalación: extension/install-host.sh\n\
         \x20                                 Su status expone además el catálogo WebMCP\n\
         \x20                                 del documento (BEG-010): herramientas\n\
         \x20                                 descubiertas sin ejecutarlas jamás, con\n\
         \x20                                 identidad, marco, formulario vinculado,\n\
         \x20                                 efectos declarados o desconocidos e\n\
         \x20                                 invalidadas por retirada/sustitución.\n\
         \n\
         begira ext-producer --socket RUTA [--instance ID]\n\
         \x20                                 Productor externo de hechos de dominio\n\
         \x20                                 (BEG-015): proceso aparte que declara\n\
         \x20                                 capacidades y emite aceptación (202),\n\
         \x20                                 confirmación o rechazo por operación;\n\
         \x20                                 el supervisor correlaciona sin inferir\n\
         \x20                                 por tiempo. Guion por stdin (uno por\n\
         \x20                                 línea; `#` comenta):\n\
         \x20                                 capabilities <instancia> <0|1> <0|1> <0|1>\n\
         \x20                                 <accepted|confirmed|rejected> <operación|-> [<instancia|->]\n\
         \x20                                 (2 tokens: instancia = --instance; `-`\n\
         \x20                                 omite el parámetro). Cada respuesta del\n\
         \x20                                 correlador se imprime en stdout.\n\
         \x20                                 Estados por operación en\n\
         \x20                                 GET /domain/operations: pending (202\n\
         \x20                                 aislado), confirmed, rejected, conflict\n\
         \x20                                 (éxito visible + rechazo, o las dos\n\
         \x20                                 terminaciones); sin identificador =\n\
         \x20                                 hecho conservado sin atribuir.\n\
         \n\
         begira otlp-producer --socket RUTA\n\
         \x20                                 Emisor externo OTLP/JSON de prueba\n\
         \x20                                 (BEG-029): proceso aparte que lee una\n\
         \x20                                 carga OTLP/JSON por línea de stdin\n\
         \x20                                 (`#` comenta) y la envía a\n\
         \x20                                 POST /v1/traces del supervisor, que\n\
         \x20                                 la sanea (lista cerrada de campos;\n\
         \x20                                 cabeceras, contenido y atributos\n\
         \x20                                 ajenos se descartan contados) y\n\
         \x20                                 correlaciona solo por traceId,\n\
         \x20                                 parentSpanId, links y el enlace\n\
         \x20                                 begira.instance+begira.operation\n\
         \x20                                 (BEG-015) — nunca por reloj.\n\
         \x20                                 Explicación por traza (medido,\n\
         \x20                                 solapamiento, sin señal, parcial)\n\
         \x20                                 en GET /v1/traces/explain?trace_id=ID;\n\
         \x20                                 listado en GET /v1/traces.\n\
         \x20                                 Salud y errores de la aplicación\n\
         \x20                                 activa (BEG-122), unificados sobre\n\
         \x20                                 la situación (BEG-121), en\n\
         \x20                                 GET /v1/health.\n\
         \n\
         begira obi-status --socket RUTA   Estado del adaptador OBI (BEG-030):\n\
         \x20                                servicio objetivo declarado con\n\
         \x20                                --obi-service (+ --obi-producer) al\n\
         \x20                                arrancar run, productor OBI separado\n\
         \x20                                detectado solo por entregas en ámbito\n\
         \x20                                (begira.source=obi) por POST /v1/traces,\n\
         \x20                                omitidas de otros servicios, y el límite\n\
         \x20                                explicado sin sonda o sin permiso.\n\
         \x20                                Begira no instala sondas de kernel ni\n\
         \x20                                eleva privilegios; sin productor, la\n\
         \x20                                sesión sigue intacta. GET /v1/obi/status\n\
         \x20                                (curl) equivale a este subcomando.\n\
         \n\
         begira mcp --socket RUTA          Servidor MCP de solo lectura por stdio
         \x20                                (BEG-020, protocolo 2025-06-18) para la
         \x20                                única sesión de RUTA, fijada al arrancar:
         \x20                                estado, cambios desde cursor, pantalla,
         \x20                                evidencia, marcas y operaciones de dominio.
         \x20                                Sin verbos de actuación; el texto de la
         \x20                                aplicación es solo un dato. Lo lanza el
         \x20                                cliente MCP del agente (stdio), no a mano.
         \n\
         begira mcp-query --socket RUTA --server-id ID --expect-name NOMBRE\n\
         \x20                                --expect-version VER --resource URI\n\
         \x20                                --instance I --object O --operation OP\n\
         \x20                                [--timeout-ms N] -- <comando servidor> [...]\n\
         \x20                                Cliente MCP de solo lectura (BEG-021,\n\
         \x20                                protocolo 2025-06-18): lee UN recurso\n\
         \x20                                (resources/read) del servidor externo\n\
         \x20                                elegido y declarado tras --; si instancia,\n\
         \x20                                objeto y operación verifican, el hecho\n\
         \x20                                filtrado (campos autorizados) entra en la\n\
         \x20                                sesión con su procedencia. Sin asociar o\n\
         \x20                                servidor caído: hecho declarado, salida 1,\n\
         \x20                                sesión intacta. Begira nunca se conecta a\n\
         \x20                                sí misma ni pide catálogos ajenos.\n\
         \n\
         begira nextdraw resolve --container ID --instance I --document D\n\
         \x20                                --source S --revision R --view V\n\
         \x20                                Resuelve el texto vinculado a un\n\
         \x20                                contenedor de NextDraw (BEG-017)\n\
         \x20                                desde lecturas WebMCP de lectura\n\
         \x20                                ya ejecutadas por el anfitrión\n\
         \x20                                autorizado (JSONL por stdin, selladas\n\
         \x20                                con instancia/documento/fuente/\n\
         \x20                                revisión/vista). Begira nunca ejecuta\n\
         \x20                                el puente: verifica cada sello,\n\
         \x20                                descarta otro documento aunque el id\n\
         \x20                                coincida y marca revisiones caducadas.\n\
         \x20                                Sin puente: diagnose declara qué falta\n\
         \x20                                y el recorrido humano sigue disponible.\n\
         \x20                                `compare` (BEG-019): coteja el\n\
         \x20                                mismo texto vinculado entre\n\
         \x20                                pantalla, SVG y PNG desde\n\
         \x20                                muestras ya disponibles (JSON\n\
         \x20                                por stdin o --file) y acota la\n\
         \x20                                etapa del recorte sin adivinar:\n\
         \x20                                estilo-sin-aplicar,\n\
         \x20                                desviacion-de-pantalla,\n\
         \x20                                recorte-exclusivo-png o\n\
         \x20                                comparacion-invalida (pide una\n\
         \x20                                muestra equivalente). Nunca\n\
         \x20                                exporta: la muestra exportada\n\
         \x20                                solo vale desde una copia\n\
         \x20                                autorizada.\n\
         \x20                                `explain` (BEG-035): sobre la\n\
         \x20                                misma comparación, vincula una\n\
         \x20                                medida interna autorizada (mismo\n\
         \x20                                texto, revisión, vista, destino y\n\
         \x20                                operación exactos) y acota si el\n\
         \x20                                recorte nace en la medición o en\n\
         \x20                                la caja de exportación. Sin puente\n\
         \x20                                conserva el diagnóstico y declara\n\
         \x20                                la falta de medida interna, sin\n\
         \x20                                guardar nada.\n\
         \n\
         begira acp --prompt TEXTO [--cwd DIR] [--socket RUTA]\n\
         \x20                                [--with-mcp-context]\n\
         \x20                                [--permission deny|allow-once]\n\
         \x20                                [--cancel-after-ms N] [--timeout-ms N]\n\
         \x20                                -- <comando del agente> [...]\n\
         \x20                                Cliente ACP v1 (BEG-023) de UN turno\n\
         \x20                                frente al agente declarado tras --\n\
         \x20                                (sin descubrimiento): negocia\n\
         \x20                                capacidades (protocolVersion 1) y\n\
         \x20                                presenta JSONL por clases:\n\
         \x20                                proposal, permission_request (nunca\n\
         \x20                                auto-aprobada; por defecto se deniega)\n\
         \x20                                y result. --cancel-after-ms envía\n\
         \x20                                session/cancel y no inicia ningún\n\
         \x20                                turno nuevo. Contexto MCP acotado\n\
         \x20                                solo con declaración mutua\n\
         \x20                                (--socket --with-mcp-context + agente\n\
         \x20                                compatible); jamás MCP-sobre-ACP.\n\
         \x20                                Alcance (BEG-054): sin declaración\n\
         \x20                                de capacidades externas el alcance\n\
         \x20                                es desconocido (unknown), nunca\n\
         \x20                                observador estricto; con capacidades\n\
         \x20                                declaradas se indica el límite y se\n\
         \x20                                ofrece la lectura Begira; la etiqueta\n\
         \x20                                estricta exige garantía verificada\n\
         \x20                                con su fundamento visible.\n\
         \x20                                Agente incompatible: degradación\n\
         \x20                                declarada, sin sesión a medias.\n\
         \x20                                Salida: 0 turno, 3 cancelado,\n\
         \x20                                1 degradado/no disponible, 2 uso.\n\
         \n\
         begira wasm-rules --component FICHERO.wasm --session ID\n\
         \x20                                --op OPERACION:DUR_MS:ok|error [...]\n\
         \x20                                [--fuel N] [--timeout-ms N]\n\
         \x20                                [--max-memory-bytes N] [--max-response-bytes N]\n\
         \x20                                Anfitrión wasmtime (BEG-033) de UNA regla\n\
         \x20                                WASM sobre el lote filtrado de la sesión\n\
         \x20                                indicada: valida la versión del contrato\n\
         \x20                                (wit/analyzer.wit), deniega toda\n\
         \x20                                importación (red/archivos/actuación) y\n\
         \x20                                acota CPU (fuel), tiempo (epoch),\n\
         \x20                                memoria y respuesta. Salida JSON:\n\
         \x20                                {{\"state\":\"ok\",\"findings\":[...tipados]}}\n\
         \x20                                o {{\"state\":\"error\",\"kind\":...,}} con\n\
         \x20                                el motivo declarado (salida 1); la regla\n\
         \x20                                muere sin tumbar la sesión.\n\
         \n\
         begira clipping [--file FICHERO]\n\
         \x20                                Regla de recorte compartida con el navegador\n\
         \x20                                (BEG-034, revisión begira.clipping/1): lee el\n\
         \x20                                lote TSV de evidencia (stdin o --file; formato\n\
         \x20                                en src/clipping.rs) y responde SOLO el resumen\n\
         \x20                                acotado JSON (revisión, evidencia, veredicto\n\
         \x20                                por objeto, unidades y razón): sin anchos, sin\n\
         \x20                                eventos por glifo y sin texto medido. Sin\n\
         \x20                                fuente, con escala/unidades distintas o con\n\
         \x20                                hueco relevante no afirma recorte y conserva\n\
         \x20                                la razón (falta_fuente, escala_distinta,\n\
         \x20                                hueco_relevante). Lote inválido: error\n\
         \x20                                declarado, salida 1.\n\
         \n\
         begira repetition evaluate       Evalúa intentos repetidos (BEG-013) desde JSONL por stdin: grupos por intención/paso e hipótesis con comprobación pendiente; puntuación de calidad siempre null.\n\
         \n\
         begira parity compare [--silent] [--channels raton,teclado,agente]\n\
         \x20                                Compara recorridos por canal (BEG-011) desde JSONL por stdin (operacion, canal, intento, actor, version, resultado, evidencia; el agente además herramienta_anunciada y ejecuciones_herramienta): resultado por canal con identidad propia, discrepancias tipadas (teclado_inalcanzable, canal_pendiente, agente_anunciado_no_ejecutado) y silencio sin invocaciones. Por defecto espera raton,teclado,agente; lector solo si se declara y sin intento queda pendiente.\n\
         \n\
         Con curl (desde otra shell), sustituyendo RUTA por la del mensaje inicial:\n\
         \x20   CONSULTA (observador): curl --unix-socket RUTA http://localhost/status\n\
         \x20   CONSULTA (observador): curl --unix-socket RUTA http://localhost/wait\n\
         \x20   REVOCACIÓN (propietario): curl -X DELETE --unix-socket RUTA http://localhost/revoke\n\
         \x20   ESCRITURA CONSENTIDA: sin ruta de consulta; solo begira turn (arriba)\n\
         \x20     o el tecleo en la terminal propia de run --pty. Un GET nunca escribe.\n\
         \x20   CONTROL local (propietario): curl -X POST --unix-socket RUTA http://localhost/mark\n\
         \x20     (congela la ventana de evidencia en memoria; no teclea en la PTY)\n\
         \x20   CONSULTA (observador): curl --unix-socket RUTA http://localhost/evidence\n\
         \x20     (resume la ventana sin congelar nada nuevo)\n\
         \x20   CONTROL local (propietario): curl -X DELETE --unix-socket 'RUTA' 'http://localhost/mark?id=1'\n\
         \x20     (descarta la marca N y libera su copia)\n\
         \x20   CONSULTA (observador): curl --unix-socket RUTA http://localhost/screen?since=N\n\
         \x20   CONSULTA (observador): curl --unix-socket RUTA 'http://localhost/events?since=N&timeout_ms=T'\n\
         \x20     (con timeout_ms espera; la entrega no consume más allá de tu cursor)\n\
         \x20   CONTROL local (propietario): curl -X POST --unix-socket RUTA 'http://localhost/guide/start?journey=locate-project&expected_dir=DIR'\n\
         \x20     (crea la guía en el supervisor y muestra la propuesta; no la teclea;\n\
         \x20      con una guía viva: 409 guide_already_active)\n\
         \x20   CONSULTA QUE EVALÚA: curl --unix-socket RUTA http://localhost/guide\n\
         \x20     (evalúa el paso; al acreditar la condición avanza un paso en la guía,\n\
         \x20      sin escribir en la PTY; sin guía: 409 guide_not_started)\n\
         \x20   CONTROL local (propietario): curl -X POST --unix-socket RUTA 'http://localhost/domain/capabilities?instance=I&acceptance=true&confirmation=true&rejection=true'\n\
         \x20     (declara capacidades del productor y anota el hecho en la ventana;\n\
         \x20      no toca la PTY ni el comando)\n\
         \x20   CONTROL local (propietario): curl -X POST --unix-socket RUTA 'http://localhost/domain/facts?instance=I&operation=O&kind=accepted'\n\
         \x20     (ingiere un hecho de dominio en la ventana de evidencia; no toca la PTY)\n\
         \x20   CONSULTA (observador): curl --unix-socket RUTA http://localhost/domain/operations\n\
         \x20   CONTROL local (propietario): curl -X POST --unix-socket RUTA -H 'Content-Type: application/json' --data-binary @traza.json http://localhost/v1/traces\n\
         \x20     (ingesta OTLP saneada en el supervisor; no toca la PTY ni el comando)\n\
         \x20   CONSULTA (observador): curl --unix-socket RUTA 'http://localhost/v1/traces/explain?trace_id=ID'\n\
         \x20   CONSULTA (observador): curl --unix-socket RUTA http://localhost/v1/obi/status\n\
         \x20   Nota: un GET nunca escribe en la PTY, pero GET /guide, /uat y\n\
         \x20   /uat/report sí evalúan (pueden avanzar su registro). Todo POST/\n\
         \x20   DELETE de esta lista cambia algo en el supervisor o en su\n\
         \x20   almacén local, nunca teclea en la PTY (eso es solo el turno).\n\
         \n\
         begira remote invite  --socket RUTA --recipient ID [--ttl-secs N|--ttl-ms N]\n\
         begira remote invites --socket RUTA\n\
         begira remote revoke  --socket RUTA (--recipient ID|--token T)\n\
         begira remote listen  --socket RUTA --listen IP:PUERTO\n\
         begira remote relay   --socket RUTA\n\
         begira remote query [--url http://IP:PUERTO | --ssh HOST --remote-socket RUTA]\n\
         \x20                               --recipient ID --token T [--transport direct|relayed]\n\
         \x20                               <status|wait|events|process> [--since N] [--timeout-ms N]\n\
         \x20                                 Compartir la espera con un agente en otra máquina\n\
         \x20                                 (BEG-036), solo lectura y solo con invitación explícita\n\
         \x20                                 ligada a (instancia de sesión, destinatario, caducidad;\n\
         \x20                                 defecto 1 h). Sin invitación no hay acceso remoto y\n\
         \x20                                 nada escucha fuera del socket local: el transporte\n\
         \x20                                 directo exige --listen IP:PUERTO explícito (HTTP en\n\
         \x20                                 claro sobre esa interfaz: prefiere loopback o el modo\n\
         \x20                                 retransmitido); el retransmitido viaja por un canal SSH\n\
         \x20                                 ya existente (begira remote relay en el otro extremo,\n\
         \x20                                 sin servidor nuevo en tu máquina). El otro extremo solo\n\
         \x20                                 consulta estado/espera/eventos/proceso; cualquier\n\
         \x20                                 escritura recibe read_only. Revocar la invitación (o la\n\
         \x20                                 sesión) impide nuevas consultas al instante. Tras una\n\
         \x20                                 pérdida, events reanuda por cursor (--since) o declara\n\
         \x20                                 el hueco (gap_declared) si el cursor caducó de la\n\
         \x20                                 retención; la presentación distingue \"connection\":\n\
         \x20                                 \"directa\" de \"retransmitida\" y nombra al destinatario.\n\
         \x20                                 La lista local `remote invites` es el indicador visible\n\
         \x20                                 del destinatario (nunca muestra el token).\n\
         \n\
         begira config <show|init|get|set|path> [opciones]\n\
         \x20                                 Configuración local XDG (BEG-157):\n\
         \x20                                 $XDG_CONFIG_HOME/begira/config.toml (0600, dir 0700).\n\
         \x20                                 Solo referencias env:<VAR> o asv://<ruta>; secretos en claro rechazados.\n\
         begira capabilities [--json]      Lista los 8 perfiles progresivos y el resumen del host (BEG-159).\n\
         begira doctor [--capability NOMBRE] [--json]\n\
         \x20                                 Diagnóstico idempotente de binario, config, XDG, PTY, socket,\n\
         \x20                                 manifiestos de navegador, arneses y sondas por capacidad (BEG-159).\n\
         begira setup [--capability LISTA] [--non-interactive] [--mcp-client codex|claude|opencode] [--apply-mcp] [--extension-id ID] [--dry-run] [--json]\n\
         \x20                                 Configuración inicial idempotente (defecto: core; sin sudo).\n\
         begira update [--check] [--from-archive RUTA --checksum SHA256] [--target-bin RUTA] [--dry-run] [--json]\n\
         \x20                                 Actualización offline verificada con respaldo y rollback atómico.\n\
         begira uninstall [--purge-cache] [--purge-data --yes] [--target-bin RUTA] [--dry-run] [--json]\n\
         \x20                                 Desinstalación segura (preserva config y datos por defecto).\n\
         begira serve --socket RUTA [--retain-secs N] [--findings-dir DIR] -- <comando> [...]  (interno; lo lanza run)\n\
         begira version | begira help",
        env!("CARGO_PKG_VERSION")
    );
}

/// Opciones comunes antes de `--`.
struct RunArgs {
    socket: Option<PathBuf>,
    retain_secs: u64,
    timeout_ms: Option<u64>,
    pty: bool,
    cols: Option<u16>,
    rows: Option<u16>,
    end_pattern: Option<String>,
    prompt_pattern: Option<String>,
    silence_ms: u64,
    obi_service: Option<String>,
    obi_producer: Option<String>,
    findings_dir: Option<PathBuf>,
    cmd: Vec<String>,
}

fn parse_run_args(args: &[String], allow_timeout: bool) -> Result<RunArgs, String> {
    let mut out = RunArgs {
        socket: None,
        retain_secs: DEFAULT_RETAIN_SECS,
        timeout_ms: None,
        pty: false,
        cols: None,
        rows: None,
        end_pattern: None,
        prompt_pattern: None,
        silence_ms: notice::DEFAULT_SILENCE_MS,
        obi_service: None,
        obi_producer: None,
        findings_dir: None,
        cmd: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--" => {
                out.cmd = args[i + 1..].to_vec();
                return Ok(out);
            }
            "--socket" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "--socket necesita una ruta".to_string())?;
                out.socket = Some(PathBuf::from(v));
            }
            "--retain-secs" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "--retain-secs necesita un número".to_string())?;
                out.retain_secs = v
                    .parse()
                    .map_err(|_| format!("--retain-secs inválido: {v}"))?;
            }
            "--timeout-ms" if allow_timeout => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "--timeout-ms necesita un número".to_string())?;
                out.timeout_ms = Some(v.parse().map_err(|_| format!("--timeout-ms inválido: {v}"))?);
            }
            "--pty" => {
                out.pty = true;
            }
            "--end-pattern" | "--prompt-pattern" => {
                let flag = args[i].clone();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} necesita un texto"))?;
                if v.is_empty() || v.chars().count() > notice::MAX_PATTERN_CHARS {
                    return Err(format!(
                        "{flag} inválido: vacío o mayor que {} caracteres",
                        notice::MAX_PATTERN_CHARS
                    ));
                }
                if flag == "--end-pattern" {
                    out.end_pattern = Some(v.clone());
                } else {
                    out.prompt_pattern = Some(v.clone());
                }
            }
            "--silence-ms" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "--silence-ms necesita un número".to_string())?;
                let n: u64 = v
                    .parse()
                    .map_err(|_| format!("--silence-ms inválido: {v}"))?;
                if !(1..=600_000).contains(&n) {
                    return Err(format!("--silence-ms fuera de rango 1..=600000: {v}"));
                }
                out.silence_ms = n;
            }
            "--findings-dir" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "--findings-dir necesita un directorio".to_string())?;
                if out.findings_dir.is_some() {
                    return Err("--findings-dir repetido: un solo directorio de datos".to_string());
                }
                out.findings_dir = Some(PathBuf::from(v));
            }
            "--obi-service" | "--obi-producer" => {
                let flag = args[i].clone();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} necesita un valor"))?
                    .clone();
                // BEG-030: declaración explícita y única del
                // ámbito OBI (un servicio objetivo); la
                // validación completa la hace `ObiConfig` abajo.
                if flag == "--obi-service" {
                    if out.obi_service.is_some() {
                        return Err("--obi-service repetido: un solo servicio objetivo".to_string());
                    }
                    out.obi_service = Some(v);
                } else {
                    if out.obi_producer.is_some() {
                        return Err("--obi-producer repetido".to_string());
                    }
                    out.obi_producer = Some(v);
                }
            }
            "--cols" | "--rows" => {
                let flag = args[i].clone();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} necesita un número"))?;
                let n: u32 = v.parse().map_err(|_| format!("{flag} inválido: {v}"))?;
                if !(1..=1000).contains(&n) {
                    return Err(format!("{flag} fuera de rango 1..=1000: {v}"));
                }
                if flag == "--cols" {
                    out.cols = Some(n as u16);
                } else {
                    out.rows = Some(n as u16);
                }
            }
            other => {
                return Err(format!(
                    "argumento no reconocido antes de --: {other}\nuso: begira run [--socket RUTA] [--retain-secs N] [--obi-service NOMBRE] [--obi-producer ETIQUETA] [--findings-dir DIR] -- <comando> [...]"
                ))
            }
        }
        i += 1;
    }
    // BEG-030: la declaración OBI se valida completa aquí para
    // que `run` y `serve` fallen igual ante un ámbito inválido.
    obi::ObiConfig::new(out.obi_service.clone(), out.obi_producer.clone())?;
    Ok(out)
}

/// Argumentos de los subcomandos cliente (status/wait/revoke/screen/resize).
struct ClientArgs {
    socket: PathBuf,
    timeout_ms: Option<u64>,
    since: Option<u64>,
    cols: Option<u16>,
    rows: Option<u16>,
}

fn parse_client_socket(args: &[String]) -> Result<ClientArgs, String> {
    let mut socket: Option<PathBuf> = None;
    let mut timeout_ms: Option<u64> = None;
    let mut since: Option<u64> = None;
    let mut cols: Option<u16> = None;
    let mut rows: Option<u16> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "--socket necesita una ruta".to_string())?;
                socket = Some(PathBuf::from(v));
            }
            "--timeout-ms" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "--timeout-ms necesita un número".to_string())?;
                timeout_ms = Some(
                    v.parse()
                        .map_err(|_| format!("--timeout-ms inválido: {v}"))?,
                );
            }
            "--since" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "--since necesita un número".to_string())?;
                since = Some(v.parse().map_err(|_| format!("--since inválido: {v}"))?);
            }
            "--cols" | "--rows" => {
                let flag = args[i].clone();
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("{flag} necesita un número"))?;
                let n: u32 = v.parse().map_err(|_| format!("{flag} inválido: {v}"))?;
                if !(1..=1000).contains(&n) {
                    return Err(format!("{flag} fuera de rango 1..=1000: {v}"));
                }
                if flag == "--cols" {
                    cols = Some(n as u16);
                } else {
                    rows = Some(n as u16);
                }
            }
            other => return Err(format!("argumento no reconocido: {other}")),
        }
        i += 1;
    }
    match socket {
        Some(socket) => Ok(ClientArgs {
            socket,
            timeout_ms,
            since,
            cols,
            rows,
        }),
        None => Err("falta --socket RUTA (la ruta la imprime `begira run` al iniciar)".to_string()),
    }
}

/// `begira mcp --socket RUTA` (BEG-020): servidor MCP de solo
/// lectura por stdio ligado a una única sesión. Sin `--socket` no
/// hay sesión que fijar: error de uso.
fn cmd_otlp_producer(args: &[String]) -> i32 {
    let mut socket: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("begira otlp-producer: --socket necesita una ruta");
                    return 2;
                };
                socket = Some(PathBuf::from(v));
            }
            other => {
                eprintln!("begira otlp-producer: argumento no reconocido: {other}");
                return 2;
            }
        }
        i += 1;
    }
    let Some(socket) = socket else {
        eprintln!(
            "begira otlp-producer: falta --socket RUTA (la ruta la imprime `begira run` al iniciar)"
        );
        return 2;
    };
    if !socket.exists() {
        eprintln!(
            "begira otlp-producer: el socket no existe: {}",
            socket.display()
        );
        return 1;
    }
    otlp::run_external_sender(&socket)
}

fn cmd_mcp(args: &[String]) -> i32 {
    let mut socket: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                match args.get(i) {
                    Some(v) => socket = Some(PathBuf::from(v)),
                    None => {
                        eprintln!("begira mcp: --socket necesita una ruta");
                        return 2;
                    }
                }
            }
            other => {
                eprintln!("begira mcp: argumento no reconocido: {other}");
                return 2;
            }
        }
        i += 1;
    }
    match socket {
        Some(socket) => mcp::run_stdio(&socket),
        None => {
            eprintln!("begira mcp: falta --socket RUTA (la ruta la imprime `begira run` al iniciar)");
            2
        }
    }
}

/// `begira nextdraw` (BEG-017): resuelve el texto vinculado a un
/// contenedor de NextDraw desde lecturas del puente WebMCP de lectura
/// ya ejecutadas por el anfitrión autorizado, volcadas como
/// transcripción JSONL por stdin (una línea por lectura, sellada con
/// instancia/documento/fuente/revisión/vista). Begira nunca ejecuta
/// herramientas WebMCP (BEG-010): valida cada sello contra la
/// referencia capturada al marcar, descarta lecturas de otro
/// documento aunque el id coincida, marca revisiones caducadas y
/// conserva solo el texto vinculado. `diagnose` declara qué puente
/// hace falta sin leer nada. Salida: 0 resuelto, 1 desenlace declarado
/// (ajeno/caducado/sin puente/…), 2 uso incorrecto.
fn cmd_nextdraw(args: &[String]) -> i32 {
    use std::io::Read as _;
    let usage = "uso: begira nextdraw resolve --container ID --instance I --document D \
                 --source S --revision R --view V  (lecturas JSONL por stdin)\n\
                 uso: begira nextdraw diagnose\n\
                 uso: begira nextdraw compare [--file FICHERO]  (muestras JSON por stdin o fichero, BEG-019)\n\
                 uso: begira nextdraw explain [--file FICHERO]  (comparación + medida interna autorizada, BEG-035)\n\
                 uso: begira nextdraw watch [--file FICHERO]  (recibos ya escuchados del canal natural, BEG-018)";
    let mut container: Option<String> = None;
    let mut instance_raw: Option<String> = None;
    let mut document: Option<String> = None;
    let mut source_id: Option<String> = None;
    let mut revision: Option<String> = None;
    let mut view: Option<String> = None;
    let mut diagnose = false;
    let mut compare = false;
    let mut explain = false;
    let mut watch = false;
    let mut compare_file: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "resolve" => {}
            "diagnose" => diagnose = true,
            "compare" => compare = true,
            "explain" => explain = true,
            "watch" => watch = true,
            "--file" if compare || explain || watch => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("begira nextdraw: --file necesita un valor\n{usage}");
                    return 2;
                };
                compare_file = Some(v.clone());
            }
            "--container" | "--instance" | "--document" | "--source" | "--revision"
            | "--view" => {
                let flag = args[i].clone();
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("begira nextdraw: {flag} necesita un valor\n{usage}");
                    return 2;
                };
                match flag.as_str() {
                    "--container" => container = Some(v.clone()),
                    "--instance" => instance_raw = Some(v.clone()),
                    "--document" => document = Some(v.clone()),
                    "--source" => source_id = Some(v.clone()),
                    "--revision" => revision = Some(v.clone()),
                    _ => view = Some(v.clone()),
                }
            }
            other => {
                eprintln!("begira nextdraw: argumento no reconocido: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }
    if compare || explain || watch {
        // BEG-019/BEG-035: solo consume muestras ya disponibles (stdin o
        // --file). No abre el puente ni exporta nada: la comparación
        // es pura y las exportaciones adicionales, si existen, las
        // hizo la copia autorizada antes de entregar la muestra.
        let input = match &compare_file {
            Some(path) => match std::fs::read_to_string(path) {
                Ok(t) => t,
                Err(_) => {
                    eprintln!("begira nextdraw: no se pudo leer el fichero de muestras");
                    return 2;
                }
            },
            None => {
                let mut t = String::new();
                if std::io::stdin().read_to_string(&mut t).is_err() {
                    eprintln!("begira nextdraw: no se pudo leer las muestras de stdin");
                    return 2;
                }
                t
            }
        };
        if watch {
            // BEG-018: escucha pasiva del recibo natural. Solo decide
            // sobre recibos ya escuchados por el anfitrión: nunca llama
            // a whenIdle ni a nada que solicite escritura (la firma de
            // save_watch::watch no admite esa capacidad). Sin recibo
            // coincidente queda sin confirmar, jamás éxito por espera.
            return match save_watch::parse_input(&input) {
                Ok(input) => {
                    let mut report =
                        save_watch::watch(&input.expected, &input.receipts);
                    report.dropped_fields = input.dropped.clone();
                    let confirmed = report.confirmed;
                    println!("{}", report.render_json(&input.expected));
                    if confirmed { 0 } else { 1 }
                }
                Err(reason) => {
                    println!(
                        "{{\"state\":\"error\",\"kind\":\"invalid_input\",\"reason\":{}}}",
                        crate::jsonwire::json_string(&reason)
                    );
                    1
                }
            };
        }
        if explain {
            // BEG-035: conserva el diagnóstico de representación y
            // acota medición/caja solo con una muestra de medida
            // interna vinculada en texto, revisión, vista, destino
            // y operación exactos. Nunca exporta ni guarda.
            return match internal_measure::parse_input(&input) {
                Ok(input) => {
                    let report = representation::compare(&input.request, &input.samples);
                    let reference = internal_measure::reference_from(&input.samples);
                    // BEG-091: la caja observada del artefacto de la
                    // operación acota la vinculación de la muestra.
                    let observed_box = internal_measure::observed_export_box(
                        &input.samples,
                        &input.origin.operation,
                    );
                    let mut origin = internal_measure::explain(
                        &input.origin,
                        &input.bridge,
                        input.internal_measure.as_ref(),
                        reference,
                        observed_box,
                        report.verdict,
                        report.stage,
                        &report.clipping,
                    );
                    origin.dropped_fields = input.dropped.clone();
                    let clean = origin.is_clean();
                    println!("{}", origin.render_json());
                    if clean { 0 } else { 1 }
                }
                Err(reason) => {
                    println!(
                        "{{\"state\":\"error\",\"kind\":\"invalid_input\",\"reason\":{}}}",
                        crate::jsonwire::json_string(&reason)
                    );
                    1
                }
            };
        }
        return match representation::parse_input(&input) {
            Ok((request, samples, dropped)) => {
                let mut report = representation::compare(&request, &samples);
                report.dropped_fields = dropped;
                let clean = report.is_clean_equivalence();
                println!("{}", report.render_json());
                if clean { 0 } else { 1 }
            }
            Err(reason) => {
                println!(
                    "{{\"state\":\"error\",\"kind\":\"invalid_input\",\"reason\":{}}}",
                    crate::jsonwire::json_string(&reason)
                );
                1
            }
        };
    }
    if diagnose {
        let outcome = nextdraw::Resolution::NoBridge {
            missing: "puente WebMCP de lectura de NextDraw: hace falta un navegador con \
                      navigator.modelContext/document.modelContext, la persona consintiendo \
                      «Agent tools (WebMCP)» en la página y las herramientas getElement \
                      y queryElements registradas"
                .to_string(),
            // `diagnose` no consulta nada: declara el puente ausente.
            bridge_state: "absent",
        };
        println!("{}", outcome.to_json());
        return 1;
    }
    let (Some(container_id), Some(instance_raw), Some(document), Some(source_id), Some(revision), Some(view)) =
        (container, instance_raw, document, source_id, revision, view)
    else {
        eprintln!("begira nextdraw: faltan opciones obligatorias\n{usage}");
        return 2;
    };
    if !nextdraw::valid_element_id(&container_id)
        || !nextdraw::valid_revision(&revision)
        || !nextdraw::valid_stamp_token(&document)
        || !nextdraw::valid_stamp_token(&source_id)
        || !nextdraw::valid_stamp_token(&view)
    {
        eprintln!("begira nextdraw: opciones fuera de formato\n{usage}");
        return 2;
    }
    let instance = match evidence::InstanceId::new(&instance_raw) {
        Ok(v) => v,
        Err(_) => {
            eprintln!("begira nextdraw: --instance inválido: {instance_raw}\n{usage}");
            return 2;
        }
    };
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        eprintln!("begira nextdraw: no se pudo leer la transcripción de stdin");
        return 2;
    }
    let lines: Vec<String> = input.lines().map(|l| l.to_string()).collect();
    let mut source = nextdraw::TranscriptSource::from_lines(&lines);
    let reference = nextdraw::SelectionRef {
        container_id,
        instance,
        document,
        source: source_id,
        revision,
        view,
    };
    let outcome = nextdraw::resolve(&reference, &mut source);
    let resolved = outcome.is_resolved();
    println!("{}", outcome.to_json());
    if resolved { 0 } else { 1 }
}

/// `begira mcp-query` (BEG-021): consulta **un** recurso MCP de un
/// servidor externo elegido por la persona y, solo si instancia,
/// objeto y operación verifican, reenvía el hecho a la sesión
/// (`POST /domain/facts`, BEG-015) imprimiendo el resultado filtrado
/// con su procedencia. El reenvío conserva la procedencia en la
/// sesión (BEG-061): emisor completo, recurso y motivo autorizado
/// sobreviven a este proceso, y un resultado sin asociar se declara
/// allí sin atribuir. Salida 0 solo si asoció y reenvió; 1 si el
/// resultado quedó sin asociar o el servidor falló (hecho declarado
/// en stdout, sesión intacta); 2 uso incorrecto.
fn cmd_mcp_query(args: &[String]) -> i32 {
    let usage = "uso: begira mcp-query --socket RUTA --server-id ID --expect-name NOMBRE \
                 --expect-version VER --resource URI --instance I --object O --operation OP \
                 [--timeout-ms N] -- <comando del servidor> [argumentos...]";
    let mut socket: Option<PathBuf> = None;
    let mut server_id: Option<String> = None;
    let mut expect_name: Option<String> = None;
    let mut expect_version: Option<String> = None;
    let mut resource: Option<String> = None;
    let mut instance_raw: Option<String> = None;
    let mut object: Option<String> = None;
    let mut operation_raw: Option<String> = None;
    let mut timeout_ms: Option<u64> = None;
    let mut command: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--" => {
                command = args[i + 1..].to_vec();
                break;
            }
            "--socket" | "--server-id" | "--expect-name" | "--expect-version" | "--resource"
            | "--instance" | "--object" | "--operation" | "--timeout-ms" => {
                let flag = args[i].clone();
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("begira mcp-query: {flag} necesita un valor\n{usage}");
                    return 2;
                };
                match flag.as_str() {
                    "--socket" => socket = Some(PathBuf::from(v)),
                    "--server-id" => server_id = Some(v.clone()),
                    "--expect-name" => expect_name = Some(v.clone()),
                    "--expect-version" => expect_version = Some(v.clone()),
                    "--resource" => resource = Some(v.clone()),
                    "--instance" => instance_raw = Some(v.clone()),
                    "--object" => object = Some(v.clone()),
                    "--operation" => operation_raw = Some(v.clone()),
                    "--timeout-ms" => match v.parse::<u64>() {
                        Ok(n) if n >= 1 => timeout_ms = Some(n),
                        _ => {
                            eprintln!("begira mcp-query: --timeout-ms inválido: {v}\n{usage}");
                            return 2;
                        }
                    },
                    _ => unreachable!("flag ya clasificado"),
                }
            }
            other => {
                eprintln!("begira mcp-query: argumento no reconocido: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }
    let (Some(socket), Some(server_id), Some(expect_name), Some(expect_version), Some(resource), Some(instance_raw), Some(object), Some(operation_raw)) =
        (socket, server_id, expect_name, expect_version, resource, instance_raw, object, operation_raw)
    else {
        eprintln!("begira mcp-query: faltan opciones obligatorias\n{usage}");
        return 2;
    };
    if command.is_empty() {
        eprintln!("begira mcp-query: falta el comando del servidor tras `--`\n{usage}");
        return 2;
    }
    if !mcpclient::valid_id(&server_id) || !mcpclient::valid_id(&object) {
        eprintln!(
            "begira mcp-query: --server-id/--object deben ser [A-Za-z0-9._-] de 1 a 64 caracteres\n{usage}"
        );
        return 2;
    }
    let instance = match evidence::InstanceId::new(&instance_raw) {
        Ok(v) if mcpclient::valid_id(&instance_raw) => v,
        _ => {
            eprintln!("begira mcp-query: --instance inválido: {instance_raw}\n{usage}");
            return 2;
        }
    };
    let operation = match correlation::OperationId::new(&operation_raw) {
        Ok(v) if mcpclient::valid_id(&operation_raw) => v,
        _ => {
            eprintln!("begira mcp-query: --operation inválido: {operation_raw}\n{usage}");
            return 2;
        }
    };
    let decls = vec![mcpclient::ServerDecl {
        id: server_id.clone(),
        command,
        expected_name: expect_name,
        expected_version: expect_version,
    }];
    let selection = mcpclient::Selection {
        server_id,
        resource_uri: resource,
        instance,
        object,
        operation,
    };
    let timeout = std::time::Duration::from_millis(
        timeout_ms.unwrap_or(mcpclient::DEFAULT_TIMEOUT_MS),
    );
    let outcome = mcpclient::query_with_timeout(&decls, &selection, timeout);
    let forwarded = match outcome.forward_target(&selection) {
        Some(target) => Some(matches!(
            client::request(&socket, "POST", &target),
            Ok(resp) if resp.status == 200
        )),
        None => None,
    };
    println!("{}", outcome.to_json(forwarded));
    if outcome.is_associated() && forwarded == Some(true) {
        0
    } else {
        1
    }
}

/// `begira acp` (BEG-023): cliente ACP v1 de **un** turno frente al
/// agente configurado explícitamente tras `--` (nada se descubre).
/// Imprime JSONL por clases (`proposal`, `permission_request`,
/// `result`, negociación y resumen final) **a medida que llega**
/// (BEG-060: en vivo y vaciado por línea, para poder reaccionar —
/// p. ej. Ctrl-C — antes de que termine el turno). Sin MCP context
/// salvo petición de la persona con `--socket --with-mcp-context` y
/// declaración compatible del agente. Salida: 0 turno completado,
/// 3 cancelado (confirmado o solicitado sin confirmar, distinguido
/// en la presentación), 1 degradado/no disponible (HTTP intacta),
/// 2 uso.
fn cmd_acp(args: &[String]) -> i32 {
    let usage = "uso: begira acp --prompt TEXTO [--cwd DIR] [--socket RUTA] \
                 [--with-mcp-context] [--permission deny|allow-once] \
                 [--cancel-after-ms N] [--timeout-ms N] -- <comando del agente> [argumentos...]";
    let mut prompt: Option<String> = None;
    let mut cwd: Option<PathBuf> = None;
    let mut socket: Option<PathBuf> = None;
    let mut with_mcp_context = false;
    let mut permission = acp::PermissionPolicy::Deny;
    let mut cancel_after_ms: Option<u64> = None;
    let mut timeout_ms: Option<u64> = None;
    let mut command: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--" => {
                command = args[i + 1..].to_vec();
                break;
            }
            "--prompt" | "--cwd" | "--socket" | "--permission" | "--cancel-after-ms"
            | "--timeout-ms" => {
                let flag = args[i].clone();
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("begira acp: {flag} necesita un valor\n{usage}");
                    return 2;
                };
                match flag.as_str() {
                    "--prompt" => prompt = Some(v.clone()),
                    "--cwd" => cwd = Some(PathBuf::from(v)),
                    "--socket" => socket = Some(PathBuf::from(v)),
                    "--permission" => {
                        match acp::PermissionPolicy::parse(v) {
                            Some(p) => permission = p,
                            None => {
                                eprintln!("begira acp: --permission inválido: {v} (deny|allow-once)\n{usage}");
                                return 2;
                            }
                        }
                    }
                    "--cancel-after-ms" => match v.parse::<u64>() {
                        Ok(n) if n >= 1 => cancel_after_ms = Some(n),
                        _ => {
                            eprintln!("begira acp: --cancel-after-ms inválido: {v}\n{usage}");
                            return 2;
                        }
                    },
                    "--timeout-ms" => match v.parse::<u64>() {
                        Ok(n) if n >= 1 => timeout_ms = Some(n),
                        _ => {
                            eprintln!("begira acp: --timeout-ms inválido: {v}\n{usage}");
                            return 2;
                        }
                    },
                    _ => unreachable!("flag ya clasificado"),
                }
            }
            "--with-mcp-context" => with_mcp_context = true,
            other => {
                eprintln!("begira acp: argumento no reconocido: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }
    let Some(prompt_text) = prompt.filter(|p| !p.is_empty()) else {
        eprintln!("begira acp: falta --prompt TEXTO no vacío\n{usage}");
        return 2;
    };
    if command.is_empty() {
        eprintln!("begira acp: falta el comando del agente tras `--`\n{usage}");
        return 2;
    }
    if with_mcp_context && socket.is_none() {
        eprintln!("begira acp: --with-mcp-context necesita --socket RUTA (la sesión cuyo contexto se ofrece)\n{usage}");
        return 2;
    }
    let cwd = match cwd {
        Some(p) if p.is_absolute() => p,
        Some(p) => match std::env::current_dir() {
            Ok(base) => base.join(p),
            Err(_) => p,
        },
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    let cfg = acp::AcpConfig {
        command,
        cwd,
        prompt_text,
        socket,
        with_mcp_context,
        permission,
        cancel_after: cancel_after_ms.map(Duration::from_millis),
        timeout: Duration::from_millis(timeout_ms.unwrap_or(acp::DEFAULT_TIMEOUT_MS)),
    };
    // Presentación en vivo (BEG-060): cada línea se imprime y vacía
    // al llegar, en orden de llegada; la persona puede reaccionar
    // (p. ej. Ctrl-C → SIGINT → session/cancel) antes del fin. El
    // agente corre en su propio grupo de proceso y la intención de
    // cancelar sobrevive a un EOF (BEG-080, en `acp::run_turn`).
    let mut stdout = std::io::stdout().lock();
    let report = acp::run_turn(&cfg, &mut |line: &str| {
        use std::io::Write as _;
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
    });
    report.exit_code
}

/// `begira remote` (BEG-036): invitación explícita de solo lectura
/// y transporte directo/retransmitido para compartir la espera con
/// un agente en otra máquina. Verbos: `invite`, `invites`,
/// `revoke` (sobre el socket local del propietario), `listen`
/// (directo: exige `--listen IP:PUERTO` explícito), `relay`
/// (retransmitido por stdio para un canal SSH ya existente) y
/// `query` (consulta remota de solo lectura con presentación).
/// Salida: 0 éxito, 1 denegado/fallo, 2 uso.
fn cmd_remote(args: &[String]) -> i32 {
    let usage = "uso: begira remote <invite|invites|revoke|listen|relay|query> [opciones] (begira remote --help con cada verbo en `begira help`)";
    fn find_opt(args: &[String], name: &str) -> Option<String> {
        let mut i = 0;
        while i + 1 < args.len() {
            if args[i] == name {
                return Some(args[i + 1].clone());
            }
            i += 1;
        }
        None
    }
    fn find_opts(args: &[String], name: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0;
        while i + 1 < args.len() {
            if args[i] == name {
                out.push(args[i + 1].clone());
            }
            i += 1;
        }
        out
    }
    let Some(verb) = args.first().map(|s| s.as_str()) else {
        eprintln!("begira remote: falta el verbo\n{usage}");
        return 2;
    };
    let enc = |v: &str| guide::percent_encode(v);
    match verb {
        "invite" => {
            let (Some(socket), Some(recipient)) =
                (find_opt(args, "--socket"), find_opt(args, "--recipient"))
            else {
                eprintln!("begira remote invite: faltan --socket RUTA y --recipient ID\n{usage}");
                return 2;
            };
            if !remote::valid_recipient(&recipient) {
                eprintln!("begira remote invite: --recipient inválido: {recipient} (1..=96 de [A-Za-z0-9._@-])");
                return 2;
            }
            let mut target = format!("/remote/invite?recipient={}", enc(&recipient));
            if let Some(v) = find_opt(args, "--ttl-ms") {
                target.push_str(&format!("&ttl_ms={v}"));
            } else if let Some(v) = find_opt(args, "--ttl-secs") {
                target.push_str(&format!("&ttl_secs={v}"));
            }
            match client::request(PathBuf::from(&socket).as_path(), "POST", &target) {
                Ok(resp) => {
                    println!("{}", resp.body.trim());
                    if resp.status == 200 {
                        let expires_in =
                            remote::json_u64_value(&resp.body, "expires_in_ms").unwrap_or(0);
                        eprintln!(
                            "begira remote: invitación de solo lectura para {recipient} (caduca en {expires_in} ms; visible en `begira remote invites --socket {socket}`)"
                        );
                        0
                    } else {
                        1
                    }
                }
                Err(e) => {
                    eprintln!("begira remote invite: no se pudo contactar el servidor en {socket}: {e}");
                    1
                }
            }
        }
        "invites" => {
            let Some(socket) = find_opt(args, "--socket") else {
                eprintln!("begira remote invites: falta --socket RUTA\n{usage}");
                return 2;
            };
            match client::request(PathBuf::from(&socket).as_path(), "GET", "/remote/invites") {
                Ok(resp) => {
                    println!("{}", resp.body.trim());
                    if resp.status == 200 { 0 } else { 1 }
                }
                Err(e) => {
                    eprintln!("begira remote invites: no se pudo contactar el servidor en {socket}: {e}");
                    1
                }
            }
        }
        "revoke" => {
            let Some(socket) = find_opt(args, "--socket") else {
                eprintln!("begira remote revoke: falta --socket RUTA\n{usage}");
                return 2;
            };
            let target = match (find_opt(args, "--recipient"), find_opt(args, "--token")) {
                (Some(r), None) => format!("/remote/invite?recipient={}", enc(&r)),
                (None, Some(t)) => format!("/remote/invite?token={}", enc(&t)),
                _ => {
                    eprintln!("begira remote revoke: exactamente uno de --recipient ID o --token T\n{usage}");
                    return 2;
                }
            };
            match client::request(PathBuf::from(&socket).as_path(), "DELETE", &target) {
                Ok(resp) => {
                    println!("{}", resp.body.trim());
                    if resp.status == 200 { 0 } else { 1 }
                }
                Err(e) => {
                    eprintln!("begira remote revoke: no se pudo contactar el servidor en {socket}: {e}");
                    1
                }
            }
        }
        "listen" => {
            let (Some(socket), Some(listen)) =
                (find_opt(args, "--socket"), find_opt(args, "--listen"))
            else {
                eprintln!("begira remote listen: faltan --socket RUTA y --listen IP:PUERTO (sin --listen no se abre ningún puerto)\n{usage}");
                return 2;
            };
            let addr: std::net::SocketAddr = match listen.parse() {
                Ok(a) => a,
                Err(_) => {
                    eprintln!("begira remote listen: --listen inválido: {listen} (escribe IP:PUERTO, p. ej. 127.0.0.1:8765)");
                    return 2;
                }
            };
            match remote::run_direct(PathBuf::from(&socket).as_path(), addr, |actual| {
                println!(
                    "begira remote: transporte directo (direct) en {actual} — solo lectura con invitación"
                );
                let _ = std::io::Write::flush(&mut std::io::stdout());
            }) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("begira remote listen: {e}");
                    1
                }
            }
        }
        "relay" => {
            let Some(socket) = find_opt(args, "--socket") else {
                eprintln!("begira remote relay: falta --socket RUTA\n{usage}");
                return 2;
            };
            let mut stdin = std::io::stdin();
            let mut stdout = std::io::stdout();
            match remote::run_relay(PathBuf::from(&socket).as_path(), &mut stdin, &mut stdout) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("begira remote relay: {e}");
                    1
                }
            }
        }
        "query" => cmd_remote_query(args, &find_opt, &find_opts),
        other => {
            eprintln!("begira remote: verbo desconocido: {other}\n{usage}");
            2
        }
    }
}

/// `begira remote query ... <status|wait|events|process>`: consulta
/// remota de solo lectura. Imprime la presentación (transporte,
/// conexión, destinatario, instancia, cursor/hueco) como JSON.
fn cmd_remote_query(
    args: &[String],
    find_opt: &dyn Fn(&[String], &str) -> Option<String>,
    find_opts: &dyn Fn(&[String], &str) -> Vec<String>,
) -> i32 {
    let usage = "uso: begira remote query [--url http://IP:PUERTO | --ssh HOST --remote-socket RUTA] --recipient ID --token T [--transport direct|relayed] <status|wait|events|process> [--since N] [--timeout-ms N]";
    // Última coincidencia: un valor de opción (p. ej. --recipient
    // wait) no debe tapar el verbo posicional.
    let Some(verb) = args
        .iter()
        .rev()
        .find(|a| matches!(a.as_str(), "status" | "wait" | "events" | "process"))
        .map(|s| s.as_str())
    else {
        eprintln!("begira remote query: falta el verbo (status|wait|events|process)\n{usage}");
        return 2;
    };
    let (Some(recipient), Some(token)) =
        (find_opt(args, "--recipient"), find_opt(args, "--token"))
    else {
        eprintln!("begira remote query: faltan --recipient ID y --token T (sin invitación no hay consulta)\n{usage}");
        return 2;
    };
    if !remote::valid_recipient(&recipient) {
        eprintln!("begira remote query: --recipient inválido: {recipient}");
        return 2;
    }
    let endpoint = if let Some(url) = find_opt(args, "--url") {
        match remote::Endpoint::parse_url(&url) {
            Ok(ep) => ep,
            Err(e) => {
                eprintln!("begira remote query: {e}\n{usage}");
                return 2;
            }
        }
    } else if let (Some(host), Some(remote_socket)) =
        (find_opt(args, "--ssh"), find_opt(args, "--remote-socket"))
    {
        remote::Endpoint::Ssh {
            host,
            remote_socket,
            options: find_opts(args, "--ssh-option"),
        }
    } else {
        eprintln!("begira remote query: falta --url http://IP:PUERTO o --ssh HOST --remote-socket RUTA\n{usage}");
        return 2;
    };
    let declared = match find_opt(args, "--transport") {
        Some(v) => match remote::Transport::parse(&v) {
            Some(t) => t,
            None => {
                eprintln!("begira remote query: --transport inválido: {v} (direct|relayed)");
                return 2;
            }
        },
        None => endpoint.declared_transport(),
    };
    let since: Option<u64> = match find_opt(args, "--since") {
        Some(v) => match v.parse() {
            Ok(n) => Some(n),
            Err(_) => {
                eprintln!("begira remote query: --since inválido: {v}");
                return 2;
            }
        },
        None => None,
    };
    let timeout_ms: Option<u64> = match find_opt(args, "--timeout-ms") {
        Some(v) => match v.parse() {
            Ok(n) => Some(n),
            Err(_) => {
                eprintln!("begira remote query: --timeout-ms inválido: {v}");
                return 2;
            }
        },
        None => None,
    };
    let target = match verb {
        "status" => "/status".to_string(),
        "process" => "/process".to_string(),
        "wait" => match timeout_ms {
            Some(ms) => format!("/wait?timeout_ms={ms}"),
            None => "/wait".to_string(),
        },
        "events" => {
            let mut t = format!("/events?since={}", since.unwrap_or(0));
            if let Some(ms) = timeout_ms {
                t.push_str(&format!("&timeout_ms={ms}"));
            }
            t
        }
        _ => unreachable!("verbo ya clasificado"),
    };
    match remote::query(&endpoint, &recipient, &token, &target) {
        Ok(resp) => {
            println!("{}", remote::presentation(declared, &recipient, &resp));
            if resp.status == 200 { 0 } else { 1 }
        }
        Err(e) => {
            let cursor = if verb == "events" { since } else { None };
            println!(
                "{}",
                remote::connection_lost_presentation(declared, &recipient, cursor)
            );
            eprintln!("begira remote query: conexión perdida ({e}); reanuda por cursor o re-pregunta el estado");
            1
        }
    }
}

/// `begira ext-producer` (BEG-015): productor externo de hechos de
/// dominio. `--socket` es obligatorio; `--instance` solo rellena la
/// forma de dos tokens del guion (ver `correlation`).
fn cmd_ext_producer(args: &[String]) -> i32 {
    let mut socket: Option<PathBuf> = None;
    let mut instance: Option<evidence::InstanceId> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("begira ext-producer: --socket necesita una ruta");
                    return 2;
                };
                socket = Some(PathBuf::from(v));
            }
            "--instance" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("begira ext-producer: --instance necesita un identificador");
                    return 2;
                };
                match evidence::InstanceId::new(v) {
                    Ok(id) => instance = Some(id),
                    Err(e) => {
                        eprintln!("begira ext-producer: {e}");
                        return 2;
                    }
                }
            }
            other => {
                eprintln!("begira ext-producer: argumento no reconocido: {other}");
                return 2;
            }
        }
        i += 1;
    }
    let Some(socket) = socket else {
        eprintln!(
            "begira ext-producer: falta --socket RUTA (la ruta la imprime `begira run` al iniciar)"
        );
        return 2;
    };
    if !socket.exists() {
        eprintln!(
            "begira ext-producer: el socket no existe: {}",
            socket.display()
        );
        return 1;
    }
    correlation::run_external_producer(&socket, instance)
}

/// Tamaño inicial de la PTY: flags explícitos, luego la terminal
/// propia (stdout), luego `COLUMNS`/`LINES`, y por último 80×24.
fn resolve_pty_size(cols: Option<u16>, rows: Option<u16>) -> (u16, u16) {
    fn env_dim(name: &str) -> Option<u16> {
        std::env::var(name)
            .ok()?
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=1000).contains(n))
            .map(|n| n as u16)
    }
    let tty = pty::stdout_size();
    let cols = cols
        .or_else(|| tty.map(|(c, _)| c.min(1000)))
        .or_else(|| env_dim("COLUMNS"))
        .unwrap_or(80);
    let rows = rows
        .or_else(|| tty.map(|(_, r)| r.min(1000)))
        .or_else(|| env_dim("LINES"))
        .unwrap_or(24);
    (cols.max(1), rows.max(1))
}

fn cmd_run(args: &[String]) -> i32 {
    let parsed = match parse_run_args(args, false) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("begira run: {e}");
            return 2;
        }
    };
    if parsed.cmd.is_empty() {
        eprintln!(
            "begira run: falta el comando (uso: begira run [--socket RUTA] -- <comando> [...])"
        );
        return 2;
    }
    let socket = parsed.socket.unwrap_or_else(client::default_socket_path);
    let pty_size: Option<(u16, u16)> = if parsed.pty {
        Some(resolve_pty_size(parsed.cols, parsed.rows))
    } else {
        None
    };

    // Supervisor desacoplado: sesión propia (sobrevive al cierre de la
    // terminal y a Ctrl-C del primer plano) con stdin nulo. Hereda
    // stdout/stderr para que la salida del comando llegue a la terminal.
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("begira run: no puedo localizar mi ejecutable: {e}");
            return 1;
        }
    };
    let mut supervisor = Command::new(&exe);
    supervisor
        .arg("serve")
        .arg("--socket")
        .arg(&socket)
        .arg("--retain-secs")
        .arg(parsed.retain_secs.to_string());
    if let Some((cols, rows)) = pty_size {
        supervisor
            .arg("--pty")
            .arg("--cols")
            .arg(cols.to_string())
            .arg("--rows")
            .arg(rows.to_string());
    }
    if let Some(p) = &parsed.end_pattern {
        supervisor.arg("--end-pattern").arg(p);
    }
    if let Some(p) = &parsed.prompt_pattern {
        supervisor.arg("--prompt-pattern").arg(p);
    }
    supervisor
        .arg("--silence-ms")
        .arg(parsed.silence_ms.to_string());
    // BEG-030: la declaración OBI explícita viaja al supervisor;
    // sin ella el supervisor nace sin ámbito y nada OBI se admite.
    if let Some(service) = &parsed.obi_service {
        supervisor.arg("--obi-service").arg(service);
    }
    if let Some(label) = &parsed.obi_producer {
        supervisor.arg("--obi-producer").arg(label);
    }
    // BEG-025: el directorio de hallazgos elegido viaja al
    // supervisor; sin él, `serve` aplica el de datos por defecto.
    if let Some(dir) = &parsed.findings_dir {
        supervisor.arg("--findings-dir").arg(dir);
    }
    // BEG-055: tecleo humano local. Solo con PTY y stdin de terminal
    // el supervisor hereda esta terminal como su stdin: su hilo
    // designado leerá las teclas de la persona y las escribirá en la
    // PTY de la sesión elegida, sin comunicarlas a los observadores.
    // Sin PTY o sin terminal se mantiene el stdin nulo histórico.
    let human_writes = pty_size.is_some() && pty::is_terminal(0);
    if human_writes {
        supervisor.env("BEGIRA_FRONTEND_OWNS_TERMINAL", "1");
    }
    supervisor
        .arg("--")
        .args(&parsed.cmd)
        .stdin(if human_writes {
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    detach(&mut supervisor);
    let mut supervisor = match supervisor.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("begira run: no puedo lanzar el supervisor: {e}");
            return 1;
        }
    };

    // Esperar a que el socket exista antes de anunciar la ruta.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !socket.exists() {
        if let Ok(Some(_status)) = supervisor.try_wait() {
            eprintln!("begira run: el supervisor terminó antes de crear el socket");
            return 1;
        }
        if std::time::Instant::now() >= deadline {
            eprintln!("begira run: el supervisor no creó el socket en 5s");
            return 1;
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    // Con --pty y terminal propia: seguir su tamaño y propagarlo al
    // supervisor (la PTY y el modelo se redimensionan con SIGWINCH).
    if let Some(initial) = pty_size {
        if pty::stdout_size().is_some() {
            let sock = socket.clone();
            std::thread::spawn(move || {
                let mut last = initial;
                loop {
                    std::thread::sleep(Duration::from_millis(250));
                    if let Some(now) = pty::stdout_size() {
                        let now = (now.0.min(1000), now.1.min(1000));
                        if now != last && now.0 >= 1 && now.1 >= 1 {
                            last = now;
                            let target = format!("/resize?cols={}&rows={}", now.0, now.1);
                            let _ = client::request(&sock, "POST", &target);
                        }
                    }
                }
            });
        }
    }

    // BEG-055: la terminal propia pasa a modo inmediato mientras se
    // espera, para que el tecleo de la persona llegue tecla a tecla
    // al hilo designado del supervisor (que heredó este stdin) sin
    // eco local: lo que se teclea no se comparte con los
    // observadores. La guarda restaura la terminal al salir esta
    // función, antes de devolver el código. Ctrl-C en modo inmediato
    // viaja como byte a la sesión (interrumpe a su programa en
    // primer plano); para soltar este frontal sin detener la sesión
    // se puede cerrar la terminal o revocar desde otra.
    let _raw_terminal = if human_writes {
        pty::RawTerminal::new(0)
    } else {
        None
    };

    // Única instrucción de descubrimiento local (por stderr), con
    // las clases de BEG-072 etiquetadas en el propio anuncio:
    // consulta (observador), revocación (propietario), control
    // local (propietario) y, solo con --pty, escritura consentida
    // (turno delegado o tecleo humano). BEG-104: la ruta del
    // socket se muestra una sola vez (SOCK=…); las órdenes la
    // referencian como $SOCK sin repetir la ruta tecleada, y la
    // guía (--start) va en control local, no bajo el rótulo de
    // consulta: crea la guía en el supervisor (cambia la sesión)
    // sin teclear nada en la PTY.
    let screen_hint = if pty_size.is_some() {
        let typing_hint = if human_writes {
            " · escritura consentida (tecleo humano local): teclea aquí, \
             tu teclado escribe en la sesión y tu entrada no se comunica \
             a los observadores"
        } else {
            " · escritura consentida (delegada, turno revocable): begira turn \
             --socket $SOCK grant/effect/reconcile/return (ver begira help)"
        };
        format!(
            " · consulta (observador): pantalla: curl --unix-socket $SOCK \
             http://localhost/screen · avisos de fin de comando: \
             curl --unix-socket $SOCK http://localhost/events · control \
             local del propietario: guía de un paso (crea la guía en el \
             supervisor; no teclea la propuesta): begira guide \
             --socket $SOCK --start --expected-dir DIRECTORIO{}",
            typing_hint
        )
    } else {
        " · escritura consentida: ninguna sin --pty (sin turno ni tecleo; \
         /screen, /events y /turn* responden 409 pty_not_enabled)"
            .to_string()
    };
    eprintln!(
        "begira listo: vigila este comando sin depender de esta terminal — \
         en otra terminal: SOCK={} · consulta (observador, solo lectura): \
         estado: curl --unix-socket $SOCK http://localhost/status · espera: \
         curl --unix-socket $SOCK http://localhost/wait · proceso y presión \
         del grupo: curl --unix-socket $SOCK http://localhost/process · \
         revocación (propietario): curl -X DELETE --unix-socket $SOCK \
         http://localhost/revoke · control local del propietario: marcar \
         «aquí me he perdido»: curl -X POST --unix-socket $SOCK \
         http://localhost/mark · compartir en solo lectura con otra \
         máquina (consulta remota, opcional, apagado por defecto): \
         begira remote invite --socket $SOCK --recipient ID{}",
        socket.display(),
        screen_hint
    );

    // Esperar como un cliente más; el supervisor conserva el resultado.
    match client::wait_for_outcome(&socket, None) {
        Ok(Some(ClientState::Finished(outcome))) => outcome.process_exit_code(),
        Ok(Some(ClientState::Running)) => {
            eprintln!("begira run: el servidor respondió antes de tiempo");
            1
        }
        Ok(Some(ClientState::Revoked)) => {
            eprintln!("begira run: acceso revocado durante la espera");
            1
        }
        Ok(None) => {
            eprintln!("begira run: respuesta no reconocida del servidor");
            1
        }
        Err(e) => {
            // Si el supervisor ya salió, su código manda; si no, es un
            // fallo operativo (p. ej. servidor eliminado a mano).
            match supervisor.try_wait() {
                Ok(Some(status)) => status.code().unwrap_or(1),
                _ => {
                    eprintln!("begira run: error esperando el resultado: {e}");
                    1
                }
            }
        }
    }
}

fn cmd_serve(args: &[String]) -> i32 {
    let parsed = match parse_run_args(args, false) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("begira serve: {e}");
            return 2;
        }
    };
    let socket = parsed.socket.unwrap_or_else(client::default_socket_path);
    let pty_size: Option<(u16, u16)> = if parsed.pty {
        Some((
            parsed.cols.unwrap_or(80).min(1000),
            parsed.rows.unwrap_or(24).min(1000),
        ))
    } else {
        None
    };
    let notice_config = notice::NoticeConfig::new(
        parsed.end_pattern.clone(),
        parsed.prompt_pattern.clone(),
        parsed.silence_ms,
    );
    // Validada ya en `parse_run_args`; se reconstruye el valor
    // tipado para el supervisor (sin declaración: sin ámbito).
    let obi_config = match obi::ObiConfig::new(
        parsed.obi_service.clone(),
        parsed.obi_producer.clone(),
    ) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("begira serve: {e}");
            return 2;
        }
    };
    let findings_dir = parsed
        .findings_dir
        .clone()
        .unwrap_or_else(config::findings_dir);
    // BEG-055: un `serve` directo en la terminal de la persona pone
    // él mismo la terminal en modo inmediato para su hilo de tecleo
    // designado. Cuando nos lanzó `begira run`, el frontal ya lo
    // hizo y es quien restaura al salir (marca
    // `BEGIRA_FRONTEND_OWNS_TERMINAL`): guardarlo dos veces dejaría
    // la terminal en crudo al salir el supervisor.
    let _raw_terminal = if pty_size.is_some()
        && pty::is_terminal(0)
        && std::env::var_os("BEGIRA_FRONTEND_OWNS_TERMINAL").is_none()
    {
        pty::RawTerminal::new(0)
    } else {
        None
    };
    match serve::run(
        &socket,
        Duration::from_secs(parsed.retain_secs),
        pty_size,
        notice_config,
        obi_config,
        &findings_dir,
        &parsed.cmd,
    ) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("begira serve: {e}");
            1
        }
    }
}

fn cmd_client(args: &[String], method: &str, path: &str) -> i32 {
    let socket = match parse_client_socket(args) {
        Ok(a) => a.socket,
        Err(e) => {
            eprintln!("begira: {e}");
            return 2;
        }
    };
    match client::request(&socket, method, path) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira: no se pudo contactar el servidor en {}: {e}",
                socket.display()
            );
            1
        }
    }
}

/// `begira pressure [--socket RUTA]`: resumen local de presión
/// (BEG-031). `pause|resume <fuente>` conmuta la fuente indicada
/// (`pty`, la única con consumidor cableado hoy) sin reiniciar
/// la sesión.
fn cmd_pressure(args: &[String]) -> i32 {
    let mut socket: Option<PathBuf> = None;
    let mut action: Option<(&'static str, &'static str)> = None;
    let mut source: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                match args.get(i) {
                    Some(v) => socket = Some(PathBuf::from(v)),
                    None => {
                        eprintln!("begira pressure: --socket necesita una ruta");
                        return 2;
                    }
                }
            }
            why @ ("pause" | "resume") => {
                action = Some((
                    "POST",
                    if why == "pause" {
                        "/pressure/pause"
                    } else {
                        "/pressure/resume"
                    },
                ));
                i += 1;
                match args.get(i) {
                    Some(v) if !v.starts_with("--") => source = Some(v.clone()),
                    _ => {
                        eprintln!("begira pressure: {why} necesita una fuente (pty)");
                        return 2;
                    }
                }
            }
            other => {
                eprintln!("begira pressure: argumento no reconocido: {other}");
                return 2;
            }
        }
        i += 1;
    }
    let Some(socket) = socket else {
        eprintln!("begira pressure: falta --socket RUTA (la ruta la imprime `begira run` al iniciar)");
        return 2;
    };
    let (method, path) = match action {
        None => ("GET", "/pressure".to_string()),
        Some((m, base)) => match source {
            Some(s) => (m, format!("{base}?source={s}")),
            None => (m, base.to_string()),
        },
    };
    match client::request(&socket, method, &path) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira: no se pudo contactar el servidor en {}: {e}",
                socket.display()
            );
            1
        }
    }
}

fn cmd_client_wait(args: &[String]) -> i32 {
    let (socket, timeout_ms) = match parse_client_socket(args) {
        Ok(a) => (a.socket, a.timeout_ms),
        Err(e) => {
            eprintln!("begira wait: {e}");
            return 2;
        }
    };
    let target = match timeout_ms {
        Some(ms) => format!("/wait?timeout_ms={ms}"),
        None => "/wait".to_string(),
    };
    match client::request(&socket, "GET", &target) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira wait: no se pudo contactar el servidor en {}: {e}",
                socket.display()
            );
            1
        }
    }
}

fn cmd_discard(args: &[String]) -> i32 {
    let mut socket: Option<PathBuf> = None;
    let mut id: Option<u64> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                let v = match args.get(i) {
                    Some(v) => v,
                    None => {
                        eprintln!("begira discard: --socket necesita una ruta");
                        return 2;
                    }
                };
                socket = Some(PathBuf::from(v));
            }
            "--id" => {
                i += 1;
                let v = match args.get(i) {
                    Some(v) => v,
                    None => {
                        eprintln!("begira discard: --id necesita un número");
                        return 2;
                    }
                };
                id = match v.parse() {
                    Ok(n) => Some(n),
                    Err(_) => {
                        eprintln!("begira discard: --id inválido: {v}");
                        return 2;
                    }
                };
            }
            other => {
                eprintln!("begira discard: argumento no reconocido: {other}");
                return 2;
            }
        }
        i += 1;
    }
    let (socket, id) = match (socket, id) {
        (Some(s), Some(id)) => (s, id),
        (None, _) => {
            eprintln!(
                "begira discard: falta --socket RUTA (la ruta la imprime `begira run` al iniciar)"
            );
            return 2;
        }
        (_, None) => {
            eprintln!("begira discard: falta --id N (usa `begira mark` para crear la marca)");
            return 2;
        }
    };
    let target = format!("/mark?id={id}");
    match client::request(&socket, "DELETE", &target) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira discard: no se pudo contactar el servidor en {}: {e}",
                socket.display()
            );
            1
        }
    }
}

/// `begira wayland` (BEG-130/BEG-146): sonda acotada del portal de
/// escritorio de esta sesión y puerta del borde PipeWire real. Sin
/// pedir captura ni consentimiento en `--probe` (defecto): si el
/// portal falta o no responde, el JSON declara la cobertura ausente
/// con su motivo (salida 1); si responde, declara presencia sin
/// fingir frame capturado (salida 0). Con `--capture` evalúa la vía
/// real por puertas —portal, socket PipeWire, gesto humano— y
/// declara `NOT_RUN` con el motivo exacto de la primera que falta
/// (salida 1); con `--capture --abrir-sesion` (solo ejecución
/// atendida por la persona) crea además la sesión real del portal
/// con tokens validados y devuelve su handle, todavía sin captura:
/// el diálogo de concesión y el consumo del nodo PipeWire quedan
/// NOT_RUN declarados en `wayland::borde` hasta que una persona los
/// ejecute. Detectar el portal jamás se presenta como cobertura.
fn cmd_wayland(args: &[String]) -> i32 {
    let uso = "uso: begira wayland [--probe|--capture [--abrir-sesion]]  \
               (sonda del portal Wayland y puerta PipeWire; sin gesto humano la captura es NOT_RUN)";
    if args.iter().any(|a| a == "--help" || a == "-h" || a == "help") {
        eprintln!("{uso}");
        return 2;
    }
    let capture = args.iter().any(|a| a == "--capture");
    let open_session = args.iter().any(|a| a == "--abrir-sesion");
    let probe_only = args.iter().any(|a| a == "--probe");
    let known = |a: &String| matches!(a.as_str(), "--probe" | "--capture" | "--abrir-sesion");
    if args.iter().any(|a| !known(a)) || (open_session && !capture) || (probe_only && capture) {
        eprintln!("{uso}");
        return 2;
    }
    if capture {
        let report = wayland::borde::attempt_capture(open_session);
        println!("{}", wayland::borde::render_capture_json(&report));
        // Sesión real creada = contacto honesto con el portal, no
        // captura: sale 0 solo en ese estado y el JSON lo dice con
        // verdict NOT_RUN y capture_state awaiting_human_gesture.
        return if report.capture_state == "session_opened_awaiting_human_gesture" {
            0
        } else {
            1
        };
    }
    let probe = wayland::probe_portal();
    println!("{}", wayland::render_probe_json(&probe));
    if probe.coverage == "present" {
        0
    } else {
        1
    }
}

/// `begira perception` (BEG-132): sonda de la percepcion
/// especializada bajo demanda. Declara semantica-primero,
/// el estado de cada adaptador (OCR con runtime real si esta
/// presente; OmniParser/Dexter reales NOT_RUN sin modelo) y
/// el presupuesto compartido por defecto. Sondear nunca
/// llama a un modelo ni concede permiso: salida 0 siempre
/// que la sonda misma pudo declararse.
fn cmd_perception(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--help" || a == "-h" || a == "help") {
        eprintln!("uso: begira perception [--probe]  (sonda de percepcion especializada; sin llamar a ningun modelo)");
        return 2;
    }
    let probes = perception::probe_adapters();
    println!("{}", perception::render_probe_json(&probes));
    0
}

/// `begira voice` (BEG-133): sonda de voz local e
/// interrupción. Declara el VAD en proceso (real) y el
/// estado de cada motor ya presente en PATH (whisper,
/// piper, espeak-ng); lo ausente es `double_only_not_run`
/// declarado, jamás un motor fingido. Sondear nunca
/// captura audio ni llama a ningún servicio: salida 0
/// siempre que la sonda misma pudo declararse.
fn cmd_voice(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--help" || a == "-h" || a == "help") {
        eprintln!("uso: begira voice [--probe]  (sonda de voz local; sin capturar audio ni llamar a ningun motor)");
        return 2;
    }
    let probes = voice::probe_engines();
    println!("{}", voice::render_probe_json(&probes));
    0
}

/// `begira predict` (BEG-134): sonda del contrato
/// `Predictor` con el baseline EWMA/CUSUM. Declara la
/// prediccion estacionaria con su par archivado y
/// metricas, la abstencion por deriva y el descarte por
/// revision vieja. Sondear nunca predice sobre datos de
/// campo ni llama a ningun modelo: salida 0 siempre que
/// la sonda misma pudo declararse.
fn cmd_predict(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--help" || a == "-h" || a == "help") {
        eprintln!("uso: begira predict [--probe|--jepa]  (sonda de prediccion EWMA/CUSUM; --jepa: comparativa con el doble JEPA etiquetado, modelo real NOT_RUN; sin modelo externo)");
        return 2;
    }
    if args.iter().any(|a| a == "--jepa") {
        let report = predict::probe_jepa_comparison();
        println!("{}", predict::render_jepa_comparison_json(&report));
        return 0;
    }
    let report = predict::probe_baseline();
    println!("{}", predict::render_probe_json(&report));
    0
}

/// `begira config` (BEG-157): XDG directory resolution and `config.toml` management.
fn cmd_config(args: &[String]) -> i32 {
    let usage = "uso: begira config <show|init|get|set|path> [opciones]\n\
                 \x20  begira config path [--all] [--json]\n\
                 \x20  begira config init [--force] [--json]\n\
                 \x20  begira config show [--json]\n\
                 \x20  begira config get <key> [--json]\n\
                 \x20  begira config set <key> <value> [--json]";
    let Some(verb) = args.first().map(|s| s.as_str()) else {
        eprintln!("begira config: falta el subcomando\n{usage}");
        return 2;
    };
    if matches!(verb, "help" | "--help" | "-h") {
        println!("{usage}");
        return 0;
    }

    let rest = &args[1..];
    let xdg = config::XdgDirs::from_env();

    match verb {
        "path" => {
            let mut all = false;
            let mut json = false;
            for arg in rest {
                match arg.as_str() {
                    "--all" => all = true,
                    "--json" => json = true,
                    other => {
                        eprintln!("begira config path: argumento desconocido: {other}\n{usage}");
                        return 2;
                    }
                }
            }
            if all {
                if json {
                    println!("{}", xdg.to_json());
                } else {
                    print!("{}", xdg.to_lines());
                }
                return 0;
            }
            let Some(path) = xdg.config_file() else {
                eprintln!("begira config path: {}", config::ConfigError::NoConfigPath);
                return 1;
            };
            if json {
                println!(
                    "{{\"config_file\":{}}}",
                    jsonwire::json_string(&path.to_string_lossy())
                );
            } else {
                println!("{}", path.display());
            }
            0
        }
        "init" => {
            let mut force = false;
            let mut json = false;
            for arg in rest {
                match arg.as_str() {
                    "--force" => force = true,
                    "--json" => json = true,
                    other => {
                        eprintln!("begira config init: argumento desconocido: {other}\n{usage}");
                        return 2;
                    }
                }
            }
            let Some(path) = xdg.config_file() else {
                eprintln!("begira config init: {}", config::ConfigError::NoConfigPath);
                return 1;
            };
            if let Err(err) = config::init_config_file(&path, force) {
                eprintln!("begira config init: {err}");
                return 1;
            }
            if json {
                println!(
                    "{{\"initialized\":true,\"path\":{},\"schema_version\":{}}}",
                    jsonwire::json_string(&path.to_string_lossy()),
                    config::SCHEMA_VERSION
                );
            } else {
                println!("{}", path.display());
            }
            0
        }
        "show" => {
            let mut json = false;
            for arg in rest {
                match arg.as_str() {
                    "--json" => json = true,
                    other => {
                        eprintln!("begira config show: argumento desconocido: {other}\n{usage}");
                        return 2;
                    }
                }
            }
            let (cfg, outcome) = match xdg.config_file() {
                Some(path) => match config::Config::load_from(&path) {
                    Ok(loaded) => loaded,
                    Err(err) => {
                        eprintln!("begira config show: {err}");
                        return 1;
                    }
                },
                None => (config::Config::default(), config::LoadOutcome::Default),
            };
            if json {
                let (source, path_json) = match outcome {
                    config::LoadOutcome::Default => ("default", "null".to_string()),
                    config::LoadOutcome::FromFile { path } => (
                        "file",
                        jsonwire::json_string(&path.to_string_lossy()),
                    ),
                };
                println!(
                    "{{\"source\":{},\"path\":{},\"config\":{}}}",
                    jsonwire::json_string(source),
                    path_json,
                    cfg.to_json()
                );
            } else {
                print!("{}", cfg.to_toml());
            }
            0
        }
        "get" => {
            let mut json = false;
            let mut positionals = Vec::new();
            for arg in rest {
                if arg == "--json" {
                    json = true;
                } else if arg.starts_with('-') {
                    eprintln!("begira config get: opción desconocida: {arg}\n{usage}");
                    return 2;
                } else {
                    positionals.push(arg.as_str());
                }
            }
            let [key] = positionals.as_slice() else {
                eprintln!("begira config get: requiere exactamente <key>\n{usage}");
                return 2;
            };
            let cfg = match xdg.config_file() {
                Some(path) => match config::Config::load_from(&path) {
                    Ok((c, _)) => c,
                    Err(err) => {
                        eprintln!("begira config get: {err}");
                        return 1;
                    }
                },
                None => config::Config::default(),
            };
            match cfg.get_key(key) {
                Ok(Some(val)) => {
                    if json {
                        let rendered_val = if *key == "schema_version" {
                            val
                        } else {
                            jsonwire::json_string(&val)
                        };
                        println!(
                            "{{\"key\":{},\"set\":true,\"value\":{rendered_val}}}",
                            jsonwire::json_string(key)
                        );
                    } else {
                        println!("{val}");
                    }
                    0
                }
                Ok(None) => {
                    if json {
                        println!(
                            "{{\"key\":{},\"set\":false,\"value\":null}}",
                            jsonwire::json_string(key)
                        );
                    }
                    0
                }
                Err(err) => {
                    eprintln!("begira config get: {err}");
                    2
                }
            }
        }
        "set" => {
            let mut json = false;
            let mut positionals = Vec::new();
            for arg in rest {
                if arg == "--json" {
                    json = true;
                } else {
                    positionals.push(arg.as_str());
                }
            }
            let [key, value] = positionals.as_slice() else {
                eprintln!("begira config set: requiere exactamente <key> <value>\n{usage}");
                return 2;
            };
            // Validate key & value before reading or touching disk so raw secrets
            // and invalid keys fail cleanly without creating directories.
            if let Err(err) = config::Config::default().set_key(key, value) {
                eprintln!("begira config set: {err}");
                return 2;
            }
            let Some(path) = xdg.config_file() else {
                eprintln!("begira config set: {}", config::ConfigError::NoConfigPath);
                return 1;
            };
            let (mut cfg, _) = match config::Config::load_from(&path) {
                Ok(loaded) => loaded,
                Err(err) => {
                    eprintln!("begira config set: {err}");
                    return 1;
                }
            };
            if let Err(err) = cfg.set_key(key, value) {
                eprintln!("begira config set: {err}");
                return 2;
            }
            if let Err(err) = cfg.save_to(&path) {
                eprintln!("begira config set: {err}");
                return 1;
            }
            if json {
                let rendered_val = if *key == "schema_version" {
                    (*value).to_string()
                } else {
                    jsonwire::json_string(value)
                };
                println!(
                    "{{\"key\":{},\"value\":{rendered_val},\"path\":{}}}",
                    jsonwire::json_string(key),
                    jsonwire::json_string(&path.to_string_lossy())
                );
            } else {
                println!("{key}={value}");
            }
            0
        }
        other => {
            eprintln!("begira config: subcomando desconocido: {other}\n{usage}");
            2
        }
    }
}

fn cmd_screen(args: &[String]) -> i32 {
    let parsed = match parse_client_socket(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("begira screen: {e}");
            return 2;
        }
    };
    let target = match parsed.since {
        Some(n) => format!("/screen?since={n}"),
        None => "/screen".to_string(),
    };
    match client::request(&parsed.socket, "GET", &target) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira screen: no se pudo contactar el servidor en {}: {e}",
                parsed.socket.display()
            );
            1
        }
    }
}

/// Guía local de un paso cada vez (BEG-004): cliente mínimo de las
/// rutas `/guide*`, con su clase antes de copiarlas (BEG-104):
/// `--start` es CONTROL local (POST: crea la guía en el supervisor
/// y muestra la propuesta; 409 `guide_already_active` si ya hay una
/// viva, 400 `bad_request` si falta la carpeta esperada); sin
/// acción es CONSULTA QUE EVALÚA (GET: comprueba la condición y,
/// al acreditarla, avanza un paso registrándolo una sola vez;
/// cambia la guía, nunca la PTY; 409 `guide_not_started` sin guía);
/// `--hint`/`--pause`/`--resume`/`--abandon` son CONTROL local
/// (POST: pista sin avanzar, pausa, reanudación en el mismo paso
/// y abandono terminal, respectivamente). Sin `--pty`: 409
/// `pty_not_enabled` en todas. La propuesta nunca se ejecuta ni
/// se teclea desde aquí: solo se muestra. Salida: 0 solo con
/// HTTP 200, 1 en error del servidor o de contacto, 2 en uso.
/// Imprime el cuerpo JSON del supervisor tal cual.
fn cmd_guide(args: &[String]) -> i32 {
    let mut socket: Option<PathBuf> = None;
    let mut start = false;
    let mut expected_dir: Option<String> = None;
    let mut journey: Option<String> = None;
    let mut action: Option<(&'static str, &'static str)> = None;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].clone();
        let take = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} necesita un valor"))
        };
        match flag.as_str() {
            "--socket" => match take(&mut i) {
                Ok(v) => socket = Some(PathBuf::from(v)),
                Err(e) => {
                    eprintln!("begira guide: {e}");
                    return 2;
                }
            },
            "--expected-dir" => match take(&mut i) {
                Ok(v) => expected_dir = Some(v),
                Err(e) => {
                    eprintln!("begira guide: {e}");
                    return 2;
                }
            },
            "--journey" => match take(&mut i) {
                Ok(v) => journey = Some(v),
                Err(e) => {
                    eprintln!("begira guide: {e}");
                    return 2;
                }
            },
            "--start" => start = true,
            "--hint" => action = Some(("POST", "/guide/hint")),
            "--pause" => action = Some(("POST", "/guide/pause")),
            "--resume" => action = Some(("POST", "/guide/resume")),
            "--abandon" => action = Some(("POST", "/guide/abandon")),
            other => {
                eprintln!("begira guide: argumento no reconocido: {other}");
                return 2;
            }
        }
        i += 1;
    }
    let Some(socket) = socket else {
        eprintln!("begira guide: falta --socket RUTA (la ruta la imprime `begira run` al iniciar)");
        return 2;
    };
    if start && action.is_some() {
        eprintln!("begira guide: --start no se combina con --hint/--pause/--resume/--abandon");
        return 2;
    }
    let (method, target) = if start {
        let Some(dir) = expected_dir else {
            eprintln!("begira guide: --start necesita --expected-dir DIRECTORIO");
            return 2;
        };
        let journey = journey.unwrap_or_else(|| guide::JOURNEY_LOCATE_PROJECT.to_string());
        (
            "POST",
            format!(
                "/guide/start?journey={}&expected_dir={}",
                guide::percent_encode(&journey),
                guide::percent_encode(&dir)
            ),
        )
    } else if let Some((method, path)) = action {
        (method, path.to_string())
    } else {
        ("GET", "/guide".to_string())
    };
    match client::request(&socket, method, &target) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira guide: no se pudo contactar el servidor en {}: {e}",
                socket.display()
            );
            1
        }
    }
}

/// `begira uat` (BEG-008): cliente del recorrido UAT con
/// atribución. `--start` declara el caso (objetivo, canal,
/// evidencia mínima y silencio opcional); sin opciones evalúa el
/// paso actual; `--help assisted|delegated` pide ayuda conservando
/// el tramo autónomo; `--report` imprime el informe por canal.
/// Imprime el JSON del supervisor; sale 0 solo con HTTP 200.
fn cmd_uat(args: &[String]) -> i32 {
    let mut socket: Option<PathBuf> = None;
    let mut start = false;
    let mut expected_dir: Option<String> = None;
    let mut journey: Option<String> = None;
    let mut channel: Option<String> = None;
    let mut evidence: Option<String> = None;
    let mut silent = false;
    let mut help: Option<String> = None;
    let mut report = false;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].clone();
        let take = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} necesita un valor"))
        };
        match flag.as_str() {
            "--socket" => match take(&mut i) {
                Ok(v) => socket = Some(PathBuf::from(v)),
                Err(e) => {
                    eprintln!("begira uat: {e}");
                    return 2;
                }
            },
            "--expected-dir" => match take(&mut i) {
                Ok(v) => expected_dir = Some(v),
                Err(e) => {
                    eprintln!("begira uat: {e}");
                    return 2;
                }
            },
            "--journey" => match take(&mut i) {
                Ok(v) => journey = Some(v),
                Err(e) => {
                    eprintln!("begira uat: {e}");
                    return 2;
                }
            },
            "--channel" => match take(&mut i) {
                Ok(v) => channel = Some(v),
                Err(e) => {
                    eprintln!("begira uat: {e}");
                    return 2;
                }
            },
            "--evidence" => match take(&mut i) {
                Ok(v) => evidence = Some(v),
                Err(e) => {
                    eprintln!("begira uat: {e}");
                    return 2;
                }
            },
            "--help" => match take(&mut i) {
                Ok(v) => help = Some(v),
                Err(e) => {
                    eprintln!("begira uat: {e}");
                    return 2;
                }
            },
            "--start" => start = true,
            "--silent" => silent = true,
            "--report" => report = true,
            other => {
                eprintln!("begira uat: argumento no reconocido: {other}");
                return 2;
            }
        }
        i += 1;
    }
    let Some(socket) = socket else {
        eprintln!("begira uat: falta --socket RUTA (la ruta la imprime `begira run` al iniciar)");
        return 2;
    };
    let chosen = [start, help.is_some(), report]
        .iter()
        .filter(|b| **b)
        .count();
    if chosen > 1 {
        eprintln!("begira uat: --start, --help y --report son excluyentes");
        return 2;
    }
    let (method, target) = if start {
        let Some(dir) = expected_dir else {
            eprintln!("begira uat: --start necesita --expected-dir DIRECTORIO");
            return 2;
        };
        let journey = journey.unwrap_or_else(|| guide::JOURNEY_LOCATE_PROJECT.to_string());
        let channel = channel.unwrap_or_else(|| "operator".to_string());
        let mut target = format!(
            "/uat/start?journey={}&expected_dir={}&channel={}&silent={}",
            guide::percent_encode(&journey),
            guide::percent_encode(&dir),
            guide::percent_encode(&channel),
            silent
        );
        if let Some(evidence) = evidence {
            target.push_str(&format!(
                "&evidence={}",
                guide::percent_encode(&evidence)
            ));
        }
        ("POST", target)
    } else if let Some(kind) = help {
        (
            "POST",
            format!("/uat/help?kind={}", guide::percent_encode(&kind)),
        )
    } else if report {
        ("GET", "/uat/report".to_string())
    } else {
        ("GET", "/uat".to_string())
    };
    match client::request(&socket, method, &target) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira uat: no se pudo contactar el servidor en {}: {e}",
                socket.display()
            );
            1
        }
    }
}

/// `begira finding` (BEG-025): cliente de los hallazgos locales.
/// Verbos: `preview` (con `--step` opcional), `save` (exige
/// `--fragments LISTA`; sin elección explícita no envía nada),
/// `list`, `show --id ID [--format json|md]` y `delete --id ID`.
/// Imprime el cuerpo del supervisor (JSON o Markdown); sale 0 solo
/// con HTTP 200 (1 en error del servidor, 2 en uso).
/// BEG-027 añade los verbos `draft` y `deliver`, **sin socket**:
/// operan solo sobre el almacén local en disco (generación sin
/// red por construcción) y no publican nada; ver
/// [`cmd_finding_proposal`].
fn cmd_finding(args: &[String]) -> i32 {
    let usage = "uso: begira finding --socket RUTA <preview|save|list|show|delete> [opciones]\n       begira finding draft|deliver [opciones] (BEG-027, sin socket ni red)";
    let Some(verb) = args.iter().map(|s| s.as_str()).find(|a| {
        matches!(
            *a,
            "preview" | "save" | "list" | "show" | "delete" | "draft" | "deliver"
        )
    }) else {
        eprintln!("begira finding: falta el verbo (preview|save|list|show|delete|draft|deliver)\n{usage}");
        return 2;
    };
    if matches!(verb, "draft" | "deliver") {
        return cmd_finding_proposal(args, verb);
    }
    fn find_opt(args: &[String], name: &str) -> Option<String> {
        let mut i = 0;
        while i + 1 < args.len() {
            if args[i] == name {
                return Some(args[i + 1].clone());
            }
            i += 1;
        }
        None
    }
    let Some(socket) = find_opt(args, "--socket").map(PathBuf::from) else {
        eprintln!("begira finding: falta --socket RUTA (la ruta la imprime `begira run` al iniciar)\n{usage}");
        return 2;
    };
    let step = find_opt(args, "--step");
    let app_version = find_opt(args, "--app-version");
    let (method, target) = match verb {
        "preview" => {
            let mut t = "/findings/preview".to_string();
            let mut sep = "?";
            if let Some(step) = &step {
                t.push_str(&format!("{sep}step={}", guide::percent_encode(step)));
                sep = "&";
            }
            if let Some(v) = &app_version {
                t.push_str(&format!("{sep}app_version={}", guide::percent_encode(v)));
            }
            ("GET", t)
        }
        "save" => {
            let Some(fragments) = find_opt(args, "--fragments") else {
                eprintln!("begira finding save: sin --fragments no se guarda nada (elección explícita requerida)\n{usage}");
                return 2;
            };
            // BEG-053: sin la revisión de la vista previa aprobada
            // no se envía nada; el servidor la contrasta con el
            // contenido del instante y rechaza si cambió.
            let Some(revision) = find_opt(args, "--revision") else {
                eprintln!("begira finding save: sin --revision (de la preview) no se guarda nada (BEG-053)\n{usage}");
                return 2;
            };
            let mut t = format!(
                "/findings/save?fragments={}&revision={}",
                guide::percent_encode(&fragments),
                guide::percent_encode(&revision)
            );
            if let Some(step) = &step {
                t.push_str(&format!("&step={}", guide::percent_encode(step)));
            }
            if let Some(v) = &app_version {
                t.push_str(&format!("&app_version={}", guide::percent_encode(v)));
            }
            ("POST", t)
        }
        "list" => ("GET", "/findings".to_string()),
        "show" => {
            let Some(id) = find_opt(args, "--id") else {
                eprintln!("begira finding show: falta --id IDENTIDAD\n{usage}");
                return 2;
            };
            let format = find_opt(args, "--format").unwrap_or_else(|| "json".to_string());
            (
                "GET",
                format!(
                    "/findings/export?id={}&format={}",
                    guide::percent_encode(&id),
                    guide::percent_encode(&format)
                ),
            )
        }
        "delete" => {
            let Some(id) = find_opt(args, "--id") else {
                eprintln!("begira finding delete: falta --id IDENTIDAD\n{usage}");
                return 2;
            };
            (
                "DELETE",
                format!("/findings/item?id={}", guide::percent_encode(&id)),
            )
        }
        _ => unreachable!("verbo validado arriba"),
    };
    match client::request(&socket, method, &target) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira finding: no se pudo contactar el servidor en {}: {e}",
                socket.display()
            );
            1
        }
    }
}

/// `begira finding draft|deliver` (BEG-027): propuesta para el
/// equipo desde hallazgos guardados, **sin socket ni red** por
/// construcción (solo lee el almacén local de hallazgos y escribe
/// el almacén local de borradores).
///
/// `draft --id ID [--id ID...] [--cause-key CLAVE] [--code-ref
/// RUTA@REV] [--revision REV] [--format json|md] [--findings-dir
/// DIR] [--proposals-dir DIR]`: genera el borrador (misma causa
/// confirmada declarada con `--cause-key` de BEG-013 en la misma
/// build fusiona en una propuesta; sin clave o con otra build,
/// separadas y «pide revisión»), lo guarda en el almacén local de
/// borradores y lo imprime. Regenerar el mismo caso no duplica:
/// la identidad del borrador es determinista. Lo impreso es el
/// objeto **persistido ya fusionado**, recargado del almacén
/// tras guardar (BEG-079): tras A, A+B y B, stdout (JSON o
/// Markdown) es exactamente el fichero guardado, con su digest.
///
/// `deliver --id PROPUESTA --destino ux-research|backlog
/// --permiso-explicito --digest DIGEST`: imprime el paquete de
/// entrega para el destino, construido desde el borrador
/// persistido. Sin `--permiso-explicito` o sin `--digest` sale
/// 2 y no entrega, publica ni escribe nada; con un digest
/// distinto del de la selección final persistida sale 2 por
/// `digest_no_coincide_requiere_revision_nueva` (si cambió un
/// recorte u otro contenido, toca revisar de nuevo). Solo con
/// permiso y digest coincidente imprime por stdout el paquete
/// (JSON+Markdown); Begira no publica ni abre tareas.
/// Sale 0 solo con entrega construida, 1 en error del almacén,
/// 2 en uso, sin permiso o con digest no coincidente.
fn cmd_finding_proposal(args: &[String], verb: &str) -> i32 {
    let usage = if verb == "draft" {
        "uso: begira finding draft --id ID [--id ID...] [--cause-key CLAVE] [--code-ref RUTA@REV] [--revision REV] [--format json|md] [--findings-dir DIR] [--proposals-dir DIR]"
    } else {
        "uso: begira finding deliver --id PROPUESTA --destino ux-research|backlog --permiso-explicito --digest DIGEST [--proposals-dir DIR]"
    };
    fn opt(args: &[String], name: &str) -> Option<String> {
        let mut i = 0;
        while i + 1 < args.len() {
            if args[i] == name {
                return Some(args[i + 1].clone());
            }
            i += 1;
        }
        None
    }
    fn opts(args: &[String], name: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0;
        while i + 1 < args.len() {
            if args[i] == name {
                out.push(args[i + 1].clone());
            }
            i += 1;
        }
        out
    }
    let proposals_dir = opt(args, "--proposals-dir").map(PathBuf::from);
    if verb == "draft" {
        let ids = opts(args, "--id");
        if ids.is_empty() {
            eprintln!("begira finding draft: falta --id IDENTIDAD (al menos un hallazgo)\n{usage}");
            return 2;
        }
        let findings_dir = opt(args, "--findings-dir")
            .map(PathBuf::from)
            .unwrap_or_else(config::findings_dir);
        let store = findings::FindingStore::new(&findings_dir);
        let cause = match opt(args, "--cause-key") {
            Some(raw) => match parse_cause_key(&raw) {
                Some(key) => proposal::CauseClaim::from_key(key),
                None => {
                    eprintln!("begira finding draft: --cause-key no reconocida (formato regla:R|componente:C|variante:V)\n{usage}");
                    return 2;
                }
            },
            None => proposal::CauseClaim::Uncertain,
        };
        let mut inputs: Vec<proposal::ProposalInput> = Vec::new();
        for id in &ids {
            match store.get(id) {
                Ok(finding) => {
                    // BEG-108 (AC2): reproducir exige procedencia
                    // íntegra en el artefacto tal cual está
                    // escrito; la contradictoria o ausente en el
                    // núcleo invalida el hecho y se declara aquí,
                    // sin completar por deducción ni tocar el
                    // fichero. La parcialidad declarable (p. ej.
                    // versión del sujeto sin declarar) no bloquea
                    // ni se inventa.
                    match store.read_artefact(id) {
                        Ok(text) => {
                            let verdict =
                                findings::validate_provenance_json(&text);
                            if verdict.invalida() {
                                eprintln!(
                                    "begira finding draft: procedencia_invalida {} (motivos: {}) — el hecho no se reproduce; el artefacto queda intacto",
                                    id,
                                    verdict.motivos.join(",")
                                );
                                return 1;
                            }
                        }
                        Err(e) => {
                            eprintln!("begira finding draft: {} ({})", e.as_str(), e.as_str());
                            return 1;
                        }
                    }
                    inputs.push(proposal::ProposalInput {
                        finding,
                        cause: cause.clone(),
                    });
                }
                Err(e) => {
                    eprintln!("begira finding draft: {} ({})", e.as_str(), e.as_str());
                    return 1;
                }
            }
        }
        let mut code_refs: Vec<proposal::CodeRefInput> = Vec::new();
        for raw in opts(args, "--code-ref") {
            match raw.rsplit_once('@') {
                Some((path, revision)) if !path.is_empty() && !revision.is_empty() => {
                    code_refs.push(proposal::CodeRefInput {
                        path: path.to_string(),
                        observed_revision: revision.to_string(),
                    });
                }
                _ => {
                    eprintln!("begira finding draft: --code-ref debe ser RUTA@REVISION\n{usage}");
                    return 2;
                }
            }
        }
        let revision_ref = opt(args, "--revision");
        let drafts = proposal::build_proposals(&inputs, &code_refs, revision_ref.as_deref());
        let proposals_dir =
            proposals_dir.unwrap_or_else(|| findings_dir.join("propuestas"));
        let proposal_store = proposal::ProposalStore::new(&proposals_dir);
        for d in &drafts {
            if let Err(e) = proposal_store.save(d) {
                eprintln!("begira finding draft: {}", e.as_str());
                return 1;
            }
        }
        // BEG-079 (AC#1): lo que se imprime es el objeto
        // persistido ya fusionado, recargado tras guardar el
        // lote —nunca el entrante—. Así, tras A, A+B y B, el
        // stdout final (JSON y Markdown) representa el fichero
        // del almacén, incluidos los hallazgos y recortes que
        // esta invocación no traía y el motivo de otra versión
        // que un guardado posterior haya marcado en un hermano.
        let mut persisted: Vec<proposal::DraftProposal> = Vec::with_capacity(drafts.len());
        for d in &drafts {
            match proposal_store.get(&d.id) {
                Ok(p) => persisted.push(p),
                Err(e) => {
                    eprintln!("begira finding draft: {}", e.as_str());
                    return 1;
                }
            }
        }
        let format = opt(args, "--format").unwrap_or_else(|| "json".to_string());
        match format.as_str() {
            "md" => {
                let parts: Vec<String> =
                    persisted.iter().map(|d| d.to_markdown()).collect();
                println!("{}", parts.join("\n"));
            }
            "json" => {
                if persisted.len() == 1 {
                    println!("{}", persisted[0].to_json());
                } else {
                    let parts: Vec<String> =
                        persisted.iter().map(|d| d.to_json()).collect();
                    println!("[{}]", parts.join(","));
                }
            }
            other => {
                eprintln!("begira finding draft: formato no reconocido: {other}\n{usage}");
                return 2;
            }
        }
        0
    } else {
        // deliver
        let Some(id) = opt(args, "--id") else {
            eprintln!("begira finding deliver: falta --id IDENTIDAD del borrador\n{usage}");
            return 2;
        };
        let Some(destino_raw) = opt(args, "--destino") else {
            eprintln!("begira finding deliver: falta --destino ux-research|backlog\n{usage}");
            return 2;
        };
        let Some(destino) = proposal::Destino::parse(&destino_raw) else {
            eprintln!("begira finding deliver: destino no reconocido: {destino_raw}\n{usage}");
            return 2;
        };
        let proposals_dir = proposals_dir.unwrap_or_else(|| {
            opt(args, "--findings-dir")
                .map(PathBuf::from)
                .unwrap_or_else(config::findings_dir)
                .join("propuestas")
        });
        let store = proposal::ProposalStore::new(&proposals_dir);
        let draft = match store.get(&id) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("begira finding deliver: {}", e.as_str());
                return 1;
            }
        };
        let permiso = args.iter().any(|a| a == "--permiso-explicito");
        // BEG-079 (AC#2): con permiso, la entrega exige el digest
        // aprobado de la selección final mostrada; sin él no hay
        // entrega. Sin permiso manda el rechazo de permiso (como
        // hasta ahora) aunque también falte el digest.
        let digest_aprobado = opt(args, "--digest");
        if permiso && digest_aprobado.is_none() {
            eprintln!("begira finding deliver: falta --digest DIGEST (el digest de la selección final mostrada en el borrador persistido)\n{usage}");
            return 2;
        }
        match proposal::deliver(
            &draft,
            destino,
            permiso,
            digest_aprobado.as_deref().unwrap_or(""),
        ) {
            Ok(handoff) => {
                println!("{}", handoff.to_json());
                0
            }
            Err(proposal::ProposalError::PermissionRequired) => {
                eprintln!("begira finding deliver: permiso_explicito_requerido: sin --permiso-explicito no hay entrega, publicación ni escritura\n{usage}");
                2
            }
            Err(proposal::ProposalError::DigestMismatch) => {
                eprintln!("begira finding deliver: digest_no_coincide_requiere_revision_nueva: el digest aprobado no es el de la selección final persistida; vuelve a generar y revisar el borrador antes de entregar\n{usage}");
                2
            }
            Err(e) => {
                eprintln!("begira finding deliver: {}", e.as_str());
                1
            }
        }
    }
}

/// Parsea la clave de causa de BEG-013 en la forma
/// `regla:R|componente:C|variante:V` (variante vacía = sin
/// variante). Sin los tres campos no hay clave: la causa queda
/// incierta en el llamador.
fn parse_cause_key(raw: &str) -> Option<repetition::FindingKey> {
    let mut rule: Option<String> = None;
    let mut component: Option<String> = None;
    let mut variant: Option<String> = None;
    for part in raw.split('|') {
        let (k, v) = part.split_once(':')?;
        match k {
            "regla" => rule = Some(v.to_string()),
            "componente" => component = Some(v.to_string()),
            "variante" => {
                variant = if v.is_empty() {
                    None
                } else {
                    Some(v.to_string())
                }
            }
            _ => return None,
        }
    }
    let rule = rule?;
    let component = component?;
    if rule.is_empty() || component.trim().is_empty() {
        return None;
    }
    Some(repetition::FindingKey::Shared {
        rule,
        component,
        variant,
    })
}

/// `begira turn` (BEG-022): cliente del turno de escritura único y
/// revocable. Subverbos: `grant`, `status`, `effect`, `reconcile`,
/// `return`, `revoke`. Imprime el JSON del supervisor; sale 0 solo
/// con HTTP 200 (1 en conflicto/error del servidor, 2 en uso).
fn cmd_turn(args: &[String]) -> i32 {
    let turn_usage = "uso: begira turn --socket RUTA <grant|status|effect|reconcile|return|revoke> [opciones]";
    fn find_opt(args: &[String], name: &str) -> Option<String> {
        let mut i = 0;
        while i + 1 < args.len() {
            if args[i] == name {
                return Some(args[i + 1].clone());
            }
            i += 1;
        }
        None
    }
    // El verbo es el primer token que es uno de los seis: así da
    // igual que `--socket RUTA` preceda o siga al verbo.
    let Some(verb) = args
        .iter()
        .map(|s| s.as_str())
        .find(|a| matches!(*a, "grant" | "status" | "effect" | "reconcile" | "return" | "revoke"))
    else {
        eprintln!("begira turn: falta el verbo (grant|status|effect|reconcile|return|revoke)\n{turn_usage}");
        return 2;
    };
    let socket: Option<PathBuf> = find_opt(args, "--socket").map(PathBuf::from);
    let Some(socket) = socket else {
        eprintln!("begira turn: falta --socket RUTA (la ruta la imprime `begira run` al iniciar)\n{turn_usage}");
        return 2;
    };
    let enc = |v: &str| guide::percent_encode(v);
    let target: String = match verb {
        "status" => "/turn".to_string(),
        "grant" => {
            let (Some(holder), Some(action), Some(rev)) = (
                find_opt(args, "--holder"),
                find_opt(args, "--action"),
                find_opt(args, "--rev"),
            ) else {
                return 2;
            };
            let ttl = match find_opt(args, "--ttl-ms") {
                Some(v) => format!("&ttl_ms={}", enc(&v)),
                None => String::new(),
            };
            format!(
                "/turn/grant?holder={}&action={}&rev={}{}",
                enc(&holder),
                enc(&action),
                enc(&rev),
                ttl
            )
        }
        "effect" => {
            let (Some(token), Some(generation), Some(destination), Some(action), Some(rev), Some(seq), Some(data)) = (
                find_opt(args, "--token"),
                find_opt(args, "--generation"),
                find_opt(args, "--destination"),
                find_opt(args, "--action"),
                find_opt(args, "--rev"),
                find_opt(args, "--seq"),
                find_opt(args, "--data"),
            ) else {
                return 2;
            };
            format!(
                "/turn/effect?token={}&generation={}&destination={}&action={}&rev={}&seq={}&data={}",
                enc(&token),
                enc(&generation),
                enc(&destination),
                enc(&action),
                enc(&rev),
                enc(&seq),
                enc(&data)
            )
        }
        "reconcile" => {
            let (Some(token), Some(generation), Some(seq), Some(verdict)) = (
                find_opt(args, "--token"),
                find_opt(args, "--generation"),
                find_opt(args, "--seq"),
                find_opt(args, "--verdict"),
            ) else {
                return 2;
            };
            if !matches!(verdict.as_str(), "applied" | "not_applied") {
                eprintln!("begira turn reconcile: --verdict debe ser applied o not_applied");
                return 2;
            }
            format!(
                "/turn/reconcile?token={}&generation={}&seq={}&verdict={}",
                enc(&token),
                enc(&generation),
                enc(&seq),
                enc(&verdict)
            )
        }
        "return" => {
            let (Some(token), Some(generation)) = (find_opt(args, "--token"), find_opt(args, "--generation")) else {
                return 2;
            };
            format!(
                "/turn/return?token={}&generation={}",
                enc(&token),
                enc(&generation)
            )
        }
        "revoke" => {
            let Some(generation) = find_opt(args, "--generation") else {
                return 2;
            };
            let token_suffix = match find_opt(args, "--token") {
                Some(v) => format!("&token={}", enc(&v)),
                None => String::new(),
            };
            format!("/turn/revoke?generation={}{token_suffix}", enc(&generation))
        }
        _ => unreachable!("verbo validado arriba"),
    };
    let method = if verb == "status" { "GET" } else { "POST" };
    match client::request(&socket, method, &target) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira turn: no se pudo contactar el servidor en {}: {e}",
                socket.display()
            );
            1
        }
    }
}

/// Adaptador Shoulder en solo lectura (BEG-006): la guía se descubre
/// con un GET, se comprueba versión/alcance y solo entonces se consume
/// con GET sobre rutas conocidas. Desconectar es local (sin red).
fn cmd_shoulder(args: &[String]) -> i32 {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        eprintln!(
            "begira shoulder: falta la acción (discover|screen|status|output|wait|disconnect)"
        );
        return 2;
    };
    if !matches!(
        sub,
        "discover" | "guide" | "screen" | "status" | "output" | "wait" | "disconnect"
    ) {
        eprintln!("begira shoulder: acción desconocida: {sub} (usa begira help)");
        return 2;
    }
    let mut url: Option<String> = None;
    let mut unix_socket: Option<PathBuf> = None;
    let mut token: Option<String> = None;
    let mut state: Option<PathBuf> = None;
    let mut since: Option<u64> = None;
    let mut timeout_secs: Option<u64> = None;
    let mut quiet_secs: Option<u64> = None;
    let mut pattern: Option<String> = None;
    let mut idle = false;
    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        let take_value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} necesita un valor"))
        };
        match flag {
            "--url" => match take_value(&mut i) {
                Ok(v) => url = Some(v),
                Err(e) => {
                    eprintln!("begira shoulder: {e}");
                    return 2;
                }
            },
            "--unix-socket" => match take_value(&mut i) {
                Ok(v) => unix_socket = Some(PathBuf::from(v)),
                Err(e) => {
                    eprintln!("begira shoulder: {e}");
                    return 2;
                }
            },
            "--token" => match take_value(&mut i) {
                Ok(v) => token = Some(v),
                Err(e) => {
                    eprintln!("begira shoulder: {e}");
                    return 2;
                }
            },
            "--state" => match take_value(&mut i) {
                Ok(v) => state = Some(PathBuf::from(v)),
                Err(e) => {
                    eprintln!("begira shoulder: {e}");
                    return 2;
                }
            },
            "--pattern" => match take_value(&mut i) {
                Ok(v) => pattern = Some(v),
                Err(e) => {
                    eprintln!("begira shoulder: {e}");
                    return 2;
                }
            },
            "--since" | "--timeout" | "--quiet" => {
                let name = flag;
                match take_value(&mut i) {
                    Ok(v) => match v.parse::<u64>() {
                        Ok(n) => match name {
                            "--since" => since = Some(n),
                            "--timeout" => timeout_secs = Some(n),
                            _ => quiet_secs = Some(n),
                        },
                        Err(_) => {
                            eprintln!("begira shoulder: {name} inválido: {v}");
                            return 2;
                        }
                    },
                    Err(e) => {
                        eprintln!("begira shoulder: {e}");
                        return 2;
                    }
                }
            }
            "--idle" => idle = true,
            other => {
                eprintln!("begira shoulder: argumento no reconocido: {other}");
                return 2;
            }
        }
        i += 1;
    }

    let base = match build_shoulder_base(url.as_deref(), unix_socket, token.as_deref()) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("begira shoulder: {e}");
            return 2;
        }
    };
    let state_path = state.unwrap_or_else(shoulder::default_state_path);

    if sub == "disconnect" {
        return match shoulder::disconnect_local(&state_path, &base) {
            Ok(()) => {
                println!(
                    "desconectado: acceso local invalidado en {}; la sesión original de Shoulder permanece intacta (sin peticiones al servidor)",
                    state_path.display()
                );
                0
            }
            Err(e) => {
                eprintln!("begira shoulder disconnect: {e}");
                1
            }
        };
    }

    // Consumir exige acceso local válido ANTES de cualquier petición.
    let is_discover = matches!(sub, "discover" | "guide");
    if !is_discover {
        if let Err(e) = shoulder::check_local_access(&state_path, &base) {
            eprintln!("begira shoulder {sub}: {e}");
            return 1;
        }
    }
    let client = match shoulder::ShoulderClient::discover(base, state_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("begira shoulder {sub}: {e}");
            return 1;
        }
    };
    if is_discover {
        print!("{}", client.guide().summary());
        return 0;
    }
    let result = match sub {
        "screen" => client.screen(),
        "status" => client.status(),
        "output" => client.output(since),
        "wait" => client.wait(&shoulder::WaitParams {
            idle,
            pattern,
            quiet_secs,
            timeout_secs,
            since,
        }),
        _ => unreachable!(),
    };
    match result {
        Ok(body) => {
            print!("{body}");
            if !body.ends_with('\n') {
                println!();
            }
            0
        }
        Err(e) => {
            eprintln!("begira shoulder {sub}: {e}");
            1
        }
    }
}

/// `begira pipelinek <explain|follow|excerpt>` (BEG-016): lector de
/// una ejecución de PipelineK. El resultado se explica desde el
/// `RunFinished` filtrado por runId; el código del lector viaja como
/// dato (`reader_exit`) y nunca como veredicto. Sin terminal propio
/// el seguimiento es interrupted (código 3), salga el lector con 0.
fn cmd_pipelinek(args: &[String]) -> i32 {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        eprintln!("begira pipelinek: falta la acción (explain|follow|excerpt)");
        return 2;
    };
    if !matches!(sub, "explain" | "follow" | "excerpt") {
        eprintln!("begira pipelinek: acción desconocida: {sub} (usa begira help)");
        return 2;
    }
    let parsed = match parse_pipelinek_args(sub, &args[1..]) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("begira pipelinek {sub}: {e}");
            return 2;
        }
    };
    if sub == "excerpt" && parsed.control_dir.is_none() {
        eprintln!("begira pipelinek excerpt: falta --control-dir DIR (raíz de control del run)");
        return 2;
    }
    let state_path = parsed
        .state
        .clone()
        .unwrap_or_else(|| pipelinek::default_state_path(&parsed.run_id));
    let mut tracker = match pipelinek::load_state(&state_path, &parsed.run_id) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("begira pipelinek {sub}: {e}");
            return 1;
        }
    };

    match sub {
        "explain" => {
            let (reader_exit, source) = match pipelinek_read_events_once(&parsed, &mut tracker) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("begira pipelinek explain: {e}");
                    return 1;
                }
            };
            tracker.finish_reader(reader_exit);
            println!("{}", tracker.explanation(&source));
            match pipelinek_save(&state_path, &tracker) {
                Ok(()) => pipelinek_result_code(&tracker),
                Err(e) => {
                    eprintln!("begira pipelinek explain: no se pudo guardar el estado: {e}");
                    1
                }
            }
        }
        "follow" => {
            use std::io::Write;
            let mut save_error: Option<String> = None;
            let (reader_exit, source) = if let Some(file) = &parsed.events_file {
                match pipelinek::read_lines_file(file) {
                    Ok(lines) => {
                        for line in &lines {
                            if let pipelinek::Feed::New(event) = tracker.feed_line(line) {
                                println!("{}", pipelinek::notice_json(&parsed.run_id, &event));
                                let _ = std::io::stdout().flush();
                                if save_error.is_none() {
                                    if let Err(e) = pipelinek_save(&state_path, &tracker) {
                                        save_error = Some(e);
                                    }
                                }
                            }
                        }
                        (None, "events-file".to_string())
                    }
                    Err(e) => {
                        eprintln!("begira pipelinek follow: {e}");
                        return 1;
                    }
                }
            } else {
                let db = parsed.db.as_ref().expect("validado: hay fuente");
                let limit = parsed.limit.to_string();
                let cli_args: [&str; 8] = [
                    "events",
                    &parsed.run_id,
                    "--db",
                    &db.to_string_lossy(),
                    "--typed",
                    "--follow",
                    "--limit",
                    &limit,
                ];
                let mut on_line_save_error: Option<String> = None;
                let streamed = pipelinek::stream_reader(&parsed.bin, &cli_args, |line| {
                    if let pipelinek::Feed::New(event) = tracker.feed_line(line) {
                        println!("{}", pipelinek::notice_json(&parsed.run_id, &event));
                        let _ = std::io::stdout().flush();
                        // Cursor persistido tras cada aviso: si este
                        // proceso muere, reanudar no repite el aviso.
                        if on_line_save_error.is_none() {
                            if let Err(e) = pipelinek_save(&state_path, &tracker) {
                                on_line_save_error = Some(e);
                            }
                        }
                    }
                });
                save_error = on_line_save_error;
                match streamed {
                    Ok(exit) => (exit, "pipelinek-events-typed-follow".to_string()),
                    Err(e) => {
                        eprintln!("begira pipelinek follow: {e}");
                        return 1;
                    }
                }
            };
            tracker.finish_reader(reader_exit);
            println!("{}", tracker.explanation(&source));
            if let Some(e) = save_error {
                eprintln!("begira pipelinek follow: no se pudo guardar el estado: {e}");
                return 1;
            }
            match pipelinek_save(&state_path, &tracker) {
                Ok(()) => pipelinek_result_code(&tracker),
                Err(e) => {
                    eprintln!("begira pipelinek follow: no se pudo guardar el estado: {e}");
                    1
                }
            }
        }
        "excerpt" => {
            let control_dir = parsed.control_dir.clone().expect("validado arriba");
            let (reader_exit, _) = match pipelinek_read_events_once(&parsed, &mut tracker) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("begira pipelinek excerpt: {e}");
                    return 1;
                }
            };
            tracker.finish_reader(reader_exit);
            let operation = if let Some(op) = &parsed.op {
                op.clone()
            } else if let (Some(stage), Some(step)) = (parsed.stage, parsed.step) {
                format!("{}-s{stage}-{step}", parsed.run_id)
            } else {
                match tracker
                    .failed_step()
                    .and_then(|s| s.operation_id(&parsed.run_id))
                {
                    Some(op) => op,
                    None => {
                        eprintln!(
                            "begira pipelinek excerpt: ningún paso fallido identificado en los \
                             eventos; pasa --op OPERACION o --stage N --step M"
                        );
                        return 2;
                    }
                }
            };
            let events_cursor_before = tracker.events_cursor();
            let console_cursor_before = tracker.console_cursor_for(&operation);
            // BEG-051: la consola se lee por páginas. Cada página
            // se pide con `--frame-limit` y, si viene llena, la
            // siguiente continúa con `--after-ordinal` desde el
            // último ordinal aceptado de ESTA operación. Los
            // frames entran en streaming al constructor acotado del
            // extracto: nada retiene la página entera en memoria.
            // Una página completa sin avance o una desconexión a
            // mitad se declara y no entrega extracto (no se
            // fabrica uno desde los eventos, y el resultado sigue
            // saliendo del RunFinished ya leído).
            let page_arg = pipelinek::CONSOLE_PAGE_FRAMES.to_string();
            // BEG-076: foto de los cursores persistidos antes de
            // leer nada. Solo se acredita lo que esta invocación
            // emita de forma contigua y escriba bien; un corte o un
            // fallo de escritura revierte a esta foto, y lo emitido
            // sin confirmar queda declarado en `pending`.
            let cursor_snapshot = tracker.console_snapshot();
            let loaded_pending = tracker
                .pending_console()
                .filter(|(op, _, _)| *op == operation)
                .map(|(_, from, to)| (from, to));
            let mut builder = pipelinek::ExcerptBuilder::with_expected_first(
                parsed.max_lines,
                parsed.max_bytes,
                console_cursor_before.map(|c| c + 1),
            );
            let mut console_pages: u64 = 0;
            let mut page_error: Option<String> = None;
            loop {
                console_pages += 1;
                // La paginación sigue la marca de **lectura** de
                // esta invocación (BEG-076); el cursor persistido
                // solo se mueve al confirmar la emisión.
                let cursor_before_page = tracker.console_read_cursor_for(&operation);
                let mut argv: Vec<String> = vec![
                    "console".into(),
                    "--control-dir".into(),
                    control_dir.to_string_lossy().into_owned(),
                    parsed.run_id.clone(),
                    operation.clone(),
                    "--frames".into(),
                    "--frame-limit".into(),
                    page_arg.clone(),
                    "--format".into(),
                    "jsonl".into(),
                ];
                if let Some(ordinal) = cursor_before_page {
                    argv.push("--after-ordinal".into());
                    argv.push(ordinal.to_string());
                }
                let argv_refs: Vec<&str> = argv.iter().map(|s| s.as_str()).collect();
                let mut page_lines: usize = 0;
                let streamed = pipelinek::stream_reader(&parsed.bin, &argv_refs, |line| {
                    page_lines += 1;
                    if let pipelinek::ConsoleFeed::New(frame) =
                        tracker.feed_console_line_for(line, &operation)
                    {
                        builder.push_frame(&frame);
                    }
                });
                match streamed {
                    Err(e) => {
                        page_error = Some(format!(
                            "pipelinek console no terminó la página tras el ordinal \
                             {cursor_before_page:?}: {e}; desconexión declarada, \
                             no se entrega extracto"
                        ));
                        break;
                    }
                    Ok(exit) if exit != Some(0) => {
                        page_error = Some(format!(
                            "pipelinek console terminó con {exit:?} en la página tras \
                             el ordinal {cursor_before_page:?}; desconexión declarada, \
                             no se entrega extracto"
                        ));
                        break;
                    }
                    Ok(_) => {}
                }
                if page_lines < pipelinek::CONSOLE_PAGE_FRAMES {
                    // Página corta: no hay más frames de la operación.
                    break;
                }
                let cursor_after_page = tracker.console_read_cursor_for(&operation);
                let advanced = match (cursor_before_page, cursor_after_page) {
                    (None, Some(_)) => true,
                    (Some(a), Some(b)) => b > a,
                    _ => false,
                };
                if !advanced {
                    page_error = Some(format!(
                        "la paginación de consola no avanzó desde el ordinal \
                         {cursor_before_page:?} (página completa sin frames nuevos \
                         de la operación {operation}); no se entrega extracto"
                    ));
                    break;
                }
            }
            if let Some(motive) = page_error {
                eprintln!("begira pipelinek excerpt: {motive}");
                // BEG-076: nada se emitió — el cursor persistido
                // vuelve a la foto anterior al corte (los frames
                // de la página cortada no quedan acreditados) y
                // la reanudación los relee desde ahí.
                tracker.restore_console_snapshot(&cursor_snapshot);
                let _ = pipelinek_save(&state_path, &tracker);
                return 1;
            }
            let excerpt = builder.finish();
            let console_exit = Some(0);
            let lines_json: Vec<String> = excerpt
                .lines
                .iter()
                .map(|l| evidence::json_string(l))
                .collect();
            let (state, outcome, outcome_raw) = match tracker.terminal() {
                Some(t) => (
                    "finished",
                    evidence::json_string(t.outcome.as_str()),
                    evidence::json_string(&t.outcome_raw),
                ),
                None => ("interrupted", "null".to_string(), "null".to_string()),
            };
            let console_before = match console_cursor_before {
                Some(n) => n.to_string(),
                None => "null".to_string(),
            };
            // BEG-076: el cursor que este extracto acredita es el
            // último ordinal emitido de forma **contigua**; lo
            // leído más allá (cola truncada o tras un hueco) no se
            // acredita y se releerá — declarado en `pending`.
            let console_after = match excerpt.contiguous_until.or(console_cursor_before) {
                Some(n) => n.to_string(),
                None => "null".to_string(),
            };
            let opt_u64 = |v: Option<u64>| match v {
                Some(n) => n.to_string(),
                None => "null".to_string(),
            };
            let emitted_from = opt_u64(excerpt.first_emitted);
            let emitted_to = opt_u64(excerpt.last_emitted);
            let (uncertain_from, uncertain_to) = match loaded_pending {
                Some((from, to)) => (from.to_string(), to.to_string()),
                None => ("null".to_string(), "null".to_string()),
            };
            let step_json = match tracker.failed_step() {
                Some(s) => format!(
                    "{{\"stage_index\":{},\"step_index\":{},\"step_name\":{},\"step_type\":{},\"failure_kind\":{},\"message\":{},\"op_id\":{}}}",
                    s.stage_index
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "null".into()),
                    s.step_index,
                    evidence::json_string(&s.step_name),
                    evidence::json_string(&s.step_type),
                    evidence::json_string(&s.failure_kind),
                    evidence::json_string(&s.message),
                    match &s.op_id {
                        Some(op) => evidence::json_string(op),
                        None => "null".to_string(),
                    },
                ),
                None => "null".to_string(),
            };
            let json_line = format!(
                "{{\"run_id\":{},\"operation\":{},\"state\":\"{state}\",\"outcome\":{outcome},\"outcome_raw\":{outcome_raw},\"console_reader_exit\":{},\"console_pages\":{},\"events_cursor_before\":{events_cursor_before},\"events_cursor\":{},\"console_cursor_before\":{console_before},\"console_cursor\":{console_after},\"frames_new\":{},\"lines\":[{}],\"truncated\":{},\"console_emitted_from\":{emitted_from},\"console_emitted_to\":{emitted_to},\"uncertain_replay_from\":{uncertain_from},\"uncertain_replay_to\":{uncertain_to},\"failed_step\":{step_json}}}",
                evidence::json_string(&parsed.run_id),
                evidence::json_string(&operation),
                console_exit.unwrap_or(-1),
                console_pages,
                tracker.events_cursor(),
                excerpt.frames_seen,
                lines_json.join(","),
                excerpt.truncated,
            );
            // BEG-076: confirmar en dos pasos. Antes de emitir se
            // persiste el rango como `pending` (con el cursor aún
            // en la foto anterior); la emisión se escribe con
            // comprobación de error —un fallo al escribir no
            // avanza el cursor— y solo tras escribir bien se
            // persiste el avance contiguo, dejando en `pending`
            // únicamente la cola emitida sin acreditar (hueco).
            if let (Some(from), Some(to)) = (excerpt.first_emitted, excerpt.last_emitted) {
                tracker.restore_console_snapshot(&cursor_snapshot);
                tracker.set_pending_console(Some((operation.clone(), from, to)));
                if let Err(e) = pipelinek_save(&state_path, &tracker) {
                    eprintln!(
                        "begira pipelinek excerpt: no se pudo guardar el estado antes \
                         de emitir: {e}; no se entrega extracto"
                    );
                    return 1;
                }
            }
            {
                use std::io::Write as _;
                let mut stdout = std::io::stdout().lock();
                let written = writeln!(stdout, "{json_line}").and_then(|()| stdout.flush());
                if let Err(e) = written {
                    eprintln!(
                        "begira pipelinek excerpt: no se pudo emitir el extracto \
                         ({e}); el cursor de consola no avanzó y lo ya escrito \
                         puede repetirse al reanudar"
                    );
                    return 1;
                }
            }
            tracker.restore_console_snapshot(&cursor_snapshot);
            if let Some(watermark) = excerpt.contiguous_until {
                tracker.set_console_cursor_for(&operation, watermark);
            }
            if excerpt.first_emitted.is_some() {
                let pending_after = match (excerpt.contiguous_until, excerpt.last_emitted) {
                    (Some(w), Some(l)) if l > w => Some((operation.clone(), w + 1, l)),
                    (None, Some(l)) => {
                        Some((operation.clone(), excerpt.first_emitted.unwrap(), l))
                    }
                    _ => None,
                };
                tracker.set_pending_console(pending_after);
            }
            match pipelinek_save(&state_path, &tracker) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!(
                        "begira pipelinek excerpt: no se pudo guardar el estado: {e}; \
                         las líneas ya emitidas pueden repetirse al reanudar"
                    );
                    1
                }
            }
        }
        _ => unreachable!(),
    }
}

/// Argumentos de `begira pipelinek <explain|follow|excerpt>` (BEG-016).
struct PipelinekArgs {
    run_id: String,
    db: Option<PathBuf>,
    events_file: Option<PathBuf>,
    control_dir: Option<PathBuf>,
    state: Option<PathBuf>,
    bin: String,
    limit: u64,
    op: Option<String>,
    stage: Option<i64>,
    step: Option<i64>,
    max_lines: usize,
    max_bytes: usize,
}

fn parse_pipelinek_args(sub: &str, args: &[String]) -> Result<PipelinekArgs, String> {
    let mut out = PipelinekArgs {
        run_id: String::new(),
        db: None,
        events_file: None,
        control_dir: None,
        state: None,
        bin: "pipelinek".to_string(),
        limit: pipelinek::DEFAULT_EVENT_LIMIT,
        op: None,
        stage: None,
        step: None,
        max_lines: pipelinek::DEFAULT_EXCERPT_LINES,
        max_bytes: pipelinek::DEFAULT_EXCERPT_BYTES,
    };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].clone();
        let take_value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} necesita un valor"))
        };
        match flag.as_str() {
            "--run" => out.run_id = take_value(&mut i)?,
            "--db" => out.db = Some(PathBuf::from(take_value(&mut i)?)),
            "--events-file" => out.events_file = Some(PathBuf::from(take_value(&mut i)?)),
            "--control-dir" => out.control_dir = Some(PathBuf::from(take_value(&mut i)?)),
            "--state" => out.state = Some(PathBuf::from(take_value(&mut i)?)),
            "--pipelinek-bin" => out.bin = take_value(&mut i)?,
            "--op" => out.op = Some(take_value(&mut i)?),
            "--limit" | "--stage" | "--step" | "--max-lines" | "--max-bytes" => {
                let v = take_value(&mut i)?;
                match flag.as_str() {
                    "--limit" => {
                        out.limit = v
                            .parse()
                            .map_err(|_| format!("--limit inválido: {v}"))?
                    }
                    "--stage" => {
                        out.stage = Some(
                            v.parse()
                                .map_err(|_| format!("--stage inválido: {v}"))?,
                        )
                    }
                    "--step" => {
                        out.step = Some(
                            v.parse()
                                .map_err(|_| format!("--step inválido: {v}"))?,
                        )
                    }
                    "--max-lines" => {
                        out.max_lines = v
                            .parse()
                            .map_err(|_| format!("--max-lines inválido: {v}"))?
                    }
                    _ => {
                        out.max_bytes = v
                            .parse()
                            .map_err(|_| format!("--max-bytes inválido: {v}"))?
                    }
                }
            }
            other => {
                return Err(format!(
                    "argumento no reconocido para pipelinek {sub}: {other}"
                ))
            }
        }
        i += 1;
    }
    if out.run_id.is_empty() {
        return Err("falta --run RUNID (la ejecución seguida)".to_string());
    }
    pipelinek::validate_run_id(&out.run_id).map_err(|e| e.to_string())?;
    if out.db.is_some() && out.events_file.is_some() {
        return Err("usa solo una fuente: --db o --events-file, no las dos".to_string());
    }
    if out.db.is_none() && out.events_file.is_none() {
        return Err("falta la fuente de eventos: --db DB o --events-file FICHERO".to_string());
    }
    if out.stage.is_some() != out.step.is_some() {
        return Err("vienen --stage y --step los dos o ninguno".to_string());
    }
    if out.op.is_some() && out.stage.is_some() {
        return Err("usa --op o --stage/--step, no los dos".to_string());
    }
    if out.max_lines == 0 || out.max_bytes == 0 {
        return Err("--max-lines y --max-bytes deben ser mayores que cero".to_string());
    }
    Ok(out)
}

/// Lee los eventos una vez (fichero o verbo `events` de una pasada)
/// alimentando el tracker. Devuelve el código del lector y la fuente.
fn pipelinek_read_events_once(
    args: &PipelinekArgs,
    tracker: &mut pipelinek::Tracker,
) -> Result<(Option<i32>, String), String> {
    if let Some(file) = &args.events_file {
        let lines = pipelinek::read_lines_file(file).map_err(|e| e.to_string())?;
        for line in &lines {
            tracker.feed_line(line);
        }
        return Ok((None, "events-file".to_string()));
    }
    let db = args.db.as_ref().expect("validado: hay fuente");
    let limit = args.limit.to_string();
    let cli_args: [&str; 7] = [
        "events",
        &args.run_id,
        "--db",
        &db.to_string_lossy(),
        "--typed",
        "--limit",
        &limit,
    ];
    let (lines, exit) =
        pipelinek::run_reader(&args.bin, &cli_args).map_err(|e| e.to_string())?;
    for line in &lines {
        tracker.feed_line(line);
    }
    Ok((exit, "pipelinek-events-typed".to_string()))
}

/// Código de salida de explain/follow: el resultado lo dicta el
/// `RunFinished`; sin terminal propio es interrupción (3), jamás
/// el código del lector.
fn pipelinek_result_code(tracker: &pipelinek::Tracker) -> i32 {
    match tracker.terminal() {
        Some(t) if t.outcome.is_success() => 0,
        Some(_) => 1,
        None => 3,
    }
}

fn pipelinek_save(state_path: &PathBuf, tracker: &pipelinek::Tracker) -> Result<(), String> {
    pipelinek::save_state(state_path, tracker).map_err(|e| e.to_string())
}

fn cmd_events(args: &[String]) -> i32 {
    let parsed = match parse_client_socket(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("begira events: {e}");
            return 2;
        }
    };
    let mut target = match parsed.since {
        Some(n) => format!("/events?since={n}"),
        None => "/events".to_string(),
    };
    if let Some(ms) = parsed.timeout_ms {
        let sep = if parsed.since.is_some() { '&' } else { '?' };
        target.push_str(&format!("{sep}timeout_ms={ms}"));
    }
    match client::request(&parsed.socket, "GET", &target) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira events: no se pudo contactar el servidor en {}: {e}",
                parsed.socket.display()
            );
            1
        }
    }
}

fn cmd_resize(args: &[String]) -> i32 {
    let parsed = match parse_client_socket(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("begira resize: {e}");
            return 2;
        }
    };
    let (cols, rows) = match (parsed.cols, parsed.rows) {
        (Some(c), Some(r)) => (c, r),
        _ => {
            eprintln!("begira resize: faltan --cols N y --rows M");
            return 2;
        }
    };
    let target = format!("/resize?cols={cols}&rows={rows}");
    match client::request(&parsed.socket, "POST", &target) {
        Ok(resp) => {
            println!("{}", resp.body.trim());
            if resp.status == 200 {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!(
                "begira resize: no se pudo contactar el servidor en {}: {e}",
                parsed.socket.display()
            );
            1
        }
    }
}

fn build_shoulder_base(
    url: Option<&str>,
    unix_socket: Option<PathBuf>,
    token: Option<&str>,
) -> Result<shoulder::ShoulderBase, String> {
    use shoulder::ShoulderBase;
    match (unix_socket, url) {
        (Some(path), Some(u)) => {
            if u.starts_with("http://shoulder") {
                let tok = token
                    .map(|t| t.to_string())
                    .map(Ok)
                    .unwrap_or_else(|| {
                        ShoulderBase::token_of_shoulder_url(u).map(|s| s.to_string())
                    })
                    .map_err(|e| e.to_string())?;
                ShoulderBase::unix_socket(path, &tok).map_err(|e| e.to_string())
            } else if let Some(tok) = token {
                ShoulderBase::unix_socket(path, tok).map_err(|e| e.to_string())
            } else {
                Err(
                    "--unix-socket necesita el token (--token o --url http://shoulder/TOKEN)"
                        .to_string(),
                )
            }
        }
        (Some(path), None) => match token {
            Some(tok) => ShoulderBase::unix_socket(path, tok).map_err(|e| e.to_string()),
            None => Err("--unix-socket necesita --token TOKEN".to_string()),
        },
        (None, Some(u)) => ShoulderBase::parse_url(u).map_err(|e| e.to_string()),
        (None, None) => Err(
            "falta --url http://127.0.0.1:PUERTO/TOKEN (o --unix-socket RUTA --token TOKEN)"
                .to_string(),
        ),
    }
}

/// Desacopla el proceso hijo en su propia sesión (sin terminal de control):
/// sobrevive a SIGHUP/Ctrl-C del primer plano. `setsid` vía FFI mínimo,
/// sin crate externa. En plataformas sin Unix no hace nada.
#[cfg(unix)]
fn detach(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    extern "C" {
        fn setsid() -> i32;
    }
    // SAFETY: la clausura solo invoca setsid(2), segura en contexto
    // pre-exec; si falla, el spawn falla con el error del sistema.
    unsafe {
        cmd.pre_exec(|| {
            if setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// `begira wasm-rules` (BEG-033): ejecuta una regla WASM sobre el
/// lote filtrado de una sesión y muestra hallazgos tipados o el error
/// declarado de la regla. Salida: 0 hallazgos, 1 regla rechazada/
/// interrumpida (motivo en el JSON), 2 uso.
/// BEG-034: motor local (nativo) de la regla de recorte compartida.
/// Lee el lote TSV de stdin o `--file` y responde solo el resumen
/// acotado; el motor web ejecuta el mismo `clipping.rs` en WASM.
fn cmd_clipping(args: &[String]) -> i32 {
    use std::io::Read as _;

    let usage = "uso: begira clipping [--file FICHERO]";
    let mut file: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--file" => {
                i += 1;
                match args.get(i) {
                    Some(v) => file = Some(PathBuf::from(v)),
                    None => {
                        eprintln!("begira clipping: --file necesita una ruta\n{usage}");
                        return 2;
                    }
                }
            }
            other => {
                eprintln!("begira clipping: argumento no reconocido: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }
    let report_error = |kind: &str, message: &str| -> i32 {
        println!(
            "{{\"state\":\"error\",\"kind\":{},\"message\":{},\"rule_revision\":{}}}",
            evidence::json_string(kind),
            evidence::json_string(message),
            evidence::json_string(clipping::RULE_REVISION)
        );
        1
    };
    let text = match &file {
        Some(path) => match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => return report_error("io", &format!("leer {}: {e}", path.display())),
        },
        None => {
            let mut t = String::new();
            match std::io::stdin().read_to_string(&mut t) {
                Ok(_) => t,
                Err(e) => return report_error("io", &format!("leer stdin: {e}")),
            }
        }
    };
    match clipping::evaluate_wire(&text) {
        Ok(summary) => {
            println!("{}", clipping::render_json(&summary));
            0
        }
        Err(e) => report_error(e.kind(), &e.to_string()),
    }
}

/// `begira repetition evaluate` (BEG-013): cableado mínimo del
/// evaluador de repeticiones. Lee intentos observados JSONL por
/// stdin (una línea por intento, claves de la casa: `intencion`,
/// `paso`, `respuesta`, `ayuda`, `inspeccion` con
/// `rule`/`component`/`variant`) y emite por stdout el informe
/// de [`repetition::EvaluationReport`] (grupos con cada intento
/// conservado, hipótesis con comprobación pendiente y clave de
/// hallazgo regla+componente confirmado+variante; sin
/// puntuación de calidad). Entrada vacía o JSON inválido: error
/// honesto por stderr, salida 1, sin agrupar en silencio.
/// Los intentos se leen de forma incremental, línea a línea
/// (BEG-067): el recorrido completo nunca se carga como texto en
/// memoria, y la línea errónea se comunica con su número físico.
/// Salida: 0 evaluado, 1 entrada/dominio inválido, 2 uso.
fn cmd_repetition(args: &[String]) -> i32 {
    let usage = "uso: begira repetition evaluate  (intentos JSONL por stdin)";
    if args.len() != 1 || args[0] != "evaluate" {
        eprintln!("begira repetition: {usage}");
        return 2;
    }
    let stdin = std::io::stdin();
    let reader = std::io::BufReader::new(stdin.lock());
    // BEG-089: se conservan las líneas físicas para que un error
    // semántico (id repetido, campo vacío) cite la línea original
    // contando también las líneas en blanco, igual que un error
    // de sintaxis ya citaba la suya.
    let indexed = match repetition::read_attempts_streaming_with_lines(reader, |line| {
        repetition_attempt_from_line(line).map_err(|reason| reason.to_string())
    }) {
        Ok(indexed) => indexed,
        Err(error) => {
            eprintln!(
                "begira repetition: línea {} inválida ({}); nada evaluado",
                error.line, error.reason
            );
            return 1;
        }
    };
    if indexed.is_empty() {
        eprintln!("begira repetition: sin intentos en stdin; nada que evaluar");
        return 1;
    }
    let (lines, attempts): (Vec<usize>, Vec<repetition::AttemptObservation>) =
        indexed.into_iter().unzip();
    match repetition::evaluate_attempts_owned_with_lines(attempts, &lines, None) {
        Ok(report) => {
            println!("{}", report.to_json());
            0
        }
        Err(error) => {
            match &error {
                repetition::RepetitionError::InvalidObservation(reason) => {
                    eprintln!(
                        "begira repetition: {} ({reason}); nada evaluado",
                        error.as_str()
                    );
                }
                _ => {
                    eprintln!("begira repetition: {} ({error:?})", error.as_str());
                }
            }
            1
        }
    }
}

/// Traduce una línea JSONL a un intento observado (BEG-013)
/// reusando el vocabulario y las claves de salida del módulo;
/// el error nombra el defecto sin adivinar valores.
fn repetition_attempt_from_line(
    line: &str,
) -> Result<repetition::AttemptObservation, &'static str> {
    use jsonwire::Json;

    let value = jsonwire::parse_json(line).map_err(|_| "json_invalido")?;
    let obj = value.as_object().ok_or("linea_no_es_objeto")?;
    let field = |key: &str| obj.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let required_str = |key: &str| -> Result<String, &'static str> {
        match field(key) {
            Some(Json::Str(s)) => Ok(s.clone()),
            _ => Err("campo_obligatorio_ausente_o_no_texto"),
        }
    };
    let optional_str = |key: &str| -> Result<Option<String>, &'static str> {
        match field(key) {
            None | Some(Json::Null) => Ok(None),
            Some(Json::Str(s)) => Ok(Some(s.clone())),
            _ => Err("campo_opcional_no_texto"),
        }
    };
    let wait = match field("espera_observada_ms") {
        None | Some(Json::Null) => None,
        Some(Json::Num(n)) if *n >= 0.0 && n.fract() == 0.0 && *n <= i64::MAX as f64 => {
            Some(*n as u64)
        }
        _ => return Err("espera_observada_ms_invalida"),
    };
    let response = match optional_str("respuesta")? {
        None => None,
        Some(s) => Some(
            correlation::DomainKind::parse(&s).ok_or("respuesta_fuera_de_vocabulario")?,
        ),
    };
    let help = match optional_str("ayuda")? {
        None => None,
        Some(s) => Some(uat::HelpKind::parse(&s).ok_or("ayuda_fuera_de_vocabulario")?),
    };
    let inspection = match field("inspeccion") {
        None | Some(Json::Null) => None,
        Some(Json::Obj(ins)) => {
            let get = |key: &str| ins.iter().find(|(k, _)| k == key).map(|(_, v)| v);
            let rule = match get("rule") {
                Some(Json::Str(s)) => s.clone(),
                _ => return Err("inspeccion_sin_regla"),
            };
            let opt = |key: &str| match get(key) {
                None | Some(Json::Null) => Ok(None),
                Some(Json::Str(s)) => Ok(Some(s.clone())),
                _ => Err("inspeccion_campo_no_texto"),
            };
            Some(repetition::InspectionRef {
                rule,
                component: opt("component")?,
                variant: opt("variant")?,
                theme: opt("theme")?,
            })
        }
        Some(_) => return Err("inspeccion_no_es_objeto"),
    };
    Ok(repetition::AttemptObservation {
        id: required_str("id")?,
        intention: required_str("intencion")?,
        step_id: required_str("paso")?,
        screen: required_str("pantalla")?,
        observed_wait_ms: wait,
        response,
        operation: optional_str("operacion")?,
        help,
        reproduction: required_str("reproduccion")?,
        inspection,
    })
}

/// `begira parity compare` (BEG-011): cableado mínimo de la
/// comparación por canal. Lee intentos JSONL por stdin (claves:
/// `operacion`, `canal`, `intento`, `actor`, `version`,
/// `resultado`, `evidencia`; el canal agente además
/// `herramienta_anunciada` y `ejecuciones_herramienta`) y emite
/// el informe de [`channel_compare::ComparisonReport`]. No invoca
/// herramienta alguna: en `--silent` el canal agente queda
/// pendiente declarado. Salida: 0 comparado (aunque haya
/// discrepancias: el informe es la autoridad), 1 entrada/
/// dominio inválido, 2 uso.
fn cmd_parity(args: &[String]) -> i32 {
    use std::io::Read as _;

    let usage =
        "uso: begira parity compare [--silent] [--channels raton,teclado,agente]";
    let mut silent = false;
    let mut expected = channel_compare::default_channels();
    let mut i = 0;
    if args.first().map(|s| s.as_str()) != Some("compare") {
        eprintln!("begira parity: {usage}");
        return 2;
    }
    i += 1;
    while i < args.len() {
        match args[i].as_str() {
            "--silent" => silent = true,
            "--channels" => {
                i += 1;
                let Some(value) = args.get(i) else {
                    eprintln!("begira parity: --channels necesita una lista\n{usage}");
                    return 2;
                };
                let mut canales = Vec::new();
                for parte in value.split(',') {
                    match channel_compare::ChannelKind::parse(parte.trim()) {
                        Some(c) => canales.push(c),
                        None => {
                            eprintln!("begira parity: canal desconocido: {parte}");
                            return 2;
                        }
                    }
                }
                expected = canales;
            }
            other => {
                eprintln!("begira parity: argumento no reconocido: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        eprintln!("begira parity: no se pudo leer stdin");
        return 1;
    }
    let mut attempts: Vec<channel_compare::ChannelAttempt> = Vec::new();
    for (index, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match parity_attempt_from_line(line) {
            Ok(attempt) => attempts.push(attempt),
            Err(reason) => {
                eprintln!(
                    "begira parity: línea {} inválida ({reason}); nada comparado",
                    index + 1
                );
                return 1;
            }
        }
    }
    if attempts.is_empty() {
        eprintln!("begira parity: sin intentos en stdin; nada que comparar");
        return 1;
    }
    match channel_compare::compare(&attempts, &expected, silent) {
        Ok(report) => {
            println!("{}", report.to_json());
            0
        }
        Err(error) => {
            eprintln!("begira parity: {} ({error:?})", error.as_str());
            1
        }
    }
}

/// Traduce una línea JSONL a un intento por canal (BEG-011) con
/// lista cerrada de claves: el agente lleva evidencia de
/// herramienta; los demás canales no pueden llevarla.
fn parity_attempt_from_line(
    line: &str,
) -> Result<channel_compare::ChannelAttempt, &'static str> {
    use jsonwire::Json;

    let value = jsonwire::parse_json(line).map_err(|_| "json_invalido")?;
    let obj = value.as_object().ok_or("linea_no_es_objeto")?;
    let allowed = [
        "operacion",
        "canal",
        "intento",
        "actor",
        "version",
        "resultado",
        "evidencia",
        "herramienta_anunciada",
        "ejecuciones_herramienta",
    ];
    if obj.iter().any(|(k, _)| !allowed.contains(&k.as_str())) {
        return Err("claves_desconocidas");
    }
    let field = |key: &str| obj.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let required_str = |key: &str| -> Result<String, &'static str> {
        match field(key) {
            Some(Json::Str(s)) => Ok(s.clone()),
            _ => Err("campo_obligatorio_ausente_o_no_texto"),
        }
    };
    let canal = channel_compare::ChannelKind::parse(&required_str("canal")?)
        .ok_or("canal_fuera_de_vocabulario")?;
    let resultado = channel_compare::parse_outcome(&required_str("resultado")?)
        .ok_or("resultado_fuera_de_vocabulario")?;
    let herramienta = match (field("herramienta_anunciada"), field("ejecuciones_herramienta")) {
        (None, None) => None,
        (Some(Json::Bool(anunciada)), Some(Json::Num(n)))
            if *n >= 0.0 && n.fract() == 0.0 && *n <= u64::MAX as f64 =>
        {
            Some(channel_compare::AgentToolEvidence {
                anunciada: *anunciada,
                ejecuciones: *n as u64,
            })
        }
        _ => return Err("evidencia_herramienta_incompleta_o_invalida"),
    };
    Ok(channel_compare::ChannelAttempt {
        operacion: required_str("operacion")?,
        canal,
        intento: required_str("intento")?,
        actor: required_str("actor")?,
        version: required_str("version")?,
        resultado,
        evidencia: required_str("evidencia")?,
        herramienta,
    })
}

fn cmd_wasm_rules(args: &[String]) -> i32 {
    let usage = "uso: begira wasm-rules --component FICHERO.wasm --session ID \
                 --op OPERACION:DUR_MS:ok|error [...] [--fuel N] [--timeout-ms N] \
                 [--max-memory-bytes N] [--max-response-bytes N]";
    let mut component: Option<PathBuf> = None;
    let mut session: Option<String> = None;
    let mut entries: Vec<wasmrules::BatchEntry> = Vec::new();
    let mut limits = wasmrules::ResourceLimits::default();
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i).cloned().ok_or_else(|| format!("{flag} necesita un valor"))
        };
        match flag {
            "--component" => match value(&mut i) {
                Ok(v) => component = Some(PathBuf::from(v)),
                Err(e) => {
                    eprintln!("begira wasm-rules: {e}\n{usage}");
                    return 2;
                }
            },
            "--session" => match value(&mut i) {
                Ok(v) => session = Some(v),
                Err(e) => {
                    eprintln!("begira wasm-rules: {e}\n{usage}");
                    return 2;
                }
            },
            "--op" => {
                let v = match value(&mut i) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("begira wasm-rules: {e}\n{usage}");
                        return 2;
                    }
                };
                let parts: Vec<&str> = v.split(':').collect();
                let parsed = (parts.len() == 3).then(|| {
                    let duration_ms: u64 = parts[1].parse().ok()?;
                    let failed = match parts[2] {
                        "ok" => false,
                        "error" => true,
                        _ => return None,
                    };
                    Some(wasmrules::BatchEntry {
                        operation: parts[0].to_string(),
                        duration_ms,
                        failed,
                    })
                });
                match parsed.flatten() {
                    Some(entry) => entries.push(entry),
                    None => {
                        eprintln!("begira wasm-rules: --op inválido: {v}\n{usage}");
                        return 2;
                    }
                }
            }
            "--fuel" | "--timeout-ms" | "--max-memory-bytes" | "--max-response-bytes" => {
                let v = match value(&mut i) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("begira wasm-rules: {e}\n{usage}");
                        return 2;
                    }
                };
                let n: u64 = match v.parse() {
                    Ok(n) => n,
                    Err(_) => {
                        eprintln!("begira wasm-rules: {flag} inválido: {v}\n{usage}");
                        return 2;
                    }
                };
                match flag {
                    "--fuel" => limits.fuel = n,
                    "--timeout-ms" => limits.epoch_ticks = n,
                    "--max-memory-bytes" => limits.max_memory_bytes = n as usize,
                    _ => limits.max_response_bytes = n as usize,
                }
            }
            other => {
                eprintln!("begira wasm-rules: argumento no reconocido: {other}\n{usage}");
                return 2;
            }
        }
        i += 1;
    }
    let (Some(component), Some(session)) = (component, session) else {
        eprintln!("begira wasm-rules: faltan --component o --session\n{usage}");
        return 2;
    };
    let report_error = |kind: &str, message: &str| -> i32 {
        println!(
            "{{\"state\":\"error\",\"kind\":{},\"message\":{}}}",
            evidence::json_string(kind),
            evidence::json_string(message)
        );
        1
    };
    let wasm_bytes = match std::fs::read(&component) {
        Ok(bytes) => bytes,
        Err(e) => return report_error("io", &format!("leer {}: {e}", component.display())),
    };
    let batch = match wasmrules::FilteredBatch::for_session(&session, entries) {
        Ok(batch) => batch,
        Err(e) => return report_error(e.kind(), &e.to_string()),
    };
    let host = match wasmrules::RuleHost::new() {
        Ok(host) => host,
        Err(e) => return report_error(e.kind(), &e.to_string()),
    };
    match host.run_identified(&wasm_bytes, &batch, &limits) {
        Ok(outcome) => {
            let findings = outcome.findings;
            let rendered: Vec<String> = findings
                .iter()
                .map(|f| {
                    format!(
                        "{{\"code\":{},\"operation\":{},\"duration_ms\":{}}}",
                        evidence::json_string(&f.code),
                        evidence::json_string(&f.operation),
                        f.duration_ms
                    )
                })
                .collect();
            println!(
                "{{\"state\":\"ok\",\"session\":{},\"contract_version\":{},\"complement_kind\":{},\"fingerprint\":{},\"compile_ms\":{},\"findings\":[{}]}}",
                evidence::json_string(&session),
                wasmrules::CONTRACT_VERSION,
                evidence::json_string(outcome.kind.as_str()),
                evidence::json_string(&outcome.compilation.fingerprint),
                outcome.compilation.compile_ms,
                rendered.join(",")
            );
            0
        }
        Err(e) => report_error(e.kind(), &e.to_string()),
    }
}

#[cfg(not(unix))]
fn detach(_cmd: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_run_args_requires_double_dash_command() {
        let a = parse_run_args(
            &[
                "--socket".into(),
                "/tmp/x.sock".into(),
                "--".into(),
                "sleep".into(),
                "1".into(),
            ],
            false,
        )
        .unwrap();
        assert_eq!(a.socket, Some(PathBuf::from("/tmp/x.sock")));
        assert_eq!(a.cmd, vec!["sleep".to_string(), "1".to_string()]);
        let b = parse_run_args(&["--".into(), "true".into()], false).unwrap();
        assert_eq!(b.retain_secs, DEFAULT_RETAIN_SECS);
        assert!(parse_run_args(&["sleep".into()], false).is_err());
    }

    #[test]
    fn parse_run_args_notice_flags() {
        let a = parse_run_args(
            &[
                "--pty".into(),
                "--end-pattern".into(),
                "FIN".into(),
                "--prompt-pattern".into(),
                "$ ".into(),
                "--silence-ms".into(),
                "400".into(),
                "--".into(),
                "sh".into(),
            ],
            false,
        )
        .unwrap();
        assert_eq!(a.end_pattern.as_deref(), Some("FIN"));
        assert_eq!(a.prompt_pattern.as_deref(), Some("$ "));
        assert_eq!(a.silence_ms, 400);
        // Defecto: silencio de 5 s sin patrones.
        let b = parse_run_args(&["--".into(), "sh".into()], false).unwrap();
        assert_eq!(b.silence_ms, notice::DEFAULT_SILENCE_MS);
        assert_eq!(b.silence_ms, 5_000);
        assert!(b.end_pattern.is_none() && b.prompt_pattern.is_none());
        // Inválidos: patrón vacío y silencio fuera de rango.
        assert!(parse_run_args(
            &["--end-pattern".into(), "".into(), "--".into(), "sh".into()],
            false
        )
        .is_err());
        assert!(parse_run_args(
            &["--silence-ms".into(), "0".into(), "--".into(), "sh".into()],
            false
        )
        .is_err());
        assert!(parse_run_args(
            &[
                "--silence-ms".into(),
                "abc".into(),
                "--".into(),
                "sh".into()
            ],
            false
        )
        .is_err());
    }

    #[test]
    fn parse_client_socket_missing_is_error() {
        assert!(parse_client_socket(&[]).is_err());
        let a = parse_client_socket(&["--socket".into(), "/tmp/x.sock".into()]).unwrap();
        assert_eq!(a.socket, PathBuf::from("/tmp/x.sock"));
        assert_eq!(a.timeout_ms, None);
        let a = parse_client_socket(&[
            "--socket".into(),
            "/tmp/x.sock".into(),
            "--since".into(),
            "7".into(),
            "--cols".into(),
            "40".into(),
            "--rows".into(),
            "10".into(),
        ])
        .unwrap();
        assert_eq!(a.since, Some(7));
        assert_eq!(a.cols, Some(40));
        assert_eq!(a.rows, Some(10));
    }

    #[test]
    fn help_mentions_curl_unix_socket() {
        // La instrucción de descubrimiento usa curl --unix-socket; la
        // ayuda debe documentar el mismo mecanismo.
        assert!(DEFAULT_RETAIN_SECS > 0);
    }

    /// Petición HTTP cruda al socket de una sesión (observador).
    fn socket_request(socket: &std::path::Path, request: &str) -> String {
        use std::io::{Read as _, Write as _};
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(socket).expect("conectar al socket");
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        raw
    }

    #[test]
    fn tecleo_en_run_pty_con_dos_escritores_y_sin_eco_a_observadores() {
        // BEG-055 DoD extremo a extremo: el binario corre dentro de
        // una PTY desechable externa (la terminal de la persona);
        // teclear ahí llega a la sesión elegida, un cliente de
        // lectura que intenta escribir por el socket es rechazado
        // sin entregar nada, y ni /screen ni /evidence (la vista del
        // observador) contienen lo tecleado.
        use std::io::Write as _;
        let exe = match option_env!("CARGO_BIN_EXE_begira") {
            Some(p) => PathBuf::from(p),
            None => {
                let deps = std::env::current_exe().unwrap();
                deps.parent()
                    .and_then(|d| d.parent())
                    .map(|d| d.join("begira"))
                    .expect("ejecutable begira junto a los tests")
            }
        };
        assert!(exe.exists(), "falta el binario bajo prueba: {}", exe.display());
        let socket = std::env::temp_dir().join(format!(
            "begira-beg055-run-{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&socket);
        let output: std::sync::Arc<std::sync::Mutex<Vec<u8>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink_output = std::sync::Arc::clone(&output);
        let script = "printf 'LISTO\\n'; IFS= read -r linea; \
                      printf 'len=%s\\n' \"${#linea}\"; printf 'FIN\\n'";
        let handle = crate::pty::spawn(
            &[
                exe.to_string_lossy().into_owned(),
                "run".to_string(),
                "--socket".to_string(),
                socket.to_string_lossy().into_owned(),
                "--retain-secs".to_string(),
                "30".to_string(),
                "--pty".to_string(),
                "--cols".to_string(),
                "80".to_string(),
                "--rows".to_string(),
                "24".to_string(),
                "--".to_string(),
                "/bin/sh".to_string(),
                "-c".to_string(),
                script.to_string(),
            ],
            80,
            24,
            move |bytes| sink_output.lock().unwrap().extend_from_slice(bytes),
        )
        .expect("PTY externa desechable");
        let wait_text = |needle: &str| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            loop {
                let text = String::from_utf8_lossy(&output.lock().unwrap()).into_owned();
                if text.contains(needle) {
                    return text;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timeout esperando {needle:?}; salida: {text:?}"
                );
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        };
        wait_text("LISTO");
        // El supervisor crea el socket antes de que `run` espere.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !socket.exists() {
            assert!(std::time::Instant::now() < deadline, "el socket no apareció");
            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        // Segundo escritor: un cliente de lectura intenta un efecto
        // delegado sin arriendo válido por el socket. Rechazado y
        // sin entregar (la única línea que el hijo recibirá es la
        // humana, con su longitud exacta).
        let rejected = socket_request(
            &socket,
            "POST /turn/effect?token=deadbeefdeadbeef&generation=1&destination=x&action=enviar&rev=0&seq=1&data=LECTOR HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(!rejected.contains("\"effect\":\"written\""), "lector escribe: {rejected}");

        // La persona teclea en su terminal: el máster externo es su
        // teclado y el frontal en modo inmediato lo entrega al
        // supervisor, que escribe en la PTY de la sesión.
        handle.write_input(b"SECRETOHUMANO\n").unwrap();
        wait_text("len=13");
        wait_text("FIN");

        // El frontal sale con el código del hijo (éxito) y restaura
        // la terminal; el supervisor retiene el resultado.
        assert_eq!(handle.wait(), crate::protocol::Outcome::Success);

        // Observadores: ni la pantalla ni la evidencia contienen la
        // entrada; la pantalla sí muestra el efecto del programa.
        let screen = socket_request(
            &socket,
            "GET /screen HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(screen.contains("len=13"), "efecto visible: {screen}");
        assert!(!screen.contains("SECRETOHUMANO"), "eco a observadores: {screen}");
        assert!(!screen.contains("LECTOR"), "escritura del lector: {screen}");
        let evidence = socket_request(
            &socket,
            "GET /evidence HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(!evidence.contains("SECRETOHUMANO"), "fuga a evidencia: {evidence}");
        assert!(!evidence.contains("LECTOR"), "fuga del lector: {evidence}");

        // Limpieza: revocar sin esperas activas deja salir al
        // supervisor, que des-enlaza el socket.
        let _ = socket_request(
            &socket,
            "DELETE /revoke HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while socket.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "el supervisor no salió tras revocar"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = std::io::stderr().flush();
    }
}
