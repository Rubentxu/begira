//! Presupuesto común de atención (BEG-144): un solo libro de
//! límites por clase de operación para que ningún módulo
//! cognitivo consuma en silencio ni compita sin cota con los
//! agentes de desarrollo ni con el entorno local.
//!
//! Contrato público — las cuatro clases ([`AttentionClass`],
//! vocabulario cerrado):
//! - `basica_continua`: observación básica continua — CPU de
//!   proceso, eventos, reglas deterministas (Reflex, BEG-126) y
//!   telemetría. **Jamás se deniega** por este presupuesto: su
//!   límite declarado es un techo informativo de registro, la
//!   admisión no lo consulta y su contador de denegaciones es
//!   siempre 0. Cuando lo neuronal, lo semántico o lo profundo
//!   está agotado, esta clase sigue operando (AC2).
//! - `percepcion_neuronal`: percepción especializada selectiva
//!   (OCR, OmniParser, Dexter; BEG-132/BEG-147). Cableada en
//!   [`crate::perception::PerceptionGate::with_attention`] con
//!   el coste declarado de la clase (`adapter.cost_units()`),
//!   igual para el doble etiquetado y para el modelo real.
//! - `decision_semantica`: decisión semántica agrupada (Jev y
//!   clasificadores sobre el sobre de BEG-127). Cableada en
//!   [`crate::decision::evaluate_with_attention`] y en
//!   [`crate::decision::evaluate_bounded_with_attention`]
//!   (BEG-140): el llamante declara el coste estimado del lote
//!   antes de llamar; si no cabe, no hay llamada al proveedor.
//! - `razonamiento_profundo`: agentes ACP excepcionales
//!   (BEG-023). Clase declarada con el límite más pequeño; aún
//!   no hay un seam cableado que la cobre en la sesión del
//!   supervisor: quien lance un agente deberá cobrar
//!   [`AttentionBudget::try_charge`] con su clase antes de
//!   abrir la sesión. Hasta entonces su consumo registrado es
//!   0 honesto, nunca fingido.
//!
//! Límites ([`AttentionLimits`]): los declara la configuración
//! del llamante con valores por defecto acotados y declarados
//! — básica 1_000_000 unidades informativas, neuronal 64 (el
//! mismo orden que el presupuesto GPU/CPU compartido de
//! BEG-132), semántica 64, profunda 4 (excepcional por
//! definición) —. Ninguna clase costosa tiene admisión
//! ilimitada por omisión: sin presupuesto cableado rige el
//! límite propio del seam (p. ej. el `SharedBudget` finito de
//! percepción), nunca «sin cota». Un límite 0 declarado por el
//! llamante es válido y significa «denegar toda operación
//! costosa de esa clase» ([`AttentionLimits::zero_costly`]).
//!
//! Semántica de cobro: [`AttentionBudget::try_charge`] cobra
//! **antes** de ejecutar la operación y devuelve
//! [`AttentionDenied`] cerrado (`presupuesto_atencion_agotado`
//! con clase, coste pedido, usado y límite) cuando la clase
//! costosa no cabe: el llamante degrada de forma declarada
//! (ausente declarado, error cerrado o `NOT_RUN` con motivo)
//! y jamás llama al proveedor en silencio. Un coste declarado
//! 0 se admite sin consumir (operación declarada gratuita); el
//! coste lo declara siempre quien llama — este módulo no
//! estima costes de terceros —. La aritmética satura en
//! `u64::MAX`: ningún contador desborda ni envuelve a cero.
//!
//! Libro por sesión: un [`AttentionBudget`] es el libro de una
//! sesión (un proceso); [`AttentionBudget::snapshot`] lo
//! congela por clase (usado, límite, restante, admitidas y
//! denegadas) para reflejarlo en la salud de BEG-122
//! (`health.rs`, campo `attention`) y en el informe `seam_measure`
//! de BEG-143 (campo `atencion`), junto a revision y entorno.
//! El libro es interior con `Mutex` (compartible en `Arc` entre
//! el hilo llamante y el trabajador de BEG-140); solo guarda
//! contadores: retiene cero payloads, cero textos y cero
//! marcas de tiempo. Sin E/S, sin reloj y sin red.
//!
//! Fuera de alcance declarado: `decision_compare.rs` (BEG-151
//! lo tocará después) y los presupuestos de la pirámide de
//! pruebas (BEG-118), que son costes de verificación, no de
//! operación cognitiva. Este módulo tampoco fija límites
//! desde medidas de otra máquina: los defectos son cotas de
//! política declaradas; las paredes medidas por seam viven en
//! BEG-143 con su atribución a revisión y entorno.

