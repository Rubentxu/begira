//! Voz local e interrupción (BEG-133): VAD, reconocimiento
//! incremental y síntesis opcional, otra superficie de la
//! guía (BEG-131) con la cancelación ya entregada.
//!
//! La voz no es un canal nuevo de autoridad: es otra forma
//! de que la persona hable sobre la misma guía. Cuando el
//! VAD detecta habla mientras una respuesta se está
//! «pronunciando» (barge-in), la sesión aplica el mismo
//! [`crate::guide::human_intervention`] de la pausa por
//! teclado —pausa la guía y revoca turno y delegación
//! pendientes— y, si hay sesión ACP abierta, emite la
//! única notificación de cancelación del protocolo
//! (`session/cancel`, [`crate::acp::render_escalation_cancel`]).
//! La latencia de parada se mide del onset de habla a la
//! intervención ya aplicada, nunca declarada a ojo.
//!
//! Micrófono opt-in y revocable (patrón BEG-119/BEG-130):
//! sin grant explícito no hay captura —los frames se
//! rechazan contados y nada se almacena— y revocar detiene
//! la captura y borra lo retenido (audio en curso y
//! parciales), no solo deja de verse. Sin retención por
//! defecto: el audio de un enunciado se descarta al cerrar
//! el enunciado salvo aprobación expresa de retención
//! ([`VoiceSession::approve_retention`]); guardar a disco
//! exige además esa aprobación. Local-first: los motores
//! reales son binarios locales ya presentes (sonda
//! [`probe_engines`]); ningún servicio de voz en la nube se
//! usa ni se declara. Sin motor real, el reconocimiento es
//! un doble etiquetado (`voice.asr-double@v1`, `real:false`)
//! y lo real queda `NOT_RUN` declarado por componente —
//! jamás un motor fingido presentado como real.
//!
//! Superficie publica: el motor puro ([`VoiceSession`],
//! [`Vad`], [`DoubleAsr`]) y la sonda `begira voice`
//! (presencia de motores locales y estados declarados).
//! Sin dependencias nuevas; la captura de micrófono real
//! (arecord/PipeWire) queda como límite declarado: esta
//! entrega consume frames PCM ya entregados por quien
//! llama, bajo el mismo consentimiento.

#![allow(dead_code)]

use std::io::Write;
use std::time::{Duration, Instant};

use crate::evidence::json_string as quoted;

/// Esquema propio de los informes de voz. Sin literal de
/// tarea en el payload (contrato BEG-113).
pub const VOICE_SCHEMA: &str = "begira-voice";
/// Version del esquema de informe emitido aqui.
pub const VOICE_SCHEMA_VERSION: u32 = 1;

/// Base registrada del doble de reconocimiento (etiquetado:
/// jamás presentado como motor real).
pub const ASR_DOUBLE_BASIS: &str = "voice.asr-double@v1";
/// Base registrada del doble de síntesis opcional.
pub const TTS_DOUBLE_BASIS: &str = "voice.tts-double@v1";
/// Base del VAD por energía en proceso (DSP determinista).
pub const VAD_BASIS: &str = "voice.vad@v1";

/// Frecuencia de muestreo asumida de los frames PCM.
pub const SAMPLE_RATE: u32 = 16_000;
/// Muestras por frame (20 ms a 16 kHz mono).
pub const FRAME_SAMPLES: usize = 320;
/// Umbral RMS (escala i16) sobre el que un frame es habla.
pub const DEFAULT_VAD_RMS_THRESHOLD: f64 = 500.0;
/// Frames de silencio seguidos que cierran un enunciado
/// (hangover: 5 × 20 ms = 100 ms).
pub const DEFAULT_VAD_HANGOVER_FRAMES: u32 = 5;
/// Tope de muestras retenidas en un enunciado en curso
/// (30 s): el exceso se cuenta, no se acumula sin cota.
pub const MAX_UTTERANCE_SAMPLES: usize = SAMPLE_RATE as usize * 30;

/// Consentimiento del micrófono: opt-in explícito, revocable
/// con borrado (espejo de `wayland::Consent`, BEG-130).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MicConsent {
    /// Nunca hubo grant: sin captura.
    NeverGranted,
    /// Grant vigente: única vía de frames.
    Granted,
    /// Revocado con motivo: captura detenida y lo retenido
    /// borrado; hace falta un grant nuevo para reanudar.
    Revoked(String),
}

impl MicConsent {
    pub fn absent_reason(&self) -> Option<String> {
        match self {
            MicConsent::NeverGranted => Some("no_consent".to_string()),
            MicConsent::Granted => None,
            MicConsent::Revoked(r) => Some(format!("revoked:{r}")),
        }
    }

    pub fn active(&self) -> bool {
        matches!(self, MicConsent::Granted)
    }
}

/// RMS de un frame PCM mono i16 (0.0 en frame vacío).
pub fn frame_rms(samples: &[i16]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|s| (*s as f64) * (*s as f64)).sum();
    (sum_sq / samples.len() as f64).sqrt()
}

/// Clasificación VAD de un frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VadClass {
    Speech,
    Silence,
}

/// Detector de actividad de voz por energía con hangover:
/// puro, incremental y sin estado retenido más allá del
/// run de silencio y si hay enunciado abierto. Un onset de
/// habla es el frame de habla que abre enunciado tras
/// silencio; eso es lo que dispara el barge-in medido.
#[derive(Debug)]
pub struct Vad {
    threshold_rms: f64,
    hangover_frames: u32,
    silence_run: u32,
    in_speech: bool,
}

