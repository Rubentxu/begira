//! Contrato común de observación (BEG-107): separar lo observado,
//! lo deducido y lo comprobado en toda salida de adaptador.
//!
//! Todo dato que sale de un adaptador se clasifica en uno de tres
//! niveles, o declara explícitamente su ausencia:
//!
//! - **Observado** (`observed`): el valor procede directamente de
//!   una fuente autorizada tal como fue recibido o almacenado, sin
//!   inferencia. La base (`basis`) nombra la fuente (p. ej. el
//!   contador de entregas aceptadas por el endpoint autorizado).
//! - **Deducido** (`deduced`): el valor resulta de aplicar una
//!   regla de inferencia declarada sobre datos observados (edad
//!   de una muestra, disponibilidad por ventana de recencia,
//!   huella de una definición). La base nombra la regla. Un dato
//!   deducido jamás se presenta como observado: la exportación
//!   emite siempre `"level":"deduced"` para él.
//! - **Comprobado** (`verified`): el valor es el resultado de una
//!   verificación con evidencia dentro de la autoridad del
//!   adaptador (p. ej. el origen quedó verificado al aceptarse
//!   una entrega en ámbito; el valor puede ser `false` cuando la
//!   comprobación se hizo y no encontró evidencia). La base
//!   nombra la evidencia.
//! - **Ausente** (`absent`, nivel `None`): el adaptador aún no
//!   clasifica esa salida. Es una declaración explícita, nunca un
//!   defecto en observado: nadie debe leer un dato sin nivel como
//!   si fuera observado. El inventario [`ADAPTER_INVENTORY`]
//!   declara la cobertura por adaptador.
//!
//! Dos separaciones que este contrato hace obligatorias en la
//! superficie: declarar una capacidad no significa que funcione
//! (el catálogo WebMCP clasifica la existencia declarada como
//! observada en la instantánea y el funcionamiento como ausente),
//! y que un agente termine una operación no significa que haya
//! conseguido el resultado (autorizar una ejecución no es el
//! efecto; el efecto solo consta como comprobado cuando quien
//! verifica lo reporta, y así lo nombra la base).
//!
//! Añadir un adaptador no exige tocar consumidores: basta
//! implementar [`ObservationAdapter`] y emitir entradas con
//! [`Classified::to_entry`]; el motor de hallazgos, la CLI y la
//! exportación genérica ([`export_adapter`]) no cambian. Lo
//! demuestra el adaptador de ensayo de las pruebas de este
//! módulo.

#![allow(dead_code)]

use crate::evidence::json_string;

/// Nivel de observación de un dato de adaptador (BEG-107).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservationLevel {
    /// Fuente autorizada, sin inferencia (ver cabecera).
    Observed,
    /// Inferencia por regla declarada sobre observados.
    Deduced,
    /// Verificación con evidencia, dentro de la autoridad del
    /// adaptador.
    Verified,
}

impl ObservationLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            ObservationLevel::Observed => "observed",
            ObservationLevel::Deduced => "deduced",
            ObservationLevel::Verified => "verified",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "observed" => Some(ObservationLevel::Observed),
            "deduced" => Some(ObservationLevel::Deduced),
            "verified" => Some(ObservationLevel::Verified),
            _ => None,
        }
    }
}

/// Valor tipado renderizable como fragmento JSON para una entrada
/// clasificada. Los adaptadores construyen su valor en su tipo y
/// el contrato lo serializa; ningún consumidor necesita conocer
/// el tipo concreto.
pub trait JsonValue {
    fn json_fragment(&self) -> String;
}

impl JsonValue for String {
    fn json_fragment(&self) -> String {
        json_string(self)
    }
}

impl JsonValue for &str {
    fn json_fragment(&self) -> String {
        json_string(self)
    }
}

impl JsonValue for u64 {
    fn json_fragment(&self) -> String {
        self.to_string()
    }
}

impl JsonValue for usize {
    fn json_fragment(&self) -> String {
        self.to_string()
    }
}

impl JsonValue for i64 {
    fn json_fragment(&self) -> String {
        self.to_string()
    }
}