#![allow(dead_code)]

use std::sync::Mutex;

use crate::evidence::json_string;

/// Esquema propio de la foto del presupuesto. Sin literal de
/// tarea en el payload, como el sobre de observación (BEG-113).
pub const ATTENTION_SCHEMA: &str = "begira-attention-budget";
/// Versión del esquema emitido aquí.
pub const ATTENTION_SCHEMA_VERSION: u32 = 1;

/// Motivo cerrado de denegación por presupuesto agotado. Es el
/// único motivo de [`AttentionDenied`]: la degradación es
/// declarada con este literal, nunca un silencio.
pub const DENIED_REASON: &str = "presupuesto_atencion_agotado";

/// Límite por defecto de la clase básica: techo informativo de
/// registro (la admisión básica jamás consulta el límite).
pub const DEFAULT_BASICA_LIMIT_UNITS: u64 = 1_000_000;
/// Límite por defecto neuronal: orden del presupuesto
/// GPU/CPU compartido de BEG-132 (`DEFAULT_MAX_GPU_UNITS`).
pub const DEFAULT_NEUROAL_LIMIT_UNITS: u64 = 64;
/// Límite por defecto semántico: unidades cobradas por lote
/// según la estimación declarada del llamante.
pub const DEFAULT_SEMANTICA_LIMIT_UNITS: u64 = 64;
/// Límite por defecto profundo: excepcional por definición;
/// cada sesión/agente ACP cobra su coste declarado aquí.
pub const DEFAULT_PROFUNDA_LIMIT_UNITS: u64 = 4;

/// Clase de operación del presupuesto común: vocabulario
/// cerrado de la tarea, una variante por clase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttentionClass {
    /// Observación básica continua: CPU, eventos, reglas
    /// deterministas y telemetría. Nunca se deniega.
    BasicaContinua,
    /// Percepción neuronal selectiva: OCR, OmniParser, Dexter.
    PercepcionNeuronal,
    /// Decisión semántica agrupada: Jev y clasificadores.
    DecisionSemantica,
    /// Razonamiento profundo excepcional: agentes ACP.
    RazonamientoProfundo,
}

impl AttentionClass {
    pub fn as_str(self) -> &'static str {
        match self {
            AttentionClass::BasicaContinua => "basica_continua",
            AttentionClass::PercepcionNeuronal => "percepcion_neuronal",
            AttentionClass::DecisionSemantica => "decision_semantica",
            AttentionClass::RazonamientoProfundo => "razonamiento_profundo",
        }
    }

    /// Clave corta de la clase en la foto JSON.
    pub fn key(self) -> &'static str {
        match self {
            AttentionClass::BasicaContinua => "basica",
            AttentionClass::PercepcionNeuronal => "neuronal",
            AttentionClass::DecisionSemantica => "semantica",
            AttentionClass::RazonamientoProfundo => "profunda",
        }
    }

    /// Las clases costosas se deniegan al agotar su límite;
    /// la básica jamás (única clase con `costly == false`).
    pub fn is_costly(self) -> bool {
        !matches!(self, AttentionClass::BasicaContinua)
    }

    pub const ALL: [AttentionClass; 4] = [
        AttentionClass::BasicaContinua,
        AttentionClass::PercepcionNeuronal,
        AttentionClass::DecisionSemantica,
        AttentionClass::RazonamientoProfundo,
    ];

    fn idx(self) -> usize {
        match self {
            AttentionClass::BasicaContinua => 0,
            AttentionClass::PercepcionNeuronal => 1,
            AttentionClass::DecisionSemantica => 2,
            AttentionClass::RazonamientoProfundo => 3,
        }
    }
}

/// Límites declarados por clase, en unidades de coste
/// declaradas por quien llama. El límite básico es
/// informativo (nunca deniega); los costosos son techos
/// reales de admisión. Un 0 costoso es válido: deniega todo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttentionLimits {
    pub basica_continua_units: u64,
    pub neuronal_units: u64,
    pub semantica_units: u64,
    pub profunda_units: u64,
}

