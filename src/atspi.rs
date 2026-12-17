//! BEG-014 — Adaptador AT-SPI acotado y guía por teclado sin robar
//! el foco: reglas puras (espejo en Rust de
//! `extension/atspi-guide.js` y de `extension/tests/atspi-adapter.py`).
//!
//! Qué decide este módulo, sin I/O ni dependencias:
//!
//! - **Acotar a la aplicación elegida.** Un sello exacto
//!   (nombre de aplicación + identificador de ventana/documento,
//!   al estilo del sello de instancia de BEG-017) decide qué eventos
//!   se aceptan. Los de otra aplicación o de otra ventana se
//!   descartan **y se cuentan** (`dropped_other_app`): jamás llegan
//!   a la guía ni se mezclan con los aceptados. Un sello vacío no
//!   acepta nada: sin identidad verificada no hay cobertura fingida.
//! - **Pérdida de cobertura declarada.** Cuando el permiso se retira
//!   o la aplicación elegida desaparece, la cobertura pasa a
//!   `lost` con su motivo (`permission_withdrawn`, `app_gone`,
//!   `registry_absent`): queda registrada en el adaptador y los
//!   eventos posteriores se descartan como `no_coverage` (contados
//!   aparte). Nunca silencio: sin cobertura no se anuncia nada de
//!   la aplicación elegida como si siguiera observada. Reacondicionar
//!   exige un sello nuevo explícito (`rearm`).
//! - **Guía por teclado sin repetir.** La guía anuncia por teclado
//!   con pausa y consulta: pausar detiene los anuncios automáticos
//!   sin mover ningún foco (este módulo no conoce el foco de la
//!   tarea: solo devuelve textos); consultar responde lo actual
//!   aunque esté en pausa o repetido, porque lo pide la persona.
//!   Un anuncio idéntico consecutivo (tras limpiar espacios) se
//!   anuncia una sola vez: la ráfaga cuenta en
//!   `suppressed_duplicates`, no se repite por cada cambio.
//! - **Contraste árbol ↔ recorrido.** `contrast` compara nombre,
//!   rol y foco observados en el árbol con los del recorrido
//!   (DOM/CDP de BEG-009 o fuente declarada del montaje) y lista
//!   discrepancias tipadas. Ausencia en ambos (`None`/`None`) no es
//!   discrepancia: es ausencia declarada en los dos lados.
//!
//! Límites declarados: este módulo no lee el bus AT-SPI (eso vive en
//! el lector pyatspi del arnés, `extension/tests/atspi-adapter.py`:
//! Rust sin dependencias nuevas no habla D-Bus AT-SPI) y **no afirma
//! locución**: que una persona ciega escuche el anuncio depende de
//! la pasada humana con Orca en Wayland, garantía pendiente de
//! BEG-014 hasta que esa pasada se adjunte. La extensión en
//! producción sigue sin permisos nuevos (BEG-007 intacto).

/// Motivos de pérdida de cobertura admitidos.
pub const LOSS_REASONS: [&str; 3] = [
    "permission_withdrawn",
    "app_gone",
    "registry_absent",
];

/// Sello exacto de la aplicación elegida: nombre de aplicación e
/// identificador de ventana/documento. Ambos obligatorios: un sello
/// incompleto no acota nada y el adaptador no acepta eventos.
#[derive(Debug, Clone, PartialEq)]
pub struct AppSeal {
    pub app_name: String,
    pub window_id: String,
}

impl AppSeal {
    pub fn new(app_name: &str, window_id: &str) -> AppSeal {
        AppSeal {
            app_name: app_name.trim().to_string(),
            window_id: window_id.trim().to_string(),
        }
    }

    /// Sello válido solo con ambos campos no vacíos.
    pub fn is_valid(&self) -> bool {
        !self.app_name.is_empty() && !self.window_id.is_empty()
    }

    /// Igualdad exacta en los dos campos (sin prefijos ni
    /// aproximaciones): otra aplicación u otra ventana no cuelan.
    pub fn matches(&self, app_name: &str, window_id: &str) -> bool {
        self.is_valid() && self.app_name == app_name && self.window_id == window_id
    }
}

/// Veredicto de un evento frente al adaptador acotado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    /// De la aplicación y ventana del sello: llega a la guía.
    Accepted,
    /// De otra aplicación u otra ventana: descartado y contado.
    DiscardedOtherApp,
    /// La cobertura ya se perdió: descartado y contado aparte.
    DiscardedNoCoverage,
}

