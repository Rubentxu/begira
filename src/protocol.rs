//! Protocolo sobre el socket Unix: HTTP/1.1 mínimo y JSON de estado.
//!
//! El servidor solo expone estado y espera (lectura). Nunca serializa
//! argv, stdin ni entorno del comando hijo: el JSON se construye
//! únicamente desde el enum [`Outcome`], sin cadenas de usuario.

use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

/// Resultado terminal de un comando, distinguible en tres casos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Terminó con código 0.
    Success,
    /// Terminó con código distinto de cero.
    ExitCode(i32),
    /// Terminó por una señal.
    Signal(i32),
}

impl Outcome {
    pub fn from_exit_status(status: &ExitStatus) -> Outcome {
        if let Some(code) = status.code() {
            if code == 0 {
                Outcome::Success
            } else {
                Outcome::ExitCode(code)
            }
        } else if let Some(signal) = status.signal() {
            Outcome::Signal(signal)
        } else {
            // Inalcanzable con `wait()` simple (sin WUNTRACED), pero el
            // tipo exige un valor: se codifica como código -1.
            Outcome::ExitCode(-1)
        }
    }

    /// Código con el que el proceso `begira` debe salir para reflejar
    /// el resultado: 0, el código del hijo, o 128+señal (convención shell).
    pub fn process_exit_code(self) -> i32 {
        match self {
            Outcome::Success => 0,
            Outcome::ExitCode(code) => code,
            Outcome::Signal(signal) => 128 + signal,
        }
    }
}

/// Estado observable de la sesión compartida.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Running,
    Finished(Outcome),
}

/// JSON de `/status` y `/wait`. Éxito, código != 0 y señal quedan en
/// campos separados (`outcome` + `code`/`signal`) para que un segundo
/// cliente los distinga sin ambigüedad.
pub fn render_state_json(state: SessionState) -> String {
    match state {
        SessionState::Running => "{\"state\":\"running\"}".to_string(),
        SessionState::Finished(Outcome::Success) => {
            "{\"state\":\"finished\",\"outcome\":\"success\",\"code\":0}".to_string()
        }
        SessionState::Finished(Outcome::ExitCode(code)) => {
            format!("{{\"state\":\"finished\",\"outcome\":\"exit_code\",\"code\":{code}}}")
        }
        SessionState::Finished(Outcome::Signal(signal)) => {
            format!("{{\"state\":\"finished\",\"outcome\":\"signal\",\"signal\":{signal}}}")
        }
    }
}

/// JSON de confirmación de revocación (`DELETE /revoke`).
pub const REVOKED_JSON: &str = "{\"state\":\"revoked\"}";

/// Respuesta HTTP completa para un cuerpo JSON dado.
pub fn render_http_response(status: u16, reason: &str, body: &str) -> Vec<u8> {
    render_http_response_typed(status, reason, body, "application/json")
}

/// Como [`render_http_response`] pero con tipo de contenido dado
/// (la exportación Markdown de hallazgos, BEG-025).
pub fn render_http_response_typed(
    status: u16,
    reason: &str,
    body: &str,
    content_type: &str,
) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\
         \r\n\
         {body}",
        body.len()
    )
    .into_bytes()
}

