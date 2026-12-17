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
(function () {
  "use strict";

  var MAX_QUERY_KEYS = 32;
  var MAX_KEY_LEN = 64;
  var MAX_HASH_ROUTE_LEN = 256;
  var POLL_MS = 500;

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
      }, POLL_MS);
      if (timer && typeof timer.unref === "function") timer.unref();
      routeEvent();
      focusEvent();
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
      start: start,
      stop: stop,
      isStopped: function () { return stopped; },
    };
  }

  globalThis.__begiraObserverFactory = { createObserver: createObserver };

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
        }
      });
      observer.start();
    }
  }
})();
