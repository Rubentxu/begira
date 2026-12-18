//! Adaptador OBI de solo lectura (BEG-030): «ver qué parte del
//! servicio respondió sin modificarlo», sin SDK en la aplicación.
//!
//! Decisiones (documentadas, no implícitas):
//! - **Begira no instala sondas de kernel ni eleva privilegios**
//!   (fuera de alcance de la tarea). Consume la telemetría de un
//!   **productor OBI separado y autorizado** — un exportador
//!   OTLP/JSON externo (p. ej. un ebpf-obi *style exporter*
//!   desplegado por la persona operadora, con los permisos que
//!   esa sonda exija *fuera* de Begira) que entrega sus
//!   mediciones por la ingesta saneada de BEG-029
//!   (`POST /v1/traces` sobre el socket Unix `0600` del
//!   propietario). El núcleo y este adaptador corren siempre con
//!   privilegios ordinarios: solo leen de ese endpoint autorizado.
//! - **Declaración explícita, nunca escaneo**: el servicio Linux
//!   objetivo y su productor se declaran al arrancar la sesión
//!   (`begira run|serve --obi-service <service.name>
//!   [--obi-producer <etiqueta>]`). Sin declaración no hay ámbito
//!   y ninguna medición OBI está permitida. Begira jamás sondea
//!   puertos, procesos ni catálogos para «descubrir» productores.
//! - **Detección por evidencia, no por sondeo**: el productor se
//!   declara «detectado» únicamente cuando ha entregado al menos
//!   una medición OBI **en ámbito** (procedencia OBI y
//!   `service.name` declarado) por el endpoint autorizado. Antes
//!   de eso el estado es `configured_no_producer_detected` (o
//!   `not_configured`), con la explicación del límite visible en
//!   `GET /v1/obi/status` sin bloquear el resto de la sesión.
//! - **Muestra histórica ≠ productor presente** (BEG-073): el
//!   estado distingue tres cosas que no deben fundirse:
//!   (a) la **última muestra** almacenada, con su instante de
//!   llegada al endpoint autorizado (`last_sample_at_unix_ms` y
//!   su edad al consultar, `last_sample_age_ms`);
//!   (b) el **origen verificado**: hubo una entrega en ámbito
//!   aceptada por el endpoint autorizado para el servicio
//!   objetivo (`origin_verified`/`verified_origin_service`),
//!   hecho histórico que no caduca; y (c) la **disponibilidad
//!   actual**, que Begira jamás sondea (no escanea ni pregunta
//!   al productor): solo cabe decir `recently_observed` si la
//!   última muestra llegó dentro de la ventana declarada
//!   `PRODUCER_FRESHNESS_WINDOW_MS`; pasada la ventana —o sin
//!   muestra nunca— la disponibilidad es **desconocida**
//!   (`unknown_stale_sample`/`unknown_no_sample`), el estado
//!   pasa a `producer_historical_availability_unknown` y
//!   `producer_detected` vuelve a `false`. Una muestra antigua
//!   nunca acredita presencia actual, y la entrega de otro
//!   servicio (omitida) jamás refresca la última muestra del
//!   objetivo. La ventana es una cota declarada de recencia de
//!   entrega, no una prueba de vida: ni siquiera dentro de la
//!   ventana se afirma que el productor siga vivo «ahora».
//! - **Antigüedad monotónica, hora civil solo contexto**
//!   (BEG-100): la caducidad (`last_sample_age_ms`,
//!   `availability`, `producer_detected`) se mide únicamente
//!   con el reloj monotónico de recepción (ms desde el origen
//!   `Instant` del proceso, `last_accepted_monotonic_ms`);
//!   `last_sample_at_unix_ms` es la hora civil de llegada y se
//!   muestra solo como contexto (`freshness_clock:"monotonic"`,
//!   `civil_time_role:"context_only"`). Un salto del reloj
//!   civil —adelante o atrás— nunca rejuvenece una muestra
//!   antigua ni caduca una reciente: la muestra antigua no
//!   parece vigente tras cambiar el reloj civil. Sin sello
//!   monotónico la edad es indeterminada (fail-closed), jamás
//!   reciente por defecto.
//! - **Procedencia del productor en tres bases** (BEG-100):
//!   `producer_source` distingue `declared` (solo la etiqueta
//!   del operador, `--obi-producer`, sin evidencia aún),
//!   `observed` (entrega en ámbito aceptada por el endpoint
//!   autorizado; la vigencia corriente la da `availability`,
//!   no esta base) e `indeterminate` (ni etiqueta declarada ni
//!   observación, incluido sin configurar). La etiqueta
//!   declarada jamás se presenta como observada:
//!   `producer_observed`/`origin_verified` solo salen de la
//!   evidencia, y sin productor autorizado el resumen degrada
//!   a `declared`/`indeterminate` conservando visible la
//!   degradación.
//! - **Procedencia cerrada por tramo**: el atributo
//!   `begira.source` con valores cerrados `obi`/`sdk` viaja por la
//!   ingesta de BEG-029 y se conserva solo como enum saneado
//!   (`obi`/`sdk`/`unknown`); cualquier otro valor se descarta
//!   contado y el tramo queda `unknown` (las cargas BEG-029 sin
//!   el atributo siguen siendo `unknown`, compatibles). Un
//!   productor OBI real sin el atributo quedaría `unknown`: el
//!   contrato de este adaptador exige que el productor (o su
//!   reenviador autorizado) marque `begira.source=obi`.
//! - **Clasificación BEG-107**: el estado y el resumen llevan una
//!   clave aditiva `ontology` (contrato común de
//!   `src/ontology.rs`) que clasifica campo a campo: contadores y
//!   sellos de llegada son observados (fuente: endpoint
//!   autorizado), edad/disponibilidad/estado/detección son
//!   deducidos (regla monotónica y ventana declaradas, jamás
//!   presentados como observados), `origin_verified` y la base
//!   observada del productor son comprobados (evidencia: entrega
//!   en ámbito aceptada), y la declaración del operador
//!   (`target_service`/`producer_label`) queda ausente declarada:
//!   declarar el servicio o la etiqueta no es observarlos.
//! - **Ámbito y omisión**: una medición OBI cuyo `service.name`
//!   no es el objetivo declarado (o si no hay objetivo) se omite
//!   **antes de almacenarse**, se cuenta en el acuse de ingesta y
//!   en el estado, y por traza cuando la traza se conserva. Las
//!   mediciones SDK o sin procedencia no están sujetas a este
//!   filtro de ámbito (la restricción es del productor OBI).
//! - **Reconciliación sin doble conteo**: la explicación de
//!   BEG-029 ya mide la **unión** de intervalos; BEG-030 añade la
//!   procedencia por tramo y segmento, los conteos por
//!   procedencia, el solapamiento OBI∩SDK fusionado
//!   (`cross_provenance_overlap_ns`) y la suma ingenua de
//!   duraciones solo como contraste declarado. La duración
//!   explicada es siempre la unión medida: el tiempo solapado se
//!   declara como solapamiento, nunca se suma dos veces.
//!
//! **Procedimiento en un entorno autorizado real** (pendiente de
//! ejecutar donde exista un productor OBI real; esta máquina de
//! pruebas no lo tiene y no se instalan sondas):
//! 1. La persona operadora despliega, fuera de Begira y con los
//!    permisos que su sonda requiera, un exportador OBI separado
//!    para el servicio objetivo, configurado para emitir
//!    OTLP/JSON con `service.name` = ese servicio y
//!    `begira.source=obi` por tramo, entregando en
//!    `POST /v1/traces` del socket de la sesión (socket `0600`
//!    del propietario: el productor debe poder escribir ahí).
//! 2. Arranca la sesión: `begira run --obi-service
//!    <service.name> --obi-producer <etiqueta> -- <comando>`.
//! 3. Verifica: `begira obi-status --socket RUTA` pasa a
//!    `producer_detected` tras la primera entrega en ámbito
//!    (con `origin_verified:true` y la última muestra fechada);
//!    si el productor deja de entregar, pasado el plazo de
//!    recencia el estado declara disponibilidad desconocida
//!    sin perder la consulta de lo ya ingerido, y
//!    `GET /v1/traces/explain?trace_id=...` muestra la
//!    procedencia `obi` reconciliada con los tramos SDK del
//!    mismo servicio, con la cobertura OBI explícita.
//! La prueba de integración (`tests/obi_traces.rs`) demuestra el
//! adaptador contra un productor *stub* fiel al contrato
//! OTLP/JSON de BEG-029 y un servicio HTTP propio sin SDK sobre
//! loopback; la prueba con un productor OBI real queda pendiente
//! en el entorno que lo tenga, siguiendo el procedimiento de
//! arriba.

