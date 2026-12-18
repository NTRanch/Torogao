//! Surface materials carried by a mesh.
//!
//! A [`Material`] is a small bundle of PBR factors in the
//! shape the export formats speak: a base colour in *linear*
//! RGBA, metallic and roughness scalars, and an emissive term.
//! Meshes own a material table (`Mesh::materials`); faces point
//! into it by index (`Face::mat`). Display-referred colours
//! enter through the DSL's `mat()` / `color()` calls, which
//! convert sRGB to linear at the boundary — everything stored
//! here is linear, and exporters write the factors verbatim.

/// One PBR material. Factors follow the glTF metallic-roughness
/// model, which 3MF and STEP approximations also map onto.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    /// Linear RGBA base colour, each channel in `0.0..=1.0`.
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// Linear RGB emissive colour.
    pub emissive: [f32; 3],
    pub emissive_strength: f32,
    pub double_sided: bool,
}

impl Material {
    /// A material with the estate defaults: light grey,
    /// dielectric, mid-roughness, no emission, single-sided.
    pub fn new(name: &str) -> Material {
        Material {
            name: name.to_string(),
            base_color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0, 0.0, 0.0],
            emissive_strength: 1.0,
            double_sided: false,
        }
    }

    pub fn with_base_color(mut self, base_color: [f32; 4]) -> Material {
        self.base_color = base_color;
        self
    }
}

/// Convert one display sRGB channel (0..=1) to linear, using
/// the exact piecewise sRGB electro-optical transfer function.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Convert a display sRGB colour to the stored linear form.
pub fn srgb_color_to_linear(rgb: [f32; 3]) -> [f32; 3] {
    [
        srgb_to_linear(rgb[0]),
        srgb_to_linear(rgb[1]),
        srgb_to_linear(rgb[2]),
    ]
}
