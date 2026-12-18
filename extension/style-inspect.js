// BEG-012 — Inspector de estilos en perfil de QA.
//
// Qué es: biblioteca de inspección SOLO para el arnés de pruebas
// (extension/tests/run-style-chrome.mjs) y las páginas de ensayo.
// NO forma parte de la extensión en producción: manifest.json no
// la declara, background.js no la inyecta y content.js no la
// carga. La pestaña cotidiana sigue sin permiso `debugger` ni
// `host_permissions` (límite de BEG-007 intacto); todo el contraste
// va por CDP de página en un perfil de QA aislado.
//
// Qué calcula para un elemento marcado/seleccionado (AC1):
// - geometría: rect, escala (devicePixelRatio, escala de
//   visualViewport, tamaño de ventana) y truncamiento medido
//   (scrollWidth/clientWidth y scrollHeight/clientHeight con
//   tolerancia de 1px; truncado solo si hay desborde y recorte);
// - CSS calculado relevante: familia, tamaño y peso de fuente,
//   line-height, white-space, text-overflow y overflow;
// - fuente cargada: document.fonts.check(familia) y las caras
//   FontFace coincidentes (familia/peso/estado) si las hay;
// - variante/componente/tema observables: data-variant,
//   data-component, data-theme, clases y variables CSS (--*)
//   resueltas en el elemento. Sin observables: null/"" declarado;
// - reglas que ganan vía CSSOM: selector y procedencia (índice y
//   href de la hoja) de las reglas cuyo selector casa con el
//   elemento y declaran propiedades relevantes o variables.
//
// Clasificación de token (AC2): una desviación solo es defecto
// si hay referencia identificable (aplicable y con nombre:
// opts.referenceApplicable más opts.reference, o atributo
// data-token-reference en la propia página) y valor esperado
// declarado que no equivale al medido. Sin referencia
// identificable es propuesta de diseño, jamás error; sin
// medida (tomada o esperada) queda pendiente. 20px y 1.25rem
// equivalen con raíz de 16px cuando la propiedad es escalable
// y el contexto lo permite. La desigualdad comparable registra
// regla, variante, dimensión y contexto.
//
// Evidencia visual (AC3): opcional y acotada al rect del elemento
// (margen acotado por opts.margin, tope 64px). Si la región
// incluye campos excluidos (input/textarea/select con valor o
// [data-begira-excluded]) se omite siempre: no hay máscara fiable
// en esta entrega, así que la inspección lo declara y sigue con
// el resto. Ninguna captura de página completa. Los valores de
// los campos jamás entran en el resultado.
(function () {
  "use strict";

  var MAX_CLASSES = 16;
  var MAX_DATA_ATTRS = 16;
  var MAX_RULES = 20;
  var MAX_FACES = 8;
  var MAX_VAR_PROBES = 64;
  var MAX_MARGIN = 64;
  var TOLERANCE_PX = 1;

  var RELEVANT_PROPS = [
    "font-family", "font-size", "font-weight", "line-height",
    "white-space", "text-overflow", "overflow-x", "overflow-y",
    "display", "color", "background-color",
  ];

  function str(v, max) {
    var s = String(v == null ? "" : v)
      .replace(/[\u0000-\u001f\u007f]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
    return max ? s.slice(0, max) : s;
  }

  function num(v, fallback) {
    var n = Number(v);
    return isFinite(n) ? n : (fallback || 0);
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

  function viewOf(doc) {
    try {
      if (doc && doc.defaultView) return doc.defaultView;
    } catch (e) { /* sin vista */ }
    return globalThis;
  }

  function computedOf(doc, el) {
    var view = viewOf(doc);
    try {
      if (view && typeof view.getComputedStyle === "function") {
        return view.getComputedStyle(el);
      }
    } catch (e) { /* sin estilo calculado */ }
    try {
      if (typeof globalThis.getComputedStyle === "function") {
        return globalThis.getComputedStyle(el);
      }
    } catch (e) { /* idem */ }
    return null;
  }

  function propOf(style, name) {
    if (!style) return "";
    try {
      if (typeof style.getPropertyValue === "function") {
        return str(style.getPropertyValue(name));
      }
      var direct = style[name];
      if (typeof direct === "string") return str(direct);
    } catch (e) { /* ilegible */ }
    return "";
  }

  function camelOf(style, name) {
    if (!style || !name) return "";
    try {
      var v = style[name];
      if (typeof v === "string") return str(v);
    } catch (e) { /* ilegible */ }
    return "";
  }

  // Primera familia de font-family, sin comillas conservadoras:
  // "BegiraEnsayo", Arial, sans-serif → BegiraEnsayo.
  function firstFontFamily(fontFamily) {
    var parts = String(fontFamily || "").split(",");
    for (var i = 0; i < parts.length; i++) {
      var p = parts[i].trim().replace(/^["']|["']$/g, "").trim();
      if (p) return p.slice(0, 80);
    }
    return "";
  }

  // Truncamiento por medición (puro): desborde real más allá de la
  // tolerancia y recorte aplicado. Sin recorte hay desborde, no
  // truncamiento visual afirmable.
  function measureTruncation(m) {
    var input = m || {};
    var scrollWidth = num(input.scrollWidth);
    var clientWidth = num(input.clientWidth);
    var scrollHeight = num(input.scrollHeight);
    var clientHeight = num(input.clientHeight);
    var overflowX = str(input.overflowX || input.overflow_x || "");
    var overflowY = str(input.overflowY || input.overflow_y || "");
    var textOverflow = str(input.textOverflow || input.text_overflow || "");
    var horizontalOverflow = scrollWidth > clientWidth + TOLERANCE_PX;
    var verticalOverflow = scrollHeight > clientHeight + TOLERANCE_PX;
    var clippedX = /hidden|clip/.test(overflowX);
    var clippedY = /hidden|clip/.test(overflowY);
    var isTruncated = (horizontalOverflow && clippedX)
      || (verticalOverflow && clippedY);
    var axis = "none";
    if (isTruncated && horizontalOverflow && verticalOverflow && clippedX && clippedY) axis = "both";
    else if (isTruncated && horizontalOverflow && clippedX) axis = "horizontal";
    else if (isTruncated && verticalOverflow && clippedY) axis = "vertical";
    return {
      isTruncated: isTruncated,
      axis: axis,
      horizontalOverflow: horizontalOverflow,
      verticalOverflow: verticalOverflow,
      textOverflowEllipsis: textOverflow === "ellipsis",
      scrollWidth: scrollWidth,
      clientWidth: clientWidth,
      scrollHeight: scrollHeight,
      clientHeight: clientHeight,
    };
  }

  function normalizeValue(v) {
    return str(v).toLowerCase();
  }

  // Dimensión de diseño de una propiedad: escala tipográfica,
  // ancho u horizontal, densidad (espaciado y bloque). null
  // cuando no es una longitud escalable (font-weight, color,
  // opacity…): ahí no cabe equivalencia de unidades.
  function dimensionOfProperty(property) {
    var p = str(property).toLowerCase();
    if (p === "font-size" || p === "line-height" || p === "letter-spacing" || p === "word-spacing") return "escala";
    if (p === "width" || p === "min-width" || p === "max-width" || p === "flex-basis"
      || p === "inline-size" || p === "min-inline-size" || p === "max-inline-size") return "ancho";
    if (p === "height" || p === "min-height" || p === "max-height"
      || p === "block-size" || p === "min-block-size" || p === "max-block-size") return "densidad";
    if (p === "margin" || p === "padding" || p === "gap" || p === "row-gap" || p === "column-gap"
      || p === "inset" || p === "top" || p === "right" || p === "bottom" || p === "left") return "densidad";
    if (/^(?:margin|padding|scroll-margin|scroll-padding)-/.test(p)) return "densidad";
    if (/^inset-/.test(p)) return "densidad";
    if (p.indexOf("border-") === 0 && /(?:width|radius)$/.test(p)) return "densidad";
    return null;
  }

  function parseLengthValue(v) {
    var m = str(v).toLowerCase().match(/^([+-]?(?:\d+(?:\.\d+)?|\.\d+))(px|rem|em|%)?$/);
    if (!m) return null;
    return { value: parseFloat(m[1]), unit: m[2] || "" };
  }

  // Base de conversión válida (>0); null si no sirve. Acepta
  // número o texto tipo "16"/"16px".
  function validBase(v) {
    if (v == null || v === "") return null;
    var n = parseFloat(str(v));
    return isFinite(n) && n > 0 ? n : null;
  }

  // Equivalencia de longitudes más allá del texto: px↔rem con
  // la raíz declarada (16px si nadie la declara; raíz inválida,
  // sin conversión), em solo con base em explícita (depende del
  // padre, no de la raíz). % y sin unidad no convierten a px:
  // un line-height sin unidad es multiplicador, no longitud.
  // Solo en propiedades escalables.
  function lengthsEquivalent(expected, actual, property, rootPx, emBasePx) {
    if (!dimensionOfProperty(property)) return false;
    var e = parseLengthValue(expected);
    var a = parseLengthValue(actual);
    if (!e || !a) return false;
    function toPx(x) {
      if (x.unit === "px") return x.value;
      if (x.unit === "rem") return rootPx != null ? x.value * rootPx : null;
      if (x.unit === "em") return emBasePx != null ? x.value * emBasePx : null;
      return null;
    }
    if (e.value === 0 && a.value === 0 && e.unit !== "%" && a.unit !== "%") return true;
    if (e.unit === "" && a.unit === "") return Math.abs(e.value - a.value) <= 1e-9;
    var ep = toPx(e);
    var ap = toPx(a);
    if (ep == null || ap == null) return false;
    return Math.abs(ep - ap) <= 0.01;
  }

  // Contexto observado, distinguido: escala (visualViewport),
  // ancho (innerWidth) y densidad (devicePixelRatio). Acepta
  // las claves en español o los nombres de geometry.scale.
  function tokenContextOf(spec) {
    var c = (spec && spec.context) || {};
    function numOrNull(v) {
      if (v == null || v === "") return null;
      var n = parseFloat(str(v));
      return isFinite(n) ? n : null;
    }
    return {
      escala: numOrNull(c.escala != null ? c.escala : c.visualViewportScale),
      ancho: numOrNull(c.ancho != null ? c.ancho : c.innerWidth),
      densidad: numOrNull(c.densidad != null ? c.densidad : c.devicePixelRatio),
    };
  }

  // Clasificación de desviación de token (pura, AC2). Matriz:
  // sin medida tomada, o sin valor esperado con referencia
  // identificable: "pending", jamás defecto. Sin referencia
  // identificable (no aplicable o sin nombre): propuesta de
  // diseño, jamás defecto. Con referencia identificable y
  // equivalencia (texto o px/rem según raíz, propiedad y
  // contexto): conforme. Desigualdad comparable con referencia
  // identificable: defecto registrando regla, variante,
  // dimensión (escala/ancho/densidad) y contexto observado.
  function classifyTokenDeviation(input) {
    var spec = input || {};
    var property = str(spec.property || "");
    var expected = str(spec.expected == null ? "" : spec.expected);
    var actual = str(spec.actual == null ? "" : spec.actual);
    var applicable = spec.referenceApplicable === true;
    var reference = str(spec.reference || "");
    var ruleInput = spec.rule != null ? spec.rule : spec.selector;
    var rule = ruleInput && typeof ruleInput === "object" ? str(ruleInput.selector || "") : str(ruleInput || "");
    var variant = str(spec.variant || "");
    var dimensionInput = str(spec.dimension || "").toLowerCase();
    var dimension = dimensionInput === "escala" || dimensionInput === "ancho" || dimensionInput === "densidad"
      ? dimensionInput : dimensionOfProperty(property);
    var context = tokenContextOf(spec);
    var rootInput = spec.rootFontSize != null ? spec.rootFontSize
      : (spec.rootFontSizePx != null ? spec.rootFontSizePx : spec.rootFontPx);
    var rootPx = rootInput == null ? 16 : validBase(rootInput);
    var emBasePx = spec.emBasePx != null ? validBase(spec.emBasePx) : null;

    function result(classification, isDefect, reason) {
      return {
        property: property,
        expected: expected || null,
        actual: actual || null,
        classification: classification,
        isDefect: isDefect,
        reason: reason,
        reference: reference || null,
        rule: rule || null,
        variant: variant || null,
        dimension: dimension,
        context: context,
      };
    }

    if (!actual) return result("pending", false, "sin-medida");
    var identifiable = applicable && reference !== "";
    if (!identifiable) {
      return result("design-proposal", false,
        applicable ? "sin-referencia-identificable" : "sin-referencia-aplicable");
    }
    if (!expected) return result("pending", false, "sin-medida");
    if (normalizeValue(expected) === normalizeValue(actual)) {
      return result("conforming", false, "coincide-con-la-referencia");
    }
    if (lengthsEquivalent(expected, actual, property, rootPx, emBasePx)) {
      return result("conforming", false, "equivalente-con-la-referencia");
    }
    return result("token-defect", true, "desvia-de-la-referencia-aplicable");
  }

  // Decisión de evidencia visual (pura, AC3). Sin petición:
  // not-requested. Con campos excluidos en la región: omitida con
  // la frase obligada. En caso contrario: permitida con el clip
  // acotado ya calculado.
  function visualEvidenceDecision(input) {
    var spec = input || {};
    if (!spec.requested) {
      return { requested: false, status: "not-requested", reason: "", clip: null };
    }
    if (spec.hasExcludedFields) {
      return {
        requested: true,
        status: "omitted-excluded-fields",
        reason: "evidencia visual omitida: región con campos excluidos",
        clip: null,
      };
    }
    return {
      requested: true,
      status: "allowed",
      reason: "",
      clip: spec.clip || null,
    };
  }

  function boundedClip(rect, margin, dpr) {
    var m = Math.min(MAX_MARGIN, Math.max(0, num(margin)));
    var x = Math.max(0, num(rect && rect.x) - m);
    var y = Math.max(0, num(rect && rect.y) - m);
    var width = Math.max(0, num(rect && rect.width) + 2 * m);
    var height = Math.max(0, num(rect && rect.height) + 2 * m);
    return {
      x: Math.round(x * 100) / 100,
      y: Math.round(y * 100) / 100,
      width: Math.round(width * 100) / 100,
      height: Math.round(height * 100) / 100,
      scale: num(dpr, 1) || 1,
    };
  }

  function classListOf(el) {
    var out = [];
    try {
      var list = el && el.classList;
      if (list && typeof list.length === "number" && typeof list.item === "function") {
        for (var i = 0; i < Math.min(MAX_CLASSES, list.length); i++) {
          var c = list.item(i);
          if (c) out.push(str(c, 80));
        }
        return out;
      }
    } catch (e) { /* cae a className */ }
    var raw = attr(el, "class") || String((el && el.className) || "");
    raw.split(/\s+/).forEach(function (c) {
      if (c && out.length < MAX_CLASSES) out.push(str(c, 80));
    });
    return out;
  }

  function hasClass(el, name) {
    try {
      if (el && el.classList && typeof el.classList.contains === "function") {
        return !!el.classList.contains(name);
      }
    } catch (e) { /* cae a className */ }
    return classListOf(el).indexOf(name) !== -1;
  }

  function dataAttrsOf(el) {
    var out = {};
    var found = 0;
    try {
      var attrs = el && el.attributes;
      if (attrs && typeof attrs.length === "number") {
        for (var i = 0; i < attrs.length && found < MAX_DATA_ATTRS; i++) {
          var a = attrs[i];
          var name = a && a.name ? String(a.name) : "";
          if (name.indexOf("data-") === 0) {
            out[name.slice(0, 64)] = str(a.value, 120);
            found += 1;
          }
        }
        return out;
      }
    } catch (e) { /* cae a la lista conocida */ }
    ["data-variant", "data-component", "data-theme",
      "data-expected-font-size", "data-token-reference"].forEach(function (name) {
      if (found >= MAX_DATA_ATTRS) return;
      var v = attr(el, name);
      if (v) { out[name] = str(v, 120); found += 1; }
    });
    return out;
  }

  function closestWithAttr(el, name) {
    var node = el;
    var guard = 0;
    while (node && guard < 64) {
      guard += 1;
      if (attr(node, name)) return node;
      node = node.parentElement || node.parentNode || null;
    }
    return null;
  }

  function themeOf(doc, el, view) {
    var dataTheme = str(attr(el, "data-theme"));
    var rootTheme = "";
    try { rootTheme = str(attr(doc && doc.documentElement, "data-theme")); }
    catch (e) { rootTheme = ""; }
    var name = dataTheme || rootTheme;
    if (!name) {
      var roots = [];
      try { if (doc.documentElement) roots.push(doc.documentElement); } catch (e) { /* noop */ }
      try { if (doc.body) roots.push(doc.body); } catch (e) { /* noop */ }
      if (el) roots.push(el);
      for (var i = 0; i < roots.length && !name; i++) {
        if (hasClass(roots[i], "tema-oscuro") || hasClass(roots[i], "theme-dark") || hasClass(roots[i], "dark")) name = "oscuro";
        else if (hasClass(roots[i], "tema-claro") || hasClass(roots[i], "theme-light") || hasClass(roots[i], "light")) name = "claro";
      }
    }
    var scheme = "";
    try {
      if (view && typeof view.matchMedia === "function") {
        if (view.matchMedia("(prefers-color-scheme: dark)").matches) scheme = "oscuro";
        else if (view.matchMedia("(prefers-color-scheme: light)").matches) scheme = "claro";
      }
    } catch (e) { scheme = ""; }
    if (!name) name = scheme || "no-determinado";
    return { name: name === "dark" ? "oscuro" : (name === "light" ? "claro" : name), colorScheme: scheme || null };
  }

  function fontInfo(doc, computed) {
    var family = firstFontFamily(propOf(computed, "font-family"));
    var weight = camelOf(computed, "fontWeight") || propOf(computed, "font-weight");
    var faces = [];
    var checkLoaded = null;
    try {
      var fonts = doc && doc.fonts;
      if (fonts) {
        if (typeof fonts.check === "function" && family) {
          checkLoaded = !!fonts.check(str(weight || "400") + " 16px \"" + family + "\"");
        }
        var all = null;
        try { all = Array.from(fonts); } catch (e) { all = null; }
        if (!all && fonts && Array.isArray(fonts.faces)) all = fonts.faces;
        if (all) {
          for (var i = 0; i < all.length && faces.length < MAX_FACES; i++) {
            var f = all[i];
            var fam = str(f && f.family).replace(/^["']|["']$/g, "");
            if (family && fam.toLowerCase() !== family.toLowerCase()) continue;
            faces.push({
              family: fam,
              weight: str(f && f.weight),
              style: str(f && f.style),
              status: str(f && f.status),
            });
          }
        }
      }
    } catch (e) { /* fuentes no observables: declarado abajo */ }
    return { family: family || null, weight: str(weight) || null, checkLoaded: checkLoaded, faces: faces };
  }

  function ruleStyleValues(style) {
    var out = {};
    if (!style) return out;
    RELEVANT_PROPS.forEach(function (prop) {
      var v = "";
      try {
        if (typeof style.getPropertyValue === "function") v = str(style.getPropertyValue(prop));
      } catch (e) { v = ""; }
      if (v) out[prop] = v;
    });
    var names = [];
    try {
      if (typeof style.length === "number") {
        for (var i = 0; i < style.length; i++) names.push(style[i]);
      }
    } catch (e) { names = []; }
    names.forEach(function (name) {
      var n = String(name || "");
      if (n.indexOf("--") === 0) {
        var v = "";
        try { v = str(style.getPropertyValue(n)); } catch (e) { v = ""; }
        if (v) out[n] = v;
      }
    });
    return out;
  }

  function collectWinnable(doc, el) {
    var rules = [];
    var varNames = [];
    var seenVar = {};
    function consider(rule, sheetIndex, href) {
      if (!rule || rules.length >= MAX_RULES) return;
      var selector = str(rule.selectorText || "");
      if (!selector) return;
      var matches = false;
      try { matches = typeof el.matches === "function" ? !!el.matches(selector) : false; }
      catch (e) { matches = false; }
      var isRootRule = /^(?::root|html|body)\b/.test(selector.trim());
      if (!matches && !isRootRule) return;
      var decls = ruleStyleValues(rule.style);
      Object.keys(decls).forEach(function (k) {
        if (k.indexOf("--") === 0 && !seenVar[k] && varNames.length < MAX_VAR_PROBES) {
          seenVar[k] = true;
          varNames.push(k);
        }
      });
      if (matches) {
        var relevant = {};
        Object.keys(decls).forEach(function (k) {
          if (k.indexOf("--") !== 0) relevant[k] = decls[k];
        });
        rules.push({
          selector: selector.slice(0, 200),
          provenance: { sheetIndex: sheetIndex, href: href ? str(href, 200) : null },
          declarations: relevant,
        });
      }
    }
    function walk(ruleList, sheetIndex, href) {
      if (!ruleList || rules.length >= MAX_RULES) return;
      for (var i = 0; i < ruleList.length && rules.length < MAX_RULES; i++) {
        var rule = ruleList[i];
        try {
          // Una regla de estilo puede llevar cssRules (reglas
          // anidadas) además de selectorText: se considera a sí
          // misma primero y después recorre lo anidado. Las de
          // grupo (@media) no tienen selector: solo se recorren.
          if (rule && rule.selectorText) consider(rule, sheetIndex, href);
          if (rule && rule.cssRules) walk(rule.cssRules, sheetIndex, href);
        } catch (e) { /* regla ilegible (p. ej. origen cruzado): se salta */ }
      }
    }
    var sheets = null;
    try { sheets = doc && doc.styleSheets; } catch (e) { sheets = null; }
    if (sheets) {
      for (var s = 0; s < sheets.length && rules.length < MAX_RULES; s++) {
        var sheet = sheets[s];
        var href = null;
        var cssRules = null;
        try { href = sheet.href || null; cssRules = sheet.cssRules; }
        catch (e) { href = null; cssRules = null; }
        walk(cssRules, s, href);
      }
    }
    return { rules: rules, varNames: varNames };
  }

  function resolveVars(computed, varNames) {
    var out = {};
    (varNames || []).forEach(function (name) {
      var v = propOf(computed, name);
      if (v) out[name] = v;
    });
    return out;
  }

  function hasExcludedFields(doc, el, rect) {
    function isExcludedNode(node) {
      if (!node) return false;
      var tag = String(node.tagName || "").toUpperCase();
      if (attr(node, "data-begira-excluded") !== "" || attr(node, "data-excluded")) return true;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") {
        var type = attr(node, "type").toLowerCase();
        if (tag === "INPUT" && (type === "button" || type === "submit" || type === "reset" || type === "checkbox" || type === "radio" || type === "image")) return false;
        var value = "";
        try { value = node.value == null ? attr(node, "value") : String(node.value); }
        catch (e) { value = attr(node, "value"); }
        return str(value) !== "";
      }
      return false;
    }
    try {
      var found = el && typeof el.querySelectorAll === "function"
        ? el.querySelectorAll("input, textarea, select, [data-begira-excluded]")
        : null;
      if (found) {
        for (var i = 0; i < found.length; i++) {
          if (isExcludedNode(found[i])) return true;
        }
      }
    } catch (e) { /* sin consulta de subárbol */ }
    // El propio elemento puede ser el campo excluido.
    if (isExcludedNode(el)) return true;
    // Campos que solapan la región aunque no sean descendientes.
    try {
      if (doc && typeof doc.querySelectorAll === "function" && rect) {
        var all = doc.querySelectorAll("input, textarea, select, [data-begira-excluded]");
        for (var j = 0; j < (all ? all.length : 0); j++) {
          var node = all[j];
          if (!isExcludedNode(node)) continue;
          var r = null;
          try { r = typeof node.getBoundingClientRect === "function" ? node.getBoundingClientRect() : null; }
          catch (e) { r = null; }
          if (!r) return true; // sin geometría no se puede acotar: omitir
          var overlaps = !(r.right <= rect.x || r.x >= rect.x + rect.width
            || r.bottom <= rect.y || r.y >= rect.y + rect.height);
          if (overlaps) return true;
        }
      }
    } catch (e) { /* sin barrido: manda el subárbol */ }
    return false;
  }

  function inspectElement(doc, el, opts) {
    if (!el || !doc) return null;
    var options = opts || {};
    var view = viewOf(doc);
    var computed = computedOf(doc, el);
    var rect = { x: 0, y: 0, width: 0, height: 0 };
    try {
      var r = typeof el.getBoundingClientRect === "function" ? el.getBoundingClientRect() : null;
      if (r) {
        rect = {
          x: num(r.x != null ? r.x : r.left),
          y: num(r.y != null ? r.y : r.top),
          width: num(r.width),
          height: num(r.height),
        };
      }
    } catch (e) { rect = { x: 0, y: 0, width: 0, height: 0 }; }
    var dpr = 1;
    try { dpr = num(view && view.devicePixelRatio, 1) || 1; } catch (e) { dpr = 1; }
    var visualScale = null;
    try {
      var vv = view && view.visualViewport;
      if (vv && typeof vv.scale === "number") visualScale = vv.scale;
    } catch (e) { visualScale = null; }
    var innerWidth = null;
    var innerHeight = null;
    try {
      if (view && typeof view.innerWidth === "number") innerWidth = view.innerWidth;
      if (view && typeof view.innerHeight === "number") innerHeight = view.innerHeight;
    } catch (e) { /* sin ventana observable */ }

    var overflowX = camelOf(computed, "overflowX") || propOf(computed, "overflow-x");
    var overflowY = camelOf(computed, "overflowY") || propOf(computed, "overflow-y");
    var truncation = measureTruncation({
      scrollWidth: el.scrollWidth,
      clientWidth: el.clientWidth,
      scrollHeight: el.scrollHeight,
      clientHeight: el.clientHeight,
      overflowX: overflowX,
      overflowY: overflowY,
      textOverflow: camelOf(computed, "textOverflow") || propOf(computed, "text-overflow"),
    });

    var winnable = collectWinnable(doc, el);
    var dataAttrs = dataAttrsOf(el);
    var componentNode = closestWithAttr(el, "data-component");
    var variantNode = closestWithAttr(el, "data-variant");

    var requestedVisual = options.visual === true;
    var clip = requestedVisual ? boundedClip(rect, options.margin, dpr) : null;
    var excluded = requestedVisual ? hasExcludedFields(doc, el, clip || rect) : false;
    var visual = visualEvidenceDecision({ requested: requestedVisual, hasExcludedFields: excluded, clip: clip });

    var fontSize = camelOf(computed, "fontSize") || propOf(computed, "font-size");
    var expected = "";
    var referenceApplicable = options.referenceApplicable === true;
    var reference = str(options.reference || "");
    if (options.expected && typeof options.expected.fontSize === "string") {
      expected = options.expected.fontSize;
    } else if (options.expectedFontSize != null) {
      expected = String(options.expectedFontSize);
    }
    if (!expected && dataAttrs["data-expected-font-size"]) {
      expected = dataAttrs["data-expected-font-size"];
    }
    if (dataAttrs["data-token-reference"]) {
      referenceApplicable = true;
      if (!reference) reference = dataAttrs["data-token-reference"];
    }
    var variantValue = str(attr(variantNode || el, "data-variant")) || null;
    var rootFontSize = options.rootFontSize != null ? options.rootFontSize : options.rootFontSizePx;
    if (rootFontSize == null) {
      var rootStyle = null;
      try { rootStyle = computedOf(doc, doc && doc.documentElement); } catch (e) { rootStyle = null; }
      var rootComputedSize = camelOf(rootStyle, "fontSize") || propOf(rootStyle, "font-size");
      if (rootComputedSize) rootFontSize = rootComputedSize;
    }
    var tokenRule = null;
    for (var ri = 0; ri < winnable.rules.length && !tokenRule; ri++) {
      var decls = winnable.rules[ri] && winnable.rules[ri].declarations;
      if (decls && decls["font-size"]) tokenRule = winnable.rules[ri].selector;
    }
    var token = null;
    if (expected || reference) {
      token = classifyTokenDeviation({
        property: "font-size",
        expected: expected,
        actual: fontSize,
        referenceApplicable: referenceApplicable,
        reference: reference,
        rule: tokenRule,
        variant: variantValue,
        rootFontSize: rootFontSize,
        context: { escala: visualScale, ancho: innerWidth, densidad: dpr },
      });
    }

    return {
      id: str(el.id || ""),
      tag: String(el.tagName || "OTHER").toUpperCase().slice(0, 16),
      classes: classListOf(el),
      geometry: {
        rect: rect,
        scale: {
          devicePixelRatio: dpr,
          visualViewportScale: visualScale,
          innerWidth: innerWidth,
          innerHeight: innerHeight,
        },
        truncation: truncation,
      },
      computed: {
        fontFamily: camelOf(computed, "fontFamily") || propOf(computed, "font-family"),
        fontSize: fontSize,
        fontWeight: camelOf(computed, "fontWeight") || propOf(computed, "font-weight"),
        lineHeight: camelOf(computed, "lineHeight") || propOf(computed, "line-height"),
        whiteSpace: camelOf(computed, "whiteSpace") || propOf(computed, "white-space"),
        textOverflow: camelOf(computed, "textOverflow") || propOf(computed, "text-overflow"),
        overflowX: overflowX,
        overflowY: overflowY,
        display: camelOf(computed, "display") || propOf(computed, "display"),
      },
      font: fontInfo(doc, computed),
      variant: variantValue,
      component: str(attr(componentNode || el, "data-component")) || null,
      theme: (function () {
        var t = themeOf(doc, el, view);
        return { name: t.name, colorScheme: t.colorScheme, cssVars: resolveVars(computed, winnable.varNames) };
      })(),
      dataAttrs: dataAttrs,
      winningRules: winnable.rules,
      token: token,
      visualEvidence: visual,
    };
  }

  globalThis.__begiraStyleFactory = {
    inspectElement: inspectElement,
    measureTruncation: measureTruncation,
    classifyTokenDeviation: classifyTokenDeviation,
    visualEvidenceDecision: visualEvidenceDecision,
    boundedClip: boundedClip,
    firstFontFamily: firstFontFamily,
  };
})();
