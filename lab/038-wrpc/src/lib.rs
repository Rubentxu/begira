//! BEG-038 — Librería compartida del ensayo wRPC (laboratorio).
//!
//! Contiene las tres piezas que comparten servidor, cliente y
//! medidor, sin duplicar la regla:
//! - La regla de recorte de producción, incluida por `#[path]` desde
//!   `src/clipping.rs` (misma técnica que el invitado WASM de
//!   BEG-034): el servidor ejecuta ESTE código, no una reescritura.
//! - Los bindings wRPC generados desde `wit/analyzer.wit`.
//! - Las conversiones tipado WIT <-> structs locales y el cliente
//!   UDS con negociación de versión previa a `analyze`.
//!
//! Nada de esto lo enlaza el crate `begira` de producción: este
//! paquete es un ensayo aislado en `lab/` (ver INFORME.md).

/// La regla compartida de Begira (BEG-034), por `#[path]` como el
/// invitado WASM de `rules/clipping-guest`.
#[path = "../../../src/clipping.rs"]
pub mod clipping;

/// Bindings del mundo `client` (funciones de invocación): los usa
/// `ClienteRemoto`. La macro exige elegir mundo cuando el WIT
/// declara varios (`client` y `server`), de ahí dos módulos.
pub mod bindings {
    wrpc::generate!({
        world: "client",
        with: {
            "begira-lab:analyzer/types@0.1.0": generate,
            "begira-lab:analyzer/rules@0.1.0": generate,
        }
    });
}

/// Bindings del mundo `server` (trait exportado + `Exports`): los
/// usa el binario servidor. Sus tipos son distintos de los del
/// cliente aunque espejan el mismo WIT; las conversiones de este
/// módulo hacen de puente explícito entre ambos.
pub mod bindings_servidor {
    wrpc::generate!({
        world: "server",
        with: {
            "begira-lab:analyzer/types@0.1.0": generate,
            "begira-lab:analyzer/rules@0.1.0": generate,
        }
    });
}

use std::path::Path;

use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::UnixStream;

use clipping::{Batch, Entry, Measurement, Summary, Unit};

/// Versión de contrato que este cliente exige al servidor (= paquete
/// `@0.1.0` del WIT); espejo de `clipping::CONTRACT_VERSION`.
pub const VERSION_ESPERADA: u32 = 1;

fn unidad_desde_str(texto: &str) -> Option<Unit> {
    // Espejo del `parse` privado de `src/clipping.rs` (vocabulario
    // cerrado px/pt/mm/cm/in): otra cosa es lote inválido.
    match texto {
        "px" => Some(Unit::Px),
        "pt" => Some(Unit::Pt),
        "mm" => Some(Unit::Mm),
        "cm" => Some(Unit::Cm),
        "in" => Some(Unit::In),
        _ => None,
    }
}

