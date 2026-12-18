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
//!
//! BEG-135: el doble JEPA de este modulo
//! ([`JepaDoublePredictor`], `predict.jepa-double@v1`) ocupa
//! el mismo contrato para ejercitar la comparativa con el
//! baseline bajo el mismo arnes de error. Es un **doble
//! etiquetado**: ninguna salida lo presenta como JEPA real,
//! y el modelo real queda `NOT_RUN` por componente (sin
//! runtime ni modelo se descarga o se requiere ninguno).
//! JEPA es capacidad predictiva complementaria y opcional:
//! el nucleo funciona sin el stub, y un modelo real solo
//! sustituiria o acompanaria al baseline si cumpliera el
//! criterio de adopcion falsable de este modulo
//! ([`evaluate_adoption`]). Jev/System One sigue siendo la
//! referencia de decision; un predictor solo predice
//! estados, nunca decide ni concede permiso.
//!
//! BEG-149: proveedor real opcional tras el mismo sobre.
//! Un modelo JEPA real seria otro [`Predictor`] con su
//! identidad y version registradas y su VRAM medida; hasta
//! que exista en la maquina, su estado es `NOT_RUN` por
//! componente. La disponibilidad se declara solo por la
//! ruta de modelo anunciada en el entorno
//! ([`detect_real_jepa_model`]): ruta existente => hay
//! artefacto declarado; sin ruta, ruta vacia o ruta
//! inexistente => `NOT_RUN`. Nunca se descarga, instala
//! ni escanea en silencio artefacto alguno. La identidad
//! reservada ([`JEPA_REAL_PREDICTOR_ID`]) no lleva base
//! registrada: registrarla sin modelo medido haria que el
//! motor aceptara predicciones de un proveedor inexistente.
//! La comparativa generica ([`compare_with_candidate`])
//! ejecuta cualquier proveedor —el doble etiquetado o un
//! modelo real futuro— por el mismo arnes de sesiones de
//! BEG-135, declara por sesion quien predijo, quien se
//! abstuvo y quien acerto ([`compare_sessions`]), y aplica
//! el criterio falsable de adopcion ([`evaluate_adoption`]).
//! Empate, derrota, pares insuficientes o `NOT_RUN`
//! mantienen al baseline EWMA/CUSUM como unico predictor
//! real ([`comparison_conclusion`]): el doble nunca se
//! presenta como JEPA real, ni siquiera si sus numeros
//! pasaran. Sin JEPA el producto es el mismo: la sonda por
//! defecto ([`probe_baseline`]) no necesita al doble y el
//! nucleo funciona igual.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::time::Instant;

use crate::evidence::json_string;
use crate::ontology::{basis_registration, BasisKind, BasisRef, Classified, ObservationLevel};
use crate::pressure::PressureSnapshot;
use crate::wayland::{DeltaReport, FrameSample, Seal, WaylandWatch};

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
/// Reexportada de `crate::decision` (BEG-153): fuente única;
/// la ruta pública `predict::MAX_ID_LEN` se conserva.
#[allow(unused_imports)]
pub use crate::decision::MAX_ID_LEN;

/// Nombre propio del sobre de prediccion. Sin literal de
/// tarea en el payload (contrato BEG-113).
pub const PREDICT_SCHEMA: &str = "begira-prediction";
/// Version del esquema de prediccion emitido aqui.
pub const PREDICT_SCHEMA_VERSION: u32 = 1;

// `valid_id` vive en `crate::decision` (BEG-153, fuente única).
use crate::decision::valid_id;

fn fmt3(value: f64) -> String {
    format!("{value:.3}")
}

/// Cuantil normal 97,5 % para el intervalo al ~95 %: única
/// fuente para EWMA/CUSUM y el doble JEPA (BEG-153).
const Z_95: f64 = 1.959964;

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
        let half = Z_95 * sigma_h;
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

/// Doble etiquetado de modelo del mundo (BEG-135): ocupa
/// el mismo contrato [`Predictor`] que el baseline con un
/// pronostico de tendencia amortiguada —extrapola la media
/// de los deltas recientes desde el ultimo valor— y una
/// incertidumbre mas ancha que la del baseline
/// (`sigma_factor` sobre la volatilidad de deltas), porque
/// aun no ha demostrado nada. Es un doble de arnes, no un
/// JEPA: su identidad `jepa-double` y su base registrada
/// lo declaran siempre, y ninguna salida lo presenta como
/// modelo real. Sin el, `begira predict` sigue igual: el
/// nucleo no lo necesita.
///
/// Guardia de salto: si el ultimo delta supera `jump_k`
/// veces la volatilidad de los deltas previos, hay un
/// cambio de regimen recien observado y el doble se
/// abstiene declarado (`DriftDetected`) en vez de
/// extrapolar el salto. Es una senal de anomalia, no una
/// afirmacion: la abstencion se cuenta como la del
/// baseline. El campo `cusum_max` del borrador lleva aqui
/// la razon de salto declarada, y `ewma_level` el nivel
/// EWMA de referencia, para que el sobre no cambie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JepaDoublePredictor {
    /// Deltas recientes que alimentan la tendencia.
    pub window_deltas: usize,
    /// Amortiguacion de la extrapolacion, en (0, 1].
    pub damping: f64,
    /// Historia minima para pronosticar.
    pub min_samples: usize,
    /// Veces la volatilidad previa que el ultimo delta
    /// debe superar para declarar salto y abstenerse.
    pub jump_k: f64,
    /// Factor sobre la volatilidad de deltas aplicado a
    /// la incertidumbre por paso.
    pub sigma_factor: f64,
}

impl Default for JepaDoublePredictor {
    fn default() -> Self {
        JepaDoublePredictor {
            window_deltas: 8,
            damping: 0.85,
            min_samples: 8,
            jump_k: 6.0,
            sigma_factor: 1.5,
        }
    }
}

impl JepaDoublePredictor {
    pub fn new(
        window_deltas: usize,
        damping: f64,
        min_samples: usize,
        jump_k: f64,
        sigma_factor: f64,
    ) -> Option<Self> {
        if window_deltas < 2
            || !damping.is_finite()
            || !(0.0..=1.0).contains(&damping)
            || damping == 0.0
            || min_samples < 2
            || !jump_k.is_finite()
            || jump_k <= 0.0
            || !sigma_factor.is_finite()
            || sigma_factor <= 0.0
        {
            return None;
        }
        Some(JepaDoublePredictor {
            window_deltas,
            damping,
            min_samples,
            jump_k,
            sigma_factor,
        })
    }
}

fn delta_stats(deltas: &[f64]) -> (f64, f64) {
    if deltas.is_empty() {
        return (0.0, 0.0);
    }
    let mean = deltas.iter().sum::<f64>() / deltas.len() as f64;
    let var = deltas.iter().map(|d| (d - mean) * (d - mean)).sum::<f64>() / deltas.len() as f64;
    (mean, var.sqrt())
}