impl JsonValue for bool {
    fn json_fragment(&self) -> String {
        self.to_string()
    }
}

impl<T: JsonValue> JsonValue for Option<T> {
    fn json_fragment(&self) -> String {
        match self {
            Some(v) => v.json_fragment(),
            None => "null".to_string(),
        }
    }
}

/// Un valor tipado con su nivel de observación y su base.
/// `level: None` es la ausencia declarada (BEG-107): nunca debe
/// presentarse como observado. La base es obligatoria en los tres
/// niveles (fuente, regla o evidencia, según el nivel) y la
/// contrasta [`Classified::validate`].
#[derive(Clone, Debug, PartialEq)]
pub struct Classified<T> {
    level: Option<ObservationLevel>,
    value: T,
    basis: String,
}

impl<T> Classified<T> {
    /// Dato de fuente autorizada, sin inferencia. `basis`
    /// nombra la fuente.
    pub fn observed(value: T, basis: impl Into<String>) -> Self {
        Self {
            level: Some(ObservationLevel::Observed),
            value,
            basis: basis.into(),
        }
    }

    /// Dato inferido por una regla declarada. `basis` nombra la
    /// regla; jamás se renderiza como observado.
    pub fn deduced(value: T, basis: impl Into<String>) -> Self {
        Self {
            level: Some(ObservationLevel::Deduced),
            value,
            basis: basis.into(),
        }
    }

    /// Resultado de una verificación con evidencia. `basis`
    /// nombra la evidencia; el valor puede ser `false`.
    pub fn verified(value: T, basis: impl Into<String>) -> Self {
        Self {
            level: Some(ObservationLevel::Verified),
            value,
            basis: basis.into(),
        }
    }

    /// Nivel ausente declarado: el adaptador no clasifica esta
    /// salida (aún). `basis` explica por qué no hay nivel.
    pub fn absent(value: T, basis: impl Into<String>) -> Self {
        Self {
            level: None,
            value,
            basis: basis.into(),
        }
    }

    pub fn level(&self) -> Option<ObservationLevel> {
        self.level
    }

    pub fn value(&self) -> &T {
        &self.value
    }

    pub fn basis(&self) -> &str {
        &self.basis
    }

    pub fn is_observed(&self) -> bool {
        self.level == Some(ObservationLevel::Observed)
    }

    /// Etiqueta de exportación: el nivel, o `absent` cuando el
    /// nivel está ausente declarado.
    pub fn classification_str(&self) -> &'static str {
        match self.level {
            Some(level) => level.as_str(),
            None => "absent",
        }
    }

    /// Una base vacía no sostiene ningún nivel (ni siquiera la
    /// ausencia declarada, que debe explicar su motivo).
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.basis.trim().is_empty() {
            Err("basis_vacia")
        } else {
            Ok(())
        }
    }
}

impl<T: JsonValue> Classified<T> {
    /// Entrada de exportación con nombre de campo: la superficie
    /// visible siempre muestra el nivel junto al valor.
    pub fn to_entry(&self, name: &str) -> ClassifiedEntry {
        ClassifiedEntry {
            name: name.to_string(),
            level: self.level,
            basis: self.basis.clone(),
            value_json: self.value.json_fragment(),
        }
    }
}

/// Entrada ya renderizada de la exportación común (BEG-107):
/// nombre, nivel (`None` = ausente declarado), base y valor JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassifiedEntry {
    pub name: String,
    pub level: Option<ObservationLevel>,
    pub basis: String,
    pub value_json: String,
}

impl ClassifiedEntry {
    pub fn classification_str(&self) -> &'static str {
        match self.level {
            Some(level) => level.as_str(),
            None => "absent",
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.name.trim().is_empty() {
            Err("nombre_vacio")
        } else if self.basis.trim().is_empty() {
            Err("basis_vacia")
        } else {
            Ok(())
        }
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"name\":{},\"level\":{},\"basis\":{},\"value\":{}}}",
            json_string(&self.name),
            json_string(self.classification_str()),
            json_string(&self.basis),
            self.value_json,
        )
    }
}

