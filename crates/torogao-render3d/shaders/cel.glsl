// The cel shading mode (SK-0702 law, landed 2026-12-24):
// analytic banded quantisation of the normalised lighting
// term, implementing the measured cel law of record
// (hatch anime-style-intake-20261223/RECORD.md + the
// SK-0702/SK-0703 bundles) in this renderer's own tree.
//
// THE LAW, as functions:
//   - Bands are STEP functions only. No smoothstep, soft
//     lobe, or filtered ramp ever crosses a cel threshold:
//     an intermediate value is a melt, and the proof census
//     counts distinct subject values, so a melt is a
//     measurable failure, not a taste call.
//   - Thresholds live in NORMALISED post-gain space: the
//     raw diffuse factor (max(dot(n, sun), 0)) is scaled by
//     the spec's gain G = 0.85 / (measured raw maximum)
//     before quantisation (the gain discipline lives in
//     cel.rs CelSpec::validate; this chunk consumes it).
//   - Band colours derive from the base by value ratio,
//     hue held, with an optional hue rotation in the
//     shadow bands only (degrees, toward blue/violet as
//     authored; the HSV pattern mirrors
//     toon_world_calibrate in toon.glsl).
//   - Specular is killed (spec mask 0) or ONE banded hard
//     shape: step on the lobe term at the spec threshold.
//   - Rim is ONE flat band: step on the Fresnel term.
//   - SSS does not exist here: the cel branch in
//     character.frag returns before every SSS/skin/bake
//     term of the toon path.
//
// Pure functions over parameters, like toon.glsl;
// character.frag owns the uniform block and the
// orchestration. The CPU mirrors of these functions live
// in cel.rs and are unit-tested against the same tables.

// Quantise a normalised lighting term u (post-gain,
// 0..1) into a band index: 0 = deepest band,
// steps-1 = lit band. `thresholds` carries t1..t3 in
// xyz; only the first steps-1 entries are read. Step
// functions only: u exactly at a threshold takes the
// upper band (GLSL step(edge, x) = x >= edge ? 1 : 0).
float cel_quantise(float u, float steps, vec3 thresholds) {
    float band = step(thresholds.x, u);
    band += step(thresholds.y, u) * float(steps >= 3.0);
    band += step(thresholds.z, u) * float(steps >= 4.0);
    return band;
}

// The value ratio of one band. ratios = (mid, shadow,
// deep) in xyz; the lit band is 1.0 by definition.
//   2 steps: band 0 = shadow, band 1 = lit
//   3 steps: band 0 = deep, 1 = shadow, 2 = lit
//   4 steps: band 0 = deep, 1 = shadow, 2 = mid, 3 = lit
// Selection only (no arithmetic on colour): the ratio
// is one of the four authored constants.
float cel_band_ratio(float band, float steps, vec3 ratios) {
    int bi = int(band + 0.5);
    int si = int(steps + 0.5);
    if (bi >= si - 1) {
        return 1.0;
    }
    int from_top = (si - 1) - bi;
    if (si == 2) {
        return ratios.y;
    }
    if (from_top == 1) {
        return si == 4 ? ratios.x : ratios.y;
    }
    if (from_top == 2) {
        return si == 4 ? ratios.y : ratios.z;
    }
    return ratios.z;
}

// RGB -> HSV, the toon_world_calibrate pattern
// (toon.glsl), factored for the shadow hue rotation.
vec3 cel_hsv_from_rgb(vec3 c) {
    float mx = max(max(c.r, c.g), c.b);
    float mn = min(min(c.r, c.g), c.b);
    float d = mx - mn;
    float h = 0.0;
    if (d > 1e-6 && mx > 1e-6) {
        if (mx == c.r) {
            h = mod((c.g - c.b) / d, 6.0);
        } else if (mx == c.g) {
            h = (c.b - c.r) / d + 2.0;
        } else {
            h = (c.r - c.g) / d + 4.0;
        }
        h /= 6.0;
    }
    float s = (mx > 1e-6) ? d / mx : 0.0;
    return vec3(h, s, mx);
}

// HSV -> RGB, the toon_world_calibrate pattern.
vec3 cel_rgb_from_hsv(vec3 hsv) {
    float h6 = hsv.x * 6.0;
    float cc = hsv.z * hsv.y;
    float x = cc * (1.0 - abs(mod(h6, 2.0) - 1.0));
    vec3 base;
    if (h6 < 1.0) {
        base = vec3(cc, x, 0.0);
    } else if (h6 < 2.0) {
        base = vec3(x, cc, 0.0);
    } else if (h6 < 3.0) {
        base = vec3(0.0, cc, x);
    } else if (h6 < 4.0) {
        base = vec3(0.0, x, cc);
    } else if (h6 < 5.0) {
        base = vec3(x, 0.0, cc);
    } else {
        base = vec3(cc, 0.0, x);
    }
    return base + vec3(hsv.z - cc);
}

// One band's colour: base x the band's ratio, hue held,
// except that non-lit bands may rotate hue by
// `hue_shift_deg` (the law's optional 5-10 degrees
// toward blue/violet in shadow, authored as data; 0
// holds hue exactly). The rotation preserves value by
// construction (HSV value is the max channel, untouched).
vec3 cel_band_colour(vec3 base, float band, float steps, vec3 ratios,
                     float hue_shift_deg) {
    vec3 c = base * cel_band_ratio(band, steps, ratios);
    bool lit = band >= steps - 1.0;
    if (!lit && hue_shift_deg != 0.0) {
        vec3 hsv = cel_hsv_from_rgb(c);
        hsv.x = fract(hsv.x + hue_shift_deg / 360.0);
        c = cel_rgb_from_hsv(hsv);
    }
    return c;
}

// The rim band: 1.0 inside the Fresnel range's outer
// `size` fraction, 0.0 outside. One flat band, step
// only; size 0 yields the empty band (step(1, fres)
// fires only at the exact silhouette measure).
float cel_rim_band(float ndv, float size) {
    float fres = 1.0 - clamp(ndv, 0.0, 1.0);
    return step(1.0 - size, fres);
}

// The banded specular: 1.0 where the lobe term reaches
// the spec threshold, else 0.0. The caller multiplies
// by the packed spec mask, so mask 0 kills specular
// outright (the law's other lawful state). A threshold
// above 1.0 disables the band for any lobe <= 1.
float cel_spec_band(float lobe, float threshold) {
    return step(threshold, lobe);
}
