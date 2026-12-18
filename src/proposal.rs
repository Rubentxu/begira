//! Propuesta para el equipo desde hallazgos validados (BEG-027):
//! «transformar un hallazgo validado en una propuesta para el
//! equipo». El agente (o la persona) que corrija el defecto recibe
//! un caso suficiente y accionable, sin duplicar la misma
//! incidencia ni publicar nada sin permiso explícito.
//!
//! Modelo: un borrador ([`DraftProposal`]) se genera **desde
//! hallazgos ya guardados** de BEG-025 ([`SavedFinding`]),
//! reutilizando su identidad y procedencia: no hay otro almacén de
//! hallazgos. El borrador contiene comportamiento esperado,
//! observado, canal(es), pasos mínimos de reproducción, evidencia
//! depurada y prueba de regresión propuesta.
//!
//! Evidencia depurada: solo entran fragmentos que el hallazgo ya
//! autorizó al guardarse (los campos `Option` de [`SavedFinding`]
//! son la autorización: `None` jamás se inventa). El centinela de
//! pantalla no autorizado nunca aparece, en ningún formato,
//! porque este módulo ni siquiera recibe líneas de pantalla: lee
//! únicamente el hallazgo persistido. La pantalla autorizada, si
//! la hay, se incluye marcada como contenido autorizado, igual
//! que en BEG-025.
//!
//! Agrupación (AC#2): la causa se declara con la clave de BEG-013
//! ([`FindingKey`] regla+componente confirmado+variante).
//! - Misma causa **confirmada** (clave compartida) en otra vista
//!   (otro canal/paso/instancia) y misma build: un solo borrador
//!   con el contexto añadido y ambas procedencias conservadas.
//! - Otra versión (build distinta) de la misma causa: borradores
//!   separados por build, sin fusionar, marcados como
//!   «pide revisión» (`otra_version_de_la_misma_causa_` +
//!   `sin_fusionar`).
//! - Causa incierta (sin declarar, o clave sin componente
//!   confirmado de BEG-013): un borrador por hallazgo, sin
//!   fusionar jamás, marcado «pide revisión»
//!   (`causa_incierta_sin_confirmar`).
//! El mismo hallazgo repetido en la entrada se deduplica por
//! identidad, y la identidad del borrador es determinista
//! (deriva de causa, builds e identidades de hallazgo): regenerar
//! el mismo caso sobrescribe el mismo fichero local, no duplica.
//!
//! Prueba de regresión: el borrador **cita** el escenario aislado
//! de BEG-026 (`lab/026-regresion/`: rojo/verde por teclado real
//! en contexto Playwright limpio), no lo duplica: referencia,
//! descripción ejecutable y fichero de hallazgo de ensayo.
//!
//! Referencias de código (DoD): una referencia solo se muestra
//! como válida si su revisión coincide con la revisión de
//! contraste aportada por quien genera (`revision_ref`, p. ej. el
//! rev de git de la página o del hallazgo). Si no coincide —o si
//! no hay revisión de contraste— la referencia es **descartada**
//! (BEG-079, AC#3): solo aporta recuento y motivo, sin reproducir
//! su ruta ni su revisión en ningún formato (persistido, JSON,
//! Markdown ni paquete de entrega), y jamás aparece como válida.
//! Nada se inventa: sin coincidencia no hay referencia mostrada.
//! CogniCode queda fuera de alcance como exigencia: ninguna
//! referencia lo requiere.
//!
//! Entrega (AC#3, BEG-079): [`deliver`] permite entregar el
//! borrador revisado a `ux-research` o al flujo Backlog **solo
//! con permiso explícito** (`permiso_explicito: true`) **y solo
//! si el digest aprobado coincide con el digest de la selección
//! final** ([`DraftProposal::digest`]). Sin permiso devuelve
//! error y no escribe nada; con un digest distinto —porque la
//! selección mostrada ya no es la persistida, p. ej. cambió un
//! recorte de pantalla autorizado— pide revisión nueva y tampoco
//! entrega nada. Con permiso y digest devuelve el paquete de
//! entrega en memoria (JSON+Markdown del borrador persistido):
//! Begira no publica ni abre tareas por sí mismo en ningún caso;
//! quien recibe el paquete decide la publicación fuera. Los
//! destinos son etiquetas del paquete, no escrituras.
//!
//! Sin red ni procesos externos: este módulo solo lee/escribe el
//! almacén local de borradores y compone cadenas; no abre
//! sockets ni lanza procesos. Su verificación es la de BEG-025
//! (superficie del fuente sin red) más los adversos ejecutados.
//!
//! Límites declarados: la agrupación por causa confirmada es una
//! declaración de quien genera (desde la evaluación de BEG-013 o
//! su clave), no una inferencia nueva de este módulo: sin
//! declaración, toda causa es incierta y nada se fusiona. La
//! persistencia es local por identidad, como BEG-025.
//!
//! Invocaciones sucesivas (BEG-059): la identidad de un borrador
//! confirmado deriva de la causa y la versión (build de Begira y
//! versión de la aplicación declarada, BEG-053), no del conjunto
//! de hallazgos de cada invocación. Guardar en el almacén un
//! borrador cuya identidad ya existe fusiona las procedencias,
//! las reproducciones conservadas y las pruebas por canal sin
//! duplicar: A, A+B y B dejan UN solo borrador. Las referencias
//! de código son de la invocación que guarda: una referencia
//! omitida en esa invocación queda fuera del contenido y no se
//! arrastra de otra. Si el almacén ya guarda otra versión de la
//! misma causa, ambos borradores piden revisión. Cada canal
//! presente propone su propia prueba en `pruebas_por_canal`
//! (terminal→terminal real, teclado→BEG-026, ratón/agente según
//! su canal fino; canal declarado `operator`→gesto fino
//! registrado), incluida en el borrador sin publicar nada. Los
//! ficheros anteriores a BEG-059 conservan su identidad antigua
//! como huérfanos legibles: regenerar acuña la identidad nueva.
//!
//! Revisión aprobada = objeto persistido (BEG-079): guardar
//! devuelve el borrador ya fusionado y persistido, y la salida
//! de quien genera se compone desde ese objeto recargado —nunca
//! desde el entrante—, de modo que tras A, A+B y B lo impreso en
//! JSON y en Markdown es exactamente el fichero del almacén. El
//! digest de la selección final se deriva de ese JSON (sin el
//! campo digest) y viaja en ambos formatos y en el paquete; tras
//! reiniciar, recargar y recalcular da el mismo digest, y un
//! fichero cuyo campo digest no coincide se lee como corrupto.
//!
//! Actor, medio y gesto separados (BEG-088): la procedencia de
//! cada hallazgo, su reproducción conservada y cada prueba de
//! regresión nombran los tres ejes por separado. La terminal se
//! conserva como medio —nunca como gesto—: un hallazgo de
//! `operator` propone el gesto de teclado en la terminal, y sin
//! gesto observado la prueba declara que queda pendiente de
//! identificarlo. Los borradores anteriores sin los tres ejes
//! cargan derivándolos del canal histórico y su digest grabado
//! se contrasta sobre la forma anterior antes de regrabar.

#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::evidence::json_string;
use crate::findings::{fragments_json, FindingFacts, MarkSummary, SavedFinding};
use crate::repetition::FindingKey;
use crate::jsonwire::{parse_json, Json};
use crate::uat::{Gesture, Medium, ObservedGesture};

/// Esquema del borrador persistido/exportado.
pub const SCHEMA: &str = "begira.proposal/1";

/// Referencia del escenario de regresión aislada de BEG-026 que
/// todo borrador cita (sin duplicarlo).
pub const REGRESSION_REFERENCE: &str = "lab/026-regresion/run_regression.py";
/// Hallazgo de ensayo del escenario BEG-026.
pub const REGRESSION_TRIAL_FINDING: &str = "lab/026-regresion/hallazgo-ensayo.json";
/// Informe de la corrida BEG-026.
pub const REGRESSION_REPORT: &str = "lab/026-regresion/informe.md";

/// Motivo de revisión: causa sin confirmar (AC#2).
pub const MOTIVE_UNCERTAIN_CAUSE: &str = "causa_incierta_sin_confirmar";
/// Motivo de revisión: otra versión de la misma causa no
/// fusionada (AC#2).
pub const MOTIVE_OTHER_VERSION: &str = "otra_version_de_la_misma_causa_sin_fusionar";
/// Motivo de revisión: falta el comportamiento esperado (el
/// fragmento `criterio` no fue autorizado en ningún hallazgo).
pub const MOTIVE_MISSING_EXPECTED: &str = "comportamiento_esperado_no_autorizado";
/// Motivo de revisión: faltan los hechos observados (fragmento
/// `hechos` no autorizado en ningún hallazgo).
pub const MOTIVE_MISSING_OBSERVED: &str = "comportamiento_observado_no_autorizado";
/// Motivo por el que una referencia de código no se muestra.
pub const MOTIVE_REVISION_MISMATCH: &str = "revision_no_coincide";

/// Declaración de causa para un hallazgo al generar el borrador:
/// la misma clave de BEG-013 que agrupa hallazgos compartidos.
/// Solo una clave compartida (regla + componente confirmado +
/// variante) permite fusionar; cualquier otra cosa —sin
/// declaración o sin componente confirmado— es causa incierta y
/// jamás fusiona.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CauseClaim {
    /// Causa confirmada: clave compartida de BEG-013.
    Confirmed(FindingKey),
    /// Causa incierta o no declarada: pide revisión, sin fusionar.
    Uncertain,
}

impl CauseClaim {
    /// Deriva la declaración desde la clave de BEG-013 del
    /// intento/hallazgo. Una clave sin fusionar (sin componente
    /// confirmado) se degrada a incierta: sin confirmación no se
    /// fusiona nunca, como en BEG-013.
    pub fn from_key(key: FindingKey) -> Self {
        match key {
            FindingKey::Shared { .. } => CauseClaim::Confirmed(key),
            FindingKey::Unshared { .. } => CauseClaim::Uncertain,
        }
    }

    /// Clave de agrupación legible si la causa está confirmada.
    pub fn key_str(&self) -> Option<String> {
        match self {
            CauseClaim::Confirmed(key) => Some(key.as_str()),
            CauseClaim::Uncertain => None,
        }
    }
}

/// Un hallazgo de entrada con su declaración de causa.
#[derive(Clone, Debug)]
pub struct ProposalInput {
    pub finding: SavedFinding,
    pub cause: CauseClaim,
}

/// Referencia de código aportada por quien genera: ruta y la
/// revisión en que se observó. Solo se muestra si coincide con
/// la revisión de contraste (ver cabecera del módulo).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeRefInput {
    pub path: String,
    pub observed_revision: String,
}

/// Referencia de código mostrada como válida (revisión coincidente).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeRefShown {
    pub path: String,
    pub revision: String,
}

/// Referencia de código descartada (revisión distinta o sin
/// contraste): nunca se muestra como válida. BEG-079 (AC#3): el
/// descarte ni siquiera conserva ruta ni revisión observada —
/// solo aporta su motivo; el recuento es la longitud de la lista
/// en el borrador. Así ningún formato (persistido, JSON,
/// Markdown, paquete) puede reproducir lo descartado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeRefOmitted {
    pub motivo: &'static str,
}

/// Procedencia de un hallazgo dentro del borrador: identidad y
/// sobre siempre presentes (como en BEG-025), sin contenido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingProvenance {
    pub finding_id: String,
    pub build: String,
    pub created_at_ms: u64,
    pub instance: String,
    pub journey: String,
    pub step_id: String,
    pub channel: String,
    /// Actor del gesto observado del hallazgo (BEG-088).
    pub actor: String,
    /// Medio del gesto observado: `terminal` se conserva como
    /// medio, nunca como gesto (BEG-088).
    pub medio: String,
    /// Gesto observado del hallazgo; `None` si no quedó probado
    /// un gesto único (sin gesto no hay prueba que repetir).
    pub gesto: Option<String>,
    pub mark_ids: Vec<u64>,
}

impl FindingProvenance {
    fn from_finding(f: &SavedFinding) -> Self {
        let obs = f.gesto_observado;
        FindingProvenance {
            finding_id: f.id.clone(),
            build: f.build.clone(),
            created_at_ms: f.created_at_ms,
            instance: f.instance.clone(),
            journey: f.journey.clone(),
            step_id: f.step_id.clone(),
            channel: f.channel.clone(),
            actor: obs.actor.as_str().to_string(),
            medio: obs.medio.as_str().to_string(),
            gesto: obs.gesto.map(|g| g.as_str().to_string()),
            mark_ids: f.mark_ids.clone(),
        }
    }
}

/// Evidencia depurada de un hallazgo: solo lo que el hallazgo
/// autorizó (marcas resumidas si el fragmento entró; pantalla
/// solo si fue autorizada, marcada como tal). Lo no autorizado
/// consta como omitido, nunca como contenido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceSection {
    pub finding_id: String,
    pub authorized_fragments: Vec<crate::findings::Fragment>,
    pub omitted_fragments: Vec<crate::findings::Fragment>,
    /// Resumen de marcas solo si el fragmento `marcas` entró.
    pub marcas: Option<Vec<MarkSummary>>,
    /// Líneas de pantalla solo si `pantalla` fue autorizada.
    pub pantalla_autorizada: Option<Vec<String>>,
}

/// Prueba de regresión propuesta para un gesto observado: la
/// cita del escenario aislado de BEG-026 para el teclado en la
/// web, o la propuesta ejecutable del propio gesto (BEG-059)
/// cuando no hay arnés citado. El escenario se ejecuta en su
/// lab; el borrador no lo duplica. `canal` conserva el nombre
/// histórico de la prueba (el gesto, o el canal legado si no
/// hubo gesto); actor, medio y gesto van separados (BEG-088):
/// la terminal es el medio, nunca el gesto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegressionProposal {
    pub canal: String,
    /// Actor del gesto que la prueba repite (BEG-088).
    pub actor: String,
    /// Medio del gesto que la prueba repite (BEG-088).
    pub medio: String,
    /// Gesto que la prueba repite; `None` si el hallazgo no
    /// conservó un gesto único observado.
    pub gesto: Option<String>,
    pub referencia: String,
    pub tarea: String,
    pub descripcion: String,
    pub pasos: Vec<String>,
    pub hallazgo_ensayo: String,
    pub informe: String,
}

/// La prueba de regresión de teclado (BEG-026) que cita todo
/// borrador con hallazgos de ese canal: el escenario descrito de
/// forma ejecutable, sin duplicarlo.
pub fn regression_proposal_beg026() -> RegressionProposal {
    RegressionProposal {
        canal: "teclado".to_string(),
        actor: "operator".to_string(),
        medio: "web".to_string(),
        gesto: Some("teclado".to_string()),
        referencia: REGRESSION_REFERENCE.to_string(),
        tarea: "BEG-026".to_string(),
        descripcion: "Mismo escenario en contexto limpio y aislado (perfil nuevo, sin cookies ni storage heredados) sobre la variante defectuosa (ROJO esperado) y la corregida (VERDE), por el mismo canal de teclado real (Tab hasta el control + Enter): la regresión solo cuenta si la corregida alcanza el control y lo activa por teclado (contador de teclado == 1 y estado «vía teclado»). Un atajo por DOM no es sustituto válido del teclado.".to_string(),
        pasos: vec![
            "Reproducir la variante defectuosa y comprobar ROJO: el control bajo regresión no se alcanza ni se activa por el canal registrado (p. ej. Tab jamás lo enfoca; contador de teclado 0).".to_string(),
            "Aplicar la corrección y repetir el mismo escenario por el mismo canal: comprobar VERDE (el control se alcanza y se activa; contador de teclado 1).".to_string(),
            "Declarar inválido cualquier atajo sin el canal real (p. ej. click programático por DOM): no cuenta como regresión superada.".to_string(),
            format!("Ejecutar el arnés aislado: python3 {REGRESSION_REFERENCE} (informe: {REGRESSION_REPORT})."),
        ],
        hallazgo_ensayo: REGRESSION_TRIAL_FINDING.to_string(),
        informe: REGRESSION_REPORT.to_string(),
    }
}

