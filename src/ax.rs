//! BEG-009 — Veredictos puros de inspección AX y retorno de foco
//! en perfil de QA (espejo en Rust de `extension/ax-inspect.js`).
//!
//! La inspección AX real vive en el arnés CDP de QA
//! (`extension/tests/run-ax-chrome.mjs`): rol, nombre calculado,
//! estado y foco del control seleccionado con su contexto mínimo,
//! contrastados contra el árbol AX del renderizador. Este módulo
//! conserva, sin dependencias y sin I/O, las reglas que deciden los
//! veredictos:
//!
//! - un control sin nombre calculado se declara
//!   (`name: None`, `name_source: "none"`): jamás se inventa;
//! - el retorno de foco tras un diálogo solo constata igualdad con
//!   el origen: cualquier otro destino es hallazgo, nunca éxito;
//! - la salida de la tabulación del diálogo se detecta por el
//!   primer id focalizado fuera de su conjunto;
//! - el panel por teclado mueve solo un índice anunciado
//!   (`aria-activedescendant` en el panel real): sin envoltura.
//!
//! Límites declarados: este módulo no afirma locución ni sustituye
//! a un lector de pantalla real (ausente en el arnés), y la
//! extensión en producción sigue sin `debugger` ni
//! `host_permissions` (BEG-007 intacto): AX solo se lee por CDP en
//! el perfil de QA aislado.

/// Fuentes de nombre calculado admitidas. `"none"` exige
/// `name: None` (ausencia declarada).
pub const NAME_SOURCES: [&str; 6] = [
    "aria-label",
    "aria-labelledby",
    "label",
    "alt",
    "contents",
    "none",
];

const MAX_ROLE_LEN: usize = 32;
const MAX_NAME_LEN: usize = 120;

/// Inspección de un control en el perfil de QA: rol, nombre
/// calculado declarado, estado mínimo y contexto mínimo.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlInspection {
    pub id: String,
    pub tag: String,
    pub role: String,
    pub name: Option<String>,
    pub name_source: String,
    pub focused: bool,
    pub disabled: Option<bool>,
    pub checked: Option<bool>,
    pub form_id: String,
}

impl ControlInspection {
    /// Sin nombre calculado: declarado, nunca rellenado.
    pub fn sin_nombre_declarado(&self) -> bool {
        self.name.is_none() && self.name_source == "none"
    }

    /// Consistencia de la declaración: `none` ⇔ sin nombre; fuente
    /// conocida; rol en vocabulario minúscula-guion acotado; el
    /// nombre, si existe, no viaja vacío ni desborda el límite.
    pub fn validate(&self) -> Result<(), &'static str> {
        if !NAME_SOURCES.contains(&self.name_source.as_str()) {
            return Err("ax-invalid-name-source");
        }
        match (&self.name, self.name_source.as_str()) {
            (None, "none") => {}
            (_, "none") => return Err("ax-inconsistent-name"),
            (Some(n), _) if !n.is_empty() && n.chars().count() <= MAX_NAME_LEN => {}
            _ => return Err("ax-inconsistent-name"),
        }
        if self.role.is_empty()
            || self.role.chars().count() > MAX_ROLE_LEN
            || !self
                .role
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '-')
        {
            return Err("ax-invalid-role");
        }
        if !self.tag.is_empty()
            && !self
                .tag
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            return Err("ax-invalid-tag");
        }
        Ok(())
    }
}

/// Veredicto de retorno de foco tras abrir y cerrar un diálogo.
#[derive(Debug, Clone, PartialEq)]
pub struct DialogReturn {
    pub returns_focus: bool,
    pub tab_order_preserved: bool,
}

/// `returns_focus` exige el id del origen exacto (no `body` ni otro
/// control); el orden de tabulación se conserva solo si la
/// secuencia observada es idéntica antes y después.
pub fn evaluate_return(
    origin_id: &str,
    after_close_id: &str,
    tab_order_before: &[&str],
    tab_order_after: &[&str],
) -> DialogReturn {
    DialogReturn {
        returns_focus: !origin_id.is_empty() && after_close_id == origin_id,
        tab_order_preserved: tab_order_before == tab_order_after,
    }
}

/// Primer id de `sequence` fuera del conjunto del diálogo: la
/// tabulación se salió de lo esperado. `None` si nunca salió.
pub fn tab_escapes<'a>(sequence: &[&'a str], dialog_ids: &[&str]) -> Option<&'a str> {
    sequence.iter().find(|id| !dialog_ids.contains(id)).copied()
}

