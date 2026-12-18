//! Situación incremental con procedencia (BEG-121): proyectar
//! entidades y relaciones tipadas con revisión, vigencia y
//! cobertura, sin base de grafos externa y sin segunda ontología.
//!
//! Este módulo es un estado pequeño **sobre** [`crate::ontology`]:
//! cada proyección lleva nivel (`observed`/`deduced`/`verified`)
//! y [`BasisRef`] registrada, validados en la ingesta reusando
//! `Classified::validate` de ontology (la misma frontera BEG-112;
//! aquí un evento inválido se rechaza declarado y nunca entra,
//! en vez de degradarse en exportación). La validación de
//! artefactos de hallazgos sigue siendo la de BEG-108 en
//! `findings.rs` (veredicto separado, artefacto intacto): la
//! situación no la duplica ni la sustituye; consume eventos ya
//! clasificados y no re-decide procedencia de artefactos.
//! Tampoco duplica la correlación de `correlation.rs`: aquel
//! módulo distingue trabajo aceptado de confirmado por
//! `(instancia, operación)`; este mantiene la situación vigente
//! de entidades por identidad observada.
//!
//! Identidad y revisiones: el sujeto de un evento es una
//! [`ObservedIdentity`] de BEG-120; solo discriminan aplicación,
//! ventana, PID y generación (`uid`/`cwd`/`exe` son atributos
//! declarados, no ejes: un `cwd` nuevo no parte la identidad).
//! Sin alguno de esos campos conocidos el evento se rechaza
//! `identidad_no_verificable:<campo>` en el mismo orden que
//! `ObservedIdentity::relation` — nunca se fusiona por parecido
//! parcial. Por identidad las revisiones son monótonas:
//! solo una revisión mayor reemplaza; la igual con el mismo
//! contenido es duplicado, la igual con otro contenido es
//! conflicto declarado, y la menor es tardía: ninguna de las
//! tres toca la proyección vigente. Por fuente, `seq` debe
//! crecer estrictamente en los eventos aplicados: un `seq`
//! repetido o regresado es duplicado/rejugado.
//!
//! Vigencia: el almacén lleva una versión monótona propia
//! (`revisión`, un contador que solo avanza con cambios
//! aceptados, nunca con rechazos). Cada vista vigente guarda
//! `valid_from_revision` (la versión en que entró) y el
//! snapshot es «a fecha de» su `revisión`. Una vista solo es
//! vigente mientras aparece en el snapshot: al ser retirada
//! por pérdida de cobertura, el cambio de delta la nombra con
//! su `valid_until_revision`.
//!
//! Cobertura: las fuentes se declaran antes de alimentar
//! (`declare_source`); el snapshot declara por fuente si
//! alimenta (`feeding`, con su último `seq` aplicado) o falta
//! (`missing`, nunca alimentó o se declaró su pérdida). Un
//! evento de fuente no declarada o declarada ausente se
//! rechaza. Al declararse la pérdida de una fuente se retiran
//! las entidades y relaciones afirmadas solo por ella y las
//! relaciones cuyos extremos dejan de estar vigentes: la
//! pérdida no fabrica relaciones ni deja colgantes, y el
//! regreso de la fuente no resucita nada sin un evento nuevo
//! de revisión mayor que lo reafirme.
//!
//! Relaciones: ambos extremos deben estar vigentes al ingerir
//! (`endpoint_no_vigente` en caso contrario): no se proyecta
//! una relación hacia una entidad que la situación no tiene.
//!
//! Snapshot y delta: `snapshot()` proyecta el estado a la
//! `revisión` actual; `delta(desde)` lista los cambios con
//! `revisión > desde` retenidos en la ventana acotada.
//! [`apply_delta`] es pura sobre un snapshot y reproduce el
//! snapshot posterior exactamente (mismas entidades,
//! relaciones, cobertura y contadores) si `desde` está dentro
//! de la ventana; fuera de ella `delta` declara
//! `historia_incompleta` con la revisión earliest retenida
//! y una revisión futura se declara `revision_futura`:
//! nunca se entrega un delta parcial en silencio.
//!
//! Memoria acotada: cotas `MAX_*` para fuentes, entidades,
//! relaciones y ventana de cambios. Lo que no cabe se
//! rechaza declarado (`capacidad_*`) y se cuenta; la ventana
//! de delta rota lo más antiguo contándolo en
//! `dropped_changes`. Sin disco y sin dependencias nuevas.

#![allow(dead_code)]

use std::collections::{HashMap, HashSet, VecDeque};

use crate::evidence::json_string;
use crate::ontology::{BasisRef, Classified, ObservationLevel};
use crate::process::ObservedIdentity;

/// Longitud máxima de un identificador (fuente, clase, entidad).
pub const MAX_ID_LEN: usize = 64;
/// Fuentes declaradas retenidas a la vez.
pub const MAX_SOURCES: usize = 64;
/// Entidades vigentes retenidas a la vez.
pub const MAX_ENTITIES: usize = 1024;
/// Relaciones vigentes retenidas a la vez.
pub const MAX_RELATIONS: usize = 1024;
/// Cambios retenidos para delta (ventana de resincronización).
pub const MAX_CHANGES: usize = 1024;

/// Esquema propio del sobre de proyección (snapshot/delta).
/// Sin literal de tarea en el payload, como exige el contrato
/// de observación para su sobre (ontology, BEG-113).
pub const SITUATION_SCHEMA: &str = "begira-situation";
/// Versión del esquema de proyección emitido aquí.
pub const SITUATION_SCHEMA_VERSION: u32 = 1;

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ID_LEN
        && value
            .chars()
            .all(|c| c >= ' ' && c != '\u{7f}' && c != '"' && c != '\\')
}

macro_rules! id_type {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: &str) -> Result<Self, &'static str> {
                if valid_id(value) {
                    Ok(Self(value.to_string()))
                } else {
                    Err("identificador_invalido")
                }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

id_type!(SourceId, "Fuente declarada que alimenta la situación.");
id_type!(EntityKind, "Clase tipada de una entidad.");
id_type!(
    EntityId,
    "Identificador de una entidad dentro de su clase e identidad."
);
id_type!(
    RelationKind,
    "Clase tipada de una relación entre entidades."
);

