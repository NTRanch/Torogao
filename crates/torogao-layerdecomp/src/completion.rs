//! The completion stage (design gate section 5): separate
//! from `compile`, explicit, fail-closed. `compile` never
//! calls any image route. This module plans request packets
//! (computing each routed layer's completion mask:
//! completion region, intersected with the uncoverable area,
//! minus the dilated identity exclusion) and ingests returns
//! by paste-back: pixels are taken only inside the mask, and
//! the ingestion is proven by gates (rest recomposite equals
//! the source exactly; every taken pixel is rest-hidden).
//!
//! Routes: `local-qwen` (the primo-local Qwen edit route of
//! record) is the default adapter; if its driver is not
//! provisioned on this machine the stage reports
//! COMPLETION_ROUTE_UNAVAILABLE and never falls back
//! silently. `hosted` is a gated fallback: a packet without
//! its fallback reason and per-avatar consent record
//! reference is refused by the tool itself, before any send.
//! The tool never sends anything; a packet is the artefact an
//! operator's route act consumes.

use std::path::{Path, PathBuf};

use image::{ImageBuffer, Luma, RgbaImage};
use serde_json::{Value, json};

use crate::package::{
    Manifest, composite_layers, compute_geometry, load_luma, load_rgba, save_luma, save_rgba,
    verify_package,
};
use crate::raster::Mask;
use crate::spec::{CompletionPolicy, DecompSpec};
use crate::{Refusal, Result, read_file, refuse, sha256_hex, write_file};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    LocalQwen,
    Hosted,
}

impl Route {
    pub fn parse(text: &str) -> Result<Route> {
        match text {
            "local-qwen" => Ok(Route::LocalQwen),
            "hosted" => Ok(Route::Hosted),
            other => refuse(
                "ROUTE_UNKNOWN",
                format!("route must be local-qwen|hosted, got '{other}'"),
            ),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Route::LocalQwen => "local-qwen",
            Route::Hosted => "hosted",
        }
    }
}

/// Where the local route's driver lives, if provisioned on
/// this machine. `LAYERDECOMP_QWEN_DRIVER` overrides the
/// estate default path.
pub fn local_route_driver() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("LAYERDECOMP_QWEN_DRIVER") {
        let path = PathBuf::from(path);
        return if path.is_file() { Some(path) } else { None };
    }
    let home = std::env::var("HOME").ok()?;
    let path = PathBuf::from(home).join(".local/share/primo-local-edit-route/edit-local.py");
    if path.is_file() { Some(path) } else { None }
}

fn load_package_and_source(
    dir: &Path,
    source_path: &Path,
) -> Result<(Manifest, DecompSpec, RgbaImage)> {
    let manifest = Manifest::load(dir)?;
    let spec = DecompSpec::parse(&read_file(&dir.join("spec.json"), "package spec")?)?;
    let src_bytes = read_file(source_path, "source image")?;
    if sha256_hex(&src_bytes) != manifest.source.sha256 {
        return refuse(
            "SOURCE_HASH_MISMATCH",
            "the given source does not hash to the manifest's pinned source hash",
        );
    }
    let source = image::load_from_memory(&src_bytes)
        .map_err(|e| Refusal(format!("SOURCE_DECODE_FAILED: {e}")))?
        .to_rgba8();
    Ok((manifest, spec, source))
}