fn id_valido(valor: &str) -> bool {
    // Espejo del `valid_id` privado de `src/clipping.rs`.
    !valor.is_empty()
        && valor.chars().count() <= 64
        && valor
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

fn medida_a_tipado(medida: &Measurement) -> bindings::begira_lab::analyzer::types::Measurement {
    bindings::begira_lab::analyzer::types::Measurement {
        width_milli: medida.width_milli,
        units: medida.units.as_str().to_string(),
        scale_permille: medida.scale_permille,
    }
}

/// Convierte un `Batch` local al lote tipado del contrato WIT.
pub fn batch_a_tipado(
    lote: &Batch,
) -> bindings::begira_lab::analyzer::types::Batch {
    bindings::begira_lab::analyzer::types::Batch {
        evidence_id: lote.evidence_id.clone(),
        declared_complete: lote.declared_complete,
        entries: lote
            .entries
            .iter()
            .map(|e| bindings::begira_lab::analyzer::types::Entry {
                seq: e.seq,
                object_id: e.object_id.clone(),
                measured: e.measured.as_ref().map(medida_a_tipado),
                available: e.available.as_ref().map(medida_a_tipado),
            })
            .collect(),
    }
}

fn medida_desde_tipado(
    medida: &bindings_servidor::begira_lab::analyzer::types::Measurement,
) -> Result<Measurement, ErrorRemoto> {
    let units = unidad_desde_str(&medida.units).ok_or(ErrorRemoto::LoteInvalido(format!(
        "unidad fuera del vocabulario: {:?}",
        medida.units
    )))?;
    if medida.scale_permille == 0 {
        return Err(ErrorRemoto::LoteInvalido("escala cero".to_string()));
    }
    Ok(Measurement {
        width_milli: medida.width_milli,
        units,
        scale_permille: medida.scale_permille,
    })
}

/// Convierte el lote tipado recibido por wRPC al `Batch` local,
/// revalidando TODO lo que el parser del cable valida en local
/// (tamaño, vocabulario, escalas, ids): el servidor no confía en el
/// cliente aunque ambos sean código propio de este ensayo.
pub fn batch_desde_tipado(
    lote: &bindings_servidor::begira_lab::analyzer::types::Batch,
) -> Result<Batch, ErrorRemoto> {
    if lote.entries.len() > clipping::MAX_ENTRIES {
        return Err(ErrorRemoto::Servidor(
            bindings::begira_lab::analyzer::types::AnalyzeError::TooLarge,
        ));
    }
    if !id_valido(&lote.evidence_id) {
        return Err(ErrorRemoto::LoteInvalido(format!(
            "evidence_id no permitido: {:?}",
            lote.evidence_id
        )));
    }
    let mut entries = Vec::with_capacity(lote.entries.len());
    for e in &lote.entries {
        if !id_valido(&e.object_id) {
            return Err(ErrorRemoto::LoteInvalido(format!(
                "object_id no permitido: {:?}",
                e.object_id
            )));
        }
        let measured = match &e.measured {
            Some(m) => Some(medida_desde_tipado(m)?),
            None => None,
        };
        let available = match &e.available {
            Some(m) => Some(medida_desde_tipado(m)?),
            None => None,
        };
        entries.push(Entry {
            seq: e.seq,
            object_id: e.object_id.clone(),
            measured,
            available,
        });
    }
    Ok(Batch {
        evidence_id: lote.evidence_id.clone(),
        declared_complete: lote.declared_complete,
        entries,
    })
}

/// Convierte el `Summary` local al resumen tipado del contrato WIT.
pub fn resumen_a_tipado(
    resumen: &Summary,
) -> bindings_servidor::begira_lab::analyzer::types::Summary {
    use bindings_servidor::begira_lab::analyzer::types::{
        Reason, Summary as Tipado, Verdict, VerdictKind,
    };
    Tipado {
        rule_revision: resumen.rule_revision.to_string(),
        contract_version: u32::try_from(resumen.contract_version).unwrap_or(u32::MAX),
        evidence_id: resumen.evidence_id.clone(),
        verdicts: resumen
            .verdicts
            .iter()
            .map(|v| Verdict {
                object_id: v.object_id.clone(),
                kind: match v.kind {
                    clipping::VerdictKind::RecorteConfirmado => VerdictKind::RecorteConfirmado,
                    clipping::VerdictKind::SinRecorte => VerdictKind::SinRecorte,
                    clipping::VerdictKind::NoAfirmable => VerdictKind::NoAfirmable,
                },
                units: v.units.map(|u| u.as_str().to_string()),
                reason: v.reason.map(|r| match r {
                    clipping::Reason::FaltaFuente => Reason::FaltaFuente,
                    clipping::Reason::EscalaDistinta => Reason::EscalaDistinta,
                    clipping::Reason::HuecoRelevante => Reason::HuecoRelevante,
                }),
            })
            .collect(),
        confirmed: u32::try_from(resumen.confirmed).unwrap_or(u32::MAX),
        sin_recorte: u32::try_from(resumen.sin_recorte).unwrap_or(u32::MAX),
        no_afirmable: u32::try_from(resumen.no_afirmable).unwrap_or(u32::MAX),
    }
}

/// Convierte el resumen tipado de vuelta al `Summary` local para
/// poder renderizarlo con la MISMA `render_tsv` de producción: la
/// equivalencia se demuestra comparando esa cadena byte a byte.
/// Un resumen que no declara la revisión/versión conocidas se
/// rechaza como desconocido, nunca se renderiza a ciegas.
pub fn resumen_desde_tipado(
    resumen: &bindings::begira_lab::analyzer::types::Summary,
) -> Result<Summary, ErrorRemoto> {
    use bindings::begira_lab::analyzer::types::{Reason, VerdictKind};
    if resumen.rule_revision != clipping::RULE_REVISION
        || resumen.contract_version != u32::try_from(clipping::CONTRACT_VERSION).unwrap_or(u32::MAX)
    {
        return Err(ErrorRemoto::ResumenDesconocido(format!(
            "revisión {:?} versión {} no reconocidas (esperadas {}/1)",
            resumen.rule_revision, resumen.contract_version, clipping::RULE_REVISION
        )));
    }
    let mut verdicts = Vec::with_capacity(resumen.verdicts.len());
    for v in &resumen.verdicts {
        let units = match (&v.units, v.kind) {
            (Some(u), _) => Some(unidad_desde_str(u).ok_or_else(|| {
                ErrorRemoto::ResumenDesconocido(format!("unidad desconocida: {u:?}"))
            })?),
            (None, _) => None,
        };
        verdicts.push(clipping::ObjectVerdict {
            object_id: v.object_id.clone(),
            kind: match v.kind {
                VerdictKind::RecorteConfirmado => clipping::VerdictKind::RecorteConfirmado,
                VerdictKind::SinRecorte => clipping::VerdictKind::SinRecorte,
                VerdictKind::NoAfirmable => clipping::VerdictKind::NoAfirmable,
            },
            units,
            reason: v.reason.map(|r| match r {
                Reason::FaltaFuente => clipping::Reason::FaltaFuente,
                Reason::EscalaDistinta => clipping::Reason::EscalaDistinta,
                Reason::HuecoRelevante => clipping::Reason::HuecoRelevante,
            }),
        });
    }
    Ok(Summary {
        rule_revision: clipping::RULE_REVISION,
        contract_version: clipping::CONTRACT_VERSION,
        evidence_id: resumen.evidence_id.clone(),
        verdicts,
        confirmed: resumen.confirmed as usize,
        sin_recorte: resumen.sin_recorte as usize,
        no_afirmable: resumen.no_afirmable as usize,
    })
}

/// Puente entre los tipos generados para el mundo `client` y los
/// del mundo `server` (mismo WIT, tipos Rust distintos): copia
/// campo a campo sin interpretar nada. Solo lo usan los tests de
/// conversión; en ejecución, el cable hace de puente real.
pub fn lote_cliente_a_servidor(
    lote: &bindings::begira_lab::analyzer::types::Batch,
) -> bindings_servidor::begira_lab::analyzer::types::Batch {
    use bindings::begira_lab::analyzer::types as C;
    use bindings_servidor::begira_lab::analyzer::types as S;
    let medida = |m: &C::Measurement| S::Measurement {
        width_milli: m.width_milli,
        units: m.units.clone(),
        scale_permille: m.scale_permille,
    };
    S::Batch {
        evidence_id: lote.evidence_id.clone(),
        declared_complete: lote.declared_complete,
        entries: lote
            .entries
            .iter()
            .map(|e| S::Entry {
                seq: e.seq,
                object_id: e.object_id.clone(),
                measured: e.measured.as_ref().map(|m| medida(m)),
                available: e.available.as_ref().map(|m| medida(m)),
            })
            .collect(),
    }
}

/// Puente inverso para resúmenes (tests de conversión; ver arriba).
pub fn resumen_servidor_a_cliente(
    resumen: &bindings_servidor::begira_lab::analyzer::types::Summary,
) -> bindings::begira_lab::analyzer::types::Summary {
    use bindings::begira_lab::analyzer::types as C;
    use bindings_servidor::begira_lab::analyzer::types as S;
    C::Summary {
        rule_revision: resumen.rule_revision.clone(),
        contract_version: resumen.contract_version,
        evidence_id: resumen.evidence_id.clone(),
        verdicts: resumen
            .verdicts
            .iter()
            .map(|v| C::Verdict {
                object_id: v.object_id.clone(),
                kind: match v.kind {
                    S::VerdictKind::RecorteConfirmado => C::VerdictKind::RecorteConfirmado,
                    S::VerdictKind::SinRecorte => C::VerdictKind::SinRecorte,
                    S::VerdictKind::NoAfirmable => C::VerdictKind::NoAfirmable,
                },
                units: v.units.clone(),
                reason: v.reason.map(|r| match r {
                    S::Reason::FaltaFuente => C::Reason::FaltaFuente,
                    S::Reason::EscalaDistinta => C::Reason::EscalaDistinta,
                    S::Reason::HuecoRelevante => C::Reason::HuecoRelevante,
                }),
            })
            .collect(),
        confirmed: resumen.confirmed,
        sin_recorte: resumen.sin_recorte,
        no_afirmable: resumen.no_afirmable,
    }
}

/// Errores del cliente remoto, clasificados para que cada proceso
/// de prueba declare qué falló sin mezclar transporte con dominio.
#[derive(Debug)]
pub enum ErrorRemoto {
    /// El servidor declara otra versión de contrato: no se invoca
    /// `analyze` (negociación previa, como el handshake local).
    VersionIncompatible { esperada: u32, recibida: u32 },
    /// El servidor respondió con un error declarado del contrato.
    Servidor(bindings::begira_lab::analyzer::types::AnalyzeError),
    /// El lote no supera la validación local/previa al envío.
    LoteInvalido(String),
    /// El resumen recibido no es el contrato conocido.
    ResumenDesconocido(String),
    /// Fallo de transporte (conexión cortada, EOF, timeout...).
    Transporte(String),
}

impl std::fmt::Display for ErrorRemoto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::VersionIncompatible { esperada, recibida } => {
                write!(f, "versión incompatible: esperada {esperada}, servida {recibida}")
            }
            Self::Servidor(e) => write!(f, "servidor: {e:?}"),
            Self::LoteInvalido(m) => write!(f, "lote inválido: {m}"),
            Self::ResumenDesconocido(m) => write!(f, "resumen desconocido: {m}"),
            Self::Transporte(m) => write!(f, "transporte: {m}"),
        }
    }
}