/// Clave de sujeto: los ejes discriminantes de BEG-120
/// (aplicación, ventana, PID, generación), todos conocidos.
/// `uid`/`cwd`/`exe`/`scope` no forman parte: son atributos.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubjectKey {
    pub app_name: String,
    pub window_id: String,
    pub pid: u32,
    pub generation: u64,
}

impl SubjectKey {
    /// Extrae la clave de una identidad observada decompleta:
    /// application → window → generation, el mismo orden que
    /// `ObservedIdentity::relation`; lo desconocido se declara
    /// con el campo, nunca se rellena.
    pub fn from_identity(identity: &ObservedIdentity) -> Result<Self, &'static str> {
        let app_name = identity
            .app_name
            .as_ref()
            .filter(|v| valid_id(v))
            .ok_or("app_name")?;
        let window_id = identity
            .window_id
            .as_ref()
            .filter(|v| valid_id(v))
            .ok_or("window_id")?;
        let generation = identity.generation().ok_or("generation")?;
        Ok(Self {
            app_name: app_name.clone(),
            window_id: window_id.clone(),
            pid: identity.process.pid,
            generation,
        })
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"app_name\":{},\"window_id\":{},\"pid\":{},\"generation\":{}}}",
            json_string(&self.app_name),
            json_string(&self.window_id),
            self.pid,
            self.generation
        )
    }
}

/// Referencia completa a una entidad proyectada.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityRef {
    pub subject: SubjectKey,
    pub kind: EntityKind,
    pub id: EntityId,
}

impl EntityRef {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"subject\":{},\"kind\":{},\"id\":{}}}",
            self.subject.to_json(),
            json_string(self.kind.as_str()),
            json_string(self.id.as_str())
        )
    }
}

/// Vista vigente de una entidad.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityView {
    pub entity: EntityRef,
    /// Revisión del sujeto que afirmó esta vista.
    pub revision: u64,
    pub level: ObservationLevel,
    pub basis: BasisRef,
    pub source: SourceId,
    /// Versión del almacén en que la vista entró vigente.
    pub valid_from_revision: u64,
}

impl EntityView {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"entity\":{},\"revision\":{},\"level\":{},\"basis_kind\":{},\"basis_id\":{},\"basis\":{},\"source\":{},\"valid_from_revision\":{}}}",
            self.entity.to_json(),
            self.revision,
            json_string(self.level.as_str()),
            json_string(self.basis.kind().as_str()),
            json_string(self.basis.id()),
            json_string(&self.basis.render()),
            json_string(self.source.as_str()),
            self.valid_from_revision
        )
    }
}

/// Vista vigente de una relación tipada entre dos entidades.
#[derive(Clone, Debug, PartialEq)]
pub struct RelationView {
    pub from: EntityRef,
    pub kind: RelationKind,
    pub to: EntityRef,
    pub revision: u64,
    pub level: ObservationLevel,
    pub basis: BasisRef,
    pub source: SourceId,
    pub valid_from_revision: u64,
}

impl RelationView {
    fn key(&self) -> (EntityRef, RelationKind, EntityRef) {
        (self.from.clone(), self.kind.clone(), self.to.clone())
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"from\":{},\"kind\":{},\"to\":{},\"revision\":{},\"level\":{},\"basis_kind\":{},\"basis_id\":{},\"basis\":{},\"source\":{},\"valid_from_revision\":{}}}",
            self.from.to_json(),
            json_string(self.kind.as_str()),
            self.to.to_json(),
            self.revision,
            json_string(self.level.as_str()),
            json_string(self.basis.kind().as_str()),
            json_string(self.basis.id()),
            json_string(&self.basis.render()),
            json_string(self.source.as_str()),
            self.valid_from_revision
        )
    }
}

/// Estado de cobertura de una fuente declarada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceStatus {
    /// Declarada y alimentando.
    Feeding,
    /// Declarada ausente: no alimento nunca o se declaro su
    /// pérdida. Lo afirmado solo por ella ya no es vigente.
    Missing,
}

impl SourceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceStatus::Feeding => "feeding",
            SourceStatus::Missing => "missing",
        }
    }
}

/// Cobertura declarada de una fuente en el snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceCoverage {
    pub source: SourceId,
    pub status: SourceStatus,
    /// Último `seq` aplicado; `None` si nunca aplico evento.
    pub last_seq: Option<u64>,
}

impl SourceCoverage {
    pub fn to_json(&self) -> String {
        let last = match self.last_seq {
            Some(seq) => seq.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{\"source\":{},\"status\":{},\"last_seq\":{}}}",
            json_string(self.source.as_str()),
            json_string(self.status.as_str()),
            last
        )
    }
}

/// Contadores declarados del almacén.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SituationCounters {
    pub applied: u64,
    pub duplicates: u64,
    pub stale_revisions: u64,
    pub conflicts: u64,
    pub rejected: u64,
    pub coverage_losses: u64,
    pub dropped_changes: u64,
}

impl SituationCounters {
    pub fn to_json(self) -> String {
        format!(
            "{{\"applied\":{},\"duplicates\":{},\"stale_revisions\":{},\"conflicts\":{},\"rejected\":{},\"coverage_losses\":{},\"dropped_changes\":{}}}",
            self.applied,
            self.duplicates,
            self.stale_revisions,
            self.conflicts,
            self.rejected,
            self.coverage_losses,
            self.dropped_changes
        )
    }
}

/// Evento incremental de una entidad.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityEvent {
    pub source: SourceId,
    pub seq: u64,
    pub subject: ObservedIdentity,
    pub kind: EntityKind,
    pub id: EntityId,
    pub revision: u64,
    pub level: ObservationLevel,
    pub basis: BasisRef,
}

/// Evento incremental de una relación. El sujeto de la revisión
/// monotona es el extremo `from`.
#[derive(Clone, Debug, PartialEq)]
pub struct RelationEvent {
    pub source: SourceId,
    pub seq: u64,
    pub from_subject: ObservedIdentity,
    pub from_kind: EntityKind,
    pub from_id: EntityId,
    pub kind: RelationKind,
    pub to_subject: ObservedIdentity,
    pub to_kind: EntityKind,
    pub to_id: EntityId,
    pub revision: u64,
    pub level: ObservationLevel,
    pub basis: BasisRef,
}

