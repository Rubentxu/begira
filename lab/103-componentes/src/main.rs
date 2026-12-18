//! BEG-103 — Laboratorio: enlace del mundo `begira:analyzer` con
//! dos componentes reales y contraste de tipos antes de ejecutar.
//!
//! Qué hace (ver `INFORME.md` para límites honestos):
//! 1. Lee `wit/analyzer.wit` del producto y deriva de él los tipos
//!    esperados (campos de `operation-sample` y `finding`, casos de
//!    `finding-code`, firmas de `contract-version` y `analyze`).
//! 2. Genera dos componentes reales (WAT + lift canónico escrito a
//!    mano; sin target `wasm32-wasip2` en esta máquina) que declaran
//!    la MISMA versión (1) pero registros `operation-sample`
//!    distintos: `duration-ms: u64` (compatible) frente a
//!    `duration-ms: string` (incompatible, con un `analyze` que
//!    atraparía si se ejecutara).
//! 3. Compila cada componente registrando la compilación APARTE
//!    (huella FNV-1a, bytes, ms) e inspecciona sus tipos exportados
//!    desde `Component::component_type()` —sin instanciar—
//!    contra el mundo esperado.
//! 4. El compatible se instancia y se ejecuta (versión y `analyze`);
//!    el incompatible recibe diagnóstico de tipo y NO se instancia
//!    ni se ejecuta regla alguna.
//! 5. Comprueba que los binarios generados coinciden byte a byte
//!    con las fixtures del producto
//!    (`tests/fixtures/wasm/component-*.wasm`, usadas por las
//!    pruebas de `src/wasmrules.rs`) y escribe `resultado.json`.
//!
//! Sale 0 solo si todo lo anterior se cumple; cualquier desviación
//! sale 1 con el informe impreso (nada se finge en verde).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use wasmtime::component::types::ComponentItem;
use wasmtime::component::{Component, Linker, Type, Val};
use wasmtime::{Config, Engine, Store};

const RULES_INSTANCE: &str = "begira:analyzer/rules@0.1.0";
const TYPES_INSTANCE: &str = "begira:analyzer/types@0.1.0";
const EMPTY_LIST_BODY: &str = "(i32.store (i32.const 1024) (i32.const 0)) \
    (i32.store offset=4 (i32.const 1024) (i32.const 0)) (i32.const 1024)";

/// Huella FNV-1a de 64 bits: espejo deliberado de
/// `wasmrules::complement_fingerprint` (mismo algoritmo, sin motor).
fn fingerprint(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Identificación por cabecera: espejo de
/// `wasmrules::identify_complement` (sin motor).
fn identify(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 8 || bytes[0..4] != [0x00, 0x61, 0x73, 0x6d] {
        return None;
    }
    match &bytes[4..8] {
        [0x01, 0x00, 0x00, 0x00] => Some("core_module"),
        [0x0d, 0x00, 0x01, 0x00] => Some("wit_component"),
        _ => None,
    }
}

/// Render estructural de un tipo del modelo de componentes, en la
/// misma notación que se deriva del WIT (`list<record{a: u64}>`…).
fn render(ty: &Type) -> String {
    match ty {
        Type::Bool => "bool".into(),
        Type::S8 => "s8".into(),
        Type::U8 => "u8".into(),
        Type::S16 => "s16".into(),
        Type::U16 => "u16".into(),
        Type::S32 => "s32".into(),
        Type::U32 => "u32".into(),
        Type::S64 => "s64".into(),
        Type::U64 => "u64".into(),
        Type::Float32 => "f32".into(),
        Type::Float64 => "f64".into(),
        Type::Char => "char".into(),
        Type::String => "string".into(),
        Type::List(list) => format!("list<{}>", render(&list.ty())),
        Type::Record(record) => {
            let fields: Vec<String> = record
                .fields()
                .map(|f| format!("{}: {}", f.name, render(&f.ty)))
                .collect();
            format!("record{{{}}}", fields.join(", "))
        }
        Type::Enum(en) => format!("enum{{{}}}", en.names().collect::<Vec<_>>().join("|")),
        other => format!("{other:?}"),
    }
}

/// Extrae de un WIT los campos `nombre: tipo` de un `record` dado.
fn wit_record_fields(wit: &str, record: &str) -> Vec<String> {
    let header = format!("record {record} {{");
    let Some(start) = wit.find(&header) else {
        return Vec::new();
    };
    let body = &wit[start + header.len()..];
    let Some(end) = body.find('}') else {
        return Vec::new();
    };
    body[..end]
        .lines()
        .map(str::trim)
        .filter(|line| line.contains(':'))
        .map(|line| line.trim_end_matches(',').trim().to_string())
        .collect()
}

/// Extrae los casos de un `enum` WIT dado (uno por línea).
fn wit_enum_cases(wit: &str, en: &str) -> Vec<String> {
    let header = format!("enum {en} {{");
    let Some(start) = wit.find(&header) else {
        return Vec::new();
    };
    let body = &wit[start + header.len()..];
    let Some(end) = body.find('}') else {
        return Vec::new();
    };
    body[..end]
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| line.trim_end_matches(',').trim().to_string())
        .collect()
}