impl Predictor for JepaDoublePredictor {
    fn predictor_id(&self) -> &str {
        "jepa-double"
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
        let deltas: Vec<f64> = history.windows(2).map(|w| w[1] - w[0]).collect();
        let last_delta = *deltas.last().unwrap_or(&0.0);
        let (prev_mean, prev_sigma) = delta_stats(&deltas[..deltas.len().saturating_sub(1)]);
        let _ = prev_mean;
        let last = *history.last().unwrap_or(&0.0);
        let sigma_ref = if prev_sigma > 0.0 {
            prev_sigma
        } else {
            (last.abs() * 0.1).max(1.0)
        };
        let jump_ratio = last_delta.abs() / sigma_ref;
        if jump_ratio > self.jump_k {
            return ForecastDraft::Abstained {
                reason: PredictAbstainReason::DriftDetected,
            };
        }
        let recent = &deltas[deltas.len().saturating_sub(self.window_deltas)..];
        let (mean_delta, sigma_recent) = delta_stats(recent);
        let sigma = if sigma_recent > 0.0 {
            sigma_recent
        } else {
            sigma_ref
        };
        let mut ewma_level = history[0];
        for &x in &history[1..] {
            ewma_level = 0.2 * x + 0.8 * ewma_level;
        }
        let value = last + self.damping * mean_delta * request.horizon_steps as f64;
        let sigma_h = self.sigma_factor * sigma * (request.horizon_steps as f64).sqrt();
        let half = Z_95 * sigma_h;
        ForecastDraft::Predicted(PredictionDraft {
            value,
            lower: value - half,
            upper: value + half,
            sigma: sigma_h,
            computed_revision: request.data_revision,
            samples_used: history.len(),
            ewma_level,
            cusum_max: jump_ratio,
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

/// Pares minimos archivados que un candidato debe reunir
/// antes de que su error sea afirmable para adopcion.
pub const ADOPTION_MIN_PAIRS: u64 = 200;
/// Razon maxima MAE candidato/baseline: al menos un 20 %
/// de mejora sobre el baseline, no un empate.
pub const ADOPTION_MAX_MAE_RATIO: f64 = 0.80;
/// Cobertura nominal declarada de los intervalos (~95 %).
pub const ADOPTION_COVERAGE_PERMILLE: u32 = 950;
/// Tolerancia de cobertura en permille: banda [900, 1000].
pub const ADOPTION_COVERAGE_TOLERANCE_PERMILLE: u32 = 50;
/// Latencia p95 maxima del pronostico en nanosegundos
/// (50 ms): un modelo que no responde a tiempo no sirve
/// ni como complemento en este proceso local.
pub const ADOPTION_MAX_P95_NS: u64 = 50_000_000;
/// VRAM maxima declarada para un modelo real (4 GiB):
/// el proceso local convive con el resto de Begira.
pub const ADOPTION_MAX_VRAM_BYTES: u64 = 4 << 30;
/// Tasa maxima de abstenciones en regimen estacionario
/// (5 %): abstenerse de todo no es predecir mejor.
pub const ADOPTION_MAX_FALSE_ABSTAIN_PERMILLE: u32 = 50;

/// Criterio de adopcion falsable (BEG-135): lo que un
/// modelo del mundo real tendria que demostrar, con
/// numeros archivados por el mismo arnes de BEG-134, para
/// sustituir o acompanar al baseline EWMA/CUSUM. Cada
/// chequeo es independiente y su fallo se nombra; `NOT_RUN`
/// (sin VRAM medida) nunca cuenta como aprobado.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdoptionCriterion {
    pub min_scored_pairs: u64,
    pub max_mae_ratio: f64,
    pub coverage_permille: u32,
    pub coverage_tolerance_permille: u32,
    pub max_p95_ns: u64,
    pub max_vram_bytes: u64,
    pub max_false_abstain_permille: u32,
}

impl Default for AdoptionCriterion {
    fn default() -> Self {
        AdoptionCriterion {
            min_scored_pairs: ADOPTION_MIN_PAIRS,
            max_mae_ratio: ADOPTION_MAX_MAE_RATIO,
            coverage_permille: ADOPTION_COVERAGE_PERMILLE,
            coverage_tolerance_permille: ADOPTION_COVERAGE_TOLERANCE_PERMILLE,
            max_p95_ns: ADOPTION_MAX_P95_NS,
            max_vram_bytes: ADOPTION_MAX_VRAM_BYTES,
            max_false_abstain_permille: ADOPTION_MAX_FALSE_ABSTAIN_PERMILLE,
        }
    }
}

/// Veredicto de adopcion: adoptable solo si ningun chequeo
/// falla; si falla alguno, la lista los nombra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdoptionEvaluation {
    pub adoptable: bool,
    pub failed_checks: Vec<&'static str>,
}

/// Evalua un candidato contra el baseline con metricas ya
/// archivadas (mismo arnes para ambos). `candidate_vram_bytes`
/// es `None` cuando no hay modelo real medido: eso es
/// `NOT_RUN` y falla cerrado como `vram_not_run`.
pub fn evaluate_adoption(
    baseline: &ScoreMetrics,
    candidate: &ScoreMetrics,
    candidate_p95_ns: u64,
    candidate_vram_bytes: Option<u64>,
    candidate_false_abstain_permille: u32,
    criterion: &AdoptionCriterion,
) -> AdoptionEvaluation {
    let mut failed: Vec<&'static str> = Vec::new();
    if baseline.n == 0 {
        failed.push("baseline_sin_pares");
    }
    if candidate.n < criterion.min_scored_pairs {
        failed.push("pares_insuficientes");
    }
    if baseline.n > 0 && candidate.mae > baseline.mae * criterion.max_mae_ratio {
        failed.push("mae_sin_mejora_suficiente");
    }
    let lo = criterion
        .coverage_permille
        .saturating_sub(criterion.coverage_tolerance_permille);
    let hi = criterion
        .coverage_permille
        .saturating_add(criterion.coverage_tolerance_permille)
        .min(1000);
    if candidate.coverage_permille < lo || candidate.coverage_permille > hi {
        failed.push("cobertura_fuera_de_banda");
    }
    if candidate_p95_ns > criterion.max_p95_ns {
        failed.push("p95_excesivo");
    }
    match candidate_vram_bytes {
        None => failed.push("vram_not_run"),
        Some(vram) if vram > criterion.max_vram_bytes => failed.push("vram_excesiva"),
        Some(_) => {}
    }
    if candidate_false_abstain_permille > criterion.max_false_abstain_permille {
        failed.push("falsos_positivos_excesivos");
    }
    AdoptionEvaluation {
        adoptable: failed.is_empty(),
        failed_checks: failed,
    }
}

/// Identidad reservada del futuro proveedor JEPA real
/// (BEG-149). Sin base registrada a proposito: hasta que
/// exista un modelo medido en la maquina, `predict.jepa-real@v1`
/// no resuelve en el registro y el motor descarta contado
/// cualquier proveedor que la declare, en vez de aceptar
/// predicciones de un modelo inexistente.
pub const JEPA_REAL_PREDICTOR_ID: &str = "jepa-real";
/// Variable de entorno que anuncia la ruta local del
/// artefacto del modelo JEPA real, si existe. Declarar la
/// ruta nunca descarga ni instala nada.
pub const JEPA_MODEL_ENV_VAR: &str = "BEGIRA_JEPA_MODEL";
/// Variable alternativa de la ruta local del modelo JEPA
/// real, para quien ya la usa con el sufijo `_PATH`.
pub const JEPA_MODEL_ENV_VAR_PATH: &str = "BEGIRA_JEPA_MODEL_PATH";

/// Disponibilidad declarada de un modelo JEPA real en esta
/// maquina (BEG-149): `available` solo cuando una ruta
/// anunciada por el entorno existe en el disco local. Sin
/// ruta anunciada, con ruta vacia o con ruta inexistente,
/// el estado es `NOT_RUN` y manda el baseline EWMA/CUSUM.
/// Que la ruta exista declara un artefacto presente; la
/// adopcion sigue exigiendo proveedor real tras el
/// contrato, base registrada, VRAM medida y el criterio
/// falsable de [`evaluate_adoption`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RealJepaAvailability {
    pub available: bool,
    /// `"available"` o `"NOT_RUN"`: el lado real nunca se
    /// afirma sin artefacto declarado y existente.
    pub status: &'static str,
    /// De donde salio la ruta: la variable de entorno que
    /// la anuncio, o `"not_configured"` si ninguna la anunco.
    pub source: &'static str,
    /// Ruta anunciada, cuando la hay.
    pub path: Option<String>,
}

impl RealJepaAvailability {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"available\":{},\"status\":{},\"source\":{},\"path\":{}}}",
            self.available,
            json_string(self.status),
            json_string(self.source),
            self.path
                .as_deref()
                .map(json_string)
                .unwrap_or_else(|| "null".to_string()),
        )
    }
}