use crate::evidence::json_string;
use crate::ontology::{export_json, BasisRef, Classified, ClassifiedEntry};

/// Longitud máxima de la identidad del servicio objetivo o de la
/// etiqueta del productor (mismo criterio que los nombres OTLP).
const MAX_IDENTITY_LEN: usize = 128;

/// Procedencia saneada de un tramo: enum cerrado. El valor crudo
/// del atributo nunca se conserva más allá de esta clasificación.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    /// Productor OBI separado y autorizado (`begira.source=obi`).
    Obi,
    /// Instrumentación SDK de la aplicación (`begira.source=sdk`).
    Sdk,
    /// Sin marcador válido (cargas BEG-029 anteriores, valores
    /// ajenos descartados al contar).
    Unknown,
}

impl Provenance {
    /// Clasifica el valor de `begira.source`. Solo los literales
    /// cerrados cuentan; cualquier otra cosa es `None`.
    pub fn from_attr_value(value: &str) -> Option<Provenance> {
        match value {
            "obi" => Some(Provenance::Obi),
            "sdk" => Some(Provenance::Sdk),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Provenance::Obi => "obi",
            Provenance::Sdk => "sdk",
            Provenance::Unknown => "unknown",
        }
    }
}

/// Nombre declarable (servicio objetivo o etiqueta de productor):
/// no vacío, sin controles ni DEL y dentro del tope.
fn valid_identity(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_IDENTITY_LEN
        && !value.chars().any(|c| c < ' ' || c == '\u{7f}')
}

/// Declaración explícita del ámbito OBI de una sesión: a lo sumo
/// UN servicio objetivo (su `service.name`) y, opcionalmente, la
/// etiqueta del productor separado que la persona desplegó.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObiConfig {
    target_service: Option<String>,
    producer_label: Option<String>,
}

impl ObiConfig {
    /// Valida la declaración. Etiqueta sin servicio objetivo es
    /// error: un productor sin identidad declarada no delimita
    /// ámbito alguno. Duplicados los rechaza el parser de CLI.
    pub fn new(
        target_service: Option<String>,
        producer_label: Option<String>,
    ) -> Result<ObiConfig, String> {
        if let Some(service) = &target_service {
            if !valid_identity(service) {
                return Err(format!(
                    "--obi-service inválido: vacío, con caracteres de control o mayor que {MAX_IDENTITY_LEN} bytes"
                ));
            }
        }
        if let Some(label) = &producer_label {
            if !valid_identity(label) {
                return Err(format!(
                    "--obi-producer inválido: vacío, con caracteres de control o mayor que {MAX_IDENTITY_LEN} bytes"
                ));
            }
            if target_service.is_none() {
                return Err(
                    "--obi-producer necesita --obi-service: sin servicio objetivo declarado no hay ámbito"
                        .to_string(),
                );
            }
        }
        Ok(ObiConfig {
            target_service,
            producer_label,
        })
    }

    pub fn target_service(&self) -> Option<&str> {
        self.target_service.as_deref()
    }

    pub fn producer_label(&self) -> Option<&str> {
        self.producer_label.as_deref()
    }

    pub fn is_configured(&self) -> bool {
        self.target_service.is_some()
    }

    /// ¿Está permitida una medición OBI de este `service.name`?
    /// Solo el objetivo declarado exactamente; sin declaración,
    /// nada. `None` (recurso sin `service.name`) nunca está en
    /// ámbito.
    pub fn admits(&self, service: Option<&str>) -> bool {
        match (&self.target_service, service) {
            (Some(target), Some(name)) => target == name,
            _ => false,
        }
    }
}

