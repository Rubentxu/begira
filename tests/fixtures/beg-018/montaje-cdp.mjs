// Montaje QA de BEG-018: comparación autoguardado normal vs
// interrumpido contra la página REAL de NextDraw (embed.html),
// conducida por CDP a nivel de página. Instrumentación del
// montaje, no del observador de producción:
//
// - La página embebible registra el canal natural real:
//   `options.onChange` acumula en `window.__events` solo tras
//   escribir (`client/autosave.mjs`, rama `outcome.written`).
// - El montaje envuelve `window.__app.whenIdle`, `destroy` y los
//   métodos de exportación de la sesión con contadores. El
//   observador de Begira jamás los llama: si un contador se mueve,
//   la prueba está contaminada y el montaje lo dice.
// - El observador solo LEE: `session.documentRevision()` en
//   caliente y `window.__events`. Nunca llama a `whenIdle()` —
//   en esta versión llama al guardado (`request`+`flush`) y
//   falsearía la prueba — ni exporta, ni guarda «para verificar».
// - Caso interrumpido: el montaje (no el observador) sabotea
//   `Storage.setItem` solo para la clave del documento, así la
//   escritura natural falla y el recibo nunca llega. La edición
//   sí entra en el kernel y se pinta; lo que falta es la
//   conservación. Sin recibo, el resultado debe quedar sin
//   confirmar aunque la espera se agote.
// - BEG-044 (revisión del productor): el montaje NUNCA sella un
//   recibo con la revisión que la pantalla muestra al observar
//   después —ese era el defecto: acreditaba como guardada una
//   revisión posterior a la confirmada—. Envuelve
//   `window.__events.push` (el `onChange` de la página embebible)
//   y, dentro de esa misma llamada síncrona tras escribir,
//   conserva `session.documentRevision()` como revisión del
//   productor del recibo (`producer_revision`). Caso
//   segunda-interrumpida: una primera edición se confirma, el
//   montaje interrumpe la escritura de la segunda y la pantalla
//   queda por delante del recibo; el veredicto debe confirmar
//   solo la primera y declarar la segunda pendiente.
// - BEG-090 (revisión de origen de cada aviso): la captura de
//   arriba leía la sesión en vivo dentro del `push`, sin atarla a
//   la escritura que produjo el aviso — si esa lectura lanzaba,
//   el aviso se perdía entero; si dos ediciones compartían el
//   wake-up idle, el aviso único se atribuía a la última; si la
//   sesión había cambiado, el aviso ajeno se sellaba con el
//   documento activo y lo validaba—. Ahora la captura conserva
//   lo leído en el momento del cambio (revisión en vivo de la
//   sesión instrumentada solo si lo almacenado por esa escritura
//   es el documento avisado y la sesión no cambió), jamás impide
//   el aviso natural, y el empaquetado declara incierto (sin
//   sello) lo no atribuible: salto >1 de revisión del productor
//   entre avisos = ediciones coalescidas sin aviso propio. Los
//   casos nuevos ejercen doble edición confirmada, doble
//   coalescida (el montaje retrasa el wake-up idle, como sabotea
//   el almacén en el caso interrumpido), aviso sin revisión
//   disponible (sabotea la lectura) y aviso tras cambiar la
//   sesión (ajeno), siempre etiquetados en la corrida.
//
// Salida: siete transcripciones JSON {expected, receipts} listas
// para `begira nextdraw watch --file`, más el resumen de
// contadores por consola. Entorno:
//   NEXTDRAW_ROOT  raíz de NextDraw servida (defecto: hermana
//                  del checkout principal de Begira)
//   BEG018_OUT     carpeta de salida (defecto: /tmp/beg018-out)
//   CHROMIUM       binario directo (defecto: flatpak google-chrome)
//
// Sin dependencias: node:http sirve la raíz y el WebSocket
// global de node habla CDP. Perfil QA aislado en /tmp y puerto
// CDP libre distinto de 9222.

import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer as netServer } from "node:net";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const nextdrawRoot =
    process.env.NEXTDRAW_ROOT ??
    resolve(here, "../../../../../../NextDraw");
const outDir = process.env.BEG018_OUT ?? "/tmp/beg018-out";

if (!existsSync(join(nextdrawRoot, "embed.html"))) {
    console.error(`montaje: no encuentro embed.html en ${nextdrawRoot} (NEXTDRAW_ROOT)`);
    process.exit(3);
}
mkdirSync(outDir, { recursive: true });

const MIME = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".mjs": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".json": "application/json",
    ".wasm": "application/wasm",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".ico": "image/x-icon",
    ".woff2": "font/woff2",
    ".txt": "text/plain; charset=utf-8",
};