/// Tipo esperado para un campo WIT: el enum de códigos se rinde
/// con sus casos; el resto de tipos coinciden literalmente.
fn expected_field_type(wit_type: &str, wit: &str) -> String {
    if wit_type == "finding-code" {
        format!("enum{{{}}}", wit_enum_cases(wit, "finding-code").join("|"))
    } else {
        wit_type.to_string()
    }
}

/// `list<record{f1: t1, f2: t2}>` esperado desde el WIT para un
/// registro: sustituye el tipo de `override_field` si se indica
/// (para construir el diagnóstico del caso incompatible).
fn expected_list_record(wit: &str, record: &str, override_field: Option<(&str, &str)>) -> String {
    let fields: Vec<String> = wit_record_fields(wit, record)
        .iter()
        .map(|field| {
            let (name, ty) = field.split_once(':').expect("campo WIT con `:`");
            let (name, ty) = (name.trim(), ty.trim());
            if let Some((want, replacement)) = override_field {
                if name == want {
                    return format!("{name}: {replacement}");
                }
            }
            format!("{name}: {}", expected_field_type(ty, wit))
        })
        .collect();
    format!("list<record{{{}}}>", fields.join(", "))
}

/// WAT del componente de laboratorio: núcleo core mínimo escrito a
/// mano (memoria, `realloc` de juguete, `v` y `a`) elevado con lift
/// canónico a las exportaciones del mundo. `duration_type` y `body`
/// son lo único que cambia entre el compatible y el incompatible.
/// El `realloc` devuelve siempre el búfer fijo de 8192 (o el puntero
/// recibido): suficiente para UNA llamada pequeña de laboratorio,
/// y así se declara en el informe — no es un asignador general.
fn component_wat(duration_type: &str, body: &str) -> String {
    format!(
        r#"(component
  (type $code (enum "slow-operation" "failed-operation"))
  (type $finding (record (field "code" $code) (field "operation" string) (field "duration-ms" u64)))
  (type $sample (record (field "operation" string) (field "duration-ms" {duration_type}) (field "failed" bool)))
  (core module $m
    (memory (export "memory") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) (if (result i32) (i32.eqz (local.get 0)) (then (i32.const 8192)) (else (local.get 0))))
    (func (export "v") (result i32) (i32.const 1))
    (func (export "a") (param i32 i32) (result i32) {body})
  )
  (core instance $i (instantiate $m))
  (func $version (result u32) (canon lift (core func $i "v")))
  (func $analyze (param "batch" (list $sample)) (result (list $finding))
    (canon lift (core func $i "a") (memory (core memory $i "memory")) (realloc (core func $i "realloc"))))
  (instance $types (export "finding-code" (type $code)) (export "finding" (type $finding)) (export "operation-sample" (type $sample)))
  (export "begira:analyzer/types@0.1.0" (instance $types))
  (instance $rules (export "contract-version" (func $version)) (export "analyze" (func $analyze)))
  (export "begira:analyzer/rules@0.1.0" (instance $rules))
)"#
    )
}