impl AttentionLimits {
    /// Límites por defecto acotados y declarados (ver cabecera).
    pub fn with_defaults() -> Self {
        AttentionLimits {
            basica_continua_units: DEFAULT_BASICA_LIMIT_UNITS,
            neuronal_units: DEFAULT_NEUROAL_LIMIT_UNITS,
            semantica_units: DEFAULT_SEMANTICA_LIMIT_UNITS,
            profunda_units: DEFAULT_PROFUNDA_LIMIT_UNITS,
        }
    }

    /// Límites declarados por el llamante para las clases
    /// costosas; la básica conserva su techo informativo por
    /// defecto (nunca deniega, así que el valor no admite).
    pub fn new(neuronal_units: u64, semantica_units: u64, profunda_units: u64) -> Self {
        AttentionLimits {
            basica_continua_units: DEFAULT_BASICA_LIMIT_UNITS,
            neuronal_units,
            semantica_units,
            profunda_units,
        }
    }

    /// Toda clase costosa en cero: lo costoso se deniega
    /// declarado y lo básico/determinista sigue pasando.
    pub fn zero_costly() -> Self {
        AttentionLimits::new(0, 0, 0)
    }

    /// Techo declarado de una clase.
    pub fn limit(self, class: AttentionClass) -> u64 {
        match class {
            AttentionClass::BasicaContinua => self.basica_continua_units,
            AttentionClass::PercepcionNeuronal => self.neuronal_units,
            AttentionClass::DecisionSemantica => self.semantica_units,
            AttentionClass::RazonamientoProfundo => self.profunda_units,
        }
    }
}

/// Admisión concedida: clase y coste ya cobrado en el libro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttentionAdmission {
    pub class: AttentionClass,
    pub cost_units: u64,
}

/// Denegación declarada: la operación costosa no se ejecutó.
/// Lleva lo pedido, lo usado y el límite para que la
/// degradación sea auditable sin re-drivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttentionDenied {
    pub class: AttentionClass,
    pub cost_units: u64,
    pub used_units: u64,
    pub limit_units: u64,
}

impl AttentionDenied {
    /// Motivo cerrado de toda denegación de este presupuesto.
    pub fn reason(&self) -> &'static str {
        DENIED_REASON
    }

    fn to_json(&self) -> String {
        format!(
            "{{\"clase\":{},\"coste_pedido\":{},\"usado\":{},\"limite\":{},\"motivo\":{}}}",
            json_string(self.class.as_str()),
            self.cost_units,
            self.used_units,
            self.limit_units,
            json_string(self.reason()),
        )
    }
}

/// Uso de una clase en una foto: consumido, techo, restante y
/// recuentos de admisiones y denegaciones de la sesión.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassUsage {
    pub class: AttentionClass,
    pub used_units: u64,
    pub limit_units: u64,
    pub admitted: u64,
    pub denied: u64,
}

impl ClassUsage {
    /// Hueco restante antes de denegar (saturado). En la clase
    /// básica es informativo: el resto nunca deniega.
    pub fn remaining_units(self) -> u64 {
        self.limit_units.saturating_sub(self.used_units)
    }

    /// Clase costosa sin hueco: la próxima admisión con
    /// coste ≥ 1 se deniega declarada.
    pub fn exhausted(self) -> bool {
        self.class.is_costly() && self.remaining_units() == 0
    }

    fn to_json(&self) -> String {
        format!(
            "{{\"clase\":{},\"usado\":{},\"limite\":{},\"restante\":{},\"admitidas\":{},\"denegadas\":{},\"nunca_denegada\":{}}}",
            json_string(self.class.as_str()),
            self.used_units,
            self.limit_units,
            self.remaining_units(),
            self.admitted,
            self.denied,
            !self.class.is_costly(),
        )
    }
}

/// Foto de la sesión completa, por clase. Es lo que salud
/// (BEG-122) y el informe por seam (BEG-143) reflejan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttentionSnapshot {
    pub basica: ClassUsage,
    pub neuronal: ClassUsage,
    pub semantica: ClassUsage,
    pub profunda: ClassUsage,
}