/// Plan completion packets for every routed layer in a
/// package. Returns the plan summary.
pub fn plan_completion(
    dir: &Path,
    source_path: &Path,
    route: Route,
    fallback_reason: Option<&str>,
    consent_ref: Option<&str>,
) -> Result<Value> {
    match route {
        Route::LocalQwen => {
            if local_route_driver().is_none() {
                return refuse(
                    "COMPLETION_ROUTE_UNAVAILABLE",
                    "the local-qwen route driver (edit-local.py) is not provisioned on this machine; \
                     the stage never falls back silently - plan with --route hosted and its \
                     fallback reason + consent record, or provision the local route",
                );
            }
        }
        Route::Hosted => {
            if fallback_reason.is_none_or(|s| s.trim().is_empty()) {
                return refuse(
                    "HOSTED_PACKET_INCOMPLETE",
                    "a hosted packet must record its fallback reason (--fallback-reason)",
                );
            }
            if consent_ref.is_none_or(|s| s.trim().is_empty()) {
                return refuse(
                    "HOSTED_PACKET_INCOMPLETE",
                    "a hosted packet must record the per-avatar Owner consent record it rides on (--consent-ref)",
                );
            }
        }
    }
    let (manifest, spec, source) = load_package_and_source(dir, source_path)?;
    let (w, h) = (source.width() as usize, source.height() as usize);
    let geometry = compute_geometry(&spec, &source, dir)?;

    let mut visible_union = Mask::new(w, h);
    for layer in &geometry.layers {
        visible_union = visible_union.or(&layer.observed);
    }
    let uncoverable = visible_union.dilate(spec.completion.max_travel_px as usize);
    let exclusion = geometry
        .identity_union
        .dilate(spec.completion.exclusion_dilation_px as usize);

    let completion_dir = dir.join("completion");
    let mut packets = Vec::new();
    let mut exceptions = Vec::new();
    for (i, layer) in spec.layers.iter().enumerate() {
        if layer.completion != CompletionPolicy::Routed {
            continue;
        }
        let geom = &geometry.layers[i];
        let region_px = geom.completion_region.count();
        if region_px == 0 {
            packets.push(json!({"layer": layer.id, "state": "no_completion_region"}));
            continue;
        }
        let mask = geom.completion_region.and(&uncoverable).andnot(&exclusion);
        let mask_px = mask.count();
        if mask_px == 0 {
            // Design exception 5.4(1): the region the spec
            // asked to complete is entirely inside the identity
            // exclusion. Reported, never routed around.
            exceptions.push(json!({
                "layer": layer.id,
                "exception": "COMPLETION_BLOCKED_BY_IDENTITY_EXCLUSION",
                "region_px": region_px,
            }));
            continue;
        }
        let mut mask_img = ImageBuffer::<Luma<u8>, Vec<u8>>::new(w as u32, h as u32);
        for y in 0..h {
            for x in 0..w {
                if mask.get(x, y) {
                    mask_img.put_pixel(x as u32, y as u32, Luma([255]));
                }
            }
        }
        let mask_name = format!("mask-{}.png", layer.id);
        save_luma(&mask_img, &completion_dir.join(&mask_name))?;
        let mask_bytes = read_file(&completion_dir.join(&mask_name), "completion mask")?;
        let packet = json!({
            "format": "layerdecomp-completion-packet/1",
            "layer": layer.id,
            "route": route.name(),
            "source_sha256": manifest.source.sha256,
            "mask_file": mask_name,
            "mask_sha256": sha256_hex(&mask_bytes),
            "prompt": layer.prompt,
            "region_px": region_px,
            "mask_px": mask_px,
            "max_travel_px": spec.completion.max_travel_px,
            "exclusion_dilation_px": spec.completion.exclusion_dilation_px,
            "fallback_reason": fallback_reason,
            "consent_ref": consent_ref,
        });
        let mut text = serde_json::to_string_pretty(&packet)
            .map_err(|e| Refusal(format!("PACKET_WRITE: {e}")))?;
        text.push('\n');
        write_file(
            &completion_dir.join(format!("packet-{}.json", layer.id)),
            text.as_bytes(),
        )?;
        packets.push(json!({
            "layer": layer.id,
            "state": "packet_written",
            "mask_px": mask_px,
            "region_px": region_px,
        }));
    }
    Ok(json!({
        "route": route.name(),
        "route_status": "provisioned",
        "packets": packets,
        "exceptions": exceptions,
    }))
}