struct CaseReport {
    name: &'static str,
    kind: String,
    fingerprint: String,
    byte_len: usize,
    compile_ms: u64,
    fixture_match: bool,
    version_type: String,
    analyze_param_type: String,
    analyze_result_type: String,
    sample_record_type: String,
    verdict: &'static str,
    diagnostic: String,
    analyze_executed: bool,
    runtime_version: Option<u32>,
    findings_count: Option<usize>,
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Inspecciona los tipos exportados de un componente SIN
/// instanciarlo: devuelve (versión, param de analyze, resultado,
/// registro operation-sample) tal como los declara el binario.
fn inspect_types(
    engine: &Engine,
    component: &Component,
) -> (String, String, String, String) {
    let mut version = String::new();
    let mut param = String::new();
    let mut result = String::new();
    let mut sample = String::new();
    for (export_name, export) in component.component_type().exports(engine) {
        let ComponentItem::ComponentInstance(instance) = export.ty else {
            continue;
        };
        for (item_name, item) in instance.exports(engine) {
            match (export_name, item_name, item.ty) {
                (_, "contract-version", ComponentItem::ComponentFunc(f)) => {
                    let results: Vec<String> = f.results().map(|t| render(&t)).collect();
                    version = format!("() -> ({})", results.join(", "));
                }
                (_, "analyze", ComponentItem::ComponentFunc(f)) => {
                    let params: Vec<String> = f
                        .params()
                        .map(|(n, t)| format!("{n}: {}", render(&t)))
                        .collect();
                    let results: Vec<String> = f.results().map(|t| render(&t)).collect();
                    param = params.join(", ");
                    result = results.join(", ");
                }
                (TYPES_INSTANCE, "operation-sample", ComponentItem::Type(t)) => {
                    sample = render(&t);
                }
                _ => {}
            }
        }
    }
    (version, param, result, sample)
}

fn run_case(
    name: &'static str,
    duration_type: &str,
    body: &str,
    fixture: &Path,
    engine: &Engine,
    expected_param: &str,
    expected_result: &str,
    expected_sample: &str,
) -> Result<CaseReport, String> {
    let wat_text = component_wat(duration_type, body);
    let bytes = wat::parse_str(&wat_text).map_err(|e| format!("{name}: WAT inválido: {e}"))?;
    let kind = identify(&bytes)
        .ok_or_else(|| format!("{name}: cabecera no identificada"))?
        .to_string();
    let fixture_bytes =
        std::fs::read(fixture).map_err(|e| format!("{name}: leer fixture {}: {e}", fixture.display()))?;
    let fixture_match = fixture_bytes == bytes;

    // Compilación registrada aparte de la ejecución.
    let started = Instant::now();
    let component =
        Component::new(engine, &bytes).map_err(|e| format!("{name}: no compila: {e:#}"))?;
    let compile_ms = started.elapsed().as_millis() as u64;

    // Contraste de tipos del mundo SIN instanciar ni ejecutar.
    let (version_type, param_type, result_type, sample_type) = inspect_types(engine, &component);
    let param_found = param_type.strip_prefix("batch: ").unwrap_or(&param_type);
    let compatible =
        param_found == expected_param && result_type == expected_result && sample_type == expected_sample;

    let mut report = CaseReport {
        name,
        kind,
        fingerprint: fingerprint(&bytes),
        byte_len: bytes.len(),
        compile_ms,
        fixture_match,
        version_type: version_type.clone(),
        analyze_param_type: param_type.clone(),
        analyze_result_type: result_type.clone(),
        sample_record_type: sample_type.clone(),
        verdict: if compatible {
            "accepted"
        } else {
            "type_diagnostic"
        },
        diagnostic: String::new(),
        analyze_executed: false,
        runtime_version: None,
        findings_count: None,
    };
    if !compatible {
        report.diagnostic = format!(
            "analyze(batch: {expected_param}) -> ({expected_result}) esperado; \
             encontrado analyze({param_type}) -> ({result_type}); operation-sample esperado \
             {expected_sample}; encontrado {sample_type}"
        );
        return Ok(report);
    }

    // Compatible: ahora sí se instancia y se ejecuta la regla.
    let mut store = Store::new(engine, ());
    let linker = Linker::new(engine);
    let instance = linker
        .instantiate(&mut store, &component)
        .map_err(|e| format!("{name}: no instancia: {e:#}"))?;
    let rules = instance
        .get_export_index(&mut store, None, RULES_INSTANCE)
        .ok_or_else(|| format!("{name}: sin instancia {RULES_INSTANCE}"))?;
    let version_fn = instance
        .get_export_index(&mut store, Some(&rules), "contract-version")
        .and_then(|index| instance.get_func(&mut store, &index))
        .ok_or_else(|| format!("{name}: sin contract-version"))?;
    let mut version_out = vec![Val::Bool(false)];
    version_fn
        .call(&mut store, &[], &mut version_out)
        .map_err(|e| format!("{name}: contract-version atrapó: {e:#}"))?;
    report.runtime_version = match version_out.first() {
        Some(Val::U32(v)) => Some(*v),
        _ => None,
    };

    let analyze_fn = instance
        .get_export_index(&mut store, Some(&rules), "analyze")
        .and_then(|index| instance.get_func(&mut store, &index))
        .ok_or_else(|| format!("{name}: sin analyze"))?;
    let sample = Val::Record(vec![
        ("operation".into(), Val::String("alpha-slow".into())),
        ("duration-ms".into(), Val::U64(2500)),
        ("failed".into(), Val::Bool(false)),
    ]);
    let mut analyze_out = vec![Val::Bool(false)];
    analyze_fn
        .call(&mut store, &[Val::List(vec![sample])], &mut analyze_out)
        .map_err(|e| format!("{name}: analyze atrapó: {e:#}"))?;
    report.analyze_executed = true;
    report.findings_count = match analyze_out.first() {
        Some(Val::List(items)) => Some(items.len()),
        _ => None,
    };
    Ok(report)
}

fn case_json(report: &CaseReport) -> String {
    format!(
        concat!(
            "{{\"name\":{},\"kind\":{},\"fingerprint\":{},\"byte_len\":{},",
            "\"compile_ms\":{},\"fixture_match\":{},\"version_type\":{},",
            "\"analyze_param_type\":{},\"analyze_result_type\":{},",
            "\"operation_sample_type\":{},\"verdict\":{},\"diagnostic\":{},",
            "\"analyze_executed\":{},\"runtime_version\":{},\"findings_count\":{}}}"
        ),
        json_string(report.name),
        json_string(&report.kind),
        json_string(&report.fingerprint),
        report.byte_len,
        report.compile_ms,
        report.fixture_match,
        json_string(&report.version_type),
        json_string(&report.analyze_param_type),
        json_string(&report.analyze_result_type),
        json_string(&report.sample_record_type),
        json_string(report.verdict),
        json_string(&report.diagnostic),
        report.analyze_executed,
        report
            .runtime_version
            .map_or_else(|| "null".into(), |v| v.to_string()),
        report
            .findings_count
            .map_or_else(|| "null".into(), |v| v.to_string()),
    )
}

fn main() -> ExitCode {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let wit_path = manifest.join("../../wit/analyzer.wit");
    let fixtures = manifest.join("../../tests/fixtures/wasm");
    let mut failures: Vec<String> = Vec::new();

    let wit = match std::fs::read_to_string(&wit_path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("no se puede leer {}: {e}", wit_path.display());
            return ExitCode::from(1);
        }
    };
    // El mundo esperado se deriva del WIT del producto, no de una
    // segunda transcripción manual dentro del laboratorio.
    for needle in [
        "package begira:analyzer@0.1.0;",
        "contract-version: func() -> u32;",
        "analyze: func(batch: list<operation-sample>) -> list<finding>;",
        "world analyzer {",
    ] {
        if !wit.contains(needle) {
            failures.push(format!("wit/analyzer.wit no declara `{needle}`"));
        }
    }
    let expected_param = expected_list_record(&wit, "operation-sample", None);
    let expected_result = expected_list_record(&wit, "finding", None);
    let expected_sample = format!(
        "record{{{}}}",
        expected_param
            .trim_start_matches("list<record{")
            .trim_end_matches("}>")
    );

