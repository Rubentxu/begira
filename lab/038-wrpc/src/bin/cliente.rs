//! BEG-038 — Consumidor externo de prueba (proceso independiente).
//!
//! Lee un lote en el cable TSV compartido con el motor local
//! (`src/clipping.rs`), lo parsea con el MISMO parser local, negocia
//! la versión con el servidor wRPC por socket Unix y, solo si la
//! versión servida es la esperada, invoca `analyze` y escribe el
//! resumen TSV canónico por stdout (el de `render_tsv` local).
//!
//! Códigos de salida: 0 ok (resumen por stdout); 2 versión
//! incompatible; 3 error declarado del servidor o lote inválido;
//! 4 transporte. En error, stdout queda vacío: nunca un resumen a
//! medias presentado como éxito.
//!
//! Uso: beg038-cliente --socket /ruta/al.sock --lote lote.tsv
//!        [--esperar-version 1]

use std::path::Path;
use std::process::ExitCode;

use begira_lab_038_wrpc::clipping;
use begira_lab_038_wrpc::{batch_a_tipado, ClienteRemoto, ErrorRemoto, VERSION_ESPERADA};

fn argumento(args: &[String], nombre: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == nombre)
        .map(|w| w[1].clone())
}

#[tokio::main]
async fn main() -> ExitCode {
    match ejecutar().await {
        Ok(resumen) => {
            print!("{resumen}");
            ExitCode::SUCCESS
        }
        Err((codigo, mensaje)) => {
            eprintln!("{mensaje}");
            ExitCode::from(codigo)
        }
    }
}

async fn ejecutar() -> Result<String, (u8, String)> {
    let args: Vec<String> = std::env::args().collect();
    let socket = argumento(&args, "--socket")
        .ok_or((2, "error_uso: falta --socket <ruta>".to_string()))?;
    let lote_ruta = argumento(&args, "--lote")
        .ok_or((2, "error_uso: falta --lote <ruta.tsv>".to_string()))?;
    let version_esperada: u32 = argumento(&args, "--esperar-version")
        .map(|v| v.parse())
        .transpose()
        .map_err(|_| (2, "error_uso: --esperar-version no numérica".to_string()))?
        .unwrap_or(VERSION_ESPERADA);

    let cable = std::fs::read_to_string(&lote_ruta)
        .map_err(|e| (2, format!("error_uso: leer lote {lote_ruta}: {e}")))?;
    // El consumidor externo parsea con el mismo parser que el motor
    // local: un lote que el contrato local rechaza ni se envía.
    let lote = clipping::parse_wire(&cable)
        .map_err(|e| (3, format!("error_lote_invalido: {e}")))?;

    let mut cliente =
        ClienteRemoto::conectar(Path::new(&socket), version_esperada)
            .await
            .map_err(|e| match e {
                ErrorRemoto::VersionIncompatible { .. } => {
                    (2, format!("error_version_incompatible: {e}"))
                }
                ErrorRemoto::Transporte(_) => (4, format!("error_transporte: {e}")),
                otra => (3, format!("error_servidor: {otra}")),
            })?;

    cliente
        .analizar_tipado(&batch_a_tipado(&lote))
        .await
        .map_err(|e| match e {
            ErrorRemoto::Transporte(_) => (4, format!("error_transporte: {e}")),
            ErrorRemoto::Servidor(_) => (3, format!("error_servidor: {e}")),
            otra => (3, format!("error: {otra}")),
        })
}