/// Lista `[entrada,…]` de la exportación común.
pub fn entries_json(entries: &[ClassifiedEntry]) -> String {
    let parts: Vec<String> = entries.iter().map(ClassifiedEntry::to_json).collect();
    format!("[{}]", parts.join(","))
}

/// Exportación común de un adaptador: nombre del adaptador y sus
/// entradas clasificadas. Es el único formato que un adaptador
/// nuevo necesita producir (BEG-107, AC3).
pub fn export_json(adapter: &str, entries: &[ClassifiedEntry]) -> String {
    format!(
        "{{\"adapter\":{},\"task\":\"BEG-107\",\"entries\":{}}}",
        json_string(adapter),
        entries_json(entries)
    )
}

/// Fuente de observaciones de un adaptador (BEG-107, AC3):
/// implementar esto basta para emitir por el contrato común;
/// ni el motor de hallazgos, ni la CLI, ni esta exportación
/// necesitan conocer al adaptador nuevo.
pub trait ObservationAdapter {
    fn adapter_name(&self) -> &str;
    fn observations(&self) -> Vec<ClassifiedEntry>;
}

/// Exporta cualquier adaptador por el contrato común.
pub fn export_adapter(adapter: &dyn ObservationAdapter) -> String {
    export_json(adapter.adapter_name(), &adapter.observations())
}

/// Cobertura BEG-107 de un adaptador en el inventario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Su salida real va clasificada por el contrato.
    Classified,
    /// Nivel ausente declarado: no se finge clasificación.
    AbsentDeclared,
}

impl Coverage {
    pub fn as_str(self) -> &'static str {
        match self {
            Coverage::Classified => "classified",
            Coverage::AbsentDeclared => "absent_declared",
        }
    }
}

/// Fila del inventario por módulo de `src/` preexistente a
/// BEG-107 (39 ficheros; el módulo `ontology` es este contrato).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdapterInventory {
    pub adapter: &'static str,
    pub coverage: Coverage,
    pub note: &'static str,
}

const ABSENT: &str =
    "nivel ausente declarado en BEG-107; ningun nivel observado se afirma para su salida";

/// Inventario BEG-107: dos adaptadores reales clasificados
/// (`obi`, `webmcp` vía el estado de `tabhost`) y ausencia
/// declarada en el resto.
pub const ADAPTER_INVENTORY: &[AdapterInventory] = &[
    AdapterInventory { adapter: "acp", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "atspi", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "ax", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "channel_compare", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "client", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "clipping_engine_check", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "clipping", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "correlation", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "evidence", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "findings", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "guide", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "internal_measure", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "jsonwire", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "main", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "mcp", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "mcpclient", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "nextdraw", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "notice", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "obi", coverage: Coverage::Classified, note: "status y resumen con clave ontology (BEG-107)" },
    AdapterInventory { adapter: "otlp", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "pipelinek", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "pressure", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "process", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "proposal", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "protocol", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "pty", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "remote", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "repetition", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "representation", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "save_watch", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "screen", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "serve", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "shoulder", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "tabhost", coverage: Coverage::AbsentDeclared, note: "campos propios sin nivel en BEG-107; el catalogo webmcp embebido si clasifica" },
    AdapterInventory { adapter: "turn", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "uat", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "wasmrules", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "web_delegate", coverage: Coverage::AbsentDeclared, note: ABSENT },
    AdapterInventory { adapter: "webmcp", coverage: Coverage::Classified, note: "catalogo con clave ontology en el status de tabhost (BEG-107)" },
];