/// Ventana declarada de recencia de la última muestra OBI
/// (BEG-073): una entrega en ámbito solo sostiene
/// `recently_observed` durante este plazo desde su llegada al
/// endpoint autorizado. Pasado el plazo la disponibilidad pasa
/// a desconocida — no se afirma ausencia, porque nada sondea
/// al productor — y una muestra antigua jamás acredita que
/// siga presente.
pub const PRODUCER_FRESHNESS_WINDOW_MS: u64 = 30_000;

/// Hora civil actual en milisegundos Unix. Solo contexto
/// mostrado (`last_sample_at_unix_ms`, instante de llegada):
/// jamás decide caducidad (BEG-100), porque un salto del
/// reloj civil la falsearía en ambos sentidos. Nunca es el
/// tiempo del tramo, que es tiempo de la aplicación observada.
pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Origen monotónico del proceso (BEG-100): los sellos
/// monotónicos son ms transcurridos desde aquí.
fn monotonic_origin() -> std::time::Instant {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *ORIGIN.get_or_init(std::time::Instant::now)
}

/// Reloj monotónico actual en milisegundos desde el origen
/// del proceso (BEG-100): único reloj que decide la edad y la
/// caducidad de la última muestra. No retrocede ni salta con
/// el reloj civil; solo es comparable dentro del proceso.
pub fn monotonic_now_ms() -> u64 {
    monotonic_origin().elapsed().as_millis() as u64
}

/// Contadores globales del adaptador (solo cantidades).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObiCounters {
    /// Mediciones OBI en ámbito efectivamente almacenadas.
    pub accepted: u64,
    /// Mediciones OBI omitidas por ámbito (antes de almacenar).
    pub out_of_scope: u64,
    /// Llegada (ms Unix, hora civil) de la última muestra OBI
    /// en ámbito efectivamente almacenada (BEG-073). Solo
    /// contexto mostrado (BEG-100): jamás decide caducidad.
    /// `None` = aún ninguna; las entregas de otro servicio,
    /// omitidas, no lo mueven.
    pub last_accepted_unix_ms: Option<u64>,
    /// Sello monotónico (ms del reloj monotónico del proceso,
    /// BEG-100) de esa misma llegada: único dato del que se
    /// deriva la edad y la vigencia. `None` = edad
    /// indeterminada (fail-closed), nunca reciente por defecto.
    pub last_accepted_monotonic_ms: Option<u64>,
}

/// Disponibilidad actual del productor según la evidencia de
/// entrega (BEG-073). Begira nunca sondea al productor: el
/// valor honesto sin entrega reciente es siempre desconocido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObiAvailability {
    /// Sin `--obi-service` declarado.
    NotConfigured,
    /// Declarado, pero ninguna muestra en ámbito ha llegado.
    UnknownNoSample,
    /// La última muestra llegó dentro de la ventana de
    /// recencia: entrega reciente, no prueba de vida actual.
    RecentlyObserved,
    /// Hubo muestra(s) verificada(s), pero la última quedó
    /// fuera de la ventana: presencia actual desconocida.
    UnknownStaleSample,
}

impl ObiAvailability {
    pub fn as_str(&self) -> &'static str {
        match self {
            ObiAvailability::NotConfigured => "not_configured",
            ObiAvailability::UnknownNoSample => "unknown_no_sample",
            ObiAvailability::RecentlyObserved => "recently_observed",
            ObiAvailability::UnknownStaleSample => "unknown_stale_sample",
        }
    }
}

/// Edad monotónica de la última muestra en ámbito al
/// instante monotónico `now_mono_ms` (BEG-100); `None` si aún
/// no llegó ninguna o si falta el sello monotónico
/// (indeterminada, fail-closed). La hora civil jamás entra:
/// un salto civil no altera esta edad en ningún sentido.
pub fn last_sample_age_ms(counters: &ObiCounters, now_mono_ms: u64) -> Option<u64> {
    counters
        .last_accepted_monotonic_ms
        .map(|last| now_mono_ms.saturating_sub(last))
}

/// Disponibilidad derivada de la configuración y los
/// contadores al instante monotónico `now_mono_ms`
/// (BEG-073/BEG-100). Sin sello monotónico no cabe
/// `recently_observed`: una muestra sin edad medible nunca
/// parece vigente.
pub fn availability_of(
    config: &ObiConfig,
    counters: &ObiCounters,
    now_mono_ms: u64,
) -> ObiAvailability {
    if !config.is_configured() {
        return ObiAvailability::NotConfigured;
    }
    match last_sample_age_ms(counters, now_mono_ms) {
        None => ObiAvailability::UnknownNoSample,
        Some(age) if age <= PRODUCER_FRESHNESS_WINDOW_MS => ObiAvailability::RecentlyObserved,
        Some(_) => ObiAvailability::UnknownStaleSample,
    }
}

/// ¿Se verificó alguna vez el origen (entrega en ámbito
/// aceptada por el endpoint autorizado, BEG-073)? Hecho
/// histórico: no caduca con la ventana de recencia. Basta
/// cualquier sello de la entrega (monotónico o civil).
pub fn origin_verified_of(counters: &ObiCounters) -> bool {
    counters.accepted > 0
        && (counters.last_accepted_monotonic_ms.is_some()
            || counters.last_accepted_unix_ms.is_some())
}

/// Base de procedencia declarada del productor en el resumen
/// (BEG-100): de dónde sale su identidad, sin fundirla con
/// la vigencia (que da `ObiAvailability`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProducerSource {
    /// Solo la etiqueta del operador (`--obi-producer`):
    /// identidad declarada, aún sin evidencia de entrega.
    Declared,
    /// Entrega en ámbito aceptada por el endpoint
    /// autorizado: identidad observada. Histórica si la
    /// última muestra caducó; la vigencia la separa
    /// `availability`/`producer_detected`.
    Observed,
    /// Ni etiqueta declarada ni observación (incluido sin
    /// configurar): nada sostiene una identidad.
    Indeterminate,
}