/// Adaptador acotado: acepta solo el sello vigente, cuenta lo
/// descartado y registra la pérdida de cobertura con su motivo.
#[derive(Debug)]
pub struct ScopedAdapter {
    seal: AppSeal,
    pub accepted: u64,
    pub dropped_other_app: u64,
    pub dropped_no_coverage: u64,
    /// Motivo de la pérdida vigente; `None` = cobertura activa.
    pub coverage_loss: Option<String>,
    pub coverage_loss_count: u64,
}

impl ScopedAdapter {
    pub fn new(seal: AppSeal) -> ScopedAdapter {
        ScopedAdapter {
            seal,
            accepted: 0,
            dropped_other_app: 0,
            dropped_no_coverage: 0,
            coverage_loss: None,
            coverage_loss_count: 0,
        }
    }

    pub fn coverage_active(&self) -> bool {
        self.coverage_loss.is_none()
    }

    /// Observa un candidato (nombre de aplicación e identificador
    /// de ventana del evento). Sin cobertura vigente no se acepta
    /// nada ni con el sello correcto: la pérdida manda.
    pub fn observe(&mut self, app_name: &str, window_id: &str) -> Verdict {
        if !self.coverage_active() {
            self.dropped_no_coverage += 1;
            return Verdict::DiscardedNoCoverage;
        }
        if self.seal.matches(app_name, window_id) {
            self.accepted += 1;
            Verdict::Accepted
        } else {
            self.dropped_other_app += 1;
            Verdict::DiscardedOtherApp
        }
    }

    /// Registra la pérdida de cobertura (`LOSS_REASONS`). Un motivo
    /// desconocido se rechaza sin tocar el estado: la pérdida solo
    /// se declara con motivo del vocabulario. La primera pérdida
    /// manda hasta `rearm`; las siguientes cuentan igual.
    pub fn lose_coverage(&mut self, reason: &str) -> Result<(), &'static str> {
        if !LOSS_REASONS.contains(&reason) {
            return Err("atspi-unknown-loss-reason");
        }
        self.coverage_loss_count += 1;
        if self.coverage_loss.is_none() {
            self.coverage_loss = Some(reason.to_string());
        }
        Ok(())
    }

    /// Reacondiciona con un sello nuevo explícito: limpia la
    /// pérdida y conserva los contadores (la historia de lo
    /// descartado no se borra al cambiar de aplicación elegida).
    pub fn rearm(&mut self, seal: AppSeal) {
        self.seal = seal;
        self.coverage_loss = None;
    }
}

/// Limpia un texto de anuncio: sin controles, espacios colapsados,
/// acotado. La deduplicación compara ya limpio.
fn clean_announcement(raw: &str) -> String {
    let mut out = String::new();
    let mut last_space = true; // recorta también el borde inicial
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    out.trim().to_string()
}

/// Anunciador de la guía: pausa, consulta y deduplicación de
/// anuncios idénticos consecutivos. No mueve ningún foco: no
/// recibe documentos ni elementos, solo devuelve textos.
#[derive(Debug)]
pub struct Announcer {
    paused: bool,
    last_announced: Option<String>,
    pub suppressed_duplicates: u64,
    pub suppressed_paused: u64,
}

impl Announcer {
    pub fn new() -> Announcer {
        Announcer {
            paused: false,
            last_announced: None,
            suppressed_duplicates: 0,
            suppressed_paused: 0,
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Alterna la pausa y devuelve el nuevo estado.
    pub fn toggle_pause(&mut self) -> bool {
        self.paused = !self.paused;
        self.paused
    }

    /// Anuncio automático: `Some(texto)` si debe anunciarse.
    /// En pausa se suprime (contado); idéntico consecutivo al
    /// último anunciado se suprime (contado); vacío, nunca.
    pub fn announce(&mut self, raw: &str) -> Option<String> {
        let text = clean_announcement(raw);
        if text.is_empty() {
            return None;
        }
        if self.paused {
            self.suppressed_paused += 1;
            return None;
        }
        if self.last_announced.as_deref() == Some(text.as_str()) {
            self.suppressed_duplicates += 1;
            return None;
        }
        self.last_announced = Some(text.clone());
        Some(text)
    }

    /// Consulta por teclado: la persona pide lo actual y se le
    /// responde aunque esté en pausa o repetido (lo pidió ella,
    /// no es la ráfaga automática). Deja el texto como último
    /// anunciado para que el automático no lo repita después.
    /// Vacío declarado: `None`, jamás un texto inventado.
    pub fn query(&mut self, current: &str) -> Option<String> {
        let text = clean_announcement(current);
        if text.is_empty() {
            return None;
        }
        self.last_announced = Some(text.clone());
        Some(text)
    }
}

impl Default for Announcer {
    fn default() -> Announcer {
        Announcer::new()
    }
}

/// Acción de la guía ante una tecla. `p` alterna la pausa; `?`
/// consulta lo actual. Ninguna acción mueve el foco de la tarea:
/// la guía responde con texto, nunca con `focus()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GuideAction {
    TogglePause,
    Query,
    None,
}

pub fn guide_key(key: &str) -> GuideAction {
    match key {
        "p" | "P" => GuideAction::TogglePause,
        "?" | "h" => GuideAction::Query,
        _ => GuideAction::None,
    }
}

/// Observación de nombre/rol/foco desde un lado del contraste:
/// el árbol AT-SPI leído o el recorrido/DOM observado.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeObservation {
    pub role: String,
    /// `None` = ausencia declarada en ese lado (nunca inventado).
    pub name: Option<String>,
    pub focused: bool,
}

