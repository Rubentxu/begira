//! BEG-038 — Medidor del ensayo: equivalencia, adversos y bancos
//! mismo-lote (local vs wRPC por socket Unix), en este equipo.
//!
//! Orquesta procesos reales: lanza `beg038-servidor` en sockets Unix
//! de un tmpdir de ensayo, ejerce el consumidor externo
//! (`beg038-cliente` como subproceso y `ClienteRemoto` en este
//! proceso), ejecuta los casos adversos obligatorios (corte a mitad
//! de lote, versión incompatible, límite de tamaño) y mide latencia
//! local vs remota sobre los MISMOS lotes. Imprime el informe por
//! stdout (sección a sección, en Markdown) y sale != 0 si alguna
//! comprobación falla. No toca rutas ni protocolos del Begira real.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use begira_lab_038_wrpc::bindings;
use begira_lab_038_wrpc::clipping;
use begira_lab_038_wrpc::{
    batch_a_tipado, cargar_coleccion, ClienteRemoto, ErrorRemoto, VERSION_ESPERADA,
};

use bindings::begira_lab::analyzer::types::{AnalyzeError, Measurement};

const TIMEOUT: Duration = Duration::from_secs(15);

struct ServidorHijo(Child);

impl Drop for ServidorHijo {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn exe_hermano(nombre: &str) -> PathBuf {
    let exe = std::env::current_exe().expect("exe propio");
    exe.parent().expect("dir del exe").join(nombre)
}

fn lanzar_servidor(
    socket: &Path,
    conteo: &Path,
    extra: &[&str],
) -> anyhow::Result<ServidorHijo> {
    if socket.exists() {
        std::fs::remove_file(socket)?;
    }
    let hijo = Command::new(exe_hermano("beg038-servidor"))
        .arg("--socket")
        .arg(socket)
        .arg("--conteo")
        .arg(conteo)
        .args(extra)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()?;
    let mut hijo = ServidorHijo(hijo);
    let inicio = Instant::now();
    while !socket.exists() {
        if let Some(estado) = hijo.0.try_wait()? {
            anyhow::bail!("servidor terminó pronto: {estado}");
        }
        if inicio.elapsed() > TIMEOUT {
            anyhow::bail!("socket {socket:?} nunca apareció");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(hijo)
}

fn contar_lineas(ruta: &Path, que: &str) -> usize {
    std::fs::read_to_string(ruta)
        .map(|s| s.lines().filter(|l| *l == que).count())
        .unwrap_or(0)
}

fn rss_kb(pid: u32) -> Option<u64> {
    let estado = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    estado.lines().find_map(|l| {
        l.strip_prefix("VmRSS:")
            .and_then(|r| r.trim().trim_end_matches(" kB").trim().parse().ok())
    })
}

fn resumir(mut muestras: Vec<Duration>) -> (f64, f64, f64) {
    muestras.sort();
    let n = muestras.len();
    let en_us = |d: Duration| d.as_secs_f64() * 1e6;
    let mediana = en_us(muestras[n / 2]);
    let p95 = en_us(muestras[(n as f64 * 0.95) as usize]);
    let media = muestras.iter().map(|d| en_us(*d)).sum::<f64>() / n as f64;
    (mediana, p95, media)
}

/// Línea X de rechazo, con el mismo formato que declara el
/// invitado WASM y comprueba la prueba nativa sobre la colección.
fn linea_rechazo(error: &clipping::ClipError) -> String {
    let reason: String = error
        .to_string()
        .chars()
        .filter(|c| *c != '\t' && *c != '\n')
        .collect();
    format!("X\t{}\t{reason}\n", error.kind())
}

/// Lote grande válido: 4096 entradas (el límite del contrato) con
/// veredictos mezclados. Devuelve (cable TSV, lote parseado).
fn lote_grande() -> (String, clipping::Batch) {
    let mut cable = String::from("H\tev-grande\tcomplete\n");
    for seq in 1u64..=4096 {
        if seq % 3 == 0 {
            cable.push_str(&format!(
                "E\t{seq}\tobj-{seq:04}\t-\t-\t-\t100000\tpx\t1000\n"
            ));
        } else if seq % 3 == 1 {
            cable.push_str(&format!(
                "E\t{seq}\tobj-{seq:04}\t150000\tpx\t1000\t100000\tpx\t1000\n"
            ));
        } else {
            cable.push_str(&format!(
                "E\t{seq}\tobj-{seq:04}\t50000\tpx\t1000\t100000\tpx\t1000\n"
            ));
        }
    }
    let lote = clipping::parse_wire(&cable).expect("lote grande válido");
    (cable, lote)
}

fn ejecutar_cliente(socket: &Path, lote: &Path) -> std::process::Output {
    Command::new(exe_hermano("beg038-cliente"))
        .arg("--socket")
        .arg(socket)
        .arg("--lote")
        .arg(lote)
        .output()
        .expect("ejecutar beg038-cliente")
}

struct Informe {
    fallos: Vec<String>,
}

impl Informe {
    fn comprobar(&mut self, nombre: &str, ok: bool, detalle: &str) {
        println!("- [{}] {nombre} — {detalle}", if ok { "OK" } else { "FALLO" });
        if !ok {
            self.fallos.push(nombre.to_string());
        }
    }
}

#[tokio::main]
async fn main() {
    let codigo = match ejecutar().await {
        Ok(informe) => {
            if informe.fallos.is_empty() {
                println!("\n## Resultado\n\nSin fallos: todas las comprobaciones del ensayo pasaron.");
                0
            } else {
                println!("\n## Resultado\n\nFALLOS: {}", informe.fallos.join(", "));
                1
            }
        }
        Err(e) => {
            eprintln!("beg038-medir: error fatal: {e:#}");
            2
        }
    };
    std::process::exit(codigo);
}

async fn ejecutar() -> anyhow::Result<Informe> {
    let mut informe = Informe { fallos: Vec::new() };
    let rss_base = rss_kb(std::process::id()).unwrap_or(0);

    let dir = std::env::temp_dir().join(format!("begira038-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let socket = dir.join("analizador.sock");
    let conteo = dir.join("conteo.txt");
    let _servidor = lanzar_servidor(&socket, &conteo, &[])?;
    let pid_servidor = _servidor.0.id();

    println!("## Entorno");
    println!("\n- Equipo: `{}`", comando("uname", &["-srmo"]));
    println!("- Rust: `{}`", comando("rustc", &["--version"]));
    println!("- RSS del medidor antes de lanzar el servidor: {rss_base} KiB");

    // ---- 1. Equivalencia: matriz dorada completa por wRPC -------
    println!("\n## 1. Equivalencia con el contrato local (matriz dorada)");
    let mut cliente =
        ClienteRemoto::conectar(&socket, VERSION_ESPERADA).await?;
    // Colección versionada única (BEG-070): el lector vigente de
    // producción, sin copia paralela en el laboratorio. Los
    // casos válidos cruzan por wRPC; los inválidos no tienen
    // lote que enviar (el parser vigente los rechaza antes) y
    // su veredicto es el rechazo local, contrastado aquí con la
    // línea X ESPERADO de la colección, como en nativo.
    let casos = cargar_coleccion().map_err(anyhow::Error::msg)?;
    let mut equivalentes = 0;
    let mut rechazados = 0;
    for caso in &casos {
        if caso.valid {
            let lote = clipping::parse_wire(&caso.wire).expect("caso válido");
            let remoto = tokio::time::timeout(
                TIMEOUT,
                cliente.analizar_tipado(&batch_a_tipado(&lote)),
            )
            .await;
            let ok = matches!(&remoto, Ok(Ok(tsv)) if tsv == &caso.expected);
            if ok {
                equivalentes += 1;
            } else {
                println!("  FALLO caso {}: {remoto:?}", caso.name);
            }
        } else {
            let ok = match clipping::evaluate_wire(&caso.wire) {
                Err(e) => linea_rechazo(&e) == caso.expected,
                Ok(_) => false,
            };
            if ok {
                equivalentes += 1;
                rechazados += 1;
            } else {
                println!("  FALLO caso {}: rechazo distinto al esperado", caso.name);
            }
        }
    }
    let n_validos = casos.iter().filter(|c| c.valid).count();
    informe.comprobar(
        "colección v1 por wRPC (válidos) y rechazo local (inválidos)",
        equivalentes == casos.len(),
        &format!(
            "{equivalentes}/{} casos ({n_validos} válidos con TSV idéntico por wRPC, {rechazados} inválidos rechazados como en nativo)",
            casos.len()
        ),
    );

    // Consumidor externo como proceso independiente (subproceso).
    let lote_desorden = dir.join("desorden.tsv");
    let caso_desorden = casos
        .iter()
        .find(|c| c.name == "desorden")
        .expect("caso desorden en la colección");
    std::fs::write(&lote_desorden, &caso_desorden.wire)?;
    let salida = ejecutar_cliente(&socket, &lote_desorden);
    let stdout = String::from_utf8_lossy(&salida.stdout).to_string();
    informe.comprobar(
        "consumidor externo (subproceso beg038-cliente)",
        salida.status.success() && stdout == caso_desorden.expected,
        &format!(
            "exit {} y stdout {} al esperado",
            salida.status.code().unwrap_or(-1),
            if stdout == caso_desorden.expected { "idéntico" } else { "distinto" }
        ),
    );

    // ---- 2. Adverso: límite de tamaño y lote inválido ------------
    println!("\n## 2. Casos adversos: tamaño e inválido (sin romper la conexión)");
    // Lote tipado con 4097 entradas: el parser local también lo
    // rechaza; aquí se construye el tipado a mano para probar que
    // el SERVIDOR lo rechaza por su cuenta (defensa en profundidad).
    let mut grande_tipado = batch_a_tipado(&lote_grande().1);
    grande_tipado.entries.push(grande_tipado.entries[0].clone());
    let r = cliente.analizar_tipado(&grande_tipado).await;
    informe.comprobar(
        "lote sobre el límite (4097 > 4096)",
        matches!(r, Err(ErrorRemoto::Servidor(AnalyzeError::TooLarge))),
        &format!("respuesta: {r:?}")
            .chars()
            .take(110)
            .collect::<String>(),
    );
    // Unidad fuera del vocabulario en el tipado: rechazo declarado.
    let mut invalido = batch_a_tipado(&clipping::parse_wire(&caso_desorden.wire).unwrap());
    invalido.entries[0].measured = Some(Measurement {
        width_milli: 1,
        units: "yd".to_string(),
        scale_permille: 1000,
    });
    let r = cliente.analizar_tipado(&invalido).await;
    informe.comprobar(
        "unidad fuera del vocabulario ('yd')",
        matches!(
            r,
            Err(ErrorRemoto::Servidor(AnalyzeError::InvalidBatch))
        ),
        &format!("respuesta: {r:?}")
            .chars()
            .take(110)
            .collect::<String>(),
    );
    // La misma conexión sigue sirviendo tras los rechazos.
    let lote_ok = clipping::parse_wire(&caso_desorden.wire).unwrap();
    let r = cliente.analizar_tipado(&batch_a_tipado(&lote_ok)).await;
    informe.comprobar(
        "la conexión sobrevive a los rechazos",
        matches!(&r, Ok(tsv) if *tsv == caso_desorden.expected),
        "tercer analyze en la misma conexión correcto",
    );
    drop(cliente);

    // ---- 3. Adverso: versión incompatible ------------------------
    println!("\n## 3. Caso adverso: versión incompatible");
    let socket_v2 = dir.join("analizador-v2.sock");
    let conteo_v2 = dir.join("conteo-v2.txt");
    let _servidor_v2 = lanzar_servidor(&socket_v2, &conteo_v2, &["--version", "2"])?;
    let salida = ejecutar_cliente(&socket_v2, &lote_desorden);
    let stderr = String::from_utf8_lossy(&salida.stderr).to_string();
    let (n_version, n_analyze) = (
        contar_lineas(&conteo_v2, "version"),
        contar_lineas(&conteo_v2, "analyze"),
    );
    informe.comprobar(
        "negociación de versión (servidor v2, cliente espera v1)",
        salida.status.code() == Some(2)
            && stderr.contains("error_version_incompatible")
            && salida.stdout.is_empty()
            && n_analyze == 0
            && n_version >= 1,
        &format!(
            "exit {:?}, conteo version={n_version} analyze={n_analyze} (analyze jamás invocado)",
            salida.status.code()
        ),
    );
    drop(_servidor_v2);

    // ---- 4. Adverso: corte de conexión a mitad de lote -----------
    println!("\n## 4. Caso adverso: corte de conexión a mitad de lote");
    let socket_corte = dir.join("analizador-corte.sock");
    let conteo_corte = dir.join("conteo-corte.txt");
    let mut servidor_corte =
        lanzar_servidor(&socket_corte, &conteo_corte, &["--salir-en-analyze", "1"])?;
    let salida = ejecutar_cliente(&socket_corte, &lote_desorden);
    let stderr = String::from_utf8_lossy(&salida.stderr).to_string();
    let murio = servidor_corte.0.try_wait()?.is_some();
    informe.comprobar(
        "corte en analyze: sin resumen, error de transporte",
        !salida.status.success()
            && salida.stdout.is_empty()
            && stderr.contains("error_transporte")
            && murio,
        &format!(
            "exit {:?}, servidor muerto: {murio}, stdout vacío: {}",
            salida.status.code(),
            salida.stdout.is_empty()
        ),
    );
    drop(servidor_corte);
    // Reintento contra un servidor nuevo: exactamente UN resumen
    // llega al llamador; `analyze` es puro (sin efectos que
    // duplicar: el conteo muestra invocaciones, no efectos).
    let _servidor_reintento = lanzar_servidor(&socket_corte, &conteo_corte, &[])?;
    let salida = ejecutar_cliente(&socket_corte, &lote_desorden);
    let stdout = String::from_utf8_lossy(&salida.stdout).to_string();
    let n_analyze_total = contar_lineas(&conteo_corte, "analyze");
    informe.comprobar(
        "reintento tras corte: un solo resumen, sin efectos duplicados",
        salida.status.success()
            && stdout == caso_desorden.expected
            && n_analyze_total == 2,
        &format!(
            "resumen único correcto; invocaciones analyze en el conteo: {n_analyze_total} (2 = corte + reintento; la función es pura, sin efectos persistidos)"
        ),
    );
    drop(_servidor_reintento);

    // ---- 5. Bancos mismo-lote ------------------------------------
    println!("\n## 5. Bancos mismo-lote: local vs wRPC (socket Unix)");
    let (cable_grande, lote_grande) = lote_grande();
    let lote_pequeno = clipping::parse_wire(&caso_desorden.wire).unwrap();
    println!(
        "\n- Lote pequeño (caso desorden): {} entradas; lote grande: {} entradas ({} bytes de cable TSV)",
        lote_pequeno.entries.len(),
        lote_grande.entries.len(),
        cable_grande.len()
    );
    let mut cliente_banco = ClienteRemoto::conectar(&socket, VERSION_ESPERADA).await?;
    banco(
        &mut informe,
        "pequeño",
        &lote_pequeno,
        &mut cliente_banco,
        2_000,
        20_000,
    )
    .await;
    banco(
        &mut informe,
        "grande (4096 entradas)",
        &lote_grande,
        &mut cliente_banco,
        300,
        2_000,
    )
    .await;

    // Coste de conexión nueva por llamada (incluye negociación de
    // versión): la otra forma de consumir sin reutilizar conexión.
    let mut muestras_conexion = Vec::new();
    for _ in 0..100 {
        let inicio = Instant::now();
        let mut c = ClienteRemoto::conectar(&socket, VERSION_ESPERADA).await?;
        let _ = c
            .analizar_tipado(&batch_a_tipado(&lote_pequeno))
            .await?;
        muestras_conexion.push(inicio.elapsed());
    }
    let (med, p95, media) = resumir(muestras_conexion);
    println!(
        "\n- wRPC con conexión nueva por llamada (lote pequeño, n=100): mediana {med:.1} µs, p95 {p95:.1} µs, media {media:.1} µs"
    );
    drop(cliente_banco);

    // ---- 6. Memoria y tamaños ------------------------------------
    println!("\n## 6. Memoria (RSS) y tamaños");
    let rss_medir = rss_kb(std::process::id()).unwrap_or(0);
    let rss_servidor = rss_kb(pid_servidor).unwrap_or(0);
    println!("\n- RSS medidor (con cliente wRPC ya ejercido): {rss_medir} KiB (base antes del servidor: {rss_base} KiB)");
    println!("- RSS servidor wRPC tras los bancos: {rss_servidor} KiB (pid {pid_servidor})");
    for nombre in ["beg038-servidor", "beg038-cliente", "beg038-medir"] {
        let ruta = exe_hermano(nombre);
        let bytes = std::fs::metadata(&ruta).map(|m| m.len()).unwrap_or(0);
        println!("- Binario {nombre}: {bytes} bytes");
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(informe)
}

fn comando(programa: &str, args: &[&str]) -> String {
    Command::new(programa)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|_| "desconocido".to_string())
}

/// Banco mismo-lote: local = `evaluate` + `render_tsv` (lote ya
/// parseado); remoto = enviar el lote tipado (ya construido) por la
/// conexión reutilizada y renderizar el resumen recibido. El parseo
/// del cable es idéntico en ambos caminos y se mide aparte si hace
/// falta; aquí se compara el coste de EVALUAR y cruzar el proceso.
async fn banco(
    informe: &mut Informe,
    etiqueta: &str,
    lote: &clipping::Batch,
    cliente: &mut ClienteRemoto,
    n_remoto: usize,
    n_local: usize,
) {
    let tipado = batch_a_tipado(lote);
    // Calentamiento.
    for _ in 0..20 {
        let _ = clipping::render_tsv(&clipping::evaluate(lote));
        let _ = cliente.analizar_tipado(&tipado).await;
    }
    let mut locales = Vec::with_capacity(n_local);
    for _ in 0..n_local {
        let inicio = Instant::now();
        let texto = clipping::render_tsv(&clipping::evaluate(lote));
        locales.push(inicio.elapsed());
        std::hint::black_box(texto.len());
    }
    let mut remotas = Vec::with_capacity(n_remoto);
    for _ in 0..n_remoto {
        let inicio = Instant::now();
        let texto = cliente.analizar_tipado(&tipado).await;
        remotas.push(inicio.elapsed());
        debug_assert!(texto.is_ok());
    }
    let (med_l, p95_l, media_l) = resumir(locales);
    let (med_r, p95_r, media_r) = resumir(remotas);
    println!(
        "\n- Lote {etiqueta}: LOCAL (n={n_local}) mediana {med_l:.1} µs, p95 {p95_l:.1} µs, media {media_l:.1} µs"
    );
    println!(
        "  wRPC-UDS reutilizando conexión (n={n_remoto}) mediana {med_r:.1} µs, p95 {p95_r:.1} µs, media {media_r:.1} µs  (×{:.1} sobre la mediana local)",
        med_r / med_l.max(0.001)
    );
    informe.comprobar(
        &format!("banco lote {etiqueta}"),
        med_l.is_finite() && med_r.is_finite(),
        "mediciones completadas en este equipo",
    );
}