/// La prueba de regresión propuesta para el gesto observado
/// de un hallazgo (BEG-059, AC#3; BEG-088): cada hallazgo
/// propone repetir SU gesto —mismo actor, mismo medio, mismo
/// gesto material— ejercido de verdad. El teclado en la web
/// cita el escenario BEG-026; la terminal se conserva como
/// medio (gesto de teclado sobre la terminal real); ratón,
/// agente y lector proponen su prueba ejecutable sin citar un
/// arnés que no existe para ellos. Sin gesto observado
/// (`gesto: None`) no hay un único gesto que probar: la prueba
/// lo declara y queda pendiente de identificarlo, nunca verde
/// por defecto.
pub fn regression_proposal_for_gesture(obs: &ObservedGesture) -> RegressionProposal {
    let actor = obs.actor.as_str().to_string();
    let medio = obs.medio.as_str().to_string();
    let gesto = obs.gesto.map(|g| g.as_str().to_string());
    let canal = gesto
        .clone()
        .unwrap_or_else(|| obs.actor.as_str().to_string());
    let base = |descripcion: String, pasos: Vec<String>| RegressionProposal {
        canal: canal.clone(),
        actor: actor.clone(),
        medio: medio.clone(),
        gesto: gesto.clone(),
        referencia: String::new(),
        tarea: String::new(),
        descripcion,
        pasos,
        hallazgo_ensayo: String::new(),
        informe: String::new(),
    };
    match (obs.medio, obs.gesto) {
        (Medium::Web, Some(Gesture::Keyboard)) => regression_proposal_beg026(),
        (Medium::Terminal, Some(Gesture::Keyboard)) => base(
            "Prueba del gesto de teclado por la terminal real (medio terminal, actor persona), en contexto limpio y aislado (sesión nueva, sin estado heredado) sobre la variante defectuosa (ROJO esperado) y la corregida (VERDE): la regresión solo cuenta si la misma secuencia escrita en la terminal alcanza el control y surte efecto en ambas. Un atajo que salte la terminal real (p. ej. invocar la API interna sin pasar por ella) no es sustituto válido.".to_string(),
            vec![
                "Reproducir la variante defectuosa por terminal real (PTY) y comprobar ROJO: escribir en la terminal la secuencia o comando que ejerce la acción y contrastar la salida/estado con lo observado en el hallazgo (la acción no surte efecto).".to_string(),
                "Aplicar la corrección y repetir exactamente la misma secuencia por la misma terminal real: comprobar VERDE (la terminal alcanza el control y la acción se completa con la salida esperada).".to_string(),
                "Declarar inválido cualquier atajo sin la terminal real (p. ej. llamar la función interna directamente): no cuenta como regresión superada.".to_string(),
            ],
        ),
        (_, Some(Gesture::Mouse)) => base(
            "Prueba del gesto de ratón con puntero real, en contexto limpio y aislado sobre la variante defectuosa (ROJO esperado) y la corregida (VERDE): la regresión solo cuenta si el mismo gesto de puntero alcanza el control y lo activa en ambas. Un atajo por DOM (click programático) no es sustituto válido del puntero.".to_string(),
            vec![
                "Reproducir la variante defectuosa con puntero real y comprobar ROJO: mover el puntero hasta el control y hacer clic; contrastar el resultado con lo observado en el hallazgo (el control no se alcanza o no se activa).".to_string(),
                "Aplicar la corrección y repetir el mismo gesto de puntero real: comprobar VERDE (el control se alcanza y se activa con el mismo clic).".to_string(),
                "Declarar inválido cualquier atajo sin puntero real (p. ej. click programático por DOM): no cuenta como regresión superada.".to_string(),
            ],
        ),
        (_, Some(Gesture::AgentTool)) => base(
            "Prueba del gesto agente ejecutando de verdad la acción anunciada por su herramienta, en contexto limpio y aislado sobre la variante defectuosa (ROJO esperado) y la corregida (VERDE): la regresión solo cuenta si la acción anunciada se ejecuta y alcanza el control en ambas. Anunciar sin ejecutar no cuenta como prueba del gesto.".to_string(),
            vec![
                "Reproducir la variante defectuosa por el gesto agente y comprobar ROJO: que la herramienta anuncie y ejecute la misma acción del hallazgo; contrastar el resultado (el control no se alcanza o la acción no surte efecto).".to_string(),
                "Aplicar la corrección y repetir la misma acción ejecutada por el agente: comprobar VERDE (la acción alcanza el control y se completa).".to_string(),
                "Declarar inválido un anuncio sin ejecución: no cuenta como regresión superada.".to_string(),
            ],
        ),
        (_, Some(Gesture::ScreenReader)) => base(
            "Prueba del gesto lector por ese mismo gesto real, en contexto limpio y aislado sobre la variante defectuosa (ROJO esperado) y la corregida (VERDE): la regresión solo cuenta si la misma acción ejercida por el lector alcanza el control en ambas variantes. Un atajo que salte el gesto real no es sustituto válido.".to_string(),
            vec![
                "Reproducir la variante defectuosa ejerciendo la acción por el gesto lector real y comprobar ROJO, contrastando con lo observado en el hallazgo.".to_string(),
                "Aplicar la corrección y repetir la misma acción por el gesto lector real: comprobar VERDE.".to_string(),
                "Declarar inválido cualquier atajo sin el gesto real: no cuenta como regresión superada.".to_string(),
            ],
        ),
        (_, None) => base(
            "Sin gesto observado en el hallazgo no hay un único gesto que repetir: esta prueba queda pendiente de identificar actor, medio y gesto del hallazgo antes de poder contrastar la variante defectuosa (ROJO) y la corregida (VERDE). Ningún atajo sin el gesto real cuenta como regresión superada.".to_string(),
            vec![
                "Identificar el actor, el medio y el gesto observados del hallazgo en la procedencia de este borrador.".to_string(),
                "Reproducir la variante defectuosa con ese gesto real y comprobar ROJO; aplicar la corrección, repetir el mismo gesto y comprobar VERDE.".to_string(),
                "Declarar inválido cualquier atajo sin el gesto real: no cuenta como regresión superada.".to_string(),
            ],
        ),
    }
}

/// Compatibilidad con la entrada histórica por cadena de canal
/// (BEG-059): deriva actor/medio/gesto con la regla única de
/// [`ObservedGesture::from_channel_str`] —en particular, el
/// canal declarado `operator` propone el gesto de teclado en la
/// terminal y la cadena `terminal` se lee como medio— y delega
/// en [`regression_proposal_for_gesture`].
pub fn regression_proposal_for_channel(canal: &str) -> RegressionProposal {
    regression_proposal_for_gesture(&ObservedGesture::from_channel_str(canal))
}

/// Reproducción conservada de un hallazgo dentro del borrador
/// (BEG-059): los pasos autorizados de ese hallazgo, con su
/// identidad y canal. Un hallazgo sin fragmento `reproduccion`
/// autorizado no aporta sección: nada se inventa desde otra
/// procedencia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReproductionSection {
    pub finding_id: String,
    pub canal: String,
    /// Actor, medio y gesto observados del hallazgo (BEG-088),
    /// separados junto a la cadena histórica de canal.
    pub actor: String,
    pub medio: String,
    pub gesto: Option<String>,
    pub pasos: Vec<String>,
}

/// Un borrador de propuesta para el equipo (AC#1): comportamiento
/// esperado y observado, canales, pasos mínimos, evidencia
/// depurada, prueba de regresión propuesta, causa declarada y
/// procedencia de cada hallazgo. Es un borrador local: declara
/// `publicado:false` y `tareas_abiertas:false` siempre, y su
/// entrega exige permiso explícito y el digest aprobado de esta
/// selección final (ver [`deliver`] y [`DraftProposal::digest`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftProposal {
    pub id: String,
    pub titulo: String,
    /// Builds de los hallazgos del borrador (uno salvo la causa
    /// incierta, que tampoco mezcla; la otra versión va aparte).
    pub builds: Vec<String>,
    /// Versiones de la aplicación declaradas por los hallazgos
    /// (`None` si no se declaró alguna; BEG-053). Distintas de
    /// `builds`: otra versión de la aplicación también separa el
    /// borrador y pide revisión (BEG-059).
    pub versiones_app: Vec<Option<String>>,
    /// Canales distintos observados, en orden de procedencia.
    pub canales: Vec<String>,
    /// Condición esperada (fragmento `criterio` autorizado), si
    /// algún hallazgo del borrador la autorizó.
    pub comportamiento_esperado: Option<String>,
    /// Hechos observados (fragmento `hechos` autorizado), si
    /// algún hallazgo del borrador lo autorizó.
    pub comportamiento_observado: Option<FindingFacts>,
    /// Pasos mínimos: la reproducción autorizada o, en su
    /// defecto, el mínimo derivado solo de la procedencia
    /// (caso y paso, siempre presentes).
    pub pasos_minimos: Vec<String>,
    /// Origen de `pasos_minimos`: fragmento autorizado o
    /// procedencia (declarado, nunca silencioso).
    pub pasos_minimos_origen: &'static str,
    pub evidencia_depurada: Vec<EvidenceSection>,
    /// Reproducción autorizada conservada por hallazgo
    /// (BEG-059): la unión entre invocaciones sucesivas no pierde
    /// los pasos de ningún hallazgo del borrador único.
    pub reproducciones: Vec<ReproductionSection>,
    /// Prueba principal del borrador: la del primer canal
    /// presente (compatibilidad con el formato BEG-027, que citaba
    /// siempre el escenario de teclado).
    pub prueba_regresion: RegressionProposal,
    /// Una prueba de regresión por cada canal presente
    /// (`canales`), ejercida por ese canal (BEG-059, AC#3).
    pub pruebas_por_canal: Vec<RegressionProposal>,
    /// Referencias de código mostradas: solo con revisión
    /// coincidente.
    pub referencias_codigo: Vec<CodeRefShown>,
    /// Referencias descartadas (BEG-079): una entrada por
    /// descarte, solo con motivo —el recuento es la longitud—;
    /// jamás mostradas como válidas ni con ruta o revisión.
    pub referencias_codigo_omitidas: Vec<CodeRefOmitted>,
    /// Clase de causa: `confirmada` o `incierta`.
    pub causa_clase: &'static str,
    /// Clave de BEG-013 si la causa está confirmada.
    pub causa_clave: Option<String>,
    /// Procedencia de cada hallazgo conservada en el borrador.
    pub hallazgos: Vec<FindingProvenance>,
    /// `true` cuando el borrador pide revisión antes de entregarse
    /// (causa incierta, otra versión sin fusionar, o falta esperado
    /// u observado autorizado).
    pub requiere_revision: bool,
    pub motivos_revision: Vec<String>,
}

fn strings_json(values: &[String]) -> String {
    let parts: Vec<String> = values.iter().map(|v| json_string(v)).collect();
    format!("[{}]", parts.join(","))
}

fn u64s_json(values: &[u64]) -> String {
    let parts: Vec<String> = values.iter().map(|v| v.to_string()).collect();
    format!("[{}]", parts.join(","))
}

fn hechos_json(h: &FindingFacts) -> String {
    let attribution = match &h.attribution {
        Some(a) => json_string(a),
        None => "null".to_string(),
    };
    let satisfied = match h.evidence_satisfied {
        Some(b) => b.to_string(),
        None => "null".to_string(),
    };
    let hints_before = match h.hints_emitted_before {
        Some(n) => n.to_string(),
        None => "null".to_string(),
    };
    format!(
        "{{\"channel\":{},\"outcome\":{},\"attribution\":{},\"reason\":{},\"evidence_present\":{},\"evidence_satisfied\":{},\"hints_emitted_before\":{},\"hints_emitted\":{},\"actions_emitted\":{},\"blocked_help_requests\":{},\"minimum_evidence_met\":{}}}",
        json_string(&h.channel),
        json_string(&h.outcome),
        attribution,
        json_string(&h.reason),
        strings_json(&h.evidence_present),
        satisfied,
        hints_before,
        h.hints_emitted,
        h.actions_emitted,
        h.blocked_help_requests,
        h.minimum_evidence_met,
    )
}

