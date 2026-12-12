// Local (interior) lights — scene-3d/1 Phase 1: point and
// spot practicals carried through the packet boundary as a
// fixed-size uniform array (layout table in
// backend/vulkan.rs, mirror in setscene.rs). The sun keeps
// the scene's one shadow map; local lights cast NO shadows
// in Phase 1 (named scope). Distance attenuation is the
// smooth window (1 - d/range)^2, exactly zero at and beyond
// the range; a spot additionally windows by its cone:
// full inside the inner angle, smooth to zero at the outer.
// The Rust mirror of both windows is
// setscene::local_light_factor — keep the two in step.
//
// This chunk reads the uniform block's local-light fields;
// every shader that includes it must declare them (the
// full block, appended after bake0 — see character.frag).

const int LOCAL_LIGHT_MAX = 16;

// Resolve local light `i` at a world-space point.
// Returns false when the light contributes nothing there
// (beyond range or outside the cone). On true: `to_light`
// is the unit direction toward the light, `atten` the
// combined distance x cone window in [0, 1], `radiance`
// the light's colour x energy, `group` its light group.
bool local_light_at(int i, vec3 world_pos, out vec3 to_light,
                    out float atten, out vec3 radiance,
                    out float group) {
    vec3 delta = u.local_pos[i].xyz - world_pos;
    float dist = length(delta);
    float range = u.local_pos[i].w;
    if (range <= 0.0 || dist >= range) {
        atten = 0.0;
        to_light = vec3(0.0, 1.0, 0.0);
        radiance = vec3(0.0);
        group = 1.0;
        return false;
    }
    to_light = delta / max(dist, 1e-6);
    float window = clamp(1.0 - dist / range, 0.0, 1.0);
    atten = window * window;
    if (u.local_misc[i].y > 0.5) {
        // Spot: cone window between the inner (misc.x =
        // cos inner) and outer (dir.w = cos outer) angles,
        // measured against the direction the light travels.
        float cos_angle = dot(-to_light, u.local_dir[i].xyz);
        float cone = smoothstep(u.local_dir[i].w, u.local_misc[i].x,
                                cos_angle);
        atten *= cone;
        if (atten <= 0.0) {
            radiance = vec3(0.0);
            group = u.local_misc[i].z;
            return false;
        }
    }
    radiance = u.local_col[i].rgb * u.local_col[i].w;
    group = u.local_misc[i].z;
    return true;
}

// The legacy (R5) model's local-light sum: half-Lambert
// wrap diffuse + one GGX lobe per light, the same terms
// shade_point applies to the directional pair.
vec3 shade_locals_legacy(vec3 albedo, vec3 n, vec3 v, float roughness,
                         vec3 world_pos) {
    vec3 sum = vec3(0.0);
    int count = int(u.local_meta.x + 0.5);
    for (int i = 0; i < LOCAL_LIGHT_MAX; i++) {
        if (i >= count) {
            break;
        }
        vec3 l;
        float atten;
        vec3 radiance;
        float group;
        if (!local_light_at(i, world_pos, l, atten, radiance, group)) {
            continue;
        }
        sum += albedo * radiance * (atten * wrap_diffuse(dot(n, l)));
        sum += radiance * (atten * ggx_lobe(n, v, l, roughness));
    }
    return sum;
}
