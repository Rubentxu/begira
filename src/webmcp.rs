//! BEG-010 — Catálogo WebMCP por capacidades, sin ejecutar jamás.
//!
//! Este módulo es la autoridad del catálogo en el anfitrión
//! (`begira tab-host`, BEG-007). Consume instantáneas de
//! descubrimiento ya validadas (las produce el observador inyectado
//! leyendo metadatos: nunca invoca herramientas ni concede permisos)
//! y mantiene, por nombre de herramienta:
//!
//! - la entrada activa, con identidad estable (hash de su definición
//!   declarada) y generación creciente;
//! - las entradas invalidadas (tumbas), con el motivo: retirada
//!   (desaparece de la página), sustituida (el mismo nombre vuelve
//!   con otra definición) o revocada (fin del documento/concesión).
//!
//! Los efectos solo constan como «declarados» si la herramienta los
//! declara positivamente (`effectsStatus:"declared"` con lista no
//! vacía). En cualquier otro caso son «desconocidos»: jamás se
//! infiere que una herramienta es segura por defecto.
//!
//! BEG-107: el catálogo lleva una clave aditiva `ontology`
//! (contrato común de `src/ontology.rs`). La instantánea y los
//! conteos almacenados son observados; la identidad (huella de
//! la definición declarada) y la generación (diff contra lo
//! activo) son deducidos por regla; y que la herramienta
//! *funcione* —declarar una capacidad no demuestra que funcione—
//! queda ausente declarado: este módulo jamás ejecuta.

use std::collections::{HashMap, VecDeque};

use crate::jsonwire::{json_string, Json};
use crate::ontology::{export_json, BasisRef, Classified, ClassifiedEntry};

pub const MAX_TOOLS: usize = 64;
pub const MAX_PARAMS: usize = 32;
pub const MAX_INVALIDATED: usize = 128;
/// Nombres con generación recordada (BEG-109): acota el mapa de
/// generaciones, que sin esto retenía un nombre por cada
/// herramienta distinta jamás vista durante la vida del anfitrión.
pub const MAX_GENERATIONS: usize = 256;
const MAX_NAME_LEN: usize = 64;
const MAX_DESC_LEN: usize = 256;
const MAX_TOKEN_LEN: usize = 64;
const EFFECT_VOCAB: [&str; 4] = ["read", "consequential", "destructive", "open_world"];

/// Herramienta descubierta (una entrada del catálogo).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolEntry {
    pub name: String,
    pub kind: String,
    pub origin: String,
    pub frame: String,
    pub description: String,
    pub params: Vec<String>,
    pub effects: Vec<String>,
    pub effects_status: String,
    pub form_id: String,
    pub form_name: String,
    pub form_linked: bool,
    pub identity: String,
    pub generation: u64,
    /// Motivo de invalidación en las tumbas; `None` mientras activa.
    pub invalid_reason: Option<String>,
}

/// Instantánea de descubrimiento de un documento.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub supported: bool,
    pub surface: String,
    pub enumerable: bool,
    pub tools: Vec<ToolEntry>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Snapshot {
            supported: false,
            surface: "none".to_string(),
            enumerable: false,
            tools: Vec::new(),
        }
    }
}

/// Catálogo en memoria de un único documento concedido.
#[derive(Debug, Default)]
pub struct WebMcpCatalog {
    snapshot_meta: Snapshot,
    active: Vec<ToolEntry>,
    invalidated: Vec<ToolEntry>,
    generations: HashMap<String, u64>,
    /// Orden de primera aparición en `generations` (BEG-109):
    /// permite expulsar al más antiguo al llenar `MAX_GENERATIONS`.
    generation_order: VecDeque<String>,
    /// Generaciones olvidadas por la cota (BEG-109).
    dropped_generations: u64,
    /// Entradas invalidadas drenadas por `MAX_INVALIDATED` (BEG-109).
    dropped_invalidated: u64,
}

