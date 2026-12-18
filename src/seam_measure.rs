//! Coste real por seam (BEG-143): qué cuesta cada frontera con el
//! proveedor real medible hoy, o `NOT_RUN` explícito con motivo
//! cuando no hay entorno real. Sin esta medición ejecutada no se
//! pueden fijar presupuestos serios (BEG-144 los consumirá).
//!
//! Contrato público — qué declara cada [`MedicionSeam`]:
//! - `seam` ([`SeamKind`], vocabulario cerrado): `captura`,
//!   `decision`, `percepcion`, `voz`, `actuacion`.
//! - `procedimiento` y `proveedor`: la operación exacta medida y
//!   el productor real que la ejecuta (módulo y tarea entre
//!   paréntesis en el identificador), nunca «el seam» en abstracto.
//! - `fuente` ([`FuenteMedida`]): `real_proceso` (código de
//!   producción en este proceso o binario local presente),
//!   `fixture_versionado` (entrada real versionada en el repo,
//!   p. ej. el JSONL de PipelineK de BEG-016) o
//!   `doble_etiquetado` (un doble de pruebas ejercitado como
//!   doble, jamás presentado como servicio real). Un doble nunca
//!   se etiqueta `real_proceso`.
//! - `revision_declarada` y `entorno` ([`EntornoMedicion`]): la
//!   revisión que declara quien mide (fixture, reglas o versión
//!   del proveedor) y el entorno observado (SO, arquitectura y
//!   tipo de sesión). La evidencia solo vale atribuida a ambos.
//! - `triple` ([`TripleCoste`]): los tres costes de BEG-118
//!   reutilizados tal cual —**preparación** (construir, validar y
//!   cargar antes de ejecutar), **ejecución** (el trabajo medido,
//!   histograma de BEG-125 con p50/p95/p99 como cota superior del
//!   cubo y media/máximo exactos) y **espera** de pared separada
//!   de la ejecución. Donde una fase no existe en el camino
//!   medido (p. ej. un motor síncrono sin dormir, o un reloj
//!   lógico inyectado), la fase se declara **ausente** con su
//!   motivo y su recuento `declarado_en: 0`, nunca un cero
//!   disfrazado de medida.
//! - `unidades`: las unidades del proveedor que sí se contaron
//!   (unidades de coste del sobre BEG-127, GPU/CPU de BEG-132,
//!   inferencias como llamadas, bytes, tiles, eventos), con el
//!   patrón de BEG-138: el total solo es número si **todos** los
//!   intentos declararon la dimensión; si falta alguna, el total
//!   es `null` con su `declarado_en`/`total_en` a la vista. Una
//!   dimensión sin productor que la declare (p. ej. tokens de un
//!   modelo en un proveedor local determinista) se declara
//!   ausente con `declarado_en: 0`, nunca estimada.
//! - `eventos`/`salidas`/`errores`: recuentos de lo ejercitado,
//!   producido y fallado en la medición. Un fallo cuenta; jamás
//!   se descarta en silencio ni se convierte en éxito.
//! - `not_run`: dimensiones del seam **no ejecutadas** por falta
//!   de entorno real (transporte PipeWire, Jev real, modelos
//!   OmniParser/Dexter reales, motores de voz sin binario),
//!   cada una con su motivo cerrado. Una fila `not_run` tiene
//!   cero muestras: fingir su ejecución es imposible por
//!   construcción (los constructores de medición y los de
//!   `NOT_RUN` son funciones distintas).
//!
//! Honestidad (reutiliza el patrón de BEG-138, no lo reinventa):
//! - Ninguna estimación se presenta como medida. La latencia
//!   **simulada** que un proveedor declara en su sobre
//!   (`answered_at_ms`, `latency_ms` de dobles y simulados) viaja
//!   como unidad etiquetada `*_simulada_declarada`, separada del
//!   histograma de pared medido aquí. Los `bytes_*_est` de
//!   BEG-130 son reconstrucción estimada y así se nombran.
//! - El [`InformeSeams`] declara siempre
//!   `"not_run_es_pass":false` y su veredicto jamás es un PASS
//!   global con huecos: sin filas medidas o con cualquier
//!   `not_run`, el veredicto es `informe_con_not_run`.
//!
//! Qué se mide de verdad hoy (sin entorno especial): el motor de
//! deltas de Wayland sobre frames sintéticos deterministas y el
//! `Tracker` de PipelineK sobre su fixture versionado (captura);
//! el `Engine` Reflex de producción y el proveedor local
//! determinista de BEG-127 (decisión); la puerta de percepción
//! con su doble OCR etiquetado y, donde el binario está, el OCR
//! real con tesseract sobre la imagen versionada (percepción);
//! el VAD y la sesión de voz en proceso con su doble ASR
//! etiquetado, el barge-in real sobre PCM sintético y los
//! motores locales presentes según sonda (voz); y la puerta de
//! validación del turno de BEG-022 (actuación), cuya escritura
//! en la PTY hace el supervisor y aquí se declara `NOT_RUN`.
//! Lo que exige entorno real y no se ejecutó queda `NOT_RUN`
//! por dimensión, con el motivo que la sonda correspondiente
//! ya declara (BEG-130 `probe_portal`, BEG-128 estado Jev,
//! BEG-132 `probe_adapters`, BEG-133 `probe_engines`).
//!
//! Presupuesto de atención (BEG-144): el informe lleva
//! además `atencion`, la foto por clase del libro común
//! (`attention.rs`) que los procedimientos cableados cobraron
//! durante la medición —Reflex en la clase básica, la
//! decisión de proveedor local en la semántica y la puerta de
//! percepción en la neuronal—; `informe_completo` comparte un
//! solo libro entre ellos (una sesión) y las firmas sin libro
//! cobran contra uno fresco por llamada. Sin libro cableado
//! el campo se declara ausente. Lo no cableado (captura,
//! voz, actuación, la clase profunda) consume 0 en la foto:
//! declarado, no fingido.
//!
//! Este módulo no abre red y no lanza procesos por sí mismo:
//! compone las APIs públicas de los productores; los únicos
//! procesos hijos posibles son los de esos productores reales
//! ya existentes (tesseract vía BEG-132, espeak-ng y la
//! reproducción `paplay` vía BEG-133/BEG-148, las sondas de
//! BEG-130/BEG-133). Los tiempos son de pared de
//! este proceso y este entorno (en las corridas de verificación,
//! perfil de pruebas): evidencia atribuida, no umbrales de otra
//! máquina. BEG-144 debe fijar presupuestos con esa atribución.
//!
//! Por qué un módulo nuevo y no `health.rs`/`pressure.rs`:
//! `health` (BEG-122) es proyección explicativa sobre snapshots
//! ya tomados, por contrato sin colectores nuevos; `pressure`
//! (BEG-125) mide la cadena de sentido completa. El coste por
//! seam necesita procedimientos por productor que componen APIs
//! ajenas sin modificarlas; un módulo pequeño lo cohesiona sin
//! mezclar proyección ni la cadena ya medida.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::attention::{AttentionBudget, AttentionClass, AttentionSnapshot, DENIED_REASON};
use crate::decision::{
    evaluate_with_attention, CapsuleContextRef, DecisionAsk, DecisionBatch, DecisionQuestion,
    Permille, QuestionKind,
};
use crate::decision_compare::{JevAdapter, JevStatus, UnconfiguredTransport};
use crate::evidence::json_string;
use crate::guide::{Guide, JOURNEY_LOCATE_PROJECT};
use crate::ontology::{BasisRef, ObservationLevel};
use crate::perception::{
    probe_tesseract, recognize_with_tesseract, AdapterKind, OcrDoubleProvider, OcrToken,
    PerceptionGate, SemanticObservation, SemanticSource, SharedBudget,
};
use crate::pipelinek::{parse_event_line, Tracker};
use crate::pressure::LatencyHistogram;
use crate::reflex::{builtin_rules, Engine, ReflexEvent, Value};
use crate::situation::{SourceId, SubjectKey};
use crate::turn::{BeginEffect, TurnManager};
use crate::voice::{
    play_samples_and_interrupt, playback_not_run_reason, probe_engines, probe_playback,
    recognize_with_whisper, synthesize_with_espeak, EngineState, VoiceSession,
    DEFAULT_VAD_HANGOVER_FRAMES, FRAME_SAMPLES, PLAYBACK_NOT_RUN_NO_PLAYER, SAMPLE_RATE,
};
use crate::wayland::{probe_portal, FrameSample, Seal, WaylandWatch};
use crate::web_delegate::WebDelegateManager;
use crate::webmcp::ToolEntry;

/// Esquema propio del informe por seam. Sin literal de tarea en
/// el payload, como el sobre de observación (BEG-113).
pub const SEAM_SCHEMA: &str = "begira-seam-cost";
/// Versión del esquema emitido aquí.
pub const SEAM_SCHEMA_VERSION: u32 = 1;

/// Seam medido: vocabulario cerrado de la tarea.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SeamKind {
    Captura,
    Decision,
    Percepcion,
    Voz,
    Actuacion,
}

impl SeamKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SeamKind::Captura => "captura",
            SeamKind::Decision => "decision",
            SeamKind::Percepcion => "percepcion",
            SeamKind::Voz => "voz",
            SeamKind::Actuacion => "actuacion",
        }
    }

    pub const ALL: [SeamKind; 5] = [
        SeamKind::Captura,
        SeamKind::Decision,
        SeamKind::Percepcion,
        SeamKind::Voz,
        SeamKind::Actuacion,
    ];
}

/// De dónde sale la evidencia de una medición. Un doble jamás
/// se etiqueta `RealProceso`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FuenteMedida {
    /// Código de producción en este proceso, o binario local
    /// presente ejercitado por su productor real.
    RealProceso,
    /// Entrada real versionada en el repo (fixture), ejecutada
    /// por el productor de producción.
    FixtureVersionado,
    /// Doble etiquetado de pruebas ejercitado como doble.
    DobleEtiquetado,
    /// Sin ejecución: fila `NOT_RUN` (cero muestras por
    /// construcción).
    NotRun,
}

impl FuenteMedida {
    pub fn as_str(self) -> &'static str {
        match self {
            FuenteMedida::RealProceso => "real_proceso",
            FuenteMedida::FixtureVersionado => "fixture_versionado",
            FuenteMedida::DobleEtiquetado => "doble_etiquetado",
            FuenteMedida::NotRun => "not_run",
        }
    }
}

/// Entorno observado de la medición. Lo construye quien mide
/// declarando el detalle (p. ej. la cobertura de la sonda del
/// portal); el módulo no descubre la revisión de Begira.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntornoMedicion {
    pub sistema: String,
    pub arquitectura: String,
    pub sesion: String,
    pub detalle: String,
}

impl EntornoMedicion {
    /// Entorno de este proceso: SO y arquitectura de compilación
    /// y tipo de sesión si la variable existe (`unknown` si no).
    pub fn actual(detalle: impl Into<String>) -> Self {
        EntornoMedicion {
            sistema: std::env::consts::OS.to_string(),
            arquitectura: std::env::consts::ARCH.to_string(),
            sesion: std::env::var("XDG_SESSION_TYPE")
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "unknown".to_string()),
            detalle: detalle.into(),
        }
    }

    fn to_json(&self) -> String {
        format!(
            "{{\"sistema\":{},\"arquitectura\":{},\"sesion\":{},\"detalle\":{}}}",
            json_string(&self.sistema),
            json_string(&self.arquitectura),
            json_string(&self.sesion),
            json_string(&self.detalle),
        )
    }
}