/// Evento aceptable por [`Situation::apply`].
#[derive(Clone, Debug, PartialEq)]
pub enum SituationEvent {
    Entity(EntityEvent),
    Relation(RelationEvent),
}

impl SituationEvent {
    fn source(&self) -> &SourceId {
        match self {
            SituationEvent::Entity(e) => &e.source,
            SituationEvent::Relation(e) => &e.source,
        }
    }

    fn seq(&self) -> u64 {
        match self {
            SituationEvent::Entity(e) => e.seq,
            SituationEvent::Relation(e) => e.seq,
        }
    }

    fn subject_identity(&self) -> &ObservedIdentity {
        match self {
            SituationEvent::Entity(e) => &e.subject,
            SituationEvent::Relation(e) => &e.from_subject,
        }
    }

    fn revision(&self) -> u64 {
        match self {
            SituationEvent::Entity(e) => e.revision,
            SituationEvent::Relation(e) => e.revision,
        }
    }

    fn level(&self) -> ObservationLevel {
        match self {
            SituationEvent::Entity(e) => e.level,
            SituationEvent::Relation(e) => e.level,
        }
    }

    fn basis(&self) -> &BasisRef {
        match self {
            SituationEvent::Entity(e) => &e.basis,
            SituationEvent::Relation(e) => &e.basis,
        }
    }

    fn fingerprint(&self) -> u64 {
        fnv1a(&self.canonical())
    }

    fn canonical(&self) -> String {
        match self {
            SituationEvent::Entity(e) => format!(
                "entity|{}|{}|{}|{}|{}|{}|{}",
                e.subject.app_name.as_deref().unwrap_or(""),
                e.subject.window_id.as_deref().unwrap_or(""),
                e.subject.process.pid,
                e.subject.generation().unwrap_or(0),
                e.kind.as_str(),
                e.id.as_str(),
                e.revision
            ),
            SituationEvent::Relation(e) => format!(
                "relation|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                e.from_subject.app_name.as_deref().unwrap_or(""),
                e.from_subject.window_id.as_deref().unwrap_or(""),
                e.from_subject.process.pid,
                e.from_subject.generation().unwrap_or(0),
                e.from_kind.as_str(),
                e.from_id.as_str(),
                e.kind.as_str(),
                e.to_subject.app_name.as_deref().unwrap_or(""),
                e.to_subject.window_id.as_deref().unwrap_or(""),
                e.to_kind.as_str(),
                e.to_id.as_str()
            ),
        }
    }
}

fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Resultado declarado de aplicar un evento o cambio de cobertura.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied { revision: u64 },
    Duplicate,
    StaleRevision,
    Conflict,
    Rejected(&'static str),
}

/// Cambio retenido en la ventana de delta. Cada cambio lleva la
/// revisión del almacén en que ocurrio.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    EntityUpsert(EntityView),
    EntityRemove {
        entity: EntityRef,
        valid_until_revision: u64,
    },
    RelationUpsert(RelationView),
    RelationRemove {
        from: EntityRef,
        kind: RelationKind,
        to: EntityRef,
        valid_until_revision: u64,
    },
    CoverageUpsert {
        view: SourceCoverage,
        revision: u64,
    },
}

impl Change {
    pub fn revision(&self) -> u64 {
        match self {
            Change::EntityUpsert(v) => v.valid_from_revision,
            Change::EntityRemove {
                valid_until_revision,
                ..
            } => *valid_until_revision,
            Change::RelationUpsert(v) => v.valid_from_revision,
            Change::RelationRemove {
                valid_until_revision,
                ..
            } => *valid_until_revision,
            Change::CoverageUpsert { revision, .. } => *revision,
        }
    }

    pub fn to_json(&self) -> String {
        match self {
            Change::EntityUpsert(v) => {
                format!("{{\"change\":\"entity_upsert\",\"view\":{}}}", v.to_json())
            }
            Change::EntityRemove { entity, valid_until_revision } => format!(
                "{{\"change\":\"entity_remove\",\"entity\":{},\"valid_until_revision\":{}}}",
                entity.to_json(),
                valid_until_revision
            ),
            Change::RelationUpsert(v) => {
                format!("{{\"change\":\"relation_upsert\",\"view\":{}}}", v.to_json())
            }
            Change::RelationRemove { from, kind, to, valid_until_revision } => format!(
                "{{\"change\":\"relation_remove\",\"from\":{},\"kind\":{},\"to\":{},\"valid_until_revision\":{}}}",
                from.to_json(),
                json_string(kind.as_str()),
                to.to_json(),
                valid_until_revision
            ),
            Change::CoverageUpsert { view, .. } => {
                format!("{{\"change\":\"coverage_upsert\",\"view\":{}}}", view.to_json())
            }
        }
    }
}

/// Proyeccion completa a la revisión indicada.
#[derive(Clone, Debug, PartialEq)]
pub struct SituationSnapshot {
    pub revision: u64,
    pub entities: Vec<EntityView>,
    pub relations: Vec<RelationView>,
    pub coverage: Vec<SourceCoverage>,
    pub counters: SituationCounters,
}

impl SituationSnapshot {
    pub fn entity(&self, entity: &EntityRef) -> Option<&EntityView> {
        self.entities.iter().find(|v| &v.entity == entity)
    }

    pub fn relation(
        &self,
        from: &EntityRef,
        kind: &RelationKind,
        to: &EntityRef,
    ) -> Option<&RelationView> {
        self.relations
            .iter()
            .find(|v| &v.from == from && &v.kind == kind && &v.to == to)
    }

    pub fn source(&self, source: &SourceId) -> Option<&SourceCoverage> {
        self.coverage.iter().find(|c| &c.source == source)
    }

    pub fn to_json(&self) -> String {
        let entities: Vec<String> = self.entities.iter().map(EntityView::to_json).collect();
        let relations: Vec<String> = self.relations.iter().map(RelationView::to_json).collect();
        let coverage: Vec<String> = self.coverage.iter().map(SourceCoverage::to_json).collect();
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"projection\":\"snapshot\",\"revision\":{},\"entities\":[{}],\"relations\":[{}],\"coverage\":[{}],\"counters\":{}}}",
            json_string(SITUATION_SCHEMA),
            SITUATION_SCHEMA_VERSION,
            self.revision,
            entities.join(","),
            relations.join(","),
            coverage.join(","),
            self.counters.to_json()
        )
    }
}

