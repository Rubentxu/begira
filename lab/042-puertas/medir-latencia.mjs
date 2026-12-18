// BEG-125 — Baseline reproducible de latencia extremo a extremo de
// la cadena de sentido (productor → cola de presión → situación →
// entrega), en reposo y bajo carga.
//
// No mide el runner de tests: lanza el arnés `medicion_extremo_a_extremo`
// de src/pressure.rs, que corre la cadena real de componentes con
// tamaños de baseline (BEG125_MEASURE=1) e imprime una línea
// BEG125_JSON=... con p50/p95/p99 por etapa (cota superior de cubo
// potencia-de-dos, error <2× declarado), media y máximo exactos,
// CPU/RSS del proceso y pérdidas/bytes contados. Este script archiva
// esa medición como informe-latencia.json + informe-latencia.md
// junto a la huella de corrida de BEG-118 (huella.mjs), para que el
// baseline sea atribuible a revisión y entorno.
//
// Uso:
//   node lab/042-puertas/medir-latencia.mjs            # mide y archiva
//   node lab/042-puertas/medir-latencia.mjs --stdout   # solo imprime el JSON
//
// Sin red: cargo --locked --offline contra el Cargo.lock versionado.
// TMPDIR corto en /dev/shm (rutas largas rompen sockets Unix de la
// suite, ver BEG-118); el target es el del worktree si existe.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const LAB = dirname(fileURLToPath(import.meta.url));
const RAIZ = join(LAB, "..", "..");
const soloStdout = process.argv.includes("--stdout");

mkdirSync("/dev/shm/b125tmp", { recursive: true });

const env = {
  ...process.env,
  TMPDIR: process.env.TMPDIR || "/dev/shm/b125tmp",
  BEG125_MEASURE: "1",
  CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR || join(RAIZ, "target"),
};

