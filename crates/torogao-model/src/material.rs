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

use crate::texture::TextureRef;

/// One PBR material. Factors follow the glTF metallic-roughness
/// model, which 3MF and STEP approximations also map onto.
/// The five texture slots are indices into the DOCUMENT image
/// table (see [`crate::texture`]); a mesh never owns image
/// bytes.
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
    /// glTF `baseColorTexture`.
    pub base_color_map: Option<TextureRef>,
    /// glTF `metallicRoughnessTexture`.
    pub metallic_roughness_map: Option<TextureRef>,
    /// glTF `normalTexture`.
    pub normal_map: Option<TextureRef>,
    /// glTF `emissiveTexture`.
    pub emissive_map: Option<TextureRef>,
    /// glTF `occlusionTexture`.
    pub occlusion_map: Option<TextureRef>,
}

impl Default for Material {
    fn default() -> Material {
        Material::new("")
    }
}

impl Material {
    /// A material with the estate defaults: light grey,
    /// dielectric, mid-roughness, no emission, single-sided,
    /// no texture slots.
    pub fn new(name: &str) -> Material {
        Material {
            name: name.to_string(),
            base_color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0, 0.0, 0.0],
            emissive_strength: 1.0,
            double_sided: false,
            base_color_map: None,
            metallic_roughness_map: None,
            normal_map: None,
            emissive_map: None,
            occlusion_map: None,
        }
    }

    /// Every texture slot that is set, in glTF slot order
    /// (base colour, metallic-roughness, normal, emissive,
    /// occlusion) — the census/export iteration order.
    pub fn texture_slots(&self) -> [Option<TextureRef>; 5] {
        [
            self.base_color_map,
            self.metallic_roughness_map,
            self.normal_map,
            self.emissive_map,
            self.occlusion_map,
        ]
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
