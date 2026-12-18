//! Contrato agnostico `Predictor` y baseline EWMA/CUSUM
//! para anticipar desviaciones (BEG-134).
//!
//! Que es: un sobre tipado para pedir a un predictor que
//! anticipe el valor de una serie medida —presion de cola y
//! latencia por etapas de `pressure.rs` (BEG-031/BEG-125)—
//! a un **horizonte** declarado (pasos adelante), con su
//! **incertidumbre** (intervalo) y la **revision** de la
//! situacion (BEG-121) sobre la que se calculo. La
//! referencia del contrato es el patron de BEG-127
//! (`DecisionProvider`): identidad y version del proveedor,
//! revision calculada, abstencion declarada y descarte
//! honesto contado. El contrato es agnostico a proposito:
//! el baseline determinista EWMA/CUSUM de este modulo es UN
//! proveedor real; un modelo del mundo (JEPA u otro) seria
//! otro `Predictor` detras del mismo sobre en BEG-135, sin
//! cambiar consumidores. Los consumidores ven
//! [`ForecastOutcome`] y [`Prediction`], nunca al proveedor.
//!
//! Invariante innegociable: una prediccion NUNCA es
//! evidencia. Sale como dato **deducido**
//! ([`Prediction`]: nivel `deduced`, base `BasisRef::Rule`
//! al predictor y su version, `predict.<proveedor>@v<version>`
//! registrada en `ontology::BASIS_REGISTRY` como en
//! BEG-112, con la revision de entrada y el horizonte) y
//! su JSON lo declara con `verified:false` y
//! `evidence:false`. Jamas `verified`: predecir no comprueba.
//!
//! Deriva y abstencion: el baseline vigila la serie con un
//! CUSUM estandarizado sobre la ventana monitorizada
//! (segunda mitad) contra la referencia de la primera
//! mitad. Fuera de regimen —deriva detectada, historia
//! insuficiente u horizonte excesivo— el predictor se
//! **abstiene declarado** ([`PredictAbstainReason`]) en vez
//! de extrapolar: abstenerse no emite prediccion, no
//! archiva pendiente y no rompe al consumidor; se cuenta.
//!
//! Revision obsoleta: [`PredictorEngine::forecast`]
//! descarta toda peticion cuya `data_revision` no sea la
//! revision de cabeza de la serie (`stale_forecasts`),
//! patron BEG-127: predecir sobre una foto vieja de la
//! situacion es un descarte contado, nunca una prediccion
//! silenciosa. Lo mismo aplica a muestras con revision
//! regresada (`stale_samples`).
//!
//! Error medido, no afirmado: cada prediccion emitida
//! queda **pendiente** archivada con su paso objetivo; al
//! observarse ese paso, [`PredictorEngine::observe`]
//! la puntua (error con signo, error absoluto, dentro o
//! fuera del intervalo) y el par prediccion/observacion
//! queda archivado en el libro de puntuadas. Los agregados
//! ([`ScoreMetrics`]: MAE, RMSE, sesgo y cobertura del
//! intervalo) se calculan SOLO sobre pares archivados; sin
//! pares no hay metrica afirmada (`n=0` declarado). Una
//! observacion sin prediccion pendiente no fabrica score
//! alguno.
//!
//! Materia prima: las series que alimenta el motor son
//! las medidas de presion/latencia ya existentes —
//! vocabulario cerrado [`SeriesKind`] sobre los campos del
//! libro de BEG-031 y de las etapas de BEG-125—;
//! [`observe_pressure`] vuelca las medias del snapshot de
//! presion` sin tocar `pressure.rs`. Sin disco, sin red,
//! sin dependencias nuevas; memoria acotada por las cotas
//! `MAX_*` con descarte contado. Nada aqui es un modelo
//! aprendido: el baseline es una regla determinista
//! declarada (EWMA + CUSUM), y su error se mide como el de
//! cualquier otro proveedor.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};

use crate::evidence::json_string;
use crate::ontology::{basis_registration, BasisKind, BasisRef, Classified, ObservationLevel};
use crate::pressure::PressureSnapshot;

/// Series retenidas a la vez en el motor.
pub const MAX_SERIES: usize = 64;
/// Muestras retenidas por serie (anillo; rota la mas antigua).
pub const MAX_SAMPLES_PER_SERIES: usize = 256;
/// Predicciones pendientes de observacion retenidas.
pub const MAX_PENDING_PREDICTIONS: usize = 256;
/// Pares prediccion/observacion archivados retenidos.
pub const MAX_SCORED: usize = 1024;
/// Horizonte maximo en pasos: mas alla, abstencion declarada.
pub const MAX_HORIZON_STEPS: u32 = 100;
/// Muestras de historia que se pasan como maximo al predictor.
pub const MAX_HISTORY_FOR_PROVIDER: usize = 128;
/// Longitud maxima de identificadores (serie, entidad).
pub const MAX_ID_LEN: usize = 64;

/// Nombre propio del sobre de prediccion. Sin literal de
/// tarea en el payload (contrato BEG-113).
pub const PREDICT_SCHEMA: &str = "begira-prediction";
/// Version del esquema de prediccion emitido aqui.
pub const PREDICT_SCHEMA_VERSION: u32 = 1;

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ID_LEN
        && value
            .chars()
            .all(|c| c >= ' ' && c != '\u{7f}' && c != '"' && c != '\\')
}

fn fmt3(value: f64) -> String {
    format!("{value:.3}")
}

/// Serie medible: vocabulario cerrado sobre las medidas de
/// presion (BEG-031) y latencia por etapas (BEG-125) que el
/// libro de `pressure.rs` ya produce. La unidad viaja en
/// el nombre; mezclar unidades en una serie es error
/// declarado (`serie_no_corresponde` en el motor).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SeriesKind {
    /// Espera del origen en cola, media por entrega (ms).
    OriginWaitMs,
    /// Evaluacion local por entrega, media (ms).
    EvalMs,
    /// Extremo a extremo por evento, media (ms).
    EndToEndMs,
    /// Entregas pendientes en cola (conteo).
    QueuePending,
    /// Bytes retenidos en cola (bytes).
    BufferedBytes,
}

impl SeriesKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SeriesKind::OriginWaitMs => "origin_wait_ms",
            SeriesKind::EvalMs => "eval_ms",
            SeriesKind::EndToEndMs => "end_to_end_ms",
            SeriesKind::QueuePending => "queue_pending",
            SeriesKind::BufferedBytes => "buffered_bytes",
        }
    }

    pub const ALL: [SeriesKind; 5] = [
        SeriesKind::OriginWaitMs,
        SeriesKind::EvalMs,
        SeriesKind::EndToEndMs,
        SeriesKind::QueuePending,
        SeriesKind::BufferedBytes,
    ];
}

/// Una muestra observada de una serie: paso monotono por
/// serie, valor finito y revision de la situacion (BEG-121)
/// en que se observo. El valor es de la fuente que alimenta
/// (observado); lo deducido es la prediccion que sale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeriesSample {
    pub step: u64,
    pub value: f64,
    pub revision: u64,
}