/// Ruta reconocida por el servidor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Status,
    Wait,
    Revoke,
    /// `POST /mark` congela la ventana de evidencia; `DELETE /mark?id=N`
    /// descarta la marca N (BEG-005); `GET /mark?id=N` devuelve el
    /// detalle congelado de la marca N (solo lectura, BEG-020).
    Mark,
    /// `GET /marks` lista las marcas congeladas (resúmenes).
    Marks,
    /// `GET /evidence` resume la ventana sin congelar nada.
    Evidence,
    /// Vista de la PTY (BEG-002): instantánea o diff desde `?since=N`.
    Screen,
    /// Redimensionar la PTY (BEG-002): única escritura (control del
    /// propietario, mismo socket `0600`); `?cols=N&rows=M`.
    Resize,
    /// Avisos de fin de comando (BEG-003): eventos retenidos desde
    /// un cursor, `?since=N&timeout_ms=T` (sin `timeout_ms`, lote
    /// inmediato). Solo en sesiones PTY.
    Events,
    /// Guía local de un paso cada vez (BEG-004): `GET /guide` evalúa
    /// la condición observable del paso actual contra pantalla y
    /// avisos, y devuelve propuesta, efecto y veredicto. Solo PTY.
    Guide,
    /// `POST /guide/start?journey=N&expected_dir=RUTA` crea la guía
    /// en el supervisor (estado local: sobrevive al agente).
    GuideStart,
    /// `POST /guide/hint`: pista del paso actual, sin avanzar.
    GuideHint,
    /// `POST /guide/pause`: congela la evaluación de la guía.
    GuidePause,
    /// `POST /guide/resume`: reanuda en el mismo paso y reevalúa.
    GuideResume,
    /// `POST /guide/abandon`: abandona la guía (terminal).
    GuideAbandon,
    /// Recorrido UAT con atribución (BEG-008): `GET /uat` evalúa el
    /// paso actual y devuelve el registro; `GET /uat/report`
    /// evalúa y devuelve el informe por canal. Solo PTY.
    Uat,
    /// `POST /uat/start?journey=N&expected_dir=RUTA&channel=operator&evidence=screen,notice&silent=true|false`
    /// crea el caso y el recorrido en el supervisor.
    UatStart,
    /// `POST /uat/help?kind=assisted|delegated`: pide ayuda; en
    /// silencio no se emite pista ni acción alguna.
    UatHelp,
    /// `GET /uat/report`: informe del recorrido (ver [`Route::Uat`]).
    UatReport,
    /// Hallazgos locales (BEG-025): `GET /findings/preview?step=ID`
    /// previsualiza un paso del informe UAT sin contenido libre;
    /// `POST /findings/save?step=ID&fragments=LISTA` guarda solo los
    /// fragmentos elegidos explícitamente. Solo PTY, como `/uat*`.
    FindingPreview,
    /// `POST /findings/save?...` (ver [`Route::FindingPreview`]).
    FindingSave,
    /// `GET /findings`: lista los hallazgos guardados (resúmenes,
    /// nunca contenido). No exige PTY: sobrevive al reinicio.
    Findings,
    /// `GET /findings/item?id=ID` recupera un hallazgo;
    /// `DELETE /findings/item?id=ID` lo borra sin tocar los demás.
    /// Sin PTY: el almacén local basta.
    FindingItem,
    /// `GET /findings/export?id=ID&format=json|md`: informe local
    /// del hallazgo (JSON o Markdown). Nunca publica nada.
    FindingExport,
    /// BEG-015: declaración de capacidades de un productor externo
    /// (`POST /domain/capabilities?instance=...&acceptance=...`).
    DomainCapabilities,
    /// BEG-015: un hecho de dominio (`POST /domain/facts?...`).
    DomainFacts,
    /// BEG-015: correlación por operación (`GET /domain/operations`,
    /// o una sola con `?instance=...&operation=...`).
    DomainOperations,
    /// Turno de escritura revocable (BEG-022): `GET /turn` consulta
    /// el estado del arriendo sin exponer token ni contenido.
    Turn,
    /// `POST /turn/grant?holder=H&action=A&rev=N&ttl_ms=T` concede el
    /// turno único ligado a (destino, acción, revisión, vencimiento,
    /// generación); un segundo escritor recibe 409 `turn_held`.
    TurnGrant,
    /// `POST /turn/effect?token=&generation=&destination=&action=&rev=&seq=&data=`
    /// revalida el arriendo antes de enviar las teclas (`data`
    /// percent-codificado); el efecto queda incierto hasta reconciliar.
    TurnEffect,
    /// `POST /turn/reconcile?token=&generation=&seq=&verdict=applied|not_applied`
    /// reconcilia un efecto incierto tras observar la pantalla.
    TurnReconcile,
    /// `POST /turn/return?token=&generation=` devuelve el turno.
    TurnReturn,
    /// `POST /turn/revoke?generation=N[&token=]` intervención humana:
    /// cancela lo no enviado y devuelve el turno.
    TurnRevoke,
    /// Proceso observado (BEG-028/BEG-120): `GET /process`
    /// devuelve el estado básico de la sesión más la instancia
    /// del hijo `(pid, generación, ámbito, uid, cwd, exe)`, su
    /// veredicto (viva/terminada/PID reutilizado) y la presión
    /// PSI de su grupo cgroup v2, degradando por campo cuando
    /// algo no es legible.
    Process,
    /// BEG-029: ingesta OTLP/JSON (`POST /v1/traces`, cuerpo JSON)
    /// y listado de trazas (`GET /v1/traces`).
    Traces,
    /// BEG-029: explicación de una traza
    /// (`GET /v1/traces/explain?trace_id=...`).
    TraceExplain,
    /// BEG-030: estado del adaptador OBI
    /// (`GET /v1/obi/status`): declarado o no, productor separado
    /// detectado por evidencia, contadores y explicación del
    /// límite. Solo lectura; su ausencia nunca bloquea la sesión.
    ObiStatus,
    /// BEG-122: salud y errores de la aplicación activa
    /// (`GET /v1/health`): proyección explicativa sobre la
    /// situación (BEG-121) que unifica proceso/PSI (BEG-028),
    /// presión de cola (BEG-031), trazas saneadas (BEG-029) y
    /// contexto OBI opcional (BEG-030), con ausencia de
    /// productor explícita y sin contenido de red ni secretos.
    Health,
    /// BEG-124: cápsula de situación para agentes
    /// (`GET /v1/capsule`): proyección etiquetada (hechos,
    /// hipótesis, desconocidos) de la salud y la situación
    /// sobre la sesión fijada, con resumen paginable y
    /// referencias ampliables. Solo lectura.
    Capsule,
    /// BEG-036: invitación remota de solo lectura, solo sobre el
    /// socket local del propietario. `POST /remote/invite?
    /// recipient=ID&ttl_ms=N` la crea (el token se entrega una vez);
    /// `DELETE /remote/invite?recipient=ID` (o `?token=`) la revoca.
    RemoteInvite,
    /// BEG-036: `GET /remote/invites` lista los destinatarios con
    /// invitación (indicador visible local, sin tokens).
    RemoteInvites,
    /// BEG-036: `POST /remote/validate?recipient=ID&token=`
    /// revalida una invitación presentada por el proxy remoto en
    /// cada petición. Solo socket local: jamás por el transporte.
    RemoteValidate,
    /// BEG-031: resumen local de presión de la sesión acompañada
    /// (`GET /pressure`): espera del origen, evaluación, llamadas
    /// de herramienta y modelo separados, cola acotada y pérdidas
    /// declaradas de cada almacén.
    Pressure,
    /// `POST /pressure/pause?source=pty`: pausa el consumo de la
    /// fuente indicada sin reiniciar la sesión (`pty` es hoy la
    /// única con consumidor cableado; el resto se rechaza
    /// declarado como `source_not_queued`).
    PressurePause,
    /// `POST /pressure/resume?source=pty`: reanuda la fuente; lo
    /// retenido se consume una sola vez.
    PressureResume,
}

