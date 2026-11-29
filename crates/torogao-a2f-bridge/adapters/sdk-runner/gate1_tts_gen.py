#!/usr/bin/env python3
"""Gate 1 test sentence — Kokoro-82M (ONNX) estate TTS, file only.

Writes a 24 kHz master and a 16 kHz mono s16 WAV for the A2F SDK
(the executor asserts sample rate == 16000). Never opens a
playback device (audio silence rule).
"""
import os
import sys

import numpy as np
import soundfile as sf
from kokoro_onnx import Kokoro

KDIR = os.path.expanduser("~/.HF/models/kokoro/Kokoro-82M-v1.0-ONNX")
OUT = os.path.expanduser(
    "~/.local/share/pax/audio2face-bridge-20261129/gate1")
TEXT = ("Welcome to the studio. Today we are testing how a digital "
        "presenter speaks, smiles, and reads a short line of dialogue "
        "clearly for the audience.")
VOICE = "af_heart"

os.makedirs(OUT, exist_ok=True)
with open(os.path.join(OUT, "test_sentence.txt"), "w") as fh:
    fh.write(TEXT + "\n")

# Voice loading fix (2026-11-29, Gate 1 continuation 3): this
# kokoro_onnx build expects voices_path to be a pickled dict
# {name: (510, 256) float32} loaded via np.load, but the ONNX repo
# ships per-voice RAW float32 .bin files (522240 B = 510x256, no
# header) -- np.load refuses them twice over (pickle refusal, then
# "invalid load key"). Build the combined dict from the raw files
# (estate-owned artefacts) and scope allow_pickle to construction.
import glob

_voices = {}
for _vf in sorted(glob.glob(os.path.join(KDIR, "voices", "*.bin"))):
    _name = os.path.splitext(os.path.basename(_vf))[0]
    _voices[_name] = np.fromfile(_vf, dtype=np.float32).reshape(-1, 256)
_combined = os.path.join(OUT, "voices_combined.bin")
import pickle
with open(_combined, "wb") as _fh:
    pickle.dump(_voices, _fh)
_real_load = np.load
np.load = lambda *a, **k: _real_load(*a, **{**k, "allow_pickle": True})
try:
    kokoro = Kokoro(os.path.join(KDIR, "onnx", "model.onnx"), _combined)
finally:
    np.load = _real_load

# Speed-dtype shim (same mismatch family): the installed kokoro_onnx
# sends "speed" as int32 for input_ids-style exports, but this
# repo's model.onnx declares speed as float[1]. Coerce at the
# session boundary, scoped to this Kokoro instance.
class _SpeedFloatSession:
    def __init__(self, sess):
        self._sess = sess

    def run(self, outputs, inputs, *a, **k):
        inputs = dict(inputs)
        if "speed" in inputs:
            inputs["speed"] = np.asarray(inputs["speed"],
                                         dtype=np.float32)
        # This export also declares style as [1, 256] (rank 2);
        # kokoro_onnx sends the bare (256,) row.
        if "style" in inputs and np.ndim(inputs["style"]) == 1:
            inputs["style"] = np.asarray(
                inputs["style"], dtype=np.float32).reshape(1, -1)
        return self._sess.run(outputs, inputs, *a, **k)

    def __getattr__(self, name):
        return getattr(self._sess, name)


kokoro.sess = _SpeedFloatSession(kokoro.sess)
samples, sr = kokoro.create(TEXT, voice=VOICE, speed=1.0, lang="en-us")
# NOTE: this kokoro_onnx build returns audio as (1, N) -- a
# leading batch dim that soundfile reads as N channels and
# rejects ("Format not recognised"). Flatten to mono.
samples = np.asarray(samples, dtype=np.float32).reshape(-1)
sf.write(os.path.join(OUT, "test_sentence_24k.wav"), samples, sr)
print(f"24k master: {len(samples)} samples @ {sr} Hz "
      f"= {len(samples) / sr:.2f} s")

# Resample 24k -> 16k (A2F executor requirement).
try:
    from scipy.signal import resample_poly
    from math import gcd
    g = gcd(sr, 16000)
    rs = resample_poly(samples, 16000 // g, sr // g).astype(np.float32)
except ImportError:
    n = int(round(len(samples) * 16000 / sr))
    spec = np.fft.rfft(samples)
    out_spec = np.zeros(n // 2 + 1, dtype=complex)
    m = min(len(spec), len(out_spec))
    out_spec[:m] = spec[:m]
    rs = np.fft.irfft(out_spec, n).astype(np.float32) * (n / len(samples))
sf.write(os.path.join(OUT, "test_sentence_16k.wav"), rs, 16000,
         subtype="PCM_16")
print(f"16k A2F input: {len(rs)} samples @ 16000 Hz = {len(rs) / 16000:.2f} s")
print("peak:", float(np.max(np.abs(rs))))