impl std::error::Error for ErrorRemoto {}

/// Cliente wRPC sobre socket Unix. Negocia la versión al conectar y
/// SOLO invoca `analyze` si la versión servida es la esperada. La
/// conexión se reutiliza pasando el `Framed` por `&mut` (patrón
/// documentado por `wrpc-core`: reutilizar tras éxito, soltar tras
/// fallo).
pub struct ClienteRemoto {
    framed: wrpc::Framed<OwnedReadHalf, OwnedWriteHalf>,
}

impl ClienteRemoto {
    pub async fn conectar(socket: &Path, version_esperada: u32) -> Result<Self, ErrorRemoto> {
        let stream = UnixStream::connect(socket)
            .await
            .map_err(|e| ErrorRemoto::Transporte(format!("conectar a {socket:?}: {e}")))?;
        let (rx, tx) = stream.into_split();
        let mut cliente = Self {
            framed: wrpc::Framed::new(tx, rx),
        };
        let recibida = bindings::begira_lab::analyzer::rules::contract_version(&mut cliente.framed)
            .await
            .map_err(|e| ErrorRemoto::Transporte(format!("contract-version: {e}")))?;
        if recibida != version_esperada {
            return Err(ErrorRemoto::VersionIncompatible {
                esperada: version_esperada,
                recibida,
            });
        }
        Ok(cliente)
    }