impl ProducerSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProducerSource::Declared => "declared",
            ProducerSource::Observed => "observed",
            ProducerSource::Indeterminate => "indeterminate",
        }
    }
}

/// Base del productor según declaración y evidencia
/// (BEG-100): la observación manda sobre la declaración; la
/// etiqueta declarada sin evidencia queda `declared`, jamás
/// presentada como observada, y sin ambas bases es
/// `indeterminate` con la degradación visible.
pub fn producer_source_of(config: &ObiConfig, counters: &ObiCounters) -> ProducerSource {
    if origin_verified_of(counters) {
        ProducerSource::Observed
    } else if config.producer_label().is_some() {
        ProducerSource::Declared
    } else {
        ProducerSource::Indeterminate
    }
}

/// ¿Hubo observación en ámbito aceptada alguna vez
/// (BEG-100)? Es el hecho histórico de `origin_verified_of`;
/// la etiqueta declarada por sí sola nunca lo es.
pub fn producer_observed_of(counters: &ObiCounters) -> bool {
    origin_verified_of(counters)
}

/// Estado cerrado del adaptador para una sesión.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObiState {
    /// Sin servicio objetivo declarado.
    NotConfigured,
    /// Declarado, pero aún sin ninguna entrega OBI en ámbito.
    ConfiguredNoProducerDetected,
    /// Entrega OBI en ámbito reciente (dentro de la ventana
    /// de recencia): el productor separado entregó hace poco;
    /// no se afirma que siga presente «ahora» (BEG-073).
    ProducerDetected,
    /// Hubo entregas OBI en ámbito verificadas, pero la última
    /// quedó fuera de la ventana de recencia: la muestra es
    /// histórica y la disponibilidad actual es desconocida
    /// (BEG-073). Lo ya ingerido sigue siendo consultable.
    ProducerHistoricalAvailabilityUnknown,
}

impl ObiState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ObiState::NotConfigured => "not_configured",
            ObiState::ConfiguredNoProducerDetected => "configured_no_producer_detected",
            ObiState::ProducerDetected => "producer_detected",
            ObiState::ProducerHistoricalAvailabilityUnknown => {
                "producer_historical_availability_unknown"
            }
        }
    }
}

fn state_of(config: &ObiConfig, counters: &ObiCounters, now_mono_ms: u64) -> ObiState {
    if !config.is_configured() {
        ObiState::NotConfigured
    } else if counters.accepted == 0 {
        ObiState::ConfiguredNoProducerDetected
    } else if availability_of(config, counters, now_mono_ms) == ObiAvailability::RecentlyObserved
    {
        ObiState::ProducerDetected
    } else {
        // Muestra(s) histórica(s) verificada(s) sin entrega
        // reciente: presencia actual desconocida (BEG-073). El
        // caso accepted>0 sin sello monotónico cae aquí a
        // propósito (BEG-100): sin edad monotónica no cabe
        // declarar detección vigente, aunque la hora civil
        // de la llegada parezca reciente.
        ObiState::ProducerHistoricalAvailabilityUnknown
    }
}

fn explanation_of(state: ObiState) -> &'static str {
    match state {
        ObiState::NotConfigured => {
            "Sin servicio objetivo declarado (--obi-service) ninguna medición OBI está permitida; Begira no escanea ni instala sondas de kernel. Declara el servicio Linux objetivo y despliega el productor OBI separado y autorizado fuera de Begira: el resto de la sesión sigue intacto."
        }
        ObiState::ConfiguredNoProducerDetected => {
            "Servicio objetivo declarado, pero aún no ha llegado ninguna medición OBI en ámbito por el endpoint autorizado POST /v1/traces: o el productor OBI separado no está desplegado, o no puede escribir en el socket 0600 del propietario (permiso). Begira no instala sondas ni eleva privilegios; despliega el productor fuera de Begira y vuelve a consultar este estado. El resto de la sesión sigue intacto."
        }
        ObiState::ProducerDetected => {
            "Productor OBI separado con entrega reciente: la última muestra en ámbito llegó dentro de la ventana de recencia por el endpoint autorizado (esto no prueba que siga presente «ahora»: Begira nunca sondea al productor). La edad se midió con reloj monotónico; la hora civil de llegada es solo contexto. La procedencia OBI se distingue de la SDK y el solapamiento entre ambas, del mismo servicio, se reconcilia sin duplicar la duración."
        }
        ObiState::ProducerHistoricalAvailabilityUnknown => {
            "La última muestra OBI en ámbito es histórica: el origen quedó verificado en su día, pero ninguna entrega reciente sostiene la presencia y la disponibilidad actual es desconocida (Begira nunca sondea al productor). Una muestra antigua no acredita que el productor siga presente, ni siquiera si un salto atrás del reloj civil la hiciera parecer reciente: la edad es monotónica y la hora civil es solo contexto. Lo ya ingerido sigue siendo consultable en la explicación de la operación, donde la ausencia queda explícita."
        }
    }
}

fn target_json(config: &ObiConfig) -> String {
    config
        .target_service()
        .map(json_string)
        .unwrap_or_else(|| "null".to_string())
}

fn label_json(config: &ObiConfig) -> String {
    config
        .producer_label()
        .map(json_string)
        .unwrap_or_else(|| "null".to_string())
}

fn opt_u64_json(value: Option<u64>) -> String {
    value
        .map(|v| v.to_string())
        .unwrap_or_else(|| "null".to_string())
}