    let engine = match Engine::new(
        Config::new()
            .wasm_component_model(true)
            .cranelift_opt_level(wasmtime::OptLevel::Speed),
    ) {
        Ok(engine) => engine,
        Err(e) => {
            eprintln!("engine: {e:#}");
            return ExitCode::from(1);
        }
    };

    let cases = [
        (
            "compatible",
            "u64",
            EMPTY_LIST_BODY,
            fixtures.join("component-compatible.wasm"),
        ),
        (
            "incompatible",
            "string",
            "unreachable",
            fixtures.join("component-incompatible.wasm"),
        ),
    ];
    let mut reports: Vec<CaseReport> = Vec::new();
    for (name, duration_type, body, fixture) in cases {
        match run_case(
            name,
            duration_type,
            body,
            &fixture,
            &engine,
            &expected_param,
            &expected_result,
            &expected_sample,
        ) {
            Ok(report) => reports.push(report),
            Err(e) => failures.push(e),
        }
    }

    // Veredictos exigidos por BEG-103 (AC2/AC3).
    let by_name = |name: &str| reports.iter().find(|r| r.name == name);
    match (by_name("compatible"), by_name("incompatible")) {
        (Some(compat), Some(incompat)) => {
            if compat.kind != "wit_component" || incompat.kind != "wit_component" {
                failures.push("ambos casos deben identificarse como wit_component".into());
            }
            if compat.fingerprint == incompat.fingerprint {
                failures.push("las huellas deben diferir (binarios distintos)".into());
            }
            if !compat.fixture_match || !incompat.fixture_match {
                failures.push(
                    "los binarios deben coincidir con las fixtures del producto".into(),
                );
            }
            if compat.version_type != incompat.version_type {
                failures.push(format!(
                    "misma versión declarada en tipos: {} frente a {}",
                    compat.version_type, incompat.version_type
                ));
            }
            if compat.verdict != "accepted" || !compat.analyze_executed {
                failures.push("el compatible debe aceptarse y ejecutar analyze".into());
            }
            if compat.runtime_version != Some(1) {
                failures.push(format!(
                    "el compatible debe declarar versión 1 en runtime; declarado {:?}",
                    compat.runtime_version
                ));
            }
            if compat.findings_count != Some(0) {
                failures.push(format!(
                    "el analyze del laboratorio devuelve lista vacía; hallazgos {:?}",
                    compat.findings_count
                ));
            }
            if incompat.verdict != "type_diagnostic" || incompat.analyze_executed {
                failures.push(
                    "el incompatible debe recibir diagnóstico de tipo SIN ejecutar analyze"
                        .into(),
                );
            }
            if incompat.diagnostic.is_empty() || !incompat.diagnostic.contains("duration-ms") {
                failures.push(format!(
                    "el diagnóstico debe nombrar el campo divergente: {}",
                    incompat.diagnostic
                ));
            }
        }
        _ => failures.push("faltan casos en el informe".into()),
    }