/// Una dimensión de coste del proveedor con su recuento de
/// declaración (patrón BEG-138): el total solo es número si
/// todos los intentos lo declararon; si falta alguno, `null`
/// con `declarado_en`/`total_en` a la vista — `null` jamás es 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnidadDeclarada {
    pub nombre: &'static str,
    pub valor_total: Option<u64>,
    pub declarado_en: u64,
    pub total_en: u64,
}

impl UnidadDeclarada {
    /// Dimensión declarada en todos los intentos: total=suma.
    pub fn completa(nombre: &'static str, valor_total: u64, total_en: u64) -> Self {
        UnidadDeclarada {
            nombre,
            valor_total: Some(valor_total),
            declarado_en: total_en,
            total_en,
        }
    }

    /// Dimensión ausente declarada: total `null`, recuento 0/N.
    pub fn ausente(nombre: &'static str, total_en: u64) -> Self {
        UnidadDeclarada {
            nombre,
            valor_total: None,
            declarado_en: 0,
            total_en,
        }
    }

    fn to_json(&self) -> String {
        let valor = self
            .valor_total
            .map(|v| v.to_string())
            .unwrap_or_else(|| "null".to_string());
        format!(
            "{{\"nombre\":{},\"valor\":{},\"declarado_en\":{},\"total_en\":{}}}",
            json_string(self.nombre),
            valor,
            self.declarado_en,
            self.total_en,
        )
    }
}

/// Dimensión de un seam no ejecutada por falta de entorno real,
/// con su motivo cerrado. `NOT_RUN` no es PASS (BEG-138).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotRunSeam {
    pub dimension: &'static str,
    pub motivo: &'static str,
}

impl NotRunSeam {
    fn to_json(&self) -> String {
        format!(
            "{{\"dimension\":{},\"motivo\":{}}}",
            json_string(self.dimension),
            json_string(self.motivo),
        )
    }
}

/// Los tres costes de BEG-118 por seam: preparación, ejecución
/// (histograma BEG-125) y espera de pared. Una fase ausente se
/// declara con motivo y `declarado_en: 0`; jamás se rellena.
#[derive(Clone, Debug)]
pub struct TripleCoste {
    pub preparacion: Option<LatencyHistogram>,
    pub preparacion_ausencia: Option<&'static str>,
    pub ejecucion: LatencyHistogram,
    pub espera: Option<LatencyHistogram>,
    pub espera_ausencia: Option<&'static str>,
}

impl TripleCoste {
    /// Triple completo medido (las tres fases existen).
    pub fn medido(
        preparacion: LatencyHistogram,
        ejecucion: LatencyHistogram,
        espera: LatencyHistogram,
    ) -> Self {
        TripleCoste {
            preparacion: Some(preparacion),
            preparacion_ausencia: None,
            ejecucion,
            espera: Some(espera),
            espera_ausencia: None,
        }
    }

    /// Preparación y ejecución medidas; espera ausente declarada
    /// (el camino no espera de pared: es síncrono o usa un reloj
    /// lógico inyectado, declarado en el motivo).
    pub fn sin_espera(
        preparacion: LatencyHistogram,
        ejecucion: LatencyHistogram,
        espera_ausencia: &'static str,
    ) -> Self {
        TripleCoste {
            preparacion: Some(preparacion),
            preparacion_ausencia: None,
            ejecucion,
            espera: None,
            espera_ausencia: Some(espera_ausencia),
        }
    }

    /// Fila sin ejecutar: ninguna fase medida. La ejecución es
    /// un histograma vacío (cero muestras por construcción).
    pub fn no_medido(motivo: &'static str) -> Self {
        TripleCoste {
            preparacion: None,
            preparacion_ausencia: Some(motivo),
            ejecucion: LatencyHistogram::new(),
            espera: None,
            espera_ausencia: Some(motivo),
        }
    }

    /// Coherencia fase↔ausencia: medido sin motivo o ausente
    /// con motivo, nunca ambas ni ninguna.
    pub fn validar(&self) -> Result<(), &'static str> {
        if self.preparacion.is_some() == self.preparacion_ausencia.is_some() {
            return Err("preparacion_incoherente");
        }
        if self.espera.is_some() == self.espera_ausencia.is_some() {
            return Err("espera_incoherente");
        }
        Ok(())
    }

    fn fase_json(
        fase: &Option<LatencyHistogram>,
        ausencia: Option<&'static str>,
    ) -> String {
        match (fase, ausencia) {
            (Some(hist), None) => hist.to_json(),
            (None, Some(motivo)) => format!(
                "{{\"estado\":\"ausente\",\"motivo\":{},\"declarado_en\":0}}",
                json_string(motivo),
            ),
            _ => "{\"estado\":\"incoherente\"}".to_string(),
        }
    }

    fn to_json(&self) -> String {
        format!(
            "{{\"preparacion\":{},\"ejecucion\":{},\"espera\":{}}}",
            Self::fase_json(&self.preparacion, self.preparacion_ausencia),
            self.ejecucion.to_json(),
            Self::fase_json(&self.espera, self.espera_ausencia),
        )
    }
}

/// Medición de un procedimiento de un seam: coste atribuido a
/// revisión y entorno, o fila `NOT_RUN` sin muestras.
#[derive(Clone, Debug)]
pub struct MedicionSeam {
    pub seam: SeamKind,
    pub procedimiento: &'static str,
    pub proveedor: String,
    pub fuente: FuenteMedida,
    pub revision_declarada: String,
    pub entorno: EntornoMedicion,
    pub fixture: String,
    pub triple: TripleCoste,
    pub unidades: Vec<UnidadDeclarada>,
    /// Intentos ejercitados (entradas consumidas por el productor).
    pub eventos: u64,
    /// Salidas producidas contadas (deltas, candidatos, finales…).
    pub salidas: u64,
    /// Fallos contados durante la medición (nunca ocultos).
    pub errores: u64,
    /// Dimensiones no ejecutadas con su motivo.
    pub not_run: Vec<NotRunSeam>,
}

impl MedicionSeam {
    fn to_json(&self) -> String {
        let unidades = self
            .unidades
            .iter()
            .map(UnidadDeclarada::to_json)
            .collect::<Vec<_>>()
            .join(",");
        let not_run = self
            .not_run
            .iter()
            .map(NotRunSeam::to_json)
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"seam\":{},\"procedimiento\":{},\"proveedor\":{},\"fuente\":{},\"revision\":{},\"entorno\":{},\"fixture\":{},\"triple\":{},\"unidades\":[{}],\"eventos\":{},\"salidas\":{},\"errores\":{},\"not_run\":[{}]}}",
            json_string(self.seam.as_str()),
            json_string(self.procedimiento),
            json_string(&self.proveedor),
            json_string(self.fuente.as_str()),
            json_string(&self.revision_declarada),
            self.entorno.to_json(),
            json_string(&self.fixture),
            self.triple.to_json(),
            unidades,
            self.eventos,
            self.salidas,
            self.errores,
            not_run,
        )
    }
}

/// Informe completo por seam: atribuido a la revisión declarada
/// por quien mide y al entorno observado. El veredicto jamás es
/// un PASS global con huecos.
#[derive(Clone, Debug)]
pub struct InformeSeams {
    /// Revisión de Begira declarada por quien mide (p. ej. el
    /// hash corto del commit verificado); el módulo no la
    /// descubre por sí mismo.
    pub revision_begira: String,
    pub entorno: EntornoMedicion,
    pub mediciones: Vec<MedicionSeam>,
    /// Foto del presupuesto común (BEG-144) cobrado por los
    /// procedimientos cableados de esta medición; `None` se
    /// renderiza ausente declarado.
    pub atencion: Option<AttentionSnapshot>,
}

impl InformeSeams {
    /// `informe_completo` solo sin `NOT_RUN` y con ejecución
    /// medida en cada fila; en cualquier otro caso
    /// `informe_con_not_run`. Nunca un PASS con huecos.
    pub fn veredicto(&self) -> &'static str {
        let completo = !self.mediciones.is_empty()
            && self
                .mediciones
                .iter()
                .all(|m| m.not_run.is_empty() && m.triple.ejecucion.samples() > 0);
        if completo {
            "informe_completo"
        } else {
            "informe_con_not_run"
        }
    }

    pub fn to_json(&self) -> String {
        let filas = self
            .mediciones
            .iter()
            .map(MedicionSeam::to_json)
            .collect::<Vec<_>>()
            .join(",");
        let atencion = match &self.atencion {
            Some(snapshot) => snapshot.to_json(),
            None => "{\"state\":\"absent\",\"reason\":\"sin_productor\"}".to_string(),
        };
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"revision\":{},\"entorno\":{},\"not_run_es_pass\":false,\"veredicto\":{},\"atencion\":{},\"mediciones\":[{}]}}",
            json_string(SEAM_SCHEMA),
            SEAM_SCHEMA_VERSION,
            json_string(&self.revision_begira),
            self.entorno.to_json(),
            json_string(self.veredicto()),
            atencion,
            filas,
        )
    }
}

/// Cronometra `f` en `hist` con reloj monotónico y devuelve su
/// resultado intacto (el histograma es el de BEG-125).
fn cronometrar<T>(hist: &mut LatencyHistogram, f: impl FnOnce() -> T) -> T {
    let inicio = Instant::now();
    let salida = f();
    hist.record(inicio.elapsed());
    salida
}

fn reps_efectivas(reps: u32) -> u32 {
    reps.max(1)
}

/// Fila `NOT_RUN`: cero muestras por construcción — ningún
/// camino de medición la llena; los motivos son cerrados.
fn fila_not_run(
    entorno: &EntornoMedicion,
    seam: SeamKind,
    procedimiento: &'static str,
    proveedor: &str,
    revision: &str,
    fixture: &str,
    dimension: &'static str,
    motivo: &'static str,
) -> MedicionSeam {
    MedicionSeam {
        seam,
        procedimiento,
        proveedor: proveedor.to_string(),
        fuente: FuenteMedida::NotRun,
        entorno: entorno.clone(),
        revision_declarada: revision.to_string(),
        fixture: fixture.to_string(),
        triple: TripleCoste::no_medido("sin_medicion_sin_entorno_real"),
        unidades: vec![UnidadDeclarada::ausente("coste", 1)],
        eventos: 0,
        salidas: 0,
        errores: 0,
        not_run: vec![NotRunSeam { dimension, motivo }],
    }
}

// ---------------------------------------------------------------------------
// Seam captura — motor de deltas Wayland (BEG-130) y Tracker de
// PipelineK sobre fixture versionado (BEG-016).
// ---------------------------------------------------------------------------

/// Píxeles RGBA 256×256 deterministas del fixture sintético; con
/// `bloque` se altera un cuadrado central de 64×64 (4 tiles).
fn pixeles_fixture(bloque: bool) -> Vec<u8> {
    let mut v = vec![0u8; 256 * 256 * 4];
    for y in 0..256u32 {
        for x in 0..256u32 {
            let i = ((y * 256 + x) * 4) as usize;
            let mut base = (x * 31 + y * 17) % 251;
            if bloque && (64..128).contains(&x) && (64..128).contains(&y) {
                base = (base + 101) % 251;
            }
            v[i] = base as u8;
            v[i + 1] = ((x + y) % 251) as u8;
            v[i + 2] = ((x ^ y) % 251) as u8;
            v[i + 3] = 255;
        }
    }
    v
}