/// Peticion de prediccion: serie y entidad con revision,
/// horizonte en pasos e instante de emision en ms
/// monotonicos tipados. La revision de datos es obligatoria
/// en la salida: una prediccion sin revision de entrada no
/// existe en este contrato.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PredictionRequest {
    pub series_id: String,
    pub kind: SeriesKind,
    pub entity_id: String,
    pub data_revision: u64,
    pub horizon_steps: u32,
    pub issued_at_ms: u64,
}

impl PredictionRequest {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !valid_id(&self.series_id) || !valid_id(&self.entity_id) {
            return Err("identificador_invalido");
        }
        if self.horizon_steps == 0 {
            return Err("horizonte_invalido");
        }
        Ok(())
    }
}

/// Motivo cerrado de abstencion de un predictor. Abstenerse
/// es un resultado legitimo y declarado: fuera de regimen
/// no se extrapola, y quien pidio la prediccion recibe la
/// abstencion contada, no un numero inventado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredictAbstainReason {
    /// Historia por debajo del minimo declarado del proveedor.
    InsufficientHistory,
    /// Deriva detectada por CUSUM: la serie salio del regimen
    /// de referencia; predecir seria extrapolar a ciegas.
    DriftDetected,
    /// Horizonte por encima del maximo declarado.
    HorizonTooFar,
}

impl PredictAbstainReason {
    pub fn as_str(self) -> &'static str {
        match self {
            PredictAbstainReason::InsufficientHistory => "insufficient_history",
            PredictAbstainReason::DriftDetected => "drift_detected",
            PredictAbstainReason::HorizonTooFar => "horizon_too_far",
        }
    }
}

/// Borrador que devuelve un predictor: valor puntual con su
/// intervalo de incertidumbre al horizonte pedido, la
/// revision sobre la que calculo y senales declaradas del
/// calculo (muestras usadas, nivel EWMA, CUSUM maximo). El
/// motor lo contrasta antes de archivarlo como prediccion.
#[derive(Clone, Debug, PartialEq)]
pub struct PredictionDraft {
    pub value: f64,
    pub lower: f64,
    pub upper: f64,
    pub sigma: f64,
    pub computed_revision: u64,
    pub samples_used: usize,
    pub ewma_level: f64,
    pub cusum_max: f64,
}

/// Salida del proveedor ante una peticion: prediccion
/// borrador o abstencion tipada. Nunca un error de texto
/// libre ni un numero sin intervalo.
#[derive(Clone, Debug, PartialEq)]
pub enum ForecastDraft {
    Predicted(PredictionDraft),
    Abstained { reason: PredictAbstainReason },
}

/// Predictor intercambiable tras el contrato. Agnóstico a
/// proposito: nada en la peticion ni en la prediccion
/// nombra un algoritmo, asi que el baseline EWMA/CUSUM de
/// este modulo y un futuro modelo del mundo ocupan el
/// mismo sobre ante [`PredictorEngine::forecast`]. La
/// identidad y la version del proveedor son parte de la
/// base de cada prediccion (`predict.<id>@v<version>`).
pub trait Predictor {
    /// Identidad estable del predictor (sin espacios).
    fn predictor_id(&self) -> &str;
    /// Version del predictor, entera y monotona por
    /// identidad: cambiar de version cambia la base.
    fn predictor_version(&self) -> u32;
    /// Pronostica `request.horizon_steps` pasos adelante
    /// desde `history` (valores en orden de observacion,
    /// ya acotados por el motor), o se abstiene declarado.
    fn forecast(&self, request: &PredictionRequest, history: &[f64]) -> ForecastDraft;
}

/// Base tipada de una prediccion: referencia `Rule` a
/// `predict.<proveedor>@v<version>`. Como en BEG-112, el
/// registro es cerrado: un predictor cuya base no este
/// registrada no produce predicciones (se cuenta en
/// `discarded_unregistered_basis`), nunca una base libre.
pub fn predict_basis(predictor_id: &str, version: u32) -> BasisRef {
    BasisRef::rule(format!("predict.{predictor_id}@v{version}"))
}

/// Prediccion archivada: valor deducido con horizonte,
/// incertidumbre y revision de entrada. Nunca es evidencia
/// ni permiso: su nivel es siempre `deduced`, su base la
/// del predictor y su version, y su JSON lo declara con
/// `verified:false` y `evidence:false`.
#[derive(Clone, Debug, PartialEq)]
pub struct Prediction {
    pub series_id: String,
    pub kind: SeriesKind,
    pub entity_id: String,
    pub level: ObservationLevel,
    pub basis: BasisRef,
    pub predictor_id: String,
    pub predictor_version: u32,
    /// Revision de los datos de entrada sobre la que se
    /// calculo (validada igual a la de cabeza de la serie).
    pub revision: u64,
    /// Horizonte pedido, en pasos.
    pub horizon_steps: u32,
    /// Paso objetivo: ultimo paso observado + horizonte.
    pub target_step: u64,
    pub issued_at_ms: u64,
    pub value: f64,
    pub lower: f64,
    pub upper: f64,
    /// Desviacion declarada al horizonte (crece con el).
    pub sigma: f64,
    pub samples_used: usize,
    pub ewma_level: f64,
    pub cusum_max: f64,
}

impl Prediction {
    /// Contraste en frontera: nivel deducido, base del
    /// predictor y su version, referencia registrada,
    /// intervalo que contiene al valor y sigma finita no
    /// negativa. Forzar `verified` o una base de evidencia
    /// falla aqui con el motivo, como en BEG-127.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.level != ObservationLevel::Deduced {
            return Err("nivel_no_deducido");
        }
        if self.basis.kind() != BasisKind::Rule
            || self.basis.id() != predict_basis(&self.predictor_id, self.predictor_version).id()
        {
            return Err("base_no_corresponde");
        }
        if !self.value.is_finite()
            || !self.lower.is_finite()
            || !self.upper.is_finite()
            || !self.sigma.is_finite()
            || self.sigma < 0.0
            || self.lower > self.value
            || self.value > self.upper
        {
            return Err("intervalo_invalido");
        }
        Classified::deduced((), self.basis.clone()).validate()
    }

    /// Entrada clasificada para la exportacion comun de
    /// ontology: se lee siempre `deduced`, jamas verificado.
    pub fn as_entry(&self, name: &str) -> crate::ontology::ClassifiedEntry {
        Classified::deduced(self.to_json(), self.basis.clone()).to_entry(name)
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"series\":{},\"kind\":{},\"entity\":{},\"level\":{},\"basis_kind\":{},\"basis_id\":{},\"basis\":{},\"predictor\":{},\"predictor_version\":{},\"revision\":{},\"horizon_steps\":{},\"target_step\":{},\"issued_at_ms\":{},\"value\":{},\"lower\":{},\"upper\":{},\"sigma\":{},\"samples_used\":{},\"ewma_level\":{},\"cusum_max\":{},\"verified\":false,\"evidence\":false}}",
            json_string(PREDICT_SCHEMA),
            PREDICT_SCHEMA_VERSION,
            json_string(&self.series_id),
            json_string(self.kind.as_str()),
            json_string(&self.entity_id),
            json_string(self.level.as_str()),
            json_string(self.basis.kind().as_str()),
            json_string(self.basis.id()),
            json_string(&self.basis.render()),
            json_string(&self.predictor_id),
            self.predictor_version,
            self.revision,
            self.horizon_steps,
            self.target_step,
            self.issued_at_ms,
            fmt3(self.value),
            fmt3(self.lower),
            fmt3(self.upper),
            fmt3(self.sigma),
            self.samples_used,
            fmt3(self.ewma_level),
            fmt3(self.cusum_max),
        )
    }
}

