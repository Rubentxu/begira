//! Integración BEG-007 (anfitrión): proceso `begira tab-host` real
//! por stdio con Native Messaging (prefijo LE 4 bytes + JSON).
//!
//! Cubre los casos adversos del límite de permisos a nivel de host:
//! sin gesto no hay concesión, otra pestaña / otro origen / otro
//! documento no heredan, un iframe (frameId) se rechaza, ningún valor
//! de formulario ni cuerpo de red cruza (clave extra ⇒ rechazo y el
//! secreto jamás aparece en una respuesta), revocar detiene la
//! aceptación y un proceso nuevo (reconexión) vuelve a conceder solo
//! con gesto.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const SECRET: &str = "SECRET_FORM_VALUE_XYZ";
const GRANT: &str = "{\"type\":\"grant\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"pathname\":\"/work\",\"capabilities\":[\"route\",\"focus\",\"control\"],\"gesture\":true}";
const CHANGE_ROUTE: &str = "{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{\"kind\":\"route\",\"pathname\":\"/next\",\"queryKeys\":[\"id\"]}}";

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

struct Host {
    child: Child,
    stdin: ChildStdin,
    replies: Receiver<String>,
    all_replies: Vec<String>,
}

fn read_frame_from<R: Read>(reader: &mut R) -> Option<String> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header).ok()?;
    let len = u32::from_le_bytes(header) as usize;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

impl Host {
    fn spawn() -> Host {
        Host::spawn_with_args(&["tab-host"])
    }

    fn spawn_with_args(args: &[&str]) -> Host {
        let mut child = Command::new(bin())
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn begira tab-host");
        let stdin = child.stdin.take().expect("stdin");
        let mut stdout = child.stdout.take().expect("stdout");
        let (tx, rx) = channel();
        std::thread::spawn(move || loop {
            match read_frame_from(&mut stdout) {
                Some(frame) => {
                    if tx.send(frame).is_err() {
                        break;
                    }
                }
                None => break,
            }
        });
        Host {
            child,
            stdin,
            replies: rx,
            all_replies: Vec::new(),
        }
    }

    fn send(&mut self, json: &str) -> String {
        let bytes = json.as_bytes();
        self.stdin
            .write_all(&(bytes.len() as u32).to_le_bytes())
            .expect("write len");
        self.stdin.write_all(bytes).expect("write payload");
        self.stdin.flush().expect("flush");
        let reply = self
            .replies
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|_| panic!("sin respuesta del anfitrión a: {json}"));
        self.all_replies.push(reply.clone());
        reply
    }

    fn finish(mut self) -> i32 {
        // Cerrar stdin: EOF en borde de frame ⇒ salida limpia (0).
        drop(self.stdin);
        let status = self.child.wait().expect("wait host");
        status.code().unwrap_or(-1)
    }
}