/// Mide el motor de deltas de `wayland.rs` sobre tres frames
/// sintéticos deterministas por repetición (baseline, cambio de
/// bloque y frame idéntico). El transporte PipeWire y la captura
/// real quedan `NOT_RUN`: la sonda `portal` se traduce a su
/// motivo cerrado (presente tampoco es captura: sin la pasada
/// del portal y el consentimiento no hay frame, BEG-130).
pub fn medir_captura_wayland(
    entorno: &EntornoMedicion,
    revision: &str,
    portal: &crate::wayland::ProbeReport,
    reps: u32,
) -> MedicionSeam {
    let reps = reps_efectivas(reps);
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let (mut regiones, mut tiles_frame, mut full_est, mut delta_est) = (0u64, 0u64, 0u64, 0u64);
    let sellos = Seal::new("portal-sesion-fixture", "ventana-1");
    let pixeles = [pixeles_fixture(false), pixeles_fixture(true), pixeles_fixture(true)];
    for _ in 0..reps {
        // Preparación: vigilante nuevo, consentimiento vigente y
        // reducción a hashes por tile de los tres frames.
        let (mut watch, hashes) = cronometrar(&mut prep, || {
            let mut watch = WaylandWatch::new();
            watch.grant(sellos.clone());
            let hashes = pixeles
                .iter()
                .map(|p| crate::wayland::tile_hashes_rgba(256, 256, p, 256 * 4).expect("fixture 256x256 valido"))
                .collect::<Vec<_>>();
            (watch, hashes)
        });
        for (i, h) in hashes.iter().enumerate() {
            let frame = FrameSample {
                seal: sellos.clone(),
                seq: (i + 1) as u64,
                width_px: 256,
                height_px: 256,
                tile_hashes: h.clone(),
                mono_ns: ((i + 1) as u64) * 33_333_333,
            };
            eventos += 1;
            let resultado = cronometrar(&mut ejec, || watch.ingest(&frame));
            match resultado {
                Ok(reporte) => {
                    salidas += 1;
                    regiones += reporte.regions.len() as u64;
                    tiles_frame = reporte.tiles_total as u64;
                    full_est += reporte.bytes_full_est;
                    delta_est += reporte.bytes_delta_est;
                }
                Err(_) => errores += 1,
            }
        }
    }
    let motivo_pipewire: &'static str = if portal.coverage == "present" {
        "sin_pasada_pipewire_real:portal_presente_no_es_captura"
    } else {
        match portal.absent_reason.as_deref() {
            Some("bus_socket_absent") => "sin_portal_real:bus_socket_absent",
            Some("not_wayland_session") => "sin_portal_real:not_wayland_session",
            _ => "sin_portal_real:portal_unresponsive",
        }
    };
    MedicionSeam {
        seam: SeamKind::Captura,
        procedimiento: "wayland_delta_engine_ingest",
        proveedor: "wayland-watch (BEG-130)".to_string(),
        fuente: FuenteMedida::RealProceso,
        entorno: entorno.clone(),
        revision_declarada: revision.to_string(),
        fixture: "sintetico_determinista:256x256_baseline_bloque_identico".to_string(),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "motor_sincrono_sin_espera_de_pared",
        ),
        unidades: vec![
            UnidadDeclarada::completa("tiles_por_frame", tiles_frame, 1),
            UnidadDeclarada::completa("regiones_emitidas", regiones, reps as u64),
            UnidadDeclarada::completa("bytes_full_estimados_reconstruccion", full_est, reps as u64),
            UnidadDeclarada::completa("bytes_delta_estimados_reconstruccion", delta_est, reps as u64),
        ],
        eventos,
        salidas,
        errores,
        not_run: vec![NotRunSeam {
            dimension: "transporte_pipewire_captura_real",
            motivo: motivo_pipewire,
        }],
    }
}

/// Mide el `Tracker` de PipelineK (BEG-016) sobre su captura
/// JSONL versionada: el resultado sale del `RunFinished` propio
/// del fixture, jamás del código del lector simulado aquí. El
/// seguimiento vivo con proceso real queda `NOT_RUN`.
pub fn medir_captura_pipelinek(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> MedicionSeam {
    let reps = reps_efectivas(reps);
    let fixture = include_str!("../tests/fixtures/pipelinek-fail.jsonl");
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let (mut cursor_total, mut bytes_explicacion) = (0u64, 0u64);
    let run_id = parse_event_line(fixture.lines().next().unwrap_or(""))
        .and_then(|e| e.run_id)
        .unwrap_or_else(|| "sin-run-id".to_string());
    for _ in 0..reps {
        // Preparación: troceo del fixture (las líneas tal como las
        // entregaría el lector, sin el lector).
        let lineas: Vec<&str> = cronometrar(&mut prep, || fixture.lines().collect());
        let mut tracker = Tracker::new(run_id.clone());
        cronometrar(&mut ejec, || {
            for linea in &lineas {
                let _ = tracker.feed_line(linea);
            }
            tracker.finish_reader(Some(0));
        });
        eventos += lineas.len() as u64;
        match tracker.terminal() {
            Some(terminal) => {
                salidas += 1;
                cursor_total += terminal.sequence;
                bytes_explicacion += tracker.explanation("seam-measure").len() as u64;
            }
            None => errores += 1,
        }
    }
    MedicionSeam {
        seam: SeamKind::Captura,
        procedimiento: "pipelinek_tracker_fixture",
        proveedor: "pipelinek-tracker (BEG-016)".to_string(),
        fuente: FuenteMedida::FixtureVersionado,
        entorno: entorno.clone(),
        revision_declarada: revision.to_string(),
        fixture: format!(
            "tests/fixtures/pipelinek-fail.jsonl run={run_id} lineas={}",
            fixture.lines().count()
        ),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "fixture_en_memoria_sin_espera_de_seguimiento",
        ),
        unidades: vec![
            UnidadDeclarada::completa("eventos_cursor_terminal_seq", cursor_total, reps as u64),
            UnidadDeclarada::completa("bytes_explicacion", bytes_explicacion, reps as u64),
            UnidadDeclarada::ausente("inferencias", reps as u64),
            UnidadDeclarada::ausente("tokens_modelo", reps as u64),
        ],
        eventos,
        salidas,
        errores,
        not_run: vec![NotRunSeam {
            dimension: "seguimiento_vivo_pipelinek",
            motivo: "sin_proceso_pipelinek_real:medido_sobre_fixture_versionado",
        }],
    }
}

// ---------------------------------------------------------------------------
// Seam decisión — Engine Reflex de producción (BEG-126), proveedor
// local determinista (BEG-127) y adaptador Jev (BEG-128).
// ---------------------------------------------------------------------------

fn sujeto_fixture() -> SubjectKey {
    SubjectKey {
        app_name: "begira-fixture".to_string(),
        window_id: "win-1".to_string(),
        pid: 4242,
        generation: 1,
    }
}

fn evento_fixture(seq: u64, at_ms: u64, kind: &str, fields: &[(&str, Value)]) -> ReflexEvent {
    ReflexEvent {
        source: SourceId::new("fixture-feed").expect("fuente fija valida"),
        seq,
        at_ms,
        kind: kind.to_string(),
        subject: sujeto_fixture(),
        fields: fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<BTreeMap<_, _>>(),
    }
}

/// Mide el `Engine` Reflex de producción sobre las reglas
/// incorporadas y un guion determinista (un error oculto y un
/// timeout por ausencia, avance lógico a 4500 ms). El reloj es
/// lógico inyectado: la espera de pared se declara ausente y el
/// avance lógico viaja como unidad etiquetada, no como espera.
pub fn medir_decision_reflex(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> MedicionSeam {
    medir_decision_reflex_con_atencion(
        entorno,
        revision,
        reps,
        &AttentionBudget::with_defaults(),
    )
}

/// Como [`medir_decision_reflex`] cobrando cada llamada al
/// motor en la clase básica del libro dado (BEG-144): las
/// reglas deterministas jamás se deniegan — el cobro solo
/// registra —, así que la medida no cambia con el libro.
pub fn medir_decision_reflex_con_atencion(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
    atencion: &AttentionBudget,
) -> MedicionSeam {
    let reps = reps_efectivas(reps);
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let mut ms_logicos: u64 = 0;
    let mut basica_cobrada: u64 = 0;
    for _ in 0..reps {
        let mut engine = cronometrar(&mut prep, || {
            let mut engine = Engine::new(builtin_rules()).expect("reglas incorporadas validas");
            engine.declare_source(SourceId::new("fixture-feed").expect("fuente fija valida"));
            engine
        });
        let guion = [
            evento_fixture(1, 1_000, "operation.started", &[("operation", Value::Str("op-1".to_string()))]),
            evento_fixture(2, 1_200, "operation.error", &[("operation", Value::Str("op-1".to_string())), ("surfaced", Value::Bool(false))]),
            evento_fixture(3, 1_500, "operation.completed", &[("operation", Value::Str("op-1".to_string())), ("outcome", Value::Str("ok".to_string()))]),
            evento_fixture(4, 1_600, "operation.started", &[("operation", Value::Str("op-2".to_string()))]),
        ];
        for evento in guion {
            eventos += 1;
            // Clase básica (BEG-144): registra, nunca deniega.
            let _ = atencion.try_charge(AttentionClass::BasicaContinua, 1);
            basica_cobrada += 1;
            let emitidos = cronometrar(&mut ejec, || engine.on_event(evento));
            match emitidos {
                Ok(candidatos) => salidas += candidatos.len() as u64,
                Err(_) => errores += 1,
            }
        }
        let _ = atencion.try_charge(AttentionClass::BasicaContinua, 1);
        basica_cobrada += 1;
        let emitidos = cronometrar(&mut ejec, || engine.advance_to(4_500));
        match emitidos {
            Ok(candidatos) => salidas += candidatos.len() as u64,
            Err(_) => errores += 1,
        }
        ms_logicos += engine.now_ms();
    }
    MedicionSeam {
        seam: SeamKind::Decision,
        procedimiento: "reflex_engine_guion",
        proveedor: "reflex-engine builtin_rules (BEG-126)".to_string(),
        fuente: FuenteMedida::RealProceso,
        entorno: entorno.clone(),
        revision_declarada: format!("{revision}; reflex.operation_timeout@2000ms+reflex.hidden_error@5000ms"),
        fixture: "guion_determinista:4_eventos+advance_4500ms".to_string(),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "reloj_logico_inyectado_sin_espera_de_pared",
        ),
        unidades: vec![
            UnidadDeclarada::completa("ms_logicos_avanzados", ms_logicos, reps as u64),
            UnidadDeclarada::completa(
                "atencion_basica_unidades_cobradas",
                basica_cobrada,
                reps as u64,
            ),
            UnidadDeclarada::ausente("inferencias", reps as u64),
            UnidadDeclarada::ausente("tokens_modelo", reps as u64),
        ],
        eventos,
        salidas,
        errores,
        not_run: Vec::new(),
    }
}

fn contexto_capsula() -> CapsuleContextRef {
    CapsuleContextRef {
        reference: "e-1".to_string(),
        level: ObservationLevel::Observed,
        basis: BasisRef::source("situation.feed"),
    }
}