/// Nucleo puro de la disponibilidad: sin ruta (o con ruta
/// vacia) no hay modelo; con ruta sin existencia tampoco;
/// solo ruta anunciada y existente declara artefacto.
/// `source` nombra la variable que anuncio la ruta.
pub fn real_jepa_availability_from(
    source: &'static str,
    candidate: Option<&str>,
    path_exists: bool,
) -> RealJepaAvailability {
    match candidate {
        Some(path) if !path.trim().is_empty() => RealJepaAvailability {
            available: path_exists,
            status: if path_exists { "available" } else { "NOT_RUN" },
            source,
            path: Some(path.to_string()),
        },
        _ => RealJepaAvailability {
            available: false,
            status: "NOT_RUN",
            source: "not_configured",
            path: None,
        },
    }
}

/// Comprueba si hay un modelo JEPA real declarado en esta
/// maquina: lee la primera variable de entorno configurada
/// ([`JEPA_MODEL_ENV_VAR`], luego [`JEPA_MODEL_ENV_VAR_PATH`])
/// y contrasta solo la existencia de esa ruta local. No
/// crea, descarga ni instala artefacto alguno, y no escanea
/// el disco buscando modelos no anunciados.
pub fn detect_real_jepa_model() -> RealJepaAvailability {
    for source in [JEPA_MODEL_ENV_VAR, JEPA_MODEL_ENV_VAR_PATH] {
        if let Ok(value) = std::env::var(source) {
            if !value.trim().is_empty() {
                let exists = Path::new(&value).exists();
                return real_jepa_availability_from(source, Some(&value), exists);
            }
        }
    }
    real_jepa_availability_from("not_configured", None, false)
}

/// Sesion del corpus comparativo: fixture declarado y
/// autorizado, separado por sesion (ninguna metrica mezcla
/// sesiones; cada sesion corre en su propio motor). El
/// corpus no es captura de campo: son series deterministas
/// del arnes, como las de la sonda de BEG-134.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionFixture {
    pub name: &'static str,
    pub values: Vec<f64>,
}

/// Pasos iniciales que se observan antes de empezar a
/// pronosticar en rodaje (uno por paso, horizonte 1).
pub const COMPARISON_HISTORY_STEPS: usize = 24;

/// Corpus separado por sesion: estacionaria (sin tendencia),
/// tendencia lineal con ruido patron, y deriva (salto +80
/// en el paso 30, ya en el tramo pronosticado).
pub fn comparison_corpus() -> Vec<SessionFixture> {
    let n = 36u64;
    let estacionaria: Vec<f64> = (0..n).map(|i| probe_value(i, 100.0, None)).collect();
    let tendencia: Vec<f64> = (0..n)
        .map(|i| 100.0 + 1.5 * i as f64 + (probe_value(i, 0.0, None)))
        .collect();
    let deriva: Vec<f64> = (0..n).map(|i| probe_value(i, 100.0, Some(30))).collect();
    vec![
        SessionFixture {
            name: "estacionaria",
            values: estacionaria,
        },
        SessionFixture {
            name: "tendencia",
            values: tendencia,
        },
        SessionFixture {
            name: "deriva",
            values: deriva,
        },
    ]
}

/// Resultado de un proveedor sobre una sesion: metricas del
/// arnes (solo pares archivados) y conteos de abstencion
/// del rodaje. Los pares quedan para el agregado conjunto.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderSessionResult {
    pub provider_id: String,
    pub session: String,
    pub metrics: ScoreMetrics,
    pub scored: Vec<ScoredPrediction>,
    pub forecasts_requested: u64,
    pub issued: u64,
    pub abstained: u64,
}

/// Corre una sesion en un motor fresco: observa la historia
/// inicial y luego pronostica un paso por delante y observa
/// el valor real, puntuando cada par con el arnes de
/// BEG-134. Mismo procedimiento para baseline y doble.
pub fn run_session<P: Predictor + ?Sized>(
    provider: &P,
    fixture: &SessionFixture,
) -> ProviderSessionResult {
    let series_id = format!("{}:origin_wait_ms", fixture.name);
    let mut engine = PredictorEngine::new();
    let mut head_revision = 1u64;
    for (step, value) in fixture
        .values
        .iter()
        .take(COMPARISON_HISTORY_STEPS)
        .enumerate()
    {
        let _ = engine.observe(
            &series_id,
            SeriesKind::OriginWaitMs,
            fixture.name,
            step as u64,
            *value,
            head_revision,
        );
    }
    for target in COMPARISON_HISTORY_STEPS..fixture.values.len() {
        let request = PredictionRequest {
            series_id: series_id.clone(),
            kind: SeriesKind::OriginWaitMs,
            entity_id: fixture.name.to_string(),
            data_revision: head_revision,
            horizon_steps: 1,
            issued_at_ms: 1_000 + target as u64,
        };
        let _ = engine.forecast(provider, &request, request.issued_at_ms);
        let _ = engine.observe(
            &series_id,
            SeriesKind::OriginWaitMs,
            fixture.name,
            target as u64,
            fixture.values[target],
            head_revision + 1,
        );
        head_revision += 1;
    }
    let counters = engine.counters();
    ProviderSessionResult {
        provider_id: provider.predictor_id().to_string(),
        session: fixture.name.to_string(),
        metrics: engine.metrics(Some(&series_id)),
        scored: engine.scored(),
        forecasts_requested: counters.forecasts_requested,
        issued: counters.forecasts_issued,
        abstained: counters.abstained_insufficient
            + counters.abstained_drift
            + counters.abstained_horizon,
    }
}

/// Agrega metricas de varias sesiones desde los pares
/// archivados (exacto, sin mezclar motores ni inventar).
pub fn pool_metrics(sessions: &[ProviderSessionResult]) -> ScoreMetrics {
    let mut n = 0u64;
    let mut sum_abs = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut sum_err = 0.0f64;
    let mut inside = 0u64;
    for session in sessions {
        for scored in &session.scored {
            n += 1;
            sum_abs += scored.abs_error;
            sum_sq += scored.error * scored.error;
            sum_err += scored.error;
            if scored.inside_interval {
                inside += 1;
            }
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

/// Quien manda en una sesion comparada (BEG-149): donde
/// ambos predicen manda el menor MAE archivado (empate
/// exacto declarado `Tie`); donde solo uno predice se
/// declara la abstencion del otro, sin comparar MAE entre
/// regimenes con distinta cobertura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionWinner {
    /// Ambos predicen y el baseline acierta mas (menor MAE).
    Baseline,
    /// Ambos predicen y el candidato acierta mas (menor MAE).
    Candidate,
    /// Ambos predicen con el mismo MAE archivado.
    Tie,
    /// El baseline se abstuvo en toda la sesion y el
    /// candidato si predijo: cobertura sin comparacion.
    BaselineAbstains,
    /// El candidato se abstuvo en toda la sesion y el
    /// baseline si predijo.
    CandidateAbstains,
    /// Ninguno de los dos archivó par alguno en la sesion.
    BothAbstain,
}

impl SessionWinner {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionWinner::Baseline => "baseline",
            SessionWinner::Candidate => "candidate",
            SessionWinner::Tie => "tie",
            SessionWinner::BaselineAbstains => "baseline_abstains",
            SessionWinner::CandidateAbstains => "candidate_abstains",
            SessionWinner::BothAbstain => "both_abstain",
        }
    }
}