/// Cabecera HTTP ya parseada (solo la línea de petición importa).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub target: String,
    /// `?timeout_ms=N` de `/wait`; `None` = esperar sin límite.
    pub timeout_ms: Option<u64>,
}

impl Request {
    pub fn route(&self) -> Option<Route> {
        let path = self.target.split('?').next().unwrap_or("");
        match path {
            "/status" => Some(Route::Status),
            "/wait" => Some(Route::Wait),
            "/revoke" => Some(Route::Revoke),
            "/mark" => Some(Route::Mark),
            "/marks" => Some(Route::Marks),
            "/evidence" => Some(Route::Evidence),
            "/screen" => Some(Route::Screen),
            "/resize" => Some(Route::Resize),
            "/events" => Some(Route::Events),
            "/guide" => Some(Route::Guide),
            "/guide/start" => Some(Route::GuideStart),
            "/guide/hint" => Some(Route::GuideHint),
            "/guide/pause" => Some(Route::GuidePause),
            "/guide/resume" => Some(Route::GuideResume),
            "/guide/abandon" => Some(Route::GuideAbandon),
            "/uat" => Some(Route::Uat),
            "/uat/start" => Some(Route::UatStart),
            "/uat/help" => Some(Route::UatHelp),
            "/uat/report" => Some(Route::UatReport),
            "/findings/preview" => Some(Route::FindingPreview),
            "/findings/save" => Some(Route::FindingSave),
            "/findings" => Some(Route::Findings),
            "/findings/item" => Some(Route::FindingItem),
            "/findings/export" => Some(Route::FindingExport),
            "/domain/capabilities" => Some(Route::DomainCapabilities),
            "/domain/facts" => Some(Route::DomainFacts),
            "/domain/operations" => Some(Route::DomainOperations),
            "/turn" => Some(Route::Turn),
            "/turn/grant" => Some(Route::TurnGrant),
            "/turn/effect" => Some(Route::TurnEffect),
            "/turn/reconcile" => Some(Route::TurnReconcile),
            "/turn/return" => Some(Route::TurnReturn),
            "/turn/revoke" => Some(Route::TurnRevoke),
            "/process" => Some(Route::Process),
            "/v1/traces" => Some(Route::Traces),
            "/v1/traces/explain" => Some(Route::TraceExplain),
            "/v1/obi/status" => Some(Route::ObiStatus),
            "/v1/health" => Some(Route::Health),
            "/v1/capsule" => Some(Route::Capsule),
            "/remote/invite" => Some(Route::RemoteInvite),
            "/remote/invites" => Some(Route::RemoteInvites),
            "/remote/validate" => Some(Route::RemoteValidate),
            "/pressure" => Some(Route::Pressure),
            "/pressure/pause" => Some(Route::PressurePause),
            "/pressure/resume" => Some(Route::PressureResume),
            _ => None,
        }
    }

