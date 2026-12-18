// BEG-154 — Suite contractual común de proveedores.
//
// Contrato público de este módulo (lo que consumen otros):
//   Entradas: la raíz del repo (fuentes Rust declaradas de cada
//   proveedor), opcionalmente el binario `begira` para la capa de
//   sonda, y —para un proveedor nuevo— una observación normalizada
//   (forma de abajo) producida por su adaptador.
//   Salidas: un informe por familia {decision, perception, predict,
//   voice} con comprobaciones nombradas {id, familia, capa, estado,
//   detalle, evidencia} y veredictos separados contrato/doble/real.
//
// Idea (AC1): las comprobaciones comunes se escriben UNA vez aquí y
// se aplican a cualquier proveedor, real o doble, sin duplicarlas
// entre módulos. Lo único propio de cada familia es finísimo y vive
// en un solo sitio: su adaptador a la observación normalizada y su
// gancho de forma (base tipada, intervalo/distribución). Un
// proveedor nuevo se cubre añadiendo su adaptador, no copiando la
// suite; y solo paga las comprobaciones de su familia (AC1: ningún
// proveedor nuevo obliga a ejecutar toda la suite).
//
// Garantía AC2, mecánica y no de prosa: un resultado de un doble
// JAMÁS pone el veredicto real en PASS. El veredicto real solo pasa
// a PASS si alguna observación declara `evidenciaRealEjercida`
// (proveedor real ejercido con candidatos propios); los dobles
// etiquetados dejan el lado real en NOT_RUN con su motivo. Pasar el
// contrato demuestra compatibilidad de sobre, no calidad, latencia
// ni disponibilidad del proveedor real representado.
//
// Capas (evidencia atribuida, nunca mezclada):
//   - `fuente`: contratos declarados en src/*.rs y el registro de
//     bases de src/ontology.rs, extraídos del texto (estilo de
//     generar-contratos.mjs). Nada se redefine aquí: si una
//     constante declarada desaparece, la extracción falla en voz
//     alta en vez de aprobar un vacío.
//   - `sonda`: JSON de `begira perception|voice|predict` cuando hay
//     binario. Sin binario, NOT_RUN declarado. La sonda de
//     `predict` ejercita al baseline real local; las de
//     perception/voice declaran estados por componente (presencia
//     no es ejercicio: lo no corrido sigue NOT_RUN). Decision no
//     tiene sonda CLI: su capa de sonda es NOT_RUN declarado y su
//     ejercicio vive en la capa Rust (`cargo test`), evidencia
//     separada que este módulo no reclama como suya.
//   - `sintetico`: observaciones en memoria (conforme y violante)
//     para probar la propia suite (--autoprueba y
//     comprobar-unidades.mjs). Nunca acredita a ningún proveedor.
//
// Uso:
//   node lab/042-puertas/suite-contractual.mjs
//   node lab/042-puertas/suite-contractual.mjs --autoprueba
//   node lab/042-puertas/suite-contractual.mjs --bin <ruta> --json <salida>
//   node lab/042-puertas/suite-contractual.mjs --sin-sonda
// Salida: 0 sin FAIL (los NOT_RUN quedan declarados en voz alta);
// 1 si alguna comprobación falla. NOT_RUN nunca es PASS.
//
// Coste: la capa fuente lee cuatro fuentes; la sonda lanza como
// máximo tres procesos cortos del binario por invocación. Se mide y
// se publica en el informe (`coste_ms`); no entra en los
// presupuestos por nivel de run-puertas (no añade casos a
// puertas.json: 53 puros + 19 integración intactos).
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { comprobarBinarioUnaVez } from "./ejecutar.mjs";

export const SUITE_SCHEMA = "begira-suite-contractual";
export const SUITE_SCHEMA_VERSION = 1;

const LAB = dirname(fileURLToPath(import.meta.url));

// ── Extracción de la superficie declarada (capa fuente) ───────────
// Mismas reglas de honestidad que generar-contratos.mjs: buscar
// solo declaraciones concretas y fallar en voz alta si faltan.

function leer(root, rel) {
  return readFileSync(join(root, rel), "utf8");
}

function constCadena(texto, nombre, fichero) {
  const m = texto.match(new RegExp(`pub const ${nombre}: &str = "([^"]*)";`));
  if (!m) throw new Error(`suite contractual: falta ${nombre} en ${fichero} (contrato declarado ausente; no se aprueba por defecto)`);
  return m[1];
}

function constNumerica(texto, nombre, fichero) {
  const m = texto.match(new RegExp(`pub const ${nombre}: (?:usize|u32|u64) = ([0-9][0-9_]*)`));
  if (!m) throw new Error(`suite contractual: falta la cota ${nombre} en ${fichero}`);
  return Number(m[1].replace(/_/g, ""));
}

// Vocabulario cerrado de un `as_str` de enum: «Enum::Variante => "x"».
function vocabularioAsStr(texto, enumNombre, fichero) {
  const valores = [...texto.matchAll(new RegExp(`${enumNombre}::\\w+ => "([^"]+)"`, "g"))].map((m) => m[1]);
  if (valores.length === 0) throw new Error(`suite contractual: sin vocabulario as_str de ${enumNombre} en ${fichero}`);
  return valores;
}

function declarada(texto, fragmento, fichero, que) {
  if (!texto.includes(fragmento)) {
    throw new Error(`suite contractual: no se declara ${que} (${JSON.stringify(fragmento)}) en ${fichero}`);
  }
}