/// Discrepancia tipada entre el árbol y el recorrido.
#[derive(Debug, Clone, PartialEq)]
pub enum Discrepancy {
    NameMismatch {
        tree_name: Option<String>,
        observed_name: Option<String>,
    },
    RoleMismatch {
        tree_role: String,
        observed_role: String,
    },
    FocusMismatch {
        tree_focused: bool,
        observed_focused: bool,
    },
}

/// Contrasta árbol y recorrido. Nombre ausente en ambos lados no
/// es discrepancia (ausencia declarada en los dos); rol y foco sí
/// deben coincidir exactamente.
pub fn contrast(tree: &NodeObservation, observed: &NodeObservation) -> Vec<Discrepancy> {
    let mut out = Vec::new();
    if tree.name != observed.name {
        out.push(Discrepancy::NameMismatch {
            tree_name: tree.name.clone(),
            observed_name: observed.name.clone(),
        });
    }
    if tree.role != observed.role {
        out.push(Discrepancy::RoleMismatch {
            tree_role: tree.role.clone(),
            observed_role: observed.role.clone(),
        });
    }
    if tree.focused != observed.focused {
        out.push(Discrepancy::FocusMismatch {
            tree_focused: tree.focused,
            observed_focused: observed.focused,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sello() -> AppSeal {
        AppSeal::new("ensayo-gtk", "Begira ensayo AT-SPI BEG-014")
    }

    #[test]
    fn sello_exacto_acepta_solo_app_y_ventana_elegidas() {
        let mut ad = ScopedAdapter::new(sello());
        assert_eq!(
            ad.observe("ensayo-gtk", "Begira ensayo AT-SPI BEG-014"),
            Verdict::Accepted
        );
        // Otra aplicación: descartado y contado, no aceptado.
        assert_eq!(
            ad.observe("otra-app", "Begira ensayo AT-SPI BEG-014"),
            Verdict::DiscardedOtherApp
        );
        // Misma aplicación, otra ventana: también fuera.
        assert_eq!(
            ad.observe("ensayo-gtk", "Otra ventana"),
            Verdict::DiscardedOtherApp
        );
        assert_eq!(ad.accepted, 1);
        assert_eq!(ad.dropped_other_app, 2);

        // Sello incompleto: no acepta ni lo idéntico (sin identidad
        // verificada no hay cobertura fingida).
        let mut sin_sello = ScopedAdapter::new(AppSeal::new("ensayo-gtk", ""));
        assert!(!sin_sello.seal.is_valid());
        assert_eq!(
            sin_sello.observe("ensayo-gtk", ""),
            Verdict::DiscardedOtherApp
        );
        assert_eq!(sin_sello.accepted, 0);
    }

    #[test]
    fn perdida_de_cobertura_queda_registrada_y_corta() {
        let mut ad = ScopedAdapter::new(sello());
        assert!(ad.coverage_active());
        assert!(ad.lose_coverage("permission_withdrawn").is_ok());
        assert!(!ad.coverage_active());
        assert_eq!(
            ad.coverage_loss.as_deref(),
            Some("permission_withdrawn")
        );
        // Tras la pérdida ni el sello correcto entra: se cuenta
        // como no_coverage, jamás como aceptado en silencio.
        assert_eq!(
            ad.observe("ensayo-gtk", "Begira ensayo AT-SPI BEG-014"),
            Verdict::DiscardedNoCoverage
        );
        assert_eq!(ad.dropped_no_coverage, 1);
        assert_eq!(ad.accepted, 0);
        // Motivo fuera del vocabulario: rechazado sin declarar
        // una pérdida inventada.
        let mut otro = ScopedAdapter::new(sello());
        assert!(otro.lose_coverage("se_me_olvid").is_err());
        assert!(otro.coverage_active());
        // Reacondicionar con sello nuevo restituye la cobertura y
        // conserva la historia de descartes.
        ad.rearm(AppSeal::new("ensayo-gtk", "Ventana nueva"));
        assert!(ad.coverage_active());
        assert_eq!(ad.dropped_no_coverage, 1);
        assert_eq!(
            ad.observe("ensayo-gtk", "Ventana nueva"),
            Verdict::Accepted
        );
    }

    #[test]
    fn rafaga_identica_anuncia_una_sola_vez() {
        let mut an = Announcer::new();
        assert_eq!(an.announce("Botón Abrir, enfocado").as_deref(), Some("Botón Abrir, enfocado"));
        for _ in 0..4 {
            assert_eq!(an.announce("Botón Abrir, enfocado"), None);
        }
        assert_eq!(an.suppressed_duplicates, 4);
        // Espacios/limpieza: el mismo texto con otra grafía de
        // espacios sigue siendo el mismo anuncio.
        assert_eq!(an.announce("  Botón   Abrir,  enfocado "), None);
        // Un cambio real sí se anuncia.
        assert!(an.announce("Botón Cerrar, enfocado").is_some());
        // Vacío: nunca anunciado ni inventado.
        assert_eq!(an.announce("   "), None);
    }

    #[test]
    fn pausa_detiene_automaticos_y_consulta_responde() {
        let mut an = Announcer::new();
        assert!(an.announce("Paso 1 de 3").is_some());
        assert!(an.toggle_pause()); // pausa activada
        assert_eq!(an.announce("Paso 2 de 3"), None);
        assert_eq!(an.announce("Paso 3 de 3"), None);
        assert_eq!(an.suppressed_paused, 2);
        // La consulta explícita responde incluso en pausa: la pide
        // la persona, no es repetición automática.
        assert_eq!(an.query("Paso 2 de 3").as_deref(), Some("Paso 2 de 3"));
        assert_eq!(an.query("  "), None);
        assert!(!an.toggle_pause()); // reanuda
        // Al reanudar, lo ya consultado no se repite solo.
        assert_eq!(an.announce("Paso 2 de 3"), None);
    }

    #[test]
    fn teclas_de_guia_sin_otra_accion() {
        assert_eq!(guide_key("p"), GuideAction::TogglePause);
        assert_eq!(guide_key("P"), GuideAction::TogglePause);
        assert_eq!(guide_key("?"), GuideAction::Query);
        assert_eq!(guide_key("h"), GuideAction::Query);
        assert_eq!(guide_key("ArrowDown"), GuideAction::None);
        assert_eq!(guide_key("Enter"), GuideAction::None);
    }

    #[test]
    fn contraste_declara_discrepancias_y_ausencias() {
        let arbol = NodeObservation {
            role: "push button".to_string(),
            name: Some("Abrir diálogo correcto".to_string()),
            focused: true,
        };
        let igual = NodeObservation {
            role: "push button".to_string(),
            name: Some("Abrir diálogo correcto".to_string()),
            focused: true,
        };
        assert!(contrast(&arbol, &igual).is_empty());

        let otro_nombre = NodeObservation {
            name: Some("Abrir".to_string()),
            ..igual.clone()
        };
        let d = contrast(&arbol, &otro_nombre);
        assert_eq!(d.len(), 1);
        assert!(matches!(d[0], Discrepancy::NameMismatch { .. }));

        let sin_foco = NodeObservation {
            focused: false,
            ..igual.clone()
        };
        let d = contrast(&arbol, &sin_foco);
        assert!(d.iter().any(|x| matches!(x, Discrepancy::FocusMismatch { .. })));

        // Ausencia en ambos lados: declarada, no discrepancia.
        let sin_nombre_arbol = NodeObservation {
            name: None,
            role: "push button".to_string(),
            focused: false,
        };
        let sin_nombre_obs = sin_nombre_arbol.clone();
        assert!(contrast(&sin_nombre_arbol, &sin_nombre_obs).is_empty());
        // Ausencia solo en un lado: sí es discrepancia de nombre.
        let d = contrast(&arbol, &sin_nombre_obs);
        assert!(d.iter().any(|x| matches!(x, Discrepancy::NameMismatch { .. })));
    }
}