function serve(root) {
    return new Promise((resolvePromise) => {
        const server = createServer((req, res) => {
            const url = new URL(req.url ?? "/", "http://127.0.0.1");
            const rel = url.pathname === "/" ? "/embed.html" : url.pathname;
            const path = join(root, rel);
            if (!path.startsWith(root) || !existsSync(path)) {
                res.writeHead(404).end("no");
                return;
            }
            res.writeHead(200, { "content-type": MIME[extname(path)] ?? "application/octet-stream" });
            res.end(readFileSync(path));
        });
        server.listen(0, "127.0.0.1", () =>
            resolvePromise({ server, origin: `http://127.0.0.1:${server.address().port}` }),
        );
    });
}

function freePort() {
    return new Promise((resolvePromise) => {
        const s = netServer();
        s.listen(0, "127.0.0.1", () => {
            const { port } = s.address();
            s.close(() => resolvePromise(port));
        });
    });
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Cliente CDP mínimo sobre el WebSocket global de node.
class Cdp {
    constructor(ws) {
        this.ws = ws;
        this.nextId = 1;
        this.pending = new Map();
        this.eventWaiters = [];
        ws.addEventListener("message", (event) => {
            const msg = JSON.parse(String(event.data));
            if (msg.method && this.eventWaiters.length > 0) {
                const ready = this.eventWaiters.filter((w) => w.method === msg.method);
                this.eventWaiters = this.eventWaiters.filter((w) => w.method !== msg.method);
                for (const w of ready) w.resolvePromise(msg.params);
            }
            if (msg.id && this.pending.has(msg.id)) {
                const { resolvePromise, reject } = this.pending.get(msg.id);
                this.pending.delete(msg.id);
                if (msg.error) reject(new Error(JSON.stringify(msg.error)));
                else resolvePromise(msg.result);
            }
        });
    }
    send(method, params = {}) {
        const id = this.nextId++;
        return new Promise((resolvePromise, reject) => {
            this.pending.set(id, { resolvePromise, reject });
            this.ws.send(JSON.stringify({ id, method, params }));
        });
    }
    async evaluate(expression) {
        const r = await this.send("Runtime.evaluate", {
            expression,
            returnByValue: true,
            awaitPromise: true,
        });
        if (r.exceptionDetails) {
            throw new Error(`evaluate: ${JSON.stringify(r.exceptionDetails).slice(0, 400)}`);
        }
        return r.result?.value;
    }
    nextEvent(method, timeoutMs = 30_000) {
        return Promise.race([
            new Promise((resolvePromise) => this.eventWaiters.push({ method, resolvePromise })),
            sleep(timeoutMs).then(() => { throw new Error(`montaje: evento CDP ${method} no llegó`); }),
        ]);
    }
    close() {
        try { this.ws.close(); } catch { /* ya cerrada */ }
    }
}

async function openPage(cdpPort) {
    // Espera a que el navegador anuncie un objetivo de página.
    const deadline = Date.now() + 30_000;
    let wsUrl = null;
    while (Date.now() < deadline && !wsUrl) {
        try {
            const list = await (await fetch(`http://127.0.0.1:${cdpPort}/json/list`)).json();
            const page = list.find((t) => t.type === "page");
            wsUrl = page?.webSocketDebuggerUrl ?? null;
        } catch { /* aún no escucha */ }
        if (!wsUrl) await sleep(250);
    }
    if (!wsUrl) throw new Error("montaje: Chrome no anunció objetivo CDP");
    const ws = new WebSocket(wsUrl);
    await new Promise((resolvePromise, reject) => {
        ws.addEventListener("open", resolvePromise, { once: true });
        ws.addEventListener("error", reject, { once: true });
    });
    const cdp = new Cdp(ws);
    await cdp.send("Runtime.enable");
    await cdp.send("Page.enable");
    return cdp;
}

async function waitFor(cdp, expression, timeoutMs, label) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        const value = await cdp.evaluate(expression);
        if (value) return value;
        await sleep(200);
    }
    throw new Error(`montaje: tiempo agotado esperando ${label}`);
}

const STAMP_BASE = { instance: "beg018-qa", document: "nextdraw-embed", source: "onChange-embed" };