impl WebMcpCatalog {
    /// Aplica una instantánea nueva: registra, sustituye o retira
    /// según el diff por nombre contra lo activo.
    pub fn apply(&mut self, snap: &Snapshot) {
        let mut next: Vec<ToolEntry> = Vec::with_capacity(snap.tools.len());
        for tool in &snap.tools {
            let identity = tool_identity(tool);
            let previous = self
                .active
                .iter()
                .find(|e| e.name == tool.name)
                .cloned();
            match previous {
                Some(prev) if prev.identity == identity => {
                    next.push(prev);
                }
                Some(mut prev) => {
                    let generation = self.next_generation(&tool.name);
                    prev.invalid_reason_push("sustituida");
                    self.push_invalidated(prev);
                    let mut entry = tool.clone();
                    entry.identity = identity;
                    entry.generation = generation;
                    entry.invalid_reason = None;
                    next.push(entry);
                }
                None => {
                    let generation = self.next_generation(&tool.name);
                    let mut entry = tool.clone();
                    entry.identity = identity;
                    entry.generation = generation;
                    entry.invalid_reason = None;
                    next.push(entry);
                }
            }
        }
        // Lo activo que no reaparece quedó retirado de la página.
        let withdrawn: Vec<ToolEntry> = self
            .active
            .iter()
            .filter(|prev| !snap.tools.iter().any(|t| t.name == prev.name))
            .cloned()
            .collect();
        for mut old in withdrawn {
            old.invalid_reason_push("retirada");
            self.push_invalidated(old);
        }
        next.sort_by(|a, b| a.name.cmp(&b.name));
        self.active = next;
        self.snapshot_meta = Snapshot {
            supported: snap.supported,
            surface: snap.surface.clone(),
            enumerable: snap.enumerable,
            tools: Vec::new(),
        };
    }

    /// Invalida todo lo activo (revocación o documento nuevo).
    pub fn clear(&mut self, reason: &str) {
        let actives = std::mem::take(&mut self.active);
        for mut entry in actives {
            entry.invalid_reason_push(reason);
            self.push_invalidated(entry);
        }
        self.snapshot_meta = Snapshot::default();
    }

    // Accesores para los tests del módulo; el bucle stdio solo
    // necesita `to_json` (como en TabHostState).
    #[allow(dead_code)]
    pub fn active(&self) -> &[ToolEntry] {
        &self.active
    }

    #[allow(dead_code)]
    pub fn invalidated(&self) -> &[ToolEntry] {
        &self.invalidated
    }

    /// Generaciones olvidadas al llenar `MAX_GENERATIONS` (BEG-109).
    #[allow(dead_code)]
    pub fn dropped_generations(&self) -> u64 {
        self.dropped_generations
    }

    /// Invalidadas drenadas al llenar `MAX_INVALIDATED` (BEG-109).
    #[allow(dead_code)]
    pub fn dropped_invalidated(&self) -> u64 {
        self.dropped_invalidated
    }

    fn next_generation(&mut self, name: &str) -> u64 {
        if !self.generations.contains_key(name) {
            self.generation_order.push_back(name.to_string());
            self.generations.insert(name.to_string(), 0);
        }
        let gen = self.generations.get_mut(name).expect("recién insertada");
        *gen += 1;
        let current = *gen;
        // BEG-109: cota del mapa por nombre. Al llenarla se olvida
        // la generación del nombre más antiguo (nunca la del que
        // se está acuñando): si ese nombre reaparece, su
        // generación renace en 1 y toda presentación previa con
        // otro número (o misma identidad con otro número) queda
        // rechazada por el delegado, que compara identidad Y
        // generación. Nunca se cuela una autorización vieja.
        while self.generations.len() > MAX_GENERATIONS {
            let Some(oldest) = self.generation_order.pop_front() else {
                break;
            };
            if oldest == name {
                self.generation_order.push_back(oldest);
                continue;
            }
            if self.generations.remove(&oldest).is_some() {
                self.dropped_generations += 1;
            }
        }
        current
    }

    fn push_invalidated(&mut self, entry: ToolEntry) {
        self.invalidated.push(entry);
        if self.invalidated.len() > MAX_INVALIDATED {
            let excess = self.invalidated.len() - MAX_INVALIDATED;
            self.invalidated.drain(0..excess);
            self.dropped_invalidated += excess as u64;
        }
    }