/// Campos BEG-073/BEG-100 comunes al estado y al resumen: la
/// detección histórica y el origen verificado no caducan; la
/// última muestra va fechada en hora civil (solo contexto) y
/// con su sello monotónico y su edad monotónica al consultar,
/// y la disponibilidad — jamás sondeada — queda explícita.
fn freshness_fields(
    config: &ObiConfig,
    counters: &ObiCounters,
    now_mono_ms: u64,
) -> (bool, bool, String, String, String, String) {
    let verified = origin_verified_of(counters);
    (
        counters.accepted > 0,
        verified,
        if verified {
            target_json(config)
        } else {
            "null".to_string()
        },
        json_string(availability_of(config, counters, now_mono_ms).as_str()),
        json_string(producer_source_of(config, counters).as_str()),
        format!(
            "\"last_sample_at_unix_ms\":{},\"last_sample_at_monotonic_ms\":{},\"last_sample_age_ms\":{},\"freshness_window_ms\":{},\"freshness_clock\":\"monotonic\",\"civil_time_role\":\"context_only\"",
            opt_u64_json(counters.last_accepted_unix_ms),
            opt_u64_json(counters.last_accepted_monotonic_ms),
            opt_u64_json(last_sample_age_ms(counters, now_mono_ms)),
            PRODUCER_FRESHNESS_WINDOW_MS,
        ),
    )
}

/// Entradas BEG-107 del estado OBI al instante monotónico
/// `now_mono_ms` (contrato común de `src/ontology.rs`):
/// contadores y sellos de llegada, observados; edad,
/// disponibilidad, estado y detección, deducidos por la regla
/// monotónica y la ventana declaradas (nunca presentados como
/// observados: `producer_detected` es entrega reciente dentro
/// de la ventana, no presencia comprobada); `origin_verified`
/// y la base observada del productor, comprobados por la
/// entrega en ámbito aceptada; la identidad declarada por el
/// operador, ausente declarada. Desde BEG-112 cada base es una
/// referencia tipada registrada en `BASIS_REGISTRY` (la
/// descripción visible sale del registro); los niveles y
/// valores exportados no cambian respecto a BEG-107.
pub fn ontology_entries_at(
    config: &ObiConfig,
    counters: &ObiCounters,
    now_mono_ms: u64,
) -> Vec<ClassifiedEntry> {
    let verified = origin_verified_of(counters);
    let source = producer_source_of(config, counters);
    let state = state_of(config, counters, now_mono_ms);
    let producer_source = match source {
        ProducerSource::Observed => Classified::verified(
            source.as_str(),
            BasisRef::evidence("obi.in_scope_delivery"),
        ),
        _ => Classified::deduced(
            source.as_str(),
            BasisRef::rule("obi.producer_source_of"),
        ),
    };
    vec![
        Classified::absent(
            config.target_service().map(str::to_string),
            "declaración del operador (--obi-service); ningún nivel observado o comprobado la acredita",
        )
        .to_entry("target_service"),
        Classified::absent(
            config.producer_label().map(str::to_string),
            "declaración del operador (--obi-producer); declarar la etiqueta no es observarla",
        )
        .to_entry("producer_label"),
        producer_source.to_entry("producer_source"),
        Classified::verified(
            verified,
            BasisRef::evidence("obi.ingest_verification"),
        )
        .to_entry("origin_verified"),
        Classified::verified(
            if verified {
                config.target_service().map(str::to_string)
            } else {
                None
            },
            BasisRef::evidence("obi.verified_origin_service"),
        )
        .to_entry("verified_origin_service"),
        Classified::observed(
            counters.accepted,
            BasisRef::source("obi.accepted_obi_spans"),
        )
        .to_entry("accepted_obi_spans"),
        Classified::observed(
            counters.out_of_scope,
            BasisRef::source("obi.omitted_out_of_scope_spans"),
        )
        .to_entry("omitted_out_of_scope_spans"),
        Classified::observed(
            counters.last_accepted_unix_ms,
            BasisRef::source("obi.last_sample_unix_ms"),
        )
        .to_entry("last_sample_at_unix_ms"),
        Classified::observed(
            counters.last_accepted_monotonic_ms,
            BasisRef::source("obi.last_sample_monotonic_ms"),
        )
        .to_entry("last_sample_at_monotonic_ms"),
        Classified::deduced(
            last_sample_age_ms(counters, now_mono_ms),
            BasisRef::rule("obi.last_sample_age"),
        )
        .to_entry("last_sample_age_ms"),
        Classified::deduced(
            availability_of(config, counters, now_mono_ms).as_str(),
            BasisRef::rule("obi.availability_window"),
        )
        .to_entry("availability"),
        Classified::deduced(
            state.as_str(),
            BasisRef::rule("obi.state_of"),
        )
        .to_entry("state"),
        Classified::deduced(
            state == ObiState::ProducerDetected,
            BasisRef::rule("obi.producer_detected"),
        )
        .to_entry("producer_detected"),
    ]
}

/// Exportación BEG-107 del adaptador OBI al instante `now_mono_ms`.
pub fn ontology_json_at(config: &ObiConfig, counters: &ObiCounters, now_mono_ms: u64) -> String {
    export_json("obi", &ontology_entries_at(config, counters, now_mono_ms))
}

/// Resumen al instante monotónico `now_mono_ms`
/// (BEG-073/BEG-100): la edad de la última muestra y la
/// disponibilidad se calculan al consultar, solo con el
/// reloj monotónico; la hora civil almacenada es contexto.
/// `producer_label` es la identidad declarada y
/// `producer_source`/`producer_observed` declaran su base.
pub fn summary_json_at(config: &ObiConfig, counters: &ObiCounters, now_mono_ms: u64) -> String {
    let state = state_of(config, counters, now_mono_ms);
    let (ever, verified, verified_service, availability, producer_source, last) =
        freshness_fields(config, counters, now_mono_ms);
    format!(
        "{{\"configured\":{},\"target_service\":{},\"producer_label\":{},\"producer_source\":{},\"producer_observed\":{},\"producer_detected\":{},\"producer_ever_detected\":{},\"origin_verified\":{},\"verified_origin_service\":{},\"availability\":{},\"state\":{},\"accepted_obi_spans\":{},\"omitted_out_of_scope_spans\":{},{},\"ontology\":{}}}",
        config.is_configured(),
        target_json(config),
        label_json(config),
        producer_source,
        producer_observed_of(counters),
        state == ObiState::ProducerDetected,
        ever,
        verified,
        verified_service,
        availability,
        json_string(state.as_str()),
        counters.accepted,
        counters.out_of_scope,
        last,
        ontology_json_at(config, counters, now_mono_ms),
    )
}

