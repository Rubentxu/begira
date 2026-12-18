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
//!
//! Reproducción real e interrupción (BEG-148): además del
//! barge-in en proceso, la respuesta puede sonar de verdad
//! por el destino por defecto del sistema lanzando el
//! binario local `paplay` (PulseAudio sobre PipeWire
//! cuando así está compuesto el sistema) y cortarse
//! durante la reproducción. Contrato público:
//!
//! - [`VoiceSession::begin_response_playback`] lanza la
//!   reproducción y la registra; [`VoiceSession::barge_in`]
//!   la mata al vuelo (latencia de onset a proceso parado
//!   en `playbackStopLatencyMs`) y después verifica que el
//!   recurso quedó libre (sin flujo en el servidor si hay
//!   testigo `pactl`, y una segunda reproducción breve que
//!   el destino acepta): todo vuelve en el informe de
//!   [`PlaybackInterruptReport`]. [`VoiceSession::revoke_mic`]
//!   y el `Drop` de la sesión también paran el proceso.
//!   Sin `paplay` (o sin servidor que responda a la sonda
//!   `pactl info`) la vía real es `NOT_RUN` con motivo
//!   cerrado (`paplay_ausente` / `sin_destino_audio`):
//!   nunca se finge un destino, y el barge-in en proceso
//!   sigue ejercitándose etiquetado como lo que es.
//! - Síntesis real: [`synthesize_with_espeak`] mide y
//!   borra su WAV transitorio; [`synthesize_with_espeak_wav`]
//!   deja el WAV en la ruta del llamante (que lo borra)
//!   para poder reproducirlo de extremo a extremo.
//! - Reconocimiento real: [`recognize_with_whisper`] solo
//!   donde el binario ya está; sin él, `whisper_ausente`
//!   y el doble etiquetado. `piper` no tiene productor en
//!   el crate: aunque el binario estuviera, su síntesis
//!   real se declara `NOT_RUN` sin productor.
//! - Interrumpir jamás es una respuesta del usuario ni
//!   concede permiso alguno: el barge-in solo revoca lo
//!   pendiente por la vía humana existente
//!   ([`crate::guide::human_intervention`] con
//!   `RevokeGesture` + cancelación ACP) y los informes
//!   lo declaran (`asUserResponse:false`,
//!   `grantsPermission:false`). Ningún final de enunciado
//!   nace de una interrupción.

#![allow(dead_code)]

use std::io::{Read, Write};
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

/// Síntesis real con espeak-ng local ya presente dejando
/// el WAV en `wav_path`, propiedad del llamante (que lo
/// reproduce o lo borra): el texto entra por stdin, se
/// mide el proceso completo y se anota el tamaño. El
/// producto no retiene nada (`retained:false`): esa ruta
/// es ajena y quien llama decide su suerte. Sin binario
/// devuelve `espeak_ausente` (declarado, no fingido).
pub fn synthesize_with_espeak_wav(
    text: &str,
    wav_path: &std::path::Path,
) -> Result<SynthesisReport, &'static str> {
    let Some(binary) = find_binary("espeak-ng") else {
        return Err("espeak_ausente");
    };
    let started = Instant::now();
    let spawned = std::process::Command::new(&binary)
        .arg("-w")
        .arg(wav_path)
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
    let wav_bytes = std::fs::metadata(wav_path).map(|m| m.len()).unwrap_or(0);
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

/// Síntesis real y transitoria con espeak-ng local ya
/// presente: el WAV nace bajo `TMPDIR`, se mide el proceso
/// completo, se anota su tamaño y se borra —sin retención
/// por defecto—. Sin binario devuelve `espeak_ausente`.
pub fn synthesize_with_espeak(text: &str) -> Result<SynthesisReport, &'static str> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let wav = std::env::temp_dir().join(format!("begira-tts-{}-{}.wav", std::process::id(), stamp));
    let report = synthesize_with_espeak_wav(text, &wav);
    let _ = std::fs::remove_file(&wav);
    report
}

// ---------------------------------------------------------------------------
// Reproducción real e interrupción (BEG-148): el WAV suena
// por el destino por defecto del sistema vía `paplay`
// (PipeWire/Pulse cuando así está compuesto) y el barge-in
// lo corta durante la reproducción. Sin binario o sin
// servidor que responda, la vía es NOT_RUN con motivo
// cerrado — jamás un destino fingido.
// ---------------------------------------------------------------------------

/// Binario local de reproducción de la vía real.
pub const PLAYBACK_PLAYER: &str = "paplay";
/// Base registrada de la reproducción real.
pub const PLAYBACK_BASIS: &str = "voice.playback-paplay@v1";
/// Volumen lineal inicial de la reproducción (1/8 de la
/// unidad de `paplay`): la prueba suena baja por diseño.
pub const PLAYBACK_VOLUME: u32 = 8192;
/// Motivo `NOT_RUN` cerrado: no hay `paplay` en el `PATH`.
pub const PLAYBACK_NOT_RUN_NO_PLAYER: &str = "paplay_ausente";
/// Motivo `NOT_RUN` cerrado: el servidor de audio presente
/// no responde a la sonda (`pactl info`) o no hay testigo.
pub const PLAYBACK_NOT_RUN_NO_DEST: &str = "sin_destino_audio";

/// ¿Es `reason` un motivo `NOT_RUN` cerrado de reproducción?
pub fn playback_not_run_reason(reason: &str) -> bool {
    matches!(reason, PLAYBACK_NOT_RUN_NO_PLAYER | PLAYBACK_NOT_RUN_NO_DEST)
}

/// Lo que quedó lanzado al empezar una reproducción real.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackStarted {
    pub engine: &'static str,
    pub basis: &'static str,
    pub binary: String,
    pub child_pid: u32,
    pub stream_name: String,
    pub wav_bytes: u64,
    pub declared_duration_ms: u64,
}

