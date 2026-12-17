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
//
// Salida: dos transcripciones JSON {expected, receipts} listas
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

// Un caso: montar (o recargar limpio), instrumentar, dibujar un
// rectángulo como lo haría una persona y escuchar en pasivo el
// recibo natural. `sabotage`=true interrumpe la escritura en el
// único sitio donde el montaje puede: el almacén, antes de dibujar.
async function runCase(cdp, origin, { sabotage, waitMs }) {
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
        const zoomEls = [...document.querySelectorAll("*")].filter((e) => /^\\d+%$/.test(e.textContent ?? ""));
        return JSON.stringify({
            whenIdle: wrap(app, "whenIdle"),
            destroy: wrap(app, "destroy"),
            exportSvg: wrap(session, "exportSvg"),
            exportPng: wrap(session, "exportPng"),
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
    if (sabotage) {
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
    const { x, y } = mounted.canvasRect;
    const from = { x: x + 200, y: y + 200 };
    const to = { x: x + 380, y: y + 320 };
    await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", ...from, button: "left", clickCount: 1 });
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...from, button: "left", clickCount: 1 });
    await sleep(300);
    await cdp.evaluate(`window.__app.session().documentRevision()`);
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
    const justAfter = await cdp.evaluate(`JSON.stringify({
        revision: window.__app.session().documentRevision(),
        elements: (() => { try { return JSON.parse(window.__app.session().toJson()).elements?.length ?? -1; } catch { return -2; } })(),
        events: window.__events.length,
    })`);
    if (process.env.BEG018_DEBUG) console.error(`montaje[debug]: tras soltar: ${justAfter} from=${JSON.stringify(from)} to=${JSON.stringify(to)} rect=${JSON.stringify(mounted.canvasRect)}`);
    // Escucha pasiva: solo lecturas (revisión del kernel y eventos
    // ya anunciados). Cuando la revisión se mueve, la edición
    // está en el documento; el recibo, si el guardado aterrizó
    // solo, aparece en __events sin que nadie lo pida.
    const started = Date.now();
    let revAfter = null;
    let seenEvents = 0;
    const receipts = [];
    while (Date.now() - started < waitMs) {
        const probe = JSON.parse(await cdp.evaluate(`JSON.stringify({
            revision: window.__app.session().documentRevision(),
            events: window.__events.length,
            stored: (() => { try { return window.localStorage.getItem("nextdraw.document.v1") !== null; } catch { return false; } })(),
        })`));
        if (revAfter === null && probe.revision !== mounted.revision) revAfter = probe.revision;
        while (seenEvents < probe.events) {
            receipts.push({
                kind: "saved",
                provenance: "autorizada",
                stamp: { ...STAMP_BASE, revision: probe.revision, view: mounted.zoom },
            });
            seenEvents += 1;
        }
        if (revAfter !== null && receipts.length > 0) break;
        await sleep(200);
    }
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
        },
        revisionBefore: mounted.revision,
        revisionAfter: revAfter,
        eventsSeen: seenEvents,
        storedPresent: stored,
        waitedMs: Date.now() - started,
    };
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
        cdp.close();
        for (const [name, result] of Object.entries(cases)) {
            const transcript = { expected: result.expected, receipts: result.receipts };
            writeFileSync(join(outDir, `${name}.json`), `${JSON.stringify(transcript, null, 2)}\n`);
            console.log(`CASO ${name}: ${JSON.stringify(result)}`);
        }
        console.log(`TRANSCRIPCIONES en ${outDir}/normal.json y ${outDir}/interrumpido.json`);
        const n = cases.normal;
        const i = cases.interrumpido;
        const ok =
            n.revisionAfter !== null && n.receipts.length > 0 &&
            i.revisionAfter !== null && i.receipts.length === 0 &&
            Object.values(n.counters).every((v) => v === 0) &&
            Object.values(i.counters).every((v) => v === 0);
        console.log(`MONTAJE ${ok ? "OBSERVADO" : "NO-CONCLUYENTE"} (normal con recibo, interrumpido sin recibo, contadores a cero)`);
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
