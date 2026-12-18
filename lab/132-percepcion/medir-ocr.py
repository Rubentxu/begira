#!/usr/bin/env python3
"""Medicion local del OCR real (tesseract ya presente, sin instalar
ni descargar nada) sobre una imagen Canvas sintetica etiquetada.

Genera con PIL una imagen con 4 etiquetas de UI pintada (sin DOM),
corre `tesseract <img> stdout --psm 6` 5 veces midiendo el wall-time
del proceso hijo, y emite JSON con precision (etiquetas exactas
presentes en la salida) y latencias. La imagen es sintetica declarada;
el reconocedor y la temporizacion son reales.

Uso: TMPDIR=/dev/shm python3 lab/132-percepcion/medir-ocr.py
"""
import glob, json, statistics, subprocess, sys, tempfile, time
from PIL import Image, ImageDraw, ImageFont

LABELS = ["ACEPTAR", "GUARDAR", "CANCELAR", "Exportar informe"]
REPS = 5

def font_path():
    hits = glob.glob("/usr/share/fonts/**/LiberationSans-Regular.ttf", recursive=True)
    return hits[0] if hits else None

def main():
    fp = font_path()
    img = Image.new("L", (900, 320), 255)
    d = ImageDraw.Draw(img)
    font = ImageFont.truetype(fp, 48) if fp else ImageFont.load_default()
    y = 20
    for text in LABELS:
        d.text((20, y), text, fill=0, font=font)
        y += 72
    with tempfile.TemporaryDirectory(prefix="beg132-ocr-") as tmp:
        path = f"{tmp}/canvas-labels.png"
        img.save(path)
        version = subprocess.run(["tesseract", "--version"], capture_output=True, text=True)
        ver = version.stdout.splitlines()[0] if version.stdout else "ausente"
        lat = []
        hits_total = 0
        last_out = ""
        for _ in range(REPS):
            t0 = time.perf_counter()
            r = subprocess.run(["tesseract", path, "stdout", "--psm", "6"],
                               capture_output=True, text=True)
            lat.append((time.perf_counter() - t0) * 1000)
            last_out = r.stdout
            hits_total += sum(1 for lab in LABELS if lab in r.stdout)
    acc = hits_total / (len(LABELS) * REPS)
    print(json.dumps({
        "runtime": ver,
        "font": fp,
        "labels": LABELS,
        "reps": REPS,
        "exact_label_hits": hits_total,
        "exact_label_total": len(LABELS) * REPS,
        "accuracy": round(acc, 4),
        "latency_ms_median": round(statistics.median(lat), 1),
        "latency_ms_min": round(min(lat), 1),
        "latency_ms_max": round(max(lat), 1),
        "sample_output": last_out.strip(),
        "note": "imagen sintetica declarada (PIL); tesseract y temporizacion reales; sin GPU (CPU)",
    }, ensure_ascii=False))
    return 0

if __name__ == "__main__":
    sys.exit(main())