// Montar (o recargar limpio) e instrumentar. La captura BEG-044/
// BEG-090 envuelve `__events.push` —el `onChange` de la página— y
// conserva la revisión del productor DENTRO de esa llamada, tras
// escribir; jamás la que la pantalla muestre al observar después.
async function mountAndInstrument(cdp, origin) {
    // Esperar la carga del documento NUEVO antes de tocar nada:
    // sin esto, las sondas ven el documento anterior y el gesto
    // se pierde en él (verificado en la sonda de desarrollo).
    const loaded = cdp.nextEvent("Page.loadEventFired");
    await cdp.send("Page.navigate", { url: `${origin}/embed.html` });
    await loaded;
    await waitFor(cdp, `Boolean(window.__app && window.__events)`, 30_000, "el editor montado con __events");
    // Instrumentación del montaje: contadores sobre las funciones
    // vigiladas. El observador no las llama; si se mueven, la
    // prueba está contaminada.
    const instrumented = await cdp.evaluate(`(() => {
        window.__beg018 = { whenIdle: 0, destroy: 0, exportSvg: 0, exportPng: 0 };
        window.__beg090 = [];
        const app = window.__app;
        const session = app.session();
        const wrap = (obj, name) => {
            const orig = obj[name];
            if (typeof orig !== "function") return "absent";
            try {
                obj[name] = (...args) => { window.__beg018[name] += 1; return orig.apply(obj, args); };
                return "wrapped";
            } catch { return "unwrappable"; }
        };
        window.__beg090Session = session;
        let capture = "absent";
        try {
            const origPush = window.__events.push.bind(window.__events);
            // BEG-090: la captura jamás puede impedir el aviso natural.
            // La revisión del productor solo se acredita si lo leído en
            // este instante síncrono pertenece a ESTA escritura: misma
            // sesión instrumentada y lo almacenado por la escritura
            // igual al documento avisado. Toda duda deja el sello en
            // null (aviso conservado sin sello), nunca la vigente.
            window.__events.push = (doc) => {
                let liveRevision = null;
                let sessionChanged = true;
                try {
                    sessionChanged = window.__app.session() !== session;
                } catch { sessionChanged = true; }
                // Marca de la lectura de ESTA captura: el caso
                // sinRevision sabotea solo esa llamada (el productor
                // usa la misma lectura para guardar; fuera de aquí
                // delega en el prototipo).
                window.__beg090InCapture = true;
                try {
                    const live = session.documentRevision();
                    if (typeof live === "string" && /^\\d+$/.test(live) && live.length <= 20) liveRevision = live;
                    else if (typeof live === "number" && Number.isInteger(live) && live >= 0) liveRevision = String(live);
                } catch { liveRevision = null; }
                window.__beg090InCapture = false;
                let linked = false;
                try {
                    const stored = window.localStorage.getItem("nextdraw.document.v1");
                    linked = stored !== null && doc != null
                        && JSON.stringify(JSON.parse(stored)) === JSON.stringify(doc);
                } catch { linked = false; }
                try {
                    window.__beg090.push({
                        producerRevision: (!sessionChanged && linked && liveRevision !== null) ? liveRevision : null,
                        liveRevision,
                        sessionChanged,
                        linked,
                        elements: doc?.elements?.length ?? -1,
                    });
                } catch { /* sin captura, pero el aviso sigue su curso */ }
                return origPush(doc);
            };
            capture = "wrapped";
        } catch { capture = "unwrappable"; }
        const zoomEls = [...document.querySelectorAll("*")].filter((e) => /^\\d+%$/.test(e.textContent ?? ""));
        return JSON.stringify({
            whenIdle: wrap(app, "whenIdle"),
            destroy: wrap(app, "destroy"),
            exportSvg: wrap(session, "exportSvg"),
            exportPng: wrap(session, "exportPng"),
            capture,
            revision: session.documentRevision(),
            zoom: (zoomEls[0]?.textContent ?? "100%").trim(),
            canvasRect: (() => {
                const r = (document.getElementById("canvas") ?? document.getElementById("paper"))?.getBoundingClientRect();
                return r ? { x: r.x, y: r.y, width: r.width, height: r.height } : null;
            })(),
        });
    })()`);
    const mounted = JSON.parse(instrumented);
    if (!mounted.canvasRect) throw new Error("montaje: sin canvas para dibujar");
    return mounted;
}

// Interrumpir la escritura en el único sitio donde el montaje
// puede: el almacén, solo para la clave del documento.
async function sabotageStorage(cdp) {
    await cdp.evaluate(`(() => {
        const orig = Storage.prototype.setItem;
        Storage.prototype.setItem = function (key, value) {
            if (key === "nextdraw.document.v1") {
                const err = new Error("montaje BEG-018: escritura interrumpida a propósito");
                err.name = "QuotaExceededError";
                throw err;
            }
            return orig.call(this, key, value);
        };
        return true;
    })()`);
}