const r = spawnSync(
  "cargo",
  [
    "test", "--locked", "--offline", "--no-default-features",
    "--bin", "begira", "--manifest-path", join(RAIZ, "Cargo.toml"),
    "pressure::tests::medicion_extremo_a_extremo", "--", "--nocapture",
  ],
  { env, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
);

if (r.error) {
  console.error(`medir-latencia: no se pudo lanzar cargo: ${r.error.message}`);
  process.exit(2);
}
const salida = `${r.stdout ?? ""}\n${r.stderr ?? ""}`;
const linea = salida.split("\n").find((l) => l.startsWith("BEG125_JSON="));
if (!linea) {
  console.error("medir-latencia: el arnés no imprimió BEG125_JSON; salida:");
  console.error(salida.split("\n").slice(-30).join("\n"));
  process.exit(1);
}
if (r.status !== 0) {
  console.error(`medir-latencia: cargo test salió ${r.status}; salida:`);
  console.error(salida.split("\n").slice(-30).join("\n"));
  process.exit(1);
}

const medicion = JSON.parse(linea.slice("BEG125_JSON=".length));

// Huella de la corrida (BEG-118): sha256 de las entradas que definen
// el entorno medido, para atribuir el baseline a revisión.
function huella() {
  const h = createHash("sha256");
  const ficheros = [
    "src/pressure.rs", "src/situation.rs", "src/correlation.rs",
    "Cargo.toml", "Cargo.lock",
    "lab/042-puertas/medir-latencia.mjs",
  ];
  for (const f of ficheros) {
    h.update(f);
    h.update(readFileSync(join(RAIZ, f)));
  }
  return h.digest("hex");
}
const huellaCorrida = huella();

const cpuSegundos =
  medicion.proceso.cpu_hz > 0
    ? medicion.proceso.cpu_ticks / medicion.proceso.cpu_hz
    : 0;
const informe = {
  tarea: "BEG-125",
  huella: huellaCorrida,
  equipo: {
    hostname: process.env.HOSTNAME || null,
    plataforma: process.platform,
    arch: process.arch,
  },
  medicion,
  coste_proceso: {
    rss_kib: medicion.proceso.rss_kib,
    cpu_ticks: medicion.proceso.cpu_ticks,
    cpu_segundos_aproximado: Math.round(cpuSegundos * 1000) / 1000,
    nota_cpu: "ticks utime+stime del proceso de medición / USER_HZ declarado (100)",
  },
  nota_percentiles:
    "p50/p95/p99 = cota superior del cubo potencia-de-dos (error <2x, declarado); media y máximo exactos",
};

if (soloStdout) {
  console.log(JSON.stringify(informe, null, 2));
  process.exit(0);
}

writeFileSync(
  join(LAB, "informe-latencia.json"),
  JSON.stringify(informe, null, 2) + "\n",
);

function filaEtapa(nombre, hist) {
  return `| ${nombre} | ${hist.samples} | ${hist.p50_ms} | ${hist.p95_ms} | ${hist.p99_ms} | ${hist.mean_ms} | ${hist.max_ms} |`;
}
function seccion(titulo, bloque) {
  const rep = bloque.report;
  const filas = Object.entries(rep.stages)
    .filter(([nombre]) => nombre !== "enabled")
    .map(([nombre, hist]) => filaEtapa(nombre, hist))
    .join("\n");
  return [
    `## ${titulo}`,
    "",
    `- Eventos: ${bloque.events}; aplicados: ${rep.applied}; perdidos en cola: ${rep.lost_events} (${rep.lost_bytes} bytes); entregados: ${rep.delivered}; bytes de entrega: ${rep.delivered_bytes}`,
    `- Cola: ofrecidos ${rep.queue.offered} eventos / ${rep.queue.offered_bytes} bytes; retirados ${rep.queue.delivered}; descartados ${rep.queue.dropped_overflow} (${rep.queue.dropped_bytes} bytes); máximo pendiente ${rep.queue.max_pending_seen}`,
    `- Muro del arnés en esta corrida: ${bloque.wall_ms} ms`,
    "",
    "| Etapa | Muestras | p50 ms | p95 ms | p99 ms | Media ms | Máx ms |",
    "|---|---|---|---|---|---|---|",
    filas,
    "",
  ].join("\n");
}

const inst = medicion.instrumentacion;
const md = [
  "# BEG-125 — Informe de medición: latencia extremo a extremo de la cadena de sentido",
  "",
  `Huella de corrida (sha256 de pressure/situation/correlation + Cargo.toml/lock + este script): \`${huellaCorrida}\``,
  "",
  "Medido por el arnés `pressure::tests::medicion_extremo_a_extremo` sobre la cadena real",
  "(ofrecer en `PressureQueue` → tomar → aplicar a `Situation` → entregar delta → `ack`),",
  "no sobre el runner de tests. Percentiles como cota superior de cubo potencia-de-dos",
  "(error <2×, declarado en cada histograma); media y máximo exactos. Las hipótesis del",
  "paquete (p95 de reglas simples 10 ms, reducciones 90 %/80 %) son objetivos a contrastar,",
  "no resultados: este informe publica lo medido, tal cual sale.",
  "",
  `- CPU aproximada del proceso de medición: ${informe.coste_proceso.cpu_segundos_aproximado} s (ticks ${informe.coste_proceso.cpu_ticks} / ${medicion.proceso.cpu_hz} Hz)`,
  `- RSS del proceso de medición: ${informe.coste_proceso.rss_kib} KiB`,
  `- Instrumentación encendida vs apagada (mismos ${inst.events} eventos): muro ${inst.on_wall_ms} ms encendida, ${inst.off_wall_ms} ms apagada; aplicados ${inst.on.applied} en ambos, muestras con el medidor apagado en end_to_end = ${inst.off.stages.end_to_end.samples} (debe ser 0)`,
  "",
  seccion("Reposo (trickle con hueco del consumidor)", medicion.reposo),
  seccion("Carga (intercalado sin hueco)", medicion.carga),
  seccion("Ráfaga (desborde contado de la cola acotada)", medicion.burst),
  "## Límites",
  "",
  "- Perfil de desarrollo sin optimizar (`cargo test`, debug), como en BEG-031: los absolutos no son los del binario de distribución.",
  "- Un solo hilo productor/consumidor en el arnés; la concurrencia real del supervisor (hilo lector + consumidor) comparte la misma cola pero suma contención no medida aquí.",
  "- La situación del arnés se declara con la fuente `feed` y eventos observed/`situation.feed`; otras bases/niveles no cambian el coste de aplicar, pero no se midieron.",
  "- CPU del proceso de medición incluye el propio arnés de test; no es el coste marginal de la cadena en un proceso en reposo (para eso, `lab/031-presion/`).",
  "",
].join("\n");

writeFileSync(join(LAB, "informe-latencia.md"), md);
console.log(`medir-latencia: baseline archivado en lab/042-puertas/informe-latencia.{json,md}`);
console.log(`huella: ${huellaCorrida}`);
for (const [nombre, bloque] of [["reposo", medicion.reposo], ["carga", medicion.carga], ["burst", medicion.burst]]) {
  const e2e = bloque.report.stages.end_to_end;
  console.log(
    `${nombre}: eventos=${bloque.events} aplicados=${bloque.report.applied} perdidos=${bloque.report.lost_events} e2e p50=${e2e.p50_ms} p95=${e2e.p95_ms} p99=${e2e.p99_ms} ms (cota de cubo)`,
  );
}
