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
// - declaración ganadora por propiedad vía CSSOM (BEG-092):
//   especificidad/orden/!important/en línea separan la regla
//   efectiva (winningRules, declarations) de las demás
//   candidatas (candidateRules, con selector y procedencia:
//   índice y href de la hoja). Si la cascada no se puede
//   determinar con lo observable (capas mezcladas, reglas
//   condicionales sin evaluar, especificidad indeterminada o
//   candidatas truncadas) se declara incertidumbre y jamás se
//   atribuye el valor a una regla perdedora (token.rule=null).
// - el em de font-size se resuelve contra el padre; sin
//   contexto del padre queda indeterminado (pending), nunca
//   defecto afirmado. El zoom (escala/ancho/densidad) se
//   registra como contexto y por sí solo no altera la
//   equivalencia ni la atribución.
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
      // El % de font-size también cuelga del padre (misma base
      // que su em); en otras propiedades el % no se convierte.
      if (x.unit === "%" && str(property).toLowerCase() === "font-size") {
        return emBasePx != null ? (x.value / 100) * emBasePx : null;
      }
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
    // Atribución de la declaración (BEG-092): una cadena u objeto
    // sin estado es la regla que el llamante declara afectada
    // ("declared"); un objeto con status solo atribuye si es la
    // ganadora ("winner"/"inline"). Con incertidumbre, herencia
    // o ausencia no hay regla atribuida: rule=null y el estado
    // queda en ruleStatus/declaration, jamás a una perdedora.
    var ruleObject = ruleInput && typeof ruleInput === "object" ? ruleInput : null;
    var ruleStatus = null;
    var rule = "";
    if (ruleObject) {
      var statusInput = str(ruleObject.status || ruleObject.winnerStatus || "");
      if (!statusInput && ruleObject.inline === true) statusInput = "inline";
      if (!statusInput && ruleObject.winner === true) statusInput = "winner";
      if (statusInput === "winner" || statusInput === "inline") {
        ruleStatus = statusInput;
        rule = statusInput === "winner" ? str(ruleObject.selector || "") : "";
      } else if (statusInput === "uncertain" || statusInput === "loser"
        || statusInput === "inherited" || statusInput === "none") {
        ruleStatus = statusInput;
        rule = "";
      } else {
        ruleStatus = "declared";
        rule = str(ruleObject.selector || "");
      }
    } else if (ruleInput != null) {
      ruleStatus = "declared";
      rule = str(ruleInput || "");
    }
    var declaration = null;
    if (ruleObject) {
      declaration = {
        selector: rule || null,
        status: ruleStatus,
        inline: ruleStatus === "inline" || ruleObject.inline === true,
        value: ruleObject.value != null ? (str(ruleObject.value) || null) : null,
        specificity: Array.isArray(ruleObject.specificity) ? ruleObject.specificity.slice(0, 3) : null,
        order: typeof ruleObject.order === "number" ? ruleObject.order : null,
        priority: str(ruleObject.priority || "") || null,
        provenance: ruleObject.provenance && typeof ruleObject.provenance === "object"
          ? {
            sheetIndex: typeof ruleObject.provenance.sheetIndex === "number" ? ruleObject.provenance.sheetIndex : null,
            href: ruleObject.provenance.href ? str(ruleObject.provenance.href, 200) : null,
          }
          : null,
        reason: str(ruleObject.reason || "") || null,
      };
    } else if (rule) {
      declaration = {
        selector: rule, status: ruleStatus, inline: false, value: null,
        specificity: null, order: null, priority: null, provenance: null, reason: null,
      };
    }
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
        ruleStatus: ruleStatus,
        declaration: declaration,
        variant: variant || null,
        dimension: dimension,
        context: context,
        emBasePx: emBasePx,
        rootFontSizePx: rootPx,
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
    // Sin base para el em (en font-size, la del padre; en otras
    // propiedades escalables, la que el llamante declare) la
    // equivalencia es indeterminada: pendiente, jamás defecto
    // afirmado sin contexto. Igual para el % de font-size. El
    // texto idéntico y el cero ya quedaron conformes arriba.
    var expectedLen = parseLengthValue(expected);
    var actualLen = parseLengthValue(actual);
    if (dimension && expectedLen && actualLen && emBasePx == null) {
      var emInvolved = expectedLen.unit === "em" || actualLen.unit === "em";
      var pctInvolved = expectedLen.unit === "%" || actualLen.unit === "%";
      if (emInvolved) {
        return result("pending", false,
          str(property).toLowerCase() === "font-size" ? "em-sin-contexto-del-padre" : "em-sin-contexto");
      }
      if (pctInvolved && str(property).toLowerCase() === "font-size") {
        return result("pending", false, "porcentaje-sin-contexto-del-padre");
      }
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

  // Valores declarados y prioridades (!important) de una regla.
  // getPropertyValue nunca trae el "!important": va aparte.
  function ruleStyleInfo(style) {
    var values = {};
    var priorities = {};
    if (!style) return { values: values, priorities: priorities };
    RELEVANT_PROPS.forEach(function (prop) {
      var v = "";
      try {
        if (typeof style.getPropertyValue === "function") v = str(style.getPropertyValue(prop));
      } catch (e) { v = ""; }
      if (v) {
        values[prop] = v;
        var pr = "";
        try {
          if (typeof style.getPropertyPriority === "function") pr = str(style.getPropertyPriority(prop));
        } catch (e) { pr = ""; }
        priorities[prop] = pr;
      }
    });
    var names = [];
    try {
      if (typeof style.length === "number") {
        for (var i = 0; i < style.length; i++) names.push(style[i]);
      }
    } catch (e) { names = []; }
    names.forEach(function (name) {
      var n = String(name || "");
      if (n.indexOf("--") === 0 || RELEVANT_PROPS.indexOf(n) !== -1) {
        if (n in values) return;
        var v = "";
        try { v = str(style.getPropertyValue(n)); } catch (e) { v = ""; }
        if (v) {
          values[n] = v;
          var pr2 = "";
          try {
            if (typeof style.getPropertyPriority === "function") pr2 = str(style.getPropertyPriority(n));
          } catch (e) { pr2 = ""; }
          priorities[n] = pr2;
        }
      }
    });
    return { values: values, priorities: priorities };
  }

  function ruleStyleValues(style) {
    return ruleStyleInfo(style).values;
  }

  function camelPropOf(prop) {
    return str(prop).replace(/-([a-z])/g, function (_, c) { return c.toUpperCase(); });
  }

  function valueOfStyle(style, prop) {
    if (!style) return "";
    var camel = camelPropOf(prop);
    var v = camelOf(style, camel);
    if (v) return v;
    return propOf(style, prop);
  }

  // Declaración en línea del elemento para una propiedad, vía
  // el.style o el atributo style; null si no la declara.
  function inlineDeclarationOf(el, prop) {
    if (!el || !prop) return null;
    var style = null;
    try { style = el.style || null; } catch (e) { style = null; }
    if (style) {
      var value = "";
      try {
        if (typeof style.getPropertyValue === "function") value = str(style.getPropertyValue(prop));
      } catch (e) { value = ""; }
      if (!value) value = camelOf(style, camelPropOf(prop));
      if (value) {
        var priority = "";
        try {
          if (typeof style.getPropertyPriority === "function") priority = str(style.getPropertyPriority(prop));
        } catch (e) { priority = ""; }
        return { value: value, priority: priority };
      }
    }
    var raw = attr(el, "style");
    if (!raw) return null;
    var found = null;
    raw.split(";").forEach(function (part) {
      var idx = part.indexOf(":");
      if (idx < 0) return;
      if (str(part.slice(0, idx)).toLowerCase() !== prop) return;
      var v = str(part.slice(idx + 1));
      var pr = "";
      if (/!important\s*$/i.test(v)) { pr = "important"; v = str(v.replace(/!important\s*$/i, "")); }
      // Las variables no se resuelven aquí: el valor crudo basta
      // como candidata; su equivalencia queda indeterminada.
      if (v) found = { value: v, priority: pr };
    });
    return found;
  }

  // Especificidad (BEG-092): tupla [ids, clases/atributos/
  // pseudoclases, elementos/pseudoelementos] de un selector, o
  // null si el selector usa algo que este lector no sabe contar
  // (entonces la ganadora no se afirma por especificidad).
  // :where() aporta 0; :is()/:not()/:has() aportan su argumento
  // más específico; :nth-*(... of S) suma S además de la propia.
  function isSelectorNameChar(ch) {
    if (!ch) return false;
    var code = ch.charCodeAt(0);
    return (code >= 48 && code <= 57) || (code >= 65 && code <= 90)
      || (code >= 97 && code <= 122) || ch === "-" || ch === "_" || code >= 128;
  }

  function readSelectorName(s, i) {
    var start = i;
    while (i < s.length) {
      var ch = s[i];
      if (ch === "\\") { i += (i + 1 < s.length ? 2 : 1); continue; }
      if (isSelectorNameChar(ch)) { i += 1; continue; }
      break;
    }
    return { name: s.slice(start, i), next: i };
  }

  function findBalancedClose(s, openIndex) {
    var open = s[openIndex];
    var close = open === "(" ? ")" : "]";
    var depth = 0;
    var quote = null;
    for (var i = openIndex; i < s.length; i++) {
      var ch = s[i];
      if (quote) {
        if (ch === "\\") i += 1;
        else if (ch === quote) quote = null;
        continue;
      }
      if (ch === '"' || ch === "'") { quote = ch; continue; }
      if (ch === "\\") { i += 1; continue; }
      if (ch === open) depth += 1;
      else if (ch === close) { depth -= 1; if (depth === 0) return i; }
    }
    return -1;
  }

  function splitSelectorList(selector) {
    var parts = [];
    var cur = "";
    var paren = 0;
    var bracket = 0;
    var quote = null;
    var s = String(selector || "");
    for (var i = 0; i < s.length; i++) {
      var ch = s[i];
      if (quote) {
        cur += ch;
        if (ch === "\\" && i + 1 < s.length) { cur += s[i + 1]; i += 1; }
        else if (ch === quote) quote = null;
        continue;
      }
      if (ch === '"' || ch === "'") { quote = ch; cur += ch; continue; }
      if (ch === "\\" && i + 1 < s.length) { cur += ch + s[i + 1]; i += 1; continue; }
      if (ch === "(") paren += 1;
      else if (ch === ")") paren -= 1;
      else if (ch === "[") bracket += 1;
      else if (ch === "]") bracket -= 1;
      if (ch === "," && paren === 0 && bracket === 0) {
        parts.push(cur);
        cur = "";
        continue;
      }
      cur += ch;
    }
    parts.push(cur);
    return parts;
  }

  function compareSpecificity(x, y) {
    if (!Array.isArray(x) || !Array.isArray(y)) return 0;
    for (var i = 0; i < 3; i++) {
      var d = (x[i] || 0) - (y[i] || 0);
      if (d) return d;
    }
    return 0;
  }

  function maxSpecificity(list) {
    var best = null;
    (list || []).forEach(function (sp) {
      if (!sp) return;
      if (!best || compareSpecificity(sp, best) > 0) best = sp;
    });
    return best;
  }

  function topLevelOfIndex(arg) {
    var s = String(arg || "");
    var paren = 0;
    var bracket = 0;
    var quote = null;
    for (var i = 0; i < s.length; i++) {
      var ch = s[i];
      if (quote) {
        if (ch === "\\") i += 1;
        else if (ch === quote) quote = null;
        continue;
      }
      if (ch === '"' || ch === "'") { quote = ch; continue; }
      if (ch === "(") paren += 1;
      else if (ch === ")") paren -= 1;
      else if (ch === "[") bracket += 1;
      else if (ch === "]") bracket -= 1;
      else if (paren === 0 && bracket === 0 && /\s/.test(ch)) {
        var m = s.slice(i).match(/^\s+of\s+/i);
        if (m) return i + m[0].length;
      }
    }
    return -1;
  }
  var LEGACY_PSEUDO_ELEMENTS = { before: 1, after: 1, "first-line": 1, "first-letter": 1 };

  function specificityOfBranch(branch) {
    var s = String(branch || "");
    var a = 0;
    var b = 0;
    var c = 0;
    var i = 0;
    function add(sp) { a += sp[0] || 0; b += sp[1] || 0; c += sp[2] || 0; }
    while (i < s.length) {
      var ch = s[i];
      if (ch === " " || ch === "\t" || ch === "\n" || ch === "\r" || ch === "\f"
        || ch === ">" || ch === "+" || ch === "~") { i += 1; continue; }
      if (ch === "*") {
        i += 1;
        if (s[i] === "|") {
          i += 1;
          if (s[i] === "*") { i += 1; continue; }
          if (s[i] === "|") return null;
          var rn0 = readSelectorName(s, i);
          if (!rn0.name) return null;
          c += 1; i = rn0.next; continue;
        }
        continue;
      }
      if (ch === "#") {
        var rId = readSelectorName(s, i + 1);
        if (!rId.name) return null;
        a += 1; i = rId.next; continue;
      }
      if (ch === ".") {
        var rCl = readSelectorName(s, i + 1);
        if (!rCl.name) return null;
        b += 1; i = rCl.next; continue;
      }
      if (ch === "[") {
        var closeBracket = findBalancedClose(s, i);
        if (closeBracket < 0) return null;
        b += 1; i = closeBracket + 1; continue;
      }
      if (ch === ":") {
        var isPseudoElement = s[i + 1] === ":";
        var rName = readSelectorName(s, i + (isPseudoElement ? 2 : 1));
        if (!rName.name) return null;
        var pname = rName.name.toLowerCase();
        i = rName.next;
        var arg = null;
        var argEnd = i;
        if (s[i] === "(") {
          var closeParen = findBalancedClose(s, i);
          if (closeParen < 0) return null;
          arg = s.slice(i + 1, closeParen);
          argEnd = closeParen + 1;
        }
        if (isPseudoElement) {
          c += 1;
          if (pname === "slotted" && arg != null) {
            var spSlot = specificityOfSelectorList(arg);
            if (!spSlot) return null;
            add(spSlot);
          }
        } else if (LEGACY_PSEUDO_ELEMENTS[pname]) {
          c += 1;
        } else if (pname === "where") {
          // Aporta 0, también su argumento.
        } else if (pname === "is" || pname === "not" || pname === "has") {
          if (arg == null) return null;
          var spList = specificityOfSelectorList(arg);
          if (!spList) return null;
          add(spList);
        } else if (pname === "nth-child" || pname === "nth-last-child"
          || pname === "nth-of-type" || pname === "nth-last-of-type") {
          b += 1;
          if (arg != null) {
            var ofStart = topLevelOfIndex(arg);
            if (ofStart >= 0) {
              var spOf = specificityOfSelectorList(arg.slice(ofStart));
              if (!spOf) return null;
              add(spOf);
            }
          }
        } else if (pname === "host" || pname === "host-context") {
          b += 1;
          if (arg != null) {
            var spHost = specificityOfSelectorList(arg);
            if (!spHost) return null;
            add(spHost);
          }
        } else {
          // Pseudoclase ordinaria (también funcional como
          // :lang()/:dir()): cuenta 1 y su argumento no es un
          // selector general, así que no se suma.
          b += 1;
        }
        i = argEnd;
        continue;
      }
      if (ch === "|") {
        i += 1;
        if (s[i] === "*") { i += 1; continue; }
        if (s[i] === "|") return null;
        var rn1 = readSelectorName(s, i);
        if (!rn1.name) return null;
        c += 1; i = rn1.next; continue;
      }
      if (ch === "(" || ch === ")" || ch === "]" || ch === "," || ch === ";" || ch === "{" || ch === "}") return null;
      var rEl = readSelectorName(s, i);
      if (!rEl.name) return null;
      i = rEl.next;
      if (s[i] === "|") {
        i += 1;
        if (s[i] === "*") { i += 1; }
        else if (s[i] === "|") return null;
        else {
          var rEl2 = readSelectorName(s, i);
          if (!rEl2.name) return null;
          i = rEl2.next;
        }
      }
      c += 1;
    }
    return [a, b, c];
  }

  function specificityOfSelectorList(selector) {
    var parts = splitSelectorList(selector);
    var specs = [];
    for (var i = 0; i < parts.length; i++) {
      var sp = specificityOfBranch(parts[i]);
      if (!sp) return null;
      specs.push(sp);
    }
    return maxSpecificity(specs);
  }

  function specificityOfSelector(selector) {
    return specificityOfSelectorList(selector);
  }

  // Especificidad de la rama que casa con el elemento. Si el
  // elemento solo confirma la lista entera (dobles que no
  // distinguen ramas), se marca inexacta: no vale para afirmar
  // la ganadora por especificidad.
  function matchingSpecificity(selector, el) {
    var parts = splitSelectorList(selector);
    var matched = [];
    var sawUnknown = false;
    for (var i = 0; i < parts.length; i++) {
      var branch = str(parts[i]).trim();
      if (!branch) continue;
      var doesMatch = false;
      try { doesMatch = !!(el && typeof el.matches === "function" && el.matches(branch)); }
      catch (e) { sawUnknown = true; }
      if (doesMatch) matched.push(specificityOfBranch(branch));
    }
    if (matched.length) {
      var exact = !sawUnknown && matched.every(function (sp) { return !!sp; });
      return { specificity: exact ? maxSpecificity(matched) : null, exact: exact };
    }
    if (parts.length === 1) {
      var only = specificityOfBranch(parts[0]);
      return { specificity: only, exact: !!only };
    }
    return { specificity: specificityOfSelectorList(selector), exact: false };
  }

  var INHERITED_PROPS = {
    "font-family": 1, "font-size": 1, "font-weight": 1, "line-height": 1,
    "color": 1, "white-space": 1, "letter-spacing": 1, "word-spacing": 1,
    "visibility": 1, "text-align": 1,
  };

  function fontWeightNumeric(v) {
    var t = str(v).toLowerCase();
    if (t === "normal") return 400;
    if (t === "bold") return 700;
    if (/^\d+$/.test(t)) return parseInt(t, 10);
    return null;
  }

  // ¿Puede un valor declarado producir el computado? true =
  // coincide de forma decidible, false = no puede (perdedora
  // segura para ese valor), null = indeterminado (var()/calc(),
  // falta la base del em/rem, otra clase de valor…).
  function valueMatchState(candidateValue, computedValue, property, ctx) {
    var context = ctx || {};
    var cand = str(candidateValue);
    var comp = str(computedValue);
    if (!cand || !comp) return null;
    if (normalizeValue(cand) === normalizeValue(comp)) return true;
    var lower = cand.toLowerCase();
    if (/var\(|calc\(|min\(|max\(|clamp\(|env\(/.test(lower)) return null;
    if (lower === "inherit" || lower === "initial" || lower === "unset"
      || lower === "revert" || lower === "revert-layer") return null;
    var prop = str(property).toLowerCase();
    if (prop === "font-weight") {
      var cn = fontWeightNumeric(cand);
      var cm = fontWeightNumeric(comp);
      return (cn != null && cm != null) ? cn === cm : null;
    }
    var e = parseLengthValue(cand);
    var a = parseLengthValue(comp);
    if (!e || !a) return null;
    if (!dimensionOfProperty(prop)) return null;
    var ownPx = context.ownFontSizePx != null ? context.ownFontSizePx : null;
    var rootPx = context.rootFontSizePx != null ? context.rootFontSizePx : null;
    var emBase = prop === "font-size"
      ? (context.parentFontSizePx != null ? context.parentFontSizePx : null)
      : ownPx;
    if (prop === "line-height"
      && ((e.unit === "" && a.unit === "px") || (a.unit === "" && e.unit === "px"))) {
      if (ownPx == null) return null;
      var mult = e.unit === "" ? e.value : a.value;
      var pxVal = e.unit === "" ? a.value : e.value;
      return Math.abs(mult * ownPx - pxVal) <= 0.01;
    }
    function needsBase(x) {
      if (x.unit === "em") return emBase == null;
      if (x.unit === "rem") return rootPx == null;
      if (x.unit === "%" && prop === "font-size") return emBase == null;
      return false;
    }
    if (needsBase(e) || needsBase(a)) return null;
    if (prop !== "font-size" && ((e.unit === "%" && e.value !== 0) || (a.unit === "%" && a.value !== 0))) return null;
    return lengthsEquivalent(cand, comp, prop, rootPx, emBase);
  }

  function candidateTier(cand) {
    if (cand.inline) return cand.priority === "important" ? 3 : 1;
    return cand.priority === "important" ? 2 : 0;
  }

  function rankCompare(x, y) {
    var tier = candidateTier(x) - candidateTier(y);
    if (tier) return tier;
    if (x.inline || y.inline) return 0;
    var sp = compareSpecificity(x.specificity, y.specificity);
    if (sp) return sp;
    var ox = x.order != null ? x.order : -1;
    var oy = y.order != null ? y.order : -1;
    return ox - oy;
  }
  // Resolución por propiedad (BEG-092). Nunca atribuye a una
  // perdedora: gana la única candidata cuyo valor coincide de
  // forma decidible con el computado (las demás no pueden
  // producirlo), o la primera de la cascada
  // (tier !important/en línea, especificidad, orden) cuando el
  // modelo es fiable y no contradice el computado. En cualquier
  // otro caso: "uncertain" con selector null.
  function resolveWinningDeclaration(property, candidates, computedValue, ctx) {
    var prop = str(property).toLowerCase();
    var context = ctx || {};
    var computedStr = str(computedValue || "");
    var list = (candidates || []).map(function (cand) {
      return {
        selector: cand.inline ? null : (str(cand.selector || "") || null),
        inline: cand.inline === true,
        value: str(cand.value || "") || null,
        priority: str(cand.priority || ""),
        specificity: Array.isArray(cand.specificity) ? cand.specificity.slice(0, 3) : null,
        specificityExact: cand.specificityExact === true,
        order: typeof cand.order === "number" ? cand.order : null,
        provenance: cand.provenance && typeof cand.provenance === "object"
          ? {
            sheetIndex: typeof cand.provenance.sheetIndex === "number" ? cand.provenance.sheetIndex : null,
            href: cand.provenance.href ? str(cand.provenance.href, 200) : null,
          }
          : null,
        conditional: cand.conditional === true,
        layer: cand.layer != null ? str(cand.layer) : null,
        matchState: valueMatchState(cand.value || "", computedStr, prop, context),
        isWinner: false,
      };
    });
    function base(status, reason, winner) {
      return {
        property: prop,
        status: status,
        reason: reason,
        selector: winner && !winner.inline ? winner.selector : null,
        inline: !!(winner && winner.inline),
        value: winner ? winner.value : null,
        priority: winner ? winner.priority : null,
        specificity: winner ? winner.specificity : null,
        order: winner ? winner.order : null,
        provenance: winner ? winner.provenance : null,
        computedValue: computedStr || null,
        candidates: list,
      };
    }
    function win(winner, status, reason) {
      winner.isWinner = true;
      return base(status, reason, winner);
    }
    if (!list.length) {
      var parentValue = context.parentComputedValue != null ? str(context.parentComputedValue) : "";
      if (INHERITED_PROPS[prop] && parentValue && computedStr
        && normalizeValue(parentValue) === normalizeValue(computedStr)) {
        return base("inherited", "sin-declaracion-casante-hereda-del-padre", null);
      }
      return base("none", "sin-declaracion-casante", null);
    }
    if (context.truncated) return base("uncertain", "candidatas-truncadas", null);
    var matches = list.filter(function (cand) { return cand.matchState === true; });
    if (matches.length === 1 && list.every(function (cand) {
      return cand === matches[0] || cand.matchState === false;
    })) {
      return win(matches[0], matches[0].inline ? "inline" : "winner", "valor-computado-coincidente-unico");
    }
    var layerKeys = {};
    list.forEach(function (cand) {
      if (!cand.inline) layerKeys[cand.layer === null ? "(sin-capa)" : "capa:" + cand.layer] = true;
    });
    var mixedLayers = Object.keys(layerKeys).length > 1;
    if (mixedLayers) return base("uncertain", "capas-no-modeladas", null);
    var tierCounts = {};
    list.forEach(function (cand) {
      if (!cand.inline) tierCounts[candidateTier(cand)] = (tierCounts[candidateTier(cand)] || 0) + 1;
    });
    var specificityReliable = true;
    list.forEach(function (cand) {
      if (!cand.inline && tierCounts[candidateTier(cand)] > 1
        && !(Array.isArray(cand.specificity) && cand.specificityExact)) {
        specificityReliable = false;
      }
    });
    if (!specificityReliable) return base("uncertain", "especificidad-indeterminada", null);
    var ranked = list.slice().sort(function (x, y) { return rankCompare(y, x); });
    var top = ranked[0];
    if (top.conditional) return base("uncertain", "regla-condicional-sin-evaluar", null);
    if (top.matchState === false) {
      return base("uncertain",
        matches.length ? "valor-computado-contradice-la-cascada" : "ninguna-candidata-coincide-con-el-computado",
        null);
    }
    return win(top, top.inline ? "inline" : "winner", "cascada-especificidad-y-orden");
  }

  // Recoge TODAS las reglas casantes como candidatas (no solo
  // "ganadoras"), con su orden global, especificidad y contexto
  // de grupo. Si hay más del tope, truncated=true: la ganadora
  // no se puede afirmar con la lista incompleta.
  function collectWinnable(doc, el) {
    var rules = [];
    var varNames = [];
    var seenVar = {};
    var orderCounter = 0;
    var truncated = false;
    function consider(rule, sheetIndex, href, groupCtx) {
      if (!rule || truncated) return;
      var selector = str(rule.selectorText || "");
      var myOrder = orderCounter;
      orderCounter += 1;
      if (!selector) return;
      var matches = false;
      try { matches = typeof el.matches === "function" ? !!el.matches(selector) : false; }
      catch (e) { matches = false; }
      var isRootRule = /^(?::root|html|body)\b/.test(selector.trim());
      if (!matches && !isRootRule) return;
      var info = ruleStyleInfo(rule.style);
      var decls = info.values;
      Object.keys(decls).forEach(function (k) {
        if (k.indexOf("--") === 0 && !seenVar[k] && varNames.length < MAX_VAR_PROBES) {
          seenVar[k] = true;
          varNames.push(k);
        }
      });
      if (matches) {
        if (rules.length >= MAX_RULES) { truncated = true; return; }
        var relevant = {};
        var priorities = {};
        Object.keys(decls).forEach(function (k) {
          if (k.indexOf("--") !== 0) {
            relevant[k] = decls[k];
            priorities[k] = info.priorities[k] || "";
          }
        });
        var specInfo = matchingSpecificity(selector, el);
        rules.push({
          selector: selector.slice(0, 200),
          provenance: { sheetIndex: sheetIndex, href: href ? str(href, 200) : null },
          declarations: relevant,
          priorities: priorities,
          specificity: specInfo.specificity,
          specificityExact: specInfo.exact === true,
          order: myOrder,
          conditional: !!(groupCtx && groupCtx.conditional),
          layer: groupCtx && groupCtx.layer != null ? groupCtx.layer : null,
          condition: groupCtx && groupCtx.condition ? groupCtx.condition : null,
        });
      }
    }
    function groupContextFor(rule, parentCtx) {
      var ctx = {
        conditional: !!(parentCtx && parentCtx.conditional),
        layer: parentCtx ? parentCtx.layer : null,
        condition: parentCtx ? parentCtx.condition : null,
      };
      if (!rule || !rule.cssRules) return ctx;
      var conditionText = "";
      try {
        if (rule.conditionText != null) conditionText = str(rule.conditionText);
        else if (rule.media && rule.media.mediaText != null) conditionText = str(rule.media.mediaText);
      } catch (e) { conditionText = ""; }
      var isLayer = rule.name != null && !rule.selectorText;
      if (isLayer) ctx.layer = str(rule.name);
      if (conditionText) { ctx.conditional = true; ctx.condition = conditionText; }
      if (!rule.selectorText && !conditionText && !isLayer) ctx.conditional = true;
      return ctx;
    }
    function walk(ruleList, sheetIndex, href, groupCtx) {
      if (!ruleList || truncated) return;
      for (var i = 0; i < ruleList.length && !truncated; i++) {
        var rule = ruleList[i];
        try {
          var childCtx = groupContextFor(rule, groupCtx);
          // Una regla de estilo puede llevar cssRules (reglas
          // anidadas) además de selectorText: se considera a sí
          // misma primero y después recorre lo anidado. Las de
          // grupo (@media) no tienen selector: solo se recorren,
          // propagando su condición (no evaluada aquí).
          if (rule && rule.selectorText) {
            consider(rule, sheetIndex, href, groupCtx);
            if (rule.cssRules && !truncated) {
              walk(rule.cssRules, sheetIndex, href, {
                conditional: true,
                layer: childCtx.layer,
                condition: childCtx.condition,
              });
            }
          } else if (rule && rule.cssRules) {
            walk(rule.cssRules, sheetIndex, href, childCtx);
          }
        } catch (e) { /* regla ilegible (p. ej. origen cruzado): se salta */ }
      }
    }
    var sheets = null;
    try { sheets = doc && doc.styleSheets; } catch (e) { sheets = null; }
    if (sheets) {
      for (var s = 0; s < sheets.length && !truncated; s++) {
        var sheet = sheets[s];
        var href = null;
        var cssRules = null;
        try { href = sheet.href || null; cssRules = sheet.cssRules; }
        catch (e) { href = null; cssRules = null; }
        walk(cssRules, s, href, { conditional: false, layer: null, condition: null });
      }
    }
    return { rules: rules, varNames: varNames, truncated: truncated };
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
    // Contexto de longitudes (BEG-092): el em de font-size se
    // resuelve contra el padre; el de las demás propiedades,
    // contra el propio font-size ya computado. Sin padre
    // observable la base em queda null (indeterminado).
    var rootFontSizePx = rootFontSize == null ? 16 : validBase(rootFontSize);
    var parentEl = null;
    try { parentEl = el.parentElement || el.parentNode || null; } catch (e) { parentEl = null; }
    var parentStyle = null;
    try { parentStyle = parentEl ? computedOf(doc, parentEl) : null; } catch (e) { parentStyle = null; }
    function pxFromComputedSize(raw, emBasePx) {
      var parsed = parseLengthValue(raw);
      if (!parsed || parsed.value <= 0) return null;
      if (parsed.unit === "px" || parsed.unit === "") return parsed.value;
      if (parsed.unit === "rem") return rootFontSizePx != null ? parsed.value * rootFontSizePx : null;
      if (parsed.unit === "em") return emBasePx != null ? parsed.value * emBasePx : null;
      if (parsed.unit === "%") return emBasePx != null ? (parsed.value / 100) * emBasePx : null;
      return null;
    }
    var parentFontSizePx = null;
    if (options.emBasePx != null) parentFontSizePx = validBase(options.emBasePx);
    else if (options.parentFontSizePx != null) parentFontSizePx = validBase(options.parentFontSizePx);
    else if (parentStyle) {
      parentFontSizePx = pxFromComputedSize(valueOfStyle(parentStyle, "font-size"), null);
    }
    var ownFontSizePx = pxFromComputedSize(fontSize, parentFontSizePx);

    // Declaración efectiva por propiedad: candidatas de la hoja
    // más la en línea, resueltas sin atribuir nunca a una
    // perdedora (ver resolveWinningDeclaration).
    var declarations = {};
    RELEVANT_PROPS.forEach(function (prop) {
      var propCandidates = [];
      winnable.rules.forEach(function (r) {
        if (r.declarations && Object.prototype.hasOwnProperty.call(r.declarations, prop)) {
          propCandidates.push({
            selector: r.selector,
            value: r.declarations[prop],
            priority: (r.priorities && r.priorities[prop]) || "",
            specificity: r.specificity,
            specificityExact: r.specificityExact === true,
            order: r.order,
            provenance: r.provenance,
            conditional: r.conditional === true,
            layer: r.layer != null ? r.layer : null,
          });
        }
      });
      var inlineDecl = inlineDeclarationOf(el, prop);
      if (inlineDecl) {
        propCandidates.push({
          inline: true, selector: null, value: inlineDecl.value,
          priority: inlineDecl.priority, specificity: null, specificityExact: false,
          order: null, provenance: null, conditional: false, layer: null,
        });
      }
      declarations[prop] = resolveWinningDeclaration(prop, propCandidates, valueOfStyle(computed, prop), {
        rootFontSizePx: rootFontSizePx,
        parentFontSizePx: parentFontSizePx,
        ownFontSizePx: ownFontSizePx,
        truncated: winnable.truncated === true,
        parentComputedValue: parentStyle ? valueOfStyle(parentStyle, prop) : null,
      });
    });

    // winningRules: solo reglas efectivas y solo con las
    // declaraciones que ganan (la ficha de una perdedora en una
    // propiedad puede ganar en otra; no se mezcla).
    var winningRules = [];
    RELEVANT_PROPS.forEach(function (prop) {
      var decl = declarations[prop];
      if (!decl || (decl.status !== "winner" && decl.status !== "inline") || !decl.selector) return;
      var winnerCand = null;
      (decl.candidates || []).forEach(function (cand) { if (cand.isWinner) winnerCand = cand; });
      var entry = null;
      winningRules.forEach(function (w) {
        if (w.selector === decl.selector && w.order === decl.order) entry = w;
      });
      if (!entry) {
        entry = {
          selector: decl.selector,
          provenance: decl.provenance,
          specificity: decl.specificity,
          specificityExact: !!(winnerCand && winnerCand.specificityExact),
          order: decl.order,
          conditional: !!(winnerCand && winnerCand.conditional),
          layer: winnerCand ? winnerCand.layer : null,
          declarations: {},
          priorities: {},
        };
        winningRules.push(entry);
      }
      entry.declarations[prop] = decl.value;
      if (decl.priority) entry.priorities[prop] = decl.priority;
      else if (!(prop in entry.priorities)) entry.priorities[prop] = "";
    });
    winningRules.sort(function (x, y) {
      var ox = x.order != null ? x.order : 0;
      var oy = y.order != null ? y.order : 0;
      return ox - oy;
    });

    var fontDecl = declarations["font-size"];
    var tokenRule = {
      selector: fontDecl.selector,
      status: fontDecl.status,
      inline: fontDecl.inline === true,
      value: fontDecl.value,
      specificity: fontDecl.specificity,
      order: fontDecl.order,
      priority: fontDecl.priority || "",
      provenance: fontDecl.provenance,
      reason: fontDecl.reason,
    };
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
        emBasePx: parentFontSizePx,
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
      declarations: declarations,
      winningRules: winningRules,
      candidateRules: winnable.rules,
      candidatesTruncated: winnable.truncated === true,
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
    specificityOfSelector: specificityOfSelector,
    resolveWinningDeclaration: resolveWinningDeclaration,
  };
})();