    pub fn method_allowed(&self) -> bool {
        match self.route() {
            Some(Route::Status) | Some(Route::Wait) | Some(Route::Screen) | Some(Route::Events)
            | Some(Route::Process) => self.method == "GET",
            Some(Route::Revoke) => self.method == "DELETE" || self.method == "POST",
            Some(Route::Mark) => self.method == "POST" || self.method == "DELETE" || self.method == "GET",
            Some(Route::Marks)
            | Some(Route::Evidence)
            | Some(Route::DomainOperations)
            | Some(Route::Guide)
            | Some(Route::RemoteInvites)
            | Some(Route::Uat)
            | Some(Route::UatReport)
            | Some(Route::FindingPreview)
            | Some(Route::Findings)
            | Some(Route::FindingExport)
            | Some(Route::Pressure)
            | Some(Route::Turn) => self.method == "GET",
            Some(Route::FindingItem) => self.method == "GET" || self.method == "DELETE",
            Some(Route::FindingSave) => self.method == "POST",
            Some(Route::RemoteInvite) => self.method == "POST" || self.method == "DELETE",
            Some(Route::RemoteValidate) => self.method == "POST",
            Some(Route::TraceExplain)
            | Some(Route::ObiStatus)
            | Some(Route::Health)
            | Some(Route::Capsule) => self.method == "GET",
            Some(Route::Traces) => self.method == "GET" || self.method == "POST",
            Some(Route::Resize)
            | Some(Route::DomainCapabilities)
            | Some(Route::DomainFacts)
            | Some(Route::GuideStart)
            | Some(Route::GuideHint)
            | Some(Route::GuidePause)
            | Some(Route::GuideResume)
            | Some(Route::GuideAbandon)
            | Some(Route::UatStart)
            | Some(Route::UatHelp)
            | Some(Route::TurnGrant)
            | Some(Route::TurnEffect)
            | Some(Route::TurnReconcile)
            | Some(Route::TurnReturn)
            | Some(Route::TurnRevoke)
            | Some(Route::PressurePause)
            | Some(Route::PressureResume) => self.method == "POST",
            None => false,
        }
    }
}

