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
//! - **Procedencia cerrada por tramo**: el atributo
//!   `begira.source` con valores cerrados `obi`/`sdk` viaja por la
//!   ingesta de BEG-029 y se conserva solo como enum saneado
//!   (`obi`/`sdk`/`unknown`); cualquier otro valor se descarta
//!   contado y el tramo queda `unknown` (las cargas BEG-029 sin
//!   el atributo siguen siendo `unknown`, compatibles). Un
//!   productor OBI real sin el atributo quedaría `unknown`: el
//!   contrato de este adaptador exige que el productor (o su
//!   reenviador autorizado) marque `begira.source=obi`.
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
//!    `producer_detected` tras la primera entrega en ámbito, y
//!    `GET /v1/traces/explain?trace_id=...` muestra la
//!    procedencia `obi` reconciliada con los tramos SDK.
//! La prueba de integración (`tests/obi_traces.rs`) demuestra el
//! adaptador contra un productor *stub* fiel al contrato
//! OTLP/JSON de BEG-029 y un servicio HTTP propio sin SDK sobre
//! loopback; la prueba con un productor OBI real queda pendiente
//! en el entorno que lo tenga, siguiendo el procedimiento de
//! arriba.

use crate::evidence::json_string;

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

/// Contadores globales del adaptador (solo cantidades).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObiCounters {
    /// Mediciones OBI en ámbito efectivamente almacenadas.
    pub accepted: u64,
    /// Mediciones OBI omitidas por ámbito (antes de almacenar).
    pub out_of_scope: u64,
}

/// Estado cerrado del adaptador para una sesión.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObiState {
    /// Sin servicio objetivo declarado.
    NotConfigured,
    /// Declarado, pero aún sin ninguna entrega OBI en ámbito.
    ConfiguredNoProducerDetected,
    /// Al menos una entrega OBI en ámbito observada por el
    /// endpoint autorizado: el productor separado existe.
    ProducerDetected,
}

impl ObiState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ObiState::NotConfigured => "not_configured",
            ObiState::ConfiguredNoProducerDetected => "configured_no_producer_detected",
            ObiState::ProducerDetected => "producer_detected",
        }
    }
}

fn state_of(config: &ObiConfig, counters: &ObiCounters) -> ObiState {
    if !config.is_configured() {
        ObiState::NotConfigured
    } else if counters.accepted > 0 {
        ObiState::ProducerDetected
    } else {
        ObiState::ConfiguredNoProducerDetected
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
            "Productor OBI separado detectado: ha entregado mediciones en ámbito para el servicio objetivo por el endpoint autorizado. La procedencia OBI se distingue de la SDK y el solapamiento entre ambas se reconcilia sin duplicar la duración."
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

/// Resumen compacto para incrustar en el listado de trazas.
pub fn summary_json(config: &ObiConfig, counters: &ObiCounters) -> String {
    let state = state_of(config, counters);
    format!(
        "{{\"configured\":{},\"target_service\":{},\"producer_label\":{},\"producer_detected\":{},\"state\":{},\"accepted_obi_spans\":{},\"omitted_out_of_scope_spans\":{}}}",
        config.is_configured(),
        target_json(config),
        label_json(config),
        state == ObiState::ProducerDetected,
        json_string(state.as_str()),
        counters.accepted,
        counters.out_of_scope,
    )
}

/// Estado completo (`GET /v1/obi/status`, `begira obi-status`).
/// Siempre 200: la ausencia de productor o de permiso se explica
/// aquí sin bloquear ninguna otra ruta de la sesión.
pub fn status_json(config: &ObiConfig, counters: &ObiCounters) -> String {
    let state = state_of(config, counters);
    format!(
        "{{\"task\":\"BEG-030\",\"configured\":{},\"target_service\":{},\"producer_label\":{},\"producer_detected\":{},\"state\":{},\"accepted_obi_spans\":{},\"omitted_out_of_scope_spans\":{},\"privileges\":\"ordinary\",\"installs_probes\":false,\"endpoint\":\"POST /v1/traces\",\"explanation\":{}}}",
        config.is_configured(),
        target_json(config),
        label_json(config),
        state == ObiState::ProducerDetected,
        json_string(state.as_str()),
        counters.accepted,
        counters.out_of_scope,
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
        let json = status_json(&ObiConfig::default(), &counters);
        assert!(json.contains("\"state\":\"not_configured\""), "{json}");
        assert!(json.contains("\"producer_detected\":false"), "{json}");
        assert!(json.contains("\"privileges\":\"ordinary\""), "{json}");
        assert!(json.contains("\"installs_probes\":false"), "{json}");

        let cfg = ObiConfig::new(Some("svc-a".to_string()), Some("ext".to_string())).unwrap();
        let json = status_json(&cfg, &counters);
        assert!(
            json.contains("\"state\":\"configured_no_producer_detected\""),
            "{json}"
        );
        assert!(json.contains("socket 0600"), "{json}");

        let detected = ObiCounters {
            accepted: 2,
            out_of_scope: 1,
        };
        let json = status_json(&cfg, &detected);
        assert!(json.contains("\"state\":\"producer_detected\""), "{json}");
        assert!(json.contains("\"accepted_obi_spans\":2"), "{json}");
        assert!(json.contains("\"omitted_out_of_scope_spans\":1"), "{json}");
        let summary = summary_json(&cfg, &detected);
        assert!(
            summary.contains("\"target_service\":\"svc-a\""),
            "{summary}"
        );
    }
}
