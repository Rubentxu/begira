// BEG-042 — Medición de compilación Rust fría y caliente por separado.
//
// Uso (desde la raíz del repo):
//   node lab/042-puertas/medir-compilacion.mjs              fría + caliente (cargo build)
//   node lab/042-puertas/medir-compilacion.mjs --con-test   además «cargo test» en caliente
//
// Método declarado (sin contaminar el target del proyecto):
// - fría: CARGO_TARGET_DIR=<directorio temporal vacío recién creado>
//   cargo build. No se toca target/ del repo.
// - caliente: segundo «cargo build» sobre el MISMO target temporal
//   (incremental: solo verificaciones de frescura).
// - con --con-test: «cargo test» sobre ese mismo target ya caliente;
//   se suman los «passed» de todos los suites del resumen de cargo.
//
// Escribe lab/042-puertas/compilacion.json y deja el directorio
// temporal en disco (su ruta queda en el informe): el binario
// <temporal>/debug/begira puede reutilizarse como BEGIRA_BIN para
// el nivel de integración. La última línea de la salida es
// «BINARIO=<ruta>» para capturarla en un guion.
//
// Los tiempos son de ESTE equipo en esta corrida; no fijan tiempos
// de otra máquina.
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { hostname, cpus, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const LAB = dirname(fileURLToPath(import.meta.url));
const ROOT = join(LAB, "..", "..");
const CON_TEST = process.argv.includes("--con-test");

function equipo() {
  let cpu = "desconocida";
  try {
    const m = readFileSync("/proc/cpuinfo", "utf8").match(/model name\s+:\s*(.+)/);
    if (m) cpu = m[1].trim();
  } catch { /* otra plataforma */ }
  return { anfitrion: hostname(), cpu, nucleos: cpus().length, node: process.version };
}

function cronometrar(etiqueta, args, targetDir) {
  const t0 = Date.now();
  const r = spawnSync(args[0], args.slice(1), {
    cwd: ROOT, encoding: "utf8", timeout: 1800_000, maxBuffer: 128 * 1024 * 1024,
    env: { ...process.env, CARGO_TARGET_DIR: targetDir },
  });
  const dur = Date.now() - t0;
  const salida = `${r.stdout ?? ""}\n${r.stderr ?? ""}`;
  console.log(`${etiqueta}: ${dur} ms (código ${r.status ?? "?"})`);
  if (r.error) console.log(`${etiqueta} error: ${r.error.message}`);
  if (r.status !== 0) {
    console.log(salida.split("\n").slice(-25).join("\n"));
    throw new Error(`${etiqueta} falló con código ${r.status}`);
  }
  return { duracion_ms: dur, salida };
}

function main() {
  const targetDir = mkdtempSync(join(tmpdir(), "beg042-cargo-"));
  console.log(`target temporal (vacío al empezar): ${targetDir}`);
  const fria = cronometrar("compilación fría (cargo build)", ["cargo", "build"], targetDir);
  const caliente = cronometrar("compilación caliente (cargo build incremental)", ["cargo", "build"], targetDir);

  let cargoTest = null;
  if (CON_TEST) {
    const t = cronometrar("cargo test (target caliente)", ["cargo", "test"], targetDir);
    let pasadas = 0;
    let suites = 0;
    for (const m of t.salida.matchAll(/test result: ok\. (\d+) passed/g)) {
      pasadas += Number.parseInt(m[1], 10);
      suites += 1;
    }
    cargoTest = {
      duracion_ms: t.duracion_ms,
      pruebas_aprobadas_segun_resumen: pasadas,
      suites_ok_en_resumen: suites,
      nota: "suma de los «passed» de cada «test result: ok» de la salida de cargo test",
    };
  }

  const binario = join(targetDir, "debug", "begira");
  const informe = {
    tarea: "BEG-042",
    generado_en: new Date().toISOString(),
    equipo: {
      ...equipo(),
      declaracion: "Mediciones de este equipo en esta corrida; no son tiempos de referencia de otra máquina.",
    },
    metodo: {
      fria: "CARGO_TARGET_DIR=<directorio temporal vacío recién creado> cargo build (no se toca target/ del repo)",
      caliente: "segundo cargo build sobre el mismo target temporal (incremental)",
      target_temporal: targetDir,
      comando: "cargo build",
    },
    fria_ms: fria.duracion_ms,
    caliente_ms: caliente.duracion_ms,
    binario: { ruta: binario, existe: existsSync(binario) },
    cargo_test: cargoTest,
  };
  writeFileSync(join(LAB, "compilacion.json"), `${JSON.stringify(informe, null, 2)}\n`);
  console.log(`informe escrito en ${join(LAB, "compilacion.json")}`);
  console.log(`BINARIO=${binario}`);
}

main();