    let cases_json: Vec<String> = reports.iter().map(case_json).collect();
    let report = format!(
        concat!(
            "{{\"task\":\"BEG-103\",\"lab\":\"lab/103-componentes\",",
            "\"world\":{world},\"expected_analyze_param\":{param},",
            "\"expected_analyze_result\":{result},\"cases\":[{cases}],",
            "\"environment\":{{\"product_wasmtime_pinned\":\"46.0.3\",",
            "\"product_component_model\":\"not_enabled (crate wasmtime-internal-component-macro \
             46.0.3 absent from offline cache)\",",
            "\"lab_wasmtime\":\"48.0.11 (offline cache)\",",
            "\"guest\":\"hand-written WAT + canon lift (no wasm32-wasip2 target installed)\",",
            "\"core_inside_component\":\"hand-written WAT aux (fixed 8192 realloc buffer)\"}},",
            "\"ok\":{ok},\"failures\":[{failures}]}}"
        ),
        world = json_string(RULES_INSTANCE),
        param = json_string(&expected_param),
        result = json_string(&expected_result),
        cases = cases_json.join(","),
        ok = failures.is_empty(),
        failures = failures
            .iter()
            .map(|f| json_string(f))
            .collect::<Vec<_>>()
            .join(","),
    );
    println!("{report}");
    let out_path = manifest.join("resultado.json");
    if let Err(e) = std::fs::write(&out_path, format!("{report}\n")) {
        eprintln!("no se puede escribir {}: {e}", out_path.display());
        return ExitCode::from(1);
    }
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        for failure in &failures {
            eprintln!("FALLO: {failure}");
        }
        ExitCode::from(1)
    }
}