impl PlaybackStarted {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"engine\":{},\"basis\":{},\"binary\":{},\"childPid\":{},\"streamName\":{},\"wavBytes\":{},\"declaredDurationMs\":{}}}",
            quoted(self.engine),
            quoted(self.basis),
            quoted(&self.binary),
            self.child_pid,
            quoted(&self.stream_name),
            self.wav_bytes,
            self.declared_duration_ms,
        )
    }
}

/// Informe de una interrupción de reproducción real ya
/// aplicada. `stream_seen_before`/`stream_gone_after` son
/// el testigo del servidor (`pactl list sink-inputs`
/// buscando el nombre único del flujo) o `None`/`null`
/// cuando no hay `pactl` o cuando la vía de sesión cortó
/// sin sondear antes (matar primero: la parada no espera
/// al testigo; el visto-antes solo se declara en las
/// rutas `play_*` con espera, que sondean durante la
/// reproducción). La ausencia del testigo jamás se
/// presenta como `false` medido. `resource_free` exige
/// proceso parado, una segunda reproducción que el
/// destino aceptó y el flujo ido cuando hay testigo.
/// `as_user_response` y `grants_permission` son siempre
/// `false`: interrumpir no es responder ni autorizar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackInterruptReport {
    pub engine: &'static str,
    pub basis: &'static str,
    pub real: bool,
    pub binary: String,
    pub child_pid: u32,
    pub stream_name: String,
    pub wav_bytes: u64,
    pub declared_duration_ms: u64,
    /// Del lanzamiento a la petición de corte.
    pub played_ms: u64,
    /// De la petición de corte al proceso parado.
    pub stop_latency_ms: u64,
    /// Del onset de habla (si lo hubo) al proceso parado.
    pub onset_stop_latency_ms: Option<u64>,
    pub stopped_before_end: bool,
    pub child_exited: bool,
    pub stream_seen_before: Option<bool>,
    pub stream_gone_after: Option<bool>,
    pub second_playback_ok: bool,
    pub resource_free: bool,
    pub witness: &'static str,
    pub as_user_response: bool,
    pub grants_permission: bool,
}

impl PlaybackInterruptReport {
    pub fn to_json(&self) -> String {
        let opt_bool = |v: Option<bool>| match v {
            Some(b) => b.to_string(),
            None => "null".to_string(),
        };
        let onset = match self.onset_stop_latency_ms {
            Some(v) => v.to_string(),
            None => "null".to_string(),
        };
        format!(
            "{{\"engine\":{},\"basis\":{},\"real\":{},\"binary\":{},\"childPid\":{},\"streamName\":{},\"wavBytes\":{},\"declaredDurationMs\":{},\"playedMs\":{},\"stopLatencyMs\":{},\"onsetStopLatencyMs\":{},\"stoppedBeforeEnd\":{},\"childExited\":{},\"streamSeenBefore\":{},\"streamGoneAfter\":{},\"secondPlaybackOk\":{},\"resourceFree\":{},\"witness\":{},\"asUserResponse\":{},\"grantsPermission\":{}}}",
            quoted(self.engine),
            quoted(self.basis),
            self.real,
            quoted(&self.binary),
            self.child_pid,
            quoted(&self.stream_name),
            self.wav_bytes,
            self.declared_duration_ms,
            self.played_ms,
            self.stop_latency_ms,
            onset,
            self.stopped_before_end,
            self.child_exited,
            opt_bool(self.stream_seen_before),
            opt_bool(self.stream_gone_after),
            self.second_playback_ok,
            self.resource_free,
            quoted(self.witness),
            self.as_user_response,
            self.grants_permission,
        )
    }
}

/// Duración declarada de un WAV PCM por su cabecera
/// canónica de 44 bytes (la que escribe [`write_wav`] y la
/// que emite espeak-ng). `None` si no parsea: el llamante
/// lo declara, no lo inventa.
fn wav_duration_ms(path: &std::path::Path) -> Option<u64> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 44];
    file.read_exact(&mut header).ok()?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return None;
    }
    let channels = u16::from_le_bytes([header[22], header[23]]) as u64;
    let rate = u32::from_le_bytes([header[24], header[25], header[26], header[27]]) as u64;
    let bits = u16::from_le_bytes([header[34], header[35]]) as u64;
    let data_bytes = u32::from_le_bytes([header[40], header[41], header[42], header[43]]) as u64;
    if channels == 0 || rate == 0 || bits == 0 || bits % 8 != 0 {
        return None;
    }
    let frames = data_bytes / (channels * (bits / 8));
    Some(frames * 1000 / rate)
}

fn unique_stamp() -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{}", std::process::id(), stamp)
}

// ---------------------------------------------------------------------------
// Sonda de motores locales: estado honesto por componente. El VAD es
// real en proceso; ASR/TTS reales solo donde el binario ya está;
// en otro caso doble etiquetado + NOT_RUN declarado. Sin red.
// ---------------------------------------------------------------------------

/// Puerta del destino real: si hay `pactl`, el servidor
/// debe responder a `pactl info`; sin `pactl` no hay
/// testigo y el propio `paplay` hace de puerta. Devuelve
/// la ruta del testigo cuando existe.
fn playback_dest_gate() -> Result<Option<std::path::PathBuf>, &'static str> {
    let Some(pactl) = find_binary("pactl") else {
        return Ok(None);
    };
    let spawned = std::process::Command::new(&pactl)
        .arg("info")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| PLAYBACK_NOT_RUN_NO_DEST)?;
    match run_with_deadline(spawned, Duration::from_secs(5)) {
        Ok(output) if output.status.success() => Ok(Some(pactl)),
        _ => Err(PLAYBACK_NOT_RUN_NO_DEST),
    }
}

