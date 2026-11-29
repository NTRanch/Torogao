#!/usr/bin/env python3
"""HV proof scene — post: kinetic-UI overlays, audio arms, final mux.

Everything is file work; nothing is played (audio silence rule).
Overlays implement local-kinetic-ui: bottom dialogue panel + name tag,
typewriter reveal from scene.json's per-char schedule (punctuation
pauses already encoded by author.py), blip events only while typing,
emphasis pop on the command word, one OE-1b-safe flash beat, and a
terminal fade. Audio arms: Prima voice (admitted clone route files),
Lux blips, a generated ambient pad, generated room tone.
"""
import json, math, subprocess, wave
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFont

W = Path("/home/phaedrus/.local/share/pax/hv-proof-scene-20261129/wt/hv-proof-scene")
FPS = 24; FRAMES = 1800; SR = 44100
scene = json.loads((W / "scene.json").read_text())
FONT = "/usr/share/fonts/noto/NotoSans-Regular.ttf"
FONTB = "/usr/share/fonts/noto/NotoSans-Bold.ttf"
f_text = ImageFont.truetype(FONT, 29)
f_text_big = ImageFont.truetype(FONT, 37)
f_name = ImageFont.truetype(FONTB, 22)
ACCENT = {"prima": (232, 160, 175, 255), "lux": (110, 205, 195, 255)}
NAMES = {"prima": "PRIMA", "lux": "LUX"}

OV = W / "overlays"; OV.mkdir(exist_ok=True)

def wrap(text, font, maxw):
    words, lines, cur = text.split(), [], ""
    d = ImageDraw.Draw(Image.new("RGBA", (10, 10)))
    for wd in words:
        t = (cur + " " + wd).strip()
        if d.textlength(t, font=font) <= maxw or not cur: cur = t
        else: lines.append(cur); cur = wd
    if cur: lines.append(cur)
    return lines