// Dibujar como una persona: un clic en el lienzo le da el foco
// (la tecla de herramienta se escucha con el lienzo enfocado),
// tecla R (rectángulo) y arrastre.
async function drawRectangle(cdp, canvasRect, from, to, options = {}) {
    await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", ...from, button: "left", clickCount: 1 });
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...from, button: "left", clickCount: 1 });
    await sleep(300);
    // Sonda de foco salvo en los casos BEG-090 con la lectura de
    // revisión saboteada o la sesión sustituida, donde leerla
    // lanzaría o mentiría; el gesto no la necesita.
    if (options.probeRevision !== false) {
        await cdp.evaluate(`window.__app.session().documentRevision()`);
    }
    await cdp.send("Input.dispatchKeyEvent", {
        type: "keyDown", key: "r", code: "KeyR", windowsVirtualKeyCode: 82, text: "r",
    });
    await cdp.send("Input.dispatchKeyEvent", {
        type: "keyUp", key: "r", code: "KeyR", windowsVirtualKeyCode: 82,
    });
    await sleep(200);
    if (process.env.BEG018_DEBUG) {
        console.error(`montaje[debug]: tras tecla r: ${await cdp.evaluate(`JSON.stringify({
            rectPressed: [...document.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? "").startsWith("Rectángulo"))?.getAttribute("aria-pressed") ?? null,
            active: document.activeElement?.tagName ?? null,
        })`)}`);
    }
    await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", ...from, button: "left", clickCount: 1 });
    for (let i = 1; i <= 4; i += 1) {
        await cdp.send("Input.dispatchMouseEvent", {
            type: "mouseMoved",
            x: from.x + ((to.x - from.x) * i) / 4,
            y: from.y + ((to.y - from.y) * i) / 4,
            button: "left",
        });
        await sleep(60);
    }
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...to, button: "left", clickCount: 1 });
    await sleep(400);
}

async function readCaptures(cdp) {
    return JSON.parse(await cdp.evaluate(`JSON.stringify(window.__beg090 ?? [])`));
}

async function waitCaptures(cdp, count, timeoutMs) {
    const started = Date.now();
    let captures = [];
    while (Date.now() - started < timeoutMs) {
        captures = await readCaptures(cdp);
        if (captures.length >= count) break;
        await sleep(200);
    }
    return captures;
}

// Revisión de pantalla de la sesión instrumentada (para el sello
// esperado, nunca para acreditar un aviso: eso solo sale de la
// captura del momento del cambio).
async function readScreenRevision(cdp) {
    return cdp.evaluate(`(() => { try { return window.__beg090Session.documentRevision(); } catch { return null; } })()`);
}

const FOREIGN_DOCUMENT = "documento-no-instrumentado";
const DIGITS = /^\d+$/;

// Recibos desde las capturas del productor: la revisión del sello
// y `producer_revision` son la capturada al confirmarse, nunca la
// de pantalla al empaquetar. BEG-090: lo no atribuible queda sin
// sello (`producer_revision: null`), jamás inventado — captura
// sin enlace a la escritura, sesión cambiada (documento ajeno,
// separado del activo) o salto >1 desde la última revisión del
// productor aceptada (baseline: la del montaje al instrumentar;
// ediciones coalescidas sin aviso propio = origen incierto).
function receiptsFromCaptures(captures, zoom, baselineRevision) {
    let prev = typeof baselineRevision === "string" && DIGITS.test(baselineRevision) ? baselineRevision : null;
    return captures.map((c) => {
        let producer = typeof c.producerRevision === "string" && DIGITS.test(c.producerRevision) ? c.producerRevision : null;
        if (producer !== null && prev !== null && Number(producer) - Number(prev) > 1) {
            producer = null;
        } else if (producer !== null && (prev === null || Number(producer) > Number(prev))) {
            prev = producer;
        }
        return {
            kind: "saved",
            provenance: "autorizada",
            producer_revision: producer,
            stamp: {
                ...STAMP_BASE,
                document: c.sessionChanged ? FOREIGN_DOCUMENT : STAMP_BASE.document,
                revision: producer ?? (typeof c.liveRevision === "string" ? c.liveRevision : undefined),
                view: zoom,
            },
        };
    });
}

