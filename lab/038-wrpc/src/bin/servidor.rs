//! BEG-038 — Servidor wRPC de prueba: el analizador en OTRO proceso.
//!
//! Escucha en un socket Unix de un tmpdir de ensayo (nunca en rutas
//! del servidor Begira real ni habla su protocolo) y sirve el
//! contrato `begira-lab:analyzer@0.1.0`:
//! - `contract-version` declara la versión servida (por defecto 1;
//!   `--version N` permite ensayar la negociación incompatible).
//! - `analyze` reconstruye el lote tipado revalidándolo (tamaño,
//!   vocabulario, escalas, ids), ejecuta la regla de producción
//!   (`clipping::evaluate`, incluida por `#[path]`) y devuelve SOLO
//!   el resumen tipado o un error declarado. Es pura: sin efectos,
//!   sin estado entre invocaciones.
//!
//! Banderas de ensayo:
//! - `--conteo RUTA`: anexa una línea por invocación (`version` /
//!   `analyze`) para que el medidor cuente invocaciones.
//! - `--salir-en-analyze N`: el proceso muere (exit 42) al atender
//!   la invocación N sin responder: corte de conexión a mitad de
//!   lote, determinista.
//!
//! Uso: beg038-servidor --socket /ruta/al.sock [--version 1]
//!        [--conteo /ruta/al.conteo] [--salir-en-analyze N]

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, bail};
use begira_lab_038_wrpc::bindings;
use begira_lab_038_wrpc::bindings_servidor;
use begira_lab_038_wrpc::clipping;
use begira_lab_038_wrpc::{batch_desde_tipado, resumen_a_tipado, ErrorRemoto};
use bindings_servidor::begira_lab::analyzer::types::{AnalyzeError, Batch, Summary};
use tokio::net::UnixListener;
use tokio::spawn;
use wrpc::{Header, Listener};

struct Estado {
    version: u32,
    conteo: Option<PathBuf>,
    invocaciones_analyze: AtomicU64,
    salir_en_analyze: Option<u64>,
}

/// Manejador wRPC (clonable: cada conexión recibe una vista del
/// mismo estado de ensayo; el análisis en sí no guarda estado).
#[derive(Clone)]
struct Analizador {
    estado: Arc<Estado>,
}

impl Analizador {
    fn contar(&self, que: &str) {
        if let Some(ruta) = &self.estado.conteo {
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(ruta) {
                let _ = writeln!(f, "{que}");
            }
        }
    }
}

impl bindings_servidor::exports::begira_lab::analyzer::rules::Handler for Analizador {
    async fn contract_version(&self) -> std::io::Result<u32> {
        self.contar("version");
        Ok(self.estado.version)
    }

    async fn analyze(
        &self,
        batch: Batch,
    ) -> std::io::Result<Result<Summary, AnalyzeError>> {
        let n = self
            .estado
            .invocaciones_analyze
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        self.contar("analyze");
        if self.estado.salir_en_analyze == Some(n) {
            // Corte determinista a mitad de lote: el proceso muere
            // con la invocación en curso, sin respuesta. El cliente
            // debe ver un error de transporte, nunca un resumen.
            eprintln!("beg038-servidor: corte simulado en analyze #{n}");
            std::process::exit(42);
        }
        // Revalidación completa del lote tipado (tamaño acotado por
        // `clipping::MAX_ENTRIES`, vocabulario cerrado, ids): un
        // cliente hostil no cuela datos que el contrato local
        // rechazaría por el cable.
        let lote = match batch_desde_tipado(&batch) {
            Ok(lote) => lote,
            // `batch_desde_tipado` clasifica con el enum del cliente;
            // aquí se traduce al enum del servidor (mismo WIT).
            Err(ErrorRemoto::Servidor(
                bindings::begira_lab::analyzer::types::AnalyzeError::TooLarge,
            )) => return Ok(Err(AnalyzeError::TooLarge)),
            Err(_) => return Ok(Err(AnalyzeError::InvalidBatch)),
        };
        let resumen = clipping::evaluate(&lote);
        Ok(Ok(resumen_a_tipado(&resumen)))
    }
}

fn argumento(args: &[String], nombre: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == nombre)
        .map(|w| w[1].clone())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let socket = argumento(&args, "--socket").context("falta --socket <ruta>")?;
    let version: u32 = argumento(&args, "--version")
        .map(|v| v.parse())
        .transpose()
        .context("--version no numérica")?
        .unwrap_or(1);
    let salir_en_analyze: Option<u64> = argumento(&args, "--salir-en-analyze")
        .map(|v| v.parse())
        .transpose()
        .context("--salir-en-analyze no numérico")?;

    let socket_path = Path::new(&socket);
    if socket_path.exists() {
        std::fs::remove_file(socket_path).context("retirar socket previo")?;
    }
    let listener = UnixListener::bind(socket_path).with_context(|| format!("bind {socket}"))?;

    let analizador = Analizador {
        estado: Arc::new(Estado {
            version,
            conteo: argumento(&args, "--conteo").map(PathBuf::from),
            invocaciones_analyze: AtomicU64::new(0),
            salir_en_analyze,
        }),
    };

    eprintln!("beg038-servidor: escuchando en {socket} (versión {version})");
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(conn) => conn,
            Err(err) => {
                eprintln!("beg038-servidor: accept falló: {err}");
                continue;
            }
        };
        let analizador = analizador.clone();
        spawn(async move {
            let (rx, tx) = stream.into_split();
            if let Err(err) = servir(analizador, tx, rx).await {
                eprintln!("beg038-servidor: conexión terminada: {err}");
            }
        });
    }
}

/// Bucle por conexión: patrón `Listener::accept` + `handle` de los
/// ejemplos oficiales para esta versión (`Exports`/`serve` son de
/// una revisión posterior del framework, no de la 0.19.0-rc.3).
async fn servir(
    analizador: Analizador,
    tx: tokio::net::unix::OwnedWriteHalf,
    rx: tokio::net::unix::OwnedReadHalf,
) -> anyhow::Result<()> {
    let mut lis = Listener::new(tx, rx);
    while let Some((Header { instance, name }, srv)) = lis.accept().await? {
        let Ok(fut) = bindings_servidor::handle(&analizador, &instance, &name, srv) else {
            bail!("`{instance}#{name}` no exportado");
        };
        fut.await?;
    }
    Ok(())
}