/// Mide `decision::evaluate` con el proveedor local determinista
/// (BEG-127) sobre un lote de tres clases. Su latencia de sobre
/// (5 ms declarados) es lógica y viaja etiquetada
/// `*_simulada_declarada`; el histograma es la pared medida.
/// El coste 0 es el declarado por el proveedor, contado aquí.
pub fn medir_decision_proveedor_local(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> MedicionSeam {
    medir_decision_proveedor_local_con_atencion(
        entorno,
        revision,
        reps,
        &AttentionBudget::with_defaults(),
    )
}

/// Como [`medir_decision_proveedor_local`] cobrando cada lote
/// en la clase semántica del libro dado (BEG-144), con el
/// coste estimado declarado del lote (una unidad por
/// pregunta) vía `evaluate_with_attention`: sin hueco, el
/// lote se cuenta como error declarado y el proveedor no es
/// llamado — la denegación viaja en unidades y en el libro.
pub fn medir_decision_proveedor_local_con_atencion(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
    atencion: &AttentionBudget,
) -> MedicionSeam {
    let reps = reps_efectivas(reps);
    const LATENCIA_SIMULADA_MS: u64 = 5;
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let mut coste_total: u64 = 0;
    let mut atencion_cobrada: u64 = 0;
    let mut atencion_denegadas: u64 = 0;
    let proveedor = crate::decision::LocalDeterministicProvider::new()
        .with_latency_ms(LATENCIA_SIMULADA_MS);
    for _ in 0..reps {
        let lote = cronometrar(&mut prep, || DecisionBatch {
            batch_id: "seam-medicion".to_string(),
            expected_revision: 7,
            issued_at_ms: 1_000,
            deadline_ms: 6_000,
            questions: vec![
                DecisionQuestion {
                    id: "q-bool".to_string(),
                    ask: DecisionAsk {
                        rule_id: "reflex.operation_timeout".to_string(),
                        kind: QuestionKind::Bool,
                    },
                    context: Some(contexto_capsula()),
                },
                DecisionQuestion {
                    id: "q-choice".to_string(),
                    ask: DecisionAsk {
                        rule_id: "reflex.operation_timeout".to_string(),
                        kind: QuestionKind::Choice {
                            options: vec!["a".to_string(), "b".to_string(), "c".to_string()],
                        },
                    },
                    context: Some(contexto_capsula()),
                },
                DecisionQuestion {
                    id: "q-score".to_string(),
                    ask: DecisionAsk {
                        rule_id: "reflex.operation_timeout".to_string(),
                        kind: QuestionKind::Score { min: 0, max: 100 },
                    },
                    context: Some(contexto_capsula()),
                },
            ],
        });
        eventos += lote.questions.len() as u64;
        let coste_lote = lote.questions.len() as u64;
        let informe = cronometrar(&mut ejec, || {
            evaluate_with_attention(&proveedor, &lote, 1_005, atencion, coste_lote)
        });
        match informe {
            Ok(informe) => {
                atencion_cobrada += coste_lote;
                salidas += informe.candidates.len() as u64;
                coste_total += informe.counters.cost_units;
                errores += informe.counters.mismatch_batches
                    + informe.counters.stale_batches
                    + informe.counters.timeout_batches
                    + informe.counters.expired_batches
                    + informe.counters.discarded_unknown_question
                    + informe.counters.discarded_invalid
                    + informe.counters.discarded_unregistered_basis;
            }
            Err(error) if error == DENIED_REASON => {
                errores += 1;
                atencion_denegadas += 1;
            }
            Err(_) => errores += 1,
        }
    }
    MedicionSeam {
        seam: SeamKind::Decision,
        procedimiento: "decision_evaluate_local",
        proveedor: "local-deterministic@v1 (BEG-127)".to_string(),
        fuente: FuenteMedida::RealProceso,
        entorno: entorno.clone(),
        revision_declarada: format!("{revision}; decision.local-deterministic@v1"),
        fixture: "lote_determinista:3_preguntas_bool_choice_score".to_string(),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "proveedor_en_proceso_sin_espera_de_pared",
        ),
        unidades: vec![
            UnidadDeclarada::completa("coste_unidades_proveedor", coste_total, reps as u64),
            UnidadDeclarada::completa(
                "atencion_semantica_unidades_cobradas",
                atencion_cobrada,
                reps as u64,
            ),
            UnidadDeclarada::completa(
                "atencion_semantica_denegadas",
                atencion_denegadas,
                reps as u64,
            ),
            UnidadDeclarada::completa("inferencias_llamadas_lote", reps as u64, reps as u64),
            UnidadDeclarada::completa(
                "latencia_simulada_declarada_ms",
                LATENCIA_SIMULADA_MS * reps as u64,
                reps as u64,
            ),
            UnidadDeclarada::ausente("tokens_modelo", reps as u64),
        ],
        eventos,
        salidas,
        errores,
        not_run: Vec::new(),
    }
}

/// Fila `NOT_RUN` del adaptador Jev real (BEG-128): sin transporte
/// configurado no hay medida, y el motivo es el que su propio
/// estado declara. Jamás una latencia Jev estimada.
pub fn medir_decision_jev(entorno: &EntornoMedicion, revision: &str) -> MedicionSeam {
    let adaptador = JevAdapter::new(UnconfiguredTransport);
    let motivo: &'static str = match adaptador.status() {
        JevStatus::NotRun { reason } => reason,
        JevStatus::Ready => "sin_transporte_jev_configurado_en_esta_medicion",
    };
    fila_not_run(
        entorno,
        SeamKind::Decision,
        "jev_adapter_real",
        "jev-adapter (BEG-128)",
        revision,
        "ninguno_sin_transporte",
        "jev_real",
        motivo,
    )
}

// ---------------------------------------------------------------------------
// Seam percepción — puerta BEG-132 con doble OCR etiquetado, OCR
// real con tesseract donde el binario está, y modelos reales
// OmniParser/Dexter como NOT_RUN.
// ---------------------------------------------------------------------------

fn lote_ocr_medicion() -> DecisionBatch {
    DecisionBatch {
        batch_id: "seam-percepcion".to_string(),
        expected_revision: 7,
        issued_at_ms: 1_000,
        deadline_ms: 6_000,
        questions: vec![DecisionQuestion {
            id: "leer-texto".to_string(),
            ask: DecisionAsk {
                rule_id: "perception.ocr_read".to_string(),
                kind: QuestionKind::Choice {
                    options: vec!["ACEPTAR".to_string(), "CANCELAR".to_string()],
                },
            },
            context: Some(CapsuleContextRef {
                reference: "canvas-aceptar".to_string(),
                level: ObservationLevel::Deduced,
                basis: BasisRef::rule("decision.ocr-double@v1".to_string()),
            }),
        }],
    }
}

/// Mide la puerta de percepción (BEG-132) con su doble OCR
/// etiquetado: vía semántica que cubre (coste cero contado) y vía
/// especializada con presupuesto cobrado, por repetición. El
/// doble se ejerce como doble: su latencia declarada es 0 y el
/// histograma es la pared de puerta+`evaluate` en proceso.
pub fn medir_percepcion_dobles(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> MedicionSeam {
    medir_percepcion_dobles_con_atencion(
        entorno,
        revision,
        reps,
        &Arc::new(AttentionBudget::with_defaults()),
    )
}

/// Como [`medir_percepcion_dobles`] cableando cada puerta en
/// la clase neuronal del libro compartido dado (BEG-144): sin
/// hueco, la vía especializada degrada declarado, el doble no
/// es llamado y la denegación viaja en unidades y en el
/// libro; la vía semántica que cubre sigue sin cobrar.
pub fn medir_percepcion_dobles_con_atencion(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
    atencion: &Arc<AttentionBudget>,
) -> MedicionSeam {
    let neuronal_antes = atencion
        .snapshot()
        .usage(AttentionClass::PercepcionNeuronal);
    let reps = reps_efectivas(reps);
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let (mut gpu_total, mut cpu_total, mut skips_total, mut llamadas_total) =
        (0u64, 0u64, 0u64, 0u64);
    for _ in 0..reps {
        let atencion_puerta = Arc::clone(atencion);
        let (gate, provider) = cronometrar(&mut prep, move || {
            let provider = OcrDoubleProvider::new().declare(
                "canvas-aceptar",
                vec![OcrToken {
                    text: "ACEPTAR".to_string(),
                    confidence: Permille::new(920).expect("permille de fixture en rango"),
                }],
            );
            (
                PerceptionGate::with_attention(
                    SharedBudget::with_defaults(),
                    atencion_puerta,
                ),
                provider,
            )
        });
        let lote = lote_ocr_medicion();
        eventos += 1;
        let cubre = SemanticObservation {
            source: SemanticSource::DomAx,
            covers_target: true,
        };
        let informe_cubre = cronometrar(&mut ejec, || {
            gate.evaluate_perception(&cubre, AdapterKind::Ocr, Some(&provider), &lote, 1_500)
        });
        skips_total += informe_cubre.counters.semantic_first_skips;
        eventos += 1;
        let canvas = SemanticObservation {
            source: SemanticSource::Canvas,
            covers_target: false,
        };
        let informe = cronometrar(&mut ejec, || {
            gate.evaluate_perception(&canvas, AdapterKind::Ocr, Some(&provider), &lote, 1_500)
        });
        salidas += informe.candidates().len() as u64;
        if informe.error.is_some() && informe.route.absent_reason().is_some() {
            errores += 1;
        }
        let presupuesto = gate.budget_snapshot();
        gpu_total += presupuesto.gpu_used;
        cpu_total += presupuesto.cpu_used;
        llamadas_total += provider.calls() as u64;
    }
    let neuronal_despues = atencion
        .snapshot()
        .usage(AttentionClass::PercepcionNeuronal);
    let atencion_cobrada =
        neuronal_despues.used_units - neuronal_antes.used_units;
    let atencion_denegadas =
        neuronal_despues.denied - neuronal_antes.denied;
    MedicionSeam {
        seam: SeamKind::Percepcion,
        procedimiento: "perception_gate_doble_ocr",
        proveedor: "perception-gate+ocr-double@v1 (BEG-132)".to_string(),
        fuente: FuenteMedida::DobleEtiquetado,
        entorno: entorno.clone(),
        revision_declarada: format!("{revision}; perception.ocr_read@doble"),
        fixture: "guion_determinista:cubre_semantica_y_canvas".to_string(),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "dobles_en_proceso_sin_espera_de_pared",
        ),
        unidades: vec![
            UnidadDeclarada::completa("gpu_unidades_cobradas", gpu_total, reps as u64),
            UnidadDeclarada::completa(
                "atencion_neuronal_unidades_cobradas",
                atencion_cobrada,
                reps as u64,
            ),
            UnidadDeclarada::completa(
                "atencion_neuronal_denegadas",
                atencion_denegadas,
                reps as u64,
            ),
            UnidadDeclarada::completa("cpu_unidades_cobradas", cpu_total, reps as u64),
            UnidadDeclarada::completa("inferencias_doble_llamadas", llamadas_total, reps as u64),
            UnidadDeclarada::completa("saltos_semantica_primero", skips_total, reps as u64),
            UnidadDeclarada::ausente("tokens_modelo_real", reps as u64),
        ],
        eventos,
        salidas,
        errores,
        not_run: Vec::new(),
    }
}