impl AttentionSnapshot {
    /// Uso de una clase en esta foto.
    pub fn usage(self, class: AttentionClass) -> ClassUsage {
        match class {
            AttentionClass::BasicaContinua => self.basica,
            AttentionClass::PercepcionNeuronal => self.neuronal,
            AttentionClass::DecisionSemantica => self.semantica,
            AttentionClass::RazonamientoProfundo => self.profunda,
        }
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"basica\":{},\"neuronal\":{},\"semantica\":{},\"profunda\":{}}}",
            json_string(ATTENTION_SCHEMA),
            ATTENTION_SCHEMA_VERSION,
            self.basica.to_json(),
            self.neuronal.to_json(),
            self.semantica.to_json(),
            self.profunda.to_json(),
        )
    }
}

/// Entrada del libro de una clase: solo contadores.
#[derive(Clone, Copy, Debug, Default)]
struct LedgerEntry {
    used: u64,
    admitted: u64,
    denied: u64,
}

/// Libro de presupuesto de una sesión: límites declarados y
/// consumo por clase. Interior `Mutex` para compartirlo en
/// `Arc` con productores en otros hilos (p. ej. el trabajador
/// de `evaluate_bounded`); sin E/S ni retención de payloads.
#[derive(Debug)]
pub struct AttentionBudget {
    limits: AttentionLimits,
    ledger: Mutex<[LedgerEntry; 4]>,
}

impl AttentionBudget {
    /// Libro nuevo con los límites declarados dados.
    pub fn new(limits: AttentionLimits) -> Self {
        AttentionBudget {
            limits,
            ledger: Mutex::new([LedgerEntry::default(); 4]),
        }
    }

    /// Libro con los límites por defecto acotados.
    pub fn with_defaults() -> Self {
        AttentionBudget::new(AttentionLimits::with_defaults())
    }

    /// Límites declarados de este libro.
    pub fn limits(&self) -> AttentionLimits {
        self.limits
    }

    /// Cobra `cost_units` de `class` **antes** de ejecutar la
    /// operación. La básica siempre admite (registra y jamás
    /// deniega); una clase costosa admite solo si el coste
    /// cabe en su techo restante y, si no, deniega declarado
    /// sin cobrar nada. Coste 0 declarado: admite sin consumir.
    pub fn try_charge(
        &self,
        class: AttentionClass,
        cost_units: u64,
    ) -> Result<AttentionAdmission, AttentionDenied> {
        let limit = self.limits.limit(class);
        let mut ledger = self
            .ledger
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = &mut ledger[class.idx()];
        let fits = !class.is_costly()
            || entry.used.saturating_add(cost_units) <= limit;
        if fits {
            entry.used = entry.used.saturating_add(cost_units);
            entry.admitted = entry.admitted.saturating_add(1);
            Ok(AttentionAdmission { class, cost_units })
        } else {
            entry.denied = entry.denied.saturating_add(1);
            Err(AttentionDenied {
                class,
                cost_units,
                used_units: entry.used,
                limit_units: limit,
            })
        }
    }

    /// Foto de la sesión: uso por clase con su techo declarado.
    pub fn snapshot(&self) -> AttentionSnapshot {
        let ledger = self
            .ledger
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let usage = |class: AttentionClass| ClassUsage {
            class,
            used_units: ledger[class.idx()].used,
            limit_units: self.limits.limit(class),
            admitted: ledger[class.idx()].admitted,
            denied: ledger[class.idx()].denied,
        };
        AttentionSnapshot {
            basica: usage(AttentionClass::BasicaContinua),
            neuronal: usage(AttentionClass::PercepcionNeuronal),
            semantica: usage(AttentionClass::DecisionSemantica),
            profunda: usage(AttentionClass::RazonamientoProfundo),
        }
    }