/// Baseline determinista EWMA/CUSUM: el proveedor real de
/// esta tarea. Nivel EWMA sobre la historia como valor
/// puntual (sin extrapolacion de tendencia: el pronostico
/// es plano y la incertidumbre es lo que crece con el
/// horizonte, `sigma * sqrt(horizonte)`), varianza EWMA de
/// residuales como escala, e intervalo al ~95 % declarado
/// (`1.96 * sigma_h`). La deriva se vigila con CUSUM
/// bilateral estandarizado por la referencia (primera
/// mitad) sobre la ventana monitorizada (segunda mitad):
/// si el CUSUM maximo supera el umbral, se abstiene.
/// Funcion pura de la historia recibida: mismos valores,
/// misma prediccion, sin estado entre llamadas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EwmaCusumPredictor {
    /// Peso del EWMA y de la varianza EWMA, en (0, 1).
    pub alpha: f64,
    /// Holgura del CUSUM (`k`), en desvaciones de referencia.
    pub cusum_k: f64,
    /// Umbral del CUSUM (`h`): por encima, deriva declarada.
    pub cusum_h: f64,
    /// Historia minima para pronosticar.
    pub min_samples: usize,
}

impl Default for EwmaCusumPredictor {
    fn default() -> Self {
        EwmaCusumPredictor {
            alpha: 0.2,
            cusum_k: 0.5,
            cusum_h: 5.0,
            min_samples: 8,
        }
    }
}

impl EwmaCusumPredictor {
    pub fn new(alpha: f64, cusum_k: f64, cusum_h: f64, min_samples: usize) -> Option<Self> {
        if !alpha.is_finite()
            || !(0.0..1.0).contains(&alpha)
            || !cusum_k.is_finite()
            || cusum_k <= 0.0
            || !cusum_h.is_finite()
            || cusum_h <= cusum_k
            || min_samples < 2
        {
            return None;
        }
        Some(EwmaCusumPredictor {
            alpha,
            cusum_k,
            cusum_h,
            min_samples,
        })
    }
}

impl Predictor for EwmaCusumPredictor {
    fn predictor_id(&self) -> &str {
        "ewma-cusum"
    }

    fn predictor_version(&self) -> u32 {
        1
    }

    fn forecast(&self, request: &PredictionRequest, history: &[f64]) -> ForecastDraft {
        if request.horizon_steps > MAX_HORIZON_STEPS {
            return ForecastDraft::Abstained {
                reason: PredictAbstainReason::HorizonTooFar,
            };
        }
        if history.len() < self.min_samples {
            return ForecastDraft::Abstained {
                reason: PredictAbstainReason::InsufficientHistory,
            };
        }
        // Referencia: primera mitad (al menos 2 muestras).
        let ref_n = (history.len() / 2).max(2);
        let reference = &history[..ref_n];
        let mu0 = reference.iter().sum::<f64>() / ref_n as f64;
        let var0 = reference.iter().map(|x| (x - mu0) * (x - mu0)).sum::<f64>() / ref_n as f64;
        let sigma0 = var0.sqrt();
        // Serie sin varianza en la referencia: escala declarada
        // de reserva (10 % de |mu0|, con suelo de 1 unidad).
        let sigma_ref = if sigma0 > 0.0 {
            sigma0
        } else {
            (mu0.abs() * 0.1).max(1.0)
        };
        // EWMA de nivel y de varianza de residuales.
        let mut level = history[0];
        let mut var = 0.0f64;
        for &x in &history[1..] {
            let residual = x - level;
            level = self.alpha * x + (1.0 - self.alpha) * level;
            var = self.alpha * residual * residual + (1.0 - self.alpha) * var;
        }
        let mut sigma = var.sqrt();
        if !(sigma > 0.0) || !sigma.is_finite() {
            sigma = sigma_ref;
        }
        // CUSUM bilateral sobre la ventana monitorizada.
        let mut s_pos = 0.0f64;
        let mut s_neg = 0.0f64;
        let mut cusum_max = 0.0f64;
        for &x in &history[ref_n..] {
            let z = (x - mu0) / sigma_ref;
            s_pos = (s_pos + z - self.cusum_k).max(0.0);
            s_neg = (s_neg + z + self.cusum_k).min(0.0);
            cusum_max = cusum_max.max(s_pos).max(-s_neg);
        }
        if cusum_max > self.cusum_h {
            return ForecastDraft::Abstained {
                reason: PredictAbstainReason::DriftDetected,
            };
        }
        let sigma_h = sigma * (request.horizon_steps as f64).sqrt();
        let half = 1.959964 * sigma_h;
        ForecastDraft::Predicted(PredictionDraft {
            value: level,
            lower: level - half,
            upper: level + half,
            sigma: sigma_h,
            computed_revision: request.data_revision,
            samples_used: history.len(),
            ewma_level: level,
            cusum_max,
        })
    }
}

/// Par prediccion/observacion archivado: la prediccion que
/// se hizo, el valor observado en su paso objetivo y el
/// error medido (observado menos predicho, con signo),
/// mas si la observacion cayo dentro del intervalo
/// declarado. Esto es lo unico que puede afirmar un
/// agregado de calidad; nada se afirma sin este archivo.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoredPrediction {
    pub prediction: Prediction,
    pub observed: f64,
    pub observed_step: u64,
    pub error: f64,
    pub abs_error: f64,
    pub inside_interval: bool,
}

impl ScoredPrediction {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"prediction\":{},\"observed\":{},\"observed_step\":{},\"error\":{},\"abs_error\":{},\"inside_interval\":{}}}",
            self.prediction.to_json(),
            fmt3(self.observed),
            self.observed_step,
            fmt3(self.error),
            fmt3(self.abs_error),
            self.inside_interval,
        )
    }
}

/// Contadores declarados del motor: todo descarte y toda
/// abstencion cuentan, con su unidad en el nombre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PredictCounters {
    pub samples_observed: u64,
    pub dropped_samples: u64,
    pub stale_samples: u64,
    pub forecasts_requested: u64,
    pub forecasts_issued: u64,
    pub abstained_insufficient: u64,
    pub abstained_drift: u64,
    pub abstained_horizon: u64,
    pub stale_forecasts: u64,
    pub discarded_unregistered_basis: u64,
    pub discarded_invalid: u64,
    pub scored: u64,
    pub dropped_pending: u64,
    pub dropped_scored: u64,
}