/// Comparacion de una sesion entre baseline y candidato,
/// con las metricas archivadas de cada uno y sus conteos
/// de abstencion. Es la declaracion por sesion de donde
/// gana y donde pierde cada predictor.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionComparison {
    pub session: String,
    pub baseline_metrics: ScoreMetrics,
    pub candidate_metrics: ScoreMetrics,
    pub baseline_abstained: u64,
    pub candidate_abstained: u64,
    pub winner: SessionWinner,
}

impl SessionComparison {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"session\":{},\"winner\":{},\"baseline_n\":{},\"candidate_n\":{},\"baseline_mae\":{},\"candidate_mae\":{},\"baseline_abstained\":{},\"candidate_abstained\":{}}}",
            json_string(&self.session),
            json_string(self.winner.as_str()),
            self.baseline_metrics.n,
            self.candidate_metrics.n,
            fmt3(self.baseline_metrics.mae),
            fmt3(self.candidate_metrics.mae),
            self.baseline_abstained,
            self.candidate_abstained,
        )
    }
}

/// Declara el ganador de una sesion desde los pares
/// archivados: sin pares en un lado no hay MAE comparable
/// y manda la abstencion declarada; con pares en ambos,
/// el menor MAE (empate exacto: `Tie`).
pub fn session_winner(
    baseline: &ProviderSessionResult,
    candidate: &ProviderSessionResult,
) -> SessionWinner {
    match (baseline.metrics.n, candidate.metrics.n) {
        (0, 0) => SessionWinner::BothAbstain,
        (0, _) => SessionWinner::BaselineAbstains,
        (_, 0) => SessionWinner::CandidateAbstains,
        _ if candidate.metrics.mae < baseline.metrics.mae => SessionWinner::Candidate,
        _ if candidate.metrics.mae > baseline.metrics.mae => SessionWinner::Baseline,
        _ => SessionWinner::Tie,
    }
}

/// Compara sesion a sesion baseline y candidato por nombre
/// de sesion (mismo corpus, mismo arnes). Las sesiones sin
/// pareja en el otro lado se omiten: nunca se compara una
/// estacionaria con una deriva.
pub fn compare_sessions(
    baseline: &[ProviderSessionResult],
    candidate: &[ProviderSessionResult],
) -> Vec<SessionComparison> {
    let mut comparisons = Vec::new();
    for base in baseline {
        if let Some(cand) = candidate.iter().find(|s| s.session == base.session) {
            comparisons.push(SessionComparison {
                session: base.session.clone(),
                baseline_metrics: base.metrics,
                candidate_metrics: cand.metrics,
                baseline_abstained: base.abstained,
                candidate_abstained: cand.abstained,
                winner: session_winner(base, cand),
            });
        }
    }
    comparisons
}

/// Conclusion de la comparativa (BEG-149): adoptar al
/// candidato solo si el criterio falsable lo aprueba Y el
/// candidato es un proveedor real declarado. Empate,
/// derrota, `NOT_RUN` o candidato no real (el doble)
/// mantienen al baseline EWMA/CUSUM como unico predictor
/// real.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComparisonConclusion {
    /// El candidato supera el criterio y es real: puede
    /// sustituir o acompañar al baseline.
    AdoptCandidate,
    /// El baseline EWMA/CUSUM sigue como unico predictor
    /// real; JEPA queda descartado por ahora.
    KeepBaselineSoleReal,
}

impl ComparisonConclusion {
    pub fn as_str(self) -> &'static str {
        match self {
            ComparisonConclusion::AdoptCandidate => "adopt_candidate",
            ComparisonConclusion::KeepBaselineSoleReal => "keep_baseline_sole_real",
        }
    }
}

/// Aplica la regla de conclusion: adoptable y real a la
/// vez, o el baseline sigue mandando. Un doble etiquetado
/// nunca se adopta como real, aunque sus numeros pasaran.
pub fn comparison_conclusion(
    adoption: &AdoptionEvaluation,
    candidate_is_real: bool,
) -> ComparisonConclusion {
    if adoption.adoptable && candidate_is_real {
        ComparisonConclusion::AdoptCandidate
    } else {
        ComparisonConclusion::KeepBaselineSoleReal
    }
}

/// Latencia medida del calculo de pronostico de un
/// proveedor (llamadas directas, sin motor): media, p95 y
/// maximo en nanosegundos. Es coste en este proceso, no
/// una afirmacion de campo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LatencyReport {
    pub iterations: u64,
    pub mean_ns: u64,
    pub p95_ns: u64,
    pub max_ns: u64,
}

/// Mide la latencia de `provider.forecast` sobre una
/// historia fija repitiendo `iterations` veces.
pub fn measure_forecast_latency<P: Predictor + ?Sized>(
    provider: &P,
    request: &PredictionRequest,
    history: &[f64],
    iterations: usize,
) -> LatencyReport {
    if iterations == 0 {
        return LatencyReport::default();
    }
    let mut durations: Vec<u64> = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let start = Instant::now();
        let _ = provider.forecast(request, history);
        durations.push(start.elapsed().as_nanos() as u64);
    }
    durations.sort_unstable();
    let n = durations.len();
    let p95_index = (((n as f64 * 0.95).ceil() as usize).saturating_sub(1)).min(n - 1);
    LatencyReport {
        iterations: n as u64,
        mean_ns: durations.iter().sum::<u64>() / n as u64,
        p95_ns: durations[p95_index],
        max_ns: *durations.last().unwrap_or(&0),
    }
}

/// Delta vigente solo con consentimiento (BEG-130):
/// sin grant vigente no hay frame y el llamante recibe la
/// ausencia declarada (`None`), nunca un delta inventado.
/// Tras revocar, el aro se limpia y tambien es `None`.
pub fn wayland_delta_or_absent<'a>(watch: &'a WaylandWatch) -> Option<&'a DeltaReport> {
    if watch.coverage_absent_reason().is_some() {
        return None;
    }
    watch.last_delta()
}

/// Alimenta el motor con el delta consentido como muestra
/// de bytes (`bytes_delta_est`) de la serie
/// `<entity>:wayland_bytes_delta`. Es una entrada de
/// estado posible para cualquier predictor del mismo
/// contrato; sin consentimiento el llamante ni siquiera
/// tiene un delta que pasar aqui (ver
/// [`wayland_delta_or_absent`]).
pub fn observe_wayland_delta(
    engine: &mut PredictorEngine,
    entity_id: &str,
    step: u64,
    revision: u64,
    delta: &DeltaReport,
) -> Result<(), &'static str> {
    engine.observe(
        &format!("{entity_id}:wayland_bytes_delta"),
        SeriesKind::BufferedBytes,
        entity_id,
        step,
        delta.bytes_delta_est as f64,
        revision,
    )?;
    Ok(())
}

/// Declaracion del gate Wayland en la sonda: sin
/// consentimiento el frame se rechaza y se cuenta, y no
/// entra muestra alguna; con grant, el delta alimenta.
#[derive(Clone, Debug, PartialEq)]
pub struct WaylandGateReport {
    pub no_consent_declared: bool,
    pub rejected_no_consent: u64,
    pub samples_fed_with_consent: u64,
    pub absent_reason: Option<String>,
}