/// Delta entre dos revisiones, con los contadores de destino
/// para que [`apply_delta`] reproduzca el snapshot exacto.
#[derive(Clone, Debug, PartialEq)]
pub struct SituationDelta {
    pub from_revision: u64,
    pub to_revision: u64,
    pub changes: Vec<Change>,
    pub counters: SituationCounters,
}

impl SituationDelta {
    pub fn to_json(&self) -> String {
        let changes: Vec<String> = self.changes.iter().map(Change::to_json).collect();
        format!(
            "{{\"schema\":{},\"schema_version\":{},\"projection\":\"delta\",\"from_revision\":{},\"to_revision\":{},\"changes\":[{}],\"counters\":{}}}",
            json_string(SITUATION_SCHEMA),
            SITUATION_SCHEMA_VERSION,
            self.from_revision,
            self.to_revision,
            changes.join(","),
            self.counters.to_json()
        )
    }
}

/// Rechazo declarado de un `delta(desde)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeltaError {
    /// `desde` esta por debajo de la ventana retenida.
    HistoryIncomplete { earliest_available: u64 },
    /// `desde` supera la revisión actual del almacén.
    FutureRevision { current: u64 },
}

/// Aplica un delta a un snapshot base y devuelve el snapshot
/// resultante (pura: no toca almacén alguno). El llamante
/// contrasta que `base.revisión == delta.from_revision`.
pub fn apply_delta(base: &SituationSnapshot, delta: &SituationDelta) -> SituationSnapshot {
    let mut entities: Vec<EntityView> = base.entities.clone();
    let mut relations: Vec<RelationView> = base.relations.clone();
    let mut coverage: Vec<SourceCoverage> = base.coverage.clone();
    for change in &delta.changes {
        match change {
            Change::EntityUpsert(view) => {
                entities.retain(|v| v.entity != view.entity);
                entities.push(view.clone());
            }
            Change::EntityRemove { entity, .. } => {
                entities.retain(|v| &v.entity != entity);
            }
            Change::RelationUpsert(view) => {
                relations.retain(|v| v.key() != view.key());
                relations.push(view.clone());
            }
            Change::RelationRemove { from, kind, to, .. } => {
                relations.retain(|v| &v.from != from || &v.kind != kind || &v.to != to);
            }
            Change::CoverageUpsert { view: row, .. } => {
                coverage.retain(|c| c.source != row.source);
                coverage.push(row.clone());
            }
        }
    }
    entities.sort_by(|a, b| a.entity.cmp(&b.entity));
    relations.sort_by(|a, b| a.key().cmp(&b.key()));
    coverage.sort_by(|a, b| a.source.cmp(&b.source));
    SituationSnapshot {
        revision: delta.to_revision,
        entities,
        relations,
        coverage,
        counters: delta.counters,
    }
}

#[derive(Debug)]
struct SourceState {
    status: SourceStatus,
    last_seq: Option<u64>,
}

/// Almacen incremental de la situación. Ver cabecera del módulo
/// para el contrato completo.
#[derive(Debug, Default)]
pub struct Situation {
    revision: u64,
    sources: HashMap<SourceId, SourceState>,
    entities: HashMap<EntityRef, EntityView>,
    relations: HashMap<(EntityRef, RelationKind, EntityRef), RelationView>,
    subject_last_revision: HashMap<SubjectKey, u64>,
    subject_last_fingerprint: HashMap<SubjectKey, u64>,
    changes: VecDeque<Change>,
    dropped_through_revision: u64,
    counters: SituationCounters,
}

