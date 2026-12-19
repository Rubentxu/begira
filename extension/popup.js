// BEG-007 — Panel (AC#1): muestra origen, documento y capacidades
// observadas, y permite compartir esta pestaña (gesto explícito) o
// dejar de compartir al instante. El panel no observa nada por sí
// mismo: pregunta al service worker, que es quien posee la concesión.
(function () {
  "use strict";

  var CAP_NAMES = { route: "ruta", focus: "foco", control: "control" };

  // BEG-010 — líneas del catálogo WebMCP para el panel. Sin
  // superficie se declara la degradación a observación básica; los
  // efectos no declarados se muestran como desconocidos, jamás
  // como seguros.
  function webmcpLines(state) {
    var wm = state && state.webmcp;
    if (!state || !state.sharing || !wm || !wm.supported) {
      return ["WebMCP: sin superficie en esta página (observación básica)"];
    }
    if (!wm.enumerable) {
      return ["WebMCP: superficie " + wm.surface + ", herramientas no enumerables"];
    }
    var tools = Array.isArray(wm.tools) ? wm.tools : [];
    if (tools.length === 0) {
      return ["WebMCP: superficie " + wm.surface + ", sin herramientas registradas"];
    }
    var lines = ["WebMCP (" + tools.length + "):"];
    tools.slice(0, 8).forEach(function (t) {
      var kind = t.kind === "declarative" ? "declarativa" : "imperativa";
      var form = t.formLinked
        ? ", formulario " + (t.formId || t.formName || "(sin id)")
        : "";
      var fx = t.effectsStatus === "declared"
        ? "efectos: " + (t.effects || []).join(", ")
        : "efectos desconocidos";
      lines.push("· " + t.name + " (" + kind + form + ", " + fx + ")");
    });
    if (tools.length > 8) lines.push("· … y " + (tools.length - 8) + " más");
    return lines;
  }

  function hostCompatibilityWarning(state) {
    if (!state) return null;
    var compat = state.hostCompatibility;
    if (compat && typeof compat.warning === "string" && compat.warning.length > 0) {
      return compat.warning;
    }
    if (compat && (compat.status === "unknown" || compat.compatible === true)) {
      return null;
    }
    var expected = typeof state.expectedContractVersion === "number"
      ? state.expectedContractVersion : null;
    var actual = state.contractVersion;
    if (expected !== null && actual !== undefined) {
      if (actual === null && state.hostConnected) {
        return "Native host did not report contractVersion (expected v" + expected +
          "). Update the begira binary and re-run extension/install-host.sh.";
      }
      if (typeof actual === "number" && actual !== expected) {
        return "Native host contract v" + actual + " does not match extension contract v" +
          expected + ". Update begira or reload the matching extension and re-run extension/install-host.sh.";
      }
    }
    return null;
  }

  function formatHostVersion(state) {
    if (!state) return "";
    var compat = state.hostCompatibility || {};
    var hostVersion = state.hostVersion || compat.hostVersion || null;
    var contractVersion = state.contractVersion !== undefined
      ? state.contractVersion : compat.contractVersion;
    var parts = [];
    if (hostVersion) parts.push("v" + hostVersion);
    if (typeof contractVersion === "number") parts.push("contract v" + contractVersion);
    return parts.length > 0 ? " (" + parts.join(", ") + ")" : "";
  }

  function renderStateText(state) {
    state = state || {};
    var lines = [];
    lines.push("Estado: " + (state.sharing ? "Compartiendo" : "No compartiendo"));
    lines.push("Origen: " + (state.origin || "—"));
    if (state.sharing) {
      var docId = String(state.documentId || "");
      var shortDoc = docId.length > 8 ? docId.slice(0, 8) + "…" : docId;
      lines.push("Documento: " + (state.pathname || "—") + " (" + shortDoc + ")");
      var caps = (state.capabilities || []).map(function (c) {
        return CAP_NAMES[c] || c;
      });
      lines.push("Capacidades observadas: " + (caps.join(", ") || "—"));
      lines.push(
        "Cobertura: solo marco principal; " +
        (state.subFrameCount || 0) + " subframe(s) no observados"
      );
      webmcpLines(state).forEach(function (l) { lines.push(l); });
    } else {
      lines.push("Documento: —");
      lines.push("Capacidades observadas: —");
      lines.push("Cobertura: —");
    }
    lines.push(
      "Anfitrión: " + (state.hostConnected ? "conectado" : "no conectado") +
      formatHostVersion(state)
    );
    var warning = hostCompatibilityWarning(state);
    if (warning) lines.push("Version warning: " + warning);
    if (state.lastError) lines.push("Aviso: " + state.lastError);
    return lines.join("\n");
  }

  globalThis.__begiraPopup = {
    renderStateText: renderStateText,
    webmcpLines: webmcpLines,
    hostCompatibilityWarning: hostCompatibilityWarning,
  };

  if (
    typeof document !== "undefined" &&
    document.getElementById &&
    typeof chrome !== "undefined" &&
    chrome.runtime
  ) {
    var els = {
      estado: document.getElementById("estado"),
      origen: document.getElementById("origen"),
      documento: document.getElementById("documento"),
      capacidades: document.getElementById("capacidades"),
      cobertura: document.getElementById("cobertura"),
      webmcp: document.getElementById("webmcp"),
      anfitrion: document.getElementById("anfitrion"),
      hostWarning: document.getElementById("host-warning"),
      error: document.getElementById("error"),
      compartir: document.getElementById("btn-compartir"),
      parar: document.getElementById("btn-parar"),
    };

    function paint(state) {
      if (!els.estado) return;
      state = state || {};
      els.estado.textContent = state.sharing ? "Compartiendo" : "No compartiendo";
      els.origen.textContent = state.origin || "—";
      if (state.sharing) {
        var docId = String(state.documentId || "");
        var shortDoc = docId.length > 8 ? docId.slice(0, 8) + "…" : docId;
        els.documento.textContent = (state.pathname || "—") + " (" + shortDoc + ")";
        var caps = (state.capabilities || []).map(function (c) {
          return CAP_NAMES[c] || c;
        });
        els.capacidades.textContent = caps.join(", ") || "—";
        els.cobertura.textContent =
          "solo marco principal; " + (state.subFrameCount || 0) +
          " subframe(s) no observados";
        if (els.webmcp) els.webmcp.textContent = webmcpLines(state).join(" ");
      } else {
        els.documento.textContent = "—";
        els.capacidades.textContent = "—";
        els.cobertura.textContent = "—";
        if (els.webmcp) els.webmcp.textContent = "—";
      }
      els.anfitrion.textContent =
        (state.hostConnected ? "conectado" : "no conectado") + formatHostVersion(state);
      var warning = hostCompatibilityWarning(state);
      if (els.hostWarning) {
        els.hostWarning.textContent = warning ? "Version warning: " + warning : "";
        els.hostWarning.hidden = !warning;
      }
      if (els.error) els.error.textContent = state.lastError ? "Aviso: " + state.lastError : "";
      if (els.parar) els.parar.disabled = !state.sharing;
    }

    function refresh() {
      chrome.runtime.sendMessage({ type: "begira-get-state" }, function (state) {
        paint(state);
      });
    }

    if (els.compartir) {
      els.compartir.addEventListener("click", function () {
        chrome.runtime.sendMessage({ type: "begira-share" }, function (r) {
          if (r && r.state) paint(r.state);
          else refresh();
        });
      });
    }
    if (els.parar) {
      els.parar.addEventListener("click", function () {
        chrome.runtime.sendMessage({ type: "begira-stop" }, function (r) {
          if (r && r.state) paint(r.state);
          else refresh();
        });
      });
    }
    refresh();
  }
})();