/// Estado completo (`GET /v1/obi/status`, `begira obi-status`).
/// Siempre 200: la ausencia de productor o de permiso se explica
/// aquí sin bloquear ninguna otra ruta de la sesión.
///
/// Estado al instante monotónico `now_mono_ms`
/// (BEG-073/BEG-100): `producer_detected` solo sostiene la
/// entrega reciente dentro de la ventana, medida en
/// monotónico; `producer_ever_detected`/`origin_verified`
/// conservan el hecho histórico sin confundirlo con
/// presencia actual, y `producer_source` declara la base
/// (declarada/observada/indeterminada) de la identidad.
pub fn status_json_at(config: &ObiConfig, counters: &ObiCounters, now_mono_ms: u64) -> String {
    let state = state_of(config, counters, now_mono_ms);
    let (ever, verified, verified_service, availability, producer_source, last) =
        freshness_fields(config, counters, now_mono_ms);
    format!(
        "{{\"task\":\"BEG-030\",\"followup\":\"BEG-073/BEG-100\",\"configured\":{},\"target_service\":{},\"producer_label\":{},\"producer_source\":{},\"producer_observed\":{},\"producer_detected\":{},\"producer_ever_detected\":{},\"origin_verified\":{},\"verified_origin_service\":{},\"availability\":{},\"state\":{},\"accepted_obi_spans\":{},\"omitted_out_of_scope_spans\":{},\"privileges\":\"ordinary\",\"installs_probes\":false,\"endpoint\":\"POST /v1/traces\",{},\"ontology\":{},\"explanation\":{}}}",
        config.is_configured(),
        target_json(config),
        label_json(config),
        producer_source,
        producer_observed_of(counters),
        state == ObiState::ProducerDetected,
        ever,
        verified,
        verified_service,
        availability,
        json_string(state.as_str()),
        counters.accepted,
        counters.out_of_scope,
        last,
        ontology_json_at(config, counters, now_mono_ms),
        json_string(explanation_of(state)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_validation_and_admission() {
        let none = ObiConfig::default();
        assert!(!none.is_configured());
        assert!(!none.admits(Some("svc-a")));
        assert!(!none.admits(None));

        let cfg = ObiConfig::new(Some("svc-a".to_string()), None).unwrap();
        assert!(cfg.is_configured());
        assert!(cfg.admits(Some("svc-a")));
        assert!(!cfg.admits(Some("svc-b")));
        assert!(!cfg.admits(None));

        assert!(ObiConfig::new(None, Some("prod".to_string())).is_err());
        assert!(ObiConfig::new(Some(String::new()), None).is_err());
        assert!(ObiConfig::new(Some("svc\n".to_string()), None).is_err());
        assert!(ObiConfig::new(Some("s".repeat(129)), None).is_err());
        assert!(ObiConfig::new(Some("svc-a".to_string()), Some("l".repeat(129))).is_err());
    }

    #[test]
    fn provenance_closed_enum() {
        assert_eq!(Provenance::from_attr_value("obi"), Some(Provenance::Obi));
        assert_eq!(Provenance::from_attr_value("sdk"), Some(Provenance::Sdk));
        assert_eq!(Provenance::from_attr_value("OBI"), None);
        assert_eq!(Provenance::from_attr_value(""), None);
        assert_eq!(Provenance::from_attr_value("ebpf-obi"), None);
        assert_eq!(Provenance::Unknown.as_str(), "unknown");
    }

    #[test]
    fn status_states_follow_evidence() {
        let counters = ObiCounters::default();
        let mono = monotonic_now_ms();
        let json = status_json_at(&ObiConfig::default(), &counters, mono);
        assert!(json.contains("\"state\":\"not_configured\""), "{json}");
        assert!(json.contains("\"producer_detected\":false"), "{json}");
        assert!(json.contains("\"privileges\":\"ordinary\""), "{json}");
        assert!(json.contains("\"installs_probes\":false"), "{json}");

        let cfg = ObiConfig::new(Some("svc-a".to_string()), Some("ext".to_string())).unwrap();
        let json = status_json_at(&cfg, &counters, mono);
        assert!(
            json.contains("\"state\":\"configured_no_producer_detected\""),
            "{json}"
        );
        assert!(json.contains("socket 0600"), "{json}");

        let detected = ObiCounters {
            accepted: 2,
            out_of_scope: 1,
            last_accepted_unix_ms: Some(now_unix_ms()),
            last_accepted_monotonic_ms: Some(mono),
        };
        let json = status_json_at(&cfg, &detected, mono);
        assert!(json.contains("\"state\":\"producer_detected\""), "{json}");
        assert!(json.contains("\"accepted_obi_spans\":2"), "{json}");
        assert!(json.contains("\"omitted_out_of_scope_spans\":1"), "{json}");
        assert!(
            json.contains("\"availability\":\"recently_observed\""),
            "{json}"
        );
        assert!(json.contains("\"origin_verified\":true"), "{json}");
        assert!(
            json.contains("\"verified_origin_service\":\"svc-a\""),
            "{json}"
        );
        assert!(json.contains("\"producer_ever_detected\":true"), "{json}");
        assert!(json.contains("\"last_sample_at_unix_ms\":"), "{json}");
        assert!(!json.contains("\"last_sample_at_unix_ms\":null"), "{json}");
        assert!(
            json.contains("\"last_sample_at_monotonic_ms\":"),
            "{json}"
        );
        assert!(!json.contains("\"last_sample_at_monotonic_ms\":null"), "{json}");
        assert!(json.contains("\"freshness_clock\":\"monotonic\""), "{json}");
        assert!(
            json.contains("\"civil_time_role\":\"context_only\""),
            "{json}"
        );
        let summary = summary_json_at(&cfg, &detected, mono);
        assert!(
            summary.contains("\"target_service\":\"svc-a\""),
            "{summary}"
        );
    }

    #[test]
    fn stale_sample_never_accredits_current_presence() {
        // BEG-073: con la muestra previa fechada, avanzar el
        // reloj más allá de la ventana apaga la detección
        // vigente sin borrar el origen verificado histórico.
        let cfg = ObiConfig::new(Some("svc-a".to_string()), Some("ext".to_string())).unwrap();
        let counters = ObiCounters {
            accepted: 2,
            out_of_scope: 0,
            last_accepted_unix_ms: Some(1_700_000_000_000),
            last_accepted_monotonic_ms: Some(1_000_000),
        };
        // En el borde de la ventana aún es entrega reciente.
        let fresh = status_json_at(&cfg, &counters, 1_000_000 + PRODUCER_FRESHNESS_WINDOW_MS);
        assert!(fresh.contains("\"state\":\"producer_detected\""), "{fresh}");
        assert!(
            fresh.contains("\"availability\":\"recently_observed\""),
            "{fresh}"
        );

        let stale_now = 1_000_000 + PRODUCER_FRESHNESS_WINDOW_MS + 1;
        let stale = status_json_at(&cfg, &counters, stale_now);
        assert!(
            stale.contains("\"state\":\"producer_historical_availability_unknown\""),
            "{stale}"
        );
        assert!(stale.contains("\"producer_detected\":false"), "{stale}");
        assert!(stale.contains("\"producer_ever_detected\":true"), "{stale}");
        assert!(stale.contains("\"origin_verified\":true"), "{stale}");
        assert!(
            stale.contains("\"verified_origin_service\":\"svc-a\""),
            "{stale}"
        );
        assert!(
            stale.contains("\"availability\":\"unknown_stale_sample\""),
            "{stale}"
        );
        assert!(
            stale.contains("\"last_sample_at_unix_ms\":1700000000000"),
            "{stale}"
        );
        assert!(
            stale.contains("\"last_sample_at_monotonic_ms\":1000000"),
            "{stale}"
        );
        assert!(
            stale.contains(&format!(
                "\"last_sample_age_ms\":{}",
                PRODUCER_FRESHNESS_WINDOW_MS + 1
            )),
            "{stale}"
        );
        assert!(
            stale.contains(&format!(
                "\"freshness_window_ms\":{PRODUCER_FRESHNESS_WINDOW_MS}"
            )),
            "{stale}"
        );
        assert!(stale.contains("no acredita que el productor siga presente"), "{stale}");
        let summary = summary_json_at(&cfg, &counters, stale_now);
        assert!(
            summary.contains("\"availability\":\"unknown_stale_sample\""),
            "{summary}"
        );
        assert!(
            summary.contains("\"state\":\"producer_historical_availability_unknown\""),
            "{summary}"
        );

        // Sin muestra nunca: disponibilidad desconocida sin
        // origen verificado y sin fechas inventadas.
        let never = status_json_at(&cfg, &ObiCounters::default(), 1_000_000);
        assert!(
            never.contains("\"availability\":\"unknown_no_sample\""),
            "{never}"
        );
        assert!(never.contains("\"origin_verified\":false"), "{never}");
        assert!(never.contains("\"producer_ever_detected\":false"), "{never}");
        assert!(
            never.contains("\"last_sample_at_unix_ms\":null"),
            "{never}"
        );
        assert!(never.contains("\"last_sample_age_ms\":null"), "{never}");

        // Sin declarar: disponibilidad no configurada.
        let bare = status_json_at(&ObiConfig::default(), &counters, stale_now);
        assert!(bare.contains("\"availability\":\"not_configured\""), "{bare}");
    }

    #[test]
    fn civil_jumps_never_change_freshness_or_age() {
        // BEG-100 (AC1): el mismo sello monotónico con horas
        // civiles de llegada desplazadas ±2 h (salto atrás y
        // adelante del reloj civil) da idéntica vigencia y
        // edad: la civil es solo el contexto mostrado.
        let cfg = ObiConfig::new(Some("svc-a".to_string()), Some("ext".to_string())).unwrap();
        let mono_last = 10_000_000u64;
        let base_civil = 1_700_000_000_000u64;
        let stale_mono_now = mono_last + PRODUCER_FRESHNESS_WINDOW_MS + 1;
        for civil in [
            base_civil,
            base_civil - 7_200_000, // salto civil atrás: antes rejuvenecía
            base_civil + 7_200_000, // salto civil adelante
        ] {
            let counters = ObiCounters {
                accepted: 1,
                out_of_scope: 0,
                last_accepted_unix_ms: Some(civil),
                last_accepted_monotonic_ms: Some(mono_last),
            };
            let json = status_json_at(&cfg, &counters, stale_mono_now);
            assert!(json.contains("\"producer_detected\":false"), "{json}");
            assert!(
                json.contains("\"availability\":\"unknown_stale_sample\""),
                "{json}"
            );
            assert!(
                json.contains(&format!(
                    "\"last_sample_age_ms\":{}",
                    PRODUCER_FRESHNESS_WINDOW_MS + 1
                )),
                "{json}"
            );
            assert!(json.contains(&format!("\"last_sample_at_unix_ms\":{civil}")), "{json}");
            assert!(json.contains("\"freshness_clock\":\"monotonic\""), "{json}");
        }
        // Y al revés: muestra monotónicamente reciente con
        // hora civil antigua sigue vigente (el salto adelante
        // no caduca lo reciente).
        let recent = ObiCounters {
            accepted: 1,
            out_of_scope: 0,
            last_accepted_unix_ms: Some(base_civil - 7_200_000),
            last_accepted_monotonic_ms: Some(mono_last),
        };
        let json = status_json_at(&cfg, &recent, mono_last + 5_000);
        assert!(json.contains("\"state\":\"producer_detected\""), "{json}");
        assert!(json.contains("\"last_sample_age_ms\":5000"), "{json}");

        // Sin sello monotónico (solo civil): edad
        // indeterminada y jamás reciente, aunque la hora
        // civil parezca de ahora mismo (fail-closed).
        let civil_only = ObiCounters {
            accepted: 1,
            out_of_scope: 0,
            last_accepted_unix_ms: Some(base_civil),
            last_accepted_monotonic_ms: None,
        };
        assert_eq!(last_sample_age_ms(&civil_only, mono_last), None);
        let json = status_json_at(&cfg, &civil_only, mono_last);
        assert!(json.contains("\"producer_detected\":false"), "{json}");
        assert!(json.contains("\"last_sample_age_ms\":null"), "{json}");
        assert!(
            json.contains("\"state\":\"producer_historical_availability_unknown\""),
            "{json}"
        );
    }

    #[test]
    fn producer_source_distinguishes_declared_observed_indeterminate() {
        // BEG-100 (AC2): la identidad del productor declara
        // su base; lo declarado nunca se presenta observado.
        let mono = 5_000_000u64;
        let with_label = ObiConfig::new(Some("svc-a".to_string()), Some("ext".to_string())).unwrap();
        let service_only = ObiConfig::new(Some("svc-a".to_string()), None).unwrap();
        let bare = ObiConfig::default();
        let none = ObiCounters::default();
        let observed = ObiCounters {
            accepted: 1,
            out_of_scope: 0,
            last_accepted_unix_ms: Some(1_700_000_000_000),
            last_accepted_monotonic_ms: Some(mono),
        };

        // Declarado: etiqueta del operador, cero evidencia.
        let json = summary_json_at(&with_label, &none, mono);
        assert!(json.contains("\"producer_source\":\"declared\""), "{json}");
        assert!(json.contains("\"producer_observed\":false"), "{json}");
        assert!(json.contains("\"producer_label\":\"ext\""), "{json}");
        assert!(json.contains("\"origin_verified\":false"), "{json}");

        // Indeterminado: servicio sin etiqueta y sin muestra.
        let json = summary_json_at(&service_only, &none, mono);
        assert!(json.contains("\"producer_source\":\"indeterminate\""), "{json}");
        assert!(json.contains("\"producer_label\":null"), "{json}");
        assert!(json.contains("\"producer_observed\":false"), "{json}");

        // Indeterminado: sin declarar nada.
        let json = status_json_at(&bare, &none, mono);
        assert!(json.contains("\"producer_source\":\"indeterminate\""), "{json}");
        assert!(json.contains("\"producer_observed\":false"), "{json}");

        // Observado: la evidencia manda, con o sin etiqueta.
        for cfg in [&with_label, &service_only] {
            let json = summary_json_at(cfg, &observed, mono);
            assert!(json.contains("\"producer_source\":\"observed\""), "{json}");
            assert!(json.contains("\"producer_observed\":true"), "{json}");
            assert!(json.contains("\"origin_verified\":true"), "{json}");
        }

        // Observado pero caducado: la base sigue observada y
        // la vigencia degrada visible (no vigente fingida).
        let stale_now = mono + PRODUCER_FRESHNESS_WINDOW_MS + 1;
        let json = summary_json_at(&with_label, &observed, stale_now);
        assert!(json.contains("\"producer_source\":\"observed\""), "{json}");
        assert!(json.contains("\"producer_detected\":false"), "{json}");
        assert!(
            json.contains("\"availability\":\"unknown_stale_sample\""),
            "{json}"
        );
        assert_eq!(
            producer_source_of(&with_label, &observed),
            ProducerSource::Observed
        );
        assert_eq!(
            producer_source_of(&with_label, &none),
            ProducerSource::Declared
        );
        assert_eq!(
            producer_source_of(&bare, &none),
            ProducerSource::Indeterminate
        );
    }

    #[test]
    fn ontology_classifies_fields_without_promoting_inference() {
        // BEG-107: cada campo sale con su nivel; lo deducido
        // nunca se presenta observado y lo declarado queda
        // ausente declarado.
        let mono = 5_000_000u64;
        let cfg = ObiConfig::new(Some("svc-a".to_string()), Some("ext".to_string())).unwrap();
        let observed = ObiCounters {
            accepted: 2,
            out_of_scope: 1,
            last_accepted_unix_ms: Some(1_700_000_000_000),
            last_accepted_monotonic_ms: Some(mono),
        };
        let json = ontology_json_at(&cfg, &observed, mono);
        // BEG-113: sobre con esquema propio del protocolo, sin
        // literal de tarea del backlog en el payload.
        assert!(
            json.contains("\"schema\":\"begira-observation\",\"schema_version\":1"),
            "{json}"
        );
        assert!(!json.contains("\"task\":\"BEG-107\""), "{json}");
        assert!(json.contains("\"adapter\":\"obi\""), "{json}");
        assert!(
            json.contains("\"name\":\"accepted_obi_spans\",\"level\":\"observed\""),
            "{json}"
        );
        assert!(
            json.contains("\"name\":\"origin_verified\",\"level\":\"verified\""),
            "{json}"
        );
        assert!(
            json.contains("\"name\":\"producer_source\",\"level\":\"verified\""),
            "{json}"
        );
        for name in ["availability", "state", "producer_detected", "last_sample_age_ms"] {
            let needle = format!("\"name\":\"{name}\",\"level\":\"deduced\"");
            assert!(json.contains(&needle), "{json}");
        }
        for name in ["target_service", "producer_label"] {
            let needle = format!("\"name\":\"{name}\",\"level\":\"absent\"");
            assert!(json.contains(&needle), "{json}");
        }
        // La superficie existente lleva la clasificación aditiva.
        let status = status_json_at(&cfg, &observed, mono);
        assert!(status.contains("\"ontology\":{"), "{status}");
        assert!(
            status.contains("\"ontology\":{\"schema\":\"begira-observation\""),
            "{status}"
        );
        assert!(
            status.contains("\"name\":\"producer_detected\",\"level\":\"deduced\""),
            "{status}"
        );
        let summary = summary_json_at(&cfg, &observed, mono);
        assert!(summary.contains("\"ontology\":{"), "{summary}");

        // Declarado sin evidencia: la base del productor es una
        // derivación por regla, jamás observada ni comprobada.
        let declared = ontology_json_at(&cfg, &ObiCounters::default(), mono);
        assert!(
            declared.contains("\"name\":\"producer_source\",\"level\":\"deduced\""),
            "{declared}"
        );
        assert!(
            !declared.contains("\"name\":\"producer_source\",\"level\":\"observed\""),
            "{declared}"
        );
        assert!(
            declared.contains("\"name\":\"origin_verified\",\"level\":\"verified\""),
            "{declared}"
        );
    }
}
