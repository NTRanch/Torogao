//! `tiles-place` — per-tile placement math (BLOSM-READ §6.5), as
//! pure matrix functions over imported geometry. The glTF/B3DM
//! import itself is adapter surface (§7.2); this module is the
//! placement contract that import is judged against.

use crate::math::{Mat4, V3};
use crate::tiles_core::geocentric_lat;

/// The pre-import RTC translation (§6.5): an `RTC_CENTER` is
/// pre-translated by `(rtc − centre)` component-wise (fixture G-5).
pub fn rtc_translation(rtc: V3, centre: V3) -> V3 {
    rtc.sub(centre)
}

/// Compose a tile transform about the area centre (§6.5):
/// `M' = T(−c) · M · T(c) · W`, where `W` is the importer's
/// unit-scaling correction supplied by the adapter.
pub fn compose_about_centre(m: Mat4, centre: V3, w: Mat4) -> Mat4 {
    Mat4::translation(centre.scale(-1.0))
        .multiply(m)
        .multiply(Mat4::translation(centre))
        .multiply(w)
}

/// The final re-base rotation (§6.5):
/// `R = RotX(geocentricLat − π/2) · RotZ(−90° − centreLon)`.
pub fn rebase_rotation(centre_lat_deg: f64, centre_lon_deg: f64) -> Mat4 {
    let geo_lat = geocentric_lat(centre_lat_deg);
    Mat4::rotation_x(geo_lat - std::f64::consts::FRAC_PI_2)
        .multiply(Mat4::rotation_z((-90.0 - centre_lon_deg).to_radians()))
}

/// The height offset of a placed tile set (§6.5): the global
/// minimum rotated z, subtracted from all locations and persisted
/// as the scene's `height_offset`.
pub fn height_offset(rotated_z_values: &[f64]) -> f64 {
    rotated_z_values
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min)
}

/// Apply the finalize pass to one object's local transform (§6.5):
/// parent hierarchies are flattened with world matrices baked in
/// by the adapter first; the object's local matrix is then set to
/// exactly `T(R · location) · R`, as the record states.
pub fn rebase_object(m: Mat4, r: Mat4) -> Mat4 {
    let location = m.translation_part();
    Mat4::translation(r.transform_vector(location)).multiply(r)
}
