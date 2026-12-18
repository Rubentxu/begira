// BEG-009 — Inspección de control y retorno de foco en perfil de QA.
//
// Qué es: biblioteca de inspección SOLO para el arnés de pruebas
// (extension/tests/run-ax-chrome.mjs) y las páginas de ensayo. NO
// forma parte de la extensión en producción: manifest.json no la
// declara, background.js no la inyecta y content.js no la carga.
// La pestaña cotidiana sigue sin permiso `debugger` ni
// `host_permissions` (límite de BEG-007 intacto); todo el contraste
// AX va por CDP de página en un perfil de QA aislado.
//
// Qué calcula para un elemento (focalizado o indicado):
// - rol: explícito (`role`) o implícito por tag/tipo;
// - nombre calculado (accesible): aria-label → aria-labelledby →
//   <label> asociada → alt → contenido propio. Sin ninguna fuente:
//   name:null y nameSource:"none" — declarado, jamás inventado;
// - estado: focused siempre; disabled/checked/expanded/selected
//   cuando aplican (null si no aplican);
// - contexto mínimo: formulario contenedor (id/name) y contenedor
//   con rol/etiqueta si existe. Nunca valores del control.
//
// También: orden de tabulación observable, veredicto de retorno de
// foco tras un diálogo (puro y falsable) y un navegador de panel por
// teclado con aria-activedescendant que jamás llama a focus():
// navegar el panel no roba el foco de la página observada.
//
// Nada aquí afirma locución: no hay lector de pantalla real en el
// arnés. El árbol AX se contrasta por CDP (Accessibility) en el
// arnés; esta biblioteca trabaja sobre el DOM y declara su alcance.
(function () {
  "use strict";

  var MAX_NAME_LEN = 120;
  var MAX_CONTEXT_LEN = 80;

  function cleanText(raw) {
    return String(raw == null ? "" : raw)
      .replace(/[\u0000-\u001f\u007f]/g, " ")
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, MAX_NAME_LEN);
  }

  function attr(el, name) {
    try {
      if (el && typeof el.getAttribute === "function") {
        var v = el.getAttribute(name);
        return v == null ? "" : String(v);
      }
    } catch (e) { /* ilegible: vacío */ }
    return "";
  }

  function textOf(el) {
    try {
      return cleanText(el && (el.innerText != null ? el.innerText : el.textContent));
    } catch (e) {
      return "";
    }
  }

  function closest(el, selector) {
    try {
      if (el && typeof el.closest === "function") return el.closest(selector);
    } catch (e) { /* cae al recorrido manual */ }
    var node = el;
    var guard = 0;
    while (node && guard < 64) {
      guard += 1;
      var tag = String((node && node.tagName) || "").toLowerCase();
      var hit = false;
      if (selector === "form") hit = tag === "form";
      else if (selector === "label") hit = tag === "label";
      else if (selector === "fieldset") hit = tag === "fieldset";
      else if (selector === "[data-ax-container]") hit = !!attr(node, "data-ax-container");
      if (hit) return node;
      node = node.parentElement || node.parentNode || null;
    }
    return null;
  }

  function implicitRole(el) {
    var tag = String((el && el.tagName) || "").toUpperCase();
    var type = attr(el, "type").toLowerCase();
    switch (tag) {
      case "BUTTON": return "button";
      case "A": return attr(el, "href") ? "link" : "generic";
      case "TEXTAREA": return "textbox";
      case "SELECT": return attr(el, "multiple") || Number(attr(el, "size")) > 1 ? "listbox" : "combobox";
      case "IMG": return "img";
      case "H1": case "H2": case "H3": case "H4": case "H5": case "H6": return "heading";
      case "INPUT":
        if (type === "checkbox") return "checkbox";
        if (type === "radio") return "radio";
        if (type === "button" || type === "submit" || type === "reset" || type === "image") return "button";
        if (type === "search") return "searchbox";
        if (type === "range") return "slider";
        if (type === "number") return "spinbutton";
        return "textbox";
      default: return "generic";
    }
  }

  function explicitRole(el) {
    var raw = attr(el, "role").toLowerCase().slice(0, 32);
    return /^[a-z-]+$/.test(raw) && raw ? raw : "";
  }

  function labelledByText(doc, el) {
    var ids = attr(el, "aria-labelledby").split(/\s+/).filter(Boolean);
    if (!ids.length || !doc || typeof doc.getElementById !== "function") return "";
    var parts = [];
    ids.forEach(function (id) {
      try {
        var t = textOf(doc.getElementById(id));
        if (t) parts.push(t);
      } catch (e) { /* id ilegible: se omite */ }
    });
    return cleanText(parts.join(" "));
  }

  function labelText(doc, el) {
    var parts = [];
    try {
      var labs = el && el.labels;
      if (labs && typeof labs.length === "number") {
        for (var i = 0; i < labs.length; i++) {
          var t = textOf(labs[i]);
          if (t) parts.push(t);
        }
      }
    } catch (e) { /* sin labels programáticas */ }
    if (!parts.length && doc && el && el.id && typeof doc.querySelectorAll === "function") {
      try {
        var found = doc.querySelectorAll('label[for="' + String(el.id).replace(/"/g, "") + '"]');
        for (var j = 0; j < (found ? found.length : 0); j++) {
          var t2 = textOf(found[j]);
          if (t2) parts.push(t2);
        }
      } catch (e) { /* selector no fiable: se omite */ }
    }
    if (!parts.length) {
      var wrap = closest(el, "label");
      if (wrap) {
        var t3 = textOf(wrap);
        if (t3) parts.push(t3);
      }
    }
    return cleanText(parts.join(" "));
  }

  // Nombre calculado: primera fuente con texto gana. Sin fuente,
  // null/"none" (declarado). El `value` de un control jamás es su
  // nombre aquí: un input sin etiqueta queda sin nombre aunque
  // tenga valor tecleado.
  function accessibleName(doc, el) {
    var labelled = labelledByText(doc, el);
    if (labelled) return { name: labelled, nameSource: "aria-labelledby" };
    var ariaLabel = cleanText(attr(el, "aria-label"));
    if (ariaLabel) return { name: ariaLabel, nameSource: "aria-label" };
    var lab = labelText(doc, el);
    if (lab) return { name: lab, nameSource: "label" };
    var tag = String((el && el.tagName) || "").toUpperCase();
    if (tag === "IMG" || (tag === "INPUT" && attr(el, "type").toLowerCase() === "image")) {
      var alt = cleanText(attr(el, "alt"));
      if (alt) return { name: alt, nameSource: "alt" };
    }
    var role = explicitRole(el) || implicitRole(el);
    if (tag === "BUTTON" || tag === "A" || role === "button" || role === "link" || role === "checkbox" || role === "radio") {
      var own = textOf(el);
      if (own) return { name: own, nameSource: "contents" };
    }
    return { name: null, nameSource: "none" };
  }

  function boolOrNull(v) { return typeof v === "boolean" ? v : null; }

  function inspectElement(doc, el) {
    if (!el) return null;
    var tag = String(el.tagName || "OTHER").toUpperCase().slice(0, 16);
    var named = accessibleName(doc, el);
    var form = null;
    try { form = el.form || closest(el, "form"); } catch (e) { form = null; }
    var container = closest(el, "[data-ax-container]")
      || closest(el, "fieldset");
    var containerLabel = "";
    if (container) {
      containerLabel = cleanText(attr(container, "aria-label"));
      if (!containerLabel && String(container.tagName || "").toUpperCase() === "FIELDSET") {
        try {
          var legend = container.querySelector
            ? container.querySelector("legend")
            : null;
          containerLabel = textOf(legend).slice(0, MAX_CONTEXT_LEN);
        } catch (e) { containerLabel = ""; }
      }
    }
    var ariaDisabled = attr(el, "aria-disabled") === "true";
    var disabled = null;
    if (typeof el.disabled === "boolean") disabled = !!el.disabled || ariaDisabled;
    else if (attr(el, "aria-disabled")) disabled = ariaDisabled;
    var checked = null;
    if (typeof el.checked === "boolean") checked = !!el.checked;
    else if (attr(el, "aria-checked")) checked = attr(el, "aria-checked") === "true";
    var expanded = attr(el, "aria-expanded") ? attr(el, "aria-expanded") === "true" : null;
    var selected = null;
    if (typeof el.selected === "boolean") selected = !!el.selected;
    else if (attr(el, "aria-selected")) selected = attr(el, "aria-selected") === "true";
    return {
      id: String(el.id || ""),
      tag: tag,
      role: explicitRole(el) || implicitRole(el),
      name: named.name,
      nameSource: named.nameSource,
      states: {
        focused: !!doc && doc.activeElement === el,
        disabled: disabled,
        checked: checked,
        expanded: expanded,
        selected: selected,
      },
      context: {
        formId: form ? String(form.id || "").slice(0, 64) : "",
        formName: form ? String(attr(form, "name") || "").slice(0, 64) : "",
        containerRole: container ? (explicitRole(container) || String(container.tagName || "").toLowerCase()) : "",
        containerLabel: containerLabel.slice(0, MAX_CONTEXT_LEN),
      },
    };
  }

  function inspectFocused(doc) {
    if (!doc) return null;
    var el = doc.activeElement || null;
    if (!el || String(el.tagName || "").toUpperCase() === "BODY") {
      return { focused: false, id: "", tag: el ? "BODY" : "NONE", role: "generic", name: null, nameSource: "none", states: { focused: false, disabled: null, checked: null, expanded: null, selected: null }, context: { formId: "", formName: "", containerRole: "", containerLabel: "" } };
    }
    return inspectElement(doc, el);
  }

  function isTabbableCandidate(el) {
    try {
      if (typeof el.disabled === "boolean" && el.disabled) return false;
      if (attr(el, "disabled") !== "" && String(el.tagName || "").toUpperCase() !== "FIELDSET") return false;
      var ti = typeof el.tabIndex === "number" ? el.tabIndex : null;
      if (ti !== null && ti < 0) return false;
      if (ti === null && attr(el, "tabindex")) {
        var parsed = parseInt(attr(el, "tabindex"), 10);
        if (!isNaN(parsed) && parsed < 0) return false;
      }
      if (typeof el.getClientRects === "function") {
        if (!el.getClientRects().length) return false;
      }
      return true;
    } catch (e) {
      return false;
    }
  }

  var TABBABLE_SELECTOR = "a[href], button, input, select, textarea, [tabindex]";

  // Identidad de un nodo sin id dentro de un documento (BEG-093):
  // el par (documento, nodo) recibe un token único en cuanto se
  // observa y lo conserva en ese documento, ocupe la posición que
  // ocupe. Jamás el índice en la lista: con tag:índice, reordenar
  // dos botones idénticos sin id dejaba la secuencia intacta
  // ("button:0", "button:1") y la reordenación era invisible. El
  // contador vive en el factory y nunca se reutiliza, así que un
  // nodo sustituido recibe token nuevo y un documento nuevo
  // (navegación) no hereda tokens del anterior, ni siquiera si un
  // doble reutilizara los objetos. El epoch por inyección evita
  // además que una reinyección tras navegar emita el primer token
  // otra vez. Formato: tag#epoch-n (p. ej. button#k3f9a2-3). Sin
  // WeakMap utilizable (no ocurre en Node ni en Chrome), el token
  // es efímero por llamada: degradación declarada, nunca índice.
  var anonSeq = 0;
  var anonEpoch = Math.floor(Math.random() * 0xffffffff).toString(36);
  var anonByDoc = typeof WeakMap === "function" ? new WeakMap() : null;

  function anonymousIdentity(doc, el) {
    var tag = String((el && el.tagName) || "other").toLowerCase();
    function fresh() {
      anonSeq += 1;
      return tag + "#" + anonEpoch + "-" + anonSeq;
    }
    var usableDoc = !!doc && (typeof doc === "object" || typeof doc === "function");
    var usableEl = !!el && (typeof el === "object" || typeof el === "function");
    if (!anonByDoc || !usableDoc || !usableEl) return fresh();
    var byNode = anonByDoc.get(doc);
    if (!byNode) {
      byNode = new WeakMap();
      anonByDoc.set(doc, byNode);
    }
    var token = byNode.get(el);
    if (!token) {
      token = fresh();
      byNode.set(el, token);
    }
    return token;
  }

  // Orden de tabulación observable: tabindex>0 primero (ascendente),
  // después el orden del documento. Identificador: id si existe;
  // si no, la identidad del nodo en este documento (anonymousIdentity).
  // Nunca valores.
  function collectTabbable(doc) {
    var els = [];
    try {
      var found = doc && typeof doc.querySelectorAll === "function"
        ? doc.querySelectorAll(TABBABLE_SELECTOR)
        : [];
      for (var i = 0; i < (found ? found.length : 0); i++) {
        if (isTabbableCandidate(found[i])) els.push(found[i]);
      }
    } catch (e) { return []; }
    var decorated = els.map(function (el, idx) {
      var ti = 0;
      if (typeof el.tabIndex === "number" && el.tabIndex > 0) ti = el.tabIndex;
      else if (attr(el, "tabindex")) {
        var p = parseInt(attr(el, "tabindex"), 10);
        if (!isNaN(p) && p > 0) ti = p;
      }
      return { el: el, idx: idx, ti: ti };
    });
    decorated.sort(function (a, b) {
      var ga = a.ti > 0 ? 0 : 1;
      var gb = b.ti > 0 ? 0 : 1;
      if (ga !== gb) return ga - gb;
      if (a.ti !== b.ti) return a.ti - b.ti;
      return a.idx - b.idx;
    });
    return decorated.map(function (d) {
      return String(d.el.id || "").trim()
        ? String(d.el.id)
        : anonymousIdentity(doc, d.el);
    });
  }

  function sameSequence(a, b) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    for (var i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
    return true;
  }

  // Veredicto puro de retorno de foco tras un diálogo. `returnsFocus`
  // exige igualdad exacta con el origen; cualquier otro destino
  // (body, otro control) es false y debe mostrarse como hallazgo.
  function evaluateDialogReturn(input) {
    var originId = String((input && input.originId) || "");
    var afterCloseId = String((input && input.afterCloseId) || "");
    return {
      originId: originId,
      afterCloseId: afterCloseId,
      returnsFocus: !!originId && afterCloseId === originId,
      tabOrderPreserved: sameSequence(input && input.tabOrderBefore, input && input.tabOrderAfter),
    };
  }

  // ¿Escapa la tabulación del diálogo durante `sequence` (ids
  // focalizados en orden)? Primer id fuera del conjunto del diálogo.
  function tabEscape(sequence, dialogIds) {
    var inside = new Set(dialogIds || []);
    var seq = Array.isArray(sequence) ? sequence : [];
    for (var i = 0; i < seq.length; i++) {
      if (!inside.has(seq[i])) {
        return { escapes: true, escapedAt: seq[i], index: i, sequence: seq.slice() };
      }
    }
    return { escapes: false, escapedAt: null, index: -1, sequence: seq.slice() };
  }

  // ── Panel por teclado sin robar el foco ──
  // Máquina de estado pura: las flechas mueven el índice de
  // «selección anunciada» (aria-activedescendant en el panel real);
  // jamás se llama a focus() sobre las opciones ni se mueve
  // document.activeElement. Enter/Espacio = activar la selección.
  // Sin envoltura: en los extremos se queda (declarado en tests).

  function handlePanelKey(key, state) {
    var count = Math.max(0, Number(state && state.count) || 0);
    var index = count === 0 ? -1 : Math.min(Math.max(0, Number(state && state.index) || 0), count - 1);
    var activate = false;
    switch (String(key || "")) {
      case "ArrowDown": case "Down": case "j":
        if (count) index = Math.min(count - 1, index + 1);
        break;
      case "ArrowUp": case "Up": case "k":
        if (count) index = Math.max(0, index - 1);
        break;
      case "Home":
        if (count) index = 0;
        break;
      case "End":
        if (count) index = count - 1;
        break;
      case "Enter": case " ":
        activate = count > 0;
        break;
      default:
        break;
    }
    return { index: count === 0 ? -1 : index, count: count, activate: activate };
  }

  // Panel real mínimo: contenedor con tabindex=0 (lo focaliza la
  // persona usuaria con Tab/clic; el navegador nunca focaliza por
  // programa) y opciones anunciadas vía aria-activedescendant.
  function createPanelNavigator(container, rows, onActivate) {
    var items = Array.isArray(rows) ? rows : [];
    var state = { index: items.length ? 0 : -1, count: items.length };
    function renderOptions() {
      if (!container) return;
      try { container.innerHTML = ""; } catch (e) { /* contenedor no renderizable */ }
      items.forEach(function (row, i) {
        var opt = null;
        try {
          opt = container.ownerDocument.createElement("div");
          opt.id = "ax-row-" + i;
          opt.setAttribute("role", "option");
          opt.setAttribute("aria-selected", i === state.index ? "true" : "false");
          opt.textContent = String((row && row.label) || "");
        } catch (e) { opt = null; }
        if (opt) { try { container.appendChild(opt); } catch (e) { /* noop */ } }
      });
      syncDescendant();
    }
    function syncDescendant() {
      if (!container) return;
      try {
        if (state.index >= 0) container.setAttribute("aria-activedescendant", "ax-row-" + state.index);
        else container.removeAttribute("aria-activedescendant");
        var kids = container.children;
        if (kids) {
          for (var i = 0; i < kids.length; i++) {
            kids[i].setAttribute("aria-selected", i === state.index ? "true" : "false");
          }
        }
      } catch (e) { /* contenedor sin atributos: el estado sigue en memoria */ }
    }
    function onKeyDown(e) {
      var next = handlePanelKey(e && e.key, state);
      state = { index: next.index, count: next.count };
      syncDescendant();
      if (next.activate && typeof onActivate === "function") {
        onActivate(items[state.index] || null, state.index);
      }
      if (e && typeof e.preventDefault === "function"
          && ["ArrowDown", "ArrowUp", "Home", "End"].indexOf(String(e.key || "")) !== -1) {
        e.preventDefault();
      }
      return next;
    }
    if (container && typeof container.addEventListener === "function") {
      container.addEventListener("keydown", onKeyDown);
    }
    renderOptions();
    return {
      getState: function () { return { index: state.index, count: state.count }; },
      setRows: function (nextRows) {
        items = Array.isArray(nextRows) ? nextRows : [];
        state = {
          index: items.length ? Math.min(Math.max(0, state.index), items.length - 1) : -1,
          count: items.length,
        };
        renderOptions();
      },
      handleKey: onKeyDown,
      rows: function () { return items.slice(); },
    };
  }

  globalThis.__begiraAxFactory = {
    inspectElement: inspectElement,
    inspectFocused: inspectFocused,
    accessibleName: accessibleName,
    implicitRole: implicitRole,
    collectTabbable: collectTabbable,
    evaluateDialogReturn: evaluateDialogReturn,
    tabEscape: tabEscape,
    sameSequence: sameSequence,
    handlePanelKey: handlePanelKey,
    createPanelNavigator: createPanelNavigator,
  };
})();