/// Testigo del servidor: ¿sigue listado el flujo de nombre
/// único? `None` cuando no hay `pactl` o este no responde
/// (ausencia declarada, jamás un `false` inventado).
fn playback_stream_present(stream_name: &str, pactl: &std::path::Path) -> Option<bool> {
    let spawned = std::process::Command::new(pactl)
        .args(["list", "sink-inputs"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    match run_with_deadline(spawned, Duration::from_secs(5)) {
        Ok(output) if output.status.success() => {
            Some(String::from_utf8_lossy(&output.stdout).contains(stream_name))
        }
        _ => None,
    }
}

fn wait_stream_gone(stream_name: &str, pactl: &std::path::Path, timeout: Duration) -> Option<bool> {
    let deadline = Instant::now() + timeout;
    let mut last = playback_stream_present(stream_name, pactl);
    while last == Some(true) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        last = playback_stream_present(stream_name, pactl);
    }
    last
}

fn spawn_playback(
    binary: &std::path::Path,
    wav_path: &std::path::Path,
    stream_name: &str,
) -> Result<std::process::Child, &'static str> {
    std::process::Command::new(binary)
        .arg(format!("--volume={PLAYBACK_VOLUME}"))
        .arg(format!("--stream-name={stream_name}"))
        .arg(wav_path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "reproduccion_no_sostenida")
}

/// Espera acotada a la salida de un hijo ya cortado.
fn wait_child(child: &mut std::process::Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return false,
        }
    }
}

/// Segunda reproducción breve sobre el mismo WAV largo:
/// el destino acepta un flujo nuevo tras el corte y ese
/// también se para — el recurso quedó libre, no ocupado.
fn second_playback_ok(
    binary: &std::path::Path,
    wav_path: &std::path::Path,
    stream_name: &str,
) -> bool {
    let second_name = format!("{stream_name}-second");
    let Ok(mut child) = spawn_playback(binary, wav_path, &second_name) else {
        return false;
    };
    std::thread::sleep(Duration::from_millis(150));
    if matches!(child.try_wait(), Ok(Some(_))) {
        return false;
    }
    let _ = child.kill();
    wait_child(&mut child, Duration::from_secs(5))
}

/// Proceso de reproducción real en curso. La sesión lo
/// posee; soltar la sesión sin cortar lo mata el `Drop`.
#[derive(Debug)]
struct PlaybackHandle {
    child: std::process::Child,
    binary: String,
    binary_path: std::path::PathBuf,
    started: Instant,
    stream_name: String,
    pactl: Option<std::path::PathBuf>,
    wav_path: std::path::PathBuf,
    wav_bytes: u64,
    declared_duration_ms: u64,
}

impl PlaybackHandle {
    fn begin(wav_path: &std::path::Path) -> Result<Self, &'static str> {
        let binary_path = find_binary(PLAYBACK_PLAYER).ok_or(PLAYBACK_NOT_RUN_NO_PLAYER)?;
        let pactl = playback_dest_gate()?;
        let wav_bytes = std::fs::metadata(wav_path).map(|m| m.len()).unwrap_or(0);
        if wav_bytes == 0 {
            return Err("reproduccion_no_sostenida");
        }
        let stream_name = format!("begira-voice-{}", unique_stamp());
        let child = spawn_playback(&binary_path, wav_path, &stream_name)?;
        Ok(Self {
            child,
            binary: binary_path.display().to_string(),
            binary_path,
            started: Instant::now(),
            stream_name,
            pactl,
            wav_path: wav_path.to_path_buf(),
            wav_bytes,
            declared_duration_ms: wav_duration_ms(wav_path).unwrap_or(0),
        })
    }

    fn started_report(&self) -> PlaybackStarted {
        PlaybackStarted {
            engine: PLAYBACK_PLAYER,
            basis: PLAYBACK_BASIS,
            binary: self.binary.clone(),
            child_pid: self.child.id(),
            stream_name: self.stream_name.clone(),
            wav_bytes: self.wav_bytes,
            declared_duration_ms: self.declared_duration_ms,
        }
    }

    /// Testigo puntual del flujo antes del corte (`None`
    /// sin testigo `pactl`).
    fn stream_seen_now(&self) -> Option<bool> {
        self.pactl
            .as_deref()
            .and_then(|p| playback_stream_present(&self.stream_name, p))
    }

    /// Corta el proceso al vuelo y espera su salida,
    /// midiendo jugado y latencia de corte. La verificación
    /// del recurso va después ([`Self::finish_interrupt`])
    /// para no retrasar la parada cuando llama el barge-in.
    fn stop_child_now(&mut self) -> (u64, u64, bool) {
        let kill_at = Instant::now();
        let played_ms = kill_at.duration_since(self.started).as_millis() as u64;
        let _ = self.child.kill();
        let exited = wait_child(&mut self.child, Duration::from_secs(5));
        let stop_latency_ms = kill_at.elapsed().as_millis() as u64;
        (played_ms, stop_latency_ms, exited)
    }

    fn finish_interrupt(
        self,
        played_ms: u64,
        stop_latency_ms: u64,
        child_exited: bool,
        stream_seen_before: Option<bool>,
        onset_stop_latency_ms: Option<u64>,
    ) -> PlaybackInterruptReport {
        let stream_gone_after = self
            .pactl
            .as_deref()
            .and_then(|p| wait_stream_gone(&self.stream_name, p, Duration::from_secs(2)));
        let second_ok = child_exited
            && second_playback_ok(&self.binary_path, &self.wav_path, &self.stream_name);
        let stopped_before_end = child_exited
            && self.declared_duration_ms > 0
            && played_ms < self.declared_duration_ms;
        PlaybackInterruptReport {
            engine: PLAYBACK_PLAYER,
            basis: PLAYBACK_BASIS,
            real: true,
            binary: self.binary.clone(),
            child_pid: self.child.id(),
            stream_name: self.stream_name.clone(),
            wav_bytes: self.wav_bytes,
            declared_duration_ms: self.declared_duration_ms,
            played_ms,
            stop_latency_ms,
            onset_stop_latency_ms,
            stopped_before_end,
            child_exited,
            stream_seen_before,
            stream_gone_after,
            second_playback_ok: second_ok,
            resource_free: child_exited && second_ok && stream_gone_after != Some(true),
            witness: if self.pactl.is_some() {
                "pactl_list_sink_inputs"
            } else {
                "sin_pactl_solo_proceso_hijo"
            },
            as_user_response: false,
            grants_permission: false,
        }
    }
}