/// Parsea la cabecera HTTP recibida. Devuelve `None` si la línea de
/// petición no tiene el formato `MÉTODO destino HTTP/x`.
/// `timeout_ms` mal formado se ignora salvo que esté presente y no sea
/// un entero: en ese caso la petición es inválida (el servidor responde 400).
pub fn parse_request_head(head: &str) -> Option<Request> {
    let line = head.lines().next()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let _version = parts.next()?;
    Some(Request {
        method,
        target,
        timeout_ms: None,
    })
}

/// Extrae `id` de la query (marca a descartar en `DELETE /mark?id=N`).
/// Mismo contrato que [`parse_timeout_ms`].
pub fn parse_id_param(target: &str) -> Result<Option<u64>, ()> {
    let Some(query) = target.split_once('?').map(|(_, q)| q) else {
        return Ok(None);
    };
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("id=") {
            return value.parse::<u64>().map(Some).map_err(|_| ());
        }
    }
    Ok(None)
}

/// Extrae `timeout_ms` de la query. `Ok(None)` = sin parámetro,
/// `Ok(Some(n))` = parámetro válido, `Err(())` = presente pero inválido.
pub fn parse_timeout_ms(target: &str) -> Result<Option<u64>, ()> {
    let Some(query) = target.split_once('?').map(|(_, q)| q) else {
        return Ok(None);
    };
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("timeout_ms=") {
            return value.parse::<u64>().map(Some).map_err(|_| ());
        }
    }
    Ok(None)
}

/// `Content-Length` de la cabecera HTTP (solo para enmarcar el
/// cuerpo de `POST /v1/traces`, BEG-029). Las cabeceras nunca se
/// conservan ni se exponen: aquí solo se lee su longitud.
pub fn content_length(head: &str) -> Option<usize> {
    for line in head.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("content-length") {
            return value.trim().parse().ok();
        }
    }
    None
}

/// Valor crudo de un parámetro de query (`clave=valor`), si aparece.
pub fn query_value<'a>(target: &'a str, key: &str) -> Option<&'a str> {
    let query = target.split_once('?').map(|(_, q)| q)?;
    let prefix = format!("{key}=");
    query.split('&').find_map(|pair| pair.strip_prefix(&prefix))
}

/// Extrae `since` (generación base de un diff de pantalla).
/// `Ok(None)` = sin parámetro, `Err(())` = presente pero inválido.
pub fn parse_since(target: &str) -> Result<Option<u64>, ()> {
    match query_value(target, "since") {
        None => Ok(None),
        Some(v) => v.parse::<u64>().map(Some).map_err(|_| ()),
    }
}

/// Extrae `cols` y `rows` de `/resize`: ambos obligatorios, 1..=1000.
pub fn parse_cols_rows(target: &str) -> Result<(u16, u16), ()> {
    fn dim(target: &str, key: &str) -> Result<u16, ()> {
        let v: u32 = query_value(target, key)
            .ok_or(())?
            .parse()
            .map_err(|_| ())?;
        if (1..=1000).contains(&v) {
            Ok(v as u16)
        } else {
            Err(())
        }
    }
    Ok((dim(target, "cols")?, dim(target, "rows")?))
}

/// Estado tal como lo ve un cliente tras leer el cuerpo JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientState {
    Running,
    Finished(Outcome),
    Revoked,
}