impl PredictCounters {
    pub fn to_json(self) -> String {
        format!(
            "{{\"samples_observed\":{},\"dropped_samples\":{},\"stale_samples\":{},\"forecasts_requested\":{},\"forecasts_issued\":{},\"abstained_insufficient\":{},\"abstained_drift\":{},\"abstained_horizon\":{},\"stale_forecasts\":{},\"discarded_unregistered_basis\":{},\"discarded_invalid\":{},\"scored\":{},\"dropped_pending\":{},\"dropped_scored\":{}}}",
            self.samples_observed,
            self.dropped_samples,
            self.stale_samples,
            self.forecasts_requested,
            self.forecasts_issued,
            self.abstained_insufficient,
            self.abstained_drift,
            self.abstained_horizon,
            self.stale_forecasts,
            self.discarded_unregistered_basis,
            self.discarded_invalid,
            self.scored,
            self.dropped_pending,
            self.dropped_scored,
        )
    }
}

/// Resultado de pedir una prediccion al motor: prediccion
/// archivada como pendiente, abstencion declarada del
/// proveedor, o descarte del motor (revision vieja o base
/// no registrada), siempre contado. Un descarte nunca se
/// disfraza de abstencion ni de prediccion.
#[derive(Clone, Debug, PartialEq)]
pub enum ForecastOutcome {
    Predicted(Prediction),
    Abstained { reason: PredictAbstainReason },
    DiscardedStale,
    DiscardedUnregisteredBasis,
}

/// Agregados de error SOLO sobre pares archivados
/// (prediccion + observacion posterior). Sin pares, `n=0`
/// y ceros declarados: no se afirma calidad alguna.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScoreMetrics {
    pub n: u64,
    pub mae: f64,
    pub rmse: f64,
    pub bias: f64,
    pub coverage_permille: u32,
}

impl ScoreMetrics {
    pub fn to_json(self) -> String {
        format!(
            "{{\"n\":{},\"mae\":{},\"rmse\":{},\"bias\":{},\"coverage_permille\":{}}}",
            self.n,
            fmt3(self.mae),
            fmt3(self.rmse),
            fmt3(self.bias),
            self.coverage_permille,
        )
    }
}

struct SeriesState {
    kind: SeriesKind,
    entity_id: String,
    samples: VecDeque<SeriesSample>,
    head_revision: u64,
}

/// Motor de prediccion con libro archivado: guarda las
/// series observadas (acotadas), las predicciones
/// pendientes de su paso objetivo y los pares ya
/// puntuados. Es el dueno del contraste de revision, del
/// registro de bases y de la puntuacion posterior; el
/// proveedor solo pronostica.
#[derive(Default)]
pub struct PredictorEngine {
    series: HashMap<String, SeriesState>,
    pending: VecDeque<Prediction>,
    scored: VecDeque<ScoredPrediction>,
    counters: PredictCounters,
}

impl PredictorEngine {
    pub fn new() -> Self {
        PredictorEngine::default()
    }

    pub fn counters(&self) -> PredictCounters {
        self.counters
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn scored_len(&self) -> usize {
        self.scored.len()
    }

    /// Pares archivados (copia), en orden de puntuacion.
    pub fn scored(&self) -> Vec<ScoredPrediction> {
        self.scored.iter().cloned().collect()
    }

    /// Agrega la historia de una serie (ultimas
    /// `MAX_HISTORY_FOR_PROVIDER` muestras) y su revision
    /// de cabeza; `None` si la serie no existe. La sonda y
    /// los consumidores leen aqui, no del proveedor.
    pub fn history(&self, series_id: &str) -> Option<(Vec<f64>, u64, u64)> {
        let state = self.series.get(series_id)?;
        let skip = state.samples.len().saturating_sub(MAX_HISTORY_FOR_PROVIDER);
        let values = state.samples.iter().skip(skip).map(|s| s.value).collect();
        let last_step = state.samples.back().map(|s| s.step).unwrap_or(0);
        Some((values, state.head_revision, last_step))
    }

    /// Registra una muestra observada y puntua toda
    /// prediccion pendiente cuyo paso objetivo sea este.
    /// Devuelve los pares archivados por esta observacion
    /// (vacio si no habia ninguna pendiente para el paso:
    /// observar nunca fabrica un score). El paso debe
    /// crecer por serie y la revision no puede regresar;
    /// el valor ha de ser finito. Lo que no cabe en las
    /// cotas rota lo mas antiguo, contado.
    pub fn observe(
        &mut self,
        series_id: &str,
        kind: SeriesKind,
        entity_id: &str,
        step: u64,
        value: f64,
        revision: u64,
    ) -> Result<Vec<ScoredPrediction>, &'static str> {
        if !valid_id(series_id) || !valid_id(entity_id) || !value.is_finite() {
            self.counters.discarded_invalid += 1;
            return Err("muestra_invalida");
        }
        if let Some(state) = self.series.get(series_id) {
            if state.kind != kind || state.entity_id != entity_id {
                self.counters.discarded_invalid += 1;
                return Err("serie_no_corresponde");
            }
            if state
                .samples
                .back()
                .map(|s| step <= s.step)
                .unwrap_or(false)
            {
                self.counters.discarded_invalid += 1;
                return Err("paso_no_monotono");
            }
            if revision < state.head_revision {
                self.counters.stale_samples += 1;
                return Err("revision_no_monotona");
            }
        } else if self.series.len() >= MAX_SERIES {
            self.counters.discarded_invalid += 1;
            return Err("capacidad_series");
        }
        let state = self
            .series
            .entry(series_id.to_string())
            .or_insert(SeriesState {
                kind,
                entity_id: entity_id.to_string(),
                samples: VecDeque::new(),
                head_revision: revision,
            });
        state.head_revision = revision;
        state.samples.push_back(SeriesSample {
            step,
            value,
            revision,
        });
        while state.samples.len() > MAX_SAMPLES_PER_SERIES {
            state.samples.pop_front();
            self.counters.dropped_samples += 1;
        }
        self.counters.samples_observed += 1;
        // Puntuar lo pendiente de este paso (puede haber mas
        // de una prediccion para el mismo objetivo si se
        // pidieron en instantes distintos).
        let mut done: Vec<ScoredPrediction> = Vec::new();
        let mut remaining: VecDeque<Prediction> = VecDeque::new();
        for prediction in self.pending.drain(..) {
            if prediction.series_id == series_id && prediction.target_step == step {
                let error = value - prediction.value;
                let inside = value >= prediction.lower && value <= prediction.upper;
                let scored_prediction = ScoredPrediction {
                    prediction,
                    observed: value,
                    observed_step: step,
                    error,
                    abs_error: error.abs(),
                    inside_interval: inside,
                };
                self.scored.push_back(scored_prediction.clone());
                while self.scored.len() > MAX_SCORED {
                    self.scored.pop_front();
                    self.counters.dropped_scored += 1;
                }
                self.counters.scored += 1;
                done.push(scored_prediction);
            } else {
                remaining.push_back(prediction);
            }
        }
        self.pending = remaining;
        Ok(done)
    }

