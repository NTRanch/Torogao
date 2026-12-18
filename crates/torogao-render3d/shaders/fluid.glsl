// Shared chunk for the fluid stages (lane V4): the one
// parameter block, the hard limits mirrored from
// fluid.rs, and the bilinear-sample helpers the CPU
// reference defines. Every fluid shader includes this
// file so the stages evaluate one model — the same
// discipline as skin.glsl / toon.glsl.
//
// Buffer layout (set 0), per stage's own declarations:
//   binding 0: FluidParams UBO (below)
//   bindings 1..: field SSBOs, named per stage
//
// Field layout (MAC grid, mirroring fluid.rs):
//   U: x-velocities on vertical faces, (width+1)*height,
//      face (i, y) at world (i, y + 0.5), index y*(width+1)+i
//   V: y-velocities on horizontal faces, width*(height+1),
//      face (x, j) at world (x + 0.5, j), index j*width+x
//   Dye / Pressure / Divergence: cell centres,
//      width*height, index y*width+x
//   Solid / UBlocked / VBlocked: uint masks, 1 = solid /
//      blocked (held at zero), same indexing as their
//      fields.
//
// Each stage declares small sampler functions over its
// own global buffers built on fluid_coords +
// fluid_bilerp below (glslc will not pass a
// runtime-sized buffer array to a function, so the
// field itself is never a parameter).

// Mirrored from fluid.rs — change both together.
#define FLUID_SPEED_MAX 240.0
#define FLUID_DYE_MAX 16.0
#define FLUID_EMITTERS_MAX 16

layout(std140, set = 0, binding = 0) uniform FluidParams {
    uint width;
    uint height;
    float dt;
    float visc_a; // viscosity * dt, host-computed
    vec4 gravity; // xy: cells / s^2
    vec4 surface_a; // xyz: tint (linear), w: absorption
    vec4 surface_b; // x: roughness, y: height_scale,
                    // z: background.r, w: background.g
    vec4 surface_c; // x: background.b, yzw: light dir
    uint emitter_count;
    uint pad0;
    uint pad1;
    uint pad2;
    vec4 emitters[FLUID_EMITTERS_MAX]; // xy centre,
                                       // z radius,
                                       // w dye rate
    vec4 emitter_vel[FLUID_EMITTERS_MAX]; // xy velocity,
                                          // z rate now,
                                          // w unused
} params;

// The bilinear weights of the CPU reference's sampler
// (FluidSim::sample): one expression, shared verbatim.
float fluid_bilerp(float a, float b, float c, float d, vec2 t) {
    return (a * (1.0 - t.x) + b * t.x) * (1.0 - t.y)
        + (c * (1.0 - t.x) + d * t.x) * t.y;
}

// Corner indices + weights for sampling a field of
// (fw, fh) whose index (0, 0) sits at world `origin`,
// at world point `p`, clamped to the field's extent —
// the CPU reference's clamp rule.
struct FluidCoords {
    uint x0;
    uint y0;
    uint x1;
    uint y1;
    vec2 t;
};

FluidCoords fluid_coords(uint fw, uint fh, vec2 origin, vec2 p) {
    vec2 c = clamp(
        p - origin, vec2(0.0), vec2(float(fw - 1), float(fh - 1)));
    FluidCoords outc;
    outc.x0 = uint(floor(c.x));
    outc.y0 = uint(floor(c.y));
    outc.x1 = min(outc.x0 + 1, fw - 1);
    outc.y1 = min(outc.y0 + 1, fh - 1);
    outc.t = c - vec2(float(outc.x0), float(outc.y0));
    return outc;
}
