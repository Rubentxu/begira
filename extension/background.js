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
  var EXPECTED_CONTRACT_VERSION = 1;
  // BEG-117:DECLARATIONS-BEGIN — Declaraciones explícitas de contrato
  // con el anfitrión (fuente de verdad consumida por validateEvent,
  // postToHost y el listener del puerto, y leída por
  // lab/042-puertas/generar-contratos.mjs). Cambiar una lista aquí
  // cambia el contrato y exige regenerar docs/contratos.md;
  // renombrar una función emisora no cambia el documento.
  var ALLOWED_CAPABILITIES = ["route", "focus", "control"];
  var EVENT_KEYS = {
    route: ["kind", "pathname", "queryKeys", "hashRoute"],
    focus: ["kind", "focused", "visibility"],
    control: ["kind", "phase", "tag", "role"],
    webmcp: ["kind", "supported", "surface", "enumerable", "tools"],
    tool: ["name", "kind", "origin", "frame", "description",
           "params", "effects", "effectsStatus",
           "formId", "formName", "formLinked"],
  };
  var HOST_OUTGOING = {
    status: { claves: ["type"], event: null },
    grant: { claves: ["type", "tabId", "origin", "documentId", "pathname", "capabilities", "gesture"], event: null },
    change: { claves: ["type", "tabId", "origin", "documentId", "event"], event: EVENT_KEYS.webmcp },
    revoke: { claves: ["type", "tabId", "reason"], event: null },
  };
  var HOST_RESPONSES_OBSERVED = ["granted", "accepted", "status", "revoked", "rejected"];
  // BEG-117:DECLARATIONS-END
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
      if (!keysSubset(event, EVENT_KEYS.route)) {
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
      if (!keysSubset(event, EVENT_KEYS.focus)) {
        return "unexpected-event-keys";
      }
      if (typeof event.focused !== "boolean") return "invalid-focused";
      if (event.visibility !== "visible" && event.visibility !== "hidden") {
        return "invalid-visibility";
      }
      return null;
    }
    if (event.kind === "control") {
      if (!keysSubset(event, EVENT_KEYS.control)) {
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
    if (event.kind === "webmcp") {
      // BEG-010 — espejo de validate_event (tabhost.rs) +
      // parse_snapshot (webmcp.rs). Lista cerrada y consistente:
      // declarado ⇔ efectos no vacíos; declarativo ⇔ formulario.
      if (!keysSubset(event, EVENT_KEYS.webmcp)) {
        return "webmcp-unexpected-keys";
      }
      if (typeof event.supported !== "boolean") return "webmcp-invalid-supported";
      if (typeof event.enumerable !== "boolean") return "webmcp-invalid-enumerable";
      var surface = event.surface;
      if (surface !== "document.modelContext" && surface !== "navigator.modelContext" &&
          surface !== "none") {
        return "webmcp-invalid-surface";
      }
      if (!event.supported && (surface !== "none" || event.enumerable)) {
        return "webmcp-inconsistent";
      }
      if (event.supported && surface === "none") return "webmcp-inconsistent";
      if (!Array.isArray(event.tools) || event.tools.length > 64 ||
          (!event.enumerable && event.tools.length > 0)) {
        return "webmcp-invalid-tools";
      }
      var seenNames = new Set();
      var EFFECTS = ["read", "consequential", "destructive", "open_world"];
      var tokenOk = function (s, max) {
        return typeof s === "string" && s.length <= max && !/[=\s&?#]/.test(s) &&
          Array.from(s).every(function (c) { return c.codePointAt(0) > 31; });
      };
      for (var ti = 0; ti < event.tools.length; ti++) {
        var tool = event.tools[ti];
        if (!isPlainObject(tool) ||
            !keysSubset(tool, EVENT_KEYS.tool)) {
          return "webmcp-invalid-tool";
        }
        if (typeof tool.name !== "string" || !/^[A-Za-z0-9._-]{1,64}$/.test(tool.name) ||
            seenNames.has(tool.name)) {
          return "webmcp-invalid-tool";
        }
        seenNames.add(tool.name);
        if (tool.kind !== "declarative" && tool.kind !== "imperative") {
          return "webmcp-invalid-tool";
        }
        if (typeof tool.origin !== "string" ||
            !/^https?:\/\/[^/?#@\s]+$/.test(tool.origin) || tool.origin.length > 512) {
          return "webmcp-invalid-tool";
        }
        if (tool.frame !== "principal") return "webmcp-invalid-tool";
        if (typeof tool.description !== "string" || tool.description.length > 256 ||
            !Array.from(tool.description).every(function (c) { return c.codePointAt(0) > 31; })) {
          return "webmcp-invalid-tool";
        }
        if (!Array.isArray(tool.params) || tool.params.length > 32 ||
            tool.params.some(function (p) { return !tokenOk(p, 64) || p.length === 0; })) {
          return "webmcp-invalid-tool";
        }
        if (!Array.isArray(tool.effects) || tool.effects.length > 4 ||
            tool.effects.some(function (e) { return EFFECTS.indexOf(e) === -1; }) ||
            new Set(tool.effects).size !== tool.effects.length) {
          return "webmcp-invalid-tool";
        }
        if (tool.effectsStatus === "declared") {
          if (tool.effects.length === 0) return "webmcp-invalid-tool";
        } else if (tool.effectsStatus === "unknown") {
          if (tool.effects.length !== 0) return "webmcp-invalid-tool";
        } else {
          return "webmcp-invalid-tool";
        }
        if (!tokenOk(tool.formId, 64) || !tokenOk(tool.formName, 64)) {
          return "webmcp-invalid-tool";
        }
        if (typeof tool.formLinked !== "boolean" ||
            (tool.kind === "declarative") !== tool.formLinked) {
          return "webmcp-invalid-tool";
        }
      }
      return null;
    }
    return "unknown-event-kind";
  }

  function parseVersionCore(version) {
    if (typeof version !== "string") return null;
    var m = version.trim().match(/^v?(\d+)\.(\d+)(?:\.(\d+))?/);
    if (!m) return null;
    return {
      major: Number(m[1]),
      minor: Number(m[2]),
      patch: m[3] !== undefined ? Number(m[3]) : 0,
    };
  }

  function versionsDifferMaterially(hostVersion, extensionVersion) {
    var h = parseVersionCore(hostVersion);
    var e = parseVersionCore(extensionVersion);
    if (!h || !e) return false;
    return h.major !== e.major || h.minor !== e.minor;
  }

  function makeUnknownCompatibility(expectedContractVersion) {
    return {
      status: "unknown",
      compatible: null,
      code: null,
      hostVersion: null,
      contractVersion: null,
      expectedContractVersion: expectedContractVersion,
      warning: null,
    };
  }

  // Evaluate native host version/contract compatibility from a status
  // (or pre-handshake rejected) reply. Fail-closed on missing or
  // mismatched contractVersion.
  function evaluateHostCompatibility(msg, expectedContractVersion, extensionVersion) {
    var expected = typeof expectedContractVersion === "number"
      ? expectedContractVersion : EXPECTED_CONTRACT_VERSION;
    if (!isPlainObject(msg)) {
      return {
        status: "contract-missing",
        compatible: false,
        code: "host-contract-missing",
        hostVersion: null,
        contractVersion: null,
        expectedContractVersion: expected,
        warning: "Native host did not report contractVersion (expected v" + expected + "). Update the begira binary and re-run extension/install-host.sh.",
      };
    }
    var hostVersion = typeof msg.hostVersion === "string" && msg.hostVersion.trim().length > 0
      ? msg.hostVersion.trim() : null;
    var contractVersion = typeof msg.contractVersion === "number" && Number.isInteger(msg.contractVersion)
      ? msg.contractVersion : null;
    if (msg.type === "rejected" || contractVersion === null) {
      return {
        status: "contract-missing",
        compatible: false,
        code: "host-contract-missing",
        hostVersion: hostVersion,
        contractVersion: null,
        expectedContractVersion: expected,
        warning: "Native host did not report contractVersion (expected v" + expected + "). Update the begira binary and re-run extension/install-host.sh.",
      };
    }
    if (contractVersion !== expected) {
      return {
        status: "contract-mismatch",
        compatible: false,
        code: "host-contract-mismatch",
        hostVersion: hostVersion,
        contractVersion: contractVersion,
        expectedContractVersion: expected,
        warning: "Native host contract v" + contractVersion + " does not match extension contract v" + expected + ". Update begira or reload the matching extension and re-run extension/install-host.sh.",
      };
    }
    if (versionsDifferMaterially(hostVersion, extensionVersion)) {
      return {
        status: "version-mismatch",
        compatible: true,
        code: "host-version-mismatch",
        hostVersion: hostVersion,
        contractVersion: contractVersion,
        expectedContractVersion: expected,
        warning: "Native host version " + hostVersion + " differs from extension version " + extensionVersion + " (contract v" + contractVersion + " matches). Rebuild begira or update the extension if behavior differs.",
      };
    }
    return {
      status: "compatible",
      compatible: true,
      code: null,
      hostVersion: hostVersion,
      contractVersion: contractVersion,
      expectedContractVersion: expected,
      warning: null,
    };
  }

  function createBackground(chromeApi, opts) {
    opts = opts || {};
    var setTimeoutFn = opts.setTimeoutFn || setTimeout;
    var reconnectDelayMs = typeof opts.reconnectDelayMs === "number"
      ? opts.reconnectDelayMs : 1000;
    var expectedContractVersion = typeof opts.expectedContractVersion === "number"
      ? opts.expectedContractVersion : EXPECTED_CONTRACT_VERSION;
    var extensionVersion = typeof opts.extensionVersion === "string"
      ? opts.extensionVersion
      : (chromeApi && chromeApi.runtime && typeof chromeApi.runtime.getManifest === "function"
          ? ((chromeApi.runtime.getManifest() || {}).version || null)
          : null);

    var grant = null;
    var port = null;
    var portGeneration = 0;
    var portConnected = false;
    var grantSentOnPort = false;
    var reconnectAttempts = 0;
    var reconnectTimer = null;
    var lastError = null;
    var lastHostReply = null;
    var hostCompatibility = makeUnknownCompatibility(expectedContractVersion);

    // BEG-010 — resumen WebMCP para el panel. La autoridad del
    // catálogo es el anfitrión (status.webmcp); aquí solo se
    // conserva la última instantánea aceptada de esta concesión.
    var EMPTY_WEBMCP = { supported: false, surface: "none", enumerable: false, tools: [] };

    function copyCompatibility() {
      return {
        status: hostCompatibility.status,
        compatible: hostCompatibility.compatible,
        code: hostCompatibility.code,
        hostVersion: hostCompatibility.hostVersion,
        contractVersion: hostCompatibility.contractVersion,
        expectedContractVersion: hostCompatibility.expectedContractVersion,
        warning: hostCompatibility.warning,
      };
    }

    function getState() {
      var compat = copyCompatibility();
      if (!grant) {
        return {
          sharing: false, tabId: null, origin: null, documentId: null,
          pathname: null, capabilities: [], subFrameCount: 0,
          hasHistory: false, hostConnected: portConnected,
          expectedContractVersion: expectedContractVersion,
          hostVersion: compat.hostVersion,
          contractVersion: compat.contractVersion,
          hostCompatibility: compat,
          lastError: lastError, lastHostReply: lastHostReply,
          webmcp: EMPTY_WEBMCP,
        };
      }
      return {
        sharing: true, tabId: grant.tabId, origin: grant.origin,
        documentId: grant.documentId, pathname: grant.pathname,
        capabilities: grant.capabilities.slice(),
        subFrameCount: grant.subFrameCount, hasHistory: grant.hasHistory,
        hostConnected: portConnected,
        expectedContractVersion: expectedContractVersion,
        hostVersion: compat.hostVersion,
        contractVersion: compat.contractVersion,
        hostCompatibility: compat,
        lastError: lastError,
        lastHostReply: lastHostReply,
        webmcp: grant.webmcp || EMPTY_WEBMCP,
      };
    }

    function postToHost(message) {
      if (!port || !portConnected) return false;
      // BEG-117: solo salen los tipos y claves declarados en
      // HOST_OUTGOING; cualquier otra cosa se rechaza aquí.
      var declarada = message && HOST_OUTGOING[message.type];
      if (!declarada || !keysSubset(message, declarada.claves)) {
        lastError = "host-contract-violation";
        return false;
      }
      // BEG-158: fail-closed gate. Never send grant or page change
      // data until the native host confirms a compatible contract;
      // status (handshake) and revoke (stop sharing) always pass.
      if ((message.type === "grant" || message.type === "change") &&
          hostCompatibility.compatible !== true) {
        return false;
      }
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

    // BEG-043 — Reenvío de la instantánea WebMCP vigente tras el
    // grant. El anfitrión nuevo nace con el catálogo vacío (su
    // `handle_grant` lo limpia) y el contenido no reemite sin
    // cambios, así que sin esto una reconexión dejaba los dos lados
    // divergentes hasta el próximo cambio de página. Va como
    // `change` válido de la lista cerrada, nunca como mensaje nuevo.
    function sendWebmcpToHost() {
      if (!grant || !grant.webmcp) return false;
      var wm = grant.webmcp;
      return postToHost({
        type: "change", tabId: grant.tabId, origin: grant.origin,
        documentId: grant.documentId,
        event: {
          kind: "webmcp", supported: wm.supported, surface: wm.surface,
          enumerable: wm.enumerable,
          tools: wm.tools.map(function (t) {
            return {
              name: t.name, kind: t.kind, origin: t.origin, frame: t.frame,
              description: t.description, params: t.params.slice(),
              effects: t.effects.slice(), effectsStatus: t.effectsStatus,
              formId: t.formId, formName: t.formName, formLinked: t.formLinked,
            };
          }),
        },
      });
    }

    function sendGrantAndSnapshotToHost() {
      if (!grant) return false;
      var sent = sendGrantToHost();
      if (sent) {
        grantSentOnPort = true;
        sendWebmcpToHost();
      }
      return sent;
    }

    // BEG-043 AC1 — La instantánea inmediata del observador se
    // emite al inyectarlo, antes de que exista esta concesión, y
    // el worker la descarta (`no-active-grant`): el contenido la
    // da por emitida y no la repite. Al crear la concesión se pide
    // un redescubrimiento forzado; el contenido vuelve a enumerar
    // la superficie real y emite, y el worker la valida y la
    // reenvía al anfitrión tras el grant ya enviado por el puerto.
    function requestWebmcpRefresh(tabId) {
      try {
        var p = chromeApi.tabs.sendMessage(tabId, { type: "begira-refresh-webmcp" });
        if (p && typeof p.catch === "function") p.catch(function () {});
      } catch (e) { /* la pestaña puede estar navegando o cerrada */ }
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
      portGeneration += 1;
      var myPortGen = portGeneration;
      portConnected = true;
      grantSentOnPort = false;
      hostCompatibility = makeUnknownCompatibility(expectedContractVersion);
      if (p.onMessage && typeof p.onMessage.addListener === "function") {
        p.onMessage.addListener(function (msg) {
          if (myPortGen !== portGeneration) return;
          if (port !== p && !(port === null && msg && msg.type === "revoked")) return;
          lastHostReply = msg || null;
          // Solo una respuesta del anfitrión prueba que volvió: ahí
          // se reinicia el contador de reconexiones.
          if (msg && HOST_RESPONSES_OBSERVED.indexOf(msg.type) !== -1 &&
              msg.type !== "rejected") {
            reconnectAttempts = 0;
          }
          if (msg && msg.type === "status") {
            hostCompatibility = evaluateHostCompatibility(
              msg, expectedContractVersion, extensionVersion,
            );
            if (hostCompatibility.compatible === false) {
              lastError = hostCompatibility.code;
              return;
            }
            if (lastError === "host-contract-missing" ||
                lastError === "host-contract-mismatch") {
              lastError = null;
            }
            // BEG-043: reconectar no basta con el grant; la instantánea
            // WebMCP vigente se reenvía en el mismo puerto, tras el grant.
            if (grant && !grantSentOnPort) sendGrantAndSnapshotToHost();
            return;
          }
          if (msg && msg.type === "rejected") {
            if (hostCompatibility.compatible === null) {
              hostCompatibility = evaluateHostCompatibility(
                msg, expectedContractVersion, extensionVersion,
              );
              lastError = hostCompatibility.code;
              return;
            }
            lastError = String(msg.reason || "rejected");
          }
        });
      }
      if (p.onDisconnect && typeof p.onDisconnect.addListener === "function") {
        p.onDisconnect.addListener(function () {
          if (port !== p) return;
          port = null;
          portConnected = false;
          grantSentOnPort = false;
          scheduleReconnect();
        });
      }
      // BEG-158: probe host version and contract before sending grant or
      // any page data.
      postToHost({ type: "status" });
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
      grantSentOnPort = false;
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
        webmcp: null,
      };
      lastError = null;
      if (!port || !portConnected) connectPort();
      else sendGrantAndSnapshotToHost();
      // BEG-043 AC1: la emisión inmediata previa a la concesión se
      // perdió por diseño (fail-closed); se pide su redescubrimiento
      // ahora que la ligadura existe. Es de solo lectura.
      requestWebmcpRefresh(tab.id);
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
      if (hostCompatibility.compatible === false) {
        return hostCompatibility.code || "host-contract-mismatch";
      }
      if (msg.event.kind === "route") grant.pathname = msg.event.pathname;
      if (msg.event.kind === "webmcp") {
        // Solo se conserva tras validar (arriba): el panel muestra
        // esta instantánea; el catálogo con identidades lo lleva
        // el anfitrión. Descubrir no concede nada nuevo.
        grant.webmcp = {
          supported: msg.event.supported,
          surface: msg.event.surface,
          enumerable: msg.event.enumerable,
          tools: msg.event.tools.map(function (t) {
            return {
              name: t.name, kind: t.kind, origin: t.origin, frame: t.frame,
              description: t.description, params: t.params.slice(),
              effects: t.effects.slice(), effectsStatus: t.effectsStatus,
              formId: t.formId, formName: t.formName, formLinked: t.formLinked,
            };
          }),
        };
      }
      if (hostCompatibility.compatible === null) {
        return "host-version-pending";
      }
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
    evaluateHostCompatibility: evaluateHostCompatibility,
    originOf: originOf,
    HOST_NAME: HOST_NAME,
    EXPECTED_CONTRACT_VERSION: EXPECTED_CONTRACT_VERSION,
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
