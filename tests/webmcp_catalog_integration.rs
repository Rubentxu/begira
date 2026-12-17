//! Integración BEG-010 (anfitrión): el catálogo WebMCP por
//! capacidades a través de `begira tab-host` real por stdio.
//!
//! Cubre: instantánea sin concesión rechazada; registro declarativo
//! (con formulario) e imperativo con identidad/generación en
//! `status.webmcp`; sustitución por el mismo nombre que invalida la
//! identidad anterior; retirada total; efectos no declarados o
//! contradictorios rechazados sin cruzar; origen de herramienta
//! ajeno a la concesión rechazado; revocar invalida el catálogo.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const GRANT: &str = "{\"type\":\"grant\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"pathname\":\"/work\",\"capabilities\":[\"route\",\"focus\",\"control\"],\"gesture\":true}";
const DECL_TOOL: &str = "{\"name\":\"buscar\",\"kind\":\"declarative\",\"origin\":\"https://app.example\",\"frame\":\"principal\",\"description\":\"Busca\",\"params\":[\"q\"],\"effects\":[],\"effectsStatus\":\"unknown\",\"formId\":\"busqueda\",\"formName\":\"\",\"formLinked\":true}";
const IMP_TOOL: &str = "{\"name\":\"saludar\",\"kind\":\"imperative\",\"origin\":\"https://app.example\",\"frame\":\"principal\",\"description\":\"Saluda\",\"params\":[\"nombre\"],\"effects\":[\"read\"],\"effectsStatus\":\"declared\",\"formId\":\"\",\"formName\":\"\",\"formLinked\":false}";

fn snap(tools_json: &str) -> String {
    format!(
        "{{\"type\":\"change\",\"tabId\":7,\"origin\":\"https://app.example\",\"documentId\":\"doc-1\",\"event\":{{\"kind\":\"webmcp\",\"supported\":true,\"surface\":\"document.modelContext\",\"enumerable\":true,\"tools\":[{tools_json}]}}}}"
    )
}

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_begira"))
}

struct Host {
    child: Child,
    stdin: ChildStdin,
    replies: Receiver<String>,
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
        let mut child = Command::new(bin())
            .arg("tab-host")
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
        }
    }

    fn send(&mut self, json: &str) -> String {
        let bytes = json.as_bytes();
        self.stdin
            .write_all(&(bytes.len() as u32).to_le_bytes())
            .expect("write len");
        self.stdin.write_all(bytes).expect("write payload");
        self.stdin.flush().expect("flush");
        self.replies
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|_| panic!("sin respuesta del anfitrión a: {json}"))
    }

    fn finish(mut self) -> i32 {
        drop(self.stdin);
        let status = self.child.wait().expect("wait host");
        status.code().unwrap_or(-1)
    }
}

#[test]
fn webmcp_catalog_lifecycle_over_stdio() {
    let mut host = Host::spawn();

    // Sin concesión, descubrir no cataloga nada.
    let reply = host.send(&snap(DECL_TOOL));
    assert!(reply.contains("no-active-grant"), "sin-concesion={reply}");

    let reply = host.send(GRANT);
    assert!(reply.contains("\"granted\""), "grant={reply}");

    // Registro declarativo + imperativo.
    let reply = host.send(&snap(&format!("{DECL_TOOL},{IMP_TOOL}")));
    assert!(reply.contains("\"accepted\""), "snap={reply}");
    let status = host.send("{\"type\":\"status\"}");
    assert!(status.contains("\"webmcp\":{\"supported\":true"), "status={status}");
    assert!(status.contains("\"name\":\"buscar\""), "status={status}");
    assert!(status.contains("\"kind\":\"declarative\""), "status={status}");
    assert!(status.contains("\"formId\":\"busqueda\""), "status={status}");
    assert!(status.contains("\"frame\":\"principal\""), "status={status}");
    assert!(status.contains("\"effectsStatus\":\"unknown\""), "status={status}");
    assert!(status.contains("\"name\":\"saludar\""), "status={status}");
    assert!(status.contains("\"effectsStatus\":\"declared\""), "status={status}");
    assert!(status.contains("\"generation\":1"), "status={status}");
    assert!(status.contains("\"invalidReason\":null"), "status={status}");

    // Sustitución por el mismo nombre: generación 2, tumba «sustituida».
    let replaced = IMP_TOOL.replace("Saluda", "Saluda SUSTITUIDA");
    let reply = host.send(&snap(&replaced));
    assert!(reply.contains("\"accepted\""), "replace={reply}");
    let status = host.send("{\"type\":\"status\"}");
    assert!(status.contains("\"generation\":2"), "status={status}");
    assert!(status.contains("\"invalidReason\":\"sustituida\""), "status={status}");
    // La otra herramienta quedó retirada al no reaparecer.
    assert!(status.contains("\"invalidReason\":\"retirada\""), "status={status}");

    // Retirada total.
    let reply = host.send(&snap(""));
    assert!(reply.contains("\"accepted\""), "withdraw={reply}");
    let status = host.send("{\"type\":\"status\"}");
    assert!(status.contains("\"active\":[]"), "status={status}");
    assert_eq!(status.matches("\"invalidReason\":\"retirada\"").count(), 2, "status={status}");

    // Efectos contradictorios: desconocido afirmando «read» ⇒ rechazo.
    let evil = IMP_TOOL.replace("\"effectsStatus\":\"declared\"", "\"effectsStatus\":\"unknown\"");
    let reply = host.send(&snap(&evil));
    assert!(reply.contains("webmcp-invalid-tool"), "evil={reply}");
    // Declarado sin efectos ⇒ rechazo.
    let evil2 = IMP_TOOL.replace("\"effects\":[\"read\"]", "\"effects\":[]");
    let reply = host.send(&snap(&evil2));
    assert!(reply.contains("webmcp-invalid-tool"), "evil2={reply}");
    // Herramienta de otro origen que la concesión ⇒ rechazo.
    let evil3 = IMP_TOOL.replace("app.example", "evil.example");
    let reply = host.send(&snap(&evil3));
    assert!(reply.contains("webmcp-origin-mismatch"), "evil3={reply}");
    // Clave ejecutable extra jamás cruza.
    let evil4 = IMP_TOOL.replace("\"formLinked\":false}", "\"formLinked\":false,\"execute\":\"x\"}");
    let reply = host.send(&snap(&evil4));
    assert!(reply.contains("webmcp-invalid-tool"), "evil4={reply}");

    // Nueva instantánea válida y revocación: el catálogo se invalida.
    let reply = host.send(&snap(IMP_TOOL));
    assert!(reply.contains("\"accepted\""), "re-register={reply}");
    let reply = host.send("{\"type\":\"revoke\",\"tabId\":7,\"reason\":\"user\"}");
    assert!(reply.contains("\"revoked\""), "revoke={reply}");
    let status = host.send("{\"type\":\"status\"}");
    assert!(status.contains("\"sharing\":false"), "status={status}");
    assert!(status.contains("\"supported\":false"), "status={status}");
    assert!(status.contains("\"invalidReason\":\"revocado\""), "status={status}");

    assert_eq!(host.finish(), 0, "EOF limpio debe salir 0");
}