/// FNV-1a de 64 bits en hex: identidad determinista del borrador
/// sin dependencias (la misma clase de criterio que BEG-025 usa
/// para acuñar identidades en esta máquina).
fn fnv1a_hex(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Una identidad de borrador es segura como nombre de fichero:
/// prefijo `proposal-` y resto `[A-Za-z0-9-]`, sin rutas ni puntos.
pub fn valid_proposal_id(id: &str) -> bool {
    id.len() >= 10
        && id.len() <= 80
        && id.starts_with("proposal-")
        && id[9..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn sorted_findings(findings: &[SavedFinding]) -> Vec<SavedFinding> {
    let mut out = findings.to_vec();
    out.sort_by(|a, b| {
        a.created_at_ms
            .cmp(&b.created_at_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

fn partition_code_refs(
    code_refs: &[CodeRefInput],
    revision_ref: Option<&str>,
) -> (Vec<CodeRefShown>, Vec<CodeRefOmitted>) {
    let mut shown = Vec::new();
    let mut omitted = Vec::new();
    for r in code_refs {
        if revision_ref == Some(r.observed_revision.as_str()) {
            shown.push(CodeRefShown {
                path: r.path.clone(),
                revision: r.observed_revision.clone(),
            });
        } else {
            // BEG-079 (AC#3): el descarte no conserva ruta ni
            // revisión; solo cuenta y declara el motivo.
            omitted.push(CodeRefOmitted {
                motivo: MOTIVE_REVISION_MISMATCH,
            });
        }
    }
    (shown, omitted)
}

fn make_draft(
    findings: &[SavedFinding],
    causa_clase: &'static str,
    causa_clave: Option<String>,
    extra_motivos: &[&str],
    code_refs: &[CodeRefInput],
    revision_ref: Option<&str>,
) -> DraftProposal {
    let ordered = sorted_findings(findings);
    let mut motivos: Vec<String> = extra_motivos.iter().map(|m| m.to_string()).collect();
    let esperado = ordered
        .iter()
        .find_map(|f| f.criterio.clone());
    if esperado.is_none() {
        motivos.push(MOTIVE_MISSING_EXPECTED.to_string());
    }
    let observado = ordered.iter().find_map(|f| f.hechos.clone());
    if observado.is_none() {
        motivos.push(MOTIVE_MISSING_OBSERVED.to_string());
    }
    let (pasos_minimos, pasos_minimos_origen) = match ordered
        .iter()
        .find_map(|f| f.reproduccion.clone())
    {
        Some(steps) => (steps, "fragmento_reproduccion_autorizado"),
        None => {
            let first = &ordered[0];
            (
                vec![
                    format!("Iniciar el caso «{}»", first.journey),
                    format!(
                        "Llegar al paso «{}» y contrastar el resultado con lo observado de este borrador",
                        first.step_id
                    ),
                ],
                "procedencia",
            )
        }
    };
    let mut builds: Vec<String> = Vec::new();
    let mut versiones_app: Vec<Option<String>> = Vec::new();
    let mut canales: Vec<String> = Vec::new();
    for f in &ordered {
        if !builds.contains(&f.build) {
            builds.push(f.build.clone());
        }
        if !versiones_app.contains(&f.app_version) {
            versiones_app.push(f.app_version.clone());
        }
        if !canales.contains(&f.channel) {
            canales.push(f.channel.clone());
        }
    }
    if let Some(h) = &observado {
        if !canales.contains(&h.channel) {
            canales.push(h.channel.clone());
        }
    }
    let hallazgos: Vec<FindingProvenance> = ordered
        .iter()
        .map(FindingProvenance::from_finding)
        .collect();
    let evidencia_depurada: Vec<EvidenceSection> = ordered
        .iter()
        .map(|f| EvidenceSection {
            finding_id: f.id.clone(),
            authorized_fragments: f.authorized_fragments.clone(),
            omitted_fragments: f.omitted_fragments.clone(),
            marcas: f.marcas.clone(),
            pantalla_autorizada: f.pantalla.clone(),
        })
        .collect();
    // Reproducción conservada por hallazgo (BEG-059): solo los
    // pasos que cada hallazgo autorizó; lo omitido no aporta
    // sección y jamás se rellena desde otra procedencia.
    let reproducciones: Vec<ReproductionSection> = ordered
        .iter()
        .filter_map(|f| {
            f.reproduccion.clone().map(|pasos| ReproductionSection {
                finding_id: f.id.clone(),
                canal: f.channel.clone(),
                actor: f.gesto_observado.actor.as_str().to_string(),
                medio: f.gesto_observado.medio.as_str().to_string(),
                gesto: f
                    .gesto_observado
                    .gesto
                    .map(|g| g.as_str().to_string()),
                pasos,
            })
        })
        .collect();
    // Una prueba por gesto observado presente (BEG-059, AC#3;
    // BEG-088): distinta triple actor/medio/gesto, distinta
    // prueba —un teclado en la web y un teclado en la terminal
    // no son el mismo gesto—. La principal es la del primer
    // gesto, como citaba el formato BEG-027. El canal de los
    // hechos observados solo aporta su prueba si ningún
    // hallazgo la traía ya.
    let mut triples: Vec<ObservedGesture> = Vec::new();
    for f in &ordered {
        if !triples.contains(&f.gesto_observado) {
            triples.push(f.gesto_observado);
        }
    }
    if let Some(h) = &observado {
        let obs = ObservedGesture::from_channel_str(&h.channel);
        if !triples.contains(&obs) {
            triples.push(obs);
        }
    }
    let pruebas_por_canal: Vec<RegressionProposal> = triples
        .iter()
        .map(regression_proposal_for_gesture)
        .collect();
    let prueba_regresion = pruebas_por_canal
        .first()
        .cloned()
        .unwrap_or_else(regression_proposal_beg026);
    let (referencias_codigo, referencias_codigo_omitidas) =
        partition_code_refs(code_refs, revision_ref);
    let causa_part = match &causa_clave {
        Some(k) => k.clone(),
        None => format!("causa_incierta:{}", ordered[0].id),
    };
    // Identidad por causa y versión (BEG-059): no incluye los
    // hallazgos de cada invocación, para que A, A+B y B sobre la
    // misma causa y versión confirmadas apunten al mismo
    // borrador; al guardar, el almacén fusiona sin duplicar.
    let app_part: Vec<String> = versiones_app
        .iter()
        .map(|v| v.clone().unwrap_or_default())
        .collect();
    let canonical = format!(
        "{}|{}|{}",
        causa_part,
        builds.join(","),
        app_part.join(",")
    );
    let first = &ordered[0];
    DraftProposal {
        id: format!("proposal-{}", fnv1a_hex(&canonical)),
        titulo: format!("{} — paso {}", first.journey, first.step_id),
        builds,
        versiones_app,
        canales,
        comportamiento_esperado: esperado,
        comportamiento_observado: observado,
        pasos_minimos,
        pasos_minimos_origen,
        evidencia_depurada,
        reproducciones,
        prueba_regresion,
        pruebas_por_canal,
        referencias_codigo,
        referencias_codigo_omitidas,
        causa_clase,
        causa_clave,
        hallazgos,
        requiere_revision: !motivos.is_empty(),
        motivos_revision: motivos,
    }
}

/// Genera los borradores de propuesta desde hallazgos guardados
/// (AC#1, AC#2). Reglas de agrupación (ver cabecera): misma causa
/// confirmada + misma build fusiona en un borrador con todas las
/// procedencias; otra build separa y pide revisión; causa
/// incierta no fusiona y pide revisión. El mismo hallazgo
/// repetido en la entrada se deduplica por identidad.
/// `code_refs` solo se muestran si su revisión coincide con
/// `revision_ref` (DoD).
pub fn build_proposals(
    inputs: &[ProposalInput],
    code_refs: &[CodeRefInput],
    revision_ref: Option<&str>,
) -> Vec<DraftProposal> {
    // Caso repetido: mismo hallazgo dos veces => una sola entrada.
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut unique: Vec<&ProposalInput> = Vec::new();
    for input in inputs {
        if seen.insert(input.finding.id.clone()) {
            unique.push(input);
        }
    }
    // Causas confirmadas presentes en más de una versión: esas
    // versiones no se fusionan (borradores separados que piden
    // revisión). La versión es la pareja build + versión de la
    // aplicación declarada (BEG-059, vocabulario BEG-053).
    let mut versions_by_cause: BTreeMap<String, BTreeSet<(String, Option<String>)>> =
        BTreeMap::new();
    for input in &unique {
        if let CauseClaim::Confirmed(key) = &input.cause {
            versions_by_cause
                .entry(key.as_str())
                .or_default()
                .insert((
                    input.finding.build.clone(),
                    input.finding.app_version.clone(),
                ));
        }
    }
    let multi_version_causes: BTreeSet<String> = versions_by_cause
        .iter()
        .filter(|(_, versions)| versions.len() > 1)
        .map(|(k, _)| k.clone())
        .collect();

    let mut drafts: Vec<DraftProposal> = Vec::new();
    let mut confirmed_order: Vec<(String, String, Option<String>)> = Vec::new();
    let mut confirmed_groups: BTreeMap<
        (String, String, Option<String>),
        Vec<SavedFinding>,
    > = BTreeMap::new();
    for input in &unique {
        match &input.cause {
            CauseClaim::Confirmed(key) => {
                let gkey = (
                    key.as_str(),
                    input.finding.build.clone(),
                    input.finding.app_version.clone(),
                );
                if !confirmed_groups.contains_key(&gkey) {
                    confirmed_order.push(gkey.clone());
                }
                confirmed_groups
                    .entry(gkey)
                    .or_default()
                    .push(input.finding.clone());
            }
            CauseClaim::Uncertain => {
                drafts.push(make_draft(
                    std::slice::from_ref(&input.finding),
                    "incierta",
                    None,
                    &[MOTIVE_UNCERTAIN_CAUSE],
                    code_refs,
                    revision_ref,
                ));
            }
        }
    }
    for gkey in confirmed_order {
        let members = confirmed_groups.remove(&gkey).unwrap_or_default();
        let extra: &[&str] = if multi_version_causes.contains(&gkey.0) {
            &[MOTIVE_OTHER_VERSION]
        } else {
            &[]
        };
        drafts.push(make_draft(
            &members,
            "confirmada",
            Some(gkey.0.clone()),
            extra,
            code_refs,
            revision_ref,
        ));
    }
    drafts
}

impl DraftProposal {
    /// Digest de la selección final (BEG-079, AC#2): huella
    /// determinista de todo el contenido del borrador persistido
    /// —hallazgos, evidencia autorizada (incluido el recorte de
    /// pantalla), canales, referencias mostradas y el recuento y
    /// motivo de las descartadas— calculada sobre el JSON sin el
    /// campo `digest`. Recargar el fichero tras reiniciar y
    /// recalcular da el mismo digest; cualquier cambio en la
    /// selección lo cambia y exige una revisión nueva.
    pub fn digest(&self) -> String {
        fnv1a_hex(&self.render_json("", true))
    }

    /// Digest sobre la forma anterior a BEG-088 (sin los ejes
    /// actor/medio/gesto): solo lo usa la lectura de un fichero
    /// legado para comprobar su digest grabado antes de
    /// regrabarlo ya con los tres ejes.
    fn digest_legado(&self) -> String {
        fnv1a_hex(&self.render_json("", false))
    }

    /// JSON único del borrador: es a la vez el formato persistido
    /// y la exportación. Mantiene identidad y procedencia, solo
    /// incluye evidencia autorizada y declara que es un borrador
    /// local no publicado, sin tareas abiertas. Incluye el
    /// `digest` de la selección final. La entrega exige
    /// permiso explícito y digest aprobado; no ocurre aquí.
    pub fn to_json(&self) -> String {
        let digest = self.digest();
        self.render_json(&format!(",\"digest\":{}", json_string(&digest)), true)
    }

    fn render_json(&self, digest_field: &str, con_gesto: bool) -> String {
        let esperado = match &self.comportamiento_esperado {
            Some(c) => json_string(c),
            None => "null".to_string(),
        };
        let observado = match &self.comportamiento_observado {
            Some(h) => hechos_json(h),
            None => "null".to_string(),
        };
        let evidencia: Vec<String> = self
            .evidencia_depurada
            .iter()
            .map(|e| {
                let marcas = match &e.marcas {
                    Some(ms) => {
                        let parts: Vec<String> = ms
                            .iter()
                            .map(|m| {
                                format!(
                                    "{{\"mark_id\":{},\"frozen_at_ms\":{},\"fact_count\":{},\"dropped_facts\":{},\"complete\":{}}}",
                                    m.mark_id, m.frozen_at_ms, m.fact_count, m.dropped_facts,
                                    m.complete
                                )
                            })
                            .collect();
                        format!("[{}]", parts.join(","))
                    }
                    None => "null".to_string(),
                };
                let pantalla = match &e.pantalla_autorizada {
                    Some(lines) => format!(
                        "{{\"autorizado_por_la_persona\":true,\"lineas\":{}}}",
                        strings_json(lines)
                    ),
                    None => "null".to_string(),
                };
                format!(
                    "{{\"finding_id\":{},\"authorized_fragments\":{},\"omitted_fragments\":{},\"marcas\":{},\"pantalla\":{}}}",
                    json_string(&e.finding_id),
                    fragments_json(&e.authorized_fragments),
                    fragments_json(&e.omitted_fragments),
                    marcas,
                    pantalla,
                )
            })
            .collect();
        fn gesto_opt_json(gesto: &Option<String>) -> String {
            match gesto {
                Some(g) => json_string(g),
                None => "null".to_string(),
            }
        }
        let regresion_json = |p: &RegressionProposal| -> String {
            let pasos: Vec<String> = p.pasos.iter().map(|s| json_string(s)).collect();
            let ejes = if con_gesto {
                format!(
                    ",\"actor\":{},\"medio\":{},\"gesto\":{}",
                    json_string(&p.actor),
                    json_string(&p.medio),
                    gesto_opt_json(&p.gesto)
                )
            } else {
                String::new()
            };
            format!(
                "{{\"canal\":{}{},\"referencia\":{},\"tarea\":{},\"descripcion\":{},\"pasos\":[{}],\"hallazgo_ensayo\":{},\"informe\":{}}}",
                json_string(&p.canal),
                ejes,
                json_string(&p.referencia),
                json_string(&p.tarea),
                json_string(&p.descripcion),
                pasos.join(","),
                json_string(&p.hallazgo_ensayo),
                json_string(&p.informe),
            )
        };
        let regresion = regresion_json(&self.prueba_regresion);
        let pruebas: Vec<String> = self
            .pruebas_por_canal
            .iter()
            .map(regresion_json)
            .collect();
        let versiones_app: Vec<String> = self
            .versiones_app
            .iter()
            .map(|v| match v {
                Some(s) => json_string(s),
                None => "null".to_string(),
            })
            .collect();
        let reproducciones: Vec<String> = self
            .reproducciones
            .iter()
            .map(|r| {
                let ejes = if con_gesto {
                    format!(
                        ",\"actor\":{},\"medio\":{},\"gesto\":{}",
                        json_string(&r.actor),
                        json_string(&r.medio),
                        gesto_opt_json(&r.gesto)
                    )
                } else {
                    String::new()
                };
                format!(
                    "{{\"finding_id\":{},\"canal\":{}{},\"pasos\":{}}}",
                    json_string(&r.finding_id),
                    json_string(&r.canal),
                    ejes,
                    strings_json(&r.pasos)
                )
            })
            .collect();
        let mostradas: Vec<String> = self
            .referencias_codigo
            .iter()
            .map(|r| {
                format!(
                    "{{\"ruta\":{},\"revision\":{},\"revision_coincidente\":true}}",
                    json_string(&r.path),
                    json_string(&r.revision)
                )
            })
            .collect();
        // BEG-079 (AC#3): cada descarte aporta solo motivo (y el
        // total va aparte); jamás su ruta ni su revisión.
        let omitidas: Vec<String> = self
            .referencias_codigo_omitidas
            .iter()
            .map(|r| {
                format!(
                    "{{\"motivo\":{},\"mostrada_como_valida\":false}}",
                    json_string(r.motivo)
                )
            })
            .collect();
        let causa_clave = match &self.causa_clave {
            Some(k) => json_string(k),
            None => "null".to_string(),
        };
        let hallazgos: Vec<String> = self
            .hallazgos
            .iter()
            .map(|h| {
                let ejes = if con_gesto {
                    format!(
                        ",\"actor\":{},\"medio\":{},\"gesto\":{}",
                        json_string(&h.actor),
                        json_string(&h.medio),
                        gesto_opt_json(&h.gesto)
                    )
                } else {
                    String::new()
                };
                format!(
                    "{{\"finding_id\":{},\"build\":{},\"created_at_ms\":{},\"instance\":{},\"journey\":{},\"step_id\":{},\"channel\":{}{},\"mark_ids\":{}}}",
                    json_string(&h.finding_id),
                    json_string(&h.build),
                    h.created_at_ms,
                    json_string(&h.instance),
                    json_string(&h.journey),
                    json_string(&h.step_id),
                    json_string(&h.channel),
                    ejes,
                    u64s_json(&h.mark_ids),
                )
            })
            .collect();
        format!(
            "{{\"schema\":{},\"id\":{}{},\"titulo\":{},\"builds\":{},\"versiones_app\":[{}],\"canales\":{},\"comportamiento_esperado\":{},\"comportamiento_observado\":{},\"pasos_minimos\":{},\"pasos_minimos_origen\":{},\"evidencia_depurada\":[{}],\"reproducciones\":[{}],\"prueba_regresion\":{},\"pruebas_por_canal\":[{}],\"referencias_codigo\":[{}],\"referencias_codigo_omitidas\":[{}],\"referencias_codigo_omitidas_total\":{},\"causa\":{{\"clase\":{},\"clave\":{}}},\"hallazgos\":[{}],\"requiere_revision\":{},\"motivos_revision\":{},\"estado\":{},\"publicado\":false,\"tareas_abiertas\":false,\"entrega\":{{\"permiso_explicito\":false,\"destinos_posibles\":[\"ux-research\",\"backlog\"],\"nota\":{}}}}}",
            json_string(SCHEMA),
            json_string(&self.id),
            digest_field,
            json_string(&self.titulo),
            strings_json(&self.builds),
            versiones_app.join(","),
            strings_json(&self.canales),
            esperado,
            observado,
            strings_json(&self.pasos_minimos),
            json_string(self.pasos_minimos_origen),
            evidencia.join(","),
            reproducciones.join(","),
            regresion,
            pruebas.join(","),
            mostradas.join(","),
            omitidas.join(","),
            self.referencias_codigo_omitidas.len(),
            json_string(self.causa_clase),
            causa_clave,
            hallazgos.join(","),
            self.requiere_revision,
            strings_json(&self.motivos_revision),
            json_string("borrador_local"),
            json_string("Sin permiso explícito no hay entrega, publicación ni escritura: el borrador permanece local hasta que la persona lo revise y autorice un destino."),
        )
    }

    /// Informe Markdown del borrador: mismas secciones que el
    /// JSON (esperado, observado, canales, pasos mínimos,
    /// evidencia depurada, regresión propuesta, referencias solo
    /// con revisión coincidente y procedencia).
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("# Propuesta {}\n\n", self.id));
        out.push_str(&format!("- Título: {}\n", self.titulo));
        out.push_str(&format!("- Digest (selección final): {}\n", self.digest()));
        out.push_str(&format!("- Builds: {}\n", self.builds.join(", ")));
        out.push_str(&format!("- Canales: {}\n", self.canales.join(", ")));
        match &self.causa_clave {
            Some(k) => out.push_str(&format!("- Causa ({}) : {}\n", self.causa_clase, k)),
            None => out.push_str("- Causa (incierta): sin confirmar, sin fusionar\n"),
        }
        if self.requiere_revision {
            out.push_str(&format!(
                "- Requiere revisión antes de entregar: {}\n",
                self.motivos_revision.join(", ")
            ));
        } else {
            out.push_str("- Requiere revisión antes de entregar: no\n");
        }
        out.push_str("\n## Comportamiento esperado\n\n");
        match &self.comportamiento_esperado {
            Some(c) => out.push_str(&format!("{c}\n")),
            None => out.push_str("No autorizado en los hallazgos: omitido, pide revisión.\n"),
        }
        out.push_str("\n## Comportamiento observado\n\n");
        match &self.comportamiento_observado {
            Some(h) => {
                out.push_str(&format!("- Resultado: {}\n", h.outcome));
                out.push_str(&format!("- Canal: {}\n", h.channel));
                match &h.attribution {
                    Some(a) => out.push_str(&format!("- Atribución: {a}\n")),
                    None => out.push_str("- Atribución: sin acreditar\n"),
                }
                out.push_str(&format!("- Motivo: {}\n", h.reason));
                out.push_str(&format!("- Evidencia presente: {}\n", h.evidence_present.join(", ")));
            }
            None => out.push_str("No autorizado en los hallazgos: omitido, pide revisión.\n"),
        }
        out.push_str("\n## Pasos mínimos de reproducción\n\n");
        for (i, s) in self.pasos_minimos.iter().enumerate() {
            out.push_str(&format!("{}. {}\n", i + 1, s));
        }
        out.push_str(&format!(
            "\nOrigen de los pasos: {}.\n",
            self.pasos_minimos_origen
        ));
        out.push_str("\n## Reproducciones conservadas por hallazgo\n\n");
        if self.reproducciones.is_empty() {
            out.push_str("Ningún hallazgo autorizó su reproducción: ninguna sección.\n");
        } else {
            for r in &self.reproducciones {
                out.push_str(&format!(
                    "### Hallazgo {} (canal {}, actor {}, medio {}, gesto {})\n\n",
                    r.finding_id,
                    r.canal,
                    r.actor,
                    r.medio,
                    r.gesto.as_deref().unwrap_or("sin_gesto_observado")
                ));
                for (i, s) in r.pasos.iter().enumerate() {
                    out.push_str(&format!("{}. {}\n", i + 1, s));
                }
                out.push('\n');
            }
        }
        out.push_str("\n## Evidencia depurada\n\n");
        for e in &self.evidencia_depurada {
            let names = |fs: &[crate::findings::Fragment]| {
                fs.iter().map(|f| f.as_str()).collect::<Vec<_>>().join(", ")
            };
            out.push_str(&format!("### Hallazgo {}\n\n", e.finding_id));
            out.push_str(&format!(
                "- Fragmentos autorizados: {}\n",
                names(&e.authorized_fragments)
            ));
            if e.omitted_fragments.is_empty() {
                out.push_str("- Fragmentos omitidos: ninguno\n");
            } else {
                out.push_str(&format!(
                    "- Fragmentos omitidos: {}\n",
                    names(&e.omitted_fragments)
                ));
            }
            match &e.marcas {
                Some(ms) if !ms.is_empty() => {
                    for m in ms {
                        out.push_str(&format!(
                            "- marca {} (congelada en {} ms): {} hechos, {} descartados, completa: {}\n",
                            m.mark_id, m.frozen_at_ms, m.fact_count, m.dropped_facts, m.complete
                        ));
                    }
                }
                Some(_) => out.push_str("- Marcas: sin marcas congeladas autorizadas.\n"),
                None => out.push_str("- Marcas: no autorizadas, omitidas.\n"),
            }
            match &e.pantalla_autorizada {
                Some(lines) => {
                    out.push_str("- Pantalla (contenido autorizado por la persona):\n\n```text\n");
                    for line in lines {
                        out.push_str(&line.replace("```", "'''"));
                        out.push('\n');
                    }
                    out.push_str("```\n");
                }
                None => out.push_str("- Pantalla: no autorizada, omitida.\n"),
            }
        }
        out.push_str("\n## Prueba de regresión propuesta\n\n");
        out.push_str(&format!(
            "Escenario {} ({}): {}\n\n",
            self.prueba_regresion.tarea,
            self.prueba_regresion.referencia,
            self.prueba_regresion.descripcion
        ));
        for (i, s) in self.prueba_regresion.pasos.iter().enumerate() {
            out.push_str(&format!("{}. {}\n", i + 1, s));
        }
        out.push_str(&format!(
            "\nHallazgo de ensayo: {}; informe: {}.\n",
            self.prueba_regresion.hallazgo_ensayo, self.prueba_regresion.informe
        ));
        out.push_str("\n### Pruebas por canal\n\n");
        for p in &self.pruebas_por_canal {
            out.push_str(&format!(
                "#### Canal {} (actor {}, medio {}, gesto {})\n\n",
                p.canal,
                p.actor,
                p.medio,
                p.gesto.as_deref().unwrap_or("sin_gesto_observado")
            ));
            out.push_str(&format!("{}\n\n", p.descripcion));
            for (i, s) in p.pasos.iter().enumerate() {
                out.push_str(&format!("{}. {}\n", i + 1, s));
            }
            out.push('\n');
        }
        out.push_str("\n## Referencias de código\n\n");
        if self.referencias_codigo.is_empty() {
            out.push_str("Ninguna referencia mostrada: solo se muestran las de revisión coincidente.\n");
        } else {
            for r in &self.referencias_codigo {
                out.push_str(&format!("- {} @ {} (revisión coincidente)\n", r.path, r.revision));
            }
        }
        if !self.referencias_codigo_omitidas.is_empty() {
            // BEG-079 (AC#3): solo recuento y motivo; jamás la
            // ruta ni la revisión de una referencia descartada.
            let mut motivos: Vec<&str> = Vec::new();
            for r in &self.referencias_codigo_omitidas {
                if !motivos.contains(&r.motivo) {
                    motivos.push(r.motivo);
                }
            }
            out.push_str(&format!(
                "\nReferencias omitidas (no mostradas como válidas): {} (motivo: {}; sin ruta ni revisión)\n",
                self.referencias_codigo_omitidas.len(),
                motivos.join(", ")
            ));
        }
        out.push_str("\n## Procedencia de los hallazgos\n\n");
        for h in &self.hallazgos {
            out.push_str(&format!(
                "- {} (build {}, caso {}, paso {}, canal {}, actor {}, medio {}, gesto {}, creado {} ms, instancia {})\n",
                h.finding_id,
                h.build,
                h.journey,
                h.step_id,
                h.channel,
                h.actor,
                h.medio,
                h.gesto.as_deref().unwrap_or("sin_gesto_observado"),
                h.created_at_ms,
                h.instance
            ));
        }
        if self.requiere_revision {
            out.push_str(&format!(
                "\nPide revisión: {}.\n",
                self.motivos_revision.join(", ")
            ));
        }
        out.push_str("\n---\nBorrador local generado por Begira desde hallazgos guardados. No se ha publicado ni se ha abierto ninguna tarea; la entrega a ux-research o al flujo Backlog exige permiso explícito y el digest de esta selección final.\n");
        out
    }

    /// Reconstruye el borrador desde su JSON persistido. Solo se
    /// acepta el esquema propio ([`SCHEMA`]) con identidad válida
    /// y referencia de regresión citada; cualquier otra cosa es
    /// un fichero corrupto, nunca un borrador parcial en silencio.
    /// BEG-079: si el fichero trae `digest`, debe coincidir con el
    /// recalculado sobre el contenido —un recorte cambiado en
    /// disco sin regenerar el digest es corrupto, no una revisión
    /// nueva silenciosa—; los ficheros anteriores sin digest se
    /// aceptan y lo acuñan al regrabar. Las referencias omitidas
    /// antiguas (con ruta y revisión) se leen descartando ambos.
    pub fn from_json(text: &str) -> Result<DraftProposal, ProposalError> {
        let corrupt = || ProposalError::Corrupt;
        let value = parse_json(text).map_err(|_| ProposalError::Corrupt)?;
        let obj = value.as_object().ok_or(ProposalError::Corrupt)?;
        if jstr(obj, "schema").as_deref() != Some(SCHEMA) {
            return Err(ProposalError::Corrupt);
        }
        let id = jstr(obj, "id").ok_or_else(corrupt)?;
        if !valid_proposal_id(&id) {
            return Err(ProposalError::Corrupt);
        }
        let origen = jstr(obj, "pasos_minimos_origen").ok_or_else(corrupt)?;
        let pasos_origen: &'static str = match origen.as_str() {
            "fragmento_reproduccion_autorizado" => "fragmento_reproduccion_autorizado",
            "procedencia" => "procedencia",
            _ => return Err(ProposalError::Corrupt),
        };
        let causa_obj = jget(obj, "causa").and_then(|v| v.as_object()).ok_or_else(corrupt)?;
        let causa_clase_raw = jstr(causa_obj, "clase").ok_or_else(corrupt)?;
        let causa_clase: &'static str = match causa_clase_raw.as_str() {
            "confirmada" => "confirmada",
            "incierta" => "incierta",
            _ => return Err(ProposalError::Corrupt),
        };
        let causa_clave = jopt_str(causa_obj, "clave")?;
        let regresion_obj = jget(obj, "prueba_regresion")
            .and_then(|v| v.as_object())
            .ok_or_else(corrupt)?;
        let (prueba_regresion, legado_principal) = jregresion(regresion_obj)?;
        let mut legado = legado_principal;
        // BEG-059 tolerante con ficheros anteriores: sin
        // `pruebas_por_canal` la principal hace de única; sin
        // `reproducciones` ni `versiones_app`, listas vacías.
        let pruebas_por_canal = match jget(obj, "pruebas_por_canal") {
            Some(Json::Arr(items)) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    let (prueba, es_legado) =
                        jregresion(item.as_object().ok_or_else(corrupt)?)?;
                    legado = legado || es_legado;
                    out.push(prueba);
                }
                out
            }
            Some(_) => return Err(ProposalError::Corrupt),
            None => vec![prueba_regresion.clone()],
        };
        let (reproducciones, legado_repro) = jreproducciones(obj)?;
        legado = legado || legado_repro;
        let (hallazgos, legado_hallazgos) = jhallazgos(obj)?;
        legado = legado || legado_hallazgos;
        let draft = DraftProposal {
            id,
            titulo: jstr(obj, "titulo").ok_or_else(corrupt)?,
            builds: jstrs(obj, "builds").ok_or_else(corrupt)?,
            versiones_app: jversiones_app(obj)?,
            canales: jstrs(obj, "canales").ok_or_else(corrupt)?,
            comportamiento_esperado: jopt_str(obj, "comportamiento_esperado")?,
            comportamiento_observado: jhechos(obj)?,
            pasos_minimos: jstrs(obj, "pasos_minimos").ok_or_else(corrupt)?,
            pasos_minimos_origen: pasos_origen,
            evidencia_depurada: jevidencia(obj)?,
            reproducciones,
            prueba_regresion,
            pruebas_por_canal,
            referencias_codigo: jmostradas(obj)?,
            referencias_codigo_omitidas: jomitidas(obj)?,
            causa_clase,
            causa_clave,
            hallazgos,
            requiere_revision: jbool(obj, "requiere_revision").ok_or_else(corrupt)?,
            motivos_revision: jstrs(obj, "motivos_revision").ok_or_else(corrupt)?,
        };
        // BEG-079: el digest persistido, si lo hay, debe ser el
        // de esta selección; sin digest (fichero anterior) se
        // acepta y se acuña al regrabar. BEG-088: un fichero
        // legado sin los tres ejes se contrasta contra su digest
        // sobre la forma anterior (`digest_legado`), nunca contra
        // una aceptación libre: si tampoco coincide, es corrupto.
        match jget(obj, "digest") {
            Some(Json::Str(grabado)) => {
                if *grabado != draft.digest()
                    && !(legado && *grabado == draft.digest_legado())
                {
                    return Err(ProposalError::Corrupt);
                }
            }
            Some(_) => return Err(ProposalError::Corrupt),
            None => {}
        }
        Ok(draft)
    }
}

// ── Acceso tipado al JSON propio (sin dependencias) ──

fn jget<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn jstr(obj: &[(String, Json)], key: &str) -> Option<String> {
    match jget(obj, key) {
        Some(Json::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

fn jbool(obj: &[(String, Json)], key: &str) -> Option<bool> {
    match jget(obj, key) {
        Some(Json::Bool(b)) => Some(*b),
        _ => None,
    }
}

fn jnum_u64(value: &Json) -> Option<u64> {
    match value {
        Json::Num(n) if n.fract() == 0.0 && *n >= 0.0 && *n <= u64::MAX as f64 => Some(*n as u64),
        _ => None,
    }
}

fn ju64(obj: &[(String, Json)], key: &str) -> Option<u64> {
    jget(obj, key).and_then(jnum_u64)
}

fn ju64s(obj: &[(String, Json)], key: &str) -> Option<Vec<u64>> {
    match jget(obj, key) {
        Some(Json::Arr(items)) => items.iter().map(jnum_u64).collect(),
        _ => None,
    }
}

fn jstrs(obj: &[(String, Json)], key: &str) -> Option<Vec<String>> {
    match jget(obj, key) {
        Some(Json::Arr(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Json::Str(s) => out.push(s.clone()),
                    _ => return None,
                }
            }
            Some(out)
        }
        _ => None,
    }
}

fn jfragments(
    obj: &[(String, Json)],
    key: &str,
) -> Option<Vec<crate::findings::Fragment>> {
    jstrs(obj, key).and_then(|names| {
        let mut out = Vec::with_capacity(names.len());
        for name in &names {
            out.push(crate::findings::Fragment::parse(name)?);
        }
        Some(out)
    })
}

fn jopt_str(obj: &[(String, Json)], key: &str) -> Result<Option<String>, ProposalError> {
    match jget(obj, key) {
        Some(Json::Null) | None => Ok(None),
        Some(Json::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(ProposalError::Corrupt),
    }
}

fn jhechos(obj: &[(String, Json)]) -> Result<Option<FindingFacts>, ProposalError> {
    let corrupt = || ProposalError::Corrupt;
    match jget(obj, "comportamiento_observado") {
        Some(Json::Null) | None => Ok(None),
        Some(Json::Obj(h)) => Ok(Some(FindingFacts {
            channel: jstr(h, "channel").ok_or_else(corrupt)?,
            outcome: jstr(h, "outcome").ok_or_else(corrupt)?,
            attribution: jopt_str(h, "attribution")?,
            reason: jstr(h, "reason").ok_or_else(corrupt)?,
            evidence_present: jstrs(h, "evidence_present").ok_or_else(corrupt)?,
            evidence_satisfied: match jget(h, "evidence_satisfied") {
                Some(Json::Null) | None => None,
                Some(Json::Bool(b)) => Some(*b),
                Some(_) => return Err(ProposalError::Corrupt),
            },
            hints_emitted_before: match jget(h, "hints_emitted_before") {
                Some(Json::Null) | None => None,
                Some(v) => Some(jnum_u64(v).ok_or_else(corrupt)?),
            },
            hints_emitted: ju64(h, "hints_emitted").ok_or_else(corrupt)?,
            actions_emitted: ju64(h, "actions_emitted").ok_or_else(corrupt)?,
            blocked_help_requests: ju64(h, "blocked_help_requests").ok_or_else(corrupt)?,
            minimum_evidence_met: jbool(h, "minimum_evidence_met").ok_or_else(corrupt)?,
        })),
        Some(_) => Err(ProposalError::Corrupt),
    }
}

fn jevidencia(obj: &[(String, Json)]) -> Result<Vec<EvidenceSection>, ProposalError> {
    let corrupt = || ProposalError::Corrupt;
    let items = match jget(obj, "evidencia_depurada") {
        Some(Json::Arr(items)) => items,
        _ => return Err(ProposalError::Corrupt),
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let e = item.as_object().ok_or_else(corrupt)?;
        let marcas = match jget(e, "marcas") {
            Some(Json::Null) | None => None,
            Some(Json::Arr(ms)) => {
                let mut parsed = Vec::with_capacity(ms.len());
                for m in ms {
                    let m = m.as_object().ok_or_else(corrupt)?;
                    parsed.push(MarkSummary {
                        mark_id: ju64(m, "mark_id").ok_or_else(corrupt)?,
                        frozen_at_ms: ju64(m, "frozen_at_ms").ok_or_else(corrupt)?,
                        fact_count: ju64(m, "fact_count").ok_or_else(corrupt)? as usize,
                        dropped_facts: ju64(m, "dropped_facts").ok_or_else(corrupt)?,
                        complete: jbool(m, "complete").ok_or_else(corrupt)?,
                    });
                }
                Some(parsed)
            }
            Some(_) => return Err(ProposalError::Corrupt),
        };
        let pantalla = match jget(e, "pantalla") {
            Some(Json::Null) | None => None,
            Some(Json::Obj(p)) => Some(jstrs(p, "lineas").ok_or_else(corrupt)?),
            Some(_) => return Err(ProposalError::Corrupt),
        };
        out.push(EvidenceSection {
            finding_id: jstr(e, "finding_id").ok_or_else(corrupt)?,
            authorized_fragments: jfragments(e, "authorized_fragments")
                .ok_or_else(corrupt)?,
            omitted_fragments: jfragments(e, "omitted_fragments").ok_or_else(corrupt)?,
            marcas,
            pantalla_autorizada: pantalla,
        });
    }
    Ok(out)
}

fn jmostradas(obj: &[(String, Json)]) -> Result<Vec<CodeRefShown>, ProposalError> {
    let corrupt = || ProposalError::Corrupt;
    let items = match jget(obj, "referencias_codigo") {
        Some(Json::Arr(items)) => items,
        _ => return Err(ProposalError::Corrupt),
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let r = item.as_object().ok_or_else(corrupt)?;
        if jbool(r, "revision_coincidente") != Some(true) {
            return Err(ProposalError::Corrupt);
        }
        out.push(CodeRefShown {
            path: jstr(r, "ruta").ok_or_else(corrupt)?,
            revision: jstr(r, "revision").ok_or_else(corrupt)?,
        });
    }
    Ok(out)
}

fn jomitidas(obj: &[(String, Json)]) -> Result<Vec<CodeRefOmitted>, ProposalError> {
    let corrupt = || ProposalError::Corrupt;
    let items = match jget(obj, "referencias_codigo_omitidas") {
        Some(Json::Arr(items)) => items,
        _ => return Err(ProposalError::Corrupt),
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let r = item.as_object().ok_or_else(corrupt)?;
        if jstr(r, "motivo").as_deref() != Some(MOTIVE_REVISION_MISMATCH) {
            return Err(ProposalError::Corrupt);
        }
        // Si la marca está, debe declarar no mostrada; ausente se
        // tolera (el motivo ya la declara descartada).
        if let Some(mostrada) = jbool(r, "mostrada_como_valida") {
            if mostrada {
                return Err(ProposalError::Corrupt);
            }
        }
        // BEG-079 (AC#3): `ruta`/`revision_observada` de ficheros
        // anteriores se descartan al leer —nunca vuelven a
        // entrar en ningún formato ni se regraban—; solo queda
        // el motivo, una vez por referencia descartada.
        out.push(CodeRefOmitted {
            motivo: MOTIVE_REVISION_MISMATCH,
        });
    }
    // El total persistido, si lo hay, debe ser el recuento leído.
    if let Some(total) = ju64(obj, "referencias_codigo_omitidas_total") {
        if total as usize != out.len() {
            return Err(ProposalError::Corrupt);
        }
    }
    Ok(out)
}

/// Parsea los tres ejes actor/medio/gesto de un objeto (BEG-088).
/// Devuelve la triple y si es legado (los tres ejes ausentes, a
/// derivar de la cadena histórica indicada). Un eje presente
/// pero fuera del vocabulario —o solo algunos ejes— es corrupto.
fn jejes(
    obj: &[(String, Json)],
    canal_legado: &str,
) -> Result<(ObservedGesture, bool), ProposalError> {
    let corrupt = || ProposalError::Corrupt;
    match (jget(obj, "actor"), jget(obj, "medio"), jget(obj, "gesto")) {
        (None, None, None) => {
            Ok((ObservedGesture::from_channel_str(canal_legado), true))
        }
        (Some(Json::Str(a)), Some(Json::Str(m)), g) => {
            let actor =
                crate::uat::Channel::parse_actor(a).ok_or_else(corrupt)?;
            let medio = Medium::parse(m).ok_or_else(corrupt)?;
            let gesto = match g {
                Some(Json::Null) => None,
                Some(Json::Str(s)) => {
                    Some(Gesture::parse(s).ok_or_else(corrupt)?)
                }
                _ => return Err(ProposalError::Corrupt),
            };
            Ok((
                ObservedGesture {
                    actor,
                    medio,
                    gesto,
                },
                false,
            ))
        }
        _ => Err(ProposalError::Corrupt),
    }
}

fn gesto_str(obs: &ObservedGesture) -> Option<String> {
    obs.gesto.map(|g| g.as_str().to_string())
}

/// Parsea una prueba de regresión (principal o por gesto). Los
/// ficheros anteriores a BEG-059 no llevan `canal`: se entiende
/// teclado en la web, y su referencia debe ser la del escenario
/// BEG-026, como exigía el formato BEG-027. Un gesto sin arnés
/// citado lleva referencia vacía declarada. Los anteriores a
/// BEG-088 no llevan los tres ejes (`legado = true`): se derivan
/// de `canal`.
fn jregresion(
    obj: &[(String, Json)],
) -> Result<(RegressionProposal, bool), ProposalError> {
    let corrupt = || ProposalError::Corrupt;
    let canal = jstr(obj, "canal").unwrap_or_else(|| "teclado".to_string());
    let referencia = jstr(obj, "referencia").ok_or_else(corrupt)?;
    let (obs, legado) = jejes(obj, &canal)?;
    if obs.medio == Medium::Web
        && obs.gesto == Some(Gesture::Keyboard)
        && referencia != REGRESSION_REFERENCE
    {
        return Err(ProposalError::Corrupt);
    }
    Ok((
        RegressionProposal {
            canal,
            actor: obs.actor.as_str().to_string(),
            medio: obs.medio.as_str().to_string(),
            gesto: gesto_str(&obs),
            referencia,
            tarea: jstr(obj, "tarea").ok_or_else(corrupt)?,
            descripcion: jstr(obj, "descripcion").ok_or_else(corrupt)?,
            pasos: jstrs(obj, "pasos").ok_or_else(corrupt)?,
            hallazgo_ensayo: jstr(obj, "hallazgo_ensayo").unwrap_or_default(),
            informe: jstr(obj, "informe").unwrap_or_default(),
        },
        legado,
    ))
}

fn jversiones_app(obj: &[(String, Json)]) -> Result<Vec<Option<String>>, ProposalError> {
    match jget(obj, "versiones_app") {
        Some(Json::Arr(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Json::Null => out.push(None),
                    Json::Str(s) => out.push(Some(s.clone())),
                    _ => return Err(ProposalError::Corrupt),
                }
            }
            Ok(out)
        }
        Some(_) => Err(ProposalError::Corrupt),
        None => Ok(Vec::new()),
    }
}

fn jreproducciones(
    obj: &[(String, Json)],
) -> Result<(Vec<ReproductionSection>, bool), ProposalError> {
    let corrupt = || ProposalError::Corrupt;
    match jget(obj, "reproducciones") {
        Some(Json::Arr(items)) => {
            let mut out = Vec::with_capacity(items.len());
            let mut legado = false;
            for item in items {
                let r = item.as_object().ok_or_else(corrupt)?;
                let canal = jstr(r, "canal").unwrap_or_default();
                let (obs, es_legado) = jejes(r, &canal)?;
                legado = legado || es_legado;
                out.push(ReproductionSection {
                    finding_id: jstr(r, "finding_id").ok_or_else(corrupt)?,
                    canal,
                    actor: obs.actor.as_str().to_string(),
                    medio: obs.medio.as_str().to_string(),
                    gesto: gesto_str(&obs),
                    pasos: jstrs(r, "pasos").ok_or_else(corrupt)?,
                });
            }
            Ok((out, legado))
        }
        Some(_) => Err(ProposalError::Corrupt),
        None => Ok((Vec::new(), false)),
    }
}

fn jhallazgos(
    obj: &[(String, Json)],
) -> Result<(Vec<FindingProvenance>, bool), ProposalError> {
    let corrupt = || ProposalError::Corrupt;
    let items = match jget(obj, "hallazgos") {
        Some(Json::Arr(items)) => items,
        _ => return Err(ProposalError::Corrupt),
    };
    let mut out = Vec::with_capacity(items.len());
    let mut legado = false;
    for item in items {
        let h = item.as_object().ok_or_else(corrupt)?;
        let channel = jstr(h, "channel").ok_or_else(corrupt)?;
        let (obs, es_legado) = jejes(h, &channel)?;
        legado = legado || es_legado;
        out.push(FindingProvenance {
            finding_id: jstr(h, "finding_id").ok_or_else(corrupt)?,
            build: jstr(h, "build").ok_or_else(corrupt)?,
            created_at_ms: ju64(h, "created_at_ms").ok_or_else(corrupt)?,
            instance: jstr(h, "instance").ok_or_else(corrupt)?,
            journey: jstr(h, "journey").ok_or_else(corrupt)?,
            step_id: jstr(h, "step_id").ok_or_else(corrupt)?,
            channel,
            actor: obs.actor.as_str().to_string(),
            medio: obs.medio.as_str().to_string(),
            gesto: gesto_str(&obs),
            mark_ids: ju64s(h, "mark_ids").ok_or_else(corrupt)?,
        });
    }
    Ok((out, legado))
}

/// Error del almacén local de borradores y de la entrega.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalError {
    /// Identidad mal formada (nunca se resuelve como ruta).
    InvalidId,
    /// No hay borrador con esa identidad en este directorio.
    NotFound(String),
    /// El fichero persistido no se reconoce como borrador.
    Corrupt,
    /// Fallo de lectura/escritura en el directorio local.
    Io(String),
    /// Entrega sin permiso explícito: no hay entrega, publicación
    /// ni escritura alguna (AC#3).
    PermissionRequired,
    /// Entrega con un digest aprobado distinto del de la
    /// selección final persistida (BEG-079, AC#2): lo aprobado ya
    /// no es lo que se entregaría —p. ej. cambió un recorte— y
    /// se requiere una revisión nueva; tampoco hay entrega.
    DigestMismatch,
    /// Destino de entrega desconocido.
    InvalidDestino,
}

impl ProposalError {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProposalError::InvalidId => "invalid_proposal_id",
            ProposalError::NotFound(_) => "proposal_not_found",
            ProposalError::Corrupt => "proposal_corrupt",
            ProposalError::Io(_) => "proposal_store_io",
            ProposalError::PermissionRequired => "permiso_explicito_requerido",
            ProposalError::DigestMismatch => "digest_no_coincide_requiere_revision_nueva",
            ProposalError::InvalidDestino => "invalid_destino",
        }
    }
}