    /// Entradas BEG-107 del catálogo (contrato común de
    /// `src/ontology.rs`): la instantánea validada y los conteos
    /// almacenados son observados; la identidad y la generación
    /// son deducidas por sus reglas; los efectos constan tal
    /// como la página los declara en la instantánea observada
    /// (declarados, no verificados por el anfitrión); y que la
    /// herramienta funcione queda ausente declarado. Desde
    /// BEG-112 cada base clasificada es una referencia tipada
    /// registrada en `BASIS_REGISTRY`; los niveles y valores
    /// exportados no cambian respecto a BEG-107.
    pub fn ontology_entries(&self) -> Vec<ClassifiedEntry> {
        vec![
            Classified::observed(
                self.snapshot_meta.supported,
                BasisRef::source("webmcp.snapshot_supported"),
            )
            .to_entry("snapshot_supported"),
            Classified::observed(
                self.snapshot_meta.surface.clone(),
                BasisRef::source("webmcp.snapshot_surface"),
            )
            .to_entry("snapshot_surface"),
            Classified::observed(
                self.active.len(),
                BasisRef::source("webmcp.active_count"),
            )
            .to_entry("active_count"),
            Classified::observed(
                self.invalidated.len(),
                BasisRef::source("webmcp.invalidated_count"),
            )
            .to_entry("invalidated_count"),
            Classified::observed(
                "declared_in_snapshot",
                BasisRef::source("webmcp.declared_in_snapshot"),
            )
            .to_entry("declared_as_in_snapshot"),
            Classified::deduced(
                "fnv1a-64",
                BasisRef::rule("webmcp.tool_identity"),
            )
            .to_entry("tool_identity_rule"),
            Classified::deduced(
                "diff_by_name_and_identity",
                BasisRef::rule("webmcp.tool_generation"),
            )
            .to_entry("tool_generation"),
            Classified::absent(
                Option::<u64>::None,
                "ausente declarado: declarar una capacidad no demuestra que la herramienta funcione; este catálogo no ejecuta ni verifica el efecto",
            )
            .to_entry("tool_works"),
            Classified::absent(
                Option::<u64>::None,
                "ausente declarado: sin ejecución verificada en el catálogo; autorizar una ejecución (BEG-024) no es conseguir el resultado",
            )
            .to_entry("execution_result"),
        ]
    }

    /// Exportación BEG-107 del catálogo.
    pub fn ontology_json(&self) -> String {
        export_json("webmcp", &self.ontology_entries())
    }

    /// JSON del catálogo para la respuesta `status` del anfitrión.
    pub fn to_json(&self) -> String {
        let active: Vec<String> = self.active.iter().map(entry_json).collect();
        let invalidated: Vec<String> = self.invalidated.iter().map(entry_json).collect();
        format!(
            "{{\"supported\":{},\"surface\":{},\"enumerable\":{},\"active\":[{}],\"invalidated\":[{}],\"ontology\":{}}}",
            self.snapshot_meta.supported,
            json_string(&self.snapshot_meta.surface),
            self.snapshot_meta.enumerable,
            active.join(","),
            invalidated.join(","),
            self.ontology_json()
        )
    }
}

impl ToolEntry {
    fn invalid_reason_push(&mut self, reason: &str) {
        self.invalid_reason = Some(reason.to_string());
    }
}

/// Identidad estable de una definición: FNV-1a de 64 bits sobre su
/// forma canónica. Misma definición ⇒ misma identidad; cualquier
/// cambio declarado (descripción, parámetros, efectos, formulario)
/// produce otra identidad y por tanto generación nueva.
pub fn tool_identity(tool: &ToolEntry) -> String {
    let canonical = format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        tool.name,
        tool.kind,
        tool.origin,
        tool.frame,
        tool.description,
        tool.params.join(","),
        tool.effects.join(","),
        tool.effects_status,
        tool.form_id,
        tool.form_name,
        tool.form_linked
    );
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in canonical.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn entry_json(e: &ToolEntry) -> String {
    let params: Vec<String> = e.params.iter().map(|s| json_string(s)).collect();
    let effects: Vec<String> = e.effects.iter().map(|s| json_string(s)).collect();
    format!(
        "{{\"name\":{},\"kind\":{},\"origin\":{},\"frame\":{},\"identity\":{},\
         \"generation\":{},\"description\":{},\"params\":[{}],\
         \"effects\":[{}],\"effectsStatus\":{},\"formId\":{},\"formName\":{},\
         \"formLinked\":{},\"invalidReason\":{}}}",
        json_string(&e.name),
        json_string(&e.kind),
        json_string(&e.origin),
        json_string(&e.frame),
        json_string(&e.identity),
        e.generation,
        json_string(&e.description),
        params.join(","),
        effects.join(","),
        json_string(&e.effects_status),
        json_string(&e.form_id),
        json_string(&e.form_name),
        e.form_linked,
        match &e.invalid_reason {
            Some(r) => json_string(r),
            None => "null".to_string(),
        }
    )
}

