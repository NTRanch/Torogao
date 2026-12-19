---
"torogao-springs": minor
"torogao-secondary-springs": minor
---

torogao-springs gains an orientation input channel (v2 step surface): `SpringWorld::step_with_orientations` takes each anchor's current orientation (unit quaternion, glTF order) alongside its position and evaluates chain rest directions in the anchor's rotated frame, so root-joint rotation drives chains. The v1 path (`step`) is bit-identical to before; the payload format is unchanged. New crate torogao-secondary-springs lands with it: the consumption path for the torogao-secondary-motion/1 sidecar into torogao-springs (format adapter + the pendulum-to-spring-damper parameter mapping with named losses), gated by a figure-reproduction probe gate against the authoring oracle and a seat-artefact gate on the T11 artefacts of record.