    /// Pide una prediccion a un proveedor en UNA llamada.
    /// Orden de descarte declarado (patron BEG-127):
    /// peticion invalida, reloj no monotono, serie
    /// desconocida o que no corresponde (clase/entidad),
    /// revision de datos distinta de la de cabeza
    /// (`DiscardedStale`, contado), base del proveedor no
    /// registrada (`DiscardedUnregisteredBasis`, contado,
    /// antes de llamarle) y borrador invalido del
    /// proveedor. La abstencion del proveedor se cuenta
    /// por motivo y se devuelve declarada; no archiva
    /// pendiente alguno. Una prediccion aplicada queda
    /// pendiente hasta que se observe su paso objetivo.
    pub fn forecast<P: Predictor + ?Sized>(
        &mut self,
        provider: &P,
        request: &PredictionRequest,
        now_ms: u64,
    ) -> Result<ForecastOutcome, &'static str> {
        request.validate()?;
        self.counters.forecasts_requested += 1;
        if now_ms < request.issued_at_ms {
            return Err("reloj_no_monotono");
        }
        let Some(state) = self.series.get(&request.series_id) else {
            self.counters.abstained_insufficient += 1;
            return Ok(ForecastOutcome::Abstained {
                reason: PredictAbstainReason::InsufficientHistory,
            });
        };
        if state.kind != request.kind || state.entity_id != request.entity_id {
            self.counters.discarded_invalid += 1;
            return Err("serie_no_corresponde");
        }
        if request.data_revision != state.head_revision {
            self.counters.stale_forecasts += 1;
            return Ok(ForecastOutcome::DiscardedStale);
        }
        let basis = predict_basis(provider.predictor_id(), provider.predictor_version());
        if basis_registration(BasisKind::Rule, basis.id()).is_none() {
            self.counters.discarded_unregistered_basis += 1;
            return Ok(ForecastOutcome::DiscardedUnregisteredBasis);
        }
        let skip = state.samples.len().saturating_sub(MAX_HISTORY_FOR_PROVIDER);
        let history: Vec<f64> = state.samples.iter().skip(skip).map(|s| s.value).collect();
        let last_step = state.samples.back().map(|s| s.step).unwrap_or(0);
        match provider.forecast(request, &history) {
            ForecastDraft::Abstained { reason } => {
                match reason {
                    PredictAbstainReason::InsufficientHistory => {
                        self.counters.abstained_insufficient += 1;
                    }
                    PredictAbstainReason::DriftDetected => {
                        self.counters.abstained_drift += 1;
                    }
                    PredictAbstainReason::HorizonTooFar => {
                        self.counters.abstained_horizon += 1;
                    }
                }
                Ok(ForecastOutcome::Abstained { reason })
            }
            ForecastDraft::Predicted(draft) => {
                if draft.computed_revision != request.data_revision {
                    self.counters.stale_forecasts += 1;
                    return Ok(ForecastOutcome::DiscardedStale);
                }
                let prediction = Prediction {
                    series_id: request.series_id.clone(),
                    kind: request.kind,
                    entity_id: request.entity_id.clone(),
                    level: ObservationLevel::Deduced,
                    basis: basis.clone(),
                    predictor_id: provider.predictor_id().to_string(),
                    predictor_version: provider.predictor_version(),
                    revision: draft.computed_revision,
                    horizon_steps: request.horizon_steps,
                    target_step: last_step.saturating_add(u64::from(request.horizon_steps)),
                    issued_at_ms: request.issued_at_ms,
                    value: draft.value,
                    lower: draft.lower,
                    upper: draft.upper,
                    sigma: draft.sigma,
                    samples_used: draft.samples_used,
                    ewma_level: draft.ewma_level,
                    cusum_max: draft.cusum_max,
                };
                if prediction.validate().is_err() {
                    self.counters.discarded_invalid += 1;
                    return Err("borrador_invalido");
                }
                self.pending.push_back(prediction.clone());
                while self.pending.len() > MAX_PENDING_PREDICTIONS {
                    self.pending.pop_front();
                    self.counters.dropped_pending += 1;
                }
                self.counters.forecasts_issued += 1;
                Ok(ForecastOutcome::Predicted(prediction))
            }
        }
    }

    /// Agregados de error sobre los pares archivados,
    /// globalmente o solo de una serie. Sin pares: ceros
    /// con `n=0`; la calidad se afirma solo con archivo.
    pub fn metrics(&self, series_id: Option<&str>) -> ScoreMetrics {
        let mut n = 0u64;
        let mut sum_abs = 0.0f64;
        let mut sum_sq = 0.0f64;
        let mut sum_err = 0.0f64;
        let mut inside = 0u64;
        for scored in &self.scored {
            if let Some(want) = series_id {
                if scored.prediction.series_id != want {
                    continue;
                }
            }
            n += 1;
            sum_abs += scored.abs_error;
            sum_sq += scored.error * scored.error;
            sum_err += scored.error;
            if scored.inside_interval {
                inside += 1;
            }
        }
        if n == 0 {
            return ScoreMetrics::default();
        }
        ScoreMetrics {
            n,
            mae: sum_abs / n as f64,
            rmse: (sum_sq / n as f64).sqrt(),
            bias: sum_err / n as f64,
            coverage_permille: ((inside * 1000) / n) as u32,
        }
    }
}

/// Vuelca las medias del libro de presion (BEG-031) como
/// muestras de las series correspondientes de una entidad:
/// espera del origen y evaluacion (solo con muestras; sin
/// muestras no se inventa un cero) y pendientes en cola
/// (siempre observable). Devuelve cuantas series quedaron
/// alimentadas. La media de un snapshot es el valor que la
/// serie recibe en este paso; el motor la trata despues
/// como cualquier otra muestra.
pub fn observe_pressure(
    engine: &mut PredictorEngine,
    entity_id: &str,
    step: u64,
    revision: u64,
    snapshot: &PressureSnapshot,
) -> usize {
    let mut fed = 0usize;
    let mean_ms = |total_ns: u128, samples: u64| -> Option<f64> {
        if samples == 0 {
            None
        } else {
            Some(total_ns as f64 / samples as f64 / 1_000_000.0)
        }
    };
    if let Some(value) = mean_ms(snapshot.origin_wait_ns_total, snapshot.origin_samples) {
        if engine
            .observe(
                &format!("{entity_id}:origin_wait_ms"),
                SeriesKind::OriginWaitMs,
                entity_id,
                step,
                value,
                revision,
            )
            .is_ok()
        {
            fed += 1;
        }
    }
    if let Some(value) = mean_ms(snapshot.eval_ns_total, snapshot.eval_samples) {
        if engine
            .observe(
                &format!("{entity_id}:eval_ms"),
                SeriesKind::EvalMs,
                entity_id,
                step,
                value,
                revision,
            )
            .is_ok()
        {
            fed += 1;
        }
    }
    if engine
        .observe(
            &format!("{entity_id}:queue_pending"),
            SeriesKind::QueuePending,
            entity_id,
            step,
            snapshot.pending as f64,
            revision,
        )
        .is_ok()
    {
        fed += 1;
    }
    fed
}

