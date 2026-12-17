// BEG-007 — Service worker (MV3): dueño del permiso de la pestaña.
//
// Invariantes:
// - Sin gesto explícito del panel no hay concesión, no se inyecta el
//   observador y no se acepta ningún mensaje de contenido.
// - La concesión liga (tabId, origin, documentId). Otra pestaña, un
//   iframe (frameId !== 0), otro origen u otro documento se descartan
//   aquí antes de tocar el anfitrión (segunda capa: tabhost.rs).
// - Una navegación completa (tabs.onUpdated status=loading) o un
//   cambio de origen invalida al instante, sin esperar al contenido.
// - Si el anfitrión cae, se reintenta reconectar unas veces y luego
//   se deja de compartir (fail-closed), nunca al revés.
// - Al anfitrión solo salen grant / change (lista cerrada) / revoke.
//   Este worker es de lectura: no existe puerto de escritura.
(function () {
  "use strict";

  var HOST_NAME = "com.begira.tab";
  var ALLOWED_CAPABILITIES = ["route", "focus", "control"];
  var MAX_RECONNECT_ATTEMPTS = 3;

  function originOf(url) {
    try {
      var u = new URL(String(url || ""));
      if (u.protocol !== "http:" && u.protocol !== "https:") return null;
      return u.origin;
    } catch (e) {
      return null;
    }
  }

  function isPlainObject(v) {
    return typeof v === "object" && v !== null && !Array.isArray(v);
  }

  function keysSubset(obj, allowed) {
    return Object.keys(obj).every(function (k) { return allowed.indexOf(k) !== -1; });
  }

  function printableNoSpace(s) {
    return typeof s === "string" && s.length > 0 && !/\s/.test(s) &&
      Array.from(s).every(function (c) { return c.codePointAt(0) > 31; });
  }

  // Espejo en JS de validate_event (tabhost.rs). Devuelve el motivo
  // de rechazo o null si el evento pertenece a la lista cerrada.
  function validateEvent(event) {
    if (!isPlainObject(event)) return "event-not-object";
    if (event.kind === "route") {
      if (!keysSubset(event, ["kind", "pathname", "queryKeys", "hashRoute"])) {
        return "unexpected-event-keys";
      }
      if (typeof event.pathname !== "string" || !event.pathname.startsWith("/") ||
          event.pathname.length > 512 || event.pathname.indexOf("#") !== -1 ||
          !printableNoSpace(event.pathname.replace(/^\/+/, "x"))) {
        return "invalid-pathname";
      }
      if (!Array.isArray(event.queryKeys) || event.queryKeys.length > 32) {
        return "invalid-query-keys";
      }
      for (var i = 0; i < event.queryKeys.length; i++) {
        var k = event.queryKeys[i];
        if (typeof k !== "string" || k.length === 0 || k.length > 64 ||
            /[\s=&?#]/.test(k)) {
          return "invalid-query-keys";
        }
      }
      if (event.hashRoute !== undefined &&
          (typeof event.hashRoute !== "string" || event.hashRoute.length > 256 ||
           !printableNoSpace(event.hashRoute))) {
        return "invalid-hash-route";
      }
      return null;
    }
    if (event.kind === "focus") {
      if (!keysSubset(event, ["kind", "focused", "visibility"])) {
        return "unexpected-event-keys";
      }
      if (typeof event.focused !== "boolean") return "invalid-focused";
      if (event.visibility !== "visible" && event.visibility !== "hidden") {
        return "invalid-visibility";
      }
      return null;
    }
    if (event.kind === "control") {
      if (!keysSubset(event, ["kind", "phase", "tag", "role"])) {
        return "unexpected-event-keys";
      }
      if (event.phase !== "focus" && event.phase !== "blur") return "invalid-phase";
      if (typeof event.tag !== "string" || !/^[A-Z][A-Z0-9]{0,15}$/.test(event.tag)) {
        return "invalid-tag";
      }
      if (typeof event.role !== "string" || event.role.length > 32 ||
          !/^[a-z-]*$/.test(event.role)) {
        return "invalid-role";
      }
      return null;
    }
    return "unknown-event-kind";
  }

  function createBackground(chromeApi, opts) {
    opts = opts || {};
    var setTimeoutFn = opts.setTimeoutFn || setTimeout;
    var reconnectDelayMs = typeof opts.reconnectDelayMs === "number"
      ? opts.reconnectDelayMs : 1000;

    var grant = null;
    var port = null;
    var portConnected = false;
    var reconnectAttempts = 0;
    var reconnectTimer = null;
    var lastError = null;
    var lastHostReply = null;

    function getState() {
      if (!grant) {
        return {
          sharing: false, tabId: null, origin: null, documentId: null,
          pathname: null, capabilities: [], subFrameCount: 0,
          hasHistory: false, hostConnected: portConnected,
          lastError: lastError, lastHostReply: lastHostReply,
        };
      }
      return {
        sharing: true, tabId: grant.tabId, origin: grant.origin,
        documentId: grant.documentId, pathname: grant.pathname,
        capabilities: grant.capabilities.slice(),
        subFrameCount: grant.subFrameCount, hasHistory: grant.hasHistory,
        hostConnected: portConnected, lastError: lastError,
        lastHostReply: lastHostReply,
      };
    }

    function postToHost(message) {
      if (!port || !portConnected) return false;
      try {
        port.postMessage(message);
        return true;
      } catch (e) {
        lastError = "host-post-failed";
        return false;
      }
    }

    function sendGrantToHost() {
      if (!grant) return false;
      return postToHost({
        type: "grant", tabId: grant.tabId, origin: grant.origin,
        documentId: grant.documentId, pathname: grant.pathname,
        capabilities: grant.capabilities.slice(), gesture: true,
      });
    }

    function clearReconnectTimer() {
      if (reconnectTimer !== null) {
        clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
    }

    function connectPort() {
      var p;
      try {
        p = chromeApi.runtime.connectNative(HOST_NAME);
      } catch (e) {
        lastError = "host-connect-failed";
        return false;
      }
      port = p;
      portConnected = true;
      if (p.onMessage && typeof p.onMessage.addListener === "function") {
        p.onMessage.addListener(function (msg) {
          lastHostReply = msg || null;
          // Solo una respuesta del anfitrión prueba que volvió: ahí
          // se reinicia el contador de reconexiones.
          if (msg && (msg.type === "granted" || msg.type === "accepted" ||
                      msg.type === "status" || msg.type === "revoked")) {
            reconnectAttempts = 0;
          }
          if (msg && msg.type === "rejected") lastError = String(msg.reason || "rejected");
        });
      }
      if (p.onDisconnect && typeof p.onDisconnect.addListener === "function") {
        p.onDisconnect.addListener(function () {
          portConnected = false;
          if (port === p) port = null;
          scheduleReconnect();
        });
      }
      if (grant) sendGrantToHost();
      return true;
    }

    function scheduleReconnect() {
      if (!grant || reconnectTimer !== null) return;
      if (reconnectAttempts >= MAX_RECONNECT_ATTEMPTS) {
        revokeLocal("host-lost", { notifyContent: true, notifyHost: false });
        return;
      }
      reconnectAttempts += 1;
      reconnectTimer = setTimeoutFn(function () {
        reconnectTimer = null;
        if (grant && !portConnected) connectPort();
      }, reconnectDelayMs);
      if (reconnectTimer && typeof reconnectTimer.unref === "function") {
        reconnectTimer.unref();
      }
    }

    function notifyContentStop(tabId) {
      try {
        var p = chromeApi.tabs.sendMessage(tabId, { type: "begira-stop" });
        if (p && typeof p.catch === "function") p.catch(function () {});
      } catch (e) { /* la pestaña puede estar navegando o cerrada */ }
    }

    function revokeLocal(reason, options) {
      options = options || {};
      if (!grant) return { ok: true, alreadyStopped: true, state: getState() };
      var g = grant;
      grant = null;
      clearReconnectTimer();
      if (options.notifyContent) notifyContentStop(g.tabId);
      if (options.notifyHost) {
        postToHost({ type: "revoke", tabId: g.tabId, reason: String(reason || "user") });
      }
      if (port) {
        try { port.disconnect(); } catch (e) { /* noop */ }
        port = null;
      }
      portConnected = false;
      reconnectAttempts = 0;
      return { ok: true, state: getState() };
    }

    // Gesto explícito del panel: única vía para crear la concesión.
    async function shareActiveTab() {
      var tabs = await chromeApi.tabs.query({ active: true, currentWindow: true });
      var tab = tabs && tabs[0];
      if (!tab || typeof tab.id !== "number") {
        lastError = "no-active-tab";
        return { ok: false, error: lastError, state: getState() };
      }
      var origin = originOf(tab.url);
      if (!origin) {
        lastError = "origin-not-allowed";
        return { ok: false, error: lastError, state: getState() };
      }
      if (grant) {
        revokeLocal("replaced-by-new-gesture", { notifyHost: true, notifyContent: true });
      }
      await chromeApi.scripting.executeScript({
        target: { tabId: tab.id, frameIds: [0] },
        files: ["content.js"],
      });
      var probe = await chromeApi.tabs.sendMessage(tab.id, { type: "begira-probe" });
      if (!isPlainObject(probe) || typeof probe.documentId !== "string" ||
          probe.documentId.length === 0 || probe.documentId.length > 128 ||
          probe.origin !== origin ||
          typeof probe.pathname !== "string" || !probe.pathname.startsWith("/")) {
        lastError = "invalid-probe";
        return { ok: false, error: lastError, state: getState() };
      }
      var caps = ALLOWED_CAPABILITIES.filter(function (c) {
        return Array.isArray(probe.capabilities) && probe.capabilities.indexOf(c) !== -1;
      });
      if (caps.length === 0) {
        lastError = "no-capabilities";
        return { ok: false, error: lastError, state: getState() };
      }
      grant = {
        tabId: tab.id, origin: origin, documentId: probe.documentId,
        pathname: probe.pathname, capabilities: caps,
        subFrameCount: typeof probe.subFrameCount === "number" ? probe.subFrameCount : 0,
        hasHistory: !!probe.hasHistory,
      };
      lastError = null;
      if (!port || !portConnected) connectPort();
      else sendGrantToHost();
      return { ok: true, state: getState() };
    }

    function stopSharing() {
      return revokeLocal("user", { notifyHost: true, notifyContent: true });
    }

    // Mensajes del observador. Devuelve "accepted"/ motivo de descarte.
    function handleContentMessage(msg, sender) {
      if (!grant) return "no-active-grant";
      if (!isPlainObject(msg) || msg.type !== "begira-change") return "unexpected-message";
      if (!sender || !sender.tab || sender.tab.id !== grant.tabId) return "wrong-tab";
      if (sender.frameId !== 0) return "unauthorized-frame";
      if (msg.documentId !== grant.documentId) return "document-mismatch";
      var senderOrigin = originOf(sender.url);
      if (senderOrigin !== grant.origin) return "origin-mismatch";
      var reason = validateEvent(msg.event);
      if (reason) {
        lastError = reason;
        return reason;
      }
      if (msg.event.kind === "route") grant.pathname = msg.event.pathname;
      var sent = postToHost({
        type: "change", tabId: grant.tabId, origin: grant.origin,
        documentId: grant.documentId, event: msg.event,
      });
      return sent ? "accepted" : "host-not-connected";
    }

    function handleTabUpdated(tabId, changeInfo, tab) {
      if (!grant || tabId !== grant.tabId) return;
      changeInfo = changeInfo || {};
      if (changeInfo.status === "loading") {
        // Navegación completa: el documento muere; referencias viejas
        // (documentId anterior) quedan invalidadas al instante.
        revokeLocal("navigation", { notifyHost: true, notifyContent: false });
        return;
      }
      var url = changeInfo.url || (tab && tab.url);
      if (url && originOf(url) !== grant.origin) {
        revokeLocal("origin-changed", { notifyHost: true, notifyContent: false });
      }
    }

    function handleTabRemoved(tabId) {
      if (grant && tabId === grant.tabId) {
        revokeLocal("tab-closed", { notifyHost: true, notifyContent: false });
      }
    }

    function handlePanelMessage(msg, sendResponse) {
      if (!isPlainObject(msg)) return false;
      if (msg.type === "begira-get-state") {
        sendResponse(getState());
        return false;
      }
      if (msg.type === "begira-share") {
        shareActiveTab().then(function (r) { sendResponse(r); }, function (e) {
          sendResponse({ ok: false, error: String((e && e.message) || e), state: getState() });
        });
        return true;
      }
      if (msg.type === "begira-stop") {
        sendResponse(stopSharing());
        return false;
      }
      return false;
    }

    function wire() {
      if (chromeApi.runtime && chromeApi.runtime.onMessage &&
          chromeApi.runtime.onMessage.addListener) {
        chromeApi.runtime.onMessage.addListener(function (msg, sender, sendResponse) {
          if (msg && (msg.type === "begira-share" || msg.type === "begira-stop" ||
                      msg.type === "begira-get-state")) {
            return handlePanelMessage(msg, sendResponse);
          }
          handleContentMessage(msg, sender);
          return false;
        });
      }
      if (chromeApi.tabs && chromeApi.tabs.onUpdated &&
          chromeApi.tabs.onUpdated.addListener) {
        chromeApi.tabs.onUpdated.addListener(handleTabUpdated);
      }
      if (chromeApi.tabs && chromeApi.tabs.onRemoved &&
          chromeApi.tabs.onRemoved.addListener) {
        chromeApi.tabs.onRemoved.addListener(handleTabRemoved);
      }
    }

    return {
      getState: getState,
      shareActiveTab: shareActiveTab,
      stopSharing: stopSharing,
      handleContentMessage: handleContentMessage,
      handleTabUpdated: handleTabUpdated,
      handleTabRemoved: handleTabRemoved,
      handlePanelMessage: handlePanelMessage,
      connectPort: connectPort,
      wire: wire,
      _test: {
        getGrant: function () { return grant; },
        isPortConnected: function () { return portConnected; },
      },
    };
  }

  globalThis.__begiraBackgroundFactory = {
    createBackground: createBackground,
    validateEvent: validateEvent,
    originOf: originOf,
    HOST_NAME: HOST_NAME,
  };

  // ── Cableado real en Chromium (service worker MV3) ──
  if (
    typeof chrome !== "undefined" &&
    chrome.runtime &&
    typeof chrome.runtime.getManifest === "function"
  ) {
    createBackground(chrome).wire();
  }
})();
