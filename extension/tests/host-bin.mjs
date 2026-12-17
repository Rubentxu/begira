// BEG-042 — Resolución y comprobación ÚNICA del binario del host
// (`begira tab-host`) para los tests Node dependientes de él.
//
// Antes, cada fichero mixto resolvía el binario por su cuenta (con
// «cargo metadata» si no había binario local) y cada construcción
// del anfitrión repetía la comprobación. Ahora la resolución y la
// comprobación de ejecutabilidad se calculan una sola vez por
// proceso y quedan cacheadas para el resto de construcciones.
//
// El ejecutor de puertas (lab/042-puertas/run-puertas.mjs) aplica
// la misma regla una vez por corrida antes de lanzar el nivel de
// integración: si el binario falta, la integración se declara
// bloqueada sin lanzar ningún test del nivel.
import { execFileSync } from "node:child_process";
import { accessSync, constants, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

let binCache = null;
let hostCache = null;

export function resolveBin() {
  if (binCache !== null) return binCache;
  if (process.env.BEGIRA_BIN) {
    binCache = process.env.BEGIRA_BIN;
    return binCache;
  }
  const local = fileURLToPath(new URL("../../target/debug/begira", import.meta.url));
  if (existsSync(local)) {
    binCache = local;
    return binCache;
  }
  // El target-dir puede estar redirigido (config de cargo): metadata manda.
  try {
    const out = execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], {
      cwd: fileURLToPath(new URL("../../", import.meta.url)),
      encoding: "utf8",
    });
    const candidate = `${JSON.parse(out).target_directory}/debug/begira`;
    if (existsSync(candidate)) {
      binCache = candidate;
      return binCache;
    }
  } catch { /* cae a la ruta local, que la comprobación marcará ausente */ }
  binCache = local;
  return binCache;
}

// Comprobación única por proceso: existe y es ejecutable.
export function hostStatusOnce() {
  if (hostCache !== null) return hostCache;
  const bin = resolveBin();
  let disponible = false;
  let motivo = null;
  if (!existsSync(bin)) {
    motivo = `binario no encontrado: ${bin}`;
  } else {
    try {
      accessSync(bin, constants.X_OK);
      disponible = true;
    } catch {
      motivo = `binario no ejecutable: ${bin}`;
    }
  }
  hostCache = { bin, disponible, motivo };
  return hostCache;
}

// Para los constructores FramedHost de los tests dependientes:
// si se llega aquí sin binario (corrida directa sin el ejecutor),
// el fallo es inmediato y nombra la causa, sin esperas por caso.
export function assertHostOnce() {
  const { bin, disponible, motivo } = hostStatusOnce();
  if (!disponible) {
    throw new Error(`${motivo} — ejecuta «cargo build» primero o fija BEGIRA_BIN`);
  }
  return bin;
}