/// Informe de la sonda determinista del CLI: una serie
/// estacionaria que se predice y se puntua, una serie con
/// deriva que se abstiene y una peticion sobre revision
/// vieja que se descarta. Todo con valores declarados del
/// arnes (ruido patron), nada de campo real.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeReport {
    pub stationary_prediction: Option<Prediction>,
    pub stationary_scored: Vec<ScoredPrediction>,
    pub stationary_metrics: ScoreMetrics,
    pub drift_outcome: ForecastOutcome,
    pub stale_outcome: ForecastOutcome,
    pub counters: PredictCounters,
}

fn probe_value(step: u64, base: f64, drift_from: Option<u64>) -> f64 {
    // Ruido patron determinista en [-2, +2].
    let noise = ((step.wrapping_mul(7) % 5) as f64) - 2.0;
    let drift = match drift_from {
        Some(from) if step >= from => 80.0,
        _ => 0.0,
    };
    base + noise + drift
}

/// Ejecuta la sonda completa sobre un motor fresco con el
/// baseline EWMA/CUSUM por defecto.
pub fn probe_baseline() -> ProbeReport {
    let provider = EwmaCusumPredictor::default();
    let mut engine = PredictorEngine::new();
    // Estacionaria: 24 pasos alrededor de 100 ms, revision 1.
    for step in 0..24u64 {
        let _ = engine.observe(
            "probe:origin_wait_ms",
            SeriesKind::OriginWaitMs,
            "probe",
            step,
            probe_value(step, 100.0, None),
            1,
        );
    }
    let request = PredictionRequest {
        series_id: "probe:origin_wait_ms".to_string(),
        kind: SeriesKind::OriginWaitMs,
        entity_id: "probe".to_string(),
        data_revision: 1,
        horizon_steps: 1,
        issued_at_ms: 1_000,
    };
    let stationary_prediction = match engine.forecast(&provider, &request, 1_000) {
        Ok(ForecastOutcome::Predicted(p)) => Some(p),
        _ => None,
    };
    let _ = engine.observe(
        "probe:origin_wait_ms",
        SeriesKind::OriginWaitMs,
        "probe",
        24,
        probe_value(24, 100.0, None),
        2,
    );
    let stationary_metrics = engine.metrics(Some("probe:origin_wait_ms"));
    let stationary_scored = engine.scored();
    // Deriva: mismas 12 primeras, luego +80 desde el paso 12.
    for step in 0..24u64 {
        let _ = engine.observe(
            "probe-drift:origin_wait_ms",
            SeriesKind::OriginWaitMs,
            "probe",
            step,
            probe_value(step, 100.0, Some(12)),
            1,
        );
    }
    let drift_request = PredictionRequest {
        series_id: "probe-drift:origin_wait_ms".to_string(),
        kind: SeriesKind::OriginWaitMs,
        entity_id: "probe".to_string(),
        data_revision: 1,
        horizon_steps: 1,
        issued_at_ms: 1_000,
    };
    let drift_outcome = engine
        .forecast(&provider, &drift_request, 1_000)
        .unwrap_or(ForecastOutcome::DiscardedStale);
    // Revision vieja sobre la serie estacionaria (cabeza ya en 2).
    let stale_request = PredictionRequest {
        series_id: "probe:origin_wait_ms".to_string(),
        kind: SeriesKind::OriginWaitMs,
        entity_id: "probe".to_string(),
        data_revision: 1,
        horizon_steps: 1,
        issued_at_ms: 2_000,
    };
    let stale_outcome = engine
        .forecast(&provider, &stale_request, 2_000)
        .unwrap_or(ForecastOutcome::DiscardedStale);
    ProbeReport {
        stationary_prediction,
        stationary_scored,
        stationary_metrics,
        drift_outcome,
        stale_outcome,
        counters: engine.counters(),
    }
}

fn outcome_json(outcome: &ForecastOutcome) -> String {
    match outcome {
        ForecastOutcome::Predicted(p) => {
            format!("{{\"state\":\"predicted\",\"prediction\":{}}}", p.to_json())
        }
        ForecastOutcome::Abstained { reason } => {
            format!(
                "{{\"state\":\"abstained\",\"reason\":{}}}",
                json_string(reason.as_str())
            )
        }
        ForecastOutcome::DiscardedStale => "{\"state\":\"discarded_stale\"}".to_string(),
        ForecastOutcome::DiscardedUnregisteredBasis => {
            "{\"state\":\"discarded_unregistered_basis\"}".to_string()
        }
    }
}