    pub fn to_json(&self) -> String {
        self.snapshot().to_json()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflex::{builtin_rules, Engine, ReflexEvent, Value};
    use crate::situation::{SourceId, SubjectKey};
    use std::collections::BTreeMap;

    /// AC1 (defectos): ninguna clase costosa nace ilimitada;
    /// los defectos son los declarados en la cabecera.
    #[test]
    fn defectos_costosos_son_finitos_y_declarados() {
        let limits = AttentionLimits::with_defaults();
        assert_eq!(limits.limit(AttentionClass::PercepcionNeuronal), 64);
        assert_eq!(limits.limit(AttentionClass::DecisionSemantica), 64);
        assert_eq!(limits.limit(AttentionClass::RazonamientoProfundo), 4);
        assert_eq!(
            limits.limit(AttentionClass::BasicaContinua),
            DEFAULT_BASICA_LIMIT_UNITS
        );
        for class in AttentionClass::ALL {
            if class.is_costly() {
                assert!(limits.limit(class) > 0, "defecto finito: {class:?}");
            }
        }
        assert_eq!(AttentionLimits::zero_costly().neuronal_units, 0);
        assert_eq!(AttentionLimits::zero_costly().semantica_units, 0);
        assert_eq!(AttentionLimits::zero_costly().profunda_units, 0);
    }

    /// AC1 (agotamiento exacto): cabe hasta el límite; la
    /// siguiente operación costosa se deniega declarada, sin
    /// cobrar, con clase/coste/usado/límite auditables.
    #[test]
    fn cobro_hasta_el_limite_y_denegacion_declarada() {
        let budget = AttentionBudget::new(AttentionLimits::new(9, 64, 4));
        assert!(budget
            .try_charge(AttentionClass::PercepcionNeuronal, 9)
            .is_ok());
        let denied = budget
            .try_charge(AttentionClass::PercepcionNeuronal, 1)
            .expect_err("sin hueco neuronal: denegado");
        assert_eq!(denied.class, AttentionClass::PercepcionNeuronal);
        assert_eq!(denied.cost_units, 1);
        assert_eq!(denied.used_units, 9);
        assert_eq!(denied.limit_units, 9);
        assert_eq!(denied.reason(), "presupuesto_atencion_agotado");
        assert!(denied.to_json().contains("\"motivo\":\"presupuesto_atencion_agotado\""));
        let snap = budget.snapshot();
        let neuronal = snap.usage(AttentionClass::PercepcionNeuronal);
        assert_eq!(neuronal.used_units, 9, "denegar no cobra");
        assert_eq!(neuronal.admitted, 1);
        assert_eq!(neuronal.denied, 1);
        assert!(neuronal.exhausted());
        assert_eq!(neuronal.remaining_units(), 0);
        // Un coste mayor que todo el techo se deniega en fresco.
        let fresh = AttentionBudget::new(AttentionLimits::new(4, 64, 4));
        assert!(fresh
            .try_charge(AttentionClass::PercepcionNeuronal, 5)
            .is_err());
    }

    /// Prueba explícita de agotamiento (AC1+AC2): con lo
    /// costoso a cero, neuronal/semántico/profundo se deniegan
    /// declarados y lo básico admite y registra sin denegar
    /// jamás, incluso muy por encima de su techo informativo.
    #[test]
    fn cero_costoso_deniega_lo_costoso_y_lo_basico_sigue() {
        let budget = AttentionBudget::new(AttentionLimits::zero_costly());
        for class in [
            AttentionClass::PercepcionNeuronal,
            AttentionClass::DecisionSemantica,
            AttentionClass::RazonamientoProfundo,
        ] {
            let denied = budget
                .try_charge(class, 1)
                .expect_err("coste ≥ 1 con techo 0: denegado");
            assert_eq!(denied.limit_units, 0);
            assert_eq!(denied.reason(), DENIED_REASON);
        }
        for _ in 0..3 {
            assert!(budget
                .try_charge(AttentionClass::BasicaContinua, 500_000)
                .is_ok());
        }
        let snap = budget.snapshot();
        let basica = snap.usage(AttentionClass::BasicaContinua);
        assert_eq!(basica.used_units, 1_500_000);
        assert_eq!(basica.admitted, 3);
        assert_eq!(basica.denied, 0, "la básica jamás se deniega");
        assert!(!basica.exhausted());
        for class in AttentionClass::ALL {
            if class.is_costly() {
                assert_eq!(snap.usage(class).denied, 1, "denegación registrada: {class:?}");
                assert_eq!(snap.usage(class).used_units, 0);
            }
        }
        let json = snap.to_json();
        assert!(json.contains("\"schema\":\"begira-attention-budget\""), "{json}");
        assert!(json.contains("\"nunca_denegada\":true"), "{json}");
        assert!(json.contains("\"denegadas\":1"), "{json}");
    }

    /// Coste 0 declarado: admite sin consumir en cualquier
    /// clase (así lo documenta la cabecera); no es una vía de
    /// consumo — quien declara 0 declara la operación gratuita.
    #[test]
    fn coste_cero_declarado_admite_sin_consumir() {
        let budget = AttentionBudget::new(AttentionLimits::zero_costly());
        assert!(budget
            .try_charge(AttentionClass::DecisionSemantica, 0)
            .is_ok());
        let semantica = budget.snapshot().usage(AttentionClass::DecisionSemantica);
        assert_eq!(semantica.used_units, 0);
        assert_eq!(semantica.admitted, 1);
        assert_eq!(semantica.denied, 0);
    }

    /// AC2 (determinista real): con todo lo costoso a cero, el
    /// motor Reflex de reglas deterministas sigue emitiendo
    /// candidatos; cada hecho cobra la clase básica, que
    /// admite siempre.
    #[test]
    fn reglas_deterministas_siguen_con_presupuesto_costoso_a_cero() {
        let budget = AttentionBudget::new(AttentionLimits::zero_costly());
        let mut engine = Engine::new(builtin_rules()).expect("reglas incorporadas validas");
        engine.declare_source(SourceId::new("fixture-feed").expect("fuente fija valida"));
        let subject = SubjectKey {
            app_name: "begira-fixture".to_string(),
            window_id: "win-1".to_string(),
            pid: 4242,
            generation: 1,
        };
        let event = |seq: u64, at_ms: u64, kind: &str, fields: &[(&str, Value)]| ReflexEvent {
            source: SourceId::new("fixture-feed").expect("fuente fija valida"),
            seq,
            at_ms,
            kind: kind.to_string(),
            subject: subject.clone(),
            fields: fields
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect::<BTreeMap<_, _>>(),
        };
        let charge = |budget: &AttentionBudget| {
            budget
                .try_charge(AttentionClass::BasicaContinua, 1)
                .expect("la clase basica nunca deniega");
        };
        charge(&budget);
        engine
            .on_event(event(1, 1_000, "operation.started", &[("operation", Value::Str("op-1".to_string()))]))
            .expect("evento aplicado");
        charge(&budget);
        engine
            .on_event(event(2, 1_200, "operation.error", &[
                ("operation", Value::Str("op-1".to_string())),
                ("surfaced", Value::Bool(false)),
            ]))
            .expect("evento aplicado");
        charge(&budget);
        let candidatos = engine.advance_to(4_500).expect("avance aplicado");
        assert!(!candidatos.is_empty(), "error oculto deducido sin presupuesto costoso");
        let snap = budget.snapshot();
        assert_eq!(snap.usage(AttentionClass::BasicaContinua).used_units, 3);
        assert_eq!(snap.usage(AttentionClass::BasicaContinua).denied, 0);
        assert_eq!(snap.usage(AttentionClass::PercepcionNeuronal).denied, 0);
    }

    /// La foto refleja los límites declarados del llamante y
    /// el consumo de la sesión, clase a clase (AC3 insumo).
    #[test]
    fn foto_declara_limites_del_llamante_y_consumo() {
        let budget = AttentionBudget::new(AttentionLimits::new(128, 32, 2));
        budget
            .try_charge(AttentionClass::RazonamientoProfundo, 1)
            .expect("primera sesion profunda cabe");
        budget
            .try_charge(AttentionClass::RazonamientoProfundo, 1)
            .expect("segunda sesion profunda cabe");
        assert!(budget
            .try_charge(AttentionClass::RazonamientoProfundo, 1)
            .is_err());
        let snap = budget.snapshot();
        assert_eq!(snap.profunda.limit_units, 2);
        assert_eq!(snap.profunda.used_units, 2);
        assert_eq!(snap.profunda.denied, 1);
        assert_eq!(snap.neuronal.limit_units, 128);
        assert_eq!(snap.semantica.limit_units, 32);
        let json = snap.to_json();
        assert!(json.contains("\"clase\":\"razonamiento_profundo\""), "{json}");
        assert!(json.contains("\"limite\":2"), "{json}");
    }
}