// ── Validación estricta de la instantánea (lista cerrada) ─────────

fn obj_get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn obj_get_str<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a str> {
    match obj_get(obj, key) {
        Some(Json::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn obj_get_bool(obj: &[(String, Json)], key: &str) -> Option<bool> {
    match obj_get(obj, key) {
        Some(Json::Bool(b)) => Some(*b),
        _ => None,
    }
}

fn obj_get_str_array(obj: &[(String, Json)], key: &str) -> Option<Vec<String>> {
    match obj_get(obj, key) {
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

fn keys_subset(obj: &[(String, Json)], allowed: &[&str]) -> bool {
    obj.iter().all(|(k, _)| allowed.contains(&k.as_str()))
}

fn printable(s: &str) -> bool {
    s.chars().all(|c| !c.is_control())
}

fn valid_tool_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars().count() <= MAX_NAME_LEN
        && printable(s)
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn valid_token(s: &str, max: usize) -> bool {
    s.chars().count() <= max
        && printable(s)
        && !s.contains([' ', '=', '&', '#', '?', '\n'])
}

/// Origen estricto, espejo de `tabhost::origin_valid`.
fn valid_origin(origin: &str) -> bool {
    let rest = match origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
    {
        Some(r) => r,
        None => return false,
    };
    !rest.is_empty()
        && !rest.contains('/')
        && !rest.contains('?')
        && !rest.contains('#')
        && !rest.contains('@')
        && printable(rest)
}

/// Parsea y valida un evento `{"kind":"webmcp",…}`. Devuelve el
/// motivo de rechazo o la instantánea lista para `apply`.
pub fn parse_snapshot(event: &Json) -> Result<Snapshot, &'static str> {
    let obj = event.as_object().ok_or("webmcp-not-object")?;
    if !keys_subset(
        obj,
        &["kind", "supported", "surface", "enumerable", "tools"],
    ) {
        return Err("webmcp-unexpected-keys");
    }
    let supported = obj_get_bool(obj, "supported").ok_or("webmcp-invalid-supported")?;
    let enumerable = obj_get_bool(obj, "enumerable").ok_or("webmcp-invalid-enumerable")?;
    let surface = obj_get_str(obj, "surface").ok_or("webmcp-invalid-surface")?;
    match surface {
        "document.modelContext" | "navigator.modelContext" | "none" => {}
        _ => return Err("webmcp-invalid-surface"),
    }
    // Consistencia cerrada: sin apoyo no hay superficie ni lista;
    // sin enumeración no se inventan herramientas.
    if !supported && (surface != "none" || enumerable) {
        return Err("webmcp-inconsistent");
    }
    if supported && surface == "none" {
        return Err("webmcp-inconsistent");
    }
    let raw_tools = match obj_get(obj, "tools") {
        Some(Json::Arr(items)) => items,
        _ => return Err("webmcp-invalid-tools"),
    };
    if raw_tools.len() > MAX_TOOLS || (!enumerable && !raw_tools.is_empty()) {
        return Err("webmcp-invalid-tools");
    }
    let mut tools = Vec::with_capacity(raw_tools.len());
    for raw in raw_tools {
        tools.push(parse_tool(raw)?);
    }
    // Nombres únicos en una instantánea: duplicado ⇒ rechazo.
    let mut seen = std::collections::HashSet::new();
    for t in &tools {
        if !seen.insert(t.name.clone()) {
            return Err("webmcp-duplicate-tool");
        }
    }
    Ok(Snapshot {
        supported,
        surface: surface.to_string(),
        enumerable,
        tools,
    })
}

fn parse_tool(raw: &Json) -> Result<ToolEntry, &'static str> {
    let obj = raw.as_object().ok_or("webmcp-invalid-tool")?;
    if !keys_subset(
        obj,
        &[
            "name",
            "kind",
            "origin",
            "frame",
            "description",
            "params",
            "effects",
            "effectsStatus",
            "formId",
            "formName",
            "formLinked",
        ],
    ) {
        return Err("webmcp-invalid-tool");
    }
    let name = obj_get_str(obj, "name").ok_or("webmcp-invalid-tool")?;
    if !valid_tool_name(name) {
        return Err("webmcp-invalid-tool");
    }
    let kind = obj_get_str(obj, "kind").ok_or("webmcp-invalid-tool")?;
    if kind != "declarative" && kind != "imperative" {
        return Err("webmcp-invalid-tool");
    }
    let origin = obj_get_str(obj, "origin").ok_or("webmcp-invalid-tool")?;
    if !valid_origin(origin) {
        return Err("webmcp-invalid-tool");
    }
    // Solo el marco principal se observa (BEG-007): cualquier otro
    // marco declarado se rechaza, no se sigue en silencio.
    if obj_get_str(obj, "frame") != Some("principal") {
        return Err("webmcp-invalid-tool");
    }
    let description = obj_get_str(obj, "description").ok_or("webmcp-invalid-tool")?;
    if description.chars().count() > MAX_DESC_LEN || !printable(description) {
        return Err("webmcp-invalid-tool");
    }
    let params = obj_get_str_array(obj, "params").ok_or("webmcp-invalid-tool")?;
    if params.len() > MAX_PARAMS || params.iter().any(|p| p.is_empty() || !valid_token(p, MAX_TOKEN_LEN)) {
        return Err("webmcp-invalid-tool");
    }
    let effects = obj_get_str_array(obj, "effects").ok_or("webmcp-invalid-tool")?;
    if effects.len() > EFFECT_VOCAB.len()
        || effects.iter().any(|e| !EFFECT_VOCAB.contains(&e.as_str()))
    {
        return Err("webmcp-invalid-tool");
    }
    {
        let mut seen = std::collections::HashSet::new();
        if effects.iter().any(|e| !seen.insert(e.clone())) {
            return Err("webmcp-invalid-tool");
        }
    }
    let effects_status = obj_get_str(obj, "effectsStatus").ok_or("webmcp-invalid-tool")?;
    // Declarado ⇔ lista no vacía. «Desconocido» jamás puede traer
    // efectos afirmados, y «declarado» sin efectos sería fingir.
    match effects_status {
        "declared" if !effects.is_empty() => {}
        "unknown" if effects.is_empty() => {}
        _ => return Err("webmcp-invalid-tool"),
    }
    let form_id = obj_get_str(obj, "formId").ok_or("webmcp-invalid-tool")?;
    let form_name = obj_get_str(obj, "formName").ok_or("webmcp-invalid-tool")?;
    if !valid_token(form_id, MAX_TOKEN_LEN) || !valid_token(form_name, MAX_TOKEN_LEN) {
        return Err("webmcp-invalid-tool");
    }
    let form_linked = obj_get_bool(obj, "formLinked").ok_or("webmcp-invalid-tool")?;
    // Declarativo sin formulario vinculado es una contradicción;
    // imperativo vinculado a un formulario también.
    if (kind == "declarative") != form_linked {
        return Err("webmcp-invalid-tool");
    }
    Ok(ToolEntry {
        name: name.to_string(),
        kind: kind.to_string(),
        origin: origin.to_string(),
        frame: "principal".to_string(),
        description: description.to_string(),
        params,
        effects,
        effects_status: effects_status.to_string(),
        form_id: form_id.to_string(),
        form_name: form_name.to_string(),
        form_linked,
        identity: String::new(),
        generation: 0,
        invalid_reason: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonwire::parse_json;

    fn tool(name: &str, kind: &str, description: &str) -> ToolEntry {
        ToolEntry {
            name: name.to_string(),
            kind: kind.to_string(),
            origin: "https://app.example".to_string(),
            frame: "principal".to_string(),
            description: description.to_string(),
            params: vec!["q".to_string()],
            effects: Vec::new(),
            effects_status: "unknown".to_string(),
            form_id: if kind == "declarative" { "busqueda".to_string() } else { String::new() },
            form_name: String::new(),
            form_linked: kind == "declarative",
            identity: String::new(),
            generation: 0,
            invalid_reason: None,
        }
    }

    fn snap(tools: Vec<ToolEntry>) -> Snapshot {
        Snapshot {
            supported: true,
            surface: "document.modelContext".to_string(),
            enumerable: true,
            tools,
        }
    }

    #[test]
    fn register_replace_withdraw_lifecycle() {
        let mut cat = WebMcpCatalog::default();
        cat.apply(&snap(vec![tool("buscar", "declarative", "Busca")]));
        assert_eq!(cat.active().len(), 1);
        assert_eq!(cat.active()[0].generation, 1);
        let first_identity = cat.active()[0].identity.clone();
        assert!(!first_identity.is_empty());

        // Misma instantánea: misma identidad y generación.
        cat.apply(&snap(vec![tool("buscar", "declarative", "Busca")]));
        assert_eq!(cat.active()[0].identity, first_identity);
        assert_eq!(cat.active()[0].generation, 1);
        assert!(cat.invalidated().is_empty());

        // Sustitución por el mismo nombre: la anterior se invalida.
        cat.apply(&snap(vec![tool("buscar", "declarative", "Busca otra cosa")]));
        assert_eq!(cat.active().len(), 1);
        assert_eq!(cat.active()[0].generation, 2);
        assert_ne!(cat.active()[0].identity, first_identity);
        assert_eq!(cat.invalidated().len(), 1);
        assert_eq!(cat.invalidated()[0].invalid_reason.as_deref(), Some("sustituida"));
        assert_eq!(cat.invalidated()[0].identity, first_identity);

        // Retirada total: sin activas, tumba «retirada».
        cat.apply(&snap(vec![]));
        assert!(cat.active().is_empty());
        assert_eq!(cat.invalidated().len(), 2);
        assert_eq!(cat.invalidated()[1].invalid_reason.as_deref(), Some("retirada"));

        // Vuelve el mismo nombre: generación nueva, no resucita la 1.
        cat.apply(&snap(vec![tool("buscar", "declarative", "Busca otra cosa")]));
        assert_eq!(cat.active()[0].generation, 3);
    }

    #[test]
    fn generaciones_acotadas_con_descarte_contado() {
        // BEG-109: nombres distintos sin fin no retienen un
        // generador por nombre para siempre; al llenar
        // MAX_GENERATIONS se olvida el más antiguo (y se cuenta).
        let mut cat = WebMcpCatalog::default();
        for i in 0..(MAX_GENERATIONS + 10) {
            cat.apply(&snap(vec![tool(&format!("t{i}"), "imperative", "X")]));
        }
        assert_eq!(cat.generations.len(), MAX_GENERATIONS);
        assert_eq!(cat.generation_order.len(), MAX_GENERATIONS);
        assert_eq!(cat.dropped_generations(), 10);
        // El más antiguo, olvidado, renace en generación 1: una
        // presentación vieja con otra generación no coincide
        // nunca con la renacida (el delegado compara ambas).
        cat.apply(&snap(vec![tool("t0", "imperative", "X")]));
        assert_eq!(cat.active()[0].generation, 1);
    }

    #[test]
    fn invalidadas_acotadas_con_descarte_contado() {
        // BEG-109: la cola de invalidadas no supera
        // MAX_INVALIDATED y cada drenaje se cuenta.
        let mut cat = WebMcpCatalog::default();
        cat.apply(&snap(vec![tool("buscar", "declarative", "v0")]));
        for i in 1..=200 {
            cat.apply(&snap(vec![tool(
                "buscar",
                "declarative",
                &format!("v{i}"),
            )]));
        }
        assert_eq!(cat.invalidated().len(), MAX_INVALIDATED);
        assert_eq!(cat.dropped_invalidated(), 200 - MAX_INVALIDATED as u64);
        assert_eq!(cat.active()[0].generation, 201);
        assert_eq!(cat.dropped_generations(), 0);
    }

    #[test]
    fn clear_invalidates_everything() {
        let mut cat = WebMcpCatalog::default();
        cat.apply(&snap(vec![tool("saludar", "imperative", "Saluda")]));
        cat.clear("revocado");
        assert!(cat.active().is_empty());
        assert_eq!(cat.invalidated()[0].invalid_reason.as_deref(), Some("revocado"));
        let json = cat.to_json();
        assert!(json.contains("\"supported\":false"), "json={json}");
        assert!(json.contains("\"saludar\""), "json={json}");
    }

    #[test]
    fn snapshot_validation_closed_and_consistent() {
        let ok = "{\"kind\":\"webmcp\",\"supported\":true,\"surface\":\"document.modelContext\",\"enumerable\":true,\"tools\":[{\"name\":\"buscar\",\"kind\":\"declarative\",\"origin\":\"https://app.example\",\"frame\":\"principal\",\"description\":\"Busca\",\"params\":[\"q\"],\"effects\":[],\"effectsStatus\":\"unknown\",\"formId\":\"busqueda\",\"formName\":\"\",\"formLinked\":true}]}";
        let parsed = parse_json(ok).expect("json");
        let snap = parse_snapshot(&parsed).expect("snapshot");
        assert_eq!(snap.tools.len(), 1);
        assert_eq!(snap.tools[0].effects_status, "unknown");

        // Declarado sin efectos: fingir — rechazo.
        let fake_declared = ok.replace("\"effectsStatus\":\"unknown\"", "\"effectsStatus\":\"declared\"");
        assert!(parse_snapshot(&parse_json(&fake_declared).unwrap()).is_err());
        // Desconocido con efectos afirmados: contradicción — rechazo.
        let fake_unknown = ok
            .replace("\"effects\":[]", "\"effects\":[\"read\"]");
        assert!(parse_snapshot(&parse_json(&fake_unknown).unwrap()).is_err());
        // Efecto fuera del vocabulario: rechazo.
        let evil_effect = ok.replace("\"effects\":[]", "\"effects\":[\"seguro\"]");
        assert!(parse_snapshot(&parse_json(&evil_effect).unwrap()).is_err());
        // Clave extra (p. ej. el cuerpo de la herramienta): rechazo.
        let extra = ok.replace("\"formLinked\":true}", "\"formLinked\":true,\"execute\":\"x\"}");
        assert!(parse_snapshot(&parse_json(&extra).unwrap()).is_err());
        // Declarativo sin vínculo de formulario: rechazo.
        let unlinked = ok.replace("\"formLinked\":true", "\"formLinked\":false");
        assert!(parse_snapshot(&parse_json(&unlinked).unwrap()).is_err());
        // Subframe declarado: fuera de cobertura, rechazo.
        let subframe = ok.replace("\"principal\"", "\"subframe-2\"");
        assert!(parse_snapshot(&parse_json(&subframe).unwrap()).is_err());
        // Sin apoyo pero con superficie: inconsistente.
        let inconsistent = "{\"kind\":\"webmcp\",\"supported\":false,\"surface\":\"document.modelContext\",\"enumerable\":false,\"tools\":[]}";
        assert!(parse_snapshot(&parse_json(inconsistent).unwrap()).is_err());
    }

    #[test]
    fn ontology_declared_capability_never_means_works() {
        // BEG-107: lo declarado en la instantánea es observado
        // como declaración; identidad/generación son deducidas;
        // que la herramienta funcione queda ausente declarado.
        let mut cat = WebMcpCatalog::default();
        cat.apply(&snap(vec![tool("buscar", "declarative", "Busca")]));
        let json = cat.ontology_json();
        // BEG-113: sobre con esquema propio del protocolo, sin
        // literal de tarea del backlog en el payload.
        assert!(
            json.contains("\"schema\":\"begira-observation\",\"schema_version\":1"),
            "{json}"
        );
        assert!(!json.contains("\"task\":\"BEG-107\""), "{json}");
        assert!(json.contains("\"adapter\":\"webmcp\""), "{json}");
        assert!(
            json.contains("\"name\":\"active_count\",\"level\":\"observed\""),
            "{json}"
        );
        assert!(
            json.contains("\"name\":\"declared_as_in_snapshot\",\"level\":\"observed\""),
            "{json}"
        );
        assert!(json.contains("no verificados por el anfitrión"), "{json}");
        for name in ["tool_identity_rule", "tool_generation"] {
            let needle = format!("\"name\":\"{name}\",\"level\":\"deduced\"");
            assert!(json.contains(&needle), "{json}");
        }
        for name in ["tool_works", "execution_result"] {
            let needle = format!("\"name\":\"{name}\",\"level\":\"absent\"");
            assert!(json.contains(&needle), "{json}");
        }
        assert!(
            !json.contains("\"name\":\"tool_works\",\"level\":\"observed\""),
            "{json}"
        );
        // Superficie existente: clave aditiva en to_json.
        let status = cat.to_json();
        assert!(status.contains("\"ontology\":{"), "{status}");
        assert!(
            status.contains("\"ontology\":{\"schema\":\"begira-observation\""),
            "{status}"
        );
        assert!(status.contains("\"adapter\":\"webmcp\""), "{status}");
    }
}