// Un caso: montar (o recargar limpio), instrumentar, dibujar un
// rectángulo como lo haría una persona y escuchar en pasivo el
// recibo natural. `sabotage`=true interrumpe la escritura en el
// único sitio donde el montaje puede: el almacén, antes de dibujar.
async function runCase(cdp, origin, { sabotage, waitMs }) {
    const mounted = await mountAndInstrument(cdp, origin);
    if (sabotage) await sabotageStorage(cdp);
    const { x, y } = mounted.canvasRect;
    const from = { x: x + 200, y: y + 200 };
    const to = { x: x + 380, y: y + 320 };
    await drawRectangle(cdp, mounted.canvasRect, from, to);
    const justAfter = await cdp.evaluate(`JSON.stringify({
        revision: window.__app.session().documentRevision(),
        elements: (() => { try { return JSON.parse(window.__app.session().toJson()).elements?.length ?? -1; } catch { return -2; } })(),
        events: window.__events.length,
    })`);
    if (process.env.BEG018_DEBUG) console.error(`montaje[debug]: tras soltar: ${justAfter} from=${JSON.stringify(from)} to=${JSON.stringify(to)} rect=${JSON.stringify(mounted.canvasRect)}`);
    // Escucha pasiva: solo lecturas (revisión del kernel en pantalla
    // y capturas ya hechas en el `onChange`). Cuando la revisión
    // se mueve, la edición está en el documento; el recibo, si el
    // guardado aterrizó solo, ya quedó capturado sin que nadie lo
    // pida. BEG-044: el recibo se construye desde la captura del
    // productor, nunca desde la revisión de pantalla al observar.
    const started = Date.now();
    let revAfter = null;
    let captures = [];
    while (Date.now() - started < waitMs) {
        const probe = JSON.parse(await cdp.evaluate(`JSON.stringify({
            revision: window.__app.session().documentRevision(),
            captures: window.__beg044?.length ?? 0,
            stored: (() => { try { return window.localStorage.getItem("nextdraw.document.v1") !== null; } catch { return false; } })(),
        })`));
        if (revAfter === null && probe.revision !== mounted.revision) revAfter = probe.revision;
        captures = await readCaptures(cdp);
        if (revAfter !== null && captures.length > 0) break;
        await sleep(200);
    }
    const receipts = receiptsFromCaptures(captures, mounted.zoom, mounted.revision);
    const counters = JSON.parse(await cdp.evaluate(`JSON.stringify(window.__beg018)`));
    const stored = await cdp.evaluate(
        `(() => { try { return window.localStorage.getItem("nextdraw.document.v1") !== null; } catch { return false; } })()`,
    );
    const expected = {
        ...STAMP_BASE,
        revision: revAfter ?? mounted.revision,
        view: mounted.zoom,
    };
    return {
        expected,
        receipts,
        counters,
        wrapped: {
            whenIdle: mounted.whenIdle,
            destroy: mounted.destroy,
            exportSvg: mounted.exportSvg,
            exportPng: mounted.exportPng,
            capture: mounted.capture,
        },
        revisionBefore: mounted.revision,
        revisionAfter: revAfter,
        producerRevisions: captures.map((c) => c.producerRevision),
        captures,
        eventsSeen: captures.length,
        storedPresent: stored,
        waitedMs: Date.now() - started,
    };
}

// BEG-044, escenario del DoD: dos ediciones consecutivas; la
// primera se confirma (recibo del productor) y la segunda queda
// interrumpida por el montaje antes de dibujarla. La pantalla
// termina por delante del recibo: el veredicto debe confirmar
// solo la revisión del productor y declarar pendiente la de
// pantalla. El observador sigue sin pedir ningún guardado.
async function runSecondInterrupted(cdp, origin, waitMs) {
    const mounted = await mountAndInstrument(cdp, origin);
    const { x, y } = mounted.canvasRect;
    await drawRectangle(cdp, mounted.canvasRect, { x: x + 200, y: y + 200 }, { x: x + 380, y: y + 320 });
    // Primera edición confirmada: esperar su captura del productor.
    let captures = [];
    const firstStarted = Date.now();
    while (Date.now() - firstStarted < 15_000) {
        captures = await readCaptures(cdp);
        if (captures.length > 0) break;
        await sleep(200);
    }
    const screenAfterFirst = await cdp.evaluate(`window.__app.session().documentRevision()`);
    await sabotageStorage(cdp);
    await drawRectangle(cdp, mounted.canvasRect, { x: x + 420, y: y + 420 }, { x: x + 560, y: y + 540 });
    await sleep(400);
    // Escucha pasiva de la segunda: la pantalla se mueve pero no
    // llega captura nueva; se espera el plazo completo con margen
    // sobre el timeout idle para que la ausencia sea el resultado.
    const started = Date.now();
    let screenRevision = screenAfterFirst;
    while (Date.now() - started < waitMs) {
        screenRevision = await cdp.evaluate(`window.__app.session().documentRevision()`);
        captures = await readCaptures(cdp);
        await sleep(200);
    }
    const counters = JSON.parse(await cdp.evaluate(`JSON.stringify(window.__beg018)`));
    const stored = await cdp.evaluate(
        `(() => { try { return window.localStorage.getItem("nextdraw.document.v1") !== null; } catch { return false; } })()`,
    );
    return {
        expected: { ...STAMP_BASE, revision: screenRevision, view: mounted.zoom },
        receipts: receiptsFromCaptures(captures, mounted.zoom, mounted.revision),
        counters,
        wrapped: {
            whenIdle: mounted.whenIdle,
            destroy: mounted.destroy,
            exportSvg: mounted.exportSvg,
            exportPng: mounted.exportPng,
            capture: mounted.capture,
        },
        revisionBefore: mounted.revision,
        revisionAfterFirst: captures[0]?.producerRevision ?? null,
        screenAfterFirst,
        revisionAfter: screenRevision,
        producerRevisions: captures.map((c) => c.producerRevision),
        captures,
        eventsSeen: captures.length,
        storedPresent: stored,
        waitedMs: Date.now() - started,
    };
}