/// Inventario renderizado: superficie visible de la cobertura.
pub fn inventory_json() -> String {
    let parts: Vec<String> = ADAPTER_INVENTORY
        .iter()
        .map(|row| {
            format!(
                "{{\"adapter\":{},\"coverage\":{},\"note\":{}}}",
                json_string(row.adapter),
                json_string(row.coverage.as_str()),
                json_string(row.note),
            )
        })
        .collect();
    format!(
        "{{\"task\":\"BEG-107\",\"adapters\":[{}]}}",
        parts.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_roundtrip_and_unknown_rejected() {
        for level in [
            ObservationLevel::Observed,
            ObservationLevel::Deduced,
            ObservationLevel::Verified,
        ] {
            assert_eq!(ObservationLevel::parse(level.as_str()), Some(level));
        }
        assert_eq!(ObservationLevel::parse("absent"), None);
        assert_eq!(ObservationLevel::parse(""), None);
    }

    #[test]
    fn deduced_never_rendered_as_observed() {
        // BEG-107 AC2: la superficie visible distingue el nivel.
        let d = Classified::deduced(7u64, "regla: edad monotónica");
        assert!(!d.is_observed());
        let entry = d.to_entry("edad");
        let json = entry.to_json();
        assert!(json.contains("\"level\":\"deduced\""), "{json}");
        assert!(!json.contains("\"level\":\"observed\""), "{json}");
        assert!(json.contains("\"value\":7"), "{json}");

        let o = Classified::observed(7u64, "fuente: contador almacenado");
        assert!(o.to_entry("conteo").to_json().contains("\"level\":\"observed\""));

        let absent = Classified::absent(7u64, "sin clasificar en BEG-107");
        assert_eq!(absent.classification_str(), "absent");
        assert!(!absent.is_observed());
        assert!(absent.to_entry("x").to_json().contains("\"level\":\"absent\""));
    }

    #[test]
    fn empty_basis_rejected() {
        assert_eq!(Classified::observed(1u64, "").validate(), Err("basis_vacia"));
        assert_eq!(Classified::deduced(1u64, "  ").validate(), Err("basis_vacia"));
        assert_eq!(Classified::verified(true, "evidencia: x").validate(), Ok(()));
        let entry = Classified::observed(1u64, "fuente").to_entry("");
        assert_eq!(entry.validate(), Err("nombre_vacio"));
    }

    /// Adaptador de ensayo (BEG-107 AC3): emite por el contrato
    /// común sin tocar motor de hallazgos, CLI ni exportación.
    struct EnsayoAdapter {
        lecturas: u64,
    }

    impl ObservationAdapter for EnsayoAdapter {
        fn adapter_name(&self) -> &str {
            "ensayo"
        }

        fn observations(&self) -> Vec<ClassifiedEntry> {
            vec![
                Classified::observed(
                    self.lecturas,
                    "fuente: lecturas almacenadas del ensayo",
                )
                .to_entry("lecturas"),
                Classified::deduced(
                    self.lecturas > 0,
                    "regla: hay tendencia si lecturas > 0 (inferencia del ensayo)",
                )
                .to_entry("tendencia"),
                Classified::absent(
                    Option::<u64>::None,
                    "el ensayo no verifica efecto alguno en el mundo",
                )
                .to_entry("efecto_real"),
            ]
        }
    }

    #[test]
    fn trial_adapter_exports_without_touching_consumers() {
        // AC3: el consumidor genérico no conoce al ensayo.
        let ensayo = EnsayoAdapter { lecturas: 3 };
        for entry in ensayo.observations() {
            assert_eq!(entry.validate(), Ok(()), "{entry:?}");
        }
        let json = export_adapter(&ensayo);
        assert!(json.contains("\"adapter\":\"ensayo\""), "{json}");
        assert!(json.contains("\"name\":\"lecturas\",\"level\":\"observed\""), "{json}");
        assert!(json.contains("\"name\":\"tendencia\",\"level\":\"deduced\""), "{json}");
        assert!(json.contains("\"name\":\"efecto_real\",\"level\":\"absent\""), "{json}");
    }

    #[test]
    fn inventory_declares_coverage_honestly() {
        assert_eq!(ADAPTER_INVENTORY.len(), 39);
        let classified: Vec<&str> = ADAPTER_INVENTORY
            .iter()
            .filter(|r| r.coverage == Coverage::Classified)
            .map(|r| r.adapter)
            .collect();
        assert_eq!(classified, ["obi", "webmcp"]);
        let json = inventory_json();
        assert!(json.contains("\"adapter\":\"obi\",\"coverage\":\"classified\""), "{json}");
        assert!(json.contains("\"adapter\":\"tabhost\",\"coverage\":\"absent_declared\""), "{json}");
    }
}