fn probe_wayland_gate() -> WaylandGateReport {
    let seal = Seal::new("sess-1", "win-1");
    let frame = FrameSample {
        seal: seal.clone(),
        seq: 1,
        width_px: 128,
        height_px: 128,
        tile_hashes: vec![1, 2, 3, 4],
        mono_ns: 0,
    };
    let mut watch = WaylandWatch::new();
    let _ = watch.ingest(&frame);
    let no_consent_declared =
        watch.coverage_absent_reason().is_some() && wayland_delta_or_absent(&watch).is_none();
    let rejected = watch.frames_rejected_no_consent;
    let absent_reason = watch.coverage_absent_reason();
    let mut engine = PredictorEngine::new();
    let mut fed = 0u64;
    if watch.grant(seal) {
        if watch.ingest(&frame).is_ok() {
            if let Some(delta) = wayland_delta_or_absent(&watch) {
                if observe_wayland_delta(&mut engine, "wayland", 0, 1, delta).is_ok() {
                    fed += 1;
                }
            }
        }
    }
    WaylandGateReport {
        no_consent_declared,
        rejected_no_consent: rejected,
        samples_fed_with_consent: fed,
        absent_reason,
    }
}

/// Informe completo de la comparativa: baseline EWMA/CUSUM
/// (unico predictor real por defecto) contra un candidato
/// —el doble etiquetado de BEG-135 en la sonda, o un modelo
/// real futuro tras el mismo contrato— sobre el mismo corpus
/// por sesiones, con latencias medidas, veredicto por sesion,
/// evaluacion del criterio falsable y conclusion. Los campos
/// `stub_*` nombran al candidato de la sonda historica; en la
/// comparativa generica son los del proveedor evaluado.
/// `candidate_is_real` lo declara el llamante:
/// `probe_jepa_comparison` lo fija a `false` para el doble, y
/// solo un proveedor real medido puede fijarlo a `true`.
#[derive(Clone, Debug, PartialEq)]
pub struct JepaComparisonReport {
    pub baseline_sessions: Vec<ProviderSessionResult>,
    pub stub_sessions: Vec<ProviderSessionResult>,
    pub baseline_pooled: ScoreMetrics,
    pub stub_pooled: ScoreMetrics,
    pub baseline_latency: LatencyReport,
    pub stub_latency: LatencyReport,
    pub stub_false_abstain_permille: u32,
    pub adoption: AdoptionEvaluation,
    pub criterion: AdoptionCriterion,
    pub wayland: WaylandGateReport,
    /// Identidad y version del candidato (`<id>@v<n>`).
    pub candidate_id: String,
    /// Si el candidato evaluado es un modelo real declarado.
    pub candidate_is_real: bool,
    /// VRAM medida del candidato; `None` es `NOT_RUN`.
    pub candidate_vram_bytes: Option<u64>,
    /// Disponibilidad del modelo real en esta maquina.
    pub availability: RealJepaAvailability,
    /// Ganador declarado sesion a sesion.
    pub session_comparisons: Vec<SessionComparison>,
    /// Conclusion frente al criterio falsable.
    pub conclusion: ComparisonConclusion,
}

fn false_abstain_permille(sessions: &[ProviderSessionResult], session: &str) -> u32 {
    sessions
        .iter()
        .find(|s| s.session == session)
        .map(|s| {
            if s.forecasts_requested == 0 {
                0
            } else {
                ((s.abstained * 1000) / s.forecasts_requested) as u32
            }
        })
        .unwrap_or(0)
}

/// Ejecuta la comparativa generica sobre un corpus fresco:
/// baseline EWMA/CUSUM y `candidate` por el mismo arnes de
/// sesiones, latencia medida de ambos, veredicto por sesion,
/// criterio falsable evaluado con la VRAM declarada del
/// candidato (`None` es `NOT_RUN` y falla cerrado) y
/// conclusion. Es el camino ejecutable contra un proveedor
/// JEPA real cuando exista: basta un `Predictor` con base
/// registrada, su VRAM medida y `candidate_is_real: true`;
/// sin modelo, el llamante no tiene candidato que pasar y
/// el lado real permanece `NOT_RUN` por la disponibilidad
/// declarada ([`detect_real_jepa_model`]).
pub fn compare_with_candidate<P: Predictor + ?Sized>(
    candidate: &P,
    candidate_vram_bytes: Option<u64>,
    candidate_is_real: bool,
) -> JepaComparisonReport {
    let baseline = EwmaCusumPredictor::default();
    let corpus = comparison_corpus();
    let baseline_sessions: Vec<ProviderSessionResult> =
        corpus.iter().map(|f| run_session(&baseline, f)).collect();
    let stub_sessions: Vec<ProviderSessionResult> =
        corpus.iter().map(|f| run_session(candidate, f)).collect();
    let baseline_pooled = pool_metrics(&baseline_sessions);
    let stub_pooled = pool_metrics(&stub_sessions);
    let history: Vec<f64> = corpus
        .iter()
        .find(|f| f.name == "tendencia")
        .map(|f| f.values[..COMPARISON_HISTORY_STEPS].to_vec())
        .unwrap_or_default();
    let request = PredictionRequest {
        series_id: "tendencia:origin_wait_ms".to_string(),
        kind: SeriesKind::OriginWaitMs,
        entity_id: "tendencia".to_string(),
        data_revision: 1,
        horizon_steps: 1,
        issued_at_ms: 1_000,
    };
    let baseline_latency = measure_forecast_latency(&baseline, &request, &history, 200);
    let stub_latency = measure_forecast_latency(candidate, &request, &history, 200);
    let stub_false = false_abstain_permille(&stub_sessions, "estacionaria");
    let criterion = AdoptionCriterion::default();
    let adoption = evaluate_adoption(
        &baseline_pooled,
        &stub_pooled,
        stub_latency.p95_ns,
        candidate_vram_bytes,
        stub_false,
        &criterion,
    );
    let conclusion = comparison_conclusion(&adoption, candidate_is_real);
    JepaComparisonReport {
        session_comparisons: compare_sessions(&baseline_sessions, &stub_sessions),
        baseline_sessions,
        stub_sessions,
        baseline_pooled,
        stub_pooled,
        baseline_latency,
        stub_latency,
        stub_false_abstain_permille: stub_false,
        adoption,
        criterion,
        wayland: probe_wayland_gate(),
        candidate_id: format!(
            "{}@v{}",
            candidate.predictor_id(),
            candidate.predictor_version()
        ),
        candidate_is_real,
        candidate_vram_bytes,
        availability: detect_real_jepa_model(),
        conclusion,
    }
}

/// Sonda historica de BEG-135: la comparativa generica con
/// el doble etiquetado (`candidate_is_real: false`, VRAM
/// `None` => lado real `NOT_RUN`). El doble nunca se
/// presenta como JEPA real en ninguna salida.
pub fn probe_jepa_comparison() -> JepaComparisonReport {
    compare_with_candidate(&JepaDoublePredictor::default(), None, false)
}

fn session_result_json(result: &ProviderSessionResult) -> String {
    format!(
        "{{\"provider\":{},\"session\":{},\"metrics\":{},\"forecasts_requested\":{},\"issued\":{},\"abstained\":{}}}",
        json_string(&result.provider_id),
        json_string(&result.session),
        result.metrics.to_json(),
        result.forecasts_requested,
        result.issued,
        result.abstained,
    )
}