async function caseTail(cdp, mounted, captures, screenRevision, extra = {}) {
    const counters = JSON.parse(await cdp.evaluate(`JSON.stringify(window.__beg018)`));
    const stored = await cdp.evaluate(
        `(() => { try { return window.localStorage.getItem("nextdraw.document.v1") !== null; } catch { return false; } })()`,
    );
    const pageEvents = await cdp.evaluate(`window.__events.length`);
    return {
        expected: { ...STAMP_BASE, revision: screenRevision ?? mounted.revision, view: mounted.zoom },
        receipts: receiptsFromCaptures(captures, mounted.zoom, mounted.revision),
        counters,
        wrapped: {
            whenIdle: mounted.whenIdle,
            destroy: mounted.destroy,
            exportSvg: mounted.exportSvg,
            exportPng: mounted.exportPng,
            capture: mounted.capture,
        },
        revisionBefore: mounted.revision,
        revisionAfter: screenRevision,
        producerRevisions: captures.map((c) => c.producerRevision),
        captures,
        eventsSeen: captures.length,
        pageEvents,
        storedPresent: stored,
        ...extra,
    };
}

// BEG-090, doble edición confirmada: dos ediciones con su aviso
// cada una. El primer aviso atribuye a la primera edición y el
// segundo a la de pantalla; ninguno se acredita con la revisión
// vigente al recogerlos tarde.
async function runDoubleConfirmed(cdp, origin, waitMs) {
    const mounted = await mountAndInstrument(cdp, origin);
    const { x, y } = mounted.canvasRect;
    await drawRectangle(cdp, mounted.canvasRect, { x: x + 200, y: y + 200 }, { x: x + 380, y: y + 320 });
    await waitCaptures(cdp, 1, 15_000);
    await drawRectangle(cdp, mounted.canvasRect, { x: x + 420, y: y + 420 }, { x: x + 560, y: y + 540 });
    const started = Date.now();
    let captures = [];
    while (Date.now() - started < waitMs) {
        captures = await readCaptures(cdp);
        if (captures.length >= 2) break;
        await sleep(200);
    }
    const screenRevision = await readScreenRevision(cdp);
    return caseTail(cdp, mounted, captures, screenRevision, { waitedMs: Date.now() - started });
}

// Retrasar el wake-up idle (instrumentación del montaje, como el
// sabotaje del almacén): dos ediciones comparten una sola escritura
// y un solo aviso. Ese aviso no puede atribuirse edición a edición:
// queda sin sello (incierto), nunca acreditado a la última.
async function delayIdleWakeup(cdp, delayMs) {
    await cdp.evaluate(`(() => {
        window.requestIdleCallback = (cb) => setTimeout(() => cb({ didTimeout: true, timeRemaining: () => 0 }), ${delayMs});
        return true;
    })()`);
}

async function runDoubleCoalesced(cdp, origin, waitMs) {
    const mounted = await mountAndInstrument(cdp, origin);
    await delayIdleWakeup(cdp, 6_000);
    const { x, y } = mounted.canvasRect;
    await drawRectangle(cdp, mounted.canvasRect, { x: x + 200, y: y + 200 }, { x: x + 380, y: y + 320 });
    await drawRectangle(cdp, mounted.canvasRect, { x: x + 420, y: y + 420 }, { x: x + 560, y: y + 540 });
    const started = Date.now();
    let captures = [];
    let screenRevision = null;
    while (Date.now() - started < waitMs) {
        captures = await readCaptures(cdp);
        screenRevision = await readScreenRevision(cdp);
        if (captures.length > 0 && screenRevision !== null && DIGITS.test(screenRevision) && DIGITS.test(mounted.revision)
            && Number(screenRevision) > Number(mounted.revision)) break;
        await sleep(200);
    }
    return caseTail(cdp, mounted, captures, screenRevision, { waitedMs: Date.now() - started });
}

// Sabotear la lectura de la revisión del productor SOLO en la
// llamada de la captura (el productor usa la misma lectura para
// decidir el guardado; sabotearla entera rompería la escritura,
// no la captura): el aviso natural debe conservarse igualmente,
// sin sello. La revisión de pantalla para el sello esperado se
// lee por el prototipo (solo para el esperado; el recibo jamás
// se deriva de ahí).
async function sabotageRevisionRead(cdp) {
    return cdp.evaluate(`(() => {
        try {
            const s = window.__beg090Session;
            const proto = Object.getPrototypeOf(s);
            s.documentRevision = function (...args) {
                if (window.__beg090InCapture) {
                    throw new Error("montaje BEG-090: revisión del productor no disponible");
                }
                return proto.documentRevision.apply(s, args);
            };
            return s.documentRevision !== proto.documentRevision;
        } catch { return false; }
    })()`);
}