fn add_motive(draft: &mut DraftProposal, motivo: &str) {
    if !draft.motivos_revision.iter().any(|m| m == motivo) {
        draft.motivos_revision.push(motivo.to_string());
    }
    draft.requiere_revision = !draft.motivos_revision.is_empty();
}

/// Versión efectiva para comparar dos borradores de la misma
/// causa: builds y versiones de aplicación declaradas. Un
/// fichero anterior a BEG-059 sin `versiones_app` cuenta como
/// sin declarar (`[None]`), nunca como otra versión distinta.
fn effective_version(draft: &DraftProposal) -> (Vec<String>, Vec<Option<String>>) {
    let app = if draft.versiones_app.is_empty() {
        vec![None]
    } else {
        draft.versiones_app.clone()
    };
    (draft.builds.clone(), app)
}

/// Fusiona `incoming` en `existing` (misma identidad, luego
/// misma causa y versión confirmadas; BEG-059): une
/// procedencias, evidencia, reproducciones y pruebas por canal
/// sin duplicar por identidad de hallazgo o canal, y completa
/// esperado/observado si faltaban. Las referencias de código
/// son de la invocación entrante: una referencia omitida ahí
/// queda fuera del contenido y no se arrastra de la anterior
/// (solo su recuento y motivo, BEG-079).
fn merge_draft_into(existing: &mut DraftProposal, incoming: &DraftProposal) {
    for h in &incoming.hallazgos {
        if !existing.hallazgos.iter().any(|e| e.finding_id == h.finding_id) {
            existing.hallazgos.push(h.clone());
        }
    }
    for e in &incoming.evidencia_depurada {
        if !existing
            .evidencia_depurada
            .iter()
            .any(|x| x.finding_id == e.finding_id)
        {
            existing.evidencia_depurada.push(e.clone());
        }
    }
    for r in &incoming.reproducciones {
        if !existing
            .reproducciones
            .iter()
            .any(|x| x.finding_id == r.finding_id)
        {
            existing.reproducciones.push(r.clone());
        }
    }
    for c in &incoming.canales {
        if !existing.canales.contains(c) {
            existing.canales.push(c.clone());
        }
    }
    for b in &incoming.builds {
        if !existing.builds.contains(b) {
            existing.builds.push(b.clone());
        }
    }
    for v in &incoming.versiones_app {
        if !existing.versiones_app.contains(v) {
            existing.versiones_app.push(v.clone());
        }
    }
    if existing.comportamiento_esperado.is_none() {
        existing.comportamiento_esperado = incoming.comportamiento_esperado.clone();
    }
    if existing.comportamiento_observado.is_none() {
        existing.comportamiento_observado = incoming.comportamiento_observado.clone();
    }
    if existing.pasos_minimos_origen == "procedencia"
        && incoming.pasos_minimos_origen != "procedencia"
    {
        existing.pasos_minimos = incoming.pasos_minimos.clone();
        existing.pasos_minimos_origen = incoming.pasos_minimos_origen;
    }
    for p in &incoming.pruebas_por_canal {
        // BEG-088: la identidad de una prueba es su triple
        // actor/medio/gesto, no solo la cadena `canal`: un
        // teclado en la web y un teclado en la terminal coexisten.
        if !existing.pruebas_por_canal.iter().any(|x| {
            x.canal == p.canal
                && x.actor == p.actor
                && x.medio == p.medio
                && x.gesto == p.gesto
        }) {
            existing.pruebas_por_canal.push(p.clone());
        }
    }
    if let Some(first) = existing.pruebas_por_canal.first() {
        existing.prueba_regresion = first.clone();
    }
    existing.referencias_codigo = incoming.referencias_codigo.clone();
    existing.referencias_codigo_omitidas = incoming.referencias_codigo_omitidas.clone();
    for m in &incoming.motivos_revision {
        if !existing.motivos_revision.contains(m) {
            existing.motivos_revision.push(m.clone());
        }
    }
    if existing.comportamiento_esperado.is_some() {
        existing
            .motivos_revision
            .retain(|m| m != MOTIVE_MISSING_EXPECTED);
    }
    if existing.comportamiento_observado.is_some() {
        existing
            .motivos_revision
            .retain(|m| m != MOTIVE_MISSING_OBSERVED);
    }
    existing.requiere_revision = !existing.motivos_revision.is_empty();
    if let Some(earliest) = existing
        .hallazgos
        .iter()
        .min_by(|a, b| {
            a.created_at_ms
                .cmp(&b.created_at_ms)
                .then_with(|| a.finding_id.cmp(&b.finding_id))
        })
        .cloned()
    {
        existing.titulo = format!("{} — paso {}", earliest.journey, earliest.step_id);
    }
}