/// Ingest one route return for one routed layer, by
/// paste-back inside its planned mask only.
pub fn ingest_completion(
    dir: &Path,
    source_path: &Path,
    layer_id: &str,
    return_path: &Path,
) -> Result<Value> {
    let (mut manifest, spec, source) = load_package_and_source(dir, source_path)?;
    let (w, h) = (source.width() as usize, source.height() as usize);
    let idx = manifest
        .layers
        .iter()
        .position(|l| l.id == layer_id)
        .ok_or_else(|| {
            Refusal(format!(
                "UNKNOWN_LAYER: no layer '{layer_id}' in the package"
            ))
        })?;
    if spec.layers[idx].completion != CompletionPolicy::Routed {
        return refuse(
            "INGEST_NOT_ROUTED",
            format!("layer '{layer_id}' is not a routed layer"),
        );
    }
    let completion_dir = dir.join("completion");
    let packet_path = completion_dir.join(format!("packet-{layer_id}.json"));
    if !packet_path.is_file() {
        return refuse(
            "INGEST_NO_PACKET",
            format!("no completion packet for layer '{layer_id}'; run plan-completion first"),
        );
    }
    let mask_img = load_luma(
        &completion_dir.join(format!("mask-{layer_id}.png")),
        "completion mask",
    )?;
    if mask_img.width() as usize != w || mask_img.height() as usize != h {
        return refuse(
            "INGEST_MASK_DIMENSIONS",
            "completion mask does not match the canvas",
        );
    }
    let geometry = compute_geometry(&spec, &source, dir)?;
    let geom = &geometry.layers[idx];

    // The return: hashed for the receipt, decoded, resized to
    // the canvas if the route imposed a different size (the
    // gates below run at final resolution, after resizing).
    let return_bytes = read_file(return_path, "completion return")?;
    let return_sha256 = sha256_hex(&return_bytes);
    let decoded = image::load_from_memory(&return_bytes)
        .map_err(|e| Refusal(format!("RETURN_DECODE_FAILED: {e}")))?
        .to_rgba8();
    let (rw, rh) = (decoded.width(), decoded.height());
    let resized = (rw as usize, rh as usize) != (w, h);
    let returned = if resized {
        image::imageops::resize(
            &decoded,
            w as u32,
            h as u32,
            image::imageops::FilterType::Triangle,
        )
    } else {
        decoded
    };

    // Load the current layer set.
    let mut layer_images: Vec<RgbaImage> = Vec::with_capacity(manifest.layers.len());
    for ml in &manifest.layers {
        layer_images.push(load_rgba(
            &dir.join("layers").join(format!("{}.png", ml.id)),
            "layer",
        )?);
    }
    let crops: Vec<[usize; 4]> = manifest.layers.iter().map(|l| l.crop).collect();
    let before = composite_layers(&layer_images.iter().collect::<Vec<_>>(), &crops, w, h);

    // Discard census: return pixels outside the mask that
    // differ from the current composite are changes the route
    // tried to make outside its editable set. They are never
    // taken; the count lands in the receipt.
    let mut discarded = 0_u64;
    for y in 0..h {
        for x in 0..w {
            if mask_img.get_pixel(x as u32, y as u32)[0] < 128 {
                if returned.get_pixel(x as u32, y as u32) != before.get_pixel(x as u32, y as u32) {
                    discarded += 1;
                }
            }
        }
    }

    // Paste-back: take return pixels only inside the mask and
    // inside this layer's completion region.
    let [cx, cy, cw, ch] = crops[idx];
    let mut prov = load_luma(
        &dir.join("provenance").join(format!("{layer_id}.png")),
        "provenance map",
    )?;
    let mut new_layer = layer_images[idx].clone();
    let mut taken = 0_u64;
    for ly in 0..ch {
        for lx in 0..cw {
            let (gx, gy) = (cx + lx, cy + ly);
            let gi = gy * w + gx;
            if mask_img.get_pixel(gx as u32, gy as u32)[0] >= 128 && geom.completion_region.px[gi] {
                let px = *returned.get_pixel(gx as u32, gy as u32);
                new_layer.put_pixel(lx as u32, ly as u32, px);
                prov.put_pixel(lx as u32, ly as u32, Luma([3]));
                taken += 1;
            }
        }
    }

    // Gates, in memory, before anything is written.
    let mut after_images: Vec<&RgbaImage> = layer_images.iter().collect();
    after_images[idx] = &new_layer;
    let after = composite_layers(&after_images, &crops, w, h);
    let raw = source.as_raw();
    let mut rest_diff = 0_u64;
    for i in 0..w * h {
        if raw[i * 4 + 3] > 0 && !geometry.ignore.px[i] {
            if after.as_raw()[i * 4..i * 4 + 4] != raw[i * 4..i * 4 + 4] {
                rest_diff += 1;
            }
        }
    }
    if rest_diff > 0 {
        return refuse(
            "REST_RECOMPOSITE_CHANGED",
            format!(
                "ingesting this return would change the rest composite at {rest_diff} pixels; the return is rejected whole"
            ),
        );
    }
    let mut visible = 0_u64;
    for ly in 0..ch {
        for lx in 0..cw {
            let (gx, gy) = (cx + lx, cy + ly);
            if prov.get_pixel(lx as u32, ly as u32)[0] == 3 {
                let mut covered = false;
                for (j, ml) in manifest.layers.iter().enumerate().skip(idx + 1) {
                    let [ocx, ocy, ocw, och] = ml.crop;
                    if gx >= ocx && gx < ocx + ocw && gy >= ocy && gy < ocy + och {
                        if layer_images[j].get_pixel((gx - ocx) as u32, (gy - ocy) as u32)[3] >= 250
                        {
                            covered = true;
                            break;
                        }
                    }
                }
                if !covered {
                    visible += 1;
                }
            }
        }
    }
    if visible > 0 {
        return refuse(
            "COMPLETION_VISIBLE_AT_REST",
            format!(
                "{visible} completed pixels would be visible at rest; the return is rejected whole"
            ),
        );
    }

    // Write the updated package.
    save_rgba(
        &new_layer,
        &dir.join("layers").join(format!("{layer_id}.png")),
    )?;
    save_luma(
        &prov,
        &dir.join("provenance").join(format!("{layer_id}.png")),
    )?;
    // The atlas is a byte copy of the layer crops (package
    // contract, audited by the atlas_texels gate): refresh
    // this layer's rect on its atlas page from the updated
    // crop, or the audit fails on exactly the taken pixels.
    let (atlas_page, atlas_rect) = {
        let entry = &manifest.layers[idx].atlas;
        (entry.page, entry.rect)
    };
    let page_path = dir.join(format!("atlas-{atlas_page}.png"));
    let mut page_img = load_rgba(&page_path, "atlas page")?;
    let [ax, ay, aw, ah] = atlas_rect;
    for ly in 0..ah {
        for lx in 0..aw {
            let px = *new_layer.get_pixel(lx as u32, ly as u32);
            page_img.put_pixel((ax + lx) as u32, (ay + ly) as u32, px);
        }
    }
    save_rgba(&page_img, &page_path)?;
    save_rgba(&after, &dir.join("composite.png"))?;
    let mut remaining = 0_u64;
    for ly in 0..ch {
        for lx in 0..cw {
            let gi = (cy + ly) * w + (cx + lx);
            if geom.completion_region.px[gi] && prov.get_pixel(lx as u32, ly as u32)[0] == 0 {
                remaining += 1;
            }
        }
    }
    {
        let ml = &mut manifest.layers[idx];
        ml.provenance.route += taken;
        ml.completion.incomplete_px = remaining;
        ml.completion.state = if remaining == 0 {
            "completed".to_string()
        } else {
            "partially_completed".to_string()
        };
    }
    manifest.save(dir)?;
    let receipt = json!({
        "format": "layerdecomp-completion-receipt/1",
        "layer": layer_id,
        "return_sha256": return_sha256,
        "return_width": rw,
        "return_height": rh,
        "resized_to_canvas": resized,
        "taken_px": taken,
        "discarded_outside_mask_px": discarded,
    });
    let mut text = serde_json::to_string_pretty(&receipt)
        .map_err(|e| Refusal(format!("RECEIPT_WRITE: {e}")))?;
    text.push('\n');
    write_file(
        &completion_dir.join(format!("receipt-{layer_id}.json")),
        text.as_bytes(),
    )?;
    let report = verify_package(dir, source_path)?;
    if report["pass"].as_bool() != Some(true) {
        return refuse("GATE_FAILED", "package verification failed after ingestion");
    }
    Ok(receipt)
}