impl Vad {
    pub fn new(threshold_rms: f64, hangover_frames: u32) -> Self {
        Self {
            threshold_rms,
            hangover_frames: hangover_frames.max(1),
            silence_run: 0,
            in_speech: false,
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(DEFAULT_VAD_RMS_THRESHOLD, DEFAULT_VAD_HANGOVER_FRAMES)
    }

    pub fn in_speech(&self) -> bool {
        self.in_speech
    }

    /// Clasifica un frame y actualiza el hangover. Devuelve
    /// la clase del frame y si este frame abrió enunciado.
    pub fn classify(&mut self, samples: &[i16]) -> (VadClass, bool) {
        let is_speech = frame_rms(samples) >= self.threshold_rms;
        if is_speech {
            let opened = !self.in_speech;
            self.in_speech = true;
            self.silence_run = 0;
            (VadClass::Speech, opened)
        } else {
            self.silence_run += 1;
            if self.in_speech && self.silence_run >= self.hangover_frames {
                self.in_speech = false;
            }
            (VadClass::Silence, false)
        }
    }

    /// ¿Debe cerrarse el enunciado tras este frame? Solo
    /// cuando había habla y el hangover de silencio se cumplió.
    pub fn should_endpoint(&self) -> bool {
        !self.in_speech && self.silence_run >= self.hangover_frames
    }

    /// Vuelve al estado inicial (revocar también reinicia
    /// el detector: nada del enunciado anterior sobrevive).
    pub fn reset(&mut self) {
        self.silence_run = 0;
        self.in_speech = false;
    }
}

// ---------------------------------------------------------------------------
// Reconocimiento incremental: parciales sobre el enunciado en curso.
// El doble es fiel y etiquetado (guion declarado por quien llama);
// el real solo existe donde un binario local ya está presente.
// ---------------------------------------------------------------------------

/// Hipótesis parcial o final del reconocimiento incremental.
/// `is_double` y `basis` viajan siempre: un doble jamás se
/// presenta como motor real, ni siquiera en el JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptPartial {
    pub text: String,
    pub is_final: bool,
    pub engine: &'static str,
    pub is_double: bool,
    pub basis: &'static str,
}

impl TranscriptPartial {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"text\":{},\"final\":{},\"engine\":{},\"double\":{},\"basis\":{}}}",
            quoted(&self.text),
            self.is_final,
            quoted(self.engine),
            self.is_double,
            quoted(self.basis),
        )
    }
}

/// Doble de ASR etiquetado: reparte un guion declarado como
/// parciales incrementales (uno por cada `frames_per_partial`
/// frames de habla). Mide la tubería —VAD, parciales,
/// endpoint, barge-in—, no la calidad de ningún modelo.
#[derive(Debug)]
pub struct DoubleAsr {
    script: Vec<String>,
    frames_per_partial: u32,
    speech_frames: u32,
    emitted: usize,
}

impl DoubleAsr {
    pub fn new(script: Vec<String>, frames_per_partial: u32) -> Self {
        Self {
            script,
            frames_per_partial: frames_per_partial.max(1),
            speech_frames: 0,
            emitted: 0,
        }
    }

    /// Un guion mínimo de laboratorio: tres parciales
    /// crecientes de una orden de pausa declarada.
    pub fn with_default_script() -> Self {
        Self::new(
            vec![
                "pausa".to_string(),
                "pausa la guía".to_string(),
                "pausa la guía, por favor".to_string(),
            ],
            2,
        )
    }

    /// Alimenta un frame de habla; devuelve el siguiente
    /// parcial cuando toca (sin repetir el último guion).
    pub fn push_speech_frame(&mut self) -> Option<TranscriptPartial> {
        self.speech_frames += 1;
        if self.speech_frames % self.frames_per_partial != 0 {
            return None;
        }
        let text = self.script.get(self.emitted)?.clone();
        self.emitted += 1;
        Some(TranscriptPartial {
            text,
            is_final: false,
            engine: "asr-double",
            is_double: true,
            basis: ASR_DOUBLE_BASIS,
        })
    }

    /// Cierra el enunciado: el último parcial del guion como
    /// final (o el texto acumulado si el guion se agotó).
    pub fn finish(&mut self) -> Option<TranscriptPartial> {
        let idx = self.script.len().checked_sub(1)?;
        self.emitted = self.script.len();
        Some(TranscriptPartial {
            text: self.script[idx].clone(),
            is_final: true,
            engine: "asr-double",
            is_double: true,
            basis: ASR_DOUBLE_BASIS,
        })
    }

    /// Reinicia para el siguiente enunciado (revocar también
    /// lo reinicia vía [`VoiceSession::revoke_mic`]).
    pub fn reset(&mut self) {
        self.speech_frames = 0;
        self.emitted = 0;
    }
}

/// Escribe un WAV PCM 16-bit mono a 16 kHz (transitorio o
/// retenido solo con aprobación, ver [`VoiceSession`]).
pub fn write_wav(path: &std::path::Path, samples: &[i16]) -> Result<u64, &'static str> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut buf: Vec<u8> = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36u32.wrapping_add(data_bytes)).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    buf.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for s in samples {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, &buf).map_err(|_| "temporal_no_escribible")?;
    Ok(buf.len() as u64)
}

/// Resultado acotado de un proceso hijo con deadline: mata
/// al hijo si no sale a tiempo (mismo patrón que la sonda
/// OCR de BEG-132 y el portal de `wayland.rs`).
fn run_with_deadline(
    mut child: std::process::Child,
    timeout: Duration,
) -> Result<std::process::Output, &'static str> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().map_err(|_| "proceso_hijo_error"),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("proceso_hijo_timeout");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return Err("proceso_hijo_error"),
        }
    }
}

