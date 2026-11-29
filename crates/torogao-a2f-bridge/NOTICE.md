# Notices — torogao-a2f-bridge

This crate is estate code (BSD-2-Clause, per the workspace licence).
It interoperates with, but does not redistribute, NVIDIA
Audio2Face-3D components:

- Audio2Face-3D SDK (C++ & Python): MIT License, (c) NVIDIA
  Corporation. The bridge consumes the SDK's output data only; no
  SDK code is vendored into this crate.
- Audio2Face-3D Unreal Engine 5 plug-in: MIT License, (c) NVIDIA
  Corporation (see adapters/unreal/SPEC.md).
- Audio2Face-3D pre-trained models: licensed by NVIDIA Corporation
  under the NVIDIA Open Model License. Commercial use is permitted;
  NVIDIA claims no ownership of model outputs. Redistribution of the
  models themselves requires a copy of that licence and the notice
  "Licensed by NVIDIA Corporation under the NVIDIA Open Model
  License". This crate redistributes no model weights.
- Audio2Emotion models: custom NVIDIA licence, use only with
  Audio2Face. The bridge treats emotion channels as optional input
  data; it ships no Audio2Emotion weights.

Full licence posture record: ~/workspace/cinematic-asset-plan-20261129/SURVEY.md §10
and ~/workspace/audio2face-bridge-20261129/BUILD-LOG.md.