/// Estado del panel por teclado: índice anunciado y activación.
/// Espejo de `handlePanelKey`: flechas y `j`/`k` mueven con tope
/// (sin envoltura), `Home`/`End` saltan, `Enter`/espacio activan
/// la selección sin mover ningún foco.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelKey {
    pub index: i32,
    pub activate: bool,
}

pub fn panel_key(key: &str, index: i32, count: usize) -> PanelKey {
    if count == 0 {
        return PanelKey {
            index: -1,
            activate: false,
        };
    }
    let last = count as i32 - 1;
    let mut idx = index.clamp(0, last);
    let mut activate = false;
    match key {
        "ArrowDown" | "Down" | "j" => idx = (idx + 1).min(last),
        "ArrowUp" | "Up" | "k" => idx = (idx - 1).max(0),
        "Home" => idx = 0,
        "End" => idx = last,
        "Enter" | " " => activate = true,
        _ => {}
    }
    PanelKey {
        index: idx,
        activate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inspeccion(name: Option<&str>, source: &str) -> ControlInspection {
        ControlInspection {
            id: "abrir-ok".to_string(),
            tag: "BUTTON".to_string(),
            role: "button".to_string(),
            name: name.map(str::to_string),
            name_source: source.to_string(),
            focused: true,
            disabled: Some(false),
            checked: None,
            form_id: String::new(),
        }
    }

    #[test]
    fn control_con_nombre_valida() {
        let c = inspeccion(Some("Abrir diálogo correcto"), "contents");
        assert!(c.validate().is_ok());
        assert!(!c.sin_nombre_declarado());
    }

    #[test]
    fn sin_nombre_declarado_nunca_inventado() {
        let c = inspeccion(None, "none");
        assert!(c.validate().is_ok());
        assert!(c.sin_nombre_declarado());
        // Nombre fingido con fuente none, o vacío con fuente: fuera.
        assert!(inspeccion(Some("inventado"), "none")
            .validate()
            .is_err());
        assert!(inspeccion(Some(""), "aria-label").validate().is_err());
        assert!(inspeccion(None, "loterial").validate().is_err());
    }

    #[test]
    fn rol_y_tag_fuera_de_vocabulario_se_rechazan() {
        let mut c = inspeccion(Some("X"), "aria-label");
        c.role = "Button".to_string();
        assert!(c.validate().is_err());
        let mut c = inspeccion(Some("X"), "aria-label");
        c.tag = "button".to_string();
        assert!(c.validate().is_err());
    }

    #[test]
    fn retorno_correcto_y_roto() {
        let orden = ["enlace-ok", "aceptar", "abrir-ok", "sin-nombre"];
        let ok = evaluate_return("abrir-ok", "abrir-ok", &orden, &orden);
        assert!(ok.returns_focus);
        assert!(ok.tab_order_preserved);

        let roto = evaluate_return("abrir-roto", "btn-destino-roto", &orden, &orden);
        assert!(!roto.returns_focus, "el retorno roto es hallazgo");

        let al_body = evaluate_return("abrir-ok", "", &orden, &orden);
        assert!(!al_body.returns_focus);

        let mut cambiado = orden.to_vec();
        cambiado.swap(0, 1);
        let sin_orden = evaluate_return("abrir-ok", "abrir-ok", &orden, &cambiado);
        assert!(!sin_orden.tab_order_preserved);
    }

    #[test]
    fn escape_de_tabuletdetectado() {
        let dlg = ["dlg-suelto-primero", "dlg-suelto-cerrar"];
        assert_eq!(
            tab_escapes(&["dlg-suelto-primero", "dlg-suelto-cerrar"], &dlg),
            None
        );
        assert_eq!(
            tab_escapes(
                &["dlg-suelto-primero", "dlg-suelto-cerrar", "detras-suelto"],
                &dlg
            ),
            Some("detras-suelto")
        );
    }

    #[test]
    fn panel_sin_envoltura_y_sin_activar_en_vacio() {
        assert_eq!(panel_key("ArrowDown", 0, 3).index, 1);
        assert_eq!(panel_key("ArrowDown", 2, 3).index, 2);
        assert_eq!(panel_key("ArrowUp", 0, 3).index, 0);
        assert_eq!(panel_key("End", 0, 3).index, 2);
        assert_eq!(panel_key("Home", 2, 3).index, 0);
        let enter = panel_key("Enter", 1, 3);
        assert!(enter.activate && enter.index == 1);
        let vacio = panel_key("Enter", -1, 0);
        assert!(!vacio.activate && vacio.index == -1);
        let otra = panel_key("F9", 1, 3);
        assert!(otra.index == 1 && !otra.activate);
    }
}