async function bypassScreenRevision(cdp) {
    return cdp.evaluate(`(() => {
        try {
            const s = window.__beg090Session;
            return Object.getPrototypeOf(s).documentRevision.call(s);
        } catch { return null; }
    })()`);
}

async function runNoRevision(cdp, origin, waitMs) {
    const mounted = await mountAndInstrument(cdp, origin);
    const armed = await sabotageRevisionRead(cdp);
    const { x, y } = mounted.canvasRect;
    await drawRectangle(cdp, mounted.canvasRect, { x: x + 200, y: y + 200 }, { x: x + 380, y: y + 320 }, { probeRevision: false });
    const started = Date.now();
    let captures = [];
    while (Date.now() - started < waitMs) {
        captures = await readCaptures(cdp);
        if (captures.length > 0) break;
        await sleep(200);
    }
    const screenRevision = await bypassScreenRevision(cdp);
    return caseTail(cdp, mounted, captures, screenRevision, { waitedMs: Date.now() - started, revisionSabotageArmed: armed });
}

// Aviso ajeno tras el primero: el montaje sustituye la identidad de
// sesión que ve la captura (la página real de un solo documento no
// produce avisos de otro documento por sí sola). El segundo aviso
// llega con la pantalla ya en la revisión esperada pero de otra
// sesión: separado, sin sello del activo, y no lo valida.
async function swapSessionIdentity(cdp) {
    return cdp.evaluate(`(() => {
        try {
            window.__app.session = () => ({ documentRevision: () => "2" });
            return window.__app.session() !== window.__beg090Session;
        } catch { return false; }
    })()`);
}

async function runForeignAfterFirst(cdp, origin, waitMs) {
    const mounted = await mountAndInstrument(cdp, origin);
    const { x, y } = mounted.canvasRect;
    await drawRectangle(cdp, mounted.canvasRect, { x: x + 200, y: y + 200 }, { x: x + 380, y: y + 320 });
    await waitCaptures(cdp, 1, 15_000);
    const swapped = await swapSessionIdentity(cdp);
    await drawRectangle(cdp, mounted.canvasRect, { x: x + 420, y: y + 420 }, { x: x + 560, y: y + 540 }, { probeRevision: false });
    const started = Date.now();
    let captures = [];
    while (Date.now() - started < waitMs) {
        captures = await readCaptures(cdp);
        if (captures.length >= 2) break;
        await sleep(200);
    }
    const screenRevision = await readScreenRevision(cdp);
    return caseTail(cdp, mounted, captures, screenRevision, { waitedMs: Date.now() - started, sessionSwapped: swapped });
}