/// Busca un binario en el `PATH` del proceso (sin lanzarlo):
/// presencia declarada sin efectos. `None` = ausente.
pub fn find_binary(name: &str) -> Option<std::path::PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Primera línea de `<binario> --version` con plazo duro;
/// `None` si no responde (la presencia ya quedó declarada).
fn binary_version(path: &std::path::Path) -> Option<String> {
    let spawned = std::process::Command::new(path)
        .arg("--version")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    match run_with_deadline(spawned, Duration::from_secs(5)) {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .map(str::trim)
            .map(str::to_string),
        _ => None,
    }
}

/// Reconocimiento real y transitorio con whisper local ya
/// presente: escribe el audio en un temporal bajo `TMPDIR`,
/// corre el binario con plazo duro, borra los temporales y
/// devuelve el texto. Sin binario en `PATH` devuelve
/// `whisper_ausente` —el llamante lo declara `NOT_RUN`—;
/// jamás devuelve un texto fingido. La invocación sigue la
/// CLI habitual de openai-whisper (`whisper <wav> -f txt -o
/// <dir>`); solo se ejercita donde el binario existe.
pub fn recognize_with_whisper(samples: &[i16]) -> Result<String, &'static str> {
    let Some(binary) = find_binary("whisper") else {
        return Err("whisper_ausente");
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("begira-voice-{}-{}", std::process::id(), stamp));
    std::fs::create_dir_all(&dir).map_err(|_| "temporal_no_escribible")?;
    let wav = dir.join("enunciado.wav");
    let write_result = write_wav(&wav, samples);
    if let Err(e) = write_result {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    let spawned = std::process::Command::new(&binary)
        .arg(&wav)
        .arg("--output_format")
        .arg("txt")
        .arg("--output_dir")
        .arg(&dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    let result = match spawned {
        Ok(child) => run_with_deadline(child, Duration::from_secs(120)),
        Err(_) => Err("whisper_ausente"),
    };
    let txt_path = dir.join("enunciado.txt");
    let text = match &result {
        Ok(output) if output.status.success() => {
            std::fs::read_to_string(&txt_path).map_err(|_| "whisper_error")?
        }
        Ok(_) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err("whisper_error");
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
    };
    let _ = std::fs::remove_dir_all(&dir);
    Ok(text.trim().to_string())
}

/// Informe de una síntesis opcional. Con motor real el WAV
/// es transitorio (se borra tras medir) y `retained:false`;
/// sin motor, el doble declara su estimación y `real:false`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SynthesisReport {
    pub engine: &'static str,
    pub real: bool,
    pub basis: &'static str,
    pub elapsed_ms: u64,
    pub wav_bytes: u64,
    pub retained: bool,
}

impl SynthesisReport {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"engine\":{},\"real\":{},\"basis\":{},\"elapsedMs\":{},\"wavBytes\":{},\"retained\":{}}}",
            quoted(self.engine),
            self.real,
            quoted(self.basis),
            self.elapsed_ms,
            self.wav_bytes,
            self.retained,
        )
    }
}

/// Doble de síntesis etiquetado: estima duración sin audio
/// (sin motor se declara, no se finge un WAV).
pub fn synthesize_double(text: &str) -> SynthesisReport {
    // Estimación declarada del doble: ~80 ms por palabra.
    let words = text.split_whitespace().count().max(1) as u64;
    SynthesisReport {
        engine: "tts-double",
        real: false,
        basis: TTS_DOUBLE_BASIS,
        elapsed_ms: words * 80,
        wav_bytes: 0,
        retained: false,
    }
}

/// Síntesis real y transitoria con espeak-ng local ya
/// presente: el texto entra por stdin, el WAV nace bajo
/// `TMPDIR`, se mide el proceso completo, se anota su
/// tamaño y se borra —sin retención por defecto—. Sin
/// binario devuelve `espeak_ausente` (declarado, no fingido).
pub fn synthesize_with_espeak(text: &str) -> Result<SynthesisReport, &'static str> {
    let Some(binary) = find_binary("espeak-ng") else {
        return Err("espeak_ausente");
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let wav = std::env::temp_dir().join(format!("begira-tts-{}-{}.wav", std::process::id(), stamp));
    let started = Instant::now();
    let spawned = std::process::Command::new(&binary)
        .arg("-w")
        .arg(&wav)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(_) => return Err("espeak_ausente"),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
        let _ = stdin.flush();
    }
    let result = run_with_deadline(child, Duration::from_secs(30));
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let wav_bytes = std::fs::metadata(&wav).map(|m| m.len()).unwrap_or(0);
    let _ = std::fs::remove_file(&wav);
    match result {
        Ok(output) if output.status.success() && wav_bytes > 0 => Ok(SynthesisReport {
            engine: "espeak-ng",
            real: true,
            basis: "voice.tts-espeak@v1",
            elapsed_ms,
            wav_bytes,
            retained: false,
        }),
        Ok(_) => Err("espeak_error"),
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------
// Sonda de motores locales: estado honesto por componente. El VAD es
// real en proceso; ASR/TTS reales solo donde el binario ya está;
// en otro caso doble etiquetado + NOT_RUN declarado. Sin red.
// ---------------------------------------------------------------------------

/// Estado declarado de un componente de voz en la sonda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineState {
    /// Motor real presente y medible localmente (o DSP en proceso).
    Real,
    /// Solo el doble etiquetado: lo real es `NOT_RUN`.
    DoubleOnlyNotRun,
}

impl EngineState {
    pub fn label(self) -> &'static str {
        match self {
            EngineState::Real => "real",
            EngineState::DoubleOnlyNotRun => "double_only_not_run",
        }
    }
}

/// Fila de la sonda por componente (`vad`/`asr`/`tts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineProbe {
    pub component: &'static str,
    pub id: &'static str,
    pub state: EngineState,
    pub binary: Option<String>,
    pub version: Option<String>,
    pub note: &'static str,
}