def panel_img(line, nchars, alpha, big=False):
    img = Image.new("RGBA", (1280, 720), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    font = f_text_big if big else f_text
    text = line["text"][:nchars]
    lines = wrap(text, font, 1060) if text else []
    ph = 118 if len(lines) <= 2 else 148
    x0, y0, x1, y1 = 90, 720 - 36 - ph, 1190, 720 - 36
    a = int(208 * alpha)
    d.rounded_rectangle([x0, y0, x1, y1], 14, fill=(7, 10, 15, a),
                        outline=(*ACCENT[line["speaker"]][:3], int(200 * alpha)), width=2)
    d.rounded_rectangle([x0 + 18, y0 - 16, x0 + 138, y0 + 14], 7,
                        fill=(*ACCENT[line["speaker"]][:3], int(235 * alpha)))
    d.text((x0 + 34, y0 - 12), NAMES[line["speaker"]], font=f_name,
           fill=(10, 12, 16, int(255 * alpha)))
    for i, ln in enumerate(lines):
        d.text((x0 + 34, y0 + 26 + i * 40), ln, font=font, fill=(238, 240, 244, int(255 * alpha)))
    return img

flash = scene["flash"]
def flash_alpha(f):
    s = flash["start"]
    if f < s or f > s + flash["up"] + flash["hold"] + flash["down"]: return 0.0
    if f < s + flash["up"]: return flash["alpha"] * (f - s + 1) / flash["up"]
    if f < s + flash["up"] + flash["hold"]: return flash["alpha"]
    return flash["alpha"] * (1 - (f - s - flash["up"] - flash["hold"] + 1) / flash["down"])

cache = {}
def state_img(key, maker):
    if key not in cache:
        p = OV / f"state-{len(cache):04d}.png"
        maker().save(p)
        cache[key] = p
    return cache[key]

for f in range(FRAMES):
    line = next((L for L in scene["dialogue"] if L["start"] <= f < L["end"]), None)
    fa = flash_alpha(f)
    if line is None and fa <= 0:
        key = ("blank",)
        img = state_img(key, lambda: Image.new("RGBA", (1280, 720), (0, 0, 0, 0)))
    else:
        if line is not None:
            nch = sum(1 for r in line["reveal"] if r <= f)
            pop_in = min(1.0, (f - line["start"] + 1) / 3)
            big = line["text"] == "Sleep." and f < line["start"] + 6
            key = ("line", id(line), nch, round(pop_in, 2), big, round(fa, 2))
            def make(line=line, nch=nch, pop_in=pop_in, big=big, fa=fa):
                im = panel_img(line, nch, pop_in, big)
                if fa > 0:
                    ov = Image.new("RGBA", (1280, 720), (255, 255, 255, int(255 * fa)))
                    im = Image.alpha_composite(im, ov)
                return im
            img = state_img(key, make)
        else:
            key = ("flashonly", round(fa, 2))
            def make(fa=fa):
                return Image.new("RGBA", (1280, 720), (255, 255, 255, int(255 * fa)))
            img = state_img(key, make)
    dst = OV / f"ov_{f + 1:04d}.png"
    if not dst.exists():
        dst.write_bytes(img.read_bytes())
print(f"overlays done ({len(cache)} unique states)")

# ---------------------------------------------------------------- audio
total = int(FRAMES / FPS * SR)
mix = np.zeros(total, dtype=np.float64)

def load_wav(p):
    with wave.open(str(p), "rb") as wf:
        sr, n, ch = wf.getframerate(), wf.getnframes(), wf.getnchannels()
        raw = np.frombuffer(wf.readframes(n), dtype=np.int16).astype(np.float64) / 32768.0
    if ch > 1: raw = raw.reshape(-1, ch).mean(axis=1)
    if sr != SR:  # simple resample
        x = np.linspace(0, len(raw) - 1, int(len(raw) * SR / sr))
        raw = np.interp(x, np.arange(len(raw)), raw)
    return raw

for L in scene["dialogue"]:
    if L["kind"] == "voice":
        v = load_wav(W / f"audio/prima-line-{L['voice']}.wav") * 0.9
        off = int(L["start"] / FPS * SR)
        mix[off:off + len(v)] += v[:total - off]

# blips (Lux text lines only — events were generated for text typing)
blip = np.sin(2 * np.pi * 620 * np.arange(int(0.026 * SR)) / SR) * \
       np.exp(-np.arange(int(0.026 * SR)) / (0.008 * SR)) * 0.10
for b in scene["blips"]:
    off = int(b["frame"] / FPS * SR)
    mix[off:off + len(blip)] += blip[:total - off]

# ambient pad — Am(add9), slow tremolo, dark and low
t = np.arange(total) / SR
pad = np.zeros(total)
for freq, g in ((55.0, 0.30), (110.0, 0.34), (130.81, 0.20), (164.81, 0.24),
                (246.94, 0.13), (220.0, 0.10)):
    trem = 0.75 + 0.25 * np.sin(2 * np.pi * 0.07 * t + freq)
    pad += g * np.sin(2 * np.pi * freq * t) * trem
    pad += g * 0.5 * np.sin(2 * np.pi * freq * 1.003 * t + 0.7) * trem
mix += pad * 0.045 * (0.85 + 0.15 * np.sin(2 * np.pi * t / 75.0))

# room tone — lowpassed noise, very low
rng = np.random.default_rng(7)
noise = rng.standard_normal(total)
k = 24
room = np.convolve(noise, np.ones(k) / k, mode="same")
mix += room * 0.05

mix = np.tanh(mix * 1.1)
rms = float(np.sqrt(np.mean(mix ** 2)))
target = 0.075
mix = mix * (target / max(rms, 1e-6))
peak = float(np.max(np.abs(mix)))
if peak > 0.89: mix *= 0.89 / peak
out16 = (mix * 32767).astype(np.int16)
with wave.open(str(W / "audio/mix.wav"), "wb") as wf:
    wf.setnchannels(1); wf.setsampwidth(2); wf.setframerate(SR)
    wf.writeframes(out16.tobytes())
print(f"mix.wav written rms={float(np.sqrt(np.mean(mix**2))):.4f} peak={float(np.max(np.abs(mix))):.3f}")

# ---------------------------------------------------------------- mux
cmd = ["ffmpeg", "-y", "-v", "error",
       "-framerate", "24", "-i", str(W / "renders/frames/f_%04d.png"),
       "-framerate", "24", "-i", str(OV / "ov_%04d.png"),
       "-i", str(W / "audio/mix.wav"),
       "-filter_complex", "[0:v][1:v]overlay=0:0,fade=t=out:st=74.42:d=0.58,format=yuv420p[v]",
       "-map", "[v]", "-map", "2:a", "-c:v", "libx264", "-crf", "17", "-preset", "medium",
       "-c:a", "aac", "-b:a", "160k", "-shortest", "-movflags", "+faststart",
       str(W / "hv-proof-scene.mp4")]
subprocess.run(cmd, check=True)
print("MUX-DONE")
