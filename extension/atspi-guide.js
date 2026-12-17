// BEG-014 — Guía por teclado del panel: pausa, consulta y
// anuncios sin repetición, sin robar el foco de la tarea.
//
// Biblioteca SOLO para el arnés de pruebas y el panel de ensayo
// (extension/tests/atspi-guide.test.mjs): no forma parte de la
// extensión en producción. manifest.json no la declara,
// background.js no la inyecta y content.js no la carga. La pestaña
// cotidiana sigue sin permiso `debugger` ni `host_permissions`
// (límite de BEG-007 intacto).
//
// Qué hace, con el mismo vocabulario que BEG-009:
// - Anunciar sin mover el foco: este código jamás llama a focus()
//   ni toca document.activeElement. Los textos salen por un
//   `onAnnounce` (en el panel real, una región aria-live); la
//   selección anunciada no es el foco (patrón aria-activedescendant
//   de BEG-009 llevado a la guía).
// - Pausa por teclado (`p`): detiene los anuncios automáticos;
//   se cuentan en `suppressedPaused`, nunca en silencio.
// - Consulta por teclado (`?`/`h`): responde lo actual aunque
//   esté en pausa o repetido, porque lo pide la persona.
// - Sin repetición: un anuncio idéntico consecutivo (ya limpio de
//   controles y espacios) se anuncia una sola vez; la ráfaga
//   cuenta en `suppressedDuplicates`.
// - Sin datos inventados: texto vacío no se anuncia jamás.
//
// Espejo puro en Rust: src/atspi.rs (Announcer/guide_key). Nada
// aquí afirma locución: sin lector de pantalla real en el arnés,
// «anunciado» significa «entregado a onAnnounce», no «oído». La
// pasada humana con Orca en Wayland es garantía pendiente (BEG-014).
(function () {
  "use strict";

  function cleanText(raw) {
    return String(raw == null ? "" : raw)
      .replace(/[\u0000-\u001f\u007f]/g, " ")
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, 240);
  }

  // Teclas de la guía: `p` alterna la pausa, `?`/`h` consulta.
  // Cualquier otra tecla no es de la guía (None): la flecha, por
  // ejemplo, sigue siendo del panel de BEG-009, no de esta guía.
  function handleGuideKey(key) {
    switch (String(key || "")) {
      case "p":
      case "P":
        return { action: "toggle-pause" };
      case "?":
      case "h":
        return { action: "query" };
      default:
        return { action: "none" };
    }
  }

  // Anunciador: recibe textos y decide si salen. No conoce el
  // DOM de la tarea: no puede mover su foco por construcción.
  function createAnnouncer(onAnnounce) {
    var deliver = typeof onAnnounce === "function" ? onAnnounce : function () {};
    var paused = false;
    var lastAnnounced = null;
    var suppressedDuplicates = 0;
    var suppressedPaused = 0;

    function announce(raw) {
      var text = cleanText(raw);
      if (!text) return { announced: false, reason: "empty" };
      if (paused) {
        suppressedPaused += 1;
        return { announced: false, reason: "paused" };
      }
      if (text === lastAnnounced) {
        suppressedDuplicates += 1;
        return { announced: false, reason: "duplicate" };
      }
      lastAnnounced = text;
      deliver(text);
      return { announced: true, reason: "ok", text: text };
    }

    // Consulta: la persona pide lo actual; responde aunque esté
    // en pausa o repetido y lo deja como último anunciado para
    // que el automático no lo repita después.
    function query(raw) {
      var text = cleanText(raw);
      if (!text) return { announced: false, reason: "empty" };
      lastAnnounced = text;
      deliver(text);
      return { announced: true, reason: "query", text: text };
    }

    function togglePause() {
      paused = !paused;
      return paused;
    }

    // Aplica una tecla de la guía sobre un texto actual dado por
    // el llamador (p. ej. el estado del paso observado). Devuelve
    // el veredicto; jamás toca focos: solo anuncia o no anuncia.
    function handleKey(key, currentText) {
      var intent = handleGuideKey(key);
      if (intent.action === "toggle-pause") {
        var now = togglePause();
        // El acuse de la propia tecla se entrega como consulta:
        // lo pide la persona, no es un anuncio automático.
        return {
          action: "toggle-pause",
          paused: now,
          verdict: query(now ? "Guía en pausa" : "Guía reanudada"),
        };
      }
      if (intent.action === "query") {
        return { action: "query", verdict: query(currentText) };
      }
      return { action: "none", verdict: { announced: false, reason: "not-guide-key" } };
    }

    return {
      announce: announce,
      query: query,
      togglePause: togglePause,
      handleKey: handleKey,
      isPaused: function () { return paused; },
      stats: function () {
        return {
          suppressedDuplicates: suppressedDuplicates,
          suppressedPaused: suppressedPaused,
          lastAnnounced: lastAnnounced,
        };
      },
    };
  }

  globalThis.__begiraAtspiGuideFactory = {
    cleanText: cleanText,
    handleGuideKey: handleGuideKey,
    createAnnouncer: createAnnouncer,
  };
})();
