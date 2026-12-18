#!/usr/bin/env python3
"""Medición de voz local (BEG-133): latencia real de los motores
ya presentes en esta máquina, sin descargar ni instalar nada.

- TTS real: espeak-ng/piper si están en PATH (WAV transitorio
  bajo TMPDIR, borrado tras medir; sin retención).
- ASR real: whisper si está en PATH; sin binario se declara
  NOT_RUN (jamás una transcripción fingida).
- El VAD es DSP en proceso del crate (sin binario): su latencia
  de onset la mide el test Rust `beg133_barge_in_*`.
"""

import json
import os
import statistics
import subprocess
import tempfile
import time


def probe(binary):
    path = None
    for directory in os.environ.get("PATH", "").split(os.pathsep):
        candidate = os.path.join(directory, binary)
        if os.path.isfile(candidate):
            path = candidate
            break
    if path is None:
        return None
    try:
        out = subprocess.run(
            [path, "--version"], capture_output=True, text=True, timeout=5
        )
        version = (out.stdout or out.stderr).splitlines()[0].strip() if (out.stdout or out.stderr) else None
    except Exception:
        version = None
    return {"binary": path, "version": version}


def measure_espeak(binary_path, reps=5):
    text = "Pausa la guía, por favor."
    samples_ms = []
    wav_bytes = 0
    for _ in range(reps):
        with tempfile.TemporaryDirectory() as tmp:
            wav = os.path.join(tmp, "frase.wav")
            started = time.perf_counter()
            subprocess.run(
                [binary_path, "-w", wav],
                input=text,
                capture_output=True,
                text=True,
                timeout=30,
                check=True,
            )
            elapsed_ms = (time.perf_counter() - started) * 1000.0
            wav_bytes = os.path.getsize(wav)
            samples_ms.append(round(elapsed_ms, 1))
    return {
        "engine": "espeak-ng",
        "real": True,
        "reps": reps,
        "latency_ms_median": round(statistics.median(samples_ms), 1),
        "latency_ms_min": min(samples_ms),
        "latency_ms_max": max(samples_ms),
        "wav_bytes_last": wav_bytes,
        "retained": False,
    }


def main():
    whisper = probe("whisper")
    piper = probe("piper")
    espeak = probe("espeak-ng")
    result = {
        "asr_whisper": (
            {"state": "real", **whisper} if whisper else {"state": "double_only_not_run", "note": "NOT_RUN sin binario local"}
        ),
        "tts_piper": (
            {"state": "real", **piper} if piper else {"state": "double_only_not_run", "note": "NOT_RUN sin binario local"}
        ),
        "tts_espeak": ({"state": "real", **espeak} if espeak else {"state": "double_only_not_run", "note": "NOT_RUN sin binario local"}),
    }
    if espeak:
        result["tts_espeak_measured"] = measure_espeak(espeak["binary"])
    result["cloud_voice"] = False
    result["local_first"] = True
    print(json.dumps(result, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