async function main() {
    const { server, origin } = await serve(nextdrawRoot);
    const cdpPort = await freePort();
    const profile = `/tmp/beg018-profile-${process.pid}`;
    const chromeArgs = [
        "--headless=new",
        "--disable-gpu",
        "--no-sandbox",
        "--disable-dev-shm-usage",
        `--remote-debugging-port=${cdpPort}`,
        `--user-data-dir=${profile}`,
        "--window-size=1280,900",
        `${origin}/embed.html`,
    ];
    const [cmd, preArgs] = process.env.CHROMIUM
        ? [process.env.CHROMIUM, []]
        : ["flatpak", ["run", "--command=chrome", "com.google.Chrome"]];
    const chrome = spawn(cmd, [...preArgs, ...chromeArgs], { stdio: ["ignore", "pipe", "pipe"] });
    let chromeLog = "";
    chrome.stderr.on("data", (d) => { chromeLog += String(d); });
    const cleanup = () => {
        try { chrome.kill("SIGTERM"); } catch { /* ya fuera */ }
        try { server.close(); } catch { /* ya fuera */ }
        rmSync(profile, { recursive: true, force: true });
    };
    try {
        const cdp = await openPage(cdpPort);
        await cdp.send("Storage.enable").catch(() => undefined);
        const cases = {};
        // Normal: el autoguardado aterriza solo en el momento idle
        // del navegador; el recibo llega sin que nadie lo pida.
        await cdp.send("Storage.clearDataForOrigin", { origin, storageTypes: "all" }).catch(() => undefined);
        cases.normal = await runCase(cdp, origin, { sabotage: false, waitMs: 15_000 });
        // Interrumpido: misma edición, escritura imposible. Se
        // espera más que el timeout idle (1000 ms) con margen: el
        // recibo no llega y eso es el resultado, no un fallo.
        await cdp.send("Storage.clearDataForOrigin", { origin, storageTypes: "all" }).catch(() => undefined);
        cases.interrumpido = await runCase(cdp, origin, { sabotage: true, waitMs: 6_000 });
        // BEG-044: dos ediciones consecutivas; la primera se
        // confirma y el montaje interrumpe la escritura de la
        // segunda. Pantalla por delante del recibo del productor.
        await cdp.send("Storage.clearDataForOrigin", { origin, storageTypes: "all" }).catch(() => undefined);
        cases.segundaInterrumpida = await runSecondInterrupted(cdp, origin, 6_000);
        // BEG-090: doble edición confirmada (el primer aviso atribuye
        // a la primera edición), doble coalescida en un solo aviso
        // (incierto, sin sello), aviso con la lectura de revisión
        // saboteada (conservado sin sello) y aviso ajeno tras el
        // primero (separado, no valida la vista activa).
        await cdp.send("Storage.clearDataForOrigin", { origin, storageTypes: "all" }).catch(() => undefined);
        cases.dobleConfirmada = await runDoubleConfirmed(cdp, origin, 15_000);
        await cdp.send("Storage.clearDataForOrigin", { origin, storageTypes: "all" }).catch(() => undefined);
        cases.dobleCoalescida = await runDoubleCoalesced(cdp, origin, 20_000);
        await cdp.send("Storage.clearDataForOrigin", { origin, storageTypes: "all" }).catch(() => undefined);
        cases.sinRevision = await runNoRevision(cdp, origin, 15_000);
        await cdp.send("Storage.clearDataForOrigin", { origin, storageTypes: "all" }).catch(() => undefined);
        cases.ajenoTrasPrimero = await runForeignAfterFirst(cdp, origin, 15_000);
        cdp.close();
        for (const [name, result] of Object.entries(cases)) {
            const transcript = { expected: result.expected, receipts: result.receipts };
            writeFileSync(join(outDir, `${name}.json`), `${JSON.stringify(transcript, null, 2)}\n`);
            console.log(`CASO ${name}: ${JSON.stringify(result)}`);
        }
        console.log(`TRANSCRIPCIONES en ${outDir}/normal.json, ${outDir}/interrumpido.json, ${outDir}/segundaInterrumpida.json, ${outDir}/dobleConfirmada.json, ${outDir}/dobleCoalescida.json, ${outDir}/sinRevision.json y ${outDir}/ajenoTrasPrimero.json`);
        const n = cases.normal;
        const i = cases.interrumpido;
        const s = cases.segundaInterrumpida;
        const dc = cases.dobleConfirmada;
        const dl = cases.dobleCoalescida;
        const sr = cases.sinRevision;
        const aj = cases.ajenoTrasPrimero;
        const prod = (r) => r.receipts.map((x) => x.producer_revision);
        const ok =
            n.revisionAfter !== null && n.receipts.length > 0 &&
            n.producerRevisions[0] === n.expected.revision &&
            i.revisionAfter !== null && i.receipts.length === 0 &&
            s.receipts.length === 1 && s.producerRevisions.length === 1 &&
            Number(s.expected.revision) > Number(s.producerRevisions[0]) &&
            dc.receipts.length === 2 && prod(dc)[0] !== null && Number(prod(dc)[0]) === Number(dc.revisionBefore) + 1 &&
            prod(dc)[1] === dc.expected.revision && Number(dc.expected.revision) === Number(dc.revisionBefore) + 2 &&
            dl.receipts.length === 1 && dl.captures.length === 1 && prod(dl)[0] === null &&
            dl.captures[0].liveRevision === dl.expected.revision &&
            Number(dl.expected.revision) === Number(dl.revisionBefore) + 2 &&
            sr.revisionSabotageArmed === true && sr.receipts.length === 1 && prod(sr)[0] === null &&
            sr.captures[0].liveRevision === null && sr.pageEvents === 1 &&
            aj.sessionSwapped === true && aj.receipts.length === 2 &&
            Number(prod(aj)[0]) === Number(aj.revisionBefore) + 1 && prod(aj)[1] === null &&
            aj.receipts[1].stamp.document === FOREIGN_DOCUMENT &&
            aj.receipts[0].stamp.document === STAMP_BASE.document &&
            Number(aj.expected.revision) === Number(aj.revisionBefore) + 2 &&
            Object.values(cases).every((c) => Object.values(c.counters).every((v) => v === 0));
        console.log(`MONTAJE ${ok ? "OBSERVADO" : "NO-CONCLUYENTE"} (normal con recibo, interrumpido sin recibo, segunda interrumpida: productor por detrás de pantalla; doble confirmada: la primera atribuye a su edición; doble coalescida y sin revisión: sin sello conservado; ajeno tras primero: separado sin validar la activa; contadores a cero)`);
        cleanup();
        process.exit(ok ? 0 : 3);
    } catch (error) {
        console.error(`montaje: ${error.message}`);
        console.error(`chrome stderr (recorte): ${chromeLog.slice(-1200)}`);
        cleanup();
        process.exit(3);
    }
}

await main();