fn probe_binary(
    component: &'static str,
    id: &'static str,
    binary_name: &str,
    absent_note: &'static str,
) -> EngineProbe {
    match find_binary(binary_name) {
        Some(path) => {
            let version = binary_version(&path);
            EngineProbe {
                component,
                id,
                state: EngineState::Real,
                binary: Some(path.display().to_string()),
                version,
                note: "motor local presente en PATH; medible en esta maquina",
            }
        }
        None => EngineProbe {
            component,
            id,
            state: EngineState::DoubleOnlyNotRun,
            binary: None,
            version: None,
            note: absent_note,
        },
    }
}

/// Sonda completa: VAD en proceso (real), ASR por whisper y
/// TTS por piper/espeak-ng según binarios ya presentes.
/// Sondear nunca captura audio ni llama a ningún modelo.
pub fn probe_engines() -> Vec<EngineProbe> {
    vec![
        EngineProbe {
            component: "vad",
            id: "voice.vad@v1",
            state: EngineState::Real,
            binary: None,
            version: Some("en proceso (energia RMS + hangover)".to_string()),
            note: "detector en proceso: sin binario, sin red, sin captura propia",
        },
        probe_binary(
            "asr",
            "whisper",
            "whisper",
            "sin binario local: reconocimiento real NOT_RUN; solo doble etiquetado voice.asr-double@v1",
        ),
        probe_binary(
            "tts",
            "piper",
            "piper",
            "sin binario local: sintesis piper real NOT_RUN; solo doble etiquetado voice.tts-double@v1",
        ),
        probe_binary(
            "tts",
            "espeak-ng",
            "espeak-ng",
            "sin binario local: sintesis real NOT_RUN; solo doble etiquetado voice.tts-double@v1",
        ),
    ]
}

/// JSON de la sonda (una fila por componente, sin fingir).
pub fn render_probe_json(probes: &[EngineProbe]) -> String {
    let rows: Vec<String> = probes
        .iter()
        .map(|p| {
            let binary = match &p.binary {
                Some(b) => quoted(b),
                None => "null".to_string(),
            };
            let version = match &p.version {
                Some(v) => quoted(v),
                None => "null".to_string(),
            };
            format!(
                "{{\"component\":{},\"id\":{},\"state\":{},\"binary\":{},\"version\":{},\"note\":{}}}",
                quoted(p.component),
                quoted(p.id),
                quoted(p.state.label()),
                binary,
                version,
                quoted(p.note),
            )
        })
        .collect();
    format!(
        "{{\"schema\":{},\"schemaVersion\":{},\"localFirst\":true,\"cloudVoice\":false,\"engines\":[{}]}}",
        quoted(VOICE_SCHEMA),
        VOICE_SCHEMA_VERSION,
        rows.join(","),
    )
}

// ---------------------------------------------------------------------------
// Sesión de voz: consentimiento, captura por frames, retención
// acotada y barge-in reutilizando la guía y la cancelación ACP.
// ---------------------------------------------------------------------------

/// Desenlace de un frame aceptado (o del cierre de enunciado).
#[derive(Debug)]
pub struct FrameOutcome {
    pub vad_class: VadClass,
    /// Este frame abrió enunciado (onset de habla).
    pub speech_started: bool,
    /// Parcial incremental emitido por este frame, si tocó.
    pub partial: Option<TranscriptPartial>,
    /// Este frame cerró el enunciado (hangover cumplido).
    pub utterance_ended: bool,
    /// Texto final del enunciado cerrado, si lo hubo.
    pub final_text: Option<TranscriptPartial>,
}

/// Informe de un barge-in ya aplicado: la respuesta se
/// detiene, la guía/turno/delegación quedan intervenidos
/// por la vía humana existente y la latencia de parada es
/// la medida del onset de habla a la intervención.
#[derive(Clone, Debug)]
pub struct BargeInReport {
    pub stopped_response: bool,
    pub stop_latency_ms: u64,
    pub guide_paused: bool,
    pub turn_cancelled: bool,
    pub delegate_cancelled: bool,
    pub intervention_json: String,
    pub acp_cancel_json: Option<String>,
}

impl BargeInReport {
    pub fn to_json(&self) -> String {
        let acp = match &self.acp_cancel_json {
            Some(c) => quoted(c),
            None => "null".to_string(),
        };
        format!(
            "{{\"stoppedResponse\":{},\"stopLatencyMs\":{},\"guidePaused\":{},\"turnCancelled\":{},\"delegateCancelled\":{},\"acpCancel\":{},\"intervention\":{}}}",
            self.stopped_response,
            self.stop_latency_ms,
            self.guide_paused,
            self.turn_cancelled,
            self.delegate_cancelled,
            acp,
            self.intervention_json,
        )
    }
}

/// Sesión de voz local. Sin consentimiento no hay captura;
/// el audio en curso vive solo hasta cerrar el enunciado
/// (o hasta revocar, que lo borra todo); lo único que
/// persiste entre enunciados son estadísticas y textos
/// finales en memoria, nunca audio, salvo aprobación
/// expresa de retención para el último enunciado.
#[derive(Debug)]
pub struct VoiceSession {
    consent: MicConsent,
    vad: Vad,
    asr_double: DoubleAsr,
    utterance: Vec<i16>,
    partials: Vec<TranscriptPartial>,
    finals: Vec<TranscriptPartial>,
    last_audio: Vec<i16>,
    retain_approved: bool,
    speech_onset: Option<Instant>,
    speaking_text: Option<String>,
    pub frames_accepted: u64,
    pub frames_rejected_no_consent: u64,
    pub utterances_completed: u64,
    /// Muestras descartadas al superar la cota de enunciado.
    pub dropped_samples: u64,
    /// Bytes de audio borrados al revocar (evidencia del borrado).
    pub audio_cleared_on_revoke_bytes: u64,
    /// Parciales borrados al revocar.
    pub partials_cleared_on_revoke: u64,
}