/// JSON de la sonda: prediccion estacionaria con su par
/// archivado y metricas, abstencion por deriva, descarte
/// por revision vieja y contadores. Los valores son del
/// arnes declarado; la sonda nunca afirma calidad de campo.
pub fn render_probe_json(report: &ProbeReport) -> String {
    let prediction = report
        .stationary_prediction
        .as_ref()
        .map(|p| p.to_json())
        .unwrap_or_else(|| "null".to_string());
    let scored: Vec<String> = report
        .stationary_scored
        .iter()
        .map(ScoredPrediction::to_json)
        .collect();
    format!(
        "{{\"schema\":{},\"schema_version\":{},\"predictor\":{},\"stationary_prediction\":{},\"stationary_scored\":[{}],\"stationary_metrics\":{},\"drift\":{},\"stale\":{},\"counters\":{}}}",
        json_string(PREDICT_SCHEMA),
        PREDICT_SCHEMA_VERSION,
        json_string("ewma-cusum@v1"),
        prediction,
        scored.join(","),
        report.stationary_metrics.to_json(),
        outcome_json(&report.drift_outcome),
        outcome_json(&report.stale_outcome),
        report.counters.to_json(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ontology::BasisKind as BK;

    fn request(series: &str, revision: u64, horizon: u32) -> PredictionRequest {
        PredictionRequest {
            series_id: series.to_string(),
            kind: SeriesKind::OriginWaitMs,
            entity_id: "ent-1".to_string(),
            data_revision: revision,
            horizon_steps: horizon,
            issued_at_ms: 1_000,
        }
    }

    fn feed(engine: &mut PredictorEngine, series: &str, values: &[f64], revision: u64) {
        for (i, value) in values.iter().enumerate() {
            engine
                .observe(
                    series,
                    SeriesKind::OriginWaitMs,
                    "ent-1",
                    i as u64,
                    *value,
                    revision,
                )
                .unwrap_or_else(|e| panic!("observar muestra {i}: {e}"));
        }
    }

    fn stationary(n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| 100.0 + (((i.wrapping_mul(7) % 5) as f64) - 2.0))
            .collect()
    }

    #[test]
    fn estacionaria_predice_y_el_error_queda_archivado() {
        let provider = EwmaCusumPredictor::default();
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "s1", &stationary(24), 7);
        let outcome = engine
            .forecast(&provider, &request("s1", 7, 1), 1_000)
            .unwrap();
        let ForecastOutcome::Predicted(prediction) = outcome else {
            panic!("serie estacionaria debe predecir: {outcome:?}");
        };
        assert_eq!(prediction.revision, 7);
        assert_eq!(prediction.horizon_steps, 1);
        assert_eq!(prediction.target_step, 24);
        assert!(
            (prediction.value - 100.0).abs() < 3.0,
            "valor={}",
            prediction.value
        );
        assert_eq!(engine.pending_len(), 1);
        // Sin observacion posterior no hay metrica afirmada.
        assert_eq!(engine.metrics(Some("s1")).n, 0);
        let scored = engine
            .observe("s1", SeriesKind::OriginWaitMs, "ent-1", 24, 101.0, 8)
            .unwrap();
        assert_eq!(scored.len(), 1);
        assert_eq!(scored[0].observed, 101.0);
        assert_eq!(scored[0].error, 101.0 - prediction.value);
        assert_eq!(scored[0].abs_error, scored[0].error.abs());
        assert_eq!(engine.pending_len(), 0);
        assert_eq!(engine.scored_len(), 1);
        let metrics = engine.metrics(Some("s1"));
        assert_eq!(metrics.n, 1);
        assert_eq!(metrics.mae, scored[0].abs_error);
        assert_eq!(metrics.bias, scored[0].error);
        println!(
            "BEG134-ESTACIONARIA value={:.3} observed=101.000 error={:.3} mae={:.3}",
            prediction.value, scored[0].error, metrics.mae
        );
    }

    #[test]
    fn deriva_detectada_abstiene_sin_extrapolar() {
        let provider = EwmaCusumPredictor::default();
        let mut engine = PredictorEngine::new();
        let mut values = stationary(12);
        values.extend((12..24).map(|i| 100.0 + ((i % 5) as f64) + 80.0));
        feed(&mut engine, "s1", &values, 3);
        let outcome = engine
            .forecast(&provider, &request("s1", 3, 1), 1_000)
            .unwrap();
        assert_eq!(
            outcome,
            ForecastOutcome::Abstained {
                reason: PredictAbstainReason::DriftDetected
            }
        );
        assert_eq!(engine.pending_len(), 0, "abstenido no archiva pendiente");
        assert_eq!(engine.counters().abstained_drift, 1);
        assert_eq!(engine.counters().forecasts_issued, 0);
    }

    #[test]
    fn salida_siempre_deducida_jamas_verificada_ni_evidencia() {
        let provider = EwmaCusumPredictor::default();
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "s1", &stationary(24), 5);
        let Ok(ForecastOutcome::Predicted(prediction)) =
            engine.forecast(&provider, &request("s1", 5, 1), 1_000)
        else {
            panic!("debe predecir");
        };
        assert_eq!(prediction.level, ObservationLevel::Deduced);
        assert_eq!(prediction.basis, predict_basis("ewma-cusum", 1));
        assert!(prediction.validate().is_ok());
        let json = prediction.to_json();
        assert!(json.contains("\"level\":\"deduced\""), "json={json}");
        assert!(json.contains("\"verified\":false"), "json={json}");
        assert!(json.contains("\"evidence\":false"), "json={json}");
        assert!(!json.contains("verified\":true"), "json={json}");
        let entry = prediction.as_entry("pred");
        assert_eq!(entry.level, Some(ObservationLevel::Deduced));
        // Forzar verificado o base de evidencia falla cerrado.
        let mut forged = prediction.clone();
        forged.level = ObservationLevel::Verified;
        assert_eq!(forged.validate(), Err("nivel_no_deducido"));
        let mut forged_basis = prediction.clone();
        forged_basis.basis = BasisRef::evidence("predict.ewma-cusum@v1");
        assert_eq!(forged_basis.validate(), Err("base_no_corresponde"));
        // La base registrada es Rule y resuelve en el registro.
        assert_eq!(
            basis_registration(BK::Rule, "predict.ewma-cusum@v1").is_some(),
            true
        );
    }

    #[test]
    fn revision_vieja_se_descarta_y_la_vigente_aplica() {
        let provider = EwmaCusumPredictor::default();
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "s1", &stationary(24), 7);
        let stale = engine
            .forecast(&provider, &request("s1", 6, 1), 1_000)
            .unwrap();
        assert_eq!(stale, ForecastOutcome::DiscardedStale);
        assert_eq!(engine.counters().stale_forecasts, 1);
        assert_eq!(engine.pending_len(), 0);
        let current = engine
            .forecast(&provider, &request("s1", 7, 1), 1_000)
            .unwrap();
        assert!(matches!(current, ForecastOutcome::Predicted(_)));
        assert_eq!(engine.counters().forecasts_issued, 1);
    }

    #[test]
    fn historia_insuficiente_y_horizonte_lejano_abstienen() {
        let provider = EwmaCusumPredictor::default();
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "corta", &stationary(4), 1);
        let short = engine
            .forecast(&provider, &request("corta", 1, 1), 1_000)
            .unwrap();
        assert_eq!(
            short,
            ForecastOutcome::Abstained {
                reason: PredictAbstainReason::InsufficientHistory
            }
        );
        feed(&mut engine, "s1", &stationary(24), 1);
        let far = engine
            .forecast(
                &provider,
                &PredictionRequest {
                    horizon_steps: MAX_HORIZON_STEPS + 1,
                    ..request("s1", 1, 1)
                },
                1_000,
            )
            .unwrap();
        assert_eq!(
            far,
            ForecastOutcome::Abstained {
                reason: PredictAbstainReason::HorizonTooFar
            }
        );
        // Serie desconocida: abstencion declarada, no error.
        let unknown = engine
            .forecast(&provider, &request("no-existe", 1, 1), 1_000)
            .unwrap();
        assert_eq!(
            unknown,
            ForecastOutcome::Abstained {
                reason: PredictAbstainReason::InsufficientHistory
            }
        );
        assert_eq!(engine.pending_len(), 0);
    }

    #[test]
    fn incertidumbre_crece_con_el_horizonte_y_contiene_al_valor() {
        let provider = EwmaCusumPredictor::default();
        let history = stationary(24);
        let at = |h: u32| match provider.forecast(&request("s1", 1, h), &history) {
            ForecastDraft::Predicted(d) => d,
            other => panic!("debe predecir: {other:?}"),
        };
        let h1 = at(1);
        let h9 = at(9);
        assert!(h1.sigma > 0.0);
        assert!(
            h9.sigma > h1.sigma * 2.0,
            "sigma h1={} h9={}",
            h1.sigma,
            h9.sigma
        );
        assert!(h9.lower < h9.value && h9.value < h9.upper);
        assert_eq!(h1.value, h9.value, "pronostico plano declarado");
    }

    #[test]
    fn observacion_sin_pendiente_no_fabrica_score() {
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "s1", &stationary(24), 1);
        let scored = engine
            .observe("s1", SeriesKind::OriginWaitMs, "ent-1", 24, 500.0, 2)
            .unwrap();
        assert!(scored.is_empty());
        assert_eq!(engine.scored_len(), 0);
        assert_eq!(engine.metrics(None).n, 0);
    }

    #[test]
    fn agregados_solo_sobre_pares_archivados() {
        let provider = EwmaCusumPredictor::default();
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "s1", &stationary(24), 1);
        // Dos predicciones al mismo objetivo con distinta emision.
        for _ in 0..2 {
            let _ = engine.forecast(&provider, &request("s1", 1, 1), 1_000);
        }
        let scored = engine
            .observe("s1", SeriesKind::OriginWaitMs, "ent-1", 24, 100.0, 2)
            .unwrap();
        assert_eq!(scored.len(), 2);
        let metrics = engine.metrics(Some("s1"));
        assert_eq!(metrics.n, 2);
        assert!(metrics.mae >= 0.0 && metrics.rmse >= metrics.mae * 0.999);
        assert_eq!(engine.metrics(Some("otra")).n, 0);
    }

    /// Doble de prueba detras del mismo contrato: si un
    /// modelo del mundo ocupara el sobre, el motor veria
    /// exactamente esta forma. Declara la identidad
    /// registrada para ejercitar el sobre sin fingir una
    /// fila de registro nueva en produccion.
    struct MeanDouble;

    impl Predictor for MeanDouble {
        fn predictor_id(&self) -> &str {
            "ewma-cusum"
        }
        fn predictor_version(&self) -> u32 {
            1
        }
        fn forecast(&self, request: &PredictionRequest, history: &[f64]) -> ForecastDraft {
            if history.is_empty() {
                return ForecastDraft::Abstained {
                    reason: PredictAbstainReason::InsufficientHistory,
                };
            }
            let mean = history.iter().sum::<f64>() / history.len() as f64;
            ForecastDraft::Predicted(PredictionDraft {
                value: mean,
                lower: mean - 1.0,
                upper: mean + 1.0,
                sigma: 1.0,
                computed_revision: request.data_revision,
                samples_used: history.len(),
                ewma_level: mean,
                cusum_max: 0.0,
            })
        }
    }

    #[test]
    fn contrato_intercambiable_tras_el_mismo_sobre() {
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "s1", &stationary(24), 9);
        let outcome = engine
            .forecast(&MeanDouble, &request("s1", 9, 2), 1_000)
            .unwrap();
        let ForecastOutcome::Predicted(prediction) = outcome else {
            panic!("el doble debe predecir por el mismo sobre: {outcome:?}");
        };
        assert_eq!(prediction.horizon_steps, 2);
        assert_eq!(prediction.target_step, 25);
        assert_eq!(prediction.level, ObservationLevel::Deduced);
        assert!(prediction.validate().is_ok());
    }

    struct UnknownDouble;

    impl Predictor for UnknownDouble {
        fn predictor_id(&self) -> &str {
            "no-registrado"
        }
        fn predictor_version(&self) -> u32 {
            1
        }
        fn forecast(&self, request: &PredictionRequest, history: &[f64]) -> ForecastDraft {
            ForecastDraft::Predicted(PredictionDraft {
                value: history.first().copied().unwrap_or(0.0),
                lower: 0.0,
                upper: 1.0,
                sigma: 1.0,
                computed_revision: request.data_revision,
                samples_used: history.len(),
                ewma_level: 0.0,
                cusum_max: 0.0,
            })
        }
    }

    #[test]
    fn proveedor_sin_registro_no_produce_y_se_cuenta() {
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "s1", &stationary(24), 1);
        let outcome = engine
            .forecast(&UnknownDouble, &request("s1", 1, 1), 1_000)
            .unwrap();
        assert_eq!(outcome, ForecastOutcome::DiscardedUnregisteredBasis);
        assert_eq!(engine.counters().discarded_unregistered_basis, 1);
        assert_eq!(engine.pending_len(), 0);
    }

    #[test]
    fn determinista_misma_historia_mismo_pronostico() {
        let provider = EwmaCusumPredictor::default();
        let history = stationary(24);
        let a = provider.forecast(&request("s1", 4, 3), &history);
        let b = provider.forecast(&request("s1", 4, 3), &history);
        assert_eq!(a, b);
    }

    #[test]
    fn muestras_fuera_de_orden_o_con_revision_regresada_fallan() {
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "s1", &stationary(4), 5);
        assert_eq!(
            engine.observe("s1", SeriesKind::OriginWaitMs, "ent-1", 3, 100.0, 6),
            Err("paso_no_monotono")
        );
        assert_eq!(
            engine.observe("s1", SeriesKind::OriginWaitMs, "ent-1", 4, 100.0, 4),
            Err("revision_no_monotona")
        );
        assert_eq!(
            engine.observe("s1", SeriesKind::EvalMs, "ent-1", 4, 100.0, 6),
            Err("serie_no_corresponde")
        );
        assert_eq!(
            engine.observe("s1", SeriesKind::OriginWaitMs, "ent-1", 4, f64::NAN, 6),
            Err("muestra_invalida")
        );
        assert_eq!(engine.counters().stale_samples, 1);
    }

    #[test]
    fn sonda_declara_prediccion_deriva_y_obsoleta() {
        let report = probe_baseline();
        let prediction = report
            .stationary_prediction
            .as_ref()
            .expect("la sonda estacionaria predice");
        assert_eq!(prediction.samples_used, 24);
        assert_eq!(report.stationary_scored.len(), 1);
        assert_eq!(report.stationary_metrics.n, 1);
        assert_eq!(
            report.drift_outcome,
            ForecastOutcome::Abstained {
                reason: PredictAbstainReason::DriftDetected
            }
        );
        assert_eq!(report.stale_outcome, ForecastOutcome::DiscardedStale);
        let json = render_probe_json(&report);
        assert!(json.contains("\"drift_detected\""), "json={json}");
        assert!(json.contains("\"discarded_stale\""), "json={json}");
        assert!(json.contains("\"evidence\":false"), "json={json}");
        println!("BEG134-SONDA {json}");
    }

    #[test]
    fn volcado_de_presion_alimenta_series_sin_inventar_ceros() {
        use crate::pressure::PressureQueue;
        let queue = PressureQueue::new();
        let mut engine = PredictorEngine::new();
        // Sin muestras de origen/eval: solo pendientes (0) es observable.
        let snapshot = queue.snapshot();
        let fed = observe_pressure(&mut engine, "ent-1", 0, 1, &snapshot);
        assert_eq!(fed, 1, "solo queue_pending; value={}", snapshot.pending);
        assert!(engine.history("ent-1:origin_wait_ms").is_none());
        let (pending, _, _) = engine.history("ent-1:queue_pending").unwrap();
        assert_eq!(pending, vec![0.0]);
    }
}