/// Almacén local de borradores: un directorio, un fichero
/// `<identidad>.json` por borrador (`0600`, escritura por
/// renombre desde un temporal del mismo directorio), como el
/// almacén de hallazgos de BEG-025 pero para borradores. Guardar
/// el mismo borrador (identidad determinista) sobrescribe su
/// propio fichero: regenerar un caso repetido no lo duplica.
/// Guardar un borrador de la misma causa y versión ya guardado
/// lo actualiza en el mismo fichero fusionando sin duplicar
/// (BEG-059, ver [`merge_draft_into`]).
pub struct ProposalStore {
    dir: PathBuf,
}

impl ProposalStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let _ = std::fs::create_dir_all(&dir);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path_for(&self, id: &str) -> Result<PathBuf, ProposalError> {
        if !valid_proposal_id(id) {
            return Err(ProposalError::InvalidId);
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    /// Persiste el borrador en su propio fichero (temporal +
    /// renombre, como BEG-025). Es la única escritura de este
    /// módulo fuera de memoria, y queda dentro del almacén local.
    fn save_raw(&self, draft: &DraftProposal) -> Result<(), ProposalError> {
        let path = self.path_for(&draft.id)?;
        let tmp = self.dir.join(format!("{}.tmp", draft.id));
        std::fs::write(&tmp, format!("{}\n", draft.to_json()))
            .map_err(|e| ProposalError::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &path).map_err(|e| ProposalError::Io(e.to_string()))
    }

    /// Persiste el borrador actualizando el único de su causa y
    /// versión si ya existe (BEG-059): fusiona sin duplicar en el
    /// mismo fichero. Si el almacén ya guarda otra versión de la
    /// misma causa confirmada, este borrador y aquel piden
    /// revisión por la otra versión, sin mezclarlos jamás. Un
    /// borrador de causa incierta nunca se fusiona con otro.
    /// Devuelve el objeto **ya fusionado y persistido**
    /// (BEG-079, AC#1): es la única representación que debe
    /// mostrarse o entregarse —el entrante puede divergir tras
    /// fusionar (p. ej. llega solo B y lo persistido sigue
    /// siendo A+B)—. Quien guarde varios en lote y necesite el
    /// estado definitivo de todos debe recargar con [`get`]
    /// tras el lote, porque un guardado posterior puede marcar
    /// a un hermano ya guardado como «otra versión».
    pub fn save(&self, draft: &DraftProposal) -> Result<DraftProposal, ProposalError> {
        let mut merged = match self.get(&draft.id) {
            Ok(mut existing) => {
                merge_draft_into(&mut existing, draft);
                existing
            }
            Err(_) => draft.clone(),
        };
        let mut siblings: Vec<DraftProposal> = Vec::new();
        if merged.causa_clase == "confirmada" {
            if let Some(clave) = merged.causa_clave.clone() {
                if let Ok((all, _)) = self.load_all() {
                    for other in all {
                        if other.id == merged.id || other.causa_clase != "confirmada" {
                            continue;
                        }
                        if other.causa_clave.as_deref() != Some(clave.as_str()) {
                            continue;
                        }
                        if effective_version(&other) == effective_version(&merged) {
                            continue;
                        }
                        add_motive(&mut merged, MOTIVE_OTHER_VERSION);
                        if !other
                            .motivos_revision
                            .contains(&MOTIVE_OTHER_VERSION.to_string())
                        {
                            let mut updated = other;
                            add_motive(&mut updated, MOTIVE_OTHER_VERSION);
                            siblings.push(updated);
                        }
                    }
                }
            }
        }
        for sibling in &siblings {
            self.save_raw(sibling)?;
        }
        self.save_raw(&merged)?;
        Ok(merged)
    }

    /// Recupera un borrador por identidad.
    pub fn get(&self, id: &str) -> Result<DraftProposal, ProposalError> {
        let path = self.path_for(id)?;
        let text = std::fs::read_to_string(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ProposalError::NotFound(id.to_string())
            } else {
                ProposalError::Io(e.to_string())
            }
        })?;
        DraftProposal::from_json(&text)
    }

    /// Todos los borradores del directorio, ordenados por
    /// identidad, más el conteo de ficheros no reconocidos.
    pub fn load_all(&self) -> Result<(Vec<DraftProposal>, usize), ProposalError> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
            Err(e) => return Err(ProposalError::Io(e.to_string())),
        };
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| ProposalError::Io(e.to_string()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("proposal-") && name.ends_with(".json") {
                names.push(name);
            }
        }
        names.sort();
        let mut drafts = Vec::new();
        let mut corrupt = 0usize;
        for name in names {
            let id = &name[..name.len() - ".json".len()];
            match self.get(id) {
                Ok(d) => drafts.push(d),
                Err(_) => corrupt += 1,
            }
        }
        drafts.sort_by(|a, b| a.id.cmp(&b.id));
        Ok((drafts, corrupt))
    }
}