impl Situation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn counters(&self) -> SituationCounters {
        self.counters
    }

    fn next_revision(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    fn push_change(&mut self, change: Change) {
        if self.changes.len() >= MAX_CHANGES {
            if let Some(old) = self.changes.pop_front() {
                let rev = change_revision(&old);
                if rev > self.dropped_through_revision {
                    self.dropped_through_revision = rev;
                }
            }
            self.counters.dropped_changes += 1;
        }
        self.changes.push_back(change);
    }

    fn rejected(&mut self, code: &'static str) -> ApplyOutcome {
        self.counters.rejected += 1;
        ApplyOutcome::Rejected(code)
    }

    /// Declara una fuente esperada. Nace `feeding` sin `seq`
    /// aplicado: la cobertura la muestra declarada y aún sin
    /// alimentar (`last_seq: null`), nunca como presente probada.
    /// Declarar una ya declarada es duplicado; declarar una nueva
    /// por encima de la cota se rechaza contado.
    pub fn declare_source(&mut self, source: SourceId) -> ApplyOutcome {
        if self.sources.contains_key(&source) {
            self.counters.duplicates += 1;
            return ApplyOutcome::Duplicate;
        }
        if self.sources.len() >= MAX_SOURCES {
            return self.rejected("capacidad_fuentes");
        }
        let rev = self.next_revision();
        self.sources.insert(
            source.clone(),
            SourceState {
                status: SourceStatus::Feeding,
                last_seq: None,
            },
        );
        self.counters.applied += 1;
        self.push_change(Change::CoverageUpsert {
            view: SourceCoverage {
                source,
                status: SourceStatus::Feeding,
                last_seq: None,
            },
            revision: rev,
        });
        ApplyOutcome::Applied { revision: rev }
    }

    /// Declara la vuelta de una fuente ausente. No resucita lo
    /// retirado: solo habilita eventos nuevos de revisión mayor.
    pub fn report_source_present(&mut self, source: &SourceId) -> ApplyOutcome {
        match self.sources.get(source) {
            None => self.rejected("fuente_no_declarada"),
            Some(state) if state.status == SourceStatus::Feeding => {
                self.counters.duplicates += 1;
                ApplyOutcome::Duplicate
            }
            Some(_) => {
                let rev = self.next_revision();
                let state = self.sources.get_mut(source).expect("fuente declarada");
                state.status = SourceStatus::Feeding;
                let last_seq = state.last_seq;
                self.counters.applied += 1;
                self.push_change(Change::CoverageUpsert {
                    view: SourceCoverage {
                        source: source.clone(),
                        status: SourceStatus::Feeding,
                        last_seq,
                    },
                    revision: rev,
                });
                ApplyOutcome::Applied { revision: rev }
            }
        }
    }

    /// Declara la pérdida de una fuente: retira en el mismo lote
    /// lo afirmado solo por ella y las relaciones que tocaban
    /// entidades retiradas (de cualquier fuente). Determinista:
    /// ordena por clave antes de emitir los cambios.
    pub fn report_source_missing(&mut self, source: &SourceId) -> ApplyOutcome {
        match self.sources.get(source) {
            None => return self.rejected("fuente_no_declarada"),
            Some(state) if state.status == SourceStatus::Missing => {
                self.counters.duplicates += 1;
                return ApplyOutcome::Duplicate;
            }
            Some(_) => {}
        }
        let rev = self.next_revision();
        self.counters.coverage_losses += 1;
        self.counters.applied += 1;
        {
            let state = self.sources.get_mut(source).expect("fuente declarada");
            state.status = SourceStatus::Missing;
        }
        let mut dead_entities: Vec<EntityRef> = self
            .entities
            .values()
            .filter(|v| &v.source == source)
            .map(|v| v.entity.clone())
            .collect();
        dead_entities.sort();
        // Relaciones: las de la fuente pérdida o con algun extremo muerto.
        let dead_set: HashSet<&EntityRef> = dead_entities.iter().collect();
        let mut dead_relations: Vec<(EntityRef, RelationKind, EntityRef)> = self
            .relations
            .iter()
            .filter(|((from, _, to), view)| {
                view.source == *source || dead_set.contains(from) || dead_set.contains(to)
            })
            .map(|(key, _)| key.clone())
            .collect();
        dead_relations.sort();
        for key in &dead_relations {
            self.relations.remove(key);
            self.push_change(Change::RelationRemove {
                from: key.0.clone(),
                kind: key.1.clone(),
                to: key.2.clone(),
                valid_until_revision: rev,
            });
        }
        for entity in &dead_entities {
            self.entities.remove(entity);
            self.push_change(Change::EntityRemove {
                entity: entity.clone(),
                valid_until_revision: rev,
            });
        }
        let last_seq = self.sources[source].last_seq;
        self.push_change(Change::CoverageUpsert {
            view: SourceCoverage {
                source: source.clone(),
                status: SourceStatus::Missing,
                last_seq,
            },
            revision: rev,
        });
        ApplyOutcome::Applied { revision: rev }
    }

    /// Valida nivel+base reusando la frontera de ontology: se
    /// construye el `Classified` correspondiente y manda su
    /// `validate()` (sin duplicar la regla de registro).
    fn basis_valid(level: ObservationLevel, basis: &BasisRef) -> Result<(), &'static str> {
        let verdict = match level {
            ObservationLevel::Observed => Classified::observed((), basis.clone()).validate(),
            ObservationLevel::Deduced => Classified::deduced((), basis.clone()).validate(),
            ObservationLevel::Verified => Classified::verified((), basis.clone()).validate(),
        };
        match verdict {
            Ok(()) => Ok(()),
            Err(_) => Err("basis_invalida"),
        }
    }

    /// Aplica un evento con las comprobaciones en orden cerrado:
    /// fuente declarada y presente, `seq` creciente de la fuente,
    /// identidad verificable, base valida, revisión monotona por
    /// identidad y, para relaciones, extremos vigentes. Ningun
    /// rechazo toca la proyección; todo queda contado.
    pub fn apply(&mut self, event: SituationEvent) -> ApplyOutcome {
        let source = event.source().clone();
        let Some(state) = self.sources.get(&source) else {
            return self.rejected("fuente_no_declarada");
        };
        if state.status == SourceStatus::Missing {
            return self.rejected("fuente_ausente");
        }
        if matches!(state.last_seq, Some(last) if event.seq() <= last) {
            self.counters.duplicates += 1;
            return ApplyOutcome::Duplicate;
        }
        let subject = match SubjectKey::from_identity(event.subject_identity()) {
            Ok(key) => key,
            Err(field) => {
                return self.rejected(match field {
                    "app_name" => "identidad_no_verificable:app_name",
                    "window_id" => "identidad_no_verificable:window_id",
                    _ => "identidad_no_verificable:generation",
                })
            }
        };
        if Self::basis_valid(event.level(), event.basis()).is_err() {
            return self.rejected("basis_invalida");
        }
        let revision = event.revision();
        if let Some(&last) = self.subject_last_revision.get(&subject) {
            if revision < last {
                self.counters.stale_revisions += 1;
                return ApplyOutcome::StaleRevision;
            }
            if revision == last {
                let same =
                    self.subject_last_fingerprint.get(&subject) == Some(&event.fingerprint());
                if same {
                    self.counters.duplicates += 1;
                    return ApplyOutcome::Duplicate;
                }
                self.counters.conflicts += 1;
                return ApplyOutcome::Conflict;
            }
        }
        match &event {
            SituationEvent::Entity(e) => self.apply_entity(e, &subject),
            SituationEvent::Relation(e) => self.apply_relation(e, subject),
        }
    }

    fn apply_entity(&mut self, e: &EntityEvent, subject: &SubjectKey) -> ApplyOutcome {
        let entity = EntityRef {
            subject: subject.clone(),
            kind: e.kind.clone(),
            id: e.id.clone(),
        };
        if !self.entities.contains_key(&entity) && self.entities.len() >= MAX_ENTITIES {
            return self.rejected("capacidad_entidades");
        }
        let rev = self.next_revision();
        self.subject_last_revision
            .insert(subject.clone(), e.revision);
        self.subject_last_fingerprint.insert(
            subject.clone(),
            SituationEvent::Entity(e.clone()).fingerprint(),
        );
        if let Some(state) = self.sources.get_mut(&e.source) {
            state.last_seq = Some(e.seq);
        }
        let view = EntityView {
            entity: entity.clone(),
            revision: e.revision,
            level: e.level,
            basis: e.basis.clone(),
            source: e.source.clone(),
            valid_from_revision: rev,
        };
        self.entities.insert(entity, view.clone());
        self.counters.applied += 1;
        self.push_change(Change::CoverageUpsert {
            view: SourceCoverage {
                source: e.source.clone(),
                status: SourceStatus::Feeding,
                last_seq: Some(e.seq),
            },
            revision: rev,
        });
        self.push_change(Change::EntityUpsert(view));
        ApplyOutcome::Applied { revision: rev }
    }

    fn apply_relation(&mut self, e: &RelationEvent, from_subject: SubjectKey) -> ApplyOutcome {
        let to_subject = match SubjectKey::from_identity(&e.to_subject) {
            Ok(key) => key,
            Err(_) => return self.rejected("identidad_no_verificable:destino"),
        };
        let from = EntityRef {
            subject: from_subject.clone(),
            kind: e.from_kind.clone(),
            id: e.from_id.clone(),
        };
        let to = EntityRef {
            subject: to_subject,
            kind: e.to_kind.clone(),
            id: e.to_id.clone(),
        };
        if !self.entities.contains_key(&from) || !self.entities.contains_key(&to) {
            return self.rejected("endpoint_no_vigente");
        }
        let key = (from.clone(), e.kind.clone(), to.clone());
        if !self.relations.contains_key(&key) && self.relations.len() >= MAX_RELATIONS {
            return self.rejected("capacidad_relaciones");
        }
        let rev = self.next_revision();
        self.subject_last_revision
            .insert(from_subject.clone(), e.revision);
        self.subject_last_fingerprint.insert(
            from_subject.clone(),
            SituationEvent::Relation(e.clone()).fingerprint(),
        );
        if let Some(state) = self.sources.get_mut(&e.source) {
            state.last_seq = Some(e.seq);
        }
        let view = RelationView {
            from,
            kind: e.kind.clone(),
            to,
            revision: e.revision,
            level: e.level,
            basis: e.basis.clone(),
            source: e.source.clone(),
            valid_from_revision: rev,
        };
        self.relations.insert(key, view.clone());
        self.counters.applied += 1;
        self.push_change(Change::CoverageUpsert {
            view: SourceCoverage {
                source: e.source.clone(),
                status: SourceStatus::Feeding,
                last_seq: Some(e.seq),
            },
            revision: rev,
        });
        self.push_change(Change::RelationUpsert(view));
        ApplyOutcome::Applied { revision: rev }
    }

    /// Snapshot completo y determinista a la revisión actual.
    pub fn snapshot(&self) -> SituationSnapshot {
        let mut entities: Vec<EntityView> = self.entities.values().cloned().collect();
        entities.sort_by(|a, b| a.entity.cmp(&b.entity));
        let mut relations: Vec<RelationView> = self.relations.values().cloned().collect();
        relations.sort_by(|a, b| a.key().cmp(&b.key()));
        let mut coverage: Vec<SourceCoverage> = self
            .sources
            .iter()
            .map(|(source, state)| SourceCoverage {
                source: source.clone(),
                status: state.status,
                last_seq: state.last_seq,
            })
            .collect();
        coverage.sort_by(|a, b| a.source.cmp(&b.source));
        SituationSnapshot {
            revision: self.revision,
            entities,
            relations,
            coverage,
            counters: self.counters,
        }
    }

    /// Delta desde `desde` dentro de la ventana retenida.
    /// Fuera de ella declara el rechazo; nunca recorta en silencio.
    pub fn delta(&self, desde: u64) -> Result<SituationDelta, DeltaError> {
        if desde > self.revision {
            return Err(DeltaError::FutureRevision {
                current: self.revision,
            });
        }
        if desde < self.dropped_through_revision {
            return Err(DeltaError::HistoryIncomplete {
                earliest_available: self.dropped_through_revision,
            });
        }
        let changes: Vec<Change> = self
            .changes
            .iter()
            .filter(|c| change_revision(c) > desde)
            .cloned()
            .collect();
        Ok(SituationDelta {
            from_revision: desde,
            to_revision: self.revision,
            changes,
            counters: self.counters,
        })
    }
}