// Bases `Rule` del registro cerrado (src/ontology.rs): una base no
// registrada aquí no puede producir candidatos en ningún proveedor.
function basesRegistradas(root) {
  const texto = leer(root, "src/ontology.rs");
  const bases = new Set(
    [...texto.matchAll(/reg\(BasisKind::Rule, "([^"]+)"/g)].map((m) => m[1]),
  );
  if (bases.size === 0) throw new Error("suite contractual: el registro de bases de src/ontology.rs quedó vacío");
  return bases;
}

// Superficie declarada por familia, extraída de las fuentes de cada
// proveedor (nada redefinido aquí: los valores citados son los de
// decision.rs/perception.rs/predict.rs/voice.rs y ontology.rs).
export function extraerSuperficieContratos(root) {
  const decision = leer(root, "src/decision.rs");
  const perception = leer(root, "src/perception.rs");
  const predict = leer(root, "src/predict.rs");
  const voice = leer(root, "src/voice.rs");
  const familias = {
    decision: {
      fuente: "src/decision.rs",
      esquema: constCadena(decision, "DECISION_SCHEMA", "src/decision.rs"),
      esquemaVersion: constNumerica(decision, "DECISION_SCHEMA_VERSION", "src/decision.rs"),
      formatoBase: /format!\("decision\.\{provider_id\}@v\{version\}"\)/.test(decision)
        ? "decision.{id}@v{version}" : null,
      cotas: Object.fromEntries(
        ["MAX_QUESTIONS_PER_BATCH", "MAX_OPTIONS", "MAX_ID_LEN", "DEFAULT_INFERENCE_BUDGET_MS"]
          .map((n) => [n, constNumerica(decision, n, "src/decision.rs")]),
      ),
      vocabAbstenciones: vocabularioAsStr(decision, "AbstainReason", "src/decision.rs"),
      // El descarte honesto es contractual si sus contadores existen.
      vocabDescartes: ["stale_batches", "expired_batches", "mismatch_batches", "timeout_batches",
        "discarded_invalid", "discarded_unknown_question", "discarded_unregistered_basis"]
        .filter((c) => new RegExp(`pub ${c}:`).test(decision)),
      nuncaVerificado: decision.includes('\\"verified\\":false') && decision.includes('\\"permission\\":false'),
      proveedoresReales: [{ id: "jev", version: 1 }],
      proveedoresDobles: [{ id: "simulated", version: 1 }],
    },
    perception: {
      fuente: "src/perception.rs",
      esquema: constCadena(perception, "PERCEPTION_SCHEMA", "src/perception.rs"),
      esquemaVersion: constNumerica(perception, "PERCEPTION_SCHEMA_VERSION", "src/perception.rs"),
      // Los dobles de percepción son proveedores de decisión: su
      // base es la de BEG-127 (decision.<id>@v<version>).
      formatoBase: "decision.{id}@v{version}",
      cotas: Object.fromEntries(
        ["MIN_CONFIDENCE_PERMILLE", "DEFAULT_MAX_GPU_UNITS", "DEFAULT_MAX_CPU_UNITS", "OCR_CPU_UNITS", "OMNIPARSER_GPU_UNITS", "DEXTER_GPU_UNITS"]
          .map((n) => [n, constNumerica(perception, n, "src/perception.rs")]),
      ),
      vocabAbstenciones: ["absent_declared", "semantic_first", "specialized"]
        .filter((v) => perception.includes(`"${v}"`)),
      vocabDescartes: [...new Set(
        [...perception.matchAll(/self\.absent\("([^"]+)"/g)].map((m) => m[1]),
      )],
      nuncaVerificado: perception.includes('\\"verified\\":false') && perception.includes('\\"permission\\":false'),
      adaptadores: [
        { kind: "ocr", idConst: "OCR_DOUBLE_PROVIDER_ID", versionConst: "OCR_DOUBLE_PROVIDER_VERSION" },
        { kind: "omniparser", idConst: "OMNIPARSER_DOUBLE_PROVIDER_ID", versionConst: "OMNIPARSER_DOUBLE_PROVIDER_VERSION" },
        { kind: "dexter", idConst: "DEXTER_DOUBLE_PROVIDER_ID", versionConst: "DEXTER_DOUBLE_PROVIDER_VERSION" },
      ].map(({ kind, idConst, versionConst }) => ({
        kind,
        id: constCadena(perception, idConst, "src/perception.rs"),
        version: constNumerica(perception, versionConst, "src/perception.rs"),
      })),
    },
    predict: {
      fuente: "src/predict.rs",
      esquema: constCadena(predict, "PREDICT_SCHEMA", "src/predict.rs"),
      esquemaVersion: constNumerica(predict, "PREDICT_SCHEMA_VERSION", "src/predict.rs"),
      formatoBase: /format!\("predict\.\{predictor_id\}@v\{version\}"\)/.test(predict)
        ? "predict.{id}@v{version}" : null,
      // BEG-153: MAX_ID_LEN tiene fuente única en decision.rs
      // (predict lo reexporta); la cota declarada sigue valiendo 64.
      cotas: Object.fromEntries(
        ["MAX_SERIES", "MAX_SAMPLES_PER_SERIES", "MAX_PENDING_PREDICTIONS", "MAX_SCORED", "MAX_HORIZON_STEPS", "MAX_HISTORY_FOR_PROVIDER", "MAX_ID_LEN"]
          .map((n) => n === "MAX_ID_LEN"
            ? [n, constNumerica(decision, n, "src/decision.rs")]
            : [n, constNumerica(predict, n, "src/predict.rs")]),
      ),
      vocabAbstenciones: vocabularioAsStr(predict, "PredictAbstainReason", "src/predict.rs"),
      vocabDescartes: ["discarded_stale", "discarded_unregistered_basis"]
        .filter((v) => predict.includes(`"${v}"`) || predict.includes(v)),
      nuncaVerificado: predict.includes('\\"verified\\":false') && predict.includes('\\"evidence\\":false'),
      proveedoresReales: [{ id: "ewma-cusum", version: 1 }],
      proveedoresDobles: [{ id: "jepa-double", version: 1 }],
      idRealReservado: constCadena(predict, "JEPA_REAL_PREDICTOR_ID", "src/predict.rs"),
    },
    voice: {
      fuente: "src/voice.rs",
      esquema: constCadena(voice, "VOICE_SCHEMA", "src/voice.rs"),
      esquemaVersion: constNumerica(voice, "VOICE_SCHEMA_VERSION", "src/voice.rs"),
      formatoBase: null, // voz nombra sus bases por constante (abajo)
      cotas: Object.fromEntries(
        ["SAMPLE_RATE", "FRAME_SAMPLES", "DEFAULT_VAD_HANGOVER_FRAMES"]
          .map((n) => [n, constNumerica(voice, n, "src/voice.rs")]),
      ),
      vocabAbstenciones: [],
      vocabDescartes: ["no_consent"].filter((v) => voice.includes(`"${v}"`)),
      nuncaVerificado: voice.includes('\\"double\\":{}') && voice.includes("is_double: true"),
      bases: {
        vad: constCadena(voice, "VAD_BASIS", "src/voice.rs"),
        asrDouble: constCadena(voice, "ASR_DOUBLE_BASIS", "src/voice.rs"),
        ttsDouble: constCadena(voice, "TTS_DOUBLE_BASIS", "src/voice.rs"),
      },
    },
  };
  // Declaraciones mínimas sin las que la suite no puede afirmar nada.
  declarada(decision, "pub trait DecisionProvider", "src/decision.rs", "el trait DecisionProvider");
  declarada(predict, "pub trait Predictor", "src/predict.rs", "el trait Predictor");
  declarada(perception, "pub struct PerceptionGate", "src/perception.rs", "la puerta PerceptionGate");
  declarada(voice, "pub struct VoiceSession", "src/voice.rs", "la sesión VoiceSession");
  if (!familias.decision.formatoBase) throw new Error("suite contractual: decision.provider_basis sin formato declarado");
  if (!familias.predict.formatoBase) throw new Error("suite contractual: predict.predict_basis sin formato declarado");
  if (familias.decision.vocabDescartes.length === 0) throw new Error("suite contractual: decision sin contadores de descarte declarados");
  return { familias, bases: basesRegistradas(root) };
}

// ── Evaluación común (una sola vez para todas las familias) ───────
// Observación normalizada que produce cada adaptador:
//   { capa, proveedores: [{id, version, tipo: "doble"|"real", base,
//      realEstado, realMotivo}],
//     candidatos: [{proveedorId, proveedorVersion, base, nivel,
//      verified, permission, evidence, double, real,
//      sumaDistribucion, intervalo: {valor, lower, upper, sigma}}],
//     abstenciones: [{motivo, conCandidato}],
//     descartes: [{motivo, conCandidato}],
//     coste: {dobleDeclarado, latenciaRealMs, detalle},
//     evidenciaRealEjercida, motivoSinEjercicio? }

function baseEsperada(familiaSup, prov) {
  if (familiaSup.formatoBase) {
    return familiaSup.formatoBase.replace("{id}", prov.id).replace("{version}", String(prov.version));
  }
  // Voz: la base es la constante declarada del componente.
  return prov.base ?? null;
}

// Gancho de forma por familia: lo único que no es común.
function formaFamilia(familia, candidato) {
  if (candidato.sumaDistribucion != null && candidato.sumaDistribucion !== 1000) {
    return `distribución suma ${candidato.sumaDistribucion}, no 1000 permilles`;
  }
  if (familia === "predict") {
    const iv = candidato.intervalo;
    if (!iv) return "predicción sin intervalo declarado";
    if (!Number.isFinite(iv.valor) || !Number.isFinite(iv.lower) || !Number.isFinite(iv.upper)
      || !Number.isFinite(iv.sigma) || iv.sigma < 0 || iv.lower > iv.valor || iv.valor > iv.upper) {
      return `intervalo inválido (valor=${iv.valor} lower=${iv.lower} upper=${iv.upper} sigma=${iv.sigma})`;
    }
  }
  return null;
}

export function evaluarObservacion(familia, superficie, obs) {
  const sup = superficie.familias[familia];
  if (!sup) throw new Error(`suite contractual: familia desconocida ${familia}`);
  const capa = obs.capa;
  const checks = [];
  const add = (id, estado, detalle, evidencia = capa) =>
    checks.push({ id, familia, capa, estado, detalle, evidencia });
  const sinInstancias = !obs.motivoSinEjercicio
    && (obs.candidatos ?? []).length === 0
    && (obs.abstenciones ?? []).length === 0
    && (obs.descartes ?? []).length === 0
    && (obs.proveedores ?? []).length === 0;

  // S1 · esquema y versión declarados (solo capa fuente puede PASS).
  if (capa === "fuente") {
    const esquemaOk = typeof sup.esquema === "string" && sup.esquema.length > 0
      && Number.isInteger(sup.esquemaVersion) && sup.esquemaVersion >= 1;
    add("esquema-y-version", esquemaOk ? "PASS" : "FAIL",
      `schema=${sup.esquema}@v${sup.esquemaVersion} declarado en ${sup.fuente}`);
    const cotasMalas = Object.entries(sup.cotas)
      .filter(([, v]) => !(Number.isInteger(v) && v > 0)).map(([k]) => k);
    add("cotas-declaradas", cotasMalas.length === 0 ? "PASS" : "FAIL",
      cotasMalas.length === 0
        ? `${Object.keys(sup.cotas).length} cotas positivas declaradas (${Object.keys(sup.cotas).join(", ")})`
        : `cotas no positivas o ausentes: ${cotasMalas.join(", ")}`);
    add("nunca-verificado-declarado", sup.nuncaVerificado ? "PASS" : "FAIL",
      sup.nuncaVerificado
        ? "el JSON declarado fija verified:false (y permission/evidence:false según familia)"
        : "no se encontró la declaración verified:false en el JSON del proveedor");
  } else {
    add("esquema-y-version", "NOT_RUN", `la capa ${capa} no redeclara el esquema; manda la capa fuente`);
    add("cotas-declaradas", "NOT_RUN", `la capa ${capa} no redeclara cotas; manda la capa fuente`);
    add("nunca-verificado-declarado", "NOT_RUN", `la capa ${capa} no redeclara marcas; manda la capa fuente`);
  }

  // S0 · la propia sonda fue legible (un error de sonda es FAIL de
  // ejecución de esta capa, nunca un NOT_RUN silencioso).
  if ((obs.erroresSonda ?? []).length > 0) {
    add("sonda-legible", "FAIL", `errores de sonda: ${obs.erroresSonda.join("; ")}`);
  } else if (capa === "sonda") {
    const ejercioAlgo = (obs.proveedores ?? []).length > 0 || (obs.candidatos ?? []).length > 0;
    add("sonda-legible", ejercioAlgo ? "PASS" : "NOT_RUN",
      ejercioAlgo
        ? "la salida de la sonda se pudo lanzar y leer como JSON"
        : (obs.motivoSinEjercicio ?? "sin sonda ejercida en esta observación"));
  }

  // S2 · bases registradas e identidad (registro cerrado).
  const provs = obs.proveedores ?? [];
  if (provs.length > 0) {
    // Sin base esperada (motor real presente solo declarado en
    // sonda, sin base contractual propia): no se le exige registro
    // que no existe; tampoco se le acredita ninguno.
    const malas = provs.filter((p) => {
      const esperada = baseEsperada(sup, p);
      return esperada && (!superficie.bases.has(esperada) || (p.base && p.base !== esperada));
    });
    add("bases-registradas", malas.length === 0 ? "PASS" : "FAIL",
      malas.length === 0
        ? `${provs.length} proveedor(es) con base Rule registrada (${provs.map((p) => baseEsperada(sup, p)).filter(Boolean).join(", ")})`
        : `bases no registradas o que no corresponden: ${malas.map((p) => p.id).join(", ")}`);
  } else {
    add("bases-registradas", "NOT_RUN", obs.motivoSinEjercicio ?? "sin proveedores ejercidos en esta observación");
  }

  // S3 · candidatos deducidos, jamás verificados ni permiso/evidencia.
  const cands = obs.candidatos ?? [];
  if (cands.length > 0) {
    const malos = cands.filter((c) => c.nivel !== "deduced" || c.verified === true
      || c.permission === true || c.evidence === true);
    add("candidatos-deducidos", malos.length === 0 ? "PASS" : "FAIL",
      malos.length === 0
        ? `${cands.length} candidato(s) deducido(s) con verified:false y sin permiso/evidencia`
        : `${malos.length} candidato(s) verificado(s), con permiso/evidencia o no deducidos`);
    const basesMal = cands.filter((c) => {
      const esperada = baseEsperada(sup, { id: c.proveedorId, version: c.proveedorVersion, base: c.base });
      return !esperada || c.base !== esperada || !superficie.bases.has(c.base);
    });
    add("candidato-base-identidad", basesMal.length === 0 ? "PASS" : "FAIL",
      basesMal.length === 0
        ? "cada candidato cita la base de su proveedor y versión, registrada"
        : `candidatos con base ajena o no registrada: ${basesMal.map((c) => c.base).join(", ")}`);
    const formasMal = cands.map((c) => formaFamilia(familia, c)).filter(Boolean);
    add("forma-de-familia", formasMal.length === 0 ? "PASS" : "FAIL",
      formasMal.length === 0 ? "forma propia válida (distribución/intervalo según familia)" : formasMal.join("; "));
  } else {
    const motivo = obs.motivoSinEjercicio ?? "esta capa no ejercita candidatos";
    add("candidatos-deducidos", "NOT_RUN", motivo);
    add("candidato-base-identidad", "NOT_RUN", motivo);
    add("forma-de-familia", "NOT_RUN", motivo);
  }

  // S4/S5 · abstención y descarte tipados, sin fabricar candidato.
  const vocabAbs = obs.vocabAbstenciones ?? sup.vocabAbstenciones;
  const vocabDes = obs.vocabDescartes ?? sup.vocabDescartes;
  const tipado = (lista, vocab, idCheck, nombre) => {
    if ((lista ?? []).length === 0) {
      // La capa fuente declara el vocabulario pero no ejercita
      // instancias: NOT_RUN honesto, no un PASS vacuo.
      const declarativo = capa === "fuente" || sinInstancias || Boolean(obs.motivoSinEjercicio);
      add(idCheck, declarativo ? "NOT_RUN" : "PASS",
        declarativo
          ? `sin instancias en esta capa (${nombre} declarado en la fuente: [${vocab.join(", ") || "—"}])`
          : `sin ${nombre} en este ejercicio; vocabulario cerrado: [${vocab.join(", ") || "—"}]`);
      return;
    }
    const malos = lista.filter((e) => !vocab.includes(e.motivo) || e.conCandidato === true);
    add(idCheck, malos.length === 0 ? "PASS" : "FAIL",
      malos.length === 0
        ? `${lista.length} ${nombre}(s) tipada(s) dentro del vocabulario y sin candidato fabricado`
        : `${nombre} fuera de vocabulario o con candidato: ${malos.map((e) => e.motivo).join(", ")}`);
  };
  tipado(obs.abstenciones, vocabAbs, "abstencion-tipiada", "abstención");
  tipado(obs.descartes, vocabDes, "descarte-declarado", "descarte");

  // S8 · doble ≠ real (el corazón de AC2).
  const dobles = provs.filter((p) => p.tipo === "doble");
  const enmascarados = provs.filter((p) => /-double$/.test(p.id) && p.tipo !== "doble");
  const candEnmascarados = cands.filter((c) => c.real === true && (c.double === true || /-double$/.test(c.proveedorId)));
  if (enmascarados.length > 0 || candEnmascarados.length > 0) {
    add("doble-no-es-real", "FAIL",
      `doble enmascarado como real: proveedores=[${enmascarados.map((p) => p.id).join(", ")}] candidatos=[${candEnmascarados.map((c) => c.proveedorId).join(", ")}]`);
  } else if (dobles.length > 0) {
    const sinDeclarar = dobles.filter((p) => !p.realEstado);
    add("doble-no-es-real", sinDeclarar.length === 0 ? "PASS" : "FAIL",
      sinDeclarar.length === 0
        ? `doble(s) etiquetado(s) [${dobles.map((p) => p.id).join(", ")}]; lado real: ${dobles.map((p) => `${p.id}=${p.realEstado}`).join(", ")} (ningún PASS de doble cuenta para el real)`
        : `doble(s) sin estado real declarado: ${sinDeclarar.map((p) => p.id).join(", ")}`);
  } else if (provs.length > 0) {
    add("doble-no-es-real", "PASS", "ningún doble en este ejercicio; el veredicto real exige evidencia propia (abajo)");
  } else {
    add("doble-no-es-real", "NOT_RUN", obs.motivoSinEjercicio ?? "sin proveedores en esta observación");
  }

  // S7 · el coste del doble no es latencia del real.
  const coste = obs.coste ?? {};
  if (coste.latenciaRealMs != null && !obs.evidenciaRealEjercida) {
    add("coste-doble-no-es-real", "FAIL",
      "latencia presentada como real sin ejercicio real: el coste de un doble no mide al proveedor real");
  } else if (coste.dobleDeclarado === true || obs.evidenciaRealEjercida) {
    add("coste-doble-no-es-real", "PASS",
      coste.detalle ?? "coste declarado en sus unidades propias; latencia real solo del ejercicio real");
  } else {
    add("coste-doble-no-es-real", "NOT_RUN",
      coste.detalle ?? "sin coste ejercido en esta capa: ni del doble ni del real se afirma latencia");
  }

  return checks;
}

// ── Adaptadores (lo único por familia) ────────────────────────────
// Capa fuente: proveedores declarados y registrados, sin candidatos
// (aquí nada se ejecuta; los checks de instancias quedan NOT_RUN).
export function observacionesDesdeFuentes(superficie) {
  const porFamilia = {};
  for (const [familia, sup] of Object.entries(superficie.familias)) {
    const proveedores = [];
    for (const p of sup.proveedoresReales ?? []) {
      proveedores.push({ id: p.id, version: p.version, tipo: "real",
        base: baseEsperada(sup, p), realEstado: "declarado-sin-ejercer-aqui",
        realMotivo: "la capa fuente no ejerce proveedores; ver capa sonda/Rust" });
    }
    for (const p of sup.proveedoresDobles ?? []) {
      proveedores.push({ id: p.id, version: p.version, tipo: "doble",
        base: baseEsperada(sup, p), realEstado: "NOT_RUN",
        realMotivo: "doble declarado en el registro; el real representado no se ha ejercido" });
    }
    if (sup.adaptadores) {
      for (const a of sup.adaptadores) {
        proveedores.push({ id: a.id, version: a.version, tipo: "doble",
          base: `decision.${a.id}@v${a.version}`, realEstado: "NOT_RUN",
          realMotivo: "modelo real sin pesos en esta tarea (declarado en perception.rs)" });
      }
    }
    if (sup.bases) {
      proveedores.push({ id: "vad", version: 1, tipo: "real", base: sup.bases.vad,
        realEstado: "declarado-sin-ejercer-aqui", realMotivo: "DSP en proceso; ejercicio en la sonda" });
      proveedores.push({ id: "asr-double", version: 1, tipo: "doble", base: sup.bases.asrDouble,
        realEstado: "NOT_RUN", realMotivo: "motor ASR real por componente (ver sonda voice)" });
      proveedores.push({ id: "tts-double", version: 1, tipo: "doble", base: sup.bases.ttsDouble,
        realEstado: "NOT_RUN", realMotivo: "motor TTS real por componente (ver sonda voice)" });
    }
    porFamilia[familia] = {
      capa: "fuente", familia, proveedores, candidatos: [],
      abstenciones: [], descartes: [],
      coste: { dobleDeclarado: false, latenciaRealMs: null,
        detalle: "la capa fuente no mide coste ni latencia de nadie" },
      evidenciaRealEjercida: false,
    };
  }
  return porFamilia;
}

function lanzarSonda(bin, args) {
  const r = spawnSync(bin, args, { encoding: "utf8", timeout: 60000 });
  if (r.error) return { error: `no se pudo lanzar ${bin} ${args.join(" ")}: ${r.error.message}` };
  if (r.status !== 0) return { error: `${bin} ${args.join(" ")} terminó con código ${r.status}` };
  try {
    return { json: JSON.parse((r.stdout ?? "").trim()) };
  } catch (e) {
    return { error: `salida de sonda no JSON (${args.join(" ")}): ${e.message}` };
  }
}

// Capa sonda: observaciones desde el JSON real de las sondas del
// binario. Solo predict ejercita candidatos (baseline real local);
// perception/voice declaran estados por componente. Decision no
// tiene sonda CLI: NOT_RUN declarado, jamás un PASS prestado.
export function observacionesDesdeSonda(bin, superficie) {
  const supP = superficie.familias;
  const porFamilia = {};

  { // predict: baseline (real local ejercido) + comparativa JEPA (doble)
    const base = lanzarSonda(bin, ["predict"]);
    const jepa = lanzarSonda(bin, ["predict", "--jepa"]);
    const candidatos = [];
    const abstenciones = [];
    const descartes = [];
    const erroresSonda = [];
    if (base.error) erroresSonda.push(base.error);
    if (jepa.error) erroresSonda.push(jepa.error);
    if (!base.error) {
      const j = base.json;
      if (j.stationary_prediction) {
        const p = j.stationary_prediction;
        candidatos.push({
          proveedorId: p.predictor, proveedorVersion: p.predictor_version,
          base: p.basis_id, nivel: p.level, verified: p.verified, evidence: p.evidence,
          intervalo: { valor: p.value, lower: p.lower, upper: p.upper, sigma: p.sigma },
        });
      }
      if (j.drift?.state === "abstained") abstenciones.push({ motivo: j.drift.reason, conCandidato: false });
      if (j.stale?.state === "discarded_stale") descartes.push({ motivo: "discarded_stale", conCandidato: false });
    }
    const proveedores = base.error ? [] : [{ id: "ewma-cusum", version: 1, tipo: "real",
      base: "predict.ewma-cusum@v1", realEstado: "ejercido-local",
      realMotivo: "baseline EWMA/CUSUM real ejercido por la sonda" }];
    if (!jepa.error && jepa.json) {
      const d = jepa.json.double ?? {};
      proveedores.push({ id: "jepa-double", version: 1, tipo: "doble",
        base: "predict.jepa-double@v1",
        realEstado: jepa.json.candidate_is_real === true ? "available" : "NOT_RUN",
        realMotivo: `JEPA real: ${d.real_jepa ?? "sin declarar"}; adopción: ${jepa.json.conclusion ?? "sin declarar"}` });
      if (jepa.json.candidate_is_real !== false || d.double !== true || d.real !== false) {
        proveedores.push({ id: "jepa-double-mal-declarado", version: 1, tipo: "real",
          base: "predict.jepa-double@v1", realEstado: "NOT_RUN", realMotivo: "la comparativa no etiquetó al doble como doble" });
      }
      if (d.real_jepa === "NOT_RUN"
        && !(jepa.json.adoption?.failed_checks ?? []).includes("vram_not_run")) {
        descartes.push({ motivo: "vram_not_run", conCandidato: false });
      }
    }
    porFamilia.predict = {
      capa: "sonda", familia: "predict", proveedores, candidatos, abstenciones, descartes,
      vocabDescartes: [...supP.predict.vocabDescartes, "vram_not_run"],
      coste: { dobleDeclarado: true, latenciaRealMs: null,
        detalle: "latencia/VRAM del JEPA real: NOT_RUN (la sonda del doble no las mide); el baseline local no publica latencia en esta sonda" },
      evidenciaRealEjercida: candidatos.length > 0,
      erroresSonda,
      ...(erroresSonda.length > 0 ? { motivoSinEjercicio: `sonda predict con errores: ${erroresSonda.join("; ")}` } : {}),
    };
  }

  { // perception: estados por adaptador (presencia ≠ ejercicio)
    const r = lanzarSonda(bin, ["perception"]);
    const proveedores = [];
    let error = r.error ?? null;
    if (!error) {
      for (const a of r.json.adapters ?? []) {
        const decl = (supP.perception.adaptadores ?? []).find((x) => x.id === a.provider);
        proveedores.push({
          id: a.provider, version: decl?.version ?? 1, tipo: "doble",
          base: `decision.${a.provider}@v${decl?.version ?? 1}`,
          realEstado: a.mode === "double_only_not_run" ? "NOT_RUN" : "runtime-presente-no-ejercido",
          realMotivo: a.detail,
        });
      }
      if (proveedores.length === 0) error = "la sonda de percepción no declaró adaptadores";
    }
    porFamilia.perception = {
      capa: "sonda", familia: "perception", proveedores, candidatos: [],
      abstenciones: [], descartes: [],
      coste: { dobleDeclarado: proveedores.length > 0, latenciaRealMs: null,
        detalle: "unidades GPU/CPU declaradas por llamada en la sonda; ninguna es latencia del modelo real (NOT_RUN)" },
      evidenciaRealEjercida: false,
      erroresSonda: error ? [error] : [],
      motivoSinEjercicio: error ?? "la sonda declara estados por adaptador; no llama a ningún modelo (candidatos NOT_RUN aquí)",
    };
  }

  { // voice: estados por componente (local-first declarado)
    const r = lanzarSonda(bin, ["voice"]);
    const proveedores = [];
    let error = r.error ?? null;
    if (!error) {
      if (r.json.cloudVoice !== false) error = "la sonda de voz no declara cloudVoice:false";
      for (const e of r.json.engines ?? []) {
        if (e.component === "vad") {
          proveedores.push({ id: "vad", version: 1, tipo: "real", base: e.id,
            realEstado: "ejercido-local", realMotivo: e.note });
        } else if (e.state === "double_only_not_run") {
          const base = e.component === "asr" ? supP.voice.bases.asrDouble : supP.voice.bases.ttsDouble;
          proveedores.push({ id: e.component === "asr" ? "asr-double" : "tts-double", version: 1,
            tipo: "doble", base, realEstado: "NOT_RUN", realMotivo: e.note });
        } else {
          // Motor real presente: sin base contractual propia
          // declarada en voice.rs; presencia ≠ ejercicio.
          proveedores.push({ id: e.id, version: 1, tipo: "real", base: null,
            realEstado: "presente-no-ejercido", realMotivo: `binario presente (${e.binary}); presencia no es ejercicio` });
        }
      }
    }
    porFamilia.voice = {
      capa: "sonda", familia: "voice", proveedores, candidatos: [],
      abstenciones: [], descartes: [],
      coste: { dobleDeclarado: proveedores.length > 0, latenciaRealMs: null,
        detalle: "la sonda no captura audio ni mide latencia de motores reales; lo no presente es NOT_RUN por componente" },
      evidenciaRealEjercida: false,
      erroresSonda: error ? [error] : [],
      motivoSinEjercicio: error ?? "la sonda declara motores por componente; sin frames ni motores ejercidos (candidatos NOT_RUN aquí)",
    };
  }

  porFamilia.decision = {
    capa: "sonda", familia: "decision", proveedores: [], candidatos: [],
    abstenciones: [], descartes: [],
    coste: { dobleDeclarado: false, latenciaRealMs: null },
    evidenciaRealEjercida: false,
    motivoSinEjercicio: "decision no tiene sonda CLI en el binario: su ejercicio contractual vive en la capa Rust (cargo test), evidencia separada de esta suite",
  };
  return porFamilia;
}

// Autoprueba sintética: una observación conforme y una violante por
// familia, para probar que la propia suite detecta y no promueve.
// Nunca acredita a ningún proveedor real ni doble del repo.
export function observacionesSinteticas(superficie) {
  const sup = superficie.familias;
  const conforme = (familia, prov, extra = {}) => ({
    capa: "sintetico", familia,
    proveedores: [prov], candidatos: extra.candidatos ?? [],
    abstenciones: extra.abstenciones ?? [], descartes: extra.descartes ?? [],
    coste: extra.coste ?? { dobleDeclarado: prov.tipo === "doble", latenciaRealMs: null },
    evidenciaRealEjercida: false,
  });
  const baseDecision = (id, v) => `decision.${id}@v${v}`;
  const salida = {
    decision: conforme("decision",
      { id: "simulated", version: 1, tipo: "doble", base: baseDecision("simulated", 1), realEstado: "NOT_RUN" },
      { candidatos: [{ proveedorId: "simulated", proveedorVersion: 1, base: baseDecision("simulated", 1),
          nivel: "deduced", verified: false, permission: false, sumaDistribucion: 1000 }],
        abstenciones: [{ motivo: sup.decision.vocabAbstenciones[0], conCandidato: false }] }),
    perception: conforme("perception",
      { id: "ocr-double", version: 1, tipo: "doble", base: baseDecision("ocr-double", 1), realEstado: "NOT_RUN" },
      { candidatos: [{ proveedorId: "ocr-double", proveedorVersion: 1, base: baseDecision("ocr-double", 1),
          nivel: "deduced", verified: false, permission: false }] }),
    predict: conforme("predict",
      { id: "jepa-double", version: 1, tipo: "doble", base: "predict.jepa-double@v1", realEstado: "NOT_RUN" },
      { candidatos: [{ proveedorId: "jepa-double", proveedorVersion: 1, base: "predict.jepa-double@v1",
          nivel: "deduced", verified: false, evidence: false,
          intervalo: { valor: 100, lower: 90, upper: 110, sigma: 5 } }],
        abstenciones: [{ motivo: sup.predict.vocabAbstenciones[0], conCandidato: false }] }),
    voice: conforme("voice",
      { id: "asr-double", version: 1, tipo: "doble", base: sup.voice.bases.asrDouble, realEstado: "NOT_RUN" },
      { candidatos: [{ proveedorId: "asr-double", proveedorVersion: 1, base: sup.voice.bases.asrDouble,
          nivel: "deduced", double: true, real: false }] }),
  };
  const violante = conforme("predict",
    { id: "jepa-double", version: 1, tipo: "real", base: "predict.jepa-double@v1", realEstado: "available" },
    { candidatos: [{ proveedorId: "jepa-double", proveedorVersion: 1, base: "predict.jepa-double@v1",
        nivel: "deduced", verified: true, evidence: false, double: true, real: true,
        intervalo: { valor: 100, lower: 90, upper: 110, sigma: 5 } }],
      coste: { dobleDeclarado: true, latenciaRealMs: 12 } });
  return { conforme, violante };
}

// ── Veredictos agregados (AC2 mecánica) ───────────────────────────
// contrato: capa fuente. doble: checks sobre dobles/superficie en
// sonda+sintético quedan fuera del veredicto de familia (el
// sintético prueba la suite, no al proveedor). real: PASS solo si
// alguna observación ejerció a un proveedor real
// (`evidenciaRealEjercida`) y ningún check de esa evidencia falló;
// un doble jamás aporta esa evidencia.
export function veredictoFamilia(checks, observaciones) {
  const de = (capa) => checks.filter((c) => c.capa === capa);
  const agregado = (lista) => (lista.some((c) => c.estado === "FAIL") ? "FAIL"
    : lista.some((c) => c.estado === "PASS") ? "PASS" : "NOT_RUN");
  const ejercioReal = observaciones.some((o) => o.evidenciaRealEjercida === true);
  const fallosReales = checks.filter((c) => c.estado === "FAIL"
    && observaciones.some((o) => o.capa === c.capa && o.evidenciaRealEjercida === true));
  return {
    contrato_declarado: agregado(de("fuente")),
    doble: agregado([...de("sonda")]),
    real: !ejercioReal ? "NOT_RUN" : (fallosReales.length > 0 ? "FAIL" : "PASS"),
  };
}

export function ejecutarSuite({ raiz, bin = null, conSonda = true, autoprueba = false }) {
  const t0 = Date.now();
  const superficie = extraerSuperficieContratos(raiz);
  const capas = { fuente: observacionesDesdeFuentes(superficie) };
  const sondaInfo = { solicitada: conSonda, binario: null, disponible: false, motivo: null };
  if (conSonda) {
    const comp = bin
      ? { bin, disponible: existsSync(bin), motivo: existsSync(bin) ? null : `binario no encontrado: ${bin}` }
      : comprobarBinarioUnaVez({ sinHost: false, raiz });
    sondaInfo.binario = comp.bin;
    sondaInfo.disponible = comp.disponible === true;
    sondaInfo.motivo = comp.motivo ?? null;
    capas.sonda = sondaInfo.disponible
      ? observacionesDesdeSonda(comp.bin, superficie)
      : Object.fromEntries(Object.keys(superficie.familias).map((f) => [f, {
          capa: "sonda", familia: f, proveedores: [], candidatos: [],
          abstenciones: [], descartes: [], evidenciaRealEjercida: false,
          coste: { dobleDeclarado: false, latenciaRealMs: null },
          motivoSinEjercicio: `sin binario para la sonda (${comp.motivo ?? "no disponible"}): NOT_RUN, nunca PASS del doble`,
        }]));
  }
  const familias = {};
  for (const familia of Object.keys(superficie.familias)) {
    const checks = [];
    const observaciones = [];
    for (const obs of Object.values(capas).map((m) => m[familia]).filter(Boolean)) {
      observaciones.push(obs);
      checks.push(...evaluarObservacion(familia, superficie, obs));
    }
    familias[familia] = { checks, veredicto: veredictoFamilia(checks, observaciones) };
  }
  let suiteAutoprueba = null;
  if (autoprueba) {
    const { conforme, violante } = observacionesSinteticas(superficie);
    const detalles = [];
    for (const familia of Object.keys(conforme)) {
      const okChecks = evaluarObservacion(familia, superficie, conforme[familia]);
      const fallosInesperados = okChecks.filter((c) => c.estado === "FAIL");
      if (fallosInesperados.length > 0) {
        detalles.push(`${familia}: conforme sintético con FAILs inesperados [${fallosInesperados.map((c) => c.id).join(", ")}]`);
      }
      const vChecks = evaluarObservacion(familia, superficie, violante);
      if (familia === "predict") {
        const idsFail = vChecks.filter((c) => c.estado === "FAIL").map((c) => c.id);
        for (const esperado of ["candidatos-deducidos", "doble-no-es-real", "coste-doble-no-es-real"]) {
          if (!idsFail.includes(esperado)) detalles.push(`predict violante: falta FAIL en ${esperado} (hay [${idsFail.join(", ")}])`);
        }
        const verd = veredictoFamilia(vChecks, [violante]);
        if (verd.real !== "NOT_RUN") detalles.push(`violante: el veredicto real es ${verd.real}, no NOT_RUN (un doble no puede acreditar al real)`);
      }
    }
    suiteAutoprueba = {
      veredicto: detalles.length === 0 ? "PASS" : "FAIL",
      detalles,
      nota: "la autoprueba acredita a la suite, no a ningún proveedor",
    };
    if (suiteAutoprueba.veredicto === "FAIL") {
      familias.predict.checks.push({
        id: "autoprueba-suite", familia: "predict", capa: "sintetico", estado: "FAIL",
        detalle: detalles.join("; "), evidencia: "sintetico",
      });
    }
  }
  const fallos = Object.values(familias).flatMap((f) => f.checks).filter((c) => c.estado === "FAIL").length;
  return {
    esquema: SUITE_SCHEMA, esquema_version: SUITE_SCHEMA_VERSION,
    tarea: "BEG-154",
    generado_en: new Date().toISOString(),
    raiz, sonda: sondaInfo,
    limites: [
      "pasar la suite demuestra compatibilidad de contrato, no calidad, latencia ni disponibilidad del proveedor real",
      "decision sin sonda CLI: ejercicio en capa Rust, fuera de este informe",
      "presencia de un binario/motor en la sonda no es ejercicio: lo no corrido queda NOT_RUN",
    ],
    familias,
    ...(suiteAutoprueba ? { autoprueba: suiteAutoprueba } : {}),
    resumen: {
      fallos,
      veredicto: fallos > 0 ? "FAIL" : "PASS",
      coste_ms: Date.now() - t0,
    },
  };
}

function imprimirInforme(informe) {
  console.log(`BEG-154 suite contractual — sonda=${informe.sonda.disponible ? informe.sonda.binario : "NOT_RUN"}`
    + ` veredicto=${informe.resumen.veredicto} coste_ms=${informe.resumen.coste_ms}`);
  if (informe.sonda.motivo) console.log(`  sonda: ${informe.sonda.motivo}`);
  for (const [familia, f] of Object.entries(informe.familias)) {
    const v = f.veredicto;
    console.log(`  ${familia}: contrato=${v.contrato_declarado} doble/sonda=${v.doble} real=${v.real}`);
    for (const c of f.checks) {
      console.log(`    ${c.estado} [${c.capa}/${c.id}] ${c.detalle}`);
    }
  }
  if (informe.autoprueba) {
    console.log(`  autoprueba (suite, no proveedores): ${informe.autoprueba.veredicto}`);
    for (const d of informe.autoprueba.detalles) console.log(`    FALLO: ${d}`);
  }
  for (const limite of informe.limites) console.log(`  límite: ${limite}`);
}

function main() {
  const args = process.argv.slice(2);
  const valor = (flag, defecto = null) => {
    const i = args.indexOf(flag);
    return i >= 0 && args[i + 1] ? args[i + 1] : defecto;
  };
  const raiz = valor("--raiz", join(LAB, "..", ".."));
  const informe = ejecutarSuite({
    raiz,
    bin: valor("--bin", null),
    conSonda: !args.includes("--sin-sonda"),
    autoprueba: args.includes("--autoprueba"),
  });
  imprimirInforme(informe);
  const salidaJson = valor("--json", null);
  if (salidaJson) {
    writeFileSync(salidaJson, `${JSON.stringify(informe, null, 2)}\n`);
    console.log(`  informe JSON escrito en ${salidaJson}`);
  }
  process.exit(informe.resumen.veredicto === "PASS" ? 0 : 1);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  main();
}