/// Destino de entrega autorizado (AC#3): etiquetas del paquete de
/// entrega, nunca escrituras de este módulo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destino {
    UxResearch,
    Backlog,
}

impl Destino {
    pub fn as_str(self) -> &'static str {
        match self {
            Destino::UxResearch => "ux-research",
            Destino::Backlog => "backlog",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ux-research" => Some(Destino::UxResearch),
            "backlog" => Some(Destino::Backlog),
            _ => None,
        }
    }
}

/// Paquete de entrega en memoria: el borrador revisado listo
/// para que el flujo destino (ux-research o el flujo Backlog
/// autorizado) lo reciba. Begira no publica ni abre tareas al
/// construirlo: declara `publicado:false` y
/// `tareas_abiertas:false` siempre, y no escribe ningún fichero.
/// `borrador_digest` es el digest de la selección final
/// entregada, repetido junto al paquete para cotejarlo con el
/// aprobado sin reabrir el borrador (BEG-079).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handoff {
    pub destino: Destino,
    pub propuesta_id: String,
    pub borrador_digest: String,
    pub borrador_json: String,
    pub borrador_markdown: String,
}

impl Handoff {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"destino\":{},\"propuesta_id\":{},\"borrador_digest\":{},\"digest\":{},\"permiso_explicito\":true,\"publicado\":false,\"tareas_abiertas\":false,\"borrador\":{},\"borrador_markdown\":{}}}",
            json_string(self.destino.as_str()),
            json_string(&self.propuesta_id),
            json_string(&self.borrador_digest),
            json_string(&self.borrador_digest),
            self.borrador_json,
            json_string(&self.borrador_markdown),
        )
    }
}