/// Mide el reconocimiento OCR real (BEG-132) donde tesseract ya
/// está: imagen versionada, llamada transitoria completa dentro
/// de la ejecución — la espera del hijo no es separable sin
/// reimplementar al productor, y así se declara. Sin binario,
/// fila `NOT_RUN` con el motivo de la sonda.
pub fn medir_percepcion_ocr_real(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> MedicionSeam {
    let reps = reps_efectivas(reps);
    let sonda = probe_tesseract();
    if !sonda.present {
        return fila_not_run(
            entorno,
            SeamKind::Percepcion,
            "perception_ocr_real_tesseract",
            "tesseract (BEG-132)",
            revision,
            "tests/fixtures/beg-143/ocr-texto.png",
            "ocr_real_tesseract",
            "tesseract_ausente_en_esta_maquina",
        );
    }
    let imagen = include_bytes!("../tests/fixtures/beg-143/ocr-texto.png");
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let mut lineas_total: u64 = 0;
    for _ in 0..reps {
        // Preparación: la sonda de presencia (versión del binario).
        let _ = cronometrar(&mut prep, probe_tesseract);
        eventos += 1;
        match cronometrar(&mut ejec, || recognize_with_tesseract(imagen)) {
            Ok(lineas) => {
                salidas += 1;
                lineas_total += lineas.len() as u64;
            }
            Err(_) => errores += 1,
        }
    }
    MedicionSeam {
        seam: SeamKind::Percepcion,
        procedimiento: "perception_ocr_real_tesseract",
        proveedor: match &sonda.version {
            Some(version) => format!("{version} (BEG-132)"),
            None => "tesseract sin-version (BEG-132)".to_string(),
        },
        fuente: FuenteMedida::RealProceso,
        entorno: entorno.clone(),
        revision_declarada: format!("{revision}; tesseract-host"),
        fixture: "tests/fixtures/beg-143/ocr-texto.png".to_string(),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "espera_del_hijo_dentro_de_ejecucion:no_separable",
        ),
        unidades: vec![
            UnidadDeclarada::completa("lineas_reconocidas", lineas_total, reps as u64),
            UnidadDeclarada::completa(
                "bytes_imagen",
                imagen.len() as u64 * reps as u64,
                reps as u64,
            ),
            UnidadDeclarada::ausente("tokens_modelo", reps as u64),
        ],
        eventos,
        salidas,
        errores,
        not_run: Vec::new(),
    }
}

/// Filas `NOT_RUN` de los modelos reales OmniParser y Dexter
/// (BEG-132): sin descarga ni pesos en esta medición no hay
/// coste que medir; el doble ya se midió etiquetado en la puerta.
pub fn medir_percepcion_modelos_reales(
    entorno: &EntornoMedicion,
    revision: &str,
) -> Vec<MedicionSeam> {
    vec![
        fila_not_run(
            entorno,
            SeamKind::Percepcion,
            "perception_omniparser_real",
            "omniparser-model (BEG-132)",
            revision,
            "ninguno_sin_pesos",
            "omniparser_real",
            "sin_descarga_ni_pesos:modelo_real_not_run",
        ),
        fila_not_run(
            entorno,
            SeamKind::Percepcion,
            "perception_dexter_real",
            "dexter-model (BEG-132)",
            revision,
            "ninguno_sin_pesos",
            "dexter_real",
            "sin_descarga_ni_pesos:modelo_real_not_run",
        ),
    ]
}

// ---------------------------------------------------------------------------
// Seam voz — sesión en proceso con VAD real y doble ASR etiquetado,
// barge-in medido (BEG-133) y motores locales según sonda.
// ---------------------------------------------------------------------------

fn frame_habla() -> Vec<i16> {
    vec![4000; FRAME_SAMPLES]
}

fn frame_silencio() -> Vec<i16> {
    vec![0; FRAME_SAMPLES]
}

/// Mide `VoiceSession` (BEG-133) sobre PCM sintético determinista:
/// VAD real en proceso y doble ASR etiquetado como tal. El
/// hangover es de frames (lógico), no espera de pared: se declara
/// ausente y los frames viajan como unidad. La retención medida
/// es cero sin aprobación —contada, no supuesta—.
pub fn medir_voz_sesion(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> MedicionSeam {
    let reps = reps_efectivas(reps);
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let (mut enunciados, mut retenidos, mut finales) = (0u64, 0u64, 0u64);
    for _ in 0..reps {
        let mut sesion = cronometrar(&mut prep, || {
            let mut s = VoiceSession::new();
            s.grant_mic();
            s
        });
        let ahora = Instant::now();
        let guion: Vec<Vec<i16>> = std::iter::repeat_with(frame_habla)
            .take(3)
            .chain(std::iter::repeat_with(frame_silencio).take(DEFAULT_VAD_HANGOVER_FRAMES as usize + 1))
            .collect();
        for frame in &guion {
            eventos += 1;
            if cronometrar(&mut ejec, || sesion.push_frame(frame, ahora)).is_err() {
                errores += 1;
            }
        }
        enunciados += sesion.utterances_completed;
        finales += sesion.finals().len() as u64;
        retenidos += sesion.retained_audio_bytes();
    }
    MedicionSeam {
        seam: SeamKind::Voz,
        procedimiento: "voice_session_frames",
        proveedor: "voice-session vad_real+asr-double@v1 (BEG-133)".to_string(),
        fuente: FuenteMedida::DobleEtiquetado,
        entorno: entorno.clone(),
        revision_declarada: format!("{revision}; voice.vad@v1+voice.asr-double@v1"),
        fixture: "pcm_sintetico_determinista:3_habla+hangover_silencio".to_string(),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "hangover_por_frames_sin_espera_de_pared",
        ),
        unidades: vec![
            UnidadDeclarada::completa("enunciados_completados", enunciados, reps as u64),
            UnidadDeclarada::completa("finales_doble", finales, reps as u64),
            UnidadDeclarada::completa("bytes_audio_retenidos", retenidos, reps as u64),
            UnidadDeclarada::completa(
                "frames_hangover_silencio",
                (DEFAULT_VAD_HANGOVER_FRAMES as u64 + 1) * reps as u64,
                reps as u64,
            ),
            UnidadDeclarada::ausente("tokens_modelo", reps as u64),
        ],
        eventos,
        salidas: finales,
        errores,
        not_run: Vec::new(),
    }
}

fn entrada_delegacion_medicion() -> ToolEntry {
    ToolEntry {
        name: "exportar_png".to_string(),
        kind: "imperative".to_string(),
        origin: "https://app.example".to_string(),
        frame: "principal".to_string(),
        description: "Exporta v1".to_string(),
        params: Vec::new(),
        effects: vec!["consequential".to_string()],
        effects_status: "declared".to_string(),
        form_id: String::new(),
        form_name: String::new(),
        form_linked: false,
        identity: "id-seam-143".to_string(),
        generation: 1,
        invalid_reason: None,
    }
}

/// Mide el barge-in real (BEG-133): onset del VAD sobre PCM
/// sintético → intervención aplicada. La latencia de parada la
/// declara el productor (`stop_latency_ms`, resolución 1 ms: a
/// esta escala puede valer 0 por debajo de resolución, declarado
/// en su recuento); el histograma es la pared de la llamada.
pub fn medir_voz_bargein(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> MedicionSeam {
    let reps = reps_efectivas(reps);
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let mut parada_ms_total: u64 = 0;
    for _ in 0..reps {
        // Preparación: guía, turno, delegación y sesión con
        // respuesta en curso (mismo montaje que las pruebas BEG-133).
        let (mut sesion, mut guia, mut turno, mut delegado) =
            cronometrar(&mut prep, || {
                let mut guia = Guide::new(
                    JOURNEY_LOCATE_PROJECT,
                    Some("/tmp/begira-voice-test/proyecto".to_string()),
                )
                .expect("guion de guia valido");
                guia.prime(&[], 0);
                let mut turno = TurnManager::new("dest-1".to_string());
                turno
                    .grant(Instant::now(), "agente-a", "demo", 7, 7, Some(4242), 30_000)
                    .expect("concesion de turno de fixture");
                let mut delegado = WebDelegateManager::new();
                let presentada = delegado
                    .present(&entrada_delegacion_medicion(), "doc-1", "exportar el formulario")
                    .expect("presentacion de delegacion de fixture");
                delegado
                    .grant(&presentada, true, 0, Instant::now())
                    .expect("concesion de delegacion de fixture");
                let mut sesion = VoiceSession::new();
                sesion.grant_mic();
                sesion.begin_response("respuesta larga en curso");
                (sesion, guia, turno, delegado)
            });
        eventos += 1;
        let onset = Instant::now();
        if sesion.push_frame(&frame_habla(), onset).is_err() {
            errores += 1;
            continue;
        }
        let parado = cronometrar(&mut ejec, || {
            sesion.barge_in(&mut guia, &mut turno, &mut delegado, Some("sesion-acp-1"), Instant::now())
        });
        match parado {
            Some(informe) => {
                salidas += 1;
                parada_ms_total += informe.stop_latency_ms;
            }
            None => errores += 1,
        }
    }
    MedicionSeam {
        seam: SeamKind::Voz,
        procedimiento: "voice_barge_in",
        proveedor: "voice-session+guide+turn+delegate (BEG-133)".to_string(),
        fuente: FuenteMedida::RealProceso,
        entorno: entorno.clone(),
        revision_declarada: format!("{revision}; voice.vad@v1 barge-in"),
        fixture: "pcm_sintetico_determinista:onset_sobre_respuesta".to_string(),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "intervencion_inmediata_sin_espera_de_pared",
        ),
        unidades: vec![
            UnidadDeclarada::completa("paradas_completadas", salidas, reps as u64),
            UnidadDeclarada::completa("stop_latency_ms_declarado_productor", parada_ms_total, reps as u64),
            UnidadDeclarada::ausente("tokens_modelo", reps as u64),
        ],
        eventos,
        salidas,
        errores,
        not_run: Vec::new(),
    }
}

