// BEG-007 — Panel (AC#1): muestra origen, documento y capacidades
// observadas, y permite compartir esta pestaña (gesto explícito) o
// dejar de compartir al instante. El panel no observa nada por sí
// mismo: pregunta al service worker, que es quien posee la concesión.
(function () {
  "use strict";

  var CAP_NAMES = { route: "ruta", focus: "foco", control: "control" };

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
    } else {
      lines.push("Documento: —");
      lines.push("Capacidades observadas: —");
      lines.push("Cobertura: —");
    }
    lines.push("Anfitrión: " + (state.hostConnected ? "conectado" : "no conectado"));
    if (state.lastError) lines.push("Aviso: " + state.lastError);
    return lines.join("\n");
  }

  globalThis.__begiraPopup = { renderStateText: renderStateText };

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
      anfitrion: document.getElementById("anfitrion"),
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
      } else {
        els.documento.textContent = "—";
        els.capacidades.textContent = "—";
        els.cobertura.textContent = "—";
      }
      els.anfitrion.textContent = state.hostConnected ? "conectado" : "no conectado";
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