/// Entrega un borrador revisado a un destino autorizado (AC#3,
/// BEG-079). Sin permiso explícito:
/// [`ProposalError::PermissionRequired`] y cero efectos (ni
/// publicación, ni escritura, ni llamada externa). Con permiso
/// pero con un `digest_aprobado` distinto del digest de la
/// selección final del borrador recibido:
/// [`ProposalError::DigestMismatch`] —lo aprobado ya no es
/// esto; si cambió un recorte u otro contenido, toca revisión
/// nueva— y tampoco entrega nada. Solo con permiso y digest
/// coincidente devuelve el paquete en memoria para el flujo
/// destino; la publicación, si ocurre, es posterior y ajena a
/// este módulo. El borrador recibido debe ser el persistido
/// (ver [`ProposalStore::save`] y [`ProposalStore::get`]).
pub fn deliver(
    draft: &DraftProposal,
    destino: Destino,
    permiso_explicito: bool,
    digest_aprobado: &str,
) -> Result<Handoff, ProposalError> {
    if !permiso_explicito {
        return Err(ProposalError::PermissionRequired);
    }
    let digest = draft.digest();
    if digest_aprobado != digest {
        return Err(ProposalError::DigestMismatch);
    }
    Ok(Handoff {
        destino,
        propuesta_id: draft.id.clone(),
        borrador_digest: digest,
        borrador_json: draft.to_json(),
        borrador_markdown: draft.to_markdown(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::{Fragment, ALL_FRAGMENTS};

    const SENTINEL: &str = "BEG027-SENTINEL-51aa-no-autorizado";

    fn hechos(channel: &str) -> FindingFacts {
        FindingFacts {
            channel: channel.to_string(),
            outcome: "failure".to_string(),
            attribution: Some("autonomous".to_string()),
            reason: "screen_contradicts_condition".to_string(),
            evidence_present: vec!["screen".to_string()],
            evidence_satisfied: Some(false),
            hints_emitted_before: Some(0),
            hints_emitted: 0,
            actions_emitted: 0,
            blocked_help_requests: 0,
            minimum_evidence_met: false,
        }
    }

    fn finding(
        id: &str,
        build: &str,
        channel: &str,
        step_id: &str,
        created_at_ms: u64,
        authorized: &[Fragment],
    ) -> SavedFinding {
        let has = |f: Fragment| authorized.contains(&f);
        let omitted: Vec<Fragment> = ALL_FRAGMENTS
            .iter()
            .copied()
            .filter(|f| !authorized.contains(f))
            .collect();
        SavedFinding {
            id: id.to_string(),
            build: build.to_string(),
            app_version: None,
            created_at_ms,
            instance: "inst-test".to_string(),
            journey: "locate-project".to_string(),
            step_id: step_id.to_string(),
            channel: channel.to_string(),
            gesto_observado: ObservedGesture::from_channel_str(channel),
            silent: false,
            mark_ids: vec![7],
            authorized_fragments: authorized.to_vec(),
            omitted_fragments: omitted,
            pantalla_lineas_no_guardadas: if has(Fragment::Pantalla) { 0 } else { 3 },
            criterio: has(Fragment::Criterio)
                .then(|| "la pantalla muestra la carpeta del proyecto".to_string()),
            hechos: has(Fragment::Hechos).then(|| hechos(channel)),
            hipotesis: has(Fragment::Hipotesis)
                .then(|| vec!["condition_contradicted_unconfirmed".to_string()]),
            reproduccion: has(Fragment::Reproduccion).then(|| {
                vec![
                    format!("Iniciar el caso en el canal {channel}"),
                    format!("Llegar al paso «{step_id}»"),
                ]
            }),
            marcas: has(Fragment::Marcas).then(|| {
                vec![MarkSummary {
                    mark_id: 7,
                    frozen_at_ms: 123_456,
                    fact_count: 3,
                    dropped_facts: 0,
                    complete: true,
                }]
            }),
            // La pantalla no autorizada ni siquiera existe en el
            // hallazgo persistido, como en BEG-025.
            pantalla: has(Fragment::Pantalla)
                .then(|| vec![format!("linea con {SENTINEL}")]),
            pantalla_truncada: false,
        }
    }

    fn full(id: &str, build: &str, channel: &str, step: &str, created: u64) -> SavedFinding {
        finding(
            id,
            build,
            channel,
            step,
            created,
            &[
                Fragment::Criterio,
                Fragment::Hechos,
                Fragment::Hipotesis,
                Fragment::Reproduccion,
                Fragment::Marcas,
            ],
        )
    }

    fn confirmed() -> CauseClaim {
        CauseClaim::from_key(FindingKey::Shared {
            rule: "inspector:btn".to_string(),
            component: "exportar-png".to_string(),
            variant: None,
        })
    }

    #[test]
    fn draft_contains_expected_observed_channel_steps_evidence_and_regression() {
        let f = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let drafts = build_proposals(
            &[ProposalInput {
                finding: f,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        assert_eq!(drafts.len(), 1);
        let d = &drafts[0];
        assert!(!d.requiere_revision, "causa confirmada con todo: {:?}", d.motivos_revision);
        assert_eq!(
            d.comportamiento_esperado.as_deref(),
            Some("la pantalla muestra la carpeta del proyecto")
        );
        assert_eq!(d.comportamiento_observado.as_ref().unwrap().outcome, "failure");
        assert_eq!(d.canales, vec!["teclado".to_string()]);
        assert_eq!(d.pasos_minimos_origen, "fragmento_reproduccion_autorizado");
        assert_eq!(d.pasos_minimos.len(), 2);
        let json = d.to_json();
        for needle in [
            "\"comportamiento_esperado\":\"la pantalla muestra la carpeta del proyecto\"",
            "\"comportamiento_observado\":{",
            "\"canales\":[\"teclado\"]",
            "\"pasos_minimos\":[",
            "\"evidencia_depurada\":[{",
            "\"mark_id\":7",
            "\"prueba_regresion\":{",
            "\"tarea\":\"BEG-026\"",
            "\"referencia\":\"lab/026-regresion/run_regression.py\"",
            "\"publicado\":false",
            "\"tareas_abiertas\":false",
            "\"permiso_explicito\":false",
        ] {
            assert!(json.contains(needle), "falta {needle}: {json}");
        }
        let md = d.to_markdown();
        for needle in [
            "## Comportamiento esperado",
            "## Comportamiento observado",
            "## Pasos mínimos de reproducción",
            "## Evidencia depurada",
            "## Prueba de regresión propuesta",
            "No se ha publicado ni se ha abierto ninguna tarea",
        ] {
            assert!(md.contains(needle), "falta {needle} en markdown: {md}");
        }
        // El centinela no autorizado no aparece en ningún formato.
        assert!(!json.contains(SENTINEL), "centinela en json: {json}");
        assert!(!md.contains(SENTINEL), "centinela en md: {md}");
        assert!(json.contains("\"pantalla\":null"), "omitida declarada: {json}");
        // BEG-079: el digest de la selección final viaja en ambos
        // formatos y sobrevive a la recarga (reinicio).
        assert!(
            json.contains(&format!("\"digest\":\"{}\"", d.digest())),
            "digest en json: {json}"
        );
        assert!(
            md.contains(&format!("Digest (selección final): {}", d.digest())),
            "digest en markdown: {md}"
        );
        // Ida y vuelta por el almacén (reinicio).
        let loaded = DraftProposal::from_json(&json).unwrap();
        assert_eq!(loaded, *d, "ida y vuelta del borrador");
        assert_eq!(loaded.digest(), d.digest(), "digest estable tras reiniciar");
        assert_eq!(loaded.to_json(), json, "json recargado idéntico al persistido");
    }

    #[test]
    fn two_views_same_confirmed_cause_merge_with_both_provenances() {
        let a = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let b = full("finding-222-2-0", "0.1.0", "raton", "exportar", 200);
        let drafts = build_proposals(
            &[
                ProposalInput {
                    finding: a,
                    cause: confirmed(),
                },
                ProposalInput {
                    finding: b,
                    cause: confirmed(),
                },
            ],
            &[],
            None,
        );
        assert_eq!(drafts.len(), 1, "misma causa confirmada y build: una propuesta");
        let d = &drafts[0];
        assert!(!d.requiere_revision, "{:?}", d.motivos_revision);
        assert_eq!(d.hallazgos.len(), 2, "ambas procedencias conservadas");
        assert_eq!(d.hallazgos[0].finding_id, "finding-111-1-0");
        assert_eq!(d.hallazgos[1].finding_id, "finding-222-2-0");
        assert_eq!(d.canales, vec!["teclado".to_string(), "raton".to_string()]);
        let json = d.to_json();
        assert!(json.contains("finding-111-1-0") && json.contains("finding-222-2-0"), "{json}");
        assert!(json.contains("\"clase\":\"confirmada\""), "{json}");
    }

    #[test]
    fn repeated_same_finding_does_not_duplicate_proposal() {
        let f = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let inputs = vec![
            ProposalInput {
                finding: f.clone(),
                cause: confirmed(),
            },
            ProposalInput {
                finding: f.clone(),
                cause: confirmed(),
            },
        ];
        let drafts = build_proposals(&inputs, &[], None);
        assert_eq!(drafts.len(), 1, "entrada repetida: un borrador");
        assert_eq!(drafts[0].hallazgos.len(), 1, "sin procedencia duplicada");
        // Y regenerar+guardar dos veces el mismo caso deja un
        // solo fichero (identidad determinista) en el almacén.
        let again = build_proposals(&inputs[..1], &[], None);
        assert_eq!(again[0].id, drafts[0].id, "identidad determinista");
        let dir = std::env::temp_dir().join(format!("begira-proposal-rep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProposalStore::new(&dir);
        store.save(&drafts[0]).unwrap();
        store.save(&again[0]).unwrap();
        let (all, corrupt) = store.load_all().unwrap();
        assert_eq!(all.len(), 1, "un solo borrador persistido");
        assert_eq!(corrupt, 0);
        assert_eq!(all[0], drafts[0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_version_separates_and_asks_review() {
        let a = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let b = full("finding-222-2-0", "0.2.0", "teclado", "exportar", 200);
        let drafts = build_proposals(
            &[
                ProposalInput {
                    finding: a,
                    cause: confirmed(),
                },
                ProposalInput {
                    finding: b,
                    cause: confirmed(),
                },
            ],
            &[],
            None,
        );
        assert_eq!(drafts.len(), 2, "otra versión: borradores separados, sin fusionar");
        for d in &drafts {
            assert!(d.requiere_revision, "pide revisión: {}", d.id);
            assert!(
                d.motivos_revision.contains(&MOTIVE_OTHER_VERSION.to_string()),
                "{:?}",
                d.motivos_revision
            );
            assert_eq!(d.hallazgos.len(), 1);
        }
        assert_ne!(drafts[0].id, drafts[1].id);
        assert!(drafts[0].to_markdown().contains("Pide revisión"), "markdown lo declara");
    }

    #[test]
    fn uncertain_cause_never_merges_and_asks_review() {
        let a = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let b = full("finding-222-2-0", "0.1.0", "teclado", "exportar", 200);
        let drafts = build_proposals(
            &[
                ProposalInput {
                    finding: a,
                    cause: CauseClaim::Uncertain,
                },
                ProposalInput {
                    finding: b,
                    cause: CauseClaim::Uncertain,
                },
            ],
            &[],
            None,
        );
        assert_eq!(drafts.len(), 2, "incierta: sin fusionar jamás");
        for d in &drafts {
            assert!(d.requiere_revision);
            assert!(d.motivos_revision.contains(&MOTIVE_UNCERTAIN_CAUSE.to_string()));
            assert_eq!(d.causa_clase, "incierta");
            assert_eq!(d.causa_clave, None);
        }
        // Una clave sin componente confirmado (BEG-013 sin
        // fusionar) se degrada a incierta.
        let degraded = CauseClaim::from_key(FindingKey::Unshared {
            attempt_id: "intento-1".to_string(),
        });
        assert_eq!(degraded, CauseClaim::Uncertain);
    }

    #[test]
    fn code_reference_only_shown_when_revision_matches() {
        let f = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let refs = vec![
            CodeRefInput {
                path: "src/exportar.rs".to_string(),
                observed_revision: "abc123".to_string(),
            },
            CodeRefInput {
                path: "src/otra.rs".to_string(),
                observed_revision: "vieja99".to_string(),
            },
        ];
        let drafts = build_proposals(
            &[ProposalInput {
                finding: f.clone(),
                cause: confirmed(),
            }],
            &refs,
            Some("abc123"),
        );
        let d = &drafts[0];
        assert_eq!(d.referencias_codigo.len(), 1, "solo la coincidente se muestra");
        assert_eq!(d.referencias_codigo[0].path, "src/exportar.rs");
        assert_eq!(d.referencias_codigo_omitidas.len(), 1);
        assert_eq!(d.referencias_codigo_omitidas[0].motivo, MOTIVE_REVISION_MISMATCH);
        let json = d.to_json();
        // BEG-079 (AC#3): la descartada jamás aparece como
        // válida y no reproduce ni su ruta ni su revisión en
        // ningún formato; solo aporta recuento y motivo.
        assert!(json.contains("\"mostrada_como_valida\":false"), "{json}");
        assert!(json.contains("\"revision_coincidente\":true"), "{json}");
        assert!(
            json.contains("\"referencias_codigo_omitidas_total\":1"),
            "recuento de descartadas en json: {json}"
        );
        assert!(
            json.contains("\"motivo\":\"revision_no_coincide\""),
            "motivo de descartada en json: {json}"
        );
        assert!(!json.contains("src/otra.rs"), "ruta descartada en json: {json}");
        assert!(!json.contains("vieja99"), "revisión descartada en json: {json}");
        let md = d.to_markdown();
        assert!(md.contains("src/exportar.rs @ abc123 (revisión coincidente)"), "{md}");
        assert!(
            md.contains("Referencias omitidas (no mostradas como válidas): 1 (motivo: revision_no_coincide; sin ruta ni revisión)"),
            "recuento y motivo en markdown: {md}"
        );
        assert!(!md.contains("src/otra.rs"), "ruta descartada en markdown: {md}");
        assert!(!md.contains("vieja99"), "revisión descartada en markdown: {md}");
        // Tampoco en el paquete de entrega, que embebe ambos.
        let h = deliver(d, Destino::UxResearch, true, &d.digest()).unwrap();
        assert!(!h.to_json().contains("src/otra.rs"), "ruta descartada en paquete: {}", h.to_json());
        assert!(!h.to_json().contains("vieja99"), "revisión descartada en paquete: {}", h.to_json());
        // Sin revisión de contraste: ninguna se muestra.
        let no_ref = build_proposals(
            &[ProposalInput {
                finding: f,
                cause: confirmed(),
            }],
            &refs,
            None,
        );
        assert!(no_ref[0].referencias_codigo.is_empty(), "sin contraste no se muestra nada");
        assert_eq!(no_ref[0].referencias_codigo_omitidas.len(), 2);
        let json2 = no_ref[0].to_json();
        assert!(
            json2.contains("\"referencias_codigo_omitidas_total\":2"),
            "sin contraste: recuento en json: {json2}"
        );
        assert!(!json2.contains("src/exportar.rs"), "sin contraste json: {json2}");
        assert!(!json2.contains("vieja99"), "sin contraste json: {json2}");
    }

    // BEG-079 (AC#3, reinicio): un fichero anterior que todavía
    // reproduce ruta y revisión de la descartada se lee sin
    // ellas —solo recuento y motivo— y al regrabar no vuelven.
    #[test]
    fn legacy_omitted_reference_loads_without_path_or_revision() {
        let f = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let d = one(
            &[ProposalInput {
                finding: f,
                cause: confirmed(),
            }],
            &[CodeRefInput {
                path: "src/legado.rs".to_string(),
                observed_revision: "vieja-legado".to_string(),
            }],
            Some("nueva"),
        );
        assert_eq!(d.referencias_codigo_omitidas.len(), 1);
        let actual = d.to_json();
        // Forma anterior a BEG-079, sin campo digest ni total.
        let legado = actual
            .replace(
                &format!("\"digest\":\"{}\"", d.digest()),
                "\"legado_sin_digest\":true")
            .replace(
                "{\"motivo\":\"revision_no_coincide\",\"mostrada_como_valida\":false}",
                "{\"ruta\":\"src/legado.rs\",\"revision_observada\":\"vieja-legado\",\"motivo\":\"revision_no_coincide\",\"mostrada_como_valida\":false}")
            .replace(",\"referencias_codigo_omitidas_total\":1", "");
        assert!(legado.contains("src/legado.rs"), "preparación legado: {legado}");
        let loaded = DraftProposal::from_json(&legado).unwrap();
        assert_eq!(loaded.referencias_codigo_omitidas.len(), 1, "recuento conservado");
        assert_eq!(
            loaded.referencias_codigo_omitidas[0].motivo,
            MOTIVE_REVISION_MISMATCH,
            "motivo conservado"
        );
        let regrabado = loaded.to_json();
        assert!(!regrabado.contains("src/legado.rs"), "ruta legado regrabada: {regrabado}");
        assert!(!regrabado.contains("vieja-legado"), "revisión legado regrabada: {regrabado}");
        assert!(
            regrabado.contains("\"referencias_codigo_omitidas_total\":1"),
            "recuento regrabado: {regrabado}"
        );
        assert_eq!(
            DraftProposal::from_json(&regrabado).unwrap().digest(),
            loaded.digest(),
            "digest estable del fichero legado regrabado"
        );
    }

    #[test]
    fn missing_authorized_expected_or_observed_asks_review() {
        let f = finding(
            "finding-111-1-0",
            "0.1.0",
            "teclado",
            "exportar",
            100,
            &[Fragment::Marcas],
        );
        let drafts = build_proposals(
            &[ProposalInput {
                finding: f,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        let d = &drafts[0];
        assert!(d.requiere_revision);
        assert!(d.motivos_revision.contains(&MOTIVE_MISSING_EXPECTED.to_string()));
        assert!(d.motivos_revision.contains(&MOTIVE_MISSING_OBSERVED.to_string()));
        assert_eq!(d.comportamiento_esperado, None);
        // Los pasos mínimos se derivan solo de la procedencia y
        // el origen queda declarado.
        assert_eq!(d.pasos_minimos_origen, "procedencia");
        assert_eq!(d.pasos_minimos.len(), 2);
        let json = d.to_json();
        assert!(!json.contains(SENTINEL), "{json}");
        assert!(json.contains("\"comportamiento_esperado\":null"), "{json}");
    }

    #[test]
    fn authorized_pantalla_enters_marked_unauthorized_never() {
        // Autorizada en el hallazgo: entra marcada como tal.
        let with = finding(
            "finding-111-1-0",
            "0.1.0",
            "teclado",
            "exportar",
            100,
            &[Fragment::Criterio, Fragment::Hechos, Fragment::Pantalla],
        );
        let d = build_proposals(
            &[ProposalInput {
                finding: with,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        let json = d[0].to_json();
        assert!(json.contains(SENTINEL), "autorizado sí entra: {json}");
        assert!(json.contains("\"autorizado_por_la_persona\":true"), "{json}");
        // No autorizada: ausente en JSON y Markdown (ya cubierto
        // en el primer test, aquí con el hallazgo mínimo).
        let without = finding(
            "finding-222-2-0",
            "0.1.0",
            "teclado",
            "exportar",
            100,
            &[Fragment::Hechos],
        );
        let d2 = build_proposals(
            &[ProposalInput {
                finding: without,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        assert!(!d2[0].to_json().contains(SENTINEL));
        assert!(!d2[0].to_markdown().contains(SENTINEL));
    }

    #[test]
    fn deliver_requires_explicit_permission_and_writes_nothing() {
        let f = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let d = build_proposals(
            &[ProposalInput {
                finding: f,
                cause: confirmed(),
            }],
            &[],
            None,
        )
        .into_iter()
        .next()
        .unwrap();
        let dir = std::env::temp_dir().join(format!("begira-proposal-del-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProposalStore::new(&dir);
        store.save(&d).unwrap();
        let before = std::fs::read_dir(&dir).unwrap().count();
        // Sin permiso: error declarado y cero escrituras nuevas,
        // incluso trayendo el digest correcto.
        let denied = deliver(&d, Destino::UxResearch, false, &d.digest());
        assert_eq!(denied.unwrap_err(), ProposalError::PermissionRequired);
        assert_eq!(
            ProposalError::PermissionRequired.as_str(),
            "permiso_explicito_requerido"
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), before, "sin permiso no escribe");
        // BEG-079 (AC#2): con permiso pero digest aprobado
        // distinto, no entrega: se requiere revisión nueva.
        let stale = deliver(&d, Destino::UxResearch, true, "digest-no-aprobado");
        assert_eq!(stale.unwrap_err(), ProposalError::DigestMismatch);
        assert_eq!(
            ProposalError::DigestMismatch.as_str(),
            "digest_no_coincide_requiere_revision_nueva"
        );
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            before,
            "con digest no coincidente tampoco escribe"
        );
        // Con permiso y digest de la selección final: paquete
        // para ux-research y para backlog, sin publicar ni abrir
        // tareas, sin tocar el almacén, cotejable por digest.
        for destino in [Destino::UxResearch, Destino::Backlog] {
            let h = deliver(&d, destino, true, &d.digest()).unwrap();
            assert_eq!(h.propuesta_id, d.id);
            assert_eq!(h.borrador_digest, d.digest(), "digest del paquete");
            let json = h.to_json();
            assert!(json.contains(&format!("\"destino\":\"{}\"", destino.as_str())), "{json}");
            assert!(json.contains("\"permiso_explicito\":true"), "{json}");
            assert!(json.contains("\"publicado\":false"), "{json}");
            assert!(json.contains("\"tareas_abiertas\":false"), "{json}");
            assert!(
                json.contains(&format!("\"borrador_digest\":\"{}\"", d.digest())),
                "digest de lote en paquete: {json}"
            );
            assert!(
                json.contains(&format!("\"digest\":\"{}\"", d.digest())),
                "digest del borrador en paquete: {json}"
            );
            assert!(json.contains("\"borrador\":{"), "{json}");
            assert_eq!(
                h.borrador_json, d.to_json(),
                "el paquete embebe exactamente el borrador aprobado"
            );
            assert_eq!(
                h.borrador_markdown, d.to_markdown(),
                "el paquete embebe exactamente el Markdown aprobado"
            );
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), before, "entregar tampoco escribe ficheros");
        assert_eq!(Destino::parse("ux-research"), Some(Destino::UxResearch));
        assert_eq!(Destino::parse("backlog"), Some(Destino::Backlog));
        assert_eq!(Destino::parse("issues"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_store(tag: &str) -> (std::path::PathBuf, ProposalStore) {
        let dir = std::env::temp_dir()
            .join(format!("begira-proposal-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProposalStore::new(&dir);
        (dir, store)
    }

    fn one(
        inputs: &[ProposalInput],
        refs: &[CodeRefInput],
        rev: Option<&str>,
    ) -> DraftProposal {
        let drafts = build_proposals(inputs, refs, rev);
        assert_eq!(drafts.len(), 1, "se esperaba un solo borrador: {drafts:?}");
        drafts.into_iter().next().unwrap()
    }

    // BEG-059 (AC#1): tres invocaciones sucesivas sobre la misma
    // causa y versión confirmadas —A, luego A+B, luego B— conservan
    // UN solo borrador con las reproducciones de ambos hallazgos,
    // sin fragmentar ni duplicar.
    #[test]
    fn successive_invocations_keep_single_draft_with_all_reproductions() {
        let a = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let b = full("finding-222-2-0", "0.1.0", "terminal", "exportar", 200);
        let (dir, store) = temp_store("beg059-succ");
        let d_a = one(
            &[ProposalInput {
                finding: a.clone(),
                cause: confirmed(),
            }],
            &[],
            None,
        );
        let saved_a = store.save(&d_a).unwrap();
        assert_eq!(saved_a, d_a, "tras A, lo devuelto al guardar es lo persistido");
        let d_ab = one(
            &[
                ProposalInput {
                    finding: a.clone(),
                    cause: confirmed(),
                },
                ProposalInput {
                    finding: b.clone(),
                    cause: confirmed(),
                },
            ],
            &[],
            None,
        );
        let saved_ab = store.save(&d_ab).unwrap();
        assert_eq!(saved_ab, d_ab, "tras A+B, lo devuelto al guardar es lo persistido");
        let d_b = one(
            &[ProposalInput {
                finding: b,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        // BEG-079 (AC#1): el entrante B solo diverge del
        // persistido A+B; lo correcto es lo que devuelve
        // `save` (y lo que hay que mostrar/entregar).
        assert_ne!(d_b.hallazgos.len(), 2, "el entrante B trae un solo hallazgo");
        let saved_b = store.save(&d_b).unwrap();
        assert_eq!(
            saved_b.hallazgos.len(),
            2,
            "tras guardar B, lo devuelto representa A+B persistido, no el entrante"
        );
        assert_eq!(saved_b, saved_ab, "guardar B no pierde lo fusionado de A+B");
        assert_eq!(d_ab.id, d_a.id, "identidad estable A frente a A+B");
        assert_eq!(d_b.id, d_a.id, "identidad estable A frente a B");
        let (all, corrupt) = store.load_all().unwrap();
        assert_eq!(corrupt, 0);
        assert_eq!(all.len(), 1, "tres invocaciones sucesivas: un solo borrador");
        let d = &all[0];
        assert_eq!(d.hallazgos.len(), 2, "ambas procedencias, sin duplicar");
        let json = d.to_json();
        for needle in [
            "finding-111-1-0",
            "finding-222-2-0",
            "Iniciar el caso en el canal teclado",
            "Iniciar el caso en el canal terminal",
            "\"canales\":[\"teclado\",\"terminal\"]",
            "\"publicado\":false",
        ] {
            assert!(json.contains(needle), "falta {needle}: {json}");
        }
        assert!(
            !d.requiere_revision,
            "misma causa y versión confirmadas no piden revisión: {:?}",
            d.motivos_revision
        );
        assert_eq!(*d, saved_b, "lo persistido tras A, A+B y B es lo devuelto al guardar B");
        assert_eq!(d.to_json(), saved_b.to_json(), "json persistido = json devuelto");
        assert_eq!(
            d.to_markdown(),
            saved_b.to_markdown(),
            "markdown persistido = markdown devuelto"
        );
        assert_ne!(saved_b.to_json(), d_b.to_json(), "y no el entrante B solo");
        // Reinicio: un almacén nuevo sobre el mismo directorio
        // recarga el mismo objeto, con el mismo digest.
        let reopened = ProposalStore::new(&dir);
        let recargado = reopened.get(&saved_b.id).unwrap();
        assert_eq!(recargado, saved_b, "tras reiniciar, mismo borrador");
        assert_eq!(recargado.digest(), saved_b.digest(), "tras reiniciar, mismo digest");
        assert_eq!(recargado.to_json(), saved_b.to_json(), "tras reiniciar, mismo json");
        assert_eq!(
            recargado.to_markdown(),
            saved_b.to_markdown(),
            "tras reiniciar, mismo markdown"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // BEG-079 (AC#2): si cambia un recorte (pantalla autorizada)
    // de la selección, el digest cambia y el digest anterior ya
    // no entrega nada; con el digest nuevo sí. También cambia
    // si cambia el recuento de descartadas.
    #[test]
    fn changed_recorte_changes_digest_and_requires_new_review() {
        let con_recorte = finding(
            "finding-111-1-0",
            "0.1.0",
            "teclado",
            "exportar",
            100,
            &[Fragment::Criterio, Fragment::Hechos, Fragment::Pantalla],
        );
        let base = one(
            &[ProposalInput {
                finding: con_recorte,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        let digest_base = base.digest();
        // Mismo borrador, recorte distinto.
        let mut otro_recorte = base.clone();
        otro_recorte.evidencia_depurada[0].pantalla_autorizada = Some(vec![
            "otra linea de pantalla recortada".to_string()
        ]);
        assert_ne!(
            otro_recorte.digest(),
            digest_base,
            "cambiar el recorte cambia el digest"
        );
        assert_eq!(
            deliver(&otro_recorte, Destino::UxResearch, true, &digest_base).unwrap_err(),
            ProposalError::DigestMismatch,
            "el digest anterior no entrega el recorte nuevo"
        );
        assert!(
            deliver(&otro_recorte, Destino::UxResearch, true, &otro_recorte.digest()).is_ok(),
            "con revisión nueva (digest nuevo) sí entrega"
        );
        // También sin recorte: quitar la pantalla cambia el digest.
        let mut sin_recorte = base.clone();
        sin_recorte.evidencia_depurada[0].pantalla_autorizada = None;
        assert_ne!(sin_recorte.digest(), digest_base);
        // Y el recuento de descartadas forma parte de la selección.
        let mut mas_descartes = base.clone();
        mas_descartes
            .referencias_codigo_omitidas
            .push(CodeRefOmitted {
                motivo: MOTIVE_REVISION_MISMATCH,
            });
        assert_ne!(
            mas_descartes.digest(),
            digest_base,
            "cambiar el recuento de descartadas cambia el digest"
        );
        // Un fichero con el recorte cambiado en disco pero el
        // digest viejo no se lee como borrador válido.
        let manipulado = otro_recorte
            .to_json()
            .replace(
                &format!("\"digest\":\"{}\"", otro_recorte.digest()),
                &format!("\"digest\":\"{}\"", digest_base),
            );
        assert_eq!(
            DraftProposal::from_json(&manipulado).unwrap_err(),
            ProposalError::Corrupt,
            "digest persistido que no coincide con el contenido es corrupto"
        );
    }

    // BEG-059 (AC#2): un cambio de versión entre invocaciones
    // sucesivas no mezcla en silencio: borradores separados y
    // ambos piden revisión.
    #[test]
    fn version_change_across_invocations_asks_review_without_merging() {
        let a = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let c = full("finding-333-3-0", "0.2.0", "teclado", "exportar", 300);
        let (dir, store) = temp_store("beg059-ver");
        store
            .save(&one(
                &[ProposalInput {
                    finding: a,
                    cause: confirmed(),
                }],
                &[],
                None,
            ))
            .unwrap();
        store
            .save(&one(
                &[ProposalInput {
                    finding: c,
                    cause: confirmed(),
                }],
                &[],
                None,
            ))
            .unwrap();
        let (all, _) = store.load_all().unwrap();
        assert_eq!(all.len(), 2, "versión distinta: borradores separados");
        for d in &all {
            assert!(d.requiere_revision, "pide revisión: {}", d.id);
            assert!(
                d.motivos_revision
                    .contains(&MOTIVE_OTHER_VERSION.to_string()),
                "{}: {:?}",
                d.id,
                d.motivos_revision
            );
            assert_eq!(d.hallazgos.len(), 1, "sin mezclar versiones");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // BEG-059 (AC#2, vocabulario BEG-053): la versión de la
    // aplicación declarada también separa; no se fusiona en
    // silencio una causa vista en dos versiones de la aplicación.
    #[test]
    fn app_version_change_separates_and_asks_review() {
        let mut a = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        a.app_version = Some("app-1.0".to_string());
        let mut b = full("finding-222-2-0", "0.1.0", "teclado", "exportar", 200);
        b.app_version = Some("app-2.0".to_string());
        let drafts = build_proposals(
            &[
                ProposalInput {
                    finding: a,
                    cause: confirmed(),
                },
                ProposalInput {
                    finding: b,
                    cause: confirmed(),
                },
            ],
            &[],
            None,
        );
        assert_eq!(drafts.len(), 2, "otra versión de la aplicación: separados");
        assert_ne!(drafts[0].id, drafts[1].id);
        for d in &drafts {
            assert!(d.requiere_revision, "pide revisión: {}", d.id);
            assert!(
                d.motivos_revision
                    .contains(&MOTIVE_OTHER_VERSION.to_string()),
                "{}: {:?}",
                d.id,
                d.motivos_revision
            );
        }
    }

    // BEG-059 (AC#2): una referencia omitida en la última
    // invocación queda fuera del contenido del borrador único:
    // no se arrastra la referencia válida de otra invocación.
    #[test]
    fn omitted_reference_is_not_dragged_into_the_merged_draft() {
        let a = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let b = full("finding-222-2-0", "0.1.0", "terminal", "exportar", 200);
        let (dir, store) = temp_store("beg059-ref");
        let ok_refs = vec![CodeRefInput {
            path: "src/exportar.rs".to_string(),
            observed_revision: "abc123".to_string(),
        }];
        let d1 = one(
            &[ProposalInput {
                finding: a.clone(),
                cause: confirmed(),
            }],
            &ok_refs,
            Some("abc123"),
        );
        assert_eq!(d1.referencias_codigo.len(), 1, "coincidente mostrada");
        store.save(&d1).unwrap();
        let bad_refs = vec![CodeRefInput {
            path: "src/exportar.rs".to_string(),
            observed_revision: "vieja99".to_string(),
        }];
        let d2 = one(
            &[
                ProposalInput {
                    finding: a,
                    cause: confirmed(),
                },
                ProposalInput {
                    finding: b,
                    cause: confirmed(),
                },
            ],
            &bad_refs,
            Some("abc123"),
        );
        store.save(&d2).unwrap();
        let (all, _) = store.load_all().unwrap();
        assert_eq!(all.len(), 1, "un solo borrador para la causa y versión");
        let d = &all[0];
        assert!(
            d.referencias_codigo.is_empty(),
            "la omitida queda fuera, sin arrastrar la válida anterior: {:?}",
            d.referencias_codigo
        );
        assert_eq!(d.referencias_codigo_omitidas.len(), 1);
        let json = d.to_json();
        assert!(
            !json.contains("\"revision_coincidente\":true"),
            "ninguna referencia válida arrastrada: {json}"
        );
        // BEG-079 (AC#3): la descartada consta solo por
        // recuento y motivo; ni su ruta ni su revisión vuelven.
        assert!(
            json.contains("\"referencias_codigo_omitidas_total\":1"),
            "recuento de la descartada: {json}"
        );
        assert!(
            json.contains("\"motivo\":\"revision_no_coincide\""),
            "motivo de la descartada: {json}"
        );
        assert!(
            !json.contains("src/exportar.rs"),
            "ruta descartada fuera del persistido: {json}"
        );
        assert!(
            !json.contains("vieja99"),
            "revisión descartada fuera del persistido: {json}"
        );
        let md = d.to_markdown();
        assert!(!md.contains("src/exportar.rs"), "ruta descartada fuera del markdown: {md}");
        assert!(!md.contains("vieja99"), "revisión descartada fuera del markdown: {md}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // BEG-059 (AC#3) + BEG-088: cada hallazgo propone la prueba
    // de SU gesto observado —terminal se conserva como medio
    // (gesto de teclado en la terminal real), teclado en la web
    // cita el escenario BEG-026— incluida sin publicar.
    #[test]
    fn each_channel_proposes_its_own_regression_test_without_publishing() {
        let term = full("finding-222-2-0", "0.1.0", "terminal", "exportar", 200);
        let d = one(
            &[ProposalInput {
                finding: term,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        let json = d.to_json();
        assert!(json.contains("\"pruebas_por_canal\":[{"), "lista por canal: {json}");
        assert!(
            json.contains("\"prueba_regresion\":{\"canal\":\"teclado\",\"actor\":\"operator\",\"medio\":\"terminal\",\"gesto\":\"teclado\""),
            "la prueba repite el gesto, con la terminal de medio: {json}"
        );
        assert!(
            json.contains("terminal real"),
            "ejercida por la terminal real: {json}"
        );
        assert!(json.contains("\"publicado\":false"), "{json}");
        assert!(json.contains("\"tareas_abiertas\":false"), "{json}");
        let md = d.to_markdown();
        assert!(md.contains("terminal"), "markdown por canal: {md}");
        assert!(!md.contains(SENTINEL), "centinela ausente: {md}");

        let kb = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let d2 = one(
            &[ProposalInput {
                finding: kb,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        let json2 = d2.to_json();
        assert!(json2.contains("\"canal\":\"teclado\""), "prueba de teclado: {json2}");
        assert!(
            json2.contains("lab/026-regresion/run_regression.py"),
            "{json2}"
        );

        let a = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let b = full("finding-222-2-0", "0.1.0", "terminal", "exportar", 200);
        let both = build_proposals(
            &[
                ProposalInput {
                    finding: a,
                    cause: confirmed(),
                },
                ProposalInput {
                    finding: b,
                    cause: confirmed(),
                },
            ],
            &[],
            None,
        );
        assert_eq!(both.len(), 1, "un solo borrador mixto");
        // Mismo gesto (teclado), distinto medio: dos pruebas, no
        // una sola —el medio forma parte del gesto repetido—.
        assert_eq!(both[0].pruebas_por_canal.len(), 2, "una prueba por triple");
        let j = both[0].to_json();
        assert!(
            j.contains("\"medio\":\"web\"") && j.contains("\"medio\":\"terminal\""),
            "ambas pruebas por gesto en el borrador único: {j}"
        );
    }

    // BEG-088 (AC#1/AC#2): un hallazgo `operator` (el de la
    // exportación real del laboratorio) propone repetir el
    // gesto de teclado en la terminal —ya no una prueba de un
    // canal agregado `operator`—; sin gesto observado la prueba
    // declara que no hay gesto único que probar. Un borrador
    // anterior a BEG-088 carga derivando los ejes y su digest
    // grabado se contrasta sobre la forma anterior.
    #[test]
    fn operator_proposes_keyboard_in_terminal_and_legacy_draft_loads() {
        let op = full("finding-333-3-0", "0.1.0", "operator", "exportar", 300);
        let d = one(
            &[ProposalInput {
                finding: op,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        assert_eq!(d.prueba_regresion.actor, "operator");
        assert_eq!(d.prueba_regresion.medio, "terminal");
        assert_eq!(d.prueba_regresion.gesto.as_deref(), Some("teclado"));
        assert_eq!(d.prueba_regresion.canal, "teclado");
        assert_eq!(d.hallazgos[0].actor, "operator");
        assert_eq!(d.hallazgos[0].medio, "terminal");
        assert_eq!(d.hallazgos[0].gesto.as_deref(), Some("teclado"));
        assert_eq!(d.reproducciones[0].medio, "terminal");
        assert_eq!(d.reproducciones[0].gesto.as_deref(), Some("teclado"));

        let incierto = full("finding-444-4-0", "0.1.0", "uncertain", "exportar", 400);
        let d2 = one(
            &[ProposalInput {
                finding: incierto,
                cause: confirmed(),
            }],
            &[],
            None,
        );
        assert_eq!(d2.prueba_regresion.gesto, None, "sin gesto observado");
        assert!(
            d2.prueba_regresion.descripcion.contains("Sin gesto observado"),
            "pendiente declarado: {}",
            d2.prueba_regresion.descripcion
        );

        // Legado: mismo borrador en la forma anterior a BEG-088
        // —sin los tres ejes y con el canal histórico `terminal`
        // en las pruebas— y con su digest sobre esa forma. Carga
        // derivando los ejes; si se toca el contenido, el digest
        // no cuadra en ninguna de las dos formas y es corrupto.
        let mut forma_legada = d.clone();
        forma_legada.prueba_regresion.canal = "terminal".to_string();
        for p in &mut forma_legada.pruebas_por_canal {
            p.canal = "terminal".to_string();
        }
        let nueva = d.to_json();
        let legado = nueva
            .replace(",\"actor\":\"operator\",\"medio\":\"terminal\",\"gesto\":\"teclado\"", "")
            .replace("\"canal\":\"teclado\"", "\"canal\":\"terminal\"")
            .replace(
                &format!(",\"digest\":\"{}\"", d.digest()),
                &format!(",\"digest\":\"{}\"", forma_legada.digest_legado()),
            );
        assert!(!legado.contains("\"actor\":"), "sin ejes: {legado}");
        let cargado = DraftProposal::from_json(&legado).unwrap();
        assert_eq!(cargado.prueba_regresion.medio, "terminal");
        assert_eq!(cargado.prueba_regresion.gesto.as_deref(), Some("teclado"));
        assert_eq!(cargado.hallazgos[0].gesto.as_deref(), Some("teclado"));
        let tocado = legado.replace("paso exportar", "paso alterado");
        assert_eq!(
            DraftProposal::from_json(&tocado).unwrap_err(),
            ProposalError::Corrupt,
            "contenido tocado con digest legado no coincide"
        );
    }

    // BEG-059 (AC#2, control): la causa incierta entre invocaciones
    // sucesivas tampoco fusiona jamás y siempre pide revisión.
    #[test]
    fn uncertain_cause_across_invocations_never_merges() {
        let a = full("finding-111-1-0", "0.1.0", "teclado", "exportar", 100);
        let b = full("finding-222-2-0", "0.1.0", "terminal", "exportar", 200);
        let (dir, store) = temp_store("beg059-unc");
        store
            .save(&one(
                &[ProposalInput {
                    finding: a,
                    cause: CauseClaim::Uncertain,
                }],
                &[],
                None,
            ))
            .unwrap();
        store
            .save(&one(
                &[ProposalInput {
                    finding: b,
                    cause: CauseClaim::Uncertain,
                }],
                &[],
                None,
            ))
            .unwrap();
        let (all, _) = store.load_all().unwrap();
        assert_eq!(all.len(), 2, "incierta: un borrador por hallazgo");
        for d in &all {
            assert!(d.requiere_revision);
            assert!(
                d.motivos_revision
                    .contains(&MOTIVE_UNCERTAIN_CAUSE.to_string()),
                "{}: {:?}",
                d.id,
                d.motivos_revision
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn module_surface_has_no_network_or_external_processes() {
        // Demostrable por diseño: el fuente no contiene
        // invocaciones de red ni de procesos externos (los
        // fragmentos de aguja se parten para no casar consigo
        // mismos). El destino backlog es una etiqueta del
        // paquete en memoria, no una escritura.
        let src = include_str!("proposal.rs");
        for needle in [
            ["std::process::", "Command"].concat(),
            ["Tcp", "Stream"].concat(),
            ["Udp", "Socket"].concat(),
            ["req", "west"].concat(),
            ["cu", "rl"].concat(),
        ] {
            assert!(!src.contains(&needle), "superficie inesperada en proposal: {needle}");
        }
    }
}