/// Filas de motores reales de voz según la sonda de BEG-133:
/// donde el binario está se mide su productor real (whisper,
/// espeak-ng); piper no tiene productor en el crate y queda
/// `NOT_RUN` aun presente; sin binario, `NOT_RUN` declarado.
pub fn medir_voz_motores_reales(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> Vec<MedicionSeam> {
    let reps = reps_efectivas(reps);
    let sondas = probe_engines();
    let mut filas = Vec::new();
    for sonda in &sondas {
        if sonda.component == "vad" {
            continue;
        }
        let procedimiento: &'static str = match sonda.id {
            "whisper" => "voice_asr_whisper_real",
            "piper" => "voice_tts_piper_real",
            _ => "voice_tts_espeak_real",
        };
        if sonda.state != EngineState::Real {
            let dimension: &'static str = match sonda.id {
                "whisper" => "whisper_real",
                "piper" => "piper_real",
                _ => "espeak_ng_real",
            };
            let motivo: &'static str = match sonda.id {
                "whisper" => "sin_binario_whisper:reconocimiento_real_not_run",
                "piper" => "sin_binario_piper:sintesis_real_not_run",
                _ => "sin_binario_espeak_ng:sintesis_real_not_run",
            };
            filas.push(fila_not_run(
                entorno,
                SeamKind::Voz,
                procedimiento,
                &format!("{} (BEG-133)", sonda.id),
                revision,
                "ninguno_sin_binario",
                dimension,
                motivo,
            ));
            continue;
        }
        match sonda.id {
            "whisper" => {
                let mut prep = LatencyHistogram::new();
                let mut ejec = LatencyHistogram::new();
                let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
                let mut caracteres: u64 = 0;
                for _ in 0..reps {
                    let muestras: Vec<i16> =
                        cronometrar(&mut prep, || vec![4000; crate::voice::SAMPLE_RATE as usize]);
                    eventos += 1;
                    match cronometrar(&mut ejec, || recognize_with_whisper(&muestras)) {
                        Ok(texto) => {
                            salidas += 1;
                            caracteres += texto.chars().count() as u64;
                        }
                        Err(_) => errores += 1,
                    }
                }
                filas.push(MedicionSeam {
                    seam: SeamKind::Voz,
                    procedimiento,
                    proveedor: format!("whisper {} (BEG-133)", sonda.version.as_deref().unwrap_or("sin-version")),
                    fuente: FuenteMedida::RealProceso,
                    entorno: entorno.clone(),
                    revision_declarada: format!("{revision}; whisper-host"),
                    fixture: "pcm_sintetico_determinista:1s_tono".to_string(),
                    triple: TripleCoste::sin_espera(prep, ejec, "espera_del_hijo_dentro_de_ejecucion:no_separable"),
                    unidades: vec![
                        UnidadDeclarada::completa("caracteres_transcritos", caracteres, reps as u64),
                        UnidadDeclarada::ausente("tokens_modelo", reps as u64),
                    ],
                    eventos,
                    salidas,
                    errores,
                    not_run: Vec::new(),
                });
            }
            "piper" => {
                filas.push(fila_not_run(
                    entorno,
                    SeamKind::Voz,
                    procedimiento,
                    "piper (BEG-133)",
                    revision,
                    "ninguno_sin_productor",
                    "piper_real",
                    "binario_presente_sin_productor_en_el_crate",
                ));
            }
            _ => {
                let mut prep = LatencyHistogram::new();
                let mut ejec = LatencyHistogram::new();
                let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
                let (mut wav_total, mut ms_total) = (0u64, 0u64);
                for _ in 0..reps {
                    let texto: &str = cronometrar(&mut prep, || "hola begira");
                    eventos += 1;
                    match cronometrar(&mut ejec, || synthesize_with_espeak(texto)) {
                        Ok(informe) => {
                            salidas += 1;
                            wav_total += informe.wav_bytes;
                            ms_total += informe.elapsed_ms;
                        }
                        Err(_) => errores += 1,
                    }
                }
                filas.push(MedicionSeam {
                    seam: SeamKind::Voz,
                    procedimiento,
                    proveedor: format!("espeak-ng {} (BEG-133)", sonda.version.as_deref().unwrap_or("sin-version")),
                    fuente: FuenteMedida::RealProceso,
                    entorno: entorno.clone(),
                    revision_declarada: format!("{revision}; espeak-ng-host"),
                    fixture: "texto_determinista:hola_begira".to_string(),
                    triple: TripleCoste::sin_espera(prep, ejec, "espera_del_hijo_dentro_de_ejecucion:no_separable"),
                    unidades: vec![
                        UnidadDeclarada::completa("wav_bytes", wav_total, reps as u64),
                        UnidadDeclarada::completa("elapsed_ms_declarado_productor", ms_total, reps as u64),
                        UnidadDeclarada::ausente("tokens_modelo", reps as u64),
                    ],
                    eventos,
                    salidas,
                    errores,
                    not_run: Vec::new(),
                });
            }
        }
    }
    filas
}

/// Mide la reproducción real interrumpida (BEG-148): un
/// tono largo suena por el destino por defecto del sistema
/// vía el productor `paplay` de BEG-148 y se corta en
/// vuelo; la ejecución es la pared completa del productor
/// (lanzar, sostener, cortar y verificar el recurso libre)
/// y las unidades llevan las dos latencias declaradas por
/// ese productor. Sin binario o sin servidor que responda,
/// fila `NOT_RUN` con el motivo cerrado del productor.
pub fn medir_voz_reproduccion_real(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> MedicionSeam {
    let reps = reps_efectivas(reps);
    let sonda = probe_playback();
    if sonda.state != EngineState::Real {
        return fila_not_run(
            entorno,
            SeamKind::Voz,
            "voice_playback_interrupt_real",
            "paplay (BEG-148)",
            revision,
            "ninguno_sin_binario",
            "reproduccion_real",
            "sin_binario_paplay:reproduccion_real_not_run",
        );
    }
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let (mut stop_total, mut played_total) = (0u64, 0u64);
    for _ in 0..reps {
        let muestras: Vec<i16> = cronometrar(&mut prep, || {
            let total = SAMPLE_RATE as usize * 8;
            (0..total)
                .map(|i| {
                    (1200.0 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / SAMPLE_RATE as f64)
                        .sin()) as i16
                })
                .collect()
        });
        eventos += 1;
        match cronometrar(&mut ejec, || {
            play_samples_and_interrupt(&muestras, Duration::from_millis(350))
        }) {
            Ok(informe) => {
                salidas += 1;
                stop_total += informe.stop_latency_ms;
                played_total += informe.played_ms;
                if !informe.resource_free || !informe.stopped_before_end {
                    errores += 1;
                }
            }
            Err(reason) if playback_not_run_reason(reason) => {
                let motivo: &'static str = if reason == PLAYBACK_NOT_RUN_NO_PLAYER {
                    "sin_binario_paplay:reproduccion_real_not_run"
                } else {
                    "sin_destino_audio:reproduccion_real_not_run"
                };
                return fila_not_run(
                    entorno,
                    SeamKind::Voz,
                    "voice_playback_interrupt_real",
                    "paplay (BEG-148)",
                    revision,
                    "tono_440hz_8s_amp1200:hold_350ms",
                    "reproduccion_real",
                    motivo,
                );
            }
            Err(_) => errores += 1,
        }
    }
    MedicionSeam {
        seam: SeamKind::Voz,
        procedimiento: "voice_playback_interrupt_real",
        proveedor: format!(
            "paplay {} (BEG-148) destino_por_defecto",
            sonda.version.as_deref().unwrap_or("sin-version")
        ),
        fuente: FuenteMedida::RealProceso,
        entorno: entorno.clone(),
        revision_declarada: format!("{revision}; voice.playback-paplay@v1"),
        fixture: "tono_440hz_8s_amp1200:hold_350ms".to_string(),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "espera_del_hijo_dentro_de_ejecucion:no_separable",
        ),
        unidades: vec![
            UnidadDeclarada::completa("paradas_reproduccion_completadas", salidas, reps as u64),
            UnidadDeclarada::completa("stop_latency_ms_declarado_productor", stop_total, reps as u64),
            UnidadDeclarada::completa("played_ms_declarado_productor", played_total, reps as u64),
            UnidadDeclarada::ausente("tokens_modelo", reps as u64),
        ],
        eventos,
        salidas,
        errores,
        not_run: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Seam actuación — puerta de validación del turno (BEG-022).
// ---------------------------------------------------------------------------

/// Mide la puerta de actuación de BEG-022 (`grant` →
/// `begin_effect` → `complete_write`): la validación que el
/// supervisor hace antes de escribir nada. Este módulo no toca
/// la PTY por diseño: los bytes escritos los declara ausentes
/// con su recuento y la escritura real queda `NOT_RUN` — el
/// supervisor es quien escribe entre `begin_effect` y
/// `complete_write`, fuera de esta medición en proceso.
pub fn medir_actuacion_turno(
    entorno: &EntornoMedicion,
    revision: &str,
    reps: u32,
) -> MedicionSeam {
    let reps = reps_efectivas(reps);
    const PAYLOAD_LEN: usize = 5;
    let mut prep = LatencyHistogram::new();
    let mut ejec = LatencyHistogram::new();
    let (mut eventos, mut salidas, mut errores) = (0u64, 0u64, 0u64);
    let mut validados: u64 = 0;
    for _ in 0..reps {
        let mut turno = cronometrar(&mut prep, || TurnManager::new("dest-1".to_string()));
        let ahora = Instant::now();
        eventos += 1;
        let concesion = cronometrar(&mut ejec, || {
            turno.grant(ahora, "agente-medicion", "demo", 7, 7, Some(4242), 30_000)
        });
        let (token, generation) = match concesion {
            Ok((vista, _)) => (vista.token, vista.generation),
            Err(_) => {
                errores += 1;
                continue;
            }
        };
        eventos += 1;
        let comienzo = cronometrar(&mut ejec, || {
            turno.begin_effect(
                ahora,
                &token,
                generation,
                "dest-1",
                "demo",
                7,
                1,
                PAYLOAD_LEN,
                7,
                Some(4242),
            )
        });
        let seq = match comienzo {
            Ok((BeginEffect::Proceed { seq }, _)) => {
                validados += 1;
                seq
            }
            Ok((BeginEffect::InquireUncertain { .. }, _)) => {
                errores += 1;
                continue;
            }
            Err(_) => {
                errores += 1;
                continue;
            }
        };
        eventos += 1;
        let _ = cronometrar(&mut ejec, || turno.complete_write(seq, true));
        salidas += 1;
    }
    MedicionSeam {
        seam: SeamKind::Actuacion,
        procedimiento: "turn_gate_validacion",
        proveedor: "turn-manager gate (BEG-022)".to_string(),
        fuente: FuenteMedida::RealProceso,
        entorno: entorno.clone(),
        revision_declarada: format!("{revision}; turn-lease@dest-1"),
        fixture: "guion_determinista:grant_begin_complete".to_string(),
        triple: TripleCoste::sin_espera(
            prep,
            ejec,
            "validacion_en_proceso_sin_espera_de_pared",
        ),
        unidades: vec![
            UnidadDeclarada::completa("efectos_validados", validados, reps as u64),
            UnidadDeclarada::completa("payload_bytes_declarados", PAYLOAD_LEN as u64 * validados, reps as u64),
            UnidadDeclarada::ausente("bytes_escritos_pty", reps as u64),
        ],
        eventos,
        salidas,
        errores,
        not_run: vec![NotRunSeam {
            dimension: "escritura_pty_real",
            motivo: "turn_solo_valida:escribe_el_supervisor_beg022",
        }],
    }
}