fn latency_json(latency: &LatencyReport) -> String {
    format!(
        "{{\"iterations\":{},\"mean_ns\":{},\"p95_ns\":{},\"max_ns\":{}}}",
        latency.iterations, latency.mean_ns, latency.p95_ns, latency.max_ns
    )
}

/// JSON de la comparativa: el candidato va etiquetado con
/// su identidad real (`double:true`/`real:false` para el
/// doble de BEG-135) y el JEPA real queda `NOT_RUN`
/// declarado por componente (VRAM incluida) mientras no se
/// evalue un proveedor real, junto al criterio de adopcion,
/// su veredicto, el ganador por sesion, la disponibilidad
/// declarada del modelo y la conclusion. Los numeros son
/// del arnes declarado; la sonda nunca afirma calidad de
/// campo.
pub fn render_jepa_comparison_json(report: &JepaComparisonReport) -> String {
    let baseline_sessions: Vec<String> = report
        .baseline_sessions
        .iter()
        .map(session_result_json)
        .collect();
    let stub_sessions: Vec<String> = report
        .stub_sessions
        .iter()
        .map(session_result_json)
        .collect();
    let comparisons: Vec<String> = report
        .session_comparisons
        .iter()
        .map(SessionComparison::to_json)
        .collect();
    let failed: Vec<String> = report
        .adoption
        .failed_checks
        .iter()
        .map(|c| json_string(c))
        .collect();
    let criterion = &report.criterion;
    let real_jepa = if report.candidate_is_real {
        "evaluated"
    } else {
        "NOT_RUN"
    };
    let vram_state = if report.candidate_vram_bytes.is_some() {
        "measured"
    } else {
        "NOT_RUN"
    };
    let vram_bytes = report
        .candidate_vram_bytes
        .map(|v| v.to_string())
        .unwrap_or_else(|| "null".to_string());
    let mae_ratio = if report.baseline_pooled.n == 0 || report.baseline_pooled.mae == 0.0 {
        "null".to_string()
    } else {
        fmt3(report.stub_pooled.mae / report.baseline_pooled.mae)
    };
    format!(
        "{{\"schema\":{},\"schema_version\":1,\"baseline\":{{\"predictor\":\"ewma-cusum@v1\",\"sessions\":[{}],\"pooled\":{},\"latency\":{}}},\"double\":{{\"predictor\":{},\"double\":{},\"real\":{},\"real_jepa\":{},\"vram\":{},\"vram_bytes\":{},\"sessions\":[{}],\"pooled\":{},\"latency\":{},\"false_abstain_permille\":{}}},\"criterion\":{{\"min_scored_pairs\":{},\"max_mae_ratio\":{},\"coverage_permille\":{},\"coverage_tolerance_permille\":{},\"max_p95_ns\":{},\"max_vram_bytes\":{},\"max_false_abstain_permille\":{}}},\"adoption\":{{\"adoptable\":{},\"failed_checks\":[{}]}},\"wayland_gate\":{{\"no_consent_declared\":{},\"rejected_no_consent\":{},\"samples_fed_with_consent\":{},\"absent_reason\":{}}},\"availability\":{},\"session_comparisons\":[{}],\"conclusion\":{},\"candidate_is_real\":{},\"mae_ratio\":{}}}",
        json_string("begira-jepa-comparison"),
        baseline_sessions.join(","),
        report.baseline_pooled.to_json(),
        latency_json(&report.baseline_latency),
        json_string(&report.candidate_id),
        !report.candidate_is_real,
        report.candidate_is_real,
        json_string(real_jepa),
        json_string(vram_state),
        vram_bytes,
        stub_sessions.join(","),
        report.stub_pooled.to_json(),
        latency_json(&report.stub_latency),
        report.stub_false_abstain_permille,
        criterion.min_scored_pairs,
        fmt3(criterion.max_mae_ratio),
        criterion.coverage_permille,
        criterion.coverage_tolerance_permille,
        criterion.max_p95_ns,
        criterion.max_vram_bytes,
        criterion.max_false_abstain_permille,
        report.adoption.adoptable,
        failed.join(","),
        report.wayland.no_consent_declared,
        report.wayland.rejected_no_consent,
        report.wayland.samples_fed_with_consent,
        report
            .wayland
            .absent_reason
            .as_deref()
            .map(json_string)
            .unwrap_or_else(|| "null".to_string()),
        report.availability.to_json(),
        comparisons.join(","),
        json_string(report.conclusion.as_str()),
        report.candidate_is_real,
        mae_ratio,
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

    #[test]
    fn doble_deducido_etiquetado_jamas_presentado_como_real() {
        let provider = JepaDoublePredictor::default();
        assert_eq!(provider.predictor_id(), "jepa-double");
        assert_eq!(
            basis_registration(BK::Rule, "predict.jepa-double@v1").is_some(),
            true
        );
        let mut engine = PredictorEngine::new();
        feed(&mut engine, "s1", &stationary(24), 5);
        let Ok(ForecastOutcome::Predicted(prediction)) =
            engine.forecast(&provider, &request("s1", 5, 1), 1_000)
        else {
            panic!("el doble debe predecir por el mismo sobre");
        };
        assert_eq!(prediction.level, ObservationLevel::Deduced);
        assert_eq!(prediction.basis, predict_basis("jepa-double", 1));
        assert!(prediction.validate().is_ok());
        let json = prediction.to_json();
        assert!(json.contains("predict.jepa-double@v1"), "json={json}");
        assert!(json.contains("\"verified\":false"), "json={json}");
        assert!(json.contains("\"evidence\":false"), "json={json}");
        assert!(!json.contains("\"predictor\":\"jepa\""), "json={json}");
    }

    #[test]
    fn doble_abstiene_ante_salto_y_es_determinista() {
        let provider = JepaDoublePredictor::default();
        let mut history = stationary(24);
        history.push(180.0);
        assert_eq!(
            provider.forecast(&request("s1", 1, 1), &history),
            ForecastDraft::Abstained {
                reason: PredictAbstainReason::DriftDetected
            }
        );
        let clean = stationary(24);
        let a = provider.forecast(&request("s1", 1, 2), &clean);
        let b = provider.forecast(&request("s1", 1, 2), &clean);
        assert_eq!(a, b);
        assert!(matches!(a, ForecastDraft::Predicted(_)));
        // Historia insuficiente y horizonte lejano abstienen igual que el baseline.
        assert_eq!(
            provider.forecast(&request("s1", 1, 1), &stationary(4)),
            ForecastDraft::Abstained {
                reason: PredictAbstainReason::InsufficientHistory
            }
        );
        assert_eq!(
            provider.forecast(&request("s1", 1, MAX_HORIZON_STEPS + 1), &clean),
            ForecastDraft::Abstained {
                reason: PredictAbstainReason::HorizonTooFar
            }
        );
    }

    #[test]
    fn corpus_separado_por_sesion_y_doble_gana_en_tendencia() {
        let corpus = comparison_corpus();
        assert_eq!(corpus.len(), 3);
        let baseline = EwmaCusumPredictor::default();
        let stub = JepaDoublePredictor::default();
        let fixture = corpus.iter().find(|f| f.name == "tendencia").unwrap();
        let base_run = run_session(&baseline, fixture);
        let stub_run = run_session(&stub, fixture);
        // En tendencia el CUSUM del baseline lee la rampa como salida de
        // regimen y se abstiene declarado en todo el rodaje; el doble
        // extrapola la tendencia y puntua. Es el comportamiento medido,
        // no un fallo: abstenerse no es predecir mal, es no predecir.
        assert_eq!(base_run.metrics.n, 0);
        assert_eq!(base_run.abstained, base_run.forecasts_requested);
        assert!(stub_run.metrics.n > 0);
        // Sin falsos positivos en la sesion estacionaria, para ambos; y
        // donde ambos predicen, el baseline es mas preciso ahi.
        let stat = corpus.iter().find(|f| f.name == "estacionaria").unwrap();
        let base_stat = run_session(&baseline, stat);
        let stub_stat = run_session(&stub, stat);
        assert_eq!(base_stat.abstained, 0);
        assert_eq!(stub_stat.abstained, 0);
        assert!(
            base_stat.metrics.mae < stub_stat.metrics.mae,
            "estacionaria: baseline mae={} doble mae={}",
            base_stat.metrics.mae,
            stub_stat.metrics.mae
        );
        // La deriva se declara: el baseline se abstiene en el tramo.
        let drift = corpus.iter().find(|f| f.name == "deriva").unwrap();
        assert!(run_session(&baseline, drift).abstained > 0);
    }

    #[test]
    fn criterio_de_adopcion_falla_con_el_doble_y_pasa_con_un_candidato_medido() {
        let report = probe_jepa_comparison();
        assert!(!report.adoption.adoptable);
        assert!(
            report.adoption.failed_checks.contains(&"vram_not_run"),
            "fallos={:?}",
            report.adoption.failed_checks
        );
        assert!(
            report
                .adoption
                .failed_checks
                .contains(&"pares_insuficientes"),
            "fallos={:?}",
            report.adoption.failed_checks
        );
        // Un candidato hipotetico que cumpliera cada numero seria adoptable:
        // el criterio es falsable en ambos sentidos, no un no permanente.
        let baseline = ScoreMetrics {
            n: 300,
            mae: 10.0,
            rmse: 12.0,
            bias: 0.0,
            coverage_permille: 950,
        };
        let candidate = ScoreMetrics {
            n: 300,
            mae: 7.0,
            rmse: 8.0,
            bias: 0.0,
            coverage_permille: 940,
        };
        let ok = evaluate_adoption(
            &baseline,
            &candidate,
            1_000_000,
            Some(1 << 30),
            10,
            &AdoptionCriterion::default(),
        );
        assert!(ok.adoptable, "fallos={:?}", ok.failed_checks);
        let sin_vram = evaluate_adoption(
            &baseline,
            &candidate,
            1_000_000,
            None,
            10,
            &AdoptionCriterion::default(),
        );
        assert!(!sin_vram.adoptable);
        assert_eq!(sin_vram.failed_checks, vec!["vram_not_run"]);
    }

    #[test]
    fn latencia_p95_medida_de_ambos_proveedores() {
        let corpus = comparison_corpus();
        let history = &corpus
            .iter()
            .find(|f| f.name == "tendencia")
            .unwrap()
            .values[..COMPARISON_HISTORY_STEPS];
        let req = request("tendencia:origin_wait_ms", 1, 1);
        let base = measure_forecast_latency(&EwmaCusumPredictor::default(), &req, history, 200);
        let stub = measure_forecast_latency(&JepaDoublePredictor::default(), &req, history, 200);
        assert_eq!(base.iterations, 200);
        assert_eq!(stub.iterations, 200);
        assert!(base.p95_ns > 0 && stub.p95_ns > 0);
        assert!(base.p95_ns <= base.max_ns && stub.p95_ns <= stub.max_ns);
        println!(
            "BEG135-LATENCIA baseline_p95_ns={} doble_p95_ns={}",
            base.p95_ns, stub.p95_ns
        );
    }

    #[test]
    fn wayland_sin_consentimiento_no_hay_frame_ni_muestra() {
        use crate::wayland::{FrameSample, RejectReason, Seal};
        let seal = Seal::new("sess-1", "win-1");
        let frame = FrameSample {
            seal: seal.clone(),
            seq: 1,
            width_px: 128,
            height_px: 128,
            tile_hashes: vec![1, 2, 3, 4],
            mono_ns: 0,
        };
        let mut watch = crate::wayland::WaylandWatch::new();
        let mut engine = PredictorEngine::new();
        assert_eq!(watch.ingest(&frame), Err(RejectReason::NoConsent));
        assert!(wayland_delta_or_absent(&watch).is_none());
        assert!(engine.history("wayland:wayland_bytes_delta").is_none());
        // Con grant, el delta alimenta la serie de bytes.
        assert!(watch.grant(seal));
        watch.ingest(&frame).unwrap();
        let delta = wayland_delta_or_absent(&watch).expect("delta consentido");
        let expected = delta.bytes_delta_est as f64;
        observe_wayland_delta(&mut engine, "wayland", 0, 1, delta).unwrap();
        let (fed, _, _) = engine.history("wayland:wayland_bytes_delta").unwrap();
        assert_eq!(fed, vec![expected]);
    }

    #[test]
    fn sonda_jepa_declara_doble_not_run_y_adopcion() {
        let report = probe_jepa_comparison();
        assert_eq!(report.wayland.rejected_no_consent, 1);
        assert!(report.wayland.no_consent_declared);
        assert_eq!(report.wayland.samples_fed_with_consent, 1);
        let json = render_jepa_comparison_json(&report);
        assert!(json.contains("\"double\":true"), "json={json}");
        assert!(json.contains("\"real\":false"), "json={json}");
        assert!(json.contains("\"real_jepa\":\"NOT_RUN\""), "json={json}");
        assert!(json.contains("\"vram\":\"NOT_RUN\""), "json={json}");
        assert!(json.contains("jepa-double@v1"), "json={json}");
        assert!(json.contains("\"adoptable\":false"), "json={json}");
        assert!(json.contains("estacionaria"), "json={json}");
        assert!(json.contains("tendencia"), "json={json}");
        assert!(json.contains("deriva"), "json={json}");
        for s in &report.stub_sessions {
            println!(
                "BEG135-DOBLE {} n={} mae={:.3} rmse={:.3} cobertura={} abstenciones={}",
                s.session,
                s.metrics.n,
                s.metrics.mae,
                s.metrics.rmse,
                s.metrics.coverage_permille,
                s.abstained
            );
        }
        for s in &report.baseline_sessions {
            println!(
                "BEG135-BASE {} n={} mae={:.3} rmse={:.3} cobertura={} abstenciones={}",
                s.session,
                s.metrics.n,
                s.metrics.mae,
                s.metrics.rmse,
                s.metrics.coverage_permille,
                s.abstained
            );
        }
        println!(
            "BEG135-POOL baseline_mae={:.3} doble_mae={:.3} baseline_p95_ns={} doble_p95_ns={} fallos_adopcion={:?}",
            report.baseline_pooled.mae,
            report.stub_pooled.mae,
            report.baseline_latency.p95_ns,
            report.stub_latency.p95_ns,
            report.adoption.failed_checks
        );
    }

    #[test]
    fn sin_modelo_real_disponibilidad_not_run_y_sin_base_registrada() {
        // Nucleo puro: sin ruta o ruta inexistente => NOT_RUN;
        // solo la ruta anunciada y existente declara artefacto.
        let sin_ruta = real_jepa_availability_from(JEPA_MODEL_ENV_VAR, None, false);
        assert!(!sin_ruta.available);
        assert_eq!(sin_ruta.status, "NOT_RUN");
        assert_eq!(sin_ruta.source, "not_configured");
        assert_eq!(sin_ruta.path, None);
        let vacia = real_jepa_availability_from(JEPA_MODEL_ENV_VAR, Some("  "), true);
        assert!(!vacia.available && vacia.status == "NOT_RUN");
        let ausente =
            real_jepa_availability_from(JEPA_MODEL_ENV_VAR, Some("/no/existe/jepa.onnx"), false);
        assert!(!ausente.available);
        assert_eq!(ausente.status, "NOT_RUN");
        assert_eq!(ausente.source, JEPA_MODEL_ENV_VAR);
        let presente = real_jepa_availability_from(
            JEPA_MODEL_ENV_VAR_PATH,
            Some("/modelos/jepa/modelo"),
            true,
        );
        assert!(presente.available);
        assert_eq!(presente.status, "available");
        // La identidad real esta reservada sin base: sin modelo
        // medido, el registro no acepta `predict.jepa-real@v1`.
        assert_ne!(JEPA_REAL_PREDICTOR_ID, "jepa-double");
        assert!(
            basis_registration(BK::Rule, predict_basis(JEPA_REAL_PREDICTOR_ID, 1).id()).is_none()
        );
        // La sonda del doble declara disponibilidad coherente,
        // candidato no real, VRAM NOT_RUN y conclusion honesta.
        let report = probe_jepa_comparison();
        assert_eq!(
            report.availability.available,
            report.availability.status == "available"
        );
        assert!(!report.candidate_is_real);
        assert_eq!(report.candidate_vram_bytes, None);
        assert_eq!(
            report.conclusion,
            ComparisonConclusion::KeepBaselineSoleReal
        );
        let json = render_jepa_comparison_json(&report);
        assert!(
            json.contains("\"conclusion\":\"keep_baseline_sole_real\""),
            "json={json}"
        );
        assert!(json.contains("\"candidate_is_real\":false"), "json={json}");
        assert!(
            json.contains(&format!(
                "\"status\":{}",
                json_string(report.availability.status)
            )),
            "json={json}"
        );
        // Sin JEPA el producto sigue igual: la sonda por defecto
        // predice con el baseline, sin necesitar al doble.
        assert!(probe_baseline().stationary_prediction.is_some());
        println!(
            "BEG149-DISPONIBILIDAD status={} source={} path={:?} conclusion={}",
            report.availability.status,
            report.availability.source,
            report.availability.path,
            report.conclusion.as_str()
        );
    }

    #[test]
    fn comparativa_declara_donde_gana_y_pierde_cada_predictor() {
        let report = probe_jepa_comparison();
        assert_eq!(report.session_comparisons.len(), 3);
        let winner = |name: &str| {
            report
                .session_comparisons
                .iter()
                .find(|c| c.session == name)
                .expect("sesion comparada")
                .winner
        };
        // Medido por el arnes (BEG-135): el baseline gana en
        // estacionaria (menor MAE donde ambos predicen), calla
        // declarado en tendencia (el doble si predice: cobertura
        // sin MAE comparable) y aun asi el doble no supera el
        // criterio agregado, como firma la conclusion.
        assert_eq!(winner("estacionaria"), SessionWinner::Baseline);
        assert_eq!(winner("tendencia"), SessionWinner::BaselineAbstains);
        assert_eq!(winner("deriva"), SessionWinner::Candidate);
        for comparison in &report.session_comparisons {
            println!(
                "BEG149-SESION {} winner={} baseline_n={} candidate_n={} baseline_mae={:.3} candidate_mae={:.3} baseline_abstenciones={} candidate_abstenciones={}",
                comparison.session,
                comparison.winner.as_str(),
                comparison.baseline_metrics.n,
                comparison.candidate_metrics.n,
                comparison.baseline_metrics.mae,
                comparison.candidate_metrics.mae,
                comparison.baseline_abstained,
                comparison.candidate_abstained
            );
        }
        let ratio = report.stub_pooled.mae / report.baseline_pooled.mae;
        println!(
            "BEG149-POOL baseline_n={} candidate_n={} baseline_mae={:.3} candidate_mae={:.3} mae_ratio={:.3} baseline_p95_ns={} candidate_p95_ns={} conclusion={}",
            report.baseline_pooled.n,
            report.stub_pooled.n,
            report.baseline_pooled.mae,
            report.stub_pooled.mae,
            ratio,
            report.baseline_latency.p95_ns,
            report.stub_latency.p95_ns,
            report.conclusion.as_str()
        );
        assert!(
            ratio > ADOPTION_MAX_MAE_RATIO,
            "el doble no supera la mejora exigida: ratio={ratio}"
        );
    }

    fn fabricated(session: &str, n: u64, mae: f64, abstained: u64) -> ProviderSessionResult {
        ProviderSessionResult {
            provider_id: "fabricado".to_string(),
            session: session.to_string(),
            metrics: ScoreMetrics {
                n,
                mae,
                rmse: mae,
                bias: 0.0,
                coverage_permille: 950,
            },
            scored: Vec::new(),
            forecasts_requested: 12,
            issued: n,
            abstained,
        }
    }

    #[test]
    fn empate_o_derrota_mantienen_el_baseline_y_el_camino_generico_ejecuta() {
        let base = fabricated("s", 12, 2.0, 0);
        assert_eq!(
            session_winner(&base, &fabricated("s", 12, 2.0, 0)),
            SessionWinner::Tie
        );
        assert_eq!(
            session_winner(&base, &fabricated("s", 12, 3.0, 0)),
            SessionWinner::Baseline
        );
        assert_eq!(
            session_winner(&base, &fabricated("s", 0, 0.0, 12)),
            SessionWinner::CandidateAbstains
        );
        assert_eq!(
            session_winner(&fabricated("s", 0, 0.0, 12), &base),
            SessionWinner::BaselineAbstains
        );
        // Conclusion: solo adoptable Y real adopta; el doble,
        // aun adoptable en numeros, nunca se adopta como real.
        let adoptable = AdoptionEvaluation {
            adoptable: true,
            failed_checks: Vec::new(),
        };
        assert_eq!(
            comparison_conclusion(&adoptable, true),
            ComparisonConclusion::AdoptCandidate
        );
        assert_eq!(
            comparison_conclusion(&adoptable, false),
            ComparisonConclusion::KeepBaselineSoleReal
        );
        let not_adoptable = AdoptionEvaluation {
            adoptable: false,
            failed_checks: vec!["vram_not_run"],
        };
        assert_eq!(
            comparison_conclusion(&not_adoptable, true),
            ComparisonConclusion::KeepBaselineSoleReal
        );
        // Camino generico ejecutable contra cualquier proveedor:
        // el baseline contra si mismo empata sesion a sesion y,
        // sin la mejora del 20 %, el empate mantiene al
        // estadistico como unico real.
        let report = compare_with_candidate(&EwmaCusumPredictor::default(), Some(1 << 30), false);
        assert_eq!(report.candidate_id, "ewma-cusum@v1");
        assert_eq!(report.stub_pooled, report.baseline_pooled);
        assert!(!report.adoption.adoptable);
        assert!(
            report
                .adoption
                .failed_checks
                .contains(&"mae_sin_mejora_suficiente"),
            "fallos={:?}",
            report.adoption.failed_checks
        );
        assert_eq!(
            report.conclusion,
            ComparisonConclusion::KeepBaselineSoleReal
        );
        assert!(report
            .session_comparisons
            .iter()
            .all(|c| matches!(c.winner, SessionWinner::Tie | SessionWinner::BothAbstain)));
        println!(
            "BEG149-GENERICO candidate={} fallos={:?} conclusion={}",
            report.candidate_id,
            report.adoption.failed_checks,
            report.conclusion.as_str()
        );
    }
}