    /// Envía un lote tipado y devuelve el TSV canónico del resumen
    /// (renderizado con `clipping::render_tsv` local).
    pub async fn analizar_tipado(
        &mut self,
        lote: &bindings::begira_lab::analyzer::types::Batch,
    ) -> Result<String, ErrorRemoto> {
        let respuesta =
            bindings::begira_lab::analyzer::rules::analyze(&mut self.framed, lote)
        .await
        .map_err(|e| ErrorRemoto::Transporte(format!("analyze: {e}")))?;
        let resumen_tipado = respuesta.map_err(ErrorRemoto::Servidor)?;
        let resumen = resumen_desde_tipado(&resumen_tipado)?;
        Ok(clipping::render_tsv(&resumen))
    }
}

/// Casos dorados (wire TSV -> resumen TSV esperado) del medidor.
///
/// COPIA de `clipping::CASES` de producción: aquella constante es
/// `#[cfg(test)] pub(crate)`, inalcanzable desde un binario del
/// laboratorio. La igualdad con el original se verifica en el test
/// `copia_dorada_igual_a_produccion` de este mismo módulo: si la
/// matriz de producción cambia y esta copia no, el test lo declara
/// en vez de dejar que el ensayo compare contra una dorada vieja.
pub const CASOS_DORADOS: &[(&str, &str, &str)] = &[
    (
        "borde_exacto",
        "H\tev-borde\tcomplete\nE\t1\tobj-x\t100000\tpx\t1000\t100000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-borde\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n",
    ),
    (
        "justo_sobre",
        "H\tev-sobre\tcomplete\nE\t1\tobj-x\t100001\tpx\t1000\t100000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-sobre\t1\t1\t0\t0\nV\tobj-x\trecorte_confirmado\tpx\t-\n",
    ),
    (
        "justo_bajo",
        "H\tev-bajo\tcomplete\nE\t1\tobj-x\t99999\tpx\t1000\t100000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-bajo\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n",
    ),
    (
        "cero_a_cero",
        "H\tev-cero\tcomplete\nE\t1\tobj-x\t0\tpx\t1000\t0\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-cero\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n",
    ),
    (
        "falta_medida",
        "H\tev-falta\tcomplete\nE\t1\tobj-x\t-\t-\t-\t100000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-falta\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tfalta_fuente\n",
    ),
    (
        "falta_caja",
        "H\tev-falta2\tcomplete\nE\t1\tobj-x\t100000\tpx\t1000\t-\t-\t-\n",
        "S\tbegira.clipping/1\tev-falta2\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tfalta_fuente\n",
    ),
    (
        "falta_parcial",
        "H\tev-parcial\tcomplete\nE\t1\tobj-x\t100000\t-\t1000\t100000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-parcial\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tfalta_fuente\n",
    ),
    (
        "escala_unidades",
        "H\tev-uni\tcomplete\nE\t1\tobj-x\t100000\tpx\t1000\t100000\tpt\t1000\n",
        "S\tbegira.clipping/1\tev-uni\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tescala_distinta\n",
    ),
    (
        "escala_factor",
        "H\tev-esc\tcomplete\nE\t1\tobj-x\t100000\tpx\t1000\t100000\tpx\t2000\n",
        "S\tbegira.clipping/1\tev-esc\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tescala_distinta\n",
    ),
    (
        "desorden",
        "H\tev-orden\tcomplete\nE\t3\tobj-c\t-\t-\t-\t50000\tpx\t1000\nE\t1\tobj-a\t10000\tpx\t1000\t20000\tpx\t1000\nE\t2\tobj-b\t30000\tpx\t1000\t20000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-orden\t3\t1\t1\t1\nV\tobj-a\tsin_recorte\tpx\t-\nV\tobj-b\trecorte_confirmado\tpx\t-\nV\tobj-c\tno_afirmable\t-\tfalta_fuente\n",
    ),
    (
        "perdida_interior",
        "H\tev-hueco\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\nE\t3\tobj-y\t10000\tpx\t1000\t20000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-hueco\t2\t0\t0\t2\nV\tobj-x\tno_afirmable\t-\thueco_relevante\nV\tobj-y\tno_afirmable\t-\thueco_relevante\n",
    ),
    (
        "perdida_inicial",
        "H\tev-hueco0\tcomplete\nE\t2\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-hueco0\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\thueco_relevante\n",
    ),
    (
        "duplicado",
        "H\tev-dup\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\nE\t1\tobj-y\t10000\tpx\t1000\t20000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-dup\t2\t0\t0\t2\nV\tobj-x\tno_afirmable\t-\thueco_relevante\nV\tobj-y\tno_afirmable\t-\thueco_relevante\n",
    ),
    (
        "incompleto_declarado",
        "H\tev-inc\tincomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-inc\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\thueco_relevante\n",
    ),
    (
        "hueco_antes_que_falta",
        "H\tev-prec\tcomplete\nE\t1\tobj-a\t-\t-\t-\t100000\tpx\t1000\nE\t3\tobj-b\t10000\tpx\t1000\t20000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-prec\t2\t0\t0\t2\nV\tobj-a\tno_afirmable\t-\thueco_relevante\nV\tobj-b\tno_afirmable\t-\thueco_relevante\n",
    ),
    (
        "ultimo_gana",
        "H\tev-ult\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\nE\t2\tobj-x\t100000\tpx\t1000\t100000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-ult\t1\t0\t1\t0\nV\tobj-x\tsin_recorte\tpx\t-\n",
    ),
    (
        "ultimo_sin_fuente",
        "H\tev-ult2\tcomplete\nE\t1\tobj-x\t200000\tpx\t1000\t100000\tpx\t1000\nE\t2\tobj-x\t-\t-\t-\t100000\tpx\t1000\n",
        "S\tbegira.clipping/1\tev-ult2\t1\t0\t0\t1\nV\tobj-x\tno_afirmable\t-\tfalta_fuente\n",
    ),
    (
        "vacio",
        "H\tev-vacio\tcomplete\n",
        "S\tbegira.clipping/1\tev-vacio\t0\t0\t0\t0\n",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copia_dorada_igual_a_produccion() {
        // La copia del medidor debe ser EXACTAMENTE la matriz de
        // producción (o este test declara la deriva).
        assert_eq!(CASOS_DORADOS, clipping::CASES);
    }

    #[test]
    fn ida_y_vuelta_tipado_conserva_el_resumen() {
        // Para cada caso dorado: cable -> Batch -> tipado -> Batch
        // -> resumen -> tipado -> Summary -> TSV == dorado. Sin red:
        // la equivalencia de la conversión queda fijada aquí y la
        // de transporte la ejercita `beg038-medir`.
        for (nombre, wire, esperado) in CASOS_DORADOS {
            let lote = clipping::parse_wire(wire).expect("caso válido");
            let tipado = lote_cliente_a_servidor(&batch_a_tipado(&lote));
            let reconstruido = batch_desde_tipado(&tipado).expect("tipado válido");
            assert_eq!(&reconstruido, &lote, "caso {nombre}");
            let resumen = clipping::evaluate(&reconstruido);
            let resumen_tipado = resumen_servidor_a_cliente(&resumen_a_tipado(&resumen));
            let resumen_vuelta = resumen_desde_tipado(&resumen_tipado).expect("resumen válido");
            assert_eq!(
                &clipping::render_tsv(&resumen_vuelta),
                esperado,
                "caso {nombre}"
            );
        }
    }

    #[test]
    fn tipado_invalido_se_rechaza_antes_de_evaluar() {
        // Unidad fuera del vocabulario y escala cero en el tipado:
        // rechazo declarado, sin veredicto (espejo del cable local).
        let mut tipado = lote_cliente_a_servidor(&batch_a_tipado(
            &clipping::parse_wire(CASOS_DORADOS[0].1).expect("caso válido"),
        ));
        tipado.entries[0].measured.as_mut().unwrap().units = "yd".to_string();
        assert!(matches!(
            batch_desde_tipado(&tipado),
            Err(ErrorRemoto::LoteInvalido(_))
        ));
        let mut tipado = lote_cliente_a_servidor(&batch_a_tipado(
            &clipping::parse_wire(CASOS_DORADOS[0].1).expect("caso válido"),
        ));
        tipado.entries[0].measured.as_mut().unwrap().scale_permille = 0;
        assert!(matches!(
            batch_desde_tipado(&tipado),
            Err(ErrorRemoto::LoteInvalido(_))
        ));
    }
}