/// Informe completo por seam sobre el entorno actual: ejecuta
/// cada procedimiento medible (con la sonda del portal incluida)
/// y declara `NOT_RUN` lo que no tiene entorno real. Es la
/// superficie que consume la evidencia de verificación y, en su
/// día, los presupuestos de BEG-144.
pub fn informe_completo(entorno: EntornoMedicion, revision: &str) -> InformeSeams {
    const REPS_PROCESO: u32 = 4;
    const REPS_HIJO: u32 = 2;
    let portal = probe_portal();
    // Un solo libro de atención para todo el informe (BEG-144):
    // la foto final es el consumo de esta sesión de medición.
    let atencion = Arc::new(AttentionBudget::with_defaults());
    let mut mediciones = vec![
        medir_captura_wayland(&entorno, revision, &portal, REPS_PROCESO),
        medir_captura_pipelinek(&entorno, revision, REPS_PROCESO),
        medir_decision_reflex_con_atencion(&entorno, revision, REPS_PROCESO, &atencion),
        medir_decision_proveedor_local_con_atencion(
            &entorno,
            revision,
            REPS_PROCESO,
            &atencion,
        ),
        medir_decision_jev(&entorno, revision),
        medir_percepcion_dobles_con_atencion(&entorno, revision, REPS_PROCESO, &atencion),
        medir_percepcion_ocr_real(&entorno, revision, REPS_HIJO),
    ];
    mediciones.extend(medir_percepcion_modelos_reales(&entorno, revision));
    mediciones.push(medir_voz_sesion(&entorno, revision, REPS_PROCESO));
    mediciones.push(medir_voz_bargein(&entorno, revision, REPS_PROCESO));
    mediciones.extend(medir_voz_motores_reales(&entorno, revision, REPS_HIJO));
    mediciones.push(medir_voz_reproduccion_real(&entorno, revision, REPS_HIJO));
    mediciones.push(medir_actuacion_turno(&entorno, revision, REPS_PROCESO));
    InformeSeams {
        revision_begira: revision.to_string(),
        entorno,
        mediciones,
        atencion: Some(atencion.snapshot()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entorno_test() -> EntornoMedicion {
        EntornoMedicion::actual("entorno-de-prueba")
    }

    fn unidad<'a>(medicion: &'a MedicionSeam, nombre: &str) -> &'a UnidadDeclarada {
        medicion
            .unidades
            .iter()
            .find(|u| u.nombre == nombre)
            .unwrap_or_else(|| panic!("unidad {nombre} declarada"))
    }

    fn valores_unidades(medicion: &MedicionSeam) -> Vec<(&'static str, Option<u64>)> {
        medicion
            .unidades
            .iter()
            .map(|u| (u.nombre, u.valor_total))
            .collect()
    }

    fn afirmar_triple(medicion: &MedicionSeam, prep: u64, ejec: u64) {
        assert!(medicion.triple.validar().is_ok(), "{medicion:?}");
        assert_eq!(
            medicion.triple.preparacion.as_ref().map(|h| h.samples()),
            Some(prep),
            "preparacion: {medicion:?}"
        );
        assert_eq!(medicion.triple.ejecucion.samples(), ejec, "ejecucion");
        assert!(medicion.triple.espera.is_none(), "espera ausente declarada");
        assert!(medicion.triple.espera_ausencia.is_some());
    }

    #[test]
    fn captura_wayland_mide_reproduce_y_declara_pipewire_not_run() {
        let entorno = entorno_test();
        let portal = probe_portal();
        let una = medir_captura_wayland(&entorno, "test-rev", &portal, 3);
        let otra = medir_captura_wayland(&entorno, "test-rev", &portal, 3);
        // Reproducible sobre el mismo fixture: recuentos y unidades
        // idénticos; solo la pared varía (no se compara).
        assert_eq!(una.eventos, 9);
        assert_eq!(una.salidas, 9);
        assert_eq!(una.errores, 0);
        assert_eq!(valores_unidades(&una), valores_unidades(&otra));
        assert_eq!(unidad(&una, "tiles_por_frame").valor_total, Some(16));
        assert_eq!(unidad(&una, "regiones_emitidas").valor_total, Some(6));
        afirmar_triple(&una, 3, 9);
        // El transporte real no se ejecutó: NOT_RUN con motivo, y el
        // motor medido no lo disfraza.
        assert_eq!(una.not_run.len(), 1);
        assert_eq!(una.not_run[0].dimension, "transporte_pipewire_captura_real");
        let json = una.to_json();
        assert!(json.contains("bytes_delta_estimados_reconstruccion"), "{json}");
        assert!(json.contains("\"entorno\""), "{json}");
    }

    #[test]
    fn captura_pipelinek_fixture_real_reproduce() {
        let entorno = entorno_test();
        let una = medir_captura_pipelinek(&entorno, "test-rev", 3);
        let otra = medir_captura_pipelinek(&entorno, "test-rev", 3);
        assert_eq!(una.eventos, 27);
        assert_eq!(una.salidas, 3);
        assert_eq!(una.errores, 0);
        assert_eq!(valores_unidades(&una), valores_unidades(&otra));
        // El cursor terminal del fixture real es seq 9 por repetición.
        assert_eq!(unidad(&una, "eventos_cursor_terminal_seq").valor_total, Some(27));
        assert!(unidad(&una, "bytes_explicacion").valor_total.unwrap_or(0) > 0);
        afirmar_triple(&una, 3, 3);
        let inferencias = unidad(&una, "inferencias");
        assert_eq!(inferencias.valor_total, None);
        assert_eq!(inferencias.declarado_en, 0);
        assert_eq!(inferencias.total_en, 3);
        assert_eq!(una.fuente, FuenteMedida::FixtureVersionado);
        assert_eq!(una.not_run[0].dimension, "seguimiento_vivo_pipelinek");
    }

    #[test]
    fn decision_reflex_mide_y_espera_ausente() {
        let entorno = entorno_test();
        let una = medir_decision_reflex(&entorno, "test-rev", 3);
        let otra = medir_decision_reflex(&entorno, "test-rev", 3);
        assert_eq!(una.eventos, 12);
        assert_eq!(una.salidas, 6, "error oculto + timeout por repeticion");
        assert_eq!(una.errores, 0);
        assert_eq!(valores_unidades(&una), valores_unidades(&otra));
        assert_eq!(unidad(&una, "ms_logicos_avanzados").valor_total, Some(13_500));
        afirmar_triple(&una, 3, 15);
        assert_eq!(una.not_run.len(), 0);
    }

    #[test]
    fn decision_local_separa_latencia_simulada_de_pared() {
        let entorno = entorno_test();
        let una = medir_decision_proveedor_local(&entorno, "test-rev", 3);
        let otra = medir_decision_proveedor_local(&entorno, "test-rev", 3);
        assert_eq!(una.eventos, 9);
        assert_eq!(una.salidas, 9);
        assert_eq!(una.errores, 0);
        assert_eq!(valores_unidades(&una), valores_unidades(&otra));
        assert_eq!(unidad(&una, "coste_unidades_proveedor").valor_total, Some(0));
        assert_eq!(unidad(&una, "inferencias_llamadas_lote").valor_total, Some(3));
        // 5 ms lógicos declarados por repetición: simulación, no pared.
        assert_eq!(unidad(&una, "latencia_simulada_declarada_ms").valor_total, Some(15));
        afirmar_triple(&una, 3, 3);
        let json = una.to_json();
        assert!(json.contains("latencia_simulada_declarada_ms"), "{json}");
        assert!(json.contains("\"ejecucion\":{"), "{json}");
    }

    #[test]
    fn jev_not_run_no_es_pass() {
        let entorno = entorno_test();
        let fila = medir_decision_jev(&entorno, "test-rev");
        assert_eq!(fila.fuente, FuenteMedida::NotRun);
        assert_eq!(fila.triple.ejecucion.samples(), 0);
        assert_eq!(fila.eventos, 0);
        assert_eq!(fila.not_run.len(), 1);
        assert_eq!(fila.not_run[0].dimension, "jev_real");
        assert!(fila.not_run[0].motivo.len() > 4);
        let informe = InformeSeams {
            revision_begira: "test-rev".to_string(),
            entorno,
            mediciones: vec![fila],
            atencion: None,
        };
        assert_eq!(informe.veredicto(), "informe_con_not_run");
        let json = informe.to_json();
        assert!(json.contains("\"atencion\":{\"state\":\"absent\""), "{json}");
        assert!(json.contains("\"not_run_es_pass\":false"), "{json}");
        assert!(!json.contains("\"veredicto\":\"informe_completo\""), "{json}");
    }

    #[test]
    fn percepcion_dobles_cobra_presupuesto_y_salta_semantica() {
        let entorno = entorno_test();
        let una = medir_percepcion_dobles(&entorno, "test-rev", 3);
        let otra = medir_percepcion_dobles(&entorno, "test-rev", 3);
        assert_eq!(una.eventos, 6);
        assert_eq!(una.salidas, 3);
        assert_eq!(una.errores, 0);
        assert_eq!(valores_unidades(&una), valores_unidades(&otra));
        assert_eq!(
            unidad(&una, "gpu_unidades_cobradas").valor_total,
            Some(AdapterKind::Ocr.gpu_units() * 3)
        );
        assert_eq!(
            unidad(&una, "cpu_unidades_cobradas").valor_total,
            Some(AdapterKind::Ocr.cpu_units() * 3)
        );
        assert_eq!(unidad(&una, "saltos_semantica_primero").valor_total, Some(3));
        assert_eq!(unidad(&una, "inferencias_doble_llamadas").valor_total, Some(3));
        assert_eq!(una.fuente, FuenteMedida::DobleEtiquetado);
        afirmar_triple(&una, 3, 6);
    }

    #[test]
    fn percepcion_ocr_real_segun_sonda_y_modelos_not_run() {
        let entorno = entorno_test();
        let fila = medir_percepcion_ocr_real(&entorno, "test-rev", 2);
        if probe_tesseract().present {
            assert_eq!(fila.fuente, FuenteMedida::RealProceso);
            assert_eq!(fila.salidas, 2);
            assert_eq!(fila.errores, 0);
            assert_eq!(fila.triple.ejecucion.samples(), 2);
            assert!(
                unidad(&fila, "lineas_reconocidas").valor_total.unwrap_or(0) >= 2,
                "la imagen versionada se lee: {fila:?}"
            );
            assert_eq!(fila.not_run.len(), 0);
        } else {
            assert_eq!(fila.fuente, FuenteMedida::NotRun);
            assert_eq!(fila.triple.ejecucion.samples(), 0);
            assert_eq!(fila.not_run[0].dimension, "ocr_real_tesseract");
        }
        let modelos = medir_percepcion_modelos_reales(&entorno, "test-rev");
        assert_eq!(modelos.len(), 2);
        assert_eq!(modelos[0].not_run[0].dimension, "omniparser_real");
        assert_eq!(modelos[1].not_run[0].dimension, "dexter_real");
        for fila in &modelos {
            assert_eq!(fila.triple.ejecucion.samples(), 0);
            assert_eq!(fila.salidas, 0);
        }
    }

    #[test]
    fn voz_sesion_mide_y_no_retiene() {
        let entorno = entorno_test();
        let una = medir_voz_sesion(&entorno, "test-rev", 3);
        let otra = medir_voz_sesion(&entorno, "test-rev", 3);
        assert_eq!(una.eventos, 27);
        assert_eq!(una.errores, 0);
        assert_eq!(valores_unidades(&una), valores_unidades(&otra));
        assert_eq!(unidad(&una, "enunciados_completados").valor_total, Some(3));
        assert_eq!(unidad(&una, "finales_doble").valor_total, Some(3));
        // Sin aprobación expresa la retención medida es cero.
        assert_eq!(unidad(&una, "bytes_audio_retenidos").valor_total, Some(0));
        assert_eq!(una.fuente, FuenteMedida::DobleEtiquetado);
        afirmar_triple(&una, 3, 27);
    }

    #[test]
    fn voz_bargein_para_y_declara() {
        let entorno = entorno_test();
        let una = medir_voz_bargein(&entorno, "test-rev", 3);
        let otra = medir_voz_bargein(&entorno, "test-rev", 3);
        assert_eq!(una.eventos, 3);
        assert_eq!(una.salidas, 3);
        assert_eq!(una.errores, 0);
        // La latencia de parada puede caer bajo la resolución de
        // 1 ms del productor: se afirma el recuento, no el valor.
        assert_eq!(unidad(&una, "paradas_completadas").valor_total, Some(3));
        assert_eq!(
            unidad(&una, "stop_latency_ms_declarado_productor").declarado_en,
            3
        );
        assert_eq!(
            unidad(&una, "paradas_completadas").valor_total,
            unidad(&otra, "paradas_completadas").valor_total
        );
        afirmar_triple(&una, 3, 3);
    }

    #[test]
    fn voz_motores_segun_sonda() {
        let entorno = entorno_test();
        let filas = medir_voz_motores_reales(&entorno, "test-rev", 1);
        assert_eq!(filas.len(), 3, "whisper, piper, espeak-ng: {filas:?}");
        let sondas = probe_engines();
        for fila in &filas {
            assert!(fila.triple.validar().is_ok());
            if fila.fuente == FuenteMedida::NotRun {
                assert_eq!(fila.triple.ejecucion.samples(), 0);
                assert_eq!(fila.not_run.len(), 1);
            }
        }
        let espeak = filas
            .iter()
            .find(|f| f.procedimiento == "voice_tts_espeak_real")
            .expect("fila espeak-ng");
        let presente = sondas.iter().any(|s| s.id == "espeak-ng" && s.state == EngineState::Real);
        if presente {
            assert_eq!(espeak.fuente, FuenteMedida::RealProceso);
            assert_eq!(espeak.salidas, 1);
            assert!(
                unidad(espeak, "wav_bytes").valor_total.unwrap_or(0) > 0,
                "WAV real medido: {espeak:?}"
            );
        } else {
            assert_eq!(espeak.fuente, FuenteMedida::NotRun);
            assert_eq!(espeak.not_run[0].dimension, "espeak_ng_real");
        }
    }

    #[test]
    fn voz_reproduccion_real_segun_sonda_o_not_run() {
        let entorno = entorno_test();
        let sonda = probe_playback();
        let fila = medir_voz_reproduccion_real(&entorno, "test-rev", 2);
        assert!(fila.triple.validar().is_ok(), "{fila:?}");
        assert_eq!(fila.procedimiento, "voice_playback_interrupt_real");
        if fila.fuente == FuenteMedida::NotRun {
            // Sin binario o sin servidor: NOT_RUN cerrado, cero
            // muestras — jamás una medición fingida.
            assert_eq!(fila.triple.ejecucion.samples(), 0, "{fila:?}");
            assert_eq!(fila.not_run.len(), 1);
            assert_eq!(fila.not_run[0].dimension, "reproduccion_real");
            assert!(
                fila.not_run[0].motivo.contains("reproduccion_real_not_run"),
                "{}",
                fila.not_run[0].motivo
            );
            if sonda.state != EngineState::Real {
                assert!(crate::voice::find_binary(crate::voice::PLAYBACK_PLAYER).is_none());
            }
            println!("BEG148-SEAM-PLAYBACK NOT_RUN {}", fila.not_run[0].motivo);
            return;
        }
        // Con destino real: dos paradas completas, recurso
        // libre en ambas y latencias declaradas por el
        // productor con su recuento (la pared no se compara).
        assert_eq!(fila.fuente, FuenteMedida::RealProceso, "{fila:?}");
        assert_eq!(fila.eventos, 2, "{fila:?}");
        assert_eq!(fila.salidas, 2, "{fila:?}");
        assert_eq!(fila.errores, 0, "{fila:?}");
        assert_eq!(
            unidad(&fila, "paradas_reproduccion_completadas").valor_total,
            Some(2)
        );
        assert_eq!(
            unidad(&fila, "stop_latency_ms_declarado_productor").declarado_en,
            2
        );
        assert_eq!(
            unidad(&fila, "played_ms_declarado_productor").declarado_en,
            2
        );
        assert!(
            unidad(&fila, "played_ms_declarado_productor")
                .valor_total
                .unwrap_or(0)
                >= 600,
            "se sonó antes de cortar en cada repetición: {fila:?}"
        );
        println!(
            "BEG148-SEAM-PLAYBACK-REAL stop_ms={:?} played_ms={:?}",
            unidad(&fila, "stop_latency_ms_declarado_productor").valor_total,
            unidad(&fila, "played_ms_declarado_productor").valor_total
        );
    }

    #[test]
    fn actuacion_valida_y_declara_not_run_pty() {
        let entorno = entorno_test();
        let una = medir_actuacion_turno(&entorno, "test-rev", 3);
        let otra = medir_actuacion_turno(&entorno, "test-rev", 3);
        assert_eq!(una.eventos, 9);
        assert_eq!(una.salidas, 3);
        assert_eq!(una.errores, 0);
        assert_eq!(valores_unidades(&una), valores_unidades(&otra));
        assert_eq!(unidad(&una, "efectos_validados").valor_total, Some(3));
        assert_eq!(unidad(&una, "payload_bytes_declarados").valor_total, Some(15));
        let escritos = unidad(&una, "bytes_escritos_pty");
        assert_eq!(escritos.valor_total, None);
        assert_eq!(escritos.declarado_en, 0);
        assert_eq!(escritos.total_en, 3);
        assert_eq!(una.not_run[0].dimension, "escritura_pty_real");
        afirmar_triple(&una, 3, 9);
    }

    #[test]
    fn triple_coherente_y_dimension_ausente_con_recuento() {
        let medido = TripleCoste::medido(
            LatencyHistogram::new(),
            LatencyHistogram::new(),
            LatencyHistogram::new(),
        );
        assert!(medido.validar().is_ok());
        let no = TripleCoste::no_medido("motivo");
        assert!(no.validar().is_ok());
        let incoherente = TripleCoste {
            preparacion: Some(LatencyHistogram::new()),
            preparacion_ausencia: Some("doble"),
            ejecucion: LatencyHistogram::new(),
            espera: None,
            espera_ausencia: Some("motivo"),
        };
        assert!(incoherente.validar().is_err());
        let ausente = UnidadDeclarada::ausente("tokens_modelo", 4);
        assert_eq!(ausente.valor_total, None);
        assert_eq!(ausente.declarado_en, 0);
        assert_eq!(ausente.total_en, 4);
        assert!(ausente.to_json().contains("\"valor\":null"));
    }

    #[test]
    fn informe_completo_cubre_los_cinco_seams_e_imprime() {
        // La revisión declarada de la corrida de evidencia la fija
        // quien verifica (SEAM_REPORT_REVISION); sin fijarla, el
        // marcador de prueba. Jamás se descubre aquí.
        let revision = std::env::var("SEAM_REPORT_REVISION")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "test-rev".to_string());
        let informe = informe_completo(entorno_test(), &revision);
        for kind in SeamKind::ALL {
            assert!(
                informe.mediciones.iter().any(|m| m.seam == kind),
                "seam cubierto: {:?}",
                kind.as_str()
            );
        }
        for fila in &informe.mediciones {
            assert!(!fila.revision_declarada.is_empty(), "{fila:?}");
            assert!(!fila.entorno.sistema.is_empty());
            assert!(fila.triple.validar().is_ok(), "{fila:?}");
            if fila.fuente == FuenteMedida::NotRun {
                assert_eq!(fila.triple.ejecucion.samples(), 0, "{fila:?}");
                assert!(!fila.not_run.is_empty(), "{fila:?}");
            }
        }
        // PipeWire real es NOT_RUN siempre aqui: el informe nunca
        // puede ser completo en este entorno.
        assert_eq!(informe.veredicto(), "informe_con_not_run");
        let json = informe.to_json();
        assert!(json.contains("\"not_run_es_pass\":false"), "{json}");
        println!("INFORME-SEAM-143 {json}");
    }

    #[test]
    fn superficie_sin_red_ni_procesos_propios() {
        // Este modulo compone productores; el unico proceso hijo
        // posible entra por ellos (tesseract/espeak/sondas ya
        // existentes). Aqui no hay red ni `Command` directos.
        let src = include_str!("seam_measure.rs");
        // Agujas construidas sin literal completo: el propio test
        // no debe contener la cadena que prohibe.
        let red = ["std", "::net"].concat();
        let procesos = ["Command", "::new"].concat();
        let sockets = ["Tcp", "Stream"].concat();
        assert!(!src.contains(&red), "sin red");
        assert!(!src.contains(&procesos), "sin procesos propios");
        assert!(!src.contains(&sockets), "sin sockets");
    }

    /// BEG-144 AC3: un solo libro compartido acumula las
    /// clases cableadas de los tres procedimientos y el
    /// informe lo refleja con su foto por clase.
    #[test]
    fn atencion_compartida_acumula_clases_del_informe() {
        let entorno = entorno_test();
        let atencion = Arc::new(AttentionBudget::with_defaults());
        let reflex = medir_decision_reflex_con_atencion(&entorno, "test-rev", 2, &atencion);
        let local = medir_decision_proveedor_local_con_atencion(
            &entorno,
            "test-rev",
            2,
            &atencion,
        );
        let dobles = medir_percepcion_dobles_con_atencion(&entorno, "test-rev", 2, &atencion);
        // Recuentos declarados por procedimiento (reps = 2):
        // Reflex cobra 5 llamadas basicas por repeticion, el
        // lote local 3 unidades semanticas y el OCR 1 neuronal.
        assert_eq!(
            unidad(&reflex, "atencion_basica_unidades_cobradas").valor_total,
            Some(10)
        );
        assert_eq!(
            unidad(&local, "atencion_semantica_unidades_cobradas").valor_total,
            Some(6)
        );
        assert_eq!(
            unidad(&local, "atencion_semantica_denegadas").valor_total,
            Some(0)
        );
        assert_eq!(
            unidad(&dobles, "atencion_neuronal_unidades_cobradas").valor_total,
            Some(2)
        );
        assert_eq!(
            unidad(&dobles, "atencion_neuronal_denegadas").valor_total,
            Some(0)
        );
        let snap = atencion.snapshot();
        assert_eq!(snap.basica.used_units, 10);
        assert_eq!(snap.semantica.used_units, 6);
        assert_eq!(snap.neuronal.used_units, 2);
        assert_eq!(snap.profunda.used_units, 0);
        assert_eq!(snap.profunda.limit_units, 4);
        let informe = InformeSeams {
            revision_begira: "test-rev".to_string(),
            entorno,
            mediciones: vec![reflex, local, dobles],
            atencion: Some(snap),
        };
        let json = informe.to_json();
        assert!(json.contains("\"atencion\":{\"schema\":\"begira-attention-budget\""), "{json}");
        assert!(json.contains("\"clase\":\"percepcion_neuronal\""), "{json}");
    }

    /// Prueba explícita de agotamiento en el seam (AC1+AC2):
    /// con todo lo costoso a cero, percepción y decisión
    /// deniegan declarado (errores contados, inferencias 0) y
    /// el motor determinista sigue midiendo igual.
    #[test]
    fn atencion_a_cero_deniega_costoso_y_mide_determinista() {
        use crate::attention::AttentionLimits;
        let entorno = entorno_test();
        let agotado = Arc::new(AttentionBudget::new(AttentionLimits::zero_costly()));
        let dobles = medir_percepcion_dobles_con_atencion(&entorno, "test-rev", 2, &agotado);
        assert_eq!(dobles.salidas, 0, "sin hueco neuronal no hay candidatos");
        assert_eq!(dobles.errores, 2, "una denegacion declarada por repeticion");
        assert_eq!(
            unidad(&dobles, "inferencias_doble_llamadas").valor_total,
            Some(0),
            "denegado: el doble nunca fue llamado"
        );
        assert_eq!(
            unidad(&dobles, "atencion_neuronal_denegadas").valor_total,
            Some(2)
        );
        // La via semantica que cubre sigue contando saltos.
        assert_eq!(
            unidad(&dobles, "saltos_semantica_primero").valor_total,
            Some(2)
        );

        let local = medir_decision_proveedor_local_con_atencion(
            &entorno,
            "test-rev",
            2,
            &agotado,
        );
        assert_eq!(local.salidas, 0);
        assert_eq!(local.errores, 2);
        assert_eq!(
            unidad(&local, "atencion_semantica_denegadas").valor_total,
            Some(2)
        );
        assert_eq!(
            unidad(&local, "atencion_semantica_unidades_cobradas").valor_total,
            Some(0)
        );

        // Lo determinista no se entera del presupuesto costoso.
        let reflex =
            medir_decision_reflex_con_atencion(&entorno, "test-rev", 2, &agotado);
        assert_eq!(reflex.errores, 0);
        assert_eq!(reflex.salidas, 4, "2 por repeticion, como sin presupuesto");
        assert_eq!(
            unidad(&reflex, "atencion_basica_unidades_cobradas").valor_total,
            Some(10)
        );

        let snap = agotado.snapshot();
        assert_eq!(snap.neuronal.denied, 2);
        assert_eq!(snap.semantica.denied, 2);
        assert_eq!(snap.basica.denied, 0);
        assert_eq!(snap.basica.used_units, 10);
    }
}