impl Default for VoiceSession {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceSession {
    pub fn new() -> Self {
        Self {
            consent: MicConsent::NeverGranted,
            vad: Vad::with_defaults(),
            asr_double: DoubleAsr::with_default_script(),
            utterance: Vec::new(),
            partials: Vec::new(),
            finals: Vec::new(),
            last_audio: Vec::new(),
            retain_approved: false,
            speech_onset: None,
            speaking_text: None,
            frames_accepted: 0,
            frames_rejected_no_consent: 0,
            utterances_completed: 0,
            dropped_samples: 0,
            audio_cleared_on_revoke_bytes: 0,
            partials_cleared_on_revoke: 0,
        }
    }

    /// Sesión con un doble de guion declarado (fixtures).
    pub fn with_double_script(script: Vec<String>, frames_per_partial: u32) -> Self {
        let mut s = Self::new();
        s.asr_double = DoubleAsr::new(script, frames_per_partial);
        s
    }

    pub fn consent(&self) -> &MicConsent {
        &self.consent
    }

    pub fn capture_active(&self) -> bool {
        self.consent.active()
    }

    pub fn consent_absent_reason(&self) -> Option<String> {
        self.consent.absent_reason()
    }

    /// Grant explícito del micrófono: única vía de captura.
    /// Conceder no resucita nada borrado ni retención alguna.
    pub fn grant_mic(&mut self) {
        self.consent = MicConsent::Granted;
    }

    /// Revocación: detiene la captura, detiene la respuesta
    /// en curso y borra lo retenido (audio, parciales y
    /// finales en memoria). Reanudar exige un grant nuevo.
    pub fn revoke_mic(&mut self, reason: &str) {
        let cleared = (self.utterance.len() + self.last_audio.len()) as u64 * 2;
        self.audio_cleared_on_revoke_bytes += cleared;
        self.partials_cleared_on_revoke += self.partials.len() as u64;
        self.utterance.clear();
        self.last_audio.clear();
        self.partials.clear();
        self.finals.clear();
        self.asr_double.reset();
        self.vad.reset();
        self.speech_onset = None;
        self.speaking_text = None;
        self.retain_approved = false;
        self.consent = MicConsent::Revoked(reason.trim().to_string());
    }

    /// Aprobación expresa de retención del audio del último
    /// enunciado cerrado. Sin ella el audio se descarta al
    /// cerrar y [`Self::save_utterance`] falla cerrado.
    pub fn approve_retention(&mut self) {
        self.retain_approved = true;
    }

    pub fn retention_approved(&self) -> bool {
        self.retain_approved
    }

    /// Bytes de audio retenidos ahora (en curso + último
    /// aprobado). Cero sin captura y tras cerrar sin aprobar.
    pub fn retained_audio_bytes(&self) -> u64 {
        ((self.utterance.len() + self.last_audio.len()) * 2) as u64
    }

    pub fn partials(&self) -> &[TranscriptPartial] {
        &self.partials
    }

    pub fn finals(&self) -> &[TranscriptPartial] {
        &self.finals
    }

    /// Último texto final reconocido (doble o real, siempre
    /// con su etiqueta en el propio parcial).
    pub fn last_final(&self) -> Option<&TranscriptPartial> {
        self.finals.last()
    }

    /// Marca el inicio de una respuesta hablada (síntesis en
    /// curso). La consume [`Self::barge_in`]: hablar encima
    /// la detiene. Sin respuesta activa, el habla es solo
    /// dictado y no hay nada que interrumpir.
    pub fn begin_response(&mut self, text: &str) {
        self.speaking_text = Some(text.to_string());
    }

    pub fn response_active(&self) -> bool {
        self.speaking_text.is_some()
    }

    pub fn speaking_text(&self) -> Option<&str> {
        self.speaking_text.as_deref()
    }

    /// Ingiere un frame PCM. Sin grant devuelve
    /// `no_consent` contado y no almacena nada. Con grant,
    /// el VAD clasifica, el doble emite parciales y el
    /// hangover cierra el enunciado: sin aprobación de
    /// retención el audio del enunciado se descarta al
    /// cerrar (solo queda el texto final y las estadísticas).
    pub fn push_frame(
        &mut self,
        samples: &[i16],
        now: Instant,
    ) -> Result<FrameOutcome, &'static str> {
        if !self.consent.active() {
            self.frames_rejected_no_consent += 1;
            return Err("no_consent");
        }
        self.frames_accepted += 1;
        let (vad_class, opened) = self.vad.classify(samples);
        if opened {
            self.speech_onset = Some(now);
            self.partials.clear();
            self.asr_double.reset();
        }
        let mut partial = None;
        match vad_class {
            VadClass::Speech => {
                let room = MAX_UTTERANCE_SAMPLES.saturating_sub(self.utterance.len());
                let take = room.min(samples.len());
                self.utterance.extend_from_slice(&samples[..take]);
                self.dropped_samples += (samples.len() - take) as u64;
                partial = self.asr_double.push_speech_frame();
                if let Some(p) = &partial {
                    self.partials.push(p.clone());
                }
            }
            VadClass::Silence => {}
        }
        let mut utterance_ended = false;
        let mut final_text = None;
        if vad_class == VadClass::Silence
            && self.vad.should_endpoint()
            && !self.utterance.is_empty()
        {
            utterance_ended = true;
            self.utterances_completed += 1;
            final_text = self.asr_double.finish();
            if let Some(f) = &final_text {
                self.finals.push(f.clone());
            }
            if self.retain_approved {
                self.last_audio = std::mem::take(&mut self.utterance);
            } else {
                // Sin aprobación expresa el audio muere con el
                // enunciado: no se retiene ni una muestra.
                self.utterance.clear();
            }
            self.partials.clear();
            self.asr_double.reset();
            self.speech_onset = None;
        }
        Ok(FrameOutcome {
            vad_class,
            speech_started: opened,
            partial,
            utterance_ended,
            final_text,
        })
    }