/// Sonda de la vía de reproducción real: presencia del
/// binario `paplay` en el `PATH` (mismo criterio que el
/// resto de la sonda). Que el servidor responda se prueba
/// al lanzar; ahí el motivo `sin_destino_audio` separa el
/// `NOT_RUN` honesto del fallo real.
pub fn probe_playback() -> EngineProbe {
    probe_binary(
        "playback",
        PLAYBACK_PLAYER,
        PLAYBACK_PLAYER,
        "sin binario local: reproduccion real NOT_RUN; la interrupcion en proceso sigue ejercitada sin destino",
    )
}

/// Reproduce un WAV por el destino real y lo interrumpe
/// tras `hold` (debe ser menor que la duración del WAV),
/// demostrando que la salida se detiene antes del final y
/// que el recurso queda libre. Sin `paplay` o sin servidor
/// responde el motivo `NOT_RUN` cerrado; si el proceso no
/// sostiene la reproducción habiendo servidor, es un
/// fallo real (`reproduccion_no_sostenida`).
pub fn play_wav_and_interrupt(
    wav_path: &std::path::Path,
    hold: Duration,
) -> Result<PlaybackInterruptReport, &'static str> {
    let mut handle = PlaybackHandle::begin(wav_path)?;
    let deadline = Instant::now() + hold;
    let mut seen: Option<bool> = None;
    loop {
        match handle.child.try_wait() {
            Ok(Some(_)) => {
                return Err(if handle.pactl.is_some() {
                    "reproduccion_no_sostenida"
                } else {
                    PLAYBACK_NOT_RUN_NO_DEST
                });
            }
            Ok(None) => {}
            Err(_) => return Err("reproduccion_no_sostenida"),
        }
        if seen != Some(true) {
            match handle.stream_seen_now() {
                Some(true) => seen = Some(true),
                Some(false) => {
                    if seen.is_none() {
                        seen = Some(false);
                    }
                }
                None => {}
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let (played_ms, stop_latency_ms, exited) = handle.stop_child_now();
    Ok(handle.finish_interrupt(played_ms, stop_latency_ms, exited, seen, None))
}

/// Como [`play_wav_and_interrupt`] pero escribiendo el WAV
/// desde muestras PCM 16 kHz mono bajo `TMPDIR` y
/// borrándolo al terminar, haya o no entorno.
pub fn play_samples_and_interrupt(
    samples: &[i16],
    hold: Duration,
) -> Result<PlaybackInterruptReport, &'static str> {
    let dir = std::env::temp_dir().join(format!("begira-play-{}", unique_stamp()));
    std::fs::create_dir_all(&dir).map_err(|_| "temporal_no_escribible")?;
    let wav = dir.join("reproduccion.wav");
    let written = write_wav(&wav, samples);
    let result = match written {
        Ok(_) => play_wav_and_interrupt(&wav, hold),
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_dir_all(&dir);
    result
}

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
    /// Había reproducción real en curso y quedó cortada.
    pub playback_interrupted: bool,
    /// Del onset de habla al proceso de reproducción parado.
    pub playback_stop_latency_ms: Option<u64>,
    /// El destino quedó libre tras el corte (ver
    /// [`PlaybackInterruptReport::resource_free`]).
    pub playback_resource_free: Option<bool>,
    /// El informe completo de la reproducción, si la hubo.
    pub playback: Option<PlaybackInterruptReport>,
    /// Siempre `false`: interrumpir no es la respuesta de
    /// la persona (BEG-148, AC3).
    pub as_user_response: bool,
    /// Siempre `false`: interrumpir no concede permiso alguno.
    pub grants_permission: bool,
}

impl BargeInReport {
    pub fn to_json(&self) -> String {
        let acp = match &self.acp_cancel_json {
            Some(c) => quoted(c),
            None => "null".to_string(),
        };
        let opt_u64 = |v: Option<u64>| match v {
            Some(n) => n.to_string(),
            None => "null".to_string(),
        };
        let opt_bool = |v: Option<bool>| match v {
            Some(b) => b.to_string(),
            None => "null".to_string(),
        };
        let playback = match &self.playback {
            Some(p) => p.to_json(),
            None => "null".to_string(),
        };
        format!(
            "{{\"stoppedResponse\":{},\"stopLatencyMs\":{},\"guidePaused\":{},\"turnCancelled\":{},\"delegateCancelled\":{},\"acpCancel\":{},\"intervention\":{},\"playbackInterrupted\":{},\"playbackStopLatencyMs\":{},\"playbackResourceFree\":{},\"playback\":{},\"asUserResponse\":{},\"grantsPermission\":{}}}",
            self.stopped_response,
            self.stop_latency_ms,
            self.guide_paused,
            self.turn_cancelled,
            self.delegate_cancelled,
            acp,
            self.intervention_json,
            self.playback_interrupted,
            opt_u64(self.playback_stop_latency_ms),
            opt_bool(self.playback_resource_free),
            playback,
            self.as_user_response,
            self.grants_permission,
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
    playback: Option<PlaybackHandle>,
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
            playback: None,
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
        // La voz que suena se para ya, sin verificación:
        // revocar no espera a testigos del servidor.
        if let Some(mut handle) = self.playback.take() {
            handle.stop_child_now();
        }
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

    pub fn playback_active(&self) -> bool {
        self.playback.is_some()
    }

    /// Empieza a sonar de verdad el WAV dado por el
    /// destino por defecto del sistema y lo registra como
    /// la respuesta en curso: el barge-in la cortará al
    /// vuelo. Con reproducción ya activa falla cerrado
    /// (`reproduccion_ya_activa`); sin `paplay` o sin
    /// servidor, el motivo `NOT_RUN` cerrado — jamás un
    /// destino fingido y jamás texto sin sonido presentado
    /// como reproducción.
    pub fn begin_response_playback(
        &mut self,
        wav_path: &std::path::Path,
        text: &str,
    ) -> Result<PlaybackStarted, &'static str> {
        if self.playback.is_some() {
            return Err("reproduccion_ya_activa");
        }
        let handle = PlaybackHandle::begin(wav_path)?;
        let started = handle.started_report();
        self.speaking_text = Some(text.to_string());
        self.playback = Some(handle);
        Ok(started)
    }

    /// Corta la reproducción real en curso, si la hay, y
    /// verifica que el recurso quedó libre. No toca guía,
    /// turno ni delegación: para eso está [`Self::barge_in`],
    /// que además aplica la intervención humana.
    pub fn interrupt_playback(&mut self) -> Option<PlaybackInterruptReport> {
        let mut handle = self.playback.take()?;
        // Se mata primero: sondear al servidor antes del
        // corte retrasaría la parada que se está midiendo.
        // El «visto antes» queda `null` en esta vía (solo
        // las rutas con espera `play_*` lo sondean sin
        // retrasar el corte); el «ido después» sí se verifica.
        let (played_ms, stop_latency_ms, exited) = handle.stop_child_now();
        // La latencia onset→parado se captura aquí, al
        // salir el proceso; la verificación posterior no
        // infla la medida de la parada.
        let onset_stop = self
            .speech_onset
            .map(|o| o.elapsed().as_millis() as u64);
        self.speaking_text = None;
        Some(handle.finish_interrupt(
            played_ms,
            stop_latency_ms,
            exited,
            None,
            onset_stop,
        ))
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
    /// del onset a la intervención ya aplicada. Si la
    /// respuesta sonaba de verdad ([`Self::begin_response_playback`]),
    /// su proceso se corta primero y la latencia del onset
    /// a la salida del proceso va en el informe
    /// (`playbackStopLatencyMs`), con la verificación de
    /// recurso libre tras la intervención. Interrumpir
    /// jamás cuenta como respuesta de la persona ni
    /// concede permiso: solo revoca (`asUserResponse:false`,
    /// `grantsPermission:false`). Sin respuesta activa
    /// devuelve `None`: dictar no interrumpe lo que no suena.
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
        // Primero el sonido: el proceso se corta al vuelo
        // y su latencia se mide del onset a la salida. La
        // verificación del recurso (testigo y segunda
        // reproducción) espera a que la intervención ya
        // esté aplicada, para no retrasar la pausa.
        let mut pending_playback = None;
        if let Some(mut handle) = self.playback.take() {
            // Sin sonda previa: el onset→parado no espera
            // a un proceso testigo. El «visto antes» va
            // `null` en esta vía; el recurso se verifica
            // tras la intervención.
            let (played_ms, stop_latency_ms, exited) = handle.stop_child_now();
            let onset_stop = onset.elapsed().as_millis() as u64;
            pending_playback = Some((handle, played_ms, stop_latency_ms, exited, onset_stop));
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
        let playback =
            pending_playback.map(|(handle, played_ms, stop_latency_ms, exited, onset_stop)| {
                handle.finish_interrupt(
                    played_ms,
                    stop_latency_ms,
                    exited,
                    None,
                    Some(onset_stop),
                )
            });
        let acp_cancel_json = acp_session_id.map(crate::acp::render_escalation_cancel);
        Some(BargeInReport {
            stopped_response: true,
            stop_latency_ms,
            guide_paused: intervention.guide_paused,
            turn_cancelled: intervention.turn_cancelled,
            delegate_cancelled: intervention.delegate_cancelled,
            intervention_json: intervention.to_json(),
            acp_cancel_json,
            playback_interrupted: playback.is_some(),
            playback_stop_latency_ms: playback
                .as_ref()
                .and_then(|p| p.onset_stop_latency_ms),
            playback_resource_free: playback.as_ref().map(|p| p.resource_free),
            playback,
            as_user_response: false,
            grants_permission: false,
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

impl Drop for VoiceSession {
    fn drop(&mut self) {
        // Soltar la sesión nunca deja sonar un proceso:
        // sin corte explícito, el hijo se mata aquí.
        if let Some(mut handle) = self.playback.take() {
            handle.stop_child_now();
        }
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

    // -- BEG-148: reproducción real, corte al vuelo y recurso libre.

    fn tone_samples(seconds: u32) -> Vec<i16> {
        let total = SAMPLE_RATE as usize * seconds as usize;
        (0..total)
            .map(|i| {
                (1200.0 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / SAMPLE_RATE as f64)
                    .sin()) as i16
            })
            .collect()
    }

    fn afirmar_interrupcion_real(
        rep: &PlaybackInterruptReport,
        played_min_ms: u64,
        exigir_visto_antes: bool,
    ) {
        assert!(rep.real, "reproduccion real etiquetada: {rep:?}");
        assert_eq!(rep.engine, PLAYBACK_PLAYER);
        assert_eq!(rep.basis, PLAYBACK_BASIS);
        assert!(rep.child_exited, "el proceso paro: {rep:?}");
        assert!(
            rep.stopped_before_end,
            "cortado antes del final (played_ms={}, declared_duration_ms={})",
            rep.played_ms, rep.declared_duration_ms
        );
        assert!(
            rep.played_ms >= played_min_ms,
            "sono al menos el tiempo pedido: {} ms",
            rep.played_ms
        );
        assert!(
            rep.played_ms < rep.declared_duration_ms,
            "no llego al final del WAV"
        );
        assert!(
            rep.stop_latency_ms < 5000,
            "corte acotado en el tiempo: {} ms",
            rep.stop_latency_ms
        );
        assert!(
            rep.second_playback_ok,
            "el destino acepto una segunda reproduccion tras el corte: {rep:?}"
        );
        assert!(rep.resource_free, "recurso libre tras interrumpir: {rep:?}");
        assert!(!rep.as_user_response && !rep.grants_permission, "{rep:?}");
        if rep.witness == "pactl_list_sink_inputs" {
            if exigir_visto_antes {
                assert_eq!(
                    rep.stream_seen_before,
                    Some(true),
                    "testigo del servidor: el flujo estuvo listado antes del corte"
                );
            } else {
                assert_eq!(
                    rep.stream_seen_before,
                    None,
                    "via de sesion: sin sonda previa declarada (null), nunca fingida"
                );
            }
            assert_eq!(
                rep.stream_gone_after,
                Some(false),
                "testigo del servidor: el flujo salio de la lista tras el corte"
            );
        }
        println!("BEG148-PLAYBACK-REAL {}", rep.to_json());
    }

    #[test]
    fn beg148_reproduccion_real_interrumpida_libera_el_destino() {
        let samples = tone_samples(12);
        match play_samples_and_interrupt(&samples, Duration::from_millis(600)) {
            Ok(rep) => afirmar_interrupcion_real(&rep, 500, true),
            Err(reason) if playback_not_run_reason(reason) => {
                // NOT_RUN por vía destino, con la sonda como
                // evidencia; el camino real más cercano (el
                // barge-in en proceso sobre PCM doble
                // etiquetado) se ejercita y se etiqueta.
                let sonda = probe_playback();
                println!(
                    "BEG148-PLAYBACK NOT_RUN motivo={reason} sonda={}",
                    render_probe_json(&[sonda])
                );
                let mut g = guide();
                let mut turn = TurnManager::new("dest-1".to_string());
                let mut delegate = WebDelegateManager::new();
                let mut s = VoiceSession::new();
                s.grant_mic();
                s.begin_response("respuesta en curso");
                s.push_frame(&speech_frame(), Instant::now()).unwrap();
                let report = s
                    .barge_in(&mut g, &mut turn, &mut delegate, None, Instant::now())
                    .expect("barge-in en proceso sobre el camino cercano");
                assert!(report.stopped_response);
                assert!(!report.playback_interrupted, "sin destino no hay proceso que cortar");
                println!(
                    "BEG148-PLAYBACK NOT_RUN camino_cercano=barge_in_sesion_pcm_doble_es_real_proceso reproduccion=not_run"
                );
            }
            Err(other) => {
                panic!("BEG148-PLAYBACK fallo real no clasificado como NOT_RUN: {other}")
            }
        }
    }

    #[test]
    fn beg148_sintesis_real_reproducida_e_interrumpida() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let wav = std::env::temp_dir().join(format!(
            "begira-beg148-tts-{}-{}.wav",
            std::process::id(),
            stamp
        ));
        let texto = "Pausa la guía, por favor. ".repeat(16);
        match synthesize_with_espeak_wav(&texto, &wav) {
            Ok(report) => {
                let played = play_wav_and_interrupt(&wav, Duration::from_millis(700));
                let _ = std::fs::remove_file(&wav);
                assert!(report.real, "sintesis real etiquetada: {report:?}");
                assert_eq!(report.engine, "espeak-ng");
                assert!(!report.retained, "el producto no retiene el WAV: {report:?}");
                assert!(report.wav_bytes > 44, "WAV de voz con datos: {report:?}");
                println!(
                    "BEG148-TTS-REAL elapsed_ms={} wav_bytes={} retained={}",
                    report.elapsed_ms, report.wav_bytes, report.retained
                );
                match played {
                    Ok(rep) => {
                        assert!(
                            rep.declared_duration_ms > 7000,
                            "el WAV espeak es largo: {} ms",
                            rep.declared_duration_ms
                        );
                        afirmar_interrupcion_real(&rep, 600, true);
                    }
                    Err(reason) if playback_not_run_reason(reason) => {
                        println!(
                            "BEG148-E2E NOT_RUN motivo={reason} (sintesis real medida; reproduccion real not_run)"
                        );
                    }
                    Err(other) => {
                        panic!("BEG148-E2E fallo real reproduciendo el WAV de espeak: {other}")
                    }
                }
            }
            Err("espeak_ausente") => {
                let _ = std::fs::remove_file(&wav);
                assert!(find_binary("espeak-ng").is_none());
                println!(
                    "BEG148-TTS-REAL NOT_RUN motivo=espeak_ausente sonda={}",
                    render_probe_json(&probe_engines())
                );
            }
            Err(other) => {
                let _ = std::fs::remove_file(&wav);
                panic!("BEG148-TTS-REAL fallo real de sintesis: {other}")
            }
        }
    }

    #[test]
    fn beg148_revocar_detiene_la_reproduccion_real() {
        let dir = std::env::temp_dir().join(format!("begira-beg148-revoke-{}", unique_stamp()));
        std::fs::create_dir_all(&dir).expect("temporal de la prueba");
        let wav = dir.join("tono.wav");
        write_wav(&wav, &tone_samples(12)).expect("WAV de la prueba");
        let mut s = VoiceSession::new();
        s.grant_mic();
        match s.begin_response_playback(&wav, "respuesta larga en curso") {
            Ok(started) => {
                assert!(s.playback_active() && s.response_active(), "reproduccion activa");
                assert_eq!(
                    s.begin_response_playback(&wav, "otra respuesta"),
                    Err("reproduccion_ya_activa"),
                    "segunda reproduccion simultanea falla cerrado"
                );
                std::thread::sleep(Duration::from_millis(300));
                {
                    let handle = s.playback.as_mut().expect("proceso en curso");
                    assert!(
                        matches!(handle.child.try_wait(), Ok(None)),
                        "el proceso sigue sonando antes de revocar"
                    );
                }
                s.revoke_mic("prueba beg148");
                assert!(!s.playback_active(), "revocar paro el proceso");
                assert!(!s.response_active(), "revocar paro la respuesta");
                if let Some(pactl) = find_binary("pactl") {
                    let gone = wait_stream_gone(
                        &started.stream_name,
                        &pactl,
                        Duration::from_secs(2),
                    );
                    assert_eq!(gone, Some(false), "testigo: flujo fuera del servidor");
                }
                println!(
                    "BEG148-REVOKE-PLAYBACK proceso_parado stream={} started={}",
                    started.stream_name,
                    started.to_json()
                );
            }
            Err(reason) if playback_not_run_reason(reason) => {
                println!(
                    "BEG148-REVOKE-PLAYBACK NOT_RUN motivo={reason} sonda={}",
                    render_probe_json(&[probe_playback()])
                );
            }
            Err(other) => {
                panic!("BEG148-REVOKE-PLAYBACK fallo real al lanzar: {other}")
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn beg148_barge_in_corta_la_reproduccion_real() {
        let dir = std::env::temp_dir().join(format!("begira-beg148-barge-{}", unique_stamp()));
        std::fs::create_dir_all(&dir).expect("temporal de la prueba");
        let wav = dir.join("tono.wav");
        write_wav(&wav, &tone_samples(12)).expect("WAV de la prueba");
        let mut g = guide();
        let mut turn = TurnManager::new("dest-148c".to_string());
        let now = Instant::now();
        turn.grant(now, "agente-a", "demo", 7, 7, Some(4242), 30_000)
            .expect("concesión de turno");
        let mut delegate = WebDelegateManager::new();
        let pres = delegate
            .present(&delegate_entry(), "doc-1", "exportar el formulario")
            .expect("presentación");
        delegate.grant(&pres, true, 0, now).expect("concesión de delegación");
        let mut s = VoiceSession::new();
        s.grant_mic();
        match s.begin_response_playback(&wav, "respuesta larga en curso") {
            Ok(started) => {
                assert!(s.playback_active() && s.response_active());
                std::thread::sleep(Duration::from_millis(300));
                // Onset de habla sobre la reproducción en curso.
                let onset_at = Instant::now();
                let out = s.push_frame(&speech_frame(), onset_at).unwrap();
                assert!(out.speech_started, "onset registrado");
                let report = s
                    .barge_in(&mut g, &mut turn, &mut delegate, Some("sesion-acp-148"), Instant::now())
                    .expect("barge-in aplicado");
                assert!(report.stopped_response);
                assert!(report.playback_interrupted, "habia proceso que cortar: {report:?}");
                assert!(!s.playback_active() && !s.response_active(), "nada sigue sonando");
                let latency = report
                    .playback_stop_latency_ms
                    .expect("latencia onset→proceso parado medida");
                assert!(latency < 5000, "corte acotado: {latency} ms");
                assert_eq!(report.playback_resource_free, Some(true), "{report:?}");
                assert!(s.finals().is_empty(), "el corte no fabrica respuesta del usuario");
                assert!(!report.as_user_response && !report.grants_permission);
                assert!(report.guide_paused && report.turn_cancelled && report.delegate_cancelled);
                let pb = report.playback.as_ref().expect("informe de reproduccion");
                assert_eq!(pb.stream_name, started.stream_name);
                afirmar_interrupcion_real(pb, 200, false);
                assert!(
                    pb.onset_stop_latency_ms.is_some_and(|v| v < 5000),
                    "onset→parado en el informe de reproduccion: {pb:?}"
                );
                println!(
                    "BEG148-BARGE-IN-PLAYBACK onset_stop_latency_ms={latency} stopped_before_end={}",
                    pb.stopped_before_end
                );
            }
            Err(reason) if playback_not_run_reason(reason) => {
                println!(
                    "BEG148-BARGE-IN-PLAYBACK NOT_RUN motivo={reason} sonda={}",
                    render_probe_json(&[probe_playback()])
                );
                // Camino cercano real en proceso, etiquetado.
                s.begin_response("respuesta larga en curso");
                s.push_frame(&speech_frame(), Instant::now()).unwrap();
                let report = s
                    .barge_in(&mut g, &mut turn, &mut delegate, None, Instant::now())
                    .expect("barge-in en proceso");
                assert!(report.stopped_response && !report.playback_interrupted);
                println!("BEG148-BARGE-IN-PLAYBACK NOT_RUN camino_cercano=barge_in_sesion_sin_destino");
            }
            Err(other) => {
                panic!("BEG148-BARGE-IN-PLAYBACK fallo real al lanzar: {other}")
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn beg148_interrumpir_jamas_es_respuesta_ni_concede_permiso() {
        use crate::turn::StatusView;
        // Caso A: nada concedido. Interrumpir no concede
        // turno ni delegación y no crea ningún final.
        let mut g = guide();
        let mut turn = TurnManager::new("dest-148a".to_string());
        let mut delegate = WebDelegateManager::new();
        let mut s = VoiceSession::new();
        s.grant_mic();
        s.begin_response("respuesta en curso");
        s.push_frame(&speech_frame(), Instant::now()).unwrap();
        assert!(s.finals().is_empty() && s.utterances_completed == 0);
        let report = s
            .barge_in(
                &mut g,
                &mut turn,
                &mut delegate,
                Some("sesion-acp-148"),
                Instant::now(),
            )
            .expect("barge-in aplicado");
        assert!(report.stopped_response);
        assert!(
            !report.turn_cancelled && !report.delegate_cancelled,
            "no había nada que cancelar: {report:?}"
        );
        assert!(!report.as_user_response && !report.grants_permission, "{report:?}");
        assert!(
            s.finals().is_empty() && s.utterances_completed == 0,
            "interrumpir no cierra enunciado ni fabrica respuesta del usuario"
        );
        assert!(!s.response_active());
        let (view, _) = turn.status(Instant::now(), 0);
        assert!(
            matches!(view, StatusView::None { .. } | StatusView::Dead { .. }),
            "sin turno vivo tras interrumpir"
        );
        assert!(delegate.pending_tool_name().is_none());
        assert!(delegate.record().is_none(), "ninguna delegación nació de la interrupción");
        assert_eq!(g.view_now("x", "y").status, "paused");
        let json = report.to_json();
        assert!(json.contains("\"asUserResponse\":false"), "{json}");
        assert!(json.contains("\"grantsPermission\":false"), "{json}");
        assert!(json.contains("\"playbackInterrupted\":false"), "{json}");
        println!("BEG148-AC3-A {json}");

        // Caso B: turno y delegación concedidos. Interrumpir
        // revoca lo pendiente; sigue sin conceder ni responder.
        let mut g2 = guide();
        let mut turn2 = TurnManager::new("dest-148b".to_string());
        let now2 = Instant::now();
        turn2
            .grant(now2, "agente-a", "demo", 7, 7, Some(4242), 30_000)
            .expect("concesión de turno");
        let mut delegate2 = WebDelegateManager::new();
        let pres = delegate2
            .present(&delegate_entry(), "doc-1", "exportar el formulario")
            .expect("presentación");
        delegate2.grant(&pres, true, 0, now2).expect("concesión de delegación");
        let mut s2 = VoiceSession::new();
        s2.grant_mic();
        s2.begin_response("respuesta en curso");
        s2.push_frame(&speech_frame(), Instant::now()).unwrap();
        let finales_antes = s2.finals().len();
        let report2 = s2
            .barge_in(&mut g2, &mut turn2, &mut delegate2, None, Instant::now())
            .expect("barge-in aplicado");
        assert!(report2.turn_cancelled && report2.delegate_cancelled, "{report2:?}");
        assert!(!report2.as_user_response && !report2.grants_permission);
        assert_eq!(s2.finals().len(), finales_antes, "sin final nuevo por interrumpir");
        let (view2, _) = turn2.status(Instant::now(), 0);
        assert!(
            matches!(view2, StatusView::None { .. } | StatusView::Dead { .. }),
            "turno revocado, jamás concedido por la interrupción"
        );
        assert!(delegate2.pending_tool_name().is_none());
        println!("BEG148-AC3-B {}", report2.to_json());
    }

    #[test]
    fn beg148_dimensiones_asr_tts_playback_medidas_o_not_run() {
        let probes = probe_engines();
        let by_id = |id: &str| {
            probes
                .iter()
                .find(|p| p.id == id)
                .expect("componente en sonda")
        };
        // ASR real: medido donde hay binario; NOT_RUN cerrado sin él.
        let asr = by_id("whisper");
        match find_binary("whisper") {
            Some(_) => {
                assert_eq!(asr.state, EngineState::Real);
                let started = Instant::now();
                let texto = recognize_with_whisper(&tone_samples(1))
                    .expect("whisper real ejercitado con latencia medida");
                println!(
                    "BEG148-ASR-REAL elapsed_ms={} chars={}",
                    started.elapsed().as_millis(),
                    texto.chars().count()
                );
            }
            None => {
                assert_eq!(asr.state, EngineState::DoubleOnlyNotRun);
                assert_eq!(
                    recognize_with_whisper(&speech_frame()),
                    Err("whisper_ausente"),
                    "sin binario jamás un texto fingido"
                );
                println!(
                    "BEG148-ASR-REAL NOT_RUN motivo=sin_binario_whisper nota={}",
                    asr.note
                );
            }
        }
        // Piper: sin productor en el crate, NOT_RUN en todo caso.
        let piper = by_id("piper");
        match find_binary("piper") {
            Some(path) => println!(
                "BEG148-TTS-PIPER NOT_RUN motivo=sin_productor_en_el_crate binario={}",
                path.display()
            ),
            None => {
                assert_eq!(piper.state, EngineState::DoubleOnlyNotRun);
                println!(
                    "BEG148-TTS-PIPER NOT_RUN motivo=sin_binario_piper nota={}",
                    piper.note
                );
            }
        }
        // Espeak: la medida está en beg148_sintesis_real_*; aquí, coherencia.
        let espeak = by_id("espeak-ng");
        match find_binary("espeak-ng") {
            Some(_) => assert_eq!(espeak.state, EngineState::Real),
            None => assert_eq!(espeak.state, EngineState::DoubleOnlyNotRun),
        }
        // Reproducción: la sonda casa con el binario presente.
        let pb = probe_playback();
        match find_binary(PLAYBACK_PLAYER) {
            Some(_) => assert_eq!(pb.state, EngineState::Real),
            None => {
                assert_eq!(pb.state, EngineState::DoubleOnlyNotRun);
                assert!(pb.note.contains("NOT_RUN"), "{}", pb.note);
            }
        }
        println!("BEG148-PLAYBACK-SONDA {}", render_probe_json(&[pb]));
    }
}
