// BEG-007 — Observador inyectado SOLO en el marco principal y SOLO
// tras el gesto explícito del panel (lo inyecta background.js con
// scripting.executeScript + activeTab).
//
// Lista cerrada de señales (espejo de la validación del anfitrión):
// - route:   pathname + nombres de parámetros (jamas valores) +
//            hashRoute solo si parece una ruta `#/…` limpia.
// - focus:   visibilidad y foco del documento.
// - control: foco/pérdida de foco de un control con tag y role.
//            Nunca su valor, texto, nombre ni atributos con datos.
//
// No escucha `input`/`change`: teclear no genera ningún mensaje.
// Si algo no puede depurarse con garantías, se omite (p. ej. un hash
// con pinta de token no se envía).
//
// BEG-010 — Descubrimiento WebMCP (solo metadatos, jamás ejecución):
// lee la superficie real del navegador si existe —hoy
// `document.modelContext` (en Chrome ≤149 de prueba temprana también
// `navigator.modelContext`)— enumerando con `getTools()` cuando está.
// Nunca llama a `registerTool`/`provideContext`/`executeTool` ni
// concede permiso alguno: descubrir no ejecuta herramientas. Cada
// herramienta se clasifica como declarativa si un `<form toolname>`
// de este documento la declara (y entonces se identifica el
// formulario) o imperativa en caso contrario. Los efectos solo son
// «declarados» si las anotaciones declaran alguno positivamente;
// sin declaración quedan «desconocidos», nunca «seguros». Cuando no
// hay superficie, la instantánea dice supported:false y la
// observación básica (ruta/foco/control) sigue intacta. Tampoco se
// catalogan anotaciones inertes: sin la API del navegador no hubo
// registro alguno que fiar.
//
// BEG-024 — Ejecución delegada (explícita y acotada, jamás por
// descubrimiento): `executeDelegatedTool` es el único camino que
// llama a `executeTool`, y solo cuando la identidad actual de la
// herramienta (la misma forma canónica FNV-1a que calcula el
// anfitrión en Rust) coincide con la concedida para UN turno.
// Revalidar aquí importa porque en Chrome el objeto Tool anterior
// a una sustitución ejecuta la implementación nueva: sin esta
// comprobación al despachar, lo concedido para v1 ejecutaría v2.
// Si `executeTool` rechaza tras pasar la identidad, el resultado
// se declara incierto (`dispatched:true, uncertain:true`): el
// efecto pudo ocurrir y debe no reenviarse jamás en silencio.
(function () {
  "use strict";

  var MAX_QUERY_KEYS = 32;
  var MAX_KEY_LEN = 64;
  var MAX_HASH_ROUTE_LEN = 256;
  var POLL_MS = 500;
  // BEG-010 — espejo de los límites del anfitrión (src/webmcp.rs).
  var MAX_TOOLS = 64;
  var MAX_PARAMS = 32;
  var MAX_TOOL_NAME_LEN = 64;
  var MAX_DESC_LEN = 256;
  var MAX_TOKEN_LEN = 64;

  function cleanQueryKeys(search) {
    var keys = [];
    try {
      var seen = new Set();
      new URLSearchParams(search || "").forEach(function (_value, key) {
        var k = String(key).slice(0, MAX_KEY_LEN);
        if (!k || /[\s=&?#]/.test(k)) return;
        if (!seen.has(k)) {
          seen.add(k);
          keys.push(k);
        }
      });
    } catch (e) {
      return [];
    }
    keys.sort();
    return keys.slice(0, MAX_QUERY_KEYS);
  }

  function cleanHashRoute(hash) {
    var h = String(hash || "");
    if (!h.startsWith("#/")) return undefined;
    var path = h.split("?")[0];
    if (path.length > MAX_HASH_ROUTE_LEN) return undefined;
    if (!/^#\/[A-Za-z0-9\-._~/%]*$/.test(path)) return undefined;
    return path;
  }

  function cleanRole(target) {
    var raw = "";
    try {
      raw = target && typeof target.getAttribute === "function"
        ? String(target.getAttribute("role") || "")
        : "";
    } catch (e) {
      raw = "";
    }
    var role = raw.toLowerCase().slice(0, 32);
    return /^[a-z-]*$/.test(role) ? role : "";
  }

  function cleanTag(target) {
    var raw = target && target.tagName ? String(target.tagName) : "OTHER";
    var tag = raw.toUpperCase().slice(0, 16);
    return /^[A-Z][A-Z0-9]*$/.test(tag) ? tag : "OTHER";
  }

  // ── BEG-010: limpieza de metadatos WebMCP ──

  function cleanToolName(raw) {
    var name = String(raw == null ? "" : raw);
    if (!name || name.length > MAX_TOOL_NAME_LEN) return null;
    return /^[A-Za-z0-9._-]+$/.test(name) ? name : null;
  }

  function cleanDesc(raw) {
    var s = String(raw == null ? "" : raw)
      .replace(/[\u0000-\u001f\u007f]/g, " ")
      .trim()
      .slice(0, MAX_DESC_LEN);
    return s;
  }

  function cleanToken(raw) {
    var s = String(raw == null ? "" : raw);
    if (s.length > MAX_TOKEN_LEN || /[\s=&?#]/.test(s)) return "";
    return s;
  }

  function cleanOrigin(raw) {
    var s = String(raw == null ? "" : raw);
    return /^https?:\/\/[^/?#@\s]+$/.test(s) && s.length <= 512 ? s : null;
  }

  function cleanParams(schema) {
    var props = schema && typeof schema === "object" ? schema.properties : null;
    if (!props || typeof props !== "object") return [];
    var names = [];
    var seen = new Set();
    Object.keys(props).forEach(function (key) {
      var k = cleanToken(key);
      if (!k || seen.has(k)) return;
      seen.add(k);
      names.push(k);
    });
    names.sort();
    return names.slice(0, MAX_PARAMS);
  }

  // Solo hints afirmados en positivo cuentan como declarados. Sin
  // ninguno, los efectos son desconocidos: nunca «seguro».
  function effectsFromAnnotations(annotations) {
    var list = [];
    if (annotations && typeof annotations === "object") {
      if (annotations.readOnlyHint === true) list.push("read");
      if (annotations.consequentialHint === true) list.push("consequential");
      if (annotations.destructiveHint === true) list.push("destructive");
      if (annotations.openWorldHint === true) list.push("open_world");
    }
    return {
      effects: list,
      effectsStatus: list.length > 0 ? "declared" : "unknown",
    };
  }

  // Superficie real disponible, si la hay. Se prefiere la actual
  // (`document.modelContext`); la histórica en `navigator` se acepta
  // solo si es lo único que el navegador expone. Solo lectura: esta
  // función jamás registra ni ejecuta nada.
  function findModelContext(env) {
    if (env.modelContext) return { mc: env.modelContext, surface: "document.modelContext" };
    var doc = env.document || {};
    if (doc.modelContext) return { mc: doc.modelContext, surface: "document.modelContext" };
    var nav = (env.window && env.window.navigator) || env.navigator || null;
    if (nav && nav.modelContext) {
      return { mc: nav.modelContext, surface: "navigator.modelContext" };
    }
    return null;
  }

  // Formularios declarativos de este documento: nombre de
  // herramienta → identidad del formulario (id/name, jamás valores).
  function collectDeclaredForms(doc) {
    var byName = new Map();
    try {
      var forms = doc.querySelectorAll
        ? doc.querySelectorAll("form[toolname]")
        : [];
      Array.prototype.forEach.call(forms || [], function (form) {
        try {
          var toolName = cleanToolName(
            form && typeof form.getAttribute === "function"
              ? form.getAttribute("toolname")
              : null,
          );
          if (!toolName || byName.has(toolName)) return;
          byName.set(toolName, {
            formId: cleanToken(form.id || ""),
            formName: cleanToken(
              typeof form.getAttribute === "function"
                ? form.getAttribute("name") || ""
                : "",
            ),
          });
        } catch (e) { /* un formulario ilegible se omite */ }
      });
    } catch (e) { /* sin DOM fiable no hay vínculo que afirmar */ }
    return byName;
  }

  // BEG-024 — Metadatos limpios de una herramienta enumerada (los
  // comparte el descubrimiento, que jamás ejecuta, y el ejecutor
  // delegado, que revalida la identidad al despachar).
  function toolMeta(t, forms, locOrigin) {
    var name = cleanToolName(t && t.name);
    if (!name) return null;
    var form = forms && typeof forms.get === "function" ? forms.get(name) : null;
    var eff = effectsFromAnnotations(t.annotations);
    var toolOrigin = cleanOrigin(t.origin) || cleanOrigin(locOrigin);
    if (!toolOrigin) return null;
    return {
      name: name,
      kind: form ? "declarative" : "imperative",
      origin: toolOrigin,
      frame: "principal",
      description: cleanDesc(t.description),
      params: cleanParams(t.inputSchema),
      effects: eff.effects,
      effectsStatus: eff.effectsStatus,
      formId: form ? form.formId : "",
      formName: form ? form.formName : "",
      formLinked: !!form,
    };
  }

  // BEG-024 — Identidad estable, espejo exacto de
  // `webmcp::tool_identity` en Rust (FNV-1a de 64 bits sobre la
  // forma canónica; el anfitrión concede por esta identidad y el
  // ejecutor la recalcula en el instante del despacho).
  function toolIdentity(m) {
    var canonical = [
      m.name, m.kind, m.origin, m.frame, m.description,
      (m.params || []).join(","), (m.effects || []).join(","),
      m.effectsStatus, m.formId, m.formName, String(!!m.formLinked),
    ].join("|");
    var hash = 0xcbf29ce484222325n;
    // UTF-8 a mano (sin depender de TextEncoder en cada contexto).
    var bytes = [];
    for (var c = 0; c < canonical.length; c++) {
      var cp = canonical.codePointAt(c);
      if (cp > 0xffff) c += 1;
      if (cp < 0x80) bytes.push(cp);
      else if (cp < 0x800) bytes.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
      else if (cp < 0x10000) bytes.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
      else bytes.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 0x3f), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
    }
    for (var i = 0; i < bytes.length; i++) {
      hash ^= BigInt(bytes[i]);
      hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
    }
    return hash.toString(16).padStart(16, "0");
  }

  // BEG-024 — Único despacho delegado. `request`:
  // {toolName, input, expectedIdentity}. Devuelve, sin lanzar:
  // - {dispatched:false, reason:"sin-superficie"|"herramienta-ausente"|"identidad-distinta", identity?}
  // - {dispatched:true, identity, result} — executeTool resolvió.
  // - {dispatched:true, uncertain:true, reason:"executeTool-rechazado", error, identity}
  //   — el efecto pudo ocurrir: incierto declarado, no reenviar.
  async function executeDelegatedTool(env, request) {
    var safeEnv = env || {};
    var req = request || {};
    var toolName = cleanToolName(req.toolName);
    var expected = String(req.expectedIdentity || "");
    if (!toolName || !expected) {
      return { dispatched: false, reason: "solicitud-invalida" };
    }
    var found = findModelContext(safeEnv);
    if (!found || typeof found.mc.executeTool !== "function" || typeof found.mc.getTools !== "function") {
      return { dispatched: false, reason: "sin-superficie" };
    }
    var mc = found.mc;
    var raw;
    try {
      raw = await mc.getTools();
    } catch (e) {
      return { dispatched: false, reason: "sin-superficie" };
    }
    if (!Array.isArray(raw)) return { dispatched: false, reason: "sin-superficie" };
    var win = safeEnv.window || globalThis;
    var doc = safeEnv.document || win.document;
    var forms = collectDeclaredForms(doc);
    var locOrigin = String((win.location || {}).origin || "");
    var tool = null;
    var meta = null;
    for (var i = 0; i < raw.length; i++) {
      var m = toolMeta(raw[i], forms, locOrigin);
      if (m && m.name === toolName) { tool = raw[i]; meta = m; break; }
    }
    if (!tool || !meta) return { dispatched: false, reason: "herramienta-ausente" };
    var identity = toolIdentity(meta);
    if (identity !== expected) {
      return { dispatched: false, reason: "identidad-distinta", identity: identity };
    }
    try {
      var result = await mc.executeTool(tool, req.input == null ? {} : req.input);
      return { dispatched: true, identity: identity, result: result };
    } catch (e) {
      return {
        dispatched: true,
        uncertain: true,
        reason: "executeTool-rechazado",
        error: String(e && e.message ? e.message : e),
        identity: identity,
      };
    }
  }

  function makeDocumentId(env) {
    if (env.documentId) return String(env.documentId);
    try {
      var buf = new Uint8Array(16);
      (env.crypto || globalThis.crypto).getRandomValues(buf);
      return Array.from(buf, function (b) {
        return b.toString(16).padStart(2, "0");
      }).join("");
    } catch (e) {
      return "doc-" + Date.now().toString(36) + "-" + Math.random().toString(36).slice(2);
    }
  }

  function createObserver(env) {
    var win = env.window;
    var doc = env.document;
    var send = env.send;
    var documentId = makeDocumentId(env);
    var stopped = false;
    var lastHref = null;
    var timer = null;
    var disposers = [];
    var lastWebmcpSig = null;
    var webmcpPromise = null;
    var webmcpForcePending = false;

    function on(target, type, handler, capture) {
      if (!target || typeof target.addEventListener !== "function") return;
      target.addEventListener(type, handler, capture);
      disposers.push(function () {
        if (typeof target.removeEventListener === "function") {
          try { target.removeEventListener(type, handler, capture); } catch (e) { /* noop */ }
        }
      });
    }

    function emit(event) {
      if (stopped) return;
      send({ type: "begira-change", documentId: documentId, event: event });
    }

    function routeEvent() {
      var loc = win.location || {};
      var event = {
        kind: "route",
        pathname: String(loc.pathname || "/").slice(0, 512),
        queryKeys: cleanQueryKeys(loc.search || ""),
      };
      var hashRoute = cleanHashRoute(loc.hash || "");
      if (hashRoute !== undefined) event.hashRoute = hashRoute;
      emit(event);
    }

    function focusEvent() {
      emit({
        kind: "focus",
        focused: typeof doc.hasFocus === "function" ? !!doc.hasFocus() : false,
        visibility: doc.visibilityState === "hidden" ? "hidden" : "visible",
      });
    }

    function controlEvent(phase) {
      return function (e) {
        emit({
          kind: "control",
          phase: phase,
          tag: cleanTag(e && e.target),
          role: cleanRole(e && e.target),
        });
      };
    }

    // BEG-010 — Instantánea de descubrimiento. Solo metadatos:
    // `getTools()` enumera; jamás se invoca `executeTool` ni
    // `registerTool`/`provideContext`, y nada se concede aquí.
    async function discoverWebMCP() {
      var found = findModelContext(env);
      if (!found) {
        return { supported: false, surface: "none", enumerable: false, tools: [] };
      }
      var mc = found.mc;
      if (typeof mc.getTools !== "function") {
        return { supported: true, surface: found.surface, enumerable: false, tools: [] };
      }
      var raw;
      try {
        raw = await mc.getTools();
      } catch (e) {
        return { supported: true, surface: found.surface, enumerable: false, tools: [] };
      }
      if (!Array.isArray(raw)) {
        return { supported: true, surface: found.surface, enumerable: false, tools: [] };
      }
      var forms = collectDeclaredForms(doc);
      var locOrigin = String((win.location || {}).origin || "");
      var tools = [];
      var seen = new Set();
      for (var i = 0; i < raw.length && tools.length < MAX_TOOLS; i++) {
        var t = raw[i];
        try {
          var meta = toolMeta(t, forms, locOrigin);
          if (!meta || seen.has(meta.name)) continue;
          seen.add(meta.name);
          tools.push(meta);
        } catch (e) { /* herramienta ilegible: se omite, no se inventa */ }
      }
      tools.sort(function (a, b) { return a.name < b.name ? -1 : a.name > b.name ? 1 : 0; });
      return { supported: true, surface: found.surface, enumerable: true, tools: tools };
    }

    // Emite la instantánea solo cuando cambia (registro, sustitución
    // o retirada en la página). Un solo vuelo a la vez. Con `force`
    // emite aunque nada haya cambiado: la pide el worker tras crear
    // la concesión (BEG-043 AC1), porque la emisión inmediata previa
    // a la concesión se descartó en el worker y no debe perderse.
    function checkWebMCP(force) {
      if (stopped) return Promise.resolve(null);
      if (webmcpPromise) {
        if (force) webmcpForcePending = true;
        return webmcpPromise;
      }
      webmcpForcePending = !!force;
      webmcpPromise = discoverWebMCP().then(
        function (snap) {
          webmcpPromise = null;
          var forced = webmcpForcePending;
          webmcpForcePending = false;
          if (stopped) return snap;
          var sig = JSON.stringify(snap);
          if (sig !== lastWebmcpSig || forced) {
            lastWebmcpSig = sig;
            var event = { kind: "webmcp" };
            Object.keys(snap).forEach(function (k) { event[k] = snap[k]; });
            emit(event);
          }
          return snap;
        },
        function () {
          webmcpPromise = null;
          webmcpForcePending = false;
          return null;
        },
      );
      return webmcpPromise;
    }

    function probe() {
      var loc = win.location || {};
      var subFrameCount = 0;
      try {
        subFrameCount = doc.querySelectorAll
          ? doc.querySelectorAll("iframe").length
          : 0;
      } catch (e) {
        subFrameCount = 0;
      }
      return {
        documentId: documentId,
        origin: String(loc.origin || ""),
        pathname: String(loc.pathname || "/").slice(0, 512),
        queryKeys: cleanQueryKeys(loc.search || ""),
        capabilities: ["route", "focus", "control"],
        webmcpSurface: (function () {
          var found = findModelContext(env);
          return found ? found.surface : null;
        })(),
        subFrameCount: subFrameCount,
        hasHistory: !!(win.history && typeof win.history.pushState === "function"),
      };
    }

    function start() {
      if (stopped) return;
      on(win, "popstate", routeEvent);
      on(win, "hashchange", routeEvent);
      on(doc, "visibilitychange", focusEvent);
      on(win, "focus", focusEvent);
      on(win, "blur", focusEvent);
      on(doc, "focusin", controlEvent("focus"), true);
      on(doc, "focusout", controlEvent("blur"), true);
      lastHref = String((win.location || {}).href || "");
      var setIntervalFn = env.setInterval || setInterval;
      var clearIntervalFn = env.clearInterval || clearInterval;
      timer = setIntervalFn(function () {
        var href = String((win.location || {}).href || "");
        if (!stopped && href !== lastHref) {
          lastHref = href;
          routeEvent();
        }
        checkWebMCP();
      }, POLL_MS);
      if (timer && typeof timer.unref === "function") timer.unref();
      routeEvent();
      focusEvent();
      // BEG-010: instantánea inicial y redescubrimiento inmediato
      // cuando la propia superficie avisa de un cambio (solo
      // metadatos; el evento no concede ni ejecuta nada).
      var foundMc = findModelContext(env);
      if (foundMc && foundMc.mc && typeof foundMc.mc.addEventListener === "function") {
        on(foundMc.mc, "toolchange", function () { checkWebMCP(); });
      }
      checkWebMCP();
    }

    function stop() {
      if (stopped) return;
      stopped = true;
      if (timer !== null) {
        (env.clearInterval || clearInterval)(timer);
        timer = null;
      }
      disposers.forEach(function (d) { try { d(); } catch (e) { /* noop */ } });
      disposers = [];
    }

    return {
      documentId: documentId,
      probe: probe,
      routeEvent: routeEvent,
      focusEvent: focusEvent,
      controlEvent: controlEvent,
      discoverWebMCP: discoverWebMCP,
      checkWebMCP: checkWebMCP,
      executeDelegatedTool: function (request) {
        return executeDelegatedTool(env, request);
      },
      start: start,
      stop: stop,
      isStopped: function () { return stopped; },
    };
  }

  globalThis.__begiraObserverFactory = {
    createObserver: createObserver,
    executeDelegatedTool: executeDelegatedTool,
    toolIdentity: toolIdentity,
  };

  // ── Cableado en el navegador (script inyectado) ──
  if (
    typeof chrome !== "undefined" &&
    chrome.runtime &&
    typeof chrome.runtime.onMessage !== "undefined" &&
    typeof window !== "undefined" &&
    typeof document !== "undefined"
  ) {
    if (!window.__begiraTabObserver) {
      var observer = createObserver({
        window: window,
        document: document,
        send: function (msg) {
          try {
            var p = chrome.runtime.sendMessage(msg);
            if (p && typeof p.catch === "function") p.catch(function () {});
          } catch (e) { /* background dormido: se omite el aviso */ }
        },
      });
      window.__begiraTabObserver = observer;
      chrome.runtime.onMessage.addListener(function (msg, sender, sendResponse) {
        if (!msg) return;
        if (msg.type === "begira-probe") {
          sendResponse(observer.probe());
        } else if (msg.type === "begira-stop") {
          observer.stop();
        } else if (msg.type === "begira-refresh-webmcp") {
          // BEG-043 AC1: rediscovery forzado tras la concesión.
          observer.checkWebMCP(true);
        }
      });
      observer.start();
    }
  }
})();