#[test]
fn tab_host_stdio_adverse_cases_and_reconnect() {
    let mut host = Host::spawn();

    // Sin concesión: status dice que no comparte y un cambio se rechaza.
    let reply = host.send("{\"type\":\"status\"}");
    assert!(reply.contains("\"sharing\":false"), "status={reply}");
    let reply = host.send(CHANGE_ROUTE);
    assert!(reply.contains("no-active-grant"), "change={reply}");

    // Sin gesto explícito no hay concesión.
    let no_gesture = GRANT.replace("\"gesture\":true", "\"gesture\":false");
    let reply = host.send(&no_gesture);
    assert!(reply.contains("gesture-required"), "grant={reply}");

    // Con gesto: concedido.
    let reply = host.send(GRANT);
    assert!(reply.contains("\"granted\""), "grant={reply}");

    // Segunda concesión simultánea (exclusividad): rechazada.
    let reply = host.send(&GRANT.replace("\"tabId\":7", "\"tabId\":8"));
    assert!(reply.contains("already-sharing"), "grant2={reply}");

    // Cambio válido de ruta: aceptado, seq 1.
    let reply = host.send(CHANGE_ROUTE);
    assert!(
        reply.contains("\"accepted\"") && reply.contains("\"seq\":1"),
        "change={reply}"
    );

    // Otra pestaña no hereda.
    let reply = host.send(&CHANGE_ROUTE.replace("\"tabId\":7", "\"tabId\":9"));
    assert!(reply.contains("binding-mismatch"), "other-tab={reply}");

    // Otro origen no hereda.
    let reply = host.send(&CHANGE_ROUTE.replace("app.example", "evil.example"));
    assert!(reply.contains("binding-mismatch"), "other-origin={reply}");

    // Otro documento (tras navegar) no hereda: referencias viejas muertas.
    let reply = host.send(&CHANGE_ROUTE.replace("doc-1", "doc-2"));
    assert!(reply.contains("binding-mismatch"), "other-doc={reply}");

    // Valor de formulario: clave extra ⇒ rechazo; el secreto no cruza.
    let with_value = format!(
        "{{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{{\"kind\":\"control\",\"phase\":\"focus\",\"tag\":\"INPUT\",\"role\":\"\",\"value\":\"{SECRET}\"}}}}"
    );
    let reply = host.send(&with_value);
    assert!(reply.contains("unexpected-event-keys"), "value={reply}");

    // Cuerpo de red: clave extra ⇒ rechazo.
    let with_body = format!(
        "{{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{{\"kind\":\"route\",\"pathname\":\"/x\",\"queryKeys\":[],\"body\":\"{SECRET}\"}}}}"
    );
    let reply = host.send(&with_body);
    assert!(reply.contains("unexpected-event-keys"), "body={reply}");

    // Iframe no autorizado: frameId en el mensaje ⇒ rechazo.
    let iframe = CHANGE_ROUTE.replace("\"event\"", "\"frameId\":2,\"event\"");
    let reply = host.send(&iframe);
    assert!(reply.contains("unexpected-keys"), "iframe={reply}");

    // Revocar desde otra pestaña no detiene la sesión activa.
    let reply = host.send("{\"type\":\"revoke\",\"tabId\":99,\"reason\":\"user\"}");
    assert!(reply.contains("\"revoked\""), "revoke-other={reply}");
    let reply = host.send("{\"type\":\"status\"}");
    assert!(reply.contains("\"sharing\":true"), "status-after={reply}");
    // Solo 1 aceptado hasta aquí; los rechazos adversos se cuentan.
    assert!(reply.contains("\"accepted\":1"), "status-after={reply}");

    // Ningún secreto apareció en ninguna respuesta.
    for r in &host.all_replies {
        assert!(!r.contains(SECRET), "el secreto cruzó al host: {r}");
    }

    // Revocar (con gesto de parada) detiene la aceptación al instante.
    let reply = host.send("{\"type\":\"revoke\",\"tabId\":7,\"reason\":\"user\"}");
    assert!(reply.contains("\"revoked\""), "revoke={reply}");
    let reply = host.send(CHANGE_ROUTE);
    assert!(reply.contains("no-active-grant"), "after-revoke={reply}");

    assert_eq!(host.finish(), 0, "EOF limpio debe salir 0");

    // Reconexión: un proceso nuevo no recuerda nada; sin gesto no
    // concede, con gesto concede de nuevo.
    let mut host2 = Host::spawn();
    let reply = host2.send(&no_gesture);
    assert!(
        reply.contains("gesture-required"),
        "reconnect-no-gesture={reply}"
    );
    let reply = host2.send(GRANT);
    assert!(reply.contains("\"granted\""), "reconnect-grant={reply}");
    let reply = host2.send(CHANGE_ROUTE);
    assert!(reply.contains("\"accepted\""), "reconnect-change={reply}");
    assert_eq!(host2.finish(), 0);
}

/// BEG-043: el manifiesto Native Messaging apunta al binario sin
/// subcomando y Chromium pasa el origen de la extensión como primer
/// argumento. Esa invocación (stdin por tubería) debe servir el
/// anfitrión, igual que `begira tab-host` a mano; sin tubería, el
/// binario sin argumentos sigue mostrando el uso (cubierto por la
/// guarda `is_terminal`, no ejercitable aquí sin tty).
#[test]
fn native_messaging_invocation_serves_tab_host() {
    // Como lo lanza Chromium: argv[1] = origen de la extensión.
    let mut host = Host::spawn_with_args(&["chrome-extension://cgdpfloakfnaeaceloaplmimjhlpmndk/"]);
    let reply = host.send("{\"type\":\"status\"}");
    assert!(reply.contains("\"sharing\":false"), "status={reply}");
    let reply = host.send(GRANT);
    assert!(reply.contains("\"granted\""), "grant={reply}");
    let reply = host.send(CHANGE_ROUTE);
    assert!(reply.contains("\"accepted\""), "change={reply}");
    assert_eq!(host.finish(), 0);

    // Sin argumento (otro lanzador NM): stdin por tubería basta.
    let mut host2 = Host::spawn_with_args(&[]);
    let reply = host2.send("{\"type\":\"status\"}");
    assert!(reply.contains("\"sharing\":false"), "status2={reply}");
    assert_eq!(host2.finish(), 0);
}