    /// Guarda el audio del último enunciado solo con
    /// aprobación expresa ([`Self::approve_retention`]).
    /// Sin ella falla cerrado (`retention_not_approved`) y
    /// no crea ningún fichero. Devuelve los bytes escritos.
    pub fn save_utterance(&self, path: &std::path::Path) -> Result<u64, &'static str> {
        if !self.retain_approved {
            return Err("retention_not_approved");
        }
        if self.last_audio.is_empty() {
            return Err("sin_audio_retenido");
        }
        write_wav(path, &self.last_audio)
    }

    /// Barge-in: si hay respuesta en curso y un onset de
    /// habla ya registrado, la detiene aplicando la
    /// intervención humana existente sobre guía, turno y
    /// delegación (BEG-131) y emite la cancelación ACP de
    /// la sesión indicada. La latencia de parada se mide
    /// del onset a la intervención ya aplicada. Sin
    /// respuesta activa devuelve `None`: dictar no interrumpe
    /// lo que no suena.
    pub fn barge_in(
        &mut self,
        guide: &mut crate::guide::Guide,
        turn: &mut crate::turn::TurnManager,
        delegate: &mut crate::web_delegate::WebDelegateManager,
        acp_session_id: Option<&str>,
        now: Instant,
    ) -> Option<BargeInReport> {
        let onset = self.speech_onset?;
        if self.speaking_text.is_none() {
            return None;
        }
        let intervention = crate::guide::human_intervention(
            crate::guide::HumanGesture::RevokeGesture,
            guide,
            turn,
            delegate,
            now,
        );
        let stop_latency_ms = now.saturating_duration_since(onset).as_millis() as u64;
        self.speaking_text = None;
        let acp_cancel_json = acp_session_id.map(crate::acp::render_escalation_cancel);
        Some(BargeInReport {
            stopped_response: true,
            stop_latency_ms,
            guide_paused: intervention.guide_paused,
            turn_cancelled: intervention.turn_cancelled,
            delegate_cancelled: intervention.delegate_cancelled,
            intervention_json: intervention.to_json(),
            acp_cancel_json,
        })
    }

    /// Estadísticas declaradas de la sesión (sin audio ni
    /// textos: solo contadores y estado de consentimiento).
    pub fn stats_json(&self) -> String {
        let absent = match self.consent_absent_reason() {
            Some(r) => quoted(&r),
            None => "null".to_string(),
        };
        format!(
            "{{\"schema\":{},\"schemaVersion\":{},\"captureActive\":{},\"consentAbsentReason\":{},\"framesAccepted\":{},\"framesRejectedNoConsent\":{},\"utterancesCompleted\":{},\"droppedSamples\":{},\"retainedAudioBytes\":{},\"retentionApproved\":{},\"responseActive\":{},\"audioClearedOnRevokeBytes\":{},\"partialsClearedOnRevoke\":{}}}",
            quoted(VOICE_SCHEMA),
            VOICE_SCHEMA_VERSION,
            self.capture_active(),
            absent,
            self.frames_accepted,
            self.frames_rejected_no_consent,
            self.utterances_completed,
            self.dropped_samples,
            self.retained_audio_bytes(),
            self.retain_approved,
            self.response_active(),
            self.audio_cleared_on_revoke_bytes,
            self.partials_cleared_on_revoke,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guide::{Guide, JOURNEY_LOCATE_PROJECT};
    use crate::turn::TurnManager;
    use crate::web_delegate::WebDelegateManager;
    use crate::webmcp::ToolEntry;

    fn silence_frame() -> Vec<i16> {
        vec![0; FRAME_SAMPLES]
    }

    fn speech_frame() -> Vec<i16> {
        // Tono constante sobre el umbral RMS por construcción.
        vec![4000; FRAME_SAMPLES]
    }

    fn delegate_entry() -> ToolEntry {
        ToolEntry {
            name: "exportar_png".to_string(),
            kind: "imperative".to_string(),
            origin: "https://app.example".to_string(),
            frame: "principal".to_string(),
            description: "Exporta v1".to_string(),
            params: Vec::new(),
            effects: vec!["consequential".to_string()],
            effects_status: "declared".to_string(),
            form_id: String::new(),
            form_name: String::new(),
            form_linked: false,
            identity: "id-133".to_string(),
            generation: 1,
            invalid_reason: None,
        }
    }

    fn guide() -> Guide {
        let mut g = Guide::new(
            JOURNEY_LOCATE_PROJECT,
            Some("/tmp/begira-voice-test/proyecto".to_string()),
        )
        .unwrap();
        g.prime(&[], 0);
        g
    }

    #[test]
    fn beg133_sin_consentimiento_no_hay_captura() {
        let now = Instant::now();
        let mut s = VoiceSession::new();
        assert!(!s.capture_active());
        assert_eq!(s.consent_absent_reason().as_deref(), Some("no_consent"));
        let err = s.push_frame(&speech_frame(), now).unwrap_err();
        assert_eq!(err, "no_consent");
        assert_eq!(s.frames_rejected_no_consent, 1);
        assert_eq!(s.frames_accepted, 0);
        assert_eq!(s.retained_audio_bytes(), 0);
        assert!(s.partials().is_empty() && s.finals().is_empty());
        let json = s.stats_json();
        assert!(json.contains("\"captureActive\":false"), "{json}");
        assert!(
            json.contains("\"consentAbsentReason\":\"no_consent\""),
            "{json}"
        );
        assert!(json.contains("\"retainedAudioBytes\":0"), "{json}");
    }

    #[test]
    fn beg133_revocar_detiene_y_borra_lo_retenido() {
        let now = Instant::now();
        let mut s = VoiceSession::new();
        s.grant_mic();
        s.push_frame(&speech_frame(), now).unwrap();
        s.push_frame(&speech_frame(), now).unwrap();
        assert!(s.retained_audio_bytes() > 0, "audio en curso retenido");
        assert!(
            !s.partials().is_empty(),
            "parcial en curso: {:?}",
            s.partials()
        );
        s.begin_response("respuesta en curso");
        s.revoke_mic("la persona retiro el microfono");
        assert!(!s.capture_active());
        assert_eq!(
            s.consent_absent_reason().as_deref(),
            Some("revoked:la persona retiro el microfono")
        );
        assert_eq!(s.retained_audio_bytes(), 0, "lo retenido quedo borrado");
        assert!(s.partials().is_empty() && s.finals().is_empty());
        assert!(!s.response_active(), "revocar tambien detiene la respuesta");
        assert!(s.audio_cleared_on_revoke_bytes > 0);
        assert!(s.partials_cleared_on_revoke > 0);
        // Sin grant nuevo no vuelve la captura, y el JSON lo dice.
        assert_eq!(
            s.push_frame(&speech_frame(), now).unwrap_err(),
            "no_consent"
        );
        let json = s.stats_json();
        assert!(json.contains("\"captureActive\":false"), "{json}");
        assert!(
            json.contains("\"consentAbsentReason\":\"revoked:la persona retiro el microfono\""),
            "{json}"
        );
    }

    #[test]
    fn beg133_vad_incremental_y_parciales_doble_etiquetados() {
        let now = Instant::now();
        let mut s = VoiceSession::new();
        s.grant_mic();
        // Silencio: nunca abre enunciado ni emite parciales.
        let out = s.push_frame(&silence_frame(), now).unwrap();
        assert_eq!(out.vad_class, VadClass::Silence);
        assert!(!out.speech_started && out.partial.is_none() && !out.utterance_ended);
        // Habla: onset en el primer frame, parciales dobles después.
        let first = s.push_frame(&speech_frame(), now).unwrap();
        assert_eq!(first.vad_class, VadClass::Speech);
        assert!(first.speech_started, "onset de habla");
        let mut seen_partials: Vec<TranscriptPartial> = Vec::new();
        for _ in 0..5 {
            let out = s.push_frame(&speech_frame(), now).unwrap();
            if let Some(p) = out.partial {
                seen_partials.push(p);
            }
        }
        assert!(
            !seen_partials.is_empty(),
            "parciales incrementales del doble"
        );
        for p in &seen_partials {
            assert!(p.is_double, "doble etiquetado: {p:?}");
            assert_eq!(p.basis, ASR_DOUBLE_BASIS);
            assert_eq!(p.engine, "asr-double");
            assert!(!p.is_final);
            assert!(p.to_json().contains("\"double\":true"), "{}", p.to_json());
        }
        // Hangover de silencio: cierra con final del doble.
        let mut final_text = None;
        let mut ended = false;
        for _ in 0..(DEFAULT_VAD_HANGOVER_FRAMES + 1) {
            let out = s.push_frame(&silence_frame(), now).unwrap();
            if out.utterance_ended {
                ended = true;
                final_text = out.final_text;
                break;
            }
        }
        assert!(ended, "el hangover cerro el enunciado");
        let fin = final_text.expect("final del enunciado");
        assert!(fin.is_final && fin.is_double);
        assert_eq!(fin.basis, ASR_DOUBLE_BASIS);
        assert_eq!(s.utterances_completed, 1);
        assert_eq!(s.last_final(), Some(&fin));
    }

    #[test]
    fn beg133_barge_in_detiene_respuesta_y_mide_la_parada() {
        let mut g = guide();
        let mut turn = TurnManager::new("dest-1".to_string());
        let now = Instant::now();
        turn.grant(now, "agente-a", "demo", 7, 7, Some(4242), 30_000)
            .expect("concesión de turno");
        let entry = delegate_entry();
        let mut delegate = WebDelegateManager::new();
        let pres = delegate
            .present(&entry, "doc-1", "exportar el formulario")
            .expect("presentación");
        delegate
            .grant(&pres, true, 0, now)
            .expect("concesión de delegación");

        let mut s = VoiceSession::new();
        s.grant_mic();
        s.begin_response("respuesta larga en curso");
        assert!(s.response_active());
        // Onset de habla del usuario sobre la respuesta.
        let onset_at = Instant::now();
        let out = s.push_frame(&speech_frame(), onset_at).unwrap();
        assert!(out.speech_started);
        let stopped_at = Instant::now();
        let report = s
            .barge_in(
                &mut g,
                &mut turn,
                &mut delegate,
                Some("sesion-acp-1"),
                stopped_at,
            )
            .expect("barge-in aplicado");
        assert!(report.stopped_response);
        assert!(!s.response_active(), "la respuesta quedo detenida");
        assert!(report.guide_paused, "la guia quedo pausada: {report:?}");
        assert!(report.turn_cancelled, "turno pendiente cancelado");
        assert!(report.delegate_cancelled, "delegación pendiente cancelada");
        // Latencia medida del onset a la intervención (no declarada).
        let measured_ms = stopped_at.saturating_duration_since(onset_at).as_millis() as u64;
        assert_eq!(report.stop_latency_ms, measured_ms);
        println!(
            "BEG133-BARGE-IN stop_latency_ms={} guide_paused={} turn_cancelled={}",
            report.stop_latency_ms, report.guide_paused, report.turn_cancelled
        );
        let json = report.to_json();
        assert!(json.contains("\"stoppedResponse\":true"), "{json}");
        assert!(json.contains("\"stopLatencyMs\":"), "{json}");
        assert!(
            json.contains("session/cancel"),
            "cancelación ACP reutilizada: {json}"
        );
        assert!(json.contains("\"cancelledBy\":\"human\""), "{json}");
        assert_eq!(g.view_now("x", "y").status, "paused");
        // Sin respuesta activa no hay barge-in que fingir.
        let again = s.barge_in(&mut g, &mut turn, &mut delegate, None, Instant::now());
        assert!(again.is_none());
    }

    #[test]
    fn beg133_sin_retencion_por_defecto_el_audio_no_se_guarda() {
        let now = Instant::now();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "begira-voice-ret-{}-{}.wav",
            std::process::id(),
            stamp
        ));
        let _ = std::fs::remove_file(&path);
        let mut s = VoiceSession::new();
        s.grant_mic();
        for _ in 0..3 {
            s.push_frame(&speech_frame(), now).unwrap();
        }
        for _ in 0..(DEFAULT_VAD_HANGOVER_FRAMES + 1) {
            s.push_frame(&silence_frame(), now).unwrap();
        }
        assert_eq!(s.utterances_completed, 1);
        // Por defecto el audio muere con el enunciado.
        assert_eq!(s.retained_audio_bytes(), 0);
        assert!(!s.retention_approved());
        assert_eq!(s.save_utterance(&path), Err("retention_not_approved"));
        assert!(!path.exists(), "sin aprobación no se crea ningún fichero");
        // Con aprobación expresa el último enunciado sí puede guardarse.
        let mut s2 = VoiceSession::new();
        s2.grant_mic();
        s2.approve_retention();
        for _ in 0..3 {
            s2.push_frame(&speech_frame(), now).unwrap();
        }
        for _ in 0..(DEFAULT_VAD_HANGOVER_FRAMES + 1) {
            s2.push_frame(&silence_frame(), now).unwrap();
        }
        assert!(s2.retained_audio_bytes() > 0);
        let written = s2.save_utterance(&path).expect("guardado aprobado");
        assert!(written > 44);
        assert!(path.exists());
        let _ = std::fs::remove_file(&path);
        assert!(!path.exists());
    }

    #[test]
    fn beg133_sonda_declara_reales_y_not_run_sin_fingir() {
        let probes = probe_engines();
        let by_id = |id: &str| {
            probes
                .iter()
                .find(|p| p.id == id)
                .expect("componente en sonda")
        };
        // VAD: DSP real en proceso, siempre medible.
        let vad = by_id(VAD_BASIS);
        assert_eq!(vad.state, EngineState::Real);
        // ASR real solo con binario presente; en otro caso NOT_RUN.
        let asr = by_id("whisper");
        match find_binary("whisper") {
            Some(_) => assert_eq!(asr.state, EngineState::Real),
            None => {
                assert_eq!(asr.state, EngineState::DoubleOnlyNotRun);
                assert!(asr.note.contains("NOT_RUN"), "{}", asr.note);
                // Y el motor real falla cerrado y declarado, sin texto fingido.
                assert_eq!(
                    recognize_with_whisper(&speech_frame()),
                    Err("whisper_ausente")
                );
            }
        }
        // TTS: piper/espeak-ng reales solo con binario presente.
        for id in ["piper", "espeak-ng"] {
            let probe = by_id(id);
            let bin = if id == "piper" { "piper" } else { "espeak-ng" };
            match find_binary(bin) {
                Some(_) => assert_eq!(probe.state, EngineState::Real, "{id}"),
                None => assert_eq!(probe.state, EngineState::DoubleOnlyNotRun, "{id}"),
            }
        }
        let json = render_probe_json(&probes);
        assert!(json.contains("\"localFirst\":true"), "{json}");
        assert!(json.contains("\"cloudVoice\":false"), "{json}");
        assert!(json.contains("\"component\":\"vad\""), "{json}");
        // El doble de síntesis va etiquetado y nunca se finge real.
        let dbl = synthesize_double("pausa la guía por favor");
        assert!(!dbl.real && !dbl.retained);
        assert_eq!(dbl.basis, TTS_DOUBLE_BASIS);
        assert!(
            dbl.to_json().contains("\"real\":false"),
            "{}",
            dbl.to_json()
        );
        println!("BEG133-SONDA {json}");
    }

    #[test]
    fn beg133_sintesis_real_transitoria_si_hay_motor() {
        // Medición real solo donde espeak-ng ya está presente;
        // sin binario queda declarado (nunca un PASS fingido).
        match synthesize_with_espeak("Pausa la guía, por favor.") {
            Ok(report) => {
                assert!(report.real, "motor real etiquetado: {report:?}");
                assert_eq!(report.engine, "espeak-ng");
                assert!(!report.retained, "WAV transitorio borrado tras medir");
                assert!(report.wav_bytes > 0);
                println!(
                    "BEG133-TTS-REAL elapsed_ms={} wav_bytes={} retained={}",
                    report.elapsed_ms, report.wav_bytes, report.retained
                );
            }
            Err(reason) => {
                assert_eq!(reason, "espeak_ausente");
                println!("BEG133-TTS-REAL espeak=absent (declarado, sin instalar nada)");
            }
        }
    }
}