fn change_revision(change: &Change) -> u64 {
    match change {
        Change::EntityUpsert(v) => v.valid_from_revision,
        Change::EntityRemove {
            valid_until_revision,
            ..
        } => *valid_until_revision,
        Change::RelationUpsert(v) => v.valid_from_revision,
        Change::RelationRemove {
            valid_until_revision,
            ..
        } => *valid_until_revision,
        Change::CoverageUpsert { revision, .. } => *revision,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::ProcessIdentity;

    fn identity(app: &str, window: &str, pid: u32, generation: u64) -> ObservedIdentity {
        ObservedIdentity::new(
            Some(app.to_string()),
            Some(window.to_string()),
            ProcessIdentity {
                pid,
                start_ticks: Some(generation),
                scope: Some("/user.slice".to_string()),
                uid: Some(1000),
                cwd: Some(std::path::PathBuf::from("/work/app")),
                exe: Some(std::path::PathBuf::from("/usr/bin/app")),
            },
        )
    }

    fn src(name: &str) -> SourceId {
        SourceId::new(name).unwrap()
    }

    fn entity_event(
        source: &str,
        seq: u64,
        subject: ObservedIdentity,
        kind: &str,
        id: &str,
        revision: u64,
    ) -> SituationEvent {
        SituationEvent::Entity(EntityEvent {
            source: src(source),
            seq,
            subject,
            kind: EntityKind::new(kind).unwrap(),
            id: EntityId::new(id).unwrap(),
            revision,
            level: ObservationLevel::Observed,
            basis: BasisRef::source("situation.feed"),
        })
    }

    fn relation_event(
        source: &str,
        seq: u64,
        from: &ObservedIdentity,
        from_kind: &str,
        from_id: &str,
        kind: &str,
        to: &ObservedIdentity,
        to_kind: &str,
        to_id: &str,
        revision: u64,
    ) -> SituationEvent {
        SituationEvent::Relation(RelationEvent {
            source: src(source),
            seq,
            from_subject: from.clone(),
            from_kind: EntityKind::new(from_kind).unwrap(),
            from_id: EntityId::new(from_id).unwrap(),
            kind: RelationKind::new(kind).unwrap(),
            to_subject: to.clone(),
            to_kind: EntityKind::new(to_kind).unwrap(),
            to_id: EntityId::new(to_id).unwrap(),
            revision,
            level: ObservationLevel::Deduced,
            basis: BasisRef::rule("situation.monotonic_revision"),
        })
    }

    fn store_with_two_entities() -> (Situation, ObservedIdentity, ObservedIdentity) {
        let a = identity("app-a", "win-1", 4242, 777);
        let b = identity("app-a", "win-1", 5151, 888);
        let mut s = Situation::new();
        assert!(matches!(
            s.declare_source(src("feed")),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            s.apply(entity_event("feed", 1, a.clone(), "window", "main", 1)),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            s.apply(entity_event("feed", 2, a.clone(), "tool", "search", 2)),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            s.apply(entity_event("feed", 3, b.clone(), "window", "panel", 1)),
            ApplyOutcome::Applied { .. }
        ));
        (s, a, b)
    }

    #[test]
    fn duplicados_tardios_y_conflicto_no_mueven_la_proyeccion() {
        // AC1: duplicado exacto, `seq` repetido, revisión tardía
        // y misma revisión con otro contenido no producen
        // cambios ni relaciones falsas.
        let (mut s, a, _) = store_with_two_entities();
        let before = s.snapshot();
        let rev_before = s.revision();

        // Duplicado exacto por seq (reentrega del mismo evento).
        assert_eq!(
            s.apply(entity_event(
                "feed",
                3,
                identity("app-a", "win-1", 5151, 888),
                "window",
                "panel",
                1
            )),
            ApplyOutcome::Duplicate
        );
        // Tardio: seq fresco, revisión menor que la vigente del sujeto.
        assert_eq!(
            s.apply(entity_event("feed", 4, a.clone(), "tool", "search", 1)),
            ApplyOutcome::StaleRevision
        );
        // Conflicto: misma revisión vigente (2) con otra entidad.
        assert_eq!(
            s.apply(entity_event("feed", 5, a.clone(), "tool", "other", 2)),
            ApplyOutcome::Conflict
        );
        // Duplicado por revisión+contenido con seq fresco.
        assert_eq!(
            s.apply(entity_event("feed", 6, a.clone(), "tool", "search", 2)),
            ApplyOutcome::Duplicate
        );

        let after = s.snapshot();
        assert_eq!(s.revision(), rev_before);
        assert_eq!(after.entities, before.entities);
        assert_eq!(after.relations, before.relations);
        assert_eq!(after.counters.duplicates, before.counters.duplicates + 2);
        assert_eq!(after.counters.stale_revisions, 1);
        assert_eq!(after.counters.conflicts, 1);
    }

    #[test]
    fn identidad_incompleta_o_reiniciada_no_se_mezcla() {
        // BEG-120: sin ventana/generacion se rechaza nombrando el
        // campo; un reinicio (otra generacion) es otro sujeto con
        // su propia secuencia de revisiones.
        let (mut s, a, _) = store_with_two_entities();
        let mut no_window = a.clone();
        no_window.window_id = None;
        assert_eq!(
            s.apply(entity_event("feed", 10, no_window, "tool", "x", 9)),
            ApplyOutcome::Rejected("identidad_no_verificable:window_id")
        );
        let mut no_gen = a.clone();
        no_gen.process.start_ticks = None;
        assert_eq!(
            s.apply(entity_event("feed", 11, no_gen, "tool", "x", 9)),
            ApplyOutcome::Rejected("identidad_no_verificable:generation")
        );
        // Reinicio: mismo pid/ventana, otra generacion: su rev 1
        // no es tardia respecto a la encarnacion anterior.
        let restarted = identity("app-a", "win-1", 4242, 999);
        assert!(matches!(
            s.apply(entity_event("feed", 12, restarted, "tool", "search", 1)),
            ApplyOutcome::Applied { .. }
        ));
        let snap = s.snapshot();
        assert_eq!(snap.entities.len(), 4);
    }

    #[test]
    fn relacion_exige_extremos_vigentes_y_base_registrada() {
        // AC1: sin extremo vigente no hay relación; con base no
        // registrada o de tipo incorrecto tampoco (frontera
        // ontology reusada, sin duplicar validación).
        let (mut s, a, b) = store_with_two_entities();
        // Destino inexistente en la situación.
        let ghost = identity("app-a", "win-1", 9999, 111);
        assert_eq!(
            s.apply(relation_event(
                "feed", 10, &a, "tool", "search", "uses", &ghost, "window", "panel", 3
            )),
            ApplyOutcome::Rejected("endpoint_no_vigente")
        );
        // Relacion valida entre extremos vigentes.
        assert!(matches!(
            s.apply(relation_event(
                "feed", 11, &a, "tool", "search", "uses", &b, "window", "panel", 3
            )),
            ApplyOutcome::Applied { .. }
        ));
        // Base libre no registrada: rechazada, sin relación nueva.
        let mut bad = entity_event("feed", 12, a.clone(), "tool", "bad", 4);
        if let SituationEvent::Entity(e) = &mut bad {
            e.basis = BasisRef::source("texto-libre-no-registrado");
        }
        assert_eq!(s.apply(bad), ApplyOutcome::Rejected("basis_invalida"));
        // Nivel observado con base de regla: tipo incorrecto.
        let mut crossed = entity_event("feed", 13, a.clone(), "tool", "bad2", 4);
        if let SituationEvent::Entity(e) = &mut crossed {
            e.basis = BasisRef::rule("situation.monotonic_revision");
        }
        assert_eq!(s.apply(crossed), ApplyOutcome::Rejected("basis_invalida"));
        let snap = s.snapshot();
        assert_eq!(snap.relations.len(), 1);
        assert_eq!(snap.counters.rejected, 3);
    }

    #[test]
    fn perdida_de_cobertura_retira_solo_lo_de_la_fuente_y_sus_relaciones() {
        // AC1: al perderse la fuente, lo afirmado solo por ella y
        // las relaciones que lo tocaban dejan de ser vigentes;
        // lo de otra fuente queda. El regreso no resucita nada.
        let (mut s, a, b) = store_with_two_entities();
        assert!(matches!(
            s.declare_source(src("other")),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            s.apply(entity_event("other", 1, b.clone(), "tool", "share", 2)),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            s.apply(relation_event(
                "feed", 10, &a, "tool", "search", "uses", &b, "window", "panel", 3
            )),
            ApplyOutcome::Applied { .. }
        ));

        assert!(matches!(
            s.report_source_missing(&src("feed")),
            ApplyOutcome::Applied { .. }
        ));
        let snap = s.snapshot();
        // Sobrevive solo la entidad de la otra fuente.
        assert_eq!(snap.entities.len(), 1);
        assert_eq!(snap.entities[0].entity.id.as_str(), "share");
        assert!(snap.relations.is_empty(), "{:?}", snap.relations);
        let feed = snap.source(&src("feed")).unwrap();
        assert_eq!(feed.status, SourceStatus::Missing);
        assert_eq!(feed.last_seq, Some(10));
        assert_eq!(snap.counters.coverage_losses, 1);

        // Evento de la fuente ausente: rechazado.
        assert_eq!(
            s.apply(entity_event("feed", 11, a.clone(), "tool", "search", 4)),
            ApplyOutcome::Rejected("fuente_ausente")
        );
        // Vuelve la fuente: nada resucita por si solo.
        assert!(matches!(
            s.report_source_present(&src("feed")),
            ApplyOutcome::Applied { .. }
        ));
        let snap2 = s.snapshot();
        assert_eq!(snap2.entities.len(), 1);
        assert!(snap2.relations.is_empty());
        // Reafirmar con revisión mayor si proyecta de nuevo.
        assert!(matches!(
            s.apply(entity_event("feed", 12, a.clone(), "tool", "search", 4)),
            ApplyOutcome::Applied { .. }
        ));
        assert_eq!(s.snapshot().entities.len(), 2);
    }

    #[test]
    fn snapshot_y_delta_son_equivalentes() {
        // AC3: aplicar el delta sobre el snapshot de partida
        // reproduce el snapshot final exacto, incluidos
        // contadores y cobertura, en dos cortes distintos.
        let (mut s, a, b) = store_with_two_entities();
        let base1 = s.snapshot();
        assert!(matches!(
            s.apply(relation_event(
                "feed", 10, &a, "tool", "search", "uses", &b, "window", "panel", 3
            )),
            ApplyOutcome::Applied { .. }
        ));
        let base2 = s.snapshot();
        assert!(matches!(
            s.declare_source(src("other")),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            s.report_source_missing(&src("other")),
            ApplyOutcome::Applied { .. }
        ));
        assert!(matches!(
            s.apply(entity_event("feed", 11, a.clone(), "tool", "search", 4)),
            ApplyOutcome::Applied { .. }
        ));
        let end = s.snapshot();

        for base in [&base1, &base2] {
            let delta = s.delta(base.revision).unwrap();
            assert_eq!(apply_delta(base, &delta), end);
        }
        // Delta vacio en la cabeza y rechazos declarados.
        let head = s.delta(end.revision).unwrap();
        assert!(head.changes.is_empty());
        assert_eq!(apply_delta(&end, &head), end);
        assert_eq!(
            s.delta(end.revision + 1),
            Err(DeltaError::FutureRevision {
                current: end.revision
            })
        );
        // JSON sin literal de tarea y con el esquema propio.
        let json = end.to_json();
        assert!(json.contains("\"schema\":\"begira-situation\""), "{json}");
        assert!(!json.contains("BEG-121"), "{json}");
        assert!(!json.contains("\"task\""), "{json}");
    }

    #[test]
    fn memoria_acotada_y_ventana_de_delta_declarada() {
        // AC2: las cotas se cumplen; el exceso se rechaza
        // contado y la ventana de delta rota declara su horizonte.
        let mut s = Situation::new();
        assert!(matches!(
            s.declare_source(src("feed")),
            ApplyOutcome::Applied { .. }
        ));
        let subject = identity("app-a", "win-1", 4242, 777);
        for i in 0..MAX_ENTITIES {
            let seq = i as u64 + 1;
            let rev = i as u64 + 1;
            assert!(matches!(
                s.apply(entity_event(
                    "feed",
                    seq,
                    subject.clone(),
                    "tool",
                    &format!("t{i}"),
                    rev
                )),
                ApplyOutcome::Applied { .. }
            ));
        }
        let overflow = entity_event(
            "feed",
            MAX_ENTITIES as u64 + 1,
            subject.clone(),
            "tool",
            "overflow",
            MAX_ENTITIES as u64 + 1,
        );
        assert_eq!(
            s.apply(overflow),
            ApplyOutcome::Rejected("capacidad_entidades")
        );
        let snap = s.snapshot();
        assert_eq!(snap.entities.len(), MAX_ENTITIES);
        assert_eq!(snap.counters.rejected, 1);
        // La ventana de cambios roto: el delta desde 0 ya no
        // esta retenido y se declara, no se recorta en silencio.
        match s.delta(0) {
            Err(DeltaError::HistoryIncomplete { earliest_available }) => {
                assert!(earliest_available > 0);
            }
            other => panic!("delta(0) debia declarar historia incompleta: {other:?}"),
        }
        assert!(s.counters().dropped_changes > 0);
        // Un delta dentro de la ventana sigue siendo exacto.
        let base = s.snapshot();
        let delta = s.delta(base.revision).unwrap();
        assert_eq!(apply_delta(&base, &delta), base);
        let json = snap.to_json();
        assert!(json.contains("\"dropped_changes\""), "{json}");
    }

    #[test]
    fn cobertura_declarada_desde_el_inicio() {
        // Cobertura: fuente no declarada no alimenta; declarada
        // sin eventos aparece `feeding` con last_seq null.
        let mut s = Situation::new();
        let a = identity("app-a", "win-1", 4242, 777);
        assert_eq!(
            s.apply(entity_event("feed", 1, a.clone(), "tool", "x", 1)),
            ApplyOutcome::Rejected("fuente_no_declarada")
        );
        assert!(matches!(
            s.declare_source(src("feed")),
            ApplyOutcome::Applied { .. }
        ));
        assert_eq!(s.declare_source(src("feed")), ApplyOutcome::Duplicate);
        let snap = s.snapshot();
        let feed = snap.source(&src("feed")).unwrap();
        assert_eq!(feed.status, SourceStatus::Feeding);
        assert_eq!(feed.last_seq, None);
        assert!(snap.to_json().contains("\"last_seq\":null"));
        // Identificadores invalidos no se construyen.
        assert!(SourceId::new("").is_err());
        assert!(EntityKind::new("con\"comilla").is_err());
    }
}
