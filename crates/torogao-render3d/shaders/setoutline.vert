#version 460
// Set-piece inverted-hull outline pass (P4): the piece's
// vertex displaced along its world normal by the piece's
// authored outline width (PieceDraw.outline.w), paired
// with the front-face-culling raster state the character
// hull uses, so only the shell's far side rasterizes,
// ringing the silhouette. The fragment side is
// outline.frag — the same flat-ink shader as the
// character hull — fed the piece's authored ink colour
// (outline.xyz, linear); it applies the shared display
// transform, so set ink and character ink sit in the
// same output space.

layout(std140, set = 0, binding = 0) uniform Uniforms {
    mat4 view_proj;
    mat4 light_view_proj;
    vec4 sun;
    vec4 fill;
    vec4 world;
    vec4 camera_pos;
} u;

struct PieceDraw {
    mat4 model;
    vec4 normal_col0;
    vec4 normal_col1;
    vec4 normal_col2;
    vec4 albedo_rough;   // xyz albedo, w roughness
    vec4 emission;       // xyz colour, w strength
    vec4 toon;           // x material ID (-1 = legacy),
                         // y AO, z spec, w metal
    vec4 outline;        // xyz ink colour (linear),
                         // w width in metres
};

layout(std430, set = 0, binding = 2) readonly buffer Pieces {
    PieceDraw pieces[];
};

layout(push_constant) uniform SetPush {
    uint piece;
} push;

layout(location = 0) in vec3 in_position;
layout(location = 1) in vec3 in_normal;

layout(location = 0) out vec3 v_color;

void main() {
    PieceDraw piece = pieces[push.piece];
    mat3 normal_mat = mat3(piece.normal_col0.xyz, piece.normal_col1.xyz, piece.normal_col2.xyz);
    vec3 world_nrm = normal_mat * in_normal;
    float nl = length(world_nrm);
    world_nrm = nl > 1e-8 ? world_nrm / nl : vec3(0.0, 1.0, 0.0);
    // The width is a world-space metre count: displace
    // the world position along the world normal, after
    // the model transform, so the hull thickness is the
    // authored width whatever the model's scale.
    vec4 world_pos = piece.model * vec4(in_position, 1.0);
    world_pos.xyz += world_nrm * piece.outline.w;
    v_color = piece.outline.rgb;
    gl_Position = u.view_proj * world_pos;
}