/// Interpreta el cuerpo JSON producido por [`render_state_json`] /
/// [`REVOKED_JSON`]. Es un parser mínimo válido solo para este formato
/// fijo (sin cadenas de usuario que escapar).
pub fn parse_client_state(body: &str) -> Option<ClientState> {
    if body.contains("\"state\":\"revoked\"") {
        return Some(ClientState::Revoked);
    }
    if body.contains("\"state\":\"running\"") {
        return Some(ClientState::Running);
    }
    if body.contains("\"outcome\":\"success\"") {
        return Some(ClientState::Finished(Outcome::Success));
    }
    if body.contains("\"outcome\":\"exit_code\"") {
        let code = extract_int(body, "\"code\":")?;
        return Some(ClientState::Finished(Outcome::ExitCode(code)));
    }
    if body.contains("\"outcome\":\"signal\"") {
        let signal = extract_int(body, "\"signal\":")?;
        return Some(ClientState::Finished(Outcome::Signal(signal)));
    }
    None
}

fn extract_int(body: &str, key: &str) -> Option<i32> {
    let start = body.find(key)? + key.len();
    let rest = &body[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    rest[..end].parse::<i32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_running() {
        assert_eq!(
            render_state_json(SessionState::Running),
            "{\"state\":\"running\"}"
        );
    }

    #[test]
    fn render_success() {
        assert_eq!(
            render_state_json(SessionState::Finished(Outcome::Success)),
            "{\"state\":\"finished\",\"outcome\":\"success\",\"code\":0}"
        );
    }

    #[test]
    fn render_exit_code() {
        assert_eq!(
            render_state_json(SessionState::Finished(Outcome::ExitCode(17))),
            "{\"state\":\"finished\",\"outcome\":\"exit_code\",\"code\":17}"
        );
    }

    #[test]
    fn render_signal() {
        assert_eq!(
            render_state_json(SessionState::Finished(Outcome::Signal(15))),
            "{\"state\":\"finished\",\"outcome\":\"signal\",\"signal\":15}"
        );
    }

    #[test]
    fn process_exit_codes() {
        assert_eq!(Outcome::Success.process_exit_code(), 0);
        assert_eq!(Outcome::ExitCode(3).process_exit_code(), 3);
        assert_eq!(Outcome::Signal(15).process_exit_code(), 143);
        assert_eq!(Outcome::Signal(9).process_exit_code(), 137);
    }

    #[test]
    fn parse_request_line() {
        let r = parse_request_head("GET /wait?timeout_ms=250 HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        assert_eq!(r.method, "GET");
        assert_eq!(r.route(), Some(Route::Wait));
        assert!(r.method_allowed());
        let r = parse_request_head("DELETE /revoke HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Revoke));
        assert!(r.method_allowed());
        let r = parse_request_head("POST /status HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Status));
        assert!(!r.method_allowed());
        assert!(parse_request_head("basura").is_none());
    }

    #[test]
    fn mark_routes_and_id_param() {
        let r = parse_request_head("POST /mark HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Mark));
        assert!(r.method_allowed());
        let r = parse_request_head("DELETE /mark?id=3 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Mark));
        assert!(r.method_allowed());
        let r = parse_request_head("GET /mark?id=3 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Mark));
        // BEG-020: GET /mark?id=N es el detalle de solo lectura que
        // consume el servidor MCP; sin `id` el servidor responde 400.
        assert!(r.method_allowed());
        let r = parse_request_head("GET /marks HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Marks));
        assert!(r.method_allowed());
        let r = parse_request_head("GET /evidence HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Evidence));
        assert!(r.method_allowed());
        assert_eq!(parse_id_param("/mark"), Ok(None));
        assert_eq!(parse_id_param("/mark?id=7"), Ok(Some(7)));
        assert_eq!(parse_id_param("/mark?id=abc"), Err(()));
        assert_eq!(parse_id_param("/mark?otro=1"), Ok(None));
    }

    #[test]
    fn timeout_ms_parsing() {
        assert_eq!(parse_timeout_ms("/wait"), Ok(None));
        assert_eq!(parse_timeout_ms("/wait?timeout_ms=0"), Ok(Some(0)));
        assert_eq!(parse_timeout_ms("/wait?timeout_ms=60000"), Ok(Some(60000)));
        assert_eq!(parse_timeout_ms("/wait?otro=1"), Ok(None));
        assert_eq!(parse_timeout_ms("/wait?timeout_ms=abc"), Err(()));
        assert_eq!(parse_timeout_ms("/wait?timeout_ms=-5"), Err(()));
    }

    #[test]
    fn client_state_roundtrip() {
        for state in [
            SessionState::Running,
            SessionState::Finished(Outcome::Success),
            SessionState::Finished(Outcome::ExitCode(42)),
            SessionState::Finished(Outcome::Signal(9)),
        ] {
            let body = render_state_json(state);
            let parsed = parse_client_state(&body).unwrap();
            let expected = match state {
                SessionState::Running => ClientState::Running,
                SessionState::Finished(o) => ClientState::Finished(o),
            };
            assert_eq!(parsed, expected, "body={body}");
        }
        assert_eq!(parse_client_state(REVOKED_JSON), Some(ClientState::Revoked));
        assert_eq!(parse_client_state("{}"), None);
    }

    #[test]
    fn screen_and_resize_routes_and_methods() {
        let r = parse_request_head("GET /screen HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Screen));
        assert!(r.method_allowed());
        let r = parse_request_head("POST /screen HTTP/1.1\r\n\r\n").unwrap();
        assert!(!r.method_allowed());
        let r = parse_request_head("POST /resize?cols=40&rows=10 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Resize));
        assert!(r.method_allowed());
        let r = parse_request_head("GET /resize HTTP/1.1\r\n\r\n").unwrap();
        assert!(!r.method_allowed());
    }

    #[test]
    fn since_and_cols_rows_parsing() {
        assert_eq!(parse_since("/screen"), Ok(None));
        assert_eq!(parse_since("/screen?since=7"), Ok(Some(7)));
        assert_eq!(parse_since("/screen?since=abc"), Err(()));
        assert_eq!(parse_since("/screen?since=-1"), Err(()));
        assert_eq!(parse_cols_rows("/resize?cols=40&rows=10"), Ok((40, 10)));
        assert_eq!(parse_cols_rows("/resize?rows=10&cols=40"), Ok((40, 10)));
        assert!(parse_cols_rows("/resize?cols=40").is_err());
        assert!(parse_cols_rows("/resize?cols=0&rows=10").is_err());
        assert!(parse_cols_rows("/resize?cols=1001&rows=10").is_err());
        assert!(parse_cols_rows("/resize?cols=x&rows=10").is_err());
        assert!(parse_cols_rows("/resize").is_err());
    }

    #[test]
    fn events_route_and_method() {
        let r = parse_request_head("GET /events?since=4&timeout_ms=250 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Events));
        assert!(r.method_allowed());
        // El cursor de eventos reusa `since` (como el diff de pantalla).
        assert_eq!(parse_since(&r.target), Ok(Some(4)));
        assert_eq!(parse_timeout_ms(&r.target), Ok(Some(250)));
        let r = parse_request_head("POST /events HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Events));
        assert!(!r.method_allowed());
    }

    #[test]
    fn guide_routes_and_methods() {
        for (target, route) in [
            ("/guide", Route::Guide),
            (
                "/guide/start?journey=locate-project&expected_dir=/tmp/x",
                Route::GuideStart,
            ),
            ("/guide/hint", Route::GuideHint),
            ("/guide/pause", Route::GuidePause),
            ("/guide/resume", Route::GuideResume),
            ("/guide/abandon", Route::GuideAbandon),
        ] {
            let method = if route == Route::Guide { "GET" } else { "POST" };
            let r = parse_request_head(&format!("{method} {target} HTTP/1.1\r\n\r\n")).unwrap();
            assert_eq!(r.route(), Some(route), "{target}");
            assert!(r.method_allowed(), "{target}");
            let wrong = if method == "GET" { "POST" } else { "GET" };
            let r = parse_request_head(&format!("{wrong} {target} HTTP/1.1\r\n\r\n")).unwrap();
            assert!(!r.method_allowed(), "{wrong} {target}");
        }
        assert_eq!(
            query_value(
                "/guide/start?journey=locate-project&expected_dir=/tmp/x",
                "journey"
            ),
            Some("locate-project")
        );
    }

    #[test]
    fn domain_routes_and_methods() {
        let r = parse_request_head("POST /domain/capabilities HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::DomainCapabilities));
        assert!(r.method_allowed());
        let r = parse_request_head("POST /domain/facts HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::DomainFacts));
        assert!(r.method_allowed());
        let r = parse_request_head("GET /domain/operations HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::DomainOperations));
        assert!(r.method_allowed());
        let r = parse_request_head("GET /domain/facts HTTP/1.1\r\n\r\n").unwrap();
        assert!(!r.method_allowed());
        let r = parse_request_head("POST /domain/operations HTTP/1.1\r\n\r\n").unwrap();
        assert!(!r.method_allowed());
    }

    #[test]
    fn turn_routes_and_methods() {
        for (target, route) in [
            ("/turn", Route::Turn),
            ("/turn/grant", Route::TurnGrant),
            ("/turn/effect", Route::TurnEffect),
            ("/turn/reconcile", Route::TurnReconcile),
            ("/turn/return", Route::TurnReturn),
            ("/turn/revoke", Route::TurnRevoke),
        ] {
            let method = if route == Route::Turn { "GET" } else { "POST" };
            let r = parse_request_head(&format!("{method} {target} HTTP/1.1\r\n\r\n")).unwrap();
            assert_eq!(r.route(), Some(route), "{target}");
            assert!(r.method_allowed(), "{target}");
            let wrong = if method == "GET" { "POST" } else { "GET" };
            let r = parse_request_head(&format!("{wrong} {target} HTTP/1.1\r\n\r\n")).unwrap();
            assert!(!r.method_allowed(), "{wrong} {target}");
        }
    }

    #[test]
    fn process_route_and_method() {
        let r = parse_request_head("GET /process HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Process));
        assert!(r.method_allowed());
        let r = parse_request_head("POST /process HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(r.route(), Some(Route::Process));
        assert!(!r.method_allowed());
    }

    #[test]
    fn findings_routes_and_methods() {
        // BEG-025: preview/save exigen la sesión PTY/UAT; el resto
        // es almacén local y debe funcionar también tras reiniciar
        // sin PTY (lo fija el servidor, aquí solo ruta y método).
        for (method, target, route, allowed) in [
            ("GET", "/findings/preview?step=confirm-folder", Route::FindingPreview, true),
            ("POST", "/findings/preview", Route::FindingPreview, false),
            ("POST", "/findings/save?fragments=hechos", Route::FindingSave, true),
            ("GET", "/findings/save", Route::FindingSave, false),
            ("GET", "/findings", Route::Findings, true),
            ("GET", "/findings/item?id=finding-1-2-3", Route::FindingItem, true),
            ("DELETE", "/findings/item?id=finding-1-2-3", Route::FindingItem, true),
            ("POST", "/findings/item?id=finding-1-2-3", Route::FindingItem, false),
            ("GET", "/findings/export?id=finding-1-2-3&format=md", Route::FindingExport, true),
        ] {
            let r = parse_request_head(&format!("{method} {target} HTTP/1.1\r\n\r\n")).unwrap();
            assert_eq!(r.route(), Some(route), "{method} {target}");
            assert_eq!(r.method_allowed(), allowed, "{method} {target}");
        }
        let resp = String::from_utf8(render_http_response_typed(
            200,
            "OK",
            "# Hallazgo x\n",
            "text/markdown",
        ))
        .unwrap();
        assert!(resp.contains("Content-Type: text/markdown\r\n"), "{resp}");
    }

    #[test]
    fn http_response_has_length_and_close() {
        let body = render_state_json(SessionState::Running);
        let resp = String::from_utf8(render_http_response(200, "OK", &body)).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(resp.contains(&format!("Content-Length: {}\r\n", body.len())));
        assert!(resp.contains("Connection: close\r\n\r\n"));
        assert!(resp.ends_with(&body));
    }
}
