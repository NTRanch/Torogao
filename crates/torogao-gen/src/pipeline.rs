//! The SDXL inference pipeline: load the four components of
//! a converted checkpoint (see the converter notes in the
//! Stage 1 proof report), encode prompts through CLIP-L and
//! CLIP-G, run DPM++ 2M with the SDXL added conditioning,
//! decode through the VAE. Batch convention matches
//! ComfyUI: row 0 is the unconditional (negative) prompt,
//! row 1 the conditional prompt; sampler state stays f32,
//! UNet compute runs f16 — ComfyUI's own dtype split.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use candle::{DType, Device, IndexOp, Tensor};
use candle_nn::{Linear, Module, VarBuilder};
use candle_transformers::models::stable_diffusion as sd;
use serde::Serialize;
use tokenizers::Tokenizer;

use crate::checkpoint::{CheckpointMaps, CheckpointReport, load_checkpoint, load_layout_file};
use crate::clip_vision::ClipVisionH;
use crate::conditioning::{
    ConditioningRecord, ConditioningSpec, ControlRecord, IpRecord, load_pose, sha256_file,
};
use crate::controlnet::ControlNet;
use crate::error::{GenError, Result};
use crate::ipadapter::{load_ip_weights, normalize_reference_embed, rms};
use crate::limits;
use crate::lora::{LoadedLora, LoraApplyReport, LoraComponent, LoraSpec, load_lora};
use crate::rng::GaussianStream;
use crate::sampler::{
    ApgParams, ApgState, SamplerKind, apg_modified_cond, cfg_rescale_combine, dpmpp_2m,
    dpmpp_2m_sde, dpmpp_sde, euler, euler_ancestral, unipc,
};
use crate::schedule::{Schedule, SchedulerKind};
use crate::sd::attention::IpContext;
use crate::sd::unet_2d::{
    BlockConfig, ConditioningInputs, UNet2DConditionModel, UNet2DConditionModelConfig,
};

/// EOS/pad token id for both CLIP tokenizers.
const PAD_ID: u32 = 49407;
/// Seed salt for the Euler-ancestral fresh-noise stream:
/// the ancestral draws must not replay the initial-noise
/// stream, so they run off the run seed XOR this salt.
const ANCESTRAL_NOISE_SALT: u64 = 0xA11C_E570_5EED_0001;

/// Domain salt for the DPM++ 2M SDE sampler's per-step
/// noise stream: the SDE steps draw from a stream keyed
/// on `seed ^ SDE_NOISE_SALT`, disjoint from the initial
/// noise stream and from the ancestral stream, so a
/// sampler switch never reuses another sampler's draws.
const SDE_NOISE_SALT: u64 = 0x5DE0_285D_0000_0001;

/// Domain salt for the DPM++ SDE sampler's per-step noise
/// stream: keyed on `seed ^ DPMPP_SDE_NOISE_SALT`, disjoint
/// from the initial-noise, ancestral, and 2M-SDE streams.
const DPMPP_SDE_NOISE_SALT: u64 = 0xD95D_E000_0000_0001;
/// SDXL VAE scaling factor (0.13025; 0.18215 is the SD 1.x factor).
const VAE_SCALE: f64 = 0.13025;

/// One generation request.
#[derive(Debug, Clone)]
pub struct GenParams {
    /// The positive prompt.
    pub prompt: String,
    /// The negative prompt (may be empty).
    pub negative: String,
    /// Seed for the counter-based noise stream.
    pub seed: u64,
    /// Sampler steps.
    pub steps: usize,
    /// Which sampler walks the ladder.
    pub sampler: SamplerKind,
    /// Which ladder the sampler walks.
    pub scheduler: SchedulerKind,
    /// Classifier-free guidance scale.
    pub cfg: f32,
    /// CFG-rescale multiplier in [0, 1]: 0 is the identity
    /// (plain CFG, byte for byte); above 0 the step's
    /// combined prediction is std-matched to the cond
    /// prediction and blended by this factor.
    pub cfg_rescale: f32,
    /// APG (adaptive projected guidance) parameters, or
    /// None for plain CFG composition. APG's identity is
    /// its absence: at eta 1 with no cap and no momentum
    /// the executed result is cond + cfg * (cond - uncond),
    /// not plain CFG (the oracle's own semantics).
    pub apg: Option<ApgParams>,
    /// Output width in pixels (multiple of 8).
    pub width: u32,
    /// Output height in pixels (multiple of 8).
    pub height: u32,
}

impl GenParams {
    /// Check the request against the limits module.
    ///
    /// # Errors
    /// Returns `gen_limit` naming the first violated bound.
    pub fn validate(&self) -> Result<()> {
        let bad = |field: &'static str, detail: String| GenError::Limit { field, detail };
        if self.width == 0 || self.width > limits::AXIS_MAX_PX || self.width % 8 != 0 {
            return Err(bad(
                "width",
                format!("{} not in 8..={} step 8", self.width, limits::AXIS_MAX_PX),
            ));
        }
        if self.height == 0 || self.height > limits::AXIS_MAX_PX || self.height % 8 != 0 {
            return Err(bad(
                "height",
                format!("{} not in 8..={} step 8", self.height, limits::AXIS_MAX_PX),
            ));
        }
        if self.width.saturating_mul(self.height) > limits::TOTAL_MAX_PX {
            return Err(bad(
                "pixels",
                format!(
                    "{} exceeds {}",
                    self.width * self.height,
                    limits::TOTAL_MAX_PX
                ),
            ));
        }
        if !(limits::STEPS_MIN..=limits::STEPS_MAX).contains(&self.steps) {
            return Err(bad(
                "steps",
                format!(
                    "{} not in {}..={}",
                    self.steps,
                    limits::STEPS_MIN,
                    limits::STEPS_MAX
                ),
            ));
        }
        if !(limits::CFG_MIN..=limits::CFG_MAX).contains(&self.cfg) {
            return Err(bad(
                "cfg",
                format!(
                    "{} not in {}..={}",
                    self.cfg,
                    limits::CFG_MIN,
                    limits::CFG_MAX
                ),
            ));
        }
        if !(limits::CFG_RESCALE_MIN..=limits::CFG_RESCALE_MAX).contains(&self.cfg_rescale) {
            return Err(bad(
                "cfg_rescale",
                format!(
                    "{} not in {}..={}",
                    self.cfg_rescale,
                    limits::CFG_RESCALE_MIN,
                    limits::CFG_RESCALE_MAX
                ),
            ));
        }
        if let Some(apg) = &self.apg {
            let eta = apg.eta as f32;
            if !(limits::APG_ETA_MIN..=limits::APG_ETA_MAX).contains(&eta) {
                return Err(bad(
                    "apg_eta",
                    format!(
                        "{} not in {}..={}",
                        apg.eta,
                        limits::APG_ETA_MIN,
                        limits::APG_ETA_MAX
                    ),
                ));
            }
            let threshold = apg.norm_threshold as f32;
            if !(limits::APG_NORM_THRESHOLD_MIN..=limits::APG_NORM_THRESHOLD_MAX)
                .contains(&threshold)
            {
                return Err(bad(
                    "apg_norm_threshold",
                    format!(
                        "{} not in {}..={}",
                        apg.norm_threshold,
                        limits::APG_NORM_THRESHOLD_MIN,
                        limits::APG_NORM_THRESHOLD_MAX
                    ),
                ));
            }
            let momentum = apg.momentum as f32;
            if !(limits::APG_MOMENTUM_MIN..=limits::APG_MOMENTUM_MAX).contains(&momentum) {
                return Err(bad(
                    "apg_momentum",
                    format!(
                        "{} not in {}..={}",
                        apg.momentum,
                        limits::APG_MOMENTUM_MIN,
                        limits::APG_MOMENTUM_MAX
                    ),
                ));
            }
        }
        Ok(())
    }
}

/// One img2img request (Lane A, R-2 — the wai img2img
/// nudge, native): the `GenParams` fields plus the init
/// image and the strength lever. The output size is the
/// init image's size; there is deliberately no separate
/// width/height for the two to disagree about. This is a
/// nudge path — global texture/finish re-rolls of an
/// existing image — not an edit path: the route failed
/// its edit proof historically and is labelled nudge-only.
#[derive(Debug, Clone)]
pub struct Img2ImgParams {
    /// The positive prompt.
    pub prompt: String,
    /// The negative prompt (may be empty).
    pub negative: String,
    /// Seed for the counter-based noise stream.
    pub seed: u64,
    /// Sampler steps (the steps actually walked; the
    /// ladder they are cut from is longer — see
    /// `SchedulerKind::ladder_img2img`).
    pub steps: usize,
    /// Which sampler walks the ladder.
    pub sampler: SamplerKind,
    /// Which ladder the sampler walks.
    pub scheduler: SchedulerKind,
    /// Classifier-free guidance scale.
    pub cfg: f32,
    /// Init image pixels, packed RGB row-major,
    /// `init_width * init_height * 3` bytes.
    pub init_rgb: Vec<u8>,
    /// Init image width in pixels (multiple of 8).
    pub init_width: u32,
    /// Init image height in pixels (multiple of 8).
    pub init_height: u32,
    /// The nudge lever, in [0, 1]: 0 returns the init
    /// image pixel-for-pixel, 1 walks the full ladder
    /// from pure noise scaled onto the init latent (the
    /// oracle's denoise semantics). Between, the ladder
    /// truncates and the init latent shows through in
    /// proportion.
    pub strength: f32,
}

impl Img2ImgParams {
    /// The equivalent txt2img request (output size =
    /// init size), for the shared validation and the
    /// shared generation core.
    fn gen_params(&self) -> GenParams {
        GenParams {
            prompt: self.prompt.clone(),
            negative: self.negative.clone(),
            seed: self.seed,
            steps: self.steps,
            sampler: self.sampler,
            scheduler: self.scheduler,
            cfg: self.cfg,
            cfg_rescale: 0.0,
            apg: None,
            width: self.init_width,
            height: self.init_height,
        }
    }

    /// Check the request against the limits module,
    /// before any allocation or GPU work.
    ///
    /// # Errors
    /// Returns `gen_limit` naming the first violated
    /// bound, or `gen_image` when the init buffer does
    /// not match the declared dimensions.
    pub fn validate(&self) -> Result<()> {
        self.gen_params().validate()?;
        if !self.strength.is_finite() || !(0.0..=1.0).contains(&self.strength) {
            return Err(GenError::Limit {
                field: "strength",
                detail: format!("{} not in [0, 1]", self.strength),
            });
        }
        if self.strength > 0.0 {
            // The oracle builds its ladder at
            // int(steps / strength) steps; bound that
            // allocation by name before it happens.
            let total = (f64::from(self.steps as u32) / f64::from(self.strength)) as usize;
            if total > limits::IMG2IMG_TOTAL_STEPS_MAX {
                return Err(GenError::Limit {
                    field: "strength",
                    detail: format!(
                        "strength {} at {} steps implies a {}-step ladder, over the {} bound",
                        self.strength,
                        self.steps,
                        total,
                        limits::IMG2IMG_TOTAL_STEPS_MAX
                    ),
                });
            }
        }
        let expect = self.init_width as usize * self.init_height as usize * 3;
        if self.init_rgb.len() != expect {
            return Err(GenError::Image {
                detail: format!(
                    "init buffer is {} bytes; {}x{} RGB needs {expect}",
                    self.init_rgb.len(),
                    self.init_width,
                    self.init_height
                ),
            });
        }
        Ok(())
    }

    /// SHA-256 of the init pixel buffer (provenance).
    fn init_sha256(&self) -> String {
        sha256_hex(&self.init_rgb)
    }
}

/// Provenance of an img2img run (Lane A, R-2); `None` on
/// a `GeneratedImage` exactly when the run was not
/// img2img.
#[derive(Debug, Clone, Serialize)]
pub struct Img2ImgRecord {
    /// The caller-specified strength the run walked.
    pub strength: f32,
    /// SHA-256 of the init pixel buffer.
    pub init_sha256: String,
    /// First sigma of the truncated ladder — the noise
    /// level the init latent was raised to. 0.0 on the
    /// identity path (no ladder was walked).
    pub start_sigma: f64,
    /// Length of the ladder the truncated ladder was
    /// cut from (`int(steps / strength)`, or `steps`
    /// itself at full strength / on the identity path).
    pub ladder_steps: usize,
    /// True exactly when strength was 0 and the run
    /// returned the init pixels untouched: no encode,
    /// no noise, no sampling.
    pub identity: bool,
}

/// A generated image plus the facts its run record needs.
#[derive(Debug)]
pub struct GeneratedImage {
    /// RGB pixels, row-major, `width * height * 3` bytes.
    pub rgb: Vec<u8>,
    /// Image width.
    pub width: u32,
    /// Image height.
    pub height: u32,
    /// Wall-clock generation time in milliseconds.
    pub elapsed_ms: u64,
    /// SHA-256 of the latent noise buffer (pre-sampler),
    /// a replay fingerprint of the RNG stream.
    pub noise_sha256: String,
    /// Stage 2 conditioning provenance (D-936); `None`
    /// exactly when the run was unconditioned (Stage 1).
    pub conditioning: Option<ConditioningRecord>,
    /// Img2img provenance (Lane A, R-2); `None` exactly
    /// when the run was not img2img.
    pub img2img: Option<Img2ImgRecord>,
}

/// One prompt encoded for the staged API (the graph
/// executor's CLIPTextEncode output): the sequence
/// context, the pooled embedding, and the encoder block
/// count the CFG alignment consumes. Built by
/// [`SdxlModel::encode_text`]; the sampling stage pairs a
/// positive and a negative value.
pub struct EncodedText {
    context: Tensor,
    pooled: Tensor,
    blocks: usize,
}

/// An init latent handed to the sampling stage directly
/// (the graph executor's VAEEncode output): the scaled
/// posterior-mean latent, the img2img strength, and the
/// source image bytes' SHA-256 for the provenance
/// record.
pub struct InitLatent {
    latent: Tensor,
    strength: f32,
    source_sha256: String,
}

impl InitLatent {
    /// Build an init latent from a VAE-encoded tensor
    /// (already scaled by the pipeline's latent factor),
    /// a strength in (0, 1], and the source image's
    /// SHA-256 hex.
    pub fn new(latent: Tensor, strength: f32, source_sha256: String) -> Self {
        Self {
            latent,
            strength,
            source_sha256,
        }
    }
}

/// The outcome of a staged sampling run
/// ([`SdxlModel::sample_latent`]): the final latent plus
/// the provenance the run record needs.
pub struct SampledLatent {
    /// The sampled latent, in the pipeline's latent
    /// convention (decode divides by the VAE scale).
    pub latent: Tensor,
    /// SHA-256 of the latent noise buffer (pre-sampler).
    pub noise_sha256: String,
    /// Img2img provenance; `None` exactly when the run
    /// was not img2img.
    pub img2img: Option<Img2ImgRecord>,
    /// Stage 2 conditioning provenance; `None` exactly
    /// when the run was unconditioned.
    pub conditioning: Option<ConditioningRecord>,
}

/// An image decoded from a latent by the staged API
/// ([`SdxlModel::decode_latent`]).
pub struct DecodedImage {
    /// RGB pixels, row-major, `width * height * 3` bytes.
    pub rgb: Vec<u8>,
    /// Image width.
    pub width: u32,
    /// Image height.
    pub height: u32,
}

/// Loaded Stage 2 conditioning assets (D-936), built from
/// a `ConditioningSpec` before generation and consumed by
/// it: the IP site projections move into the UNet at
/// attach time, so one assets value serves one run.
pub struct ConditioningAssets {
    control: Option<ControlAssets>,
    ip: Option<IpAssets>,
    record: ConditioningRecord,
}

struct ControlAssets {
    net: ControlNet,
    pose: Tensor,
    strength: f64,
    start: f64,
    end: f64,
    cn_type: crate::conditioning::CnType,
}

struct IpAssets {
    tokens_raw: Tensor,
    sites: Vec<(Linear, Linear)>,
    scale: f64,
}

impl ConditioningAssets {
    /// Load and validate every conditioning input for a
    /// generation of `width` x `height`: hashes are taken
    /// for the provenance record, the pose map is decoded
    /// and refused when blank or wrongly sized, and the
    /// reference image is embedded (vision encoder +
    /// resampler) — all before the UNet loads.
    ///
    /// # Errors
    /// Returns `gen_conditioning` for any refused input
    /// and `gen_weights` for misshapen weights files.
    pub fn load(spec: &ConditioningSpec, width: u32, height: u32, device: &Device) -> Result<Self> {
        let mut record = ConditioningRecord {
            control: None,
            ip: None,
        };
        let control = match &spec.control {
            None => None,
            Some(cs) => {
                let controlnet_sha256 = sha256_file(&cs.controlnet_path)?;
                let pose_sha256 = sha256_file(&cs.pose_path)?;
                let pose = load_pose(&cs.pose_path, width, height)?;
                record.control = Some(ControlRecord {
                    pose_path: cs.pose_path.display().to_string(),
                    pose_sha256,
                    controlnet_sha256,
                    strength: cs.strength,
                    cn_type: cs.cn_type.name().to_string(),
                    start: cs.start,
                    end: cs.end,
                    pose_stats: pose.stats,
                });
                let net = ControlNet::load(&cs.controlnet_path, device)?;
                let pose_t = Tensor::from_vec(
                    pose.rgb
                        .iter()
                        .map(|v| f32::from(*v) / 255.0)
                        .collect::<Vec<_>>(),
                    (1, 3, height as usize, width as usize),
                    &Device::Cpu,
                )?
                .to_device(device)?
                .to_dtype(DType::F16)?;
                Some(ControlAssets {
                    net,
                    pose: pose_t,
                    strength: cs.strength,
                    start: cs.start,
                    end: cs.end,
                    cn_type: cs.cn_type,
                })
            }
        };
        let ip = match &spec.ip {
            None => None,
            Some(is) => {
                let ipadapter_sha256 = sha256_file(&is.ipadapter_path)?;
                let clip_vision_sha256 = sha256_file(&is.clip_vision_path)?;
                let reference_sha256 = sha256_file(&is.reference_path)?;
                // Vision + resampler run once, here; both
                // are dropped before the sampling phase
                // (staged residency, as with the UNet).
                let vision = ClipVisionH::load(&is.clip_vision_path, device)?;
                let vision_tokens = vision.embed(&is.reference_path)?;
                drop(vision);
                let weights = load_ip_weights(&is.ipadapter_path, device)?;
                let tokens_raw = weights.resampler.forward(&vision_tokens)?;
                record.ip = Some(IpRecord {
                    reference_path: is.reference_path.display().to_string(),
                    reference_sha256,
                    ipadapter_sha256,
                    clip_vision_sha256,
                    scale: is.scale,
                    embed_rms_raw: rms(&tokens_raw)?,
                    token_count: tokens_raw.dims3()?.1 as u32,
                    embed_norm_factor: 0.0,
                    embed_rms_after: 0.0,
                });
                Some(IpAssets {
                    tokens_raw,
                    sites: weights.sites,
                    scale: is.scale,
                })
            }
        };
        Ok(Self {
            control,
            ip,
            record,
        })
    }
}

/// An img2img run's starting point, prepared by
/// `generate_img2img` before the shared core runs: the
/// init image's latent (already in the pipeline's
/// scaled convention) plus the record facts.
struct Img2ImgStart {
    latent: Tensor,
    strength: f32,
    init_sha256: String,
}

/// The CFG batch and Stage 2 conditioning state for one
/// sampling run, built by `prepare_sampling` and consumed
/// by `run_sampling`'s denoise closure.
struct PreparedSampling {
    /// The aligned, batched sequence context (f16,
    /// [uncond | cond] rows).
    context: Tensor,
    /// The added-conditioning rows (f16, [uncond | cond]).
    added: Tensor,
    /// Stage 2 conditioning provenance for the run record.
    record: Option<ConditioningRecord>,
    /// The loaded ControlNet assets, when conditioned.
    control: Option<ControlAssets>,
    /// The joined added-conditioning batch the
    /// ControlNet consumes, when a ControlNet is present.
    joined_batch: Option<Tensor>,
    /// The duplicated, normalised IP token batch, when
    /// IP-Adapter conditioning is present.
    ip_tokens_batch: Option<Tensor>,
    /// The IP-Adapter attention scale.
    ip_scale: f64,
}

/// Where the UNet weights come from at generate time.
enum UnetSource {
    /// A converted-layout directory; the UNet file is
    /// memory-mapped per generate (the Stage 1 path).
    Dir(PathBuf),
    /// An in-memory tensor map (single-file checkpoint
    /// load, or a layout load with LoRAs merged in).
    Map(Arc<HashMap<String, Tensor>>),
}

/// Provenance of a map-based load (single-file or
/// LoRA-merged): what the checkpoint contained and what
/// each LoRA did. `None` on the Stage 1 directory path.
#[derive(Debug, Clone, Serialize)]
pub struct LoadReport {
    /// `"single_file"` or `"layout_maps"`.
    pub mode: &'static str,
    /// Checkpoint consumption record (single-file loads).
    pub checkpoint: Option<CheckpointReport>,
    /// One entry per LoRA spec, in spec order.
    pub loras: Vec<LoraApplyReport>,
}

/// The loaded SDXL model set.
pub struct SdxlModel {
    unet_source: UnetSource,
    vae: crate::sd::vae::AutoEncoderKL,
    clip: sd::clip::ClipTextTransformer,
    clip2: sd::clip::ClipTextTransformer,
    text_projection: Tensor,
    tokenizer: Tokenizer,
    tokenizer2: Tokenizer,
    device: Device,
    schedule: Schedule,
    /// Load provenance for map-based loads.
    pub load_report: Option<LoadReport>,
}

/// The SDXL VAE configuration, as candle's own
/// `sdxl()` constructor sets it (its `autoencoder`
/// field is not public, so the values are restated
/// here; the parity gates judge them).
fn vae_config() -> crate::sd::vae::AutoEncoderKLConfig {
    crate::sd::vae::AutoEncoderKLConfig {
        block_out_channels: vec![128, 256, 512, 512],
        layers_per_block: 2,
        latent_channels: 4,
        norm_num_groups: 32,
        use_quant_conv: true,
        use_post_quant_conv: true,
    }
}

/// SHA-256 of a byte buffer, lowercase hex.
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(bytes))
}

/// Repeat a `(1, S, D)` context `times` along the
/// sequence axis (the oracle's LCM alignment in
/// `text::aligned_repeats`); a count of 1 is the identity.
fn repeat_context(context: &Tensor, times: usize) -> Result<Tensor> {
    if times == 1 {
        return Ok(context.clone());
    }
    let parts: Vec<&Tensor> = vec![context; times];
    Ok(Tensor::cat(&parts, 1)?)
}

fn load_tensor(path: &Path, name: &str, device: &Device) -> Result<Tensor> {
    // SAFETY: read-only mapping of a weights file this
    // process owns for the run's duration; never mutated.
    #[allow(unsafe_code)]
    let mmap = unsafe { candle::safetensors::MmapedSafetensors::new(path) }.map_err(|e| {
        GenError::Weights {
            detail: format!("{}: {e}", path.display()),
        }
    })?;
    mmap.load(name, device).map_err(|e| GenError::Weights {
        detail: format!("{name}: {e}"),
    })
}

impl SdxlModel {
    /// Load all components from a converted checkpoint
    /// directory (unet/vae/clip/clip2 safetensors plus the
    /// two tokenizer.json files).
    ///
    /// # Errors
    /// Returns `gen_weights` on any missing file or tensor.
    pub fn load(dir: &Path, device: &Device) -> Result<Self> {
        let cfg = sd::StableDiffusionConfig::sdxl(None, None, None);
        let path = |n: &str| -> Result<PathBuf> {
            let p = dir.join(n);
            if p.exists() {
                Ok(p)
            } else {
                Err(GenError::Weights {
                    detail: format!("missing {}", p.display()),
                })
            }
        };
        let vae_path = path("vae.safetensors")?;
        // SAFETY: read-only weights mapping, as in `load_tensor`.
        #[allow(unsafe_code)]
        let vae_vb =
            unsafe { VarBuilder::from_mmaped_safetensors(&[&vae_path], DType::F32, device) }
                .map_err(GenError::from)?;
        let vae = crate::sd::vae::AutoEncoderKL::new(vae_vb, 3, 3, vae_config())
            .map_err(GenError::from)?;
        // Residency discipline: the text encoders live on
        // CPU. Encoding 77 tokens costs milliseconds and
        // keeps ~3.3 GiB of fp32 CLIP weights off the GPU;
        // only the UNet and VAE are GPU-resident.
        let cpu = Device::Cpu;
        let clip =
            sd::build_clip_transformer(&cfg.clip, path("clip.safetensors")?, &cpu, DType::F32)
                .map_err(GenError::from)?;
        let clip2_cfg = cfg.clip2.as_ref().ok_or_else(|| GenError::Weights {
            detail: "sdxl config has no clip2".into(),
        })?;
        let clip2 =
            sd::build_clip_transformer(clip2_cfg, path("clip2.safetensors")?, &cpu, DType::F32)
                .map_err(GenError::from)?;
        let text_projection =
            load_tensor(&path("clip2.safetensors")?, "text_projection.weight", &cpu)?
                .to_dtype(DType::F32)?;
        let tokenizer =
            Tokenizer::from_file(path("tokenizer.json")?).map_err(|e| GenError::Tokenizer {
                detail: e.to_string(),
            })?;
        let tokenizer2 =
            Tokenizer::from_file(path("tokenizer2.json")?).map_err(|e| GenError::Tokenizer {
                detail: e.to_string(),
            })?;
        Ok(Self {
            unet_source: UnetSource::Dir(dir.to_path_buf()),
            vae,
            clip,
            clip2,
            text_projection,
            tokenizer,
            tokenizer2,
            device: device.clone(),
            schedule: Schedule::sdxl(),
            load_report: None,
        })
    }

    /// Load all components from ONE single-file SDXL
    /// checkpoint (the native LDM layout every estate
    /// checkpoint ships in), with `loras` merged into the
    /// component maps at their spec strengths. Tokenizers
    /// are not carried by checkpoints; they are read from
    /// `tokenizer_dir` (`tokenizer.json` / `tokenizer2.json`).
    ///
    /// # Errors
    /// Returns `gen_weights` on any mapping strictness
    /// failure, missing tensor, or LoRA refusal, and
    /// `gen_tokenizer` on missing tokenizer files.
    pub fn load_single_file(
        checkpoint: &Path,
        tokenizer_dir: &Path,
        device: &Device,
        loras: &[LoraSpec],
    ) -> Result<Self> {
        let maps = load_checkpoint(checkpoint)?;
        let report = maps.report.clone();
        let mut model = Self::from_maps(maps, tokenizer_dir, device, loras, "single_file")?;
        if let Some(load_report) = model.load_report.as_mut() {
            load_report.checkpoint = Some(report);
        }
        Ok(model)
    }

    /// Load all components from a converted-layout
    /// directory through tensor maps, with `loras` merged
    /// in. (Without LoRAs, prefer `load`: the mmap path is
    /// the Stage 1 regression anchor.)
    ///
    /// # Errors
    /// Returns the same typed errors as `load_single_file`.
    pub fn load_layout_maps(dir: &Path, device: &Device, loras: &[LoraSpec]) -> Result<Self> {
        let need = |n: &str| -> Result<HashMap<String, Tensor>> { load_layout_file(&dir.join(n)) };
        let maps = CheckpointMaps {
            unet: need("unet.safetensors")?,
            vae: need("vae.safetensors")?,
            clip: need("clip.safetensors")?,
            clip2: need("clip2.safetensors")?,
            report: CheckpointReport {
                unet_tensors: 0,
                vae_tensors: 0,
                clip_tensors: 0,
                clip2_tensors: 0,
                clip_unused: Vec::new(),
                outside_prefix: Vec::new(),
            },
        };
        Self::from_maps(maps, dir, device, loras, "layout_maps")
    }

    /// Build the model set from component tensor maps,
    /// merging `loras` first. Shared by the single-file
    /// and layout-maps constructors.
    fn from_maps(
        mut maps: CheckpointMaps,
        tokenizer_dir: &Path,
        device: &Device,
        loras: &[LoraSpec],
        mode: &'static str,
    ) -> Result<Self> {
        let mut lora_reports: Vec<LoraApplyReport> = Vec::with_capacity(loras.len());
        for spec in loras {
            let loaded: LoadedLora = load_lora(&spec.path)?;
            let mut merged = LoraApplyReport {
                path: spec.path.display().to_string(),
                sha256: loaded.sha256.clone(),
                scale: spec.scale,
                modules_total: loaded.module_count(),
                applied: 0,
                skipped: Vec::new(),
            };
            for (component, map) in [
                (LoraComponent::Unet, &mut maps.unet),
                (LoraComponent::ClipL, &mut maps.clip),
                (LoraComponent::ClipG, &mut maps.clip2),
            ] {
                let part = loaded.apply(component, map, spec.scale, &spec.path)?;
                merged.applied += part.applied;
                merged.skipped.extend(part.skipped);
            }
            lora_reports.push(merged);
        }
        let cfg = sd::StableDiffusionConfig::sdxl(None, None, None);
        let vae = crate::sd::vae::AutoEncoderKL::new(
            VarBuilder::from_tensors(maps.vae, DType::F32, device),
            3,
            3,
            vae_config(),
        )
        .map_err(GenError::from)?;
        let cpu = Device::Cpu;
        let clip = sd::clip::ClipTextTransformer::new(
            VarBuilder::from_tensors(maps.clip, DType::F32, &cpu),
            &cfg.clip,
        )
        .map_err(GenError::from)?;
        let clip2_cfg = cfg.clip2.as_ref().ok_or_else(|| GenError::Weights {
            detail: "sdxl config has no clip2".into(),
        })?;
        let text_projection = maps
            .clip2
            .get("text_projection.weight")
            .ok_or_else(|| GenError::Weights {
                detail: "clip2 map has no text_projection.weight".into(),
            })?
            .to_dtype(DType::F32)?;
        let clip2 = sd::clip::ClipTextTransformer::new(
            VarBuilder::from_tensors(maps.clip2, DType::F32, &cpu),
            clip2_cfg,
        )
        .map_err(GenError::from)?;
        let tok_path = |n: &str| -> Result<PathBuf> {
            let p = tokenizer_dir.join(n);
            if p.exists() {
                Ok(p)
            } else {
                Err(GenError::Weights {
                    detail: format!("missing {}", p.display()),
                })
            }
        };
        let tokenizer =
            Tokenizer::from_file(tok_path("tokenizer.json")?).map_err(|e| GenError::Tokenizer {
                detail: e.to_string(),
            })?;
        let tokenizer2 = Tokenizer::from_file(tok_path("tokenizer2.json")?).map_err(|e| {
            GenError::Tokenizer {
                detail: e.to_string(),
            }
        })?;
        Ok(Self {
            unet_source: UnetSource::Map(Arc::new(maps.unet)),
            vae,
            clip,
            clip2,
            text_projection,
            tokenizer,
            tokenizer2,
            device: device.clone(),
            schedule: Schedule::sdxl(),
            load_report: Some(LoadReport {
                mode,
                checkpoint: None,
                loras: lora_reports,
            }),
        })
    }

    /// Load the UNet and its added-conditioning projection
    /// from the retained weights directory. Kept out of
    /// `load` so `generate` can drop both before the VAE
    /// decode phase: residency is staged (UNet resident only
    /// while sampling), which is what lets a run fit beside
    /// other tenants on a shared card.
    fn load_unet(&self) -> Result<(UNet2DConditionModel, (Linear, Linear))> {
        let device = &self.device;
        let vb = match &self.unet_source {
            UnetSource::Dir(dir) => {
                let unet_path = dir.join("unet.safetensors");
                // SAFETY: read-only weights mapping, as in `load`.
                #[allow(unsafe_code)]
                let vb = unsafe {
                    VarBuilder::from_mmaped_safetensors(&[&unet_path], DType::F16, device)
                }
                .map_err(GenError::from)?;
                vb
            }
            UnetSource::Map(map) => VarBuilder::from_tensors((**map).clone(), DType::F16, device),
        };
        // The UNet is the vendored build (sd module): candle
        // upstream loads the same weights but cannot accept
        // the added conditioning.
        let unet_cfg = UNet2DConditionModelConfig {
            blocks: vec![
                BlockConfig {
                    out_channels: 320,
                    use_cross_attn: None,
                    attention_head_dim: 5,
                },
                BlockConfig {
                    out_channels: 640,
                    use_cross_attn: Some(2),
                    attention_head_dim: 10,
                },
                BlockConfig {
                    out_channels: 1280,
                    use_cross_attn: Some(10),
                    attention_head_dim: 20,
                },
            ],
            center_input_sample: false,
            cross_attention_dim: 2048,
            downsample_padding: 1,
            flip_sin_to_cos: true,
            freq_shift: 0.0,
            layers_per_block: 2,
            mid_block_scale_factor: 1.0,
            norm_eps: 1e-5,
            norm_num_groups: 32,
            sliced_attention_size: None,
            use_linear_projection: true,
        };
        let unet =
            UNet2DConditionModel::new(vb.clone(), 4, 4, false, unet_cfg).map_err(GenError::from)?;
        let add1 = candle_nn::linear(2816, 1280, vb.pp("add_embedding.linear_1"))
            .map_err(GenError::from)?;
        let add2 = candle_nn::linear(1280, 1280, vb.pp("add_embedding.linear_2"))
            .map_err(GenError::from)?;
        Ok((unet, (add1, add2)))
    }

    /// The content-token stream of one prompt under one
    /// tokenizer: the HF encoding minus its BOS/EOS frame.
    /// Batching into encoder blocks is
    /// `text::batch_blocks`; nothing is dropped here or
    /// there (D-980).
    fn content_ids(&self, tok: &Tokenizer, text: &str) -> Result<Vec<u32>> {
        let enc = tok.encode(text, true).map_err(|e| GenError::Tokenizer {
            detail: e.to_string(),
        })?;
        let ids = enc.get_ids();
        match (ids.first(), ids.last()) {
            (Some(&crate::text::BOS_ID), Some(&crate::text::EOS_ID)) if ids.len() >= 2 => {
                Ok(ids[1..ids.len() - 1].to_vec())
            }
            _ => Ok(ids.to_vec()),
        }
    }

    /// Encode one prompt through both CLIPs; returns the
    /// concatenated sequence embedding (f32), the pooled
    /// embedding (f32, 1280), and the encoder block count.
    /// A prompt longer than one block encodes as multiple
    /// 77-token blocks whose penultimate hidden states
    /// concatenate along the sequence axis — the oracle's
    /// chunking (D-980); a prompt past the named content
    /// cap is refused by `text::batch_blocks`, never cut.
    fn encode(&self, text: &str) -> Result<(Tensor, Tensor, usize)> {
        let content = self.content_ids(&self.tokenizer, text)?;
        // ComfyUI's SDXL pair pads asymmetrically: CLIP-L
        // pads with the end token, CLIP-G pads with token 0
        // (sdxl_clip.SDXLClipGTokenizer, pad_with_end=False,
        // special_tokens pad=0). The padding positions are
        // attended by the UNet, so this is load-bearing.
        let content2 = self.content_ids(&self.tokenizer2, text)?;
        let blocks = crate::text::batch_blocks(&content, PAD_ID)?;
        let blocks2 = crate::text::batch_blocks(&content2, 0)?;
        if blocks.len() != blocks2.len() {
            return Err(GenError::Tokenizer {
                detail: format!(
                    "CLIP-L/G tokenizers disagree on block count: {} vs {}",
                    blocks.len(),
                    blocks2.len()
                ),
            });
        }
        let n_blocks = blocks.len();
        // Encoders are CPU-resident (see load). Blocks
        // are encoded one per forward: candle's CLIP
        // attention mask is not batch-safe past batch 1
        // (its (batch, seq, seq) mask cannot broadcast
        // against (batch, heads, seq, seq) attention
        // weights — measured, D-980), and blocks never
        // attend across rows in the oracle's batched run
        // either, so per-block forwards are the same
        // encoding. A one-block prompt makes exactly the
        // pre-D-980 calls, which is what keeps the short
        // path byte-identical.
        let dev = &Device::Cpu;
        let mut hidden_parts: Vec<Tensor> = Vec::with_capacity(n_blocks);
        let mut hidden2_parts: Vec<Tensor> = Vec::with_capacity(n_blocks);
        let mut pooled: Option<Tensor> = None;
        for (i, (block, block2)) in blocks.iter().zip(blocks2.iter()).enumerate() {
            let t = Tensor::new(block.to_vec(), dev)?.reshape((1, limits::TOKEN_LEN))?;
            let t2 = Tensor::new(block2.to_vec(), dev)?.reshape((1, limits::TOKEN_LEN))?;
            // SDXL consumes the penultimate layer's hidden
            // states (pre-final-norm) as the sequence
            // context — the diffusers/ComfyUI convention;
            // the final layer output serves only the
            // pooled embedding.
            let (final1, hidden) = self.clip.forward_until_encoder_layer(&t, usize::MAX, -2)?;
            let _ = final1;
            let (hidden2_final, hidden2) =
                self.clip2
                    .forward_until_encoder_layer(&t2, usize::MAX, -2)?;
            if i == 0 {
                // The oracle keeps only the FIRST block's
                // pooled output, read at that block's first
                // EOS position; every block is EOS-framed
                // by construction, so the position always
                // exists (no fallback index).
                let eos = crate::text::pooled_position(block2);
                let pooled_src = hidden2_final.i((0, eos))?;
                pooled = Some(
                    pooled_src
                        .unsqueeze(0)?
                        .matmul(&self.text_projection.t()?)?
                        .squeeze(0)?,
                );
            }
            hidden_parts.push(hidden);
            hidden2_parts.push(hidden2);
        }
        // Blocks concatenate along the sequence axis in
        // block order (the oracle's dim -2 concat).
        let hidden_refs: Vec<&Tensor> = hidden_parts.iter().collect();
        let hidden2_refs: Vec<&Tensor> = hidden2_parts.iter().collect();
        let hidden = Tensor::cat(&hidden_refs, 1)?;
        let hidden2 = Tensor::cat(&hidden2_refs, 1)?;
        let context = Tensor::cat(&[&hidden, &hidden2], 2)?;
        let pooled = pooled.ok_or_else(|| GenError::Tokenizer {
            detail: "no encoder blocks produced".into(),
        })?;
        Ok((context, pooled, n_blocks))
    }

    /// The joined added-conditioning input (f16, 2816)
    /// for one prompt: [pooled | time-id embedding]. The
    /// ControlNet branch consumes the same joined input
    /// through its own projection, so it is built once
    /// here and shared.
    fn added_joined(&self, pooled: &Tensor, width: u32, height: u32) -> Result<Tensor> {
        let ids = crate::schedule::time_ids_embedding(height, width);
        let ids_t = Tensor::new(ids, &self.device)?.reshape((1, 1536))?;
        let pooled = pooled.reshape((1, 1280))?.to_device(&self.device)?;
        Ok(Tensor::cat(&[&pooled, &ids_t], 1)?.to_dtype(DType::F16)?)
    }

    /// The added-conditioning vector (f16, 1280) for one
    /// prompt: add_embedding([pooled | time-id embedding]).
    fn added(
        &self,
        add: &(Linear, Linear),
        pooled: &Tensor,
        width: u32,
        height: u32,
    ) -> Result<Tensor> {
        let joined = self.added_joined(pooled, width, height)?;
        let h = add.0.forward(&joined)?;
        let h = candle_nn::ops::silu(&h)?;
        Ok(add.1.forward(&h)?)
    }

    /// Generate one image, unconditioned (the Stage 1
    /// path, unchanged).
    ///
    /// # Errors
    /// Returns limit, tokenizer, and tensor errors typed by
    /// the crate error enum.
    pub fn generate(&self, params: &GenParams) -> Result<GeneratedImage> {
        self.generate_inner(params, None, None)
    }

    /// Generate one image by img2img (Lane A, R-2): the
    /// init image is VAE-encoded to latents, noise is
    /// added at the first sigma of the strength-truncated
    /// ladder (the oracle's `noise_scaling` rule), and
    /// the existing samplers denoise from there.
    /// Strength 0 is the identity: the init pixels are
    /// returned untouched, with no encode, noise, or
    /// sampling — the zero end of the lever means "no
    /// nudge", exactly.
    ///
    /// # Errors
    /// Returns the same typed errors as `generate`, plus
    /// `gen_limit` on an out-of-range strength and
    /// `gen_image` on an init buffer that does not match
    /// its declared dimensions.
    pub fn generate_img2img(&self, params: &Img2ImgParams) -> Result<GeneratedImage> {
        params.validate()?;
        if params.strength == 0.0 {
            let started = std::time::Instant::now();
            return Ok(GeneratedImage {
                rgb: params.init_rgb.clone(),
                width: params.init_width,
                height: params.init_height,
                elapsed_ms: started.elapsed().as_millis() as u64,
                // No noise buffer exists on this path;
                // the hash of the empty buffer says so.
                noise_sha256: sha256_hex(&[]),
                conditioning: None,
                img2img: Some(Img2ImgRecord {
                    strength: 0.0,
                    init_sha256: params.init_sha256(),
                    start_sigma: 0.0,
                    ladder_steps: params.steps,
                    identity: true,
                }),
            });
        }
        let latent = self.encode_init(params)?;
        let start = Img2ImgStart {
            latent,
            strength: params.strength,
            init_sha256: params.init_sha256(),
        };
        self.generate_inner(&params.gen_params(), None, Some(start))
    }

    /// VAE-encode an init image into the pipeline's
    /// latent convention: the posterior mean, scaled by
    /// `VAE_SCALE` — the exact inverse of the decode
    /// step's division. The mean, not a posterior sample:
    /// the run's only noise is the seeded counter stream,
    /// which is what keeps img2img twin-run deterministic
    /// (upstream candle exposes no seedable sample; the
    /// vendored VAE's `mean` accessor exists for this).
    fn encode_init(&self, params: &Img2ImgParams) -> Result<Tensor> {
        self.encode_rgb_latent(&params.init_rgb, params.init_width, params.init_height)
    }

    /// VAE-encode raw RGB pixels into the pipeline's
    /// latent convention (the body of `encode_init`,
    /// shared with the staged API): the posterior mean,
    /// scaled by `VAE_SCALE`.
    fn encode_rgb_latent(&self, rgb: &[u8], width: u32, height: u32) -> Result<Tensor> {
        let (w, h) = (width as usize, height as usize);
        let px: Vec<f32> = rgb.iter().map(|v| f32::from(*v) / 127.5 - 1.0).collect();
        let t = Tensor::from_vec(px, (1, h, w, 3), &Device::Cpu)?
            .permute((0, 3, 1, 2))?
            .to_device(&self.device)?
            .to_dtype(DType::F32)?;
        let dist = self.vae.encode(&t)?;
        Ok((dist.mean().clone() * VAE_SCALE)?)
    }

    /// VAE-encode an image for the staged API (the graph
    /// executor's VAEEncode op): RGB pixels in, the scaled
    /// posterior-mean latent out — the exact inverse of
    /// [`SdxlModel::decode_latent`]'s division.
    ///
    /// # Errors
    /// Returns tensor errors from the encode.
    pub fn encode_image_latent(&self, rgb: &[u8], width: u32, height: u32) -> Result<Tensor> {
        self.encode_rgb_latent(rgb, width, height)
    }

    /// Generate one image with Stage 2 conditioning
    /// (D-936). The assets are consumed: the IP site
    /// projections move into this run's UNet.
    ///
    /// # Errors
    /// Returns the same typed errors as `generate`, plus
    /// `gen_conditioning` when the assets and the UNet
    /// disagree (site count) — a weights error by another
    /// name, refused before sampling starts.
    pub fn generate_conditioned(
        &self,
        params: &GenParams,
        assets: ConditioningAssets,
    ) -> Result<GeneratedImage> {
        self.generate_inner(params, Some(assets), None)
    }

    /// Encode one prompt for the staged API (the graph
    /// executor's CLIPTextEncode op): both CLIPs, the
    /// sequence context, the pooled embedding, and the
    /// block count.
    ///
    /// # Errors
    /// Returns tokenizer errors from the encode.
    pub fn encode_text(&self, text: &str) -> Result<EncodedText> {
        let (context, pooled, blocks) = self.encode(text)?;
        Ok(EncodedText {
            context,
            pooled,
            blocks,
        })
    }

    /// Run the sampling stage for the staged API (the
    /// graph executor's KSampler op): prepare the CFG
    /// batch and conditioning against a freshly loaded
    /// UNet, walk the ladder from `params` (starting from
    /// `init`'s latent when one is given), and return the
    /// final latent with its provenance. The UNet is
    /// released before this returns, so a following
    /// [`SdxlModel::decode_latent`] keeps the residency
    /// discipline of the one-shot paths.
    ///
    /// # Errors
    /// Returns the same typed errors as `generate`, plus
    /// `gen_limit` on an out-of-range init strength and
    /// `gen_conditioning` on a UNet/assets disagreement.
    pub fn sample_latent(
        &self,
        params: &GenParams,
        positive: &EncodedText,
        negative: &EncodedText,
        assets: Option<ConditioningAssets>,
        init: Option<InitLatent>,
    ) -> Result<SampledLatent> {
        params.validate()?;
        if let Some(init) = &init {
            if !init.strength.is_finite() || init.strength <= 0.0 || init.strength > 1.0 {
                return Err(GenError::Limit {
                    field: "strength",
                    detail: format!("staged init strength {} outside (0, 1]", init.strength),
                });
            }
        }
        let (mut unet, add_embedding) = self.load_unet()?;
        let prep = self.prepare_sampling(
            params,
            positive,
            negative,
            assets,
            &mut unet,
            &add_embedding,
        )?;
        let init = init.map(|i| Img2ImgStart {
            latent: i.latent,
            strength: i.strength,
            init_sha256: i.source_sha256,
        });
        let (latent, noise_sha256, img2img) = self.run_sampling(params, &prep, &mut unet, init)?;
        Ok(SampledLatent {
            latent,
            noise_sha256,
            img2img,
            conditioning: prep.record,
        })
    }

    /// Decode a latent for the staged API (the graph
    /// executor's VAEDecode op): divide by the VAE scale,
    /// decode, and map to u8 RGB — the same tail the
    /// one-shot paths finish with.
    ///
    /// # Errors
    /// Returns tensor errors from the decode.
    pub fn decode_latent(&self, latent: &Tensor) -> Result<DecodedImage> {
        let decoded = self.vae.decode(&(latent / VAE_SCALE)?)?;
        let img = (((decoded / 2.0)? + 0.5)?.clamp(0.0, 1.0)? * 255.0)?;
        let img = img.to_dtype(DType::U8)?.i(0)?.permute((1, 2, 0))?;
        let (h, w, _) = img.dims3()?;
        let rgb = img.flatten_all()?.to_vec1::<u8>()?;
        Ok(DecodedImage {
            rgb,
            width: w as u32,
            height: h as u32,
        })
    }

    /// Build the CFG batch and the Stage 2 conditioning
    /// state for one sampling run (extracted from
    /// `generate_inner` so the staged API shares it
    /// exactly): context alignment by LCM repetition, the
    /// added-conditioning rows, IP weight attachment, and
    /// the ControlNet batch inputs. `unet` is mutated only
    /// by the IP attach, as before.
    fn prepare_sampling(
        &self,
        params: &GenParams,
        positive: &EncodedText,
        negative: &EncodedText,
        assets: Option<ConditioningAssets>,
        unet: &mut UNet2DConditionModel,
        add_embedding: &(Linear, Linear),
    ) -> Result<PreparedSampling> {
        // The CFG batch needs one sequence length for both
        // rows: the oracle aligns by repeating the shorter
        // context to the LCM of the two lengths (exact for
        // cross-attention; see text::aligned_repeats).
        let (rep_uncond, rep_cond) =
            crate::text::aligned_repeats(negative.blocks, positive.blocks)?;
        let ctx_uncond = repeat_context(&negative.context, rep_uncond)?;
        let ctx_cond = repeat_context(&positive.context, rep_cond)?;
        let context = Tensor::cat(&[&ctx_uncond, &ctx_cond], 0)?
            .to_dtype(DType::F16)?
            .to_device(&self.device)?;
        let added = Tensor::cat(
            &[
                &self.added(add_embedding, &negative.pooled, params.width, params.height)?,
                &self.added(add_embedding, &positive.pooled, params.width, params.height)?,
            ],
            0,
        )?;
        // Stage 2 conditioning preparation. Unconditioned
        // runs skip all of it and take the Stage 1 call
        // path in the sampler closure, byte for byte.
        let mut record = None;
        let mut control = None;
        let mut joined_batch = None;
        let mut ip_tokens_batch = None;
        let mut ip_scale = 0.0;
        if let Some(assets) = assets {
            let ConditioningAssets {
                control: c,
                ip,
                record: mut rec,
            } = assets;
            if let Some(ip) = ip {
                unet.attach_ip_weights(ip.sites)?;
                // Per-reference embed normalisation: the
                // token-count penalty (see ipadapter
                // module docs for the calibration sweep).
                let (tokens_norm, factor) = normalize_reference_embed(&ip.tokens_raw)?;
                if let Some(ip_rec) = rec.ip.as_mut() {
                    ip_rec.embed_norm_factor = factor;
                    ip_rec.embed_rms_after = rms(&tokens_norm)?;
                }
                ip_tokens_batch =
                    Some(Tensor::cat(&[&tokens_norm, &tokens_norm], 0)?.to_dtype(DType::F16)?);
                ip_scale = ip.scale;
            }
            if c.is_some() {
                joined_batch = Some(Tensor::cat(
                    &[
                        &self.added_joined(&negative.pooled, params.width, params.height)?,
                        &self.added_joined(&positive.pooled, params.width, params.height)?,
                    ],
                    0,
                )?);
            }
            control = c;
            record = Some(rec);
        }
        Ok(PreparedSampling {
            context,
            added,
            record,
            control,
            joined_batch,
            ip_tokens_batch,
            ip_scale,
        })
    }

    /// Walk the ladder for one sampling run (extracted
    /// from `generate_inner` so the staged API shares it
    /// exactly): seeded initial noise, the img2img ladder
    /// truncation and start state when `img2img` is given,
    /// the CFG denoise closure, and the sampler dispatch.
    /// Returns the final latent, the noise hash, and the
    /// img2img provenance record.
    fn run_sampling(
        &self,
        params: &GenParams,
        prep: &PreparedSampling,
        unet: &mut UNet2DConditionModel,
        img2img: Option<Img2ImgStart>,
    ) -> Result<(Tensor, String, Option<Img2ImgRecord>)> {
        let dev = &self.device;
        let lw = (params.width / 8) as usize;
        let lh = (params.height / 8) as usize;
        let n = 4 * lw * lh;
        let mut noise = vec![0f32; n];
        GaussianStream::new(params.seed).fill_gaussian(&mut noise);
        use sha2::Digest;
        let mut hasher = sha2::Sha256::new();
        for v in &noise {
            hasher.update(v.to_le_bytes());
        }
        let noise_sha256 = format!("{:x}", hasher.finalize());
        let noise_t = Tensor::from_vec(noise, (1, 4, lh, lw), &Device::Cpu)?.to_device(dev)?;
        // Img2img (Lane A, R-2): the ladder truncates by
        // strength and the walk starts from the init
        // latent raised by noise at its first sigma —
        // the oracle's `noise_scaling` (latent + noise *
        // sigma). Unconditioned txt2img keeps the plain
        // ladder and the pure-noise start, byte for byte.
        let (sigmas, img2img_record) = match &img2img {
            Some(start) => {
                let (sigmas, total) = params.scheduler.ladder_img2img(
                    &self.schedule,
                    params.steps,
                    f64::from(start.strength),
                );
                let record = Img2ImgRecord {
                    strength: start.strength,
                    init_sha256: start.init_sha256.clone(),
                    start_sigma: sigmas[0],
                    ladder_steps: total,
                    identity: false,
                };
                (sigmas, Some(record))
            }
            None => (params.scheduler.ladder(&self.schedule, params.steps), None),
        };
        let x0_latent = match &img2img {
            Some(start) => (&start.latent + &(noise_t * sigmas[0])?)?,
            None => (noise_t * sigmas[0])?,
        };
        let context_ref = &prep.context;
        let added_ref = &prep.added;
        let schedule = &self.schedule;
        let cfg_scale = params.cfg;
        let cfg_rescale = params.cfg_rescale;
        let apg_params = params.apg;
        let apg_state = std::cell::RefCell::new(ApgState::default());
        let steps_total = params.steps;
        let step_counter = std::cell::Cell::new(0usize);
        let control_ref = &prep.control;
        let joined_ref = &prep.joined_batch;
        let ip_tokens_ref = &prep.ip_tokens_batch;
        let ip_scale = prep.ip_scale;
        let denoise = |x_in: &Tensor, sigma: f64| -> Result<Tensor> {
            // EPS preconditioning (ComfyUI model_sampling
            // EPS.calculate_input, sigma_data = 1): the UNet
            // sees x / sqrt(sigma^2 + 1); the denoised
            // conversion below uses the unscaled state.
            let xb = (Tensor::cat(&[x_in, x_in], 0)? / (sigma * sigma + 1.0).sqrt())?
                .to_dtype(DType::F16)?;
            let timestep = schedule.timestep(sigma) as f64;
            let eps = if control_ref.is_none() && ip_tokens_ref.is_none() {
                unet.forward_with_added(&xb, timestep, context_ref, Some(added_ref))?
            } else {
                let step = step_counter.get();
                step_counter.set(step + 1);
                let mut down_res: Option<Vec<Tensor>> = None;
                let mut mid_res: Option<Tensor> = None;
                if let (Some(cn), Some(joined)) = (control_ref, joined_ref) {
                    let frac = step as f64 / steps_total as f64;
                    if crate::conditioning::control_window_active(frac, cn.start, cn.end) {
                        let pose_batch = Tensor::cat(&[&cn.pose, &cn.pose], 0)?;
                        let (down, mid) = cn.net.forward(
                            &xb,
                            timestep,
                            context_ref,
                            joined,
                            &pose_batch,
                            cn.cn_type,
                        )?;
                        let scaled = down
                            .iter()
                            .map(|r| r * cn.strength)
                            .collect::<candle::Result<Vec<_>>>()?;
                        down_res = Some(scaled);
                        mid_res = Some((mid * cn.strength)?);
                    }
                }
                let ip_ctx = ip_tokens_ref.as_ref().map(|t| IpContext {
                    tokens: t,
                    scale: ip_scale,
                });
                unet.forward_with_conditioning(
                    &xb,
                    timestep,
                    context_ref,
                    ConditioningInputs {
                        added_embedding: Some(added_ref),
                        down_block_additional_residuals: down_res.as_deref(),
                        mid_block_additional_residual: mid_res.as_ref(),
                        ip: ip_ctx.as_ref(),
                    },
                )?
            }
            .to_dtype(DType::F32)?;
            let eps_uncond = eps.narrow(0, 0, 1)?;
            let eps_cond = eps.narrow(0, 1, 1)?;
            // Guidance composition. The plain path (no
            // rescale, APG absent) is the original eps-space
            // composition, untouched, so the landed
            // samplers' outputs stay byte-identical. With a
            // modifier active the composition moves to x0
            // space, where the oracle's guidance patches
            // operate: APG rewrites the cond entry first
            // (its pre_cfg position), then CFG-rescale's
            // std-matching combination — or the plain
            // combination — consumes the pair. At cfg 0 the
            // APG rewrite is skipped (it divides by the
            // scale; the combination is uncond regardless).
            if cfg_rescale == 0.0 && apg_params.is_none() {
                let eps = (eps_uncond.clone() + ((eps_cond - eps_uncond)? * cfg_scale as f64)?)?;
                let x0 = (x_in - (eps * sigma)?)?;
                return Ok(x0);
            }
            let x0_cond = (x_in - (eps_cond * sigma)?)?;
            let x0_uncond = (x_in - (eps_uncond * sigma)?)?;
            let cond_eff = match apg_params {
                Some(apg) if cfg_scale != 0.0 => apg_modified_cond(
                    &mut apg_state.borrow_mut(),
                    &x0_cond,
                    &x0_uncond,
                    sigma,
                    cfg_scale as f64,
                    apg,
                )?,
                _ => x0_cond,
            };
            let x0 = if cfg_rescale > 0.0 {
                cfg_rescale_combine(
                    x_in,
                    &cond_eff,
                    &x0_uncond,
                    sigma,
                    cfg_scale as f64,
                    cfg_rescale as f64,
                )?
            } else {
                (x0_uncond.clone() + ((cond_eff - x0_uncond)? * cfg_scale as f64)?)?
            };
            Ok(x0)
        };
        let x = match params.sampler {
            SamplerKind::Dpmpp2m => dpmpp_2m(x0_latent, &sigmas, denoise)?,
            SamplerKind::Euler => euler(x0_latent, &sigmas, denoise)?,
            SamplerKind::Unipc => unipc(x0_latent, &sigmas, denoise)?,
            SamplerKind::DpmppSde => {
                // DPM++ SDE fresh noise: a dedicated
                // counter stream off the run seed (its own
                // named salt), drawn per SDE stage whose
                // sigma_up is positive (the sampler's own
                // contract), shaped like the latent state.
                let mut stream = GaussianStream::new(params.seed ^ DPMPP_SDE_NOISE_SALT);
                let noise_device = dev.clone();
                dpmpp_sde(x0_latent, &sigmas, denoise, move || {
                    let mut buf = vec![0f32; n];
                    stream.fill_gaussian(&mut buf);
                    Ok(Tensor::from_vec(buf, (1, 4, lh, lw), &Device::Cpu)?
                        .to_device(&noise_device)?)
                })?
            }
            SamplerKind::EulerAncestral => {
                // Ancestral fresh noise: a dedicated
                // counter stream off the run seed (named
                // salt), drawn only on steps whose
                // sigma_up is positive (the sampler's own
                // contract), shaped like the latent state.
                let mut stream = GaussianStream::new(params.seed ^ ANCESTRAL_NOISE_SALT);
                let noise_device = dev.clone();
                euler_ancestral(x0_latent, &sigmas, denoise, move || {
                    let mut buf = vec![0f32; n];
                    stream.fill_gaussian(&mut buf);
                    Ok(Tensor::from_vec(buf, (1, 4, lh, lw), &Device::Cpu)?
                        .to_device(&noise_device)?)
                })?
            }
            SamplerKind::Dpmpp2mSde => {
                // SDE fresh noise: a dedicated counter
                // stream off the run seed (its own named
                // salt), drawn on every non-terminal step
                // (the sampler's own contract), shaped
                // like the latent state.
                let mut stream = GaussianStream::new(params.seed ^ SDE_NOISE_SALT);
                let noise_device = dev.clone();
                dpmpp_2m_sde(x0_latent, &sigmas, denoise, move || {
                    let mut buf = vec![0f32; n];
                    stream.fill_gaussian(&mut buf);
                    Ok(Tensor::from_vec(buf, (1, 4, lh, lw), &Device::Cpu)?
                        .to_device(&noise_device)?)
                })?
            }
        };
        Ok((x, noise_sha256, img2img_record))
    }

    fn generate_inner(
        &self,
        params: &GenParams,
        assets: Option<ConditioningAssets>,
        img2img: Option<Img2ImgStart>,
    ) -> Result<GeneratedImage> {
        params.validate()?;
        let started = std::time::Instant::now();
        let negative = self.encode_text(&params.negative)?;
        let positive = self.encode_text(&params.prompt)?;
        let (mut unet, add_embedding) = self.load_unet()?;
        let prep = self.prepare_sampling(
            params,
            &positive,
            &negative,
            assets,
            &mut unet,
            &add_embedding,
        )?;
        let (x, noise_sha256, img2img_record) =
            self.run_sampling(params, &prep, &mut unet, img2img)?;
        // Staged residency: the UNet and its projection are
        // released before the decode phase (see load_unet).
        drop(unet);
        drop(add_embedding);
        let decoded = self.decode_latent(&x)?;
        Ok(GeneratedImage {
            rgb: decoded.rgb,
            width: params.width,
            height: params.height,
            elapsed_ms: started.elapsed().as_millis() as u64,
            noise_sha256,
            conditioning: prep.record,
            img2img: img2img_record,
        })
    }
}

/// Write an RGB buffer as a PNG.
///
/// # Errors
/// Returns `gen_image` on encode failure.
pub fn write_png(img: &GeneratedImage, path: &Path) -> Result<()> {
    let buf =
        image::RgbImage::from_raw(img.width, img.height, img.rgb.clone()).ok_or_else(|| {
            GenError::Image {
                detail: "buffer size mismatch".into(),
            }
        })?;
    buf.save(path).map_err(|e| GenError::Image {
        detail: e.to_string(),
    })?;
    Ok(())
}

#[cfg(test)]
mod battery {
    //! The long-prompt battery item (D-980): the regression
    //! gate for the D-976 truncation defect at generation
    //! level. The CPU half of the gate is the token
    //! preservation suite in `text::tests`, which runs in
    //! the default `cargo test`; this item is the GPU half,
    //! in the Stage 1/2 battery's own shape — it generates
    //! Prima's keeper prompt verbatim (111 tokens with
    //! frame; 109 content, 2 encoder blocks) at the battery
    //! settings and holds the plate to the figuration
    //! health floor the D-976 audit measured. GPU-gated
    //! like the rest of the battery: run it with
    //! `cargo test -p torogao-gen --release -- --ignored`
    //! and `TOROGAO_GEN_TEST_WEIGHTS` /
    //! `TOROGAO_GEN_TEST_OUT` set.
    use super::*;

    /// Prima's keeper prompt, verbatim from the round-tg
    /// record TG-P1.json (the D-976 specimen).
    const PRIMA_PROMPT: &str = "solo, 1girl, adult woman, full body, standing, neutral pose, front view, arms at sides, arms slightly away from body, hands visible, legs slightly apart, head to toe in frame, plain white background, simple background, flat cel shading, bold outlines, anime style, silver hair, long wavy hair, hair to waist, red eyes, heart-shaped pupils, soft oval face, calm neutral expression, slight smile, average build, medium breasts, tailored black vest, white blouse, black pencil skirt, black high heels";
    /// Prima's keeper negative, verbatim from TG-P1.json
    /// (129 content tokens, 2 encoder blocks).
    const PRIMA_NEGATIVE: &str = "worst quality, low quality, blurry, deformed hands, extra fingers, missing fingers, extra limbs, missing limbs, crossed arms, hands on hips, hands in pockets, cropped, out of frame, feet cropped, head cropped, watermark, text, logo, emblem, heart logo, heart symbol on clothing, floating hearts, multiple girls, multiple views, character sheet, collage, chibi, child, loli, young, 3d, realistic, photo, flat salmon skin, pink skin patches, unshaded skin blocks, dark background, gradient background, patterned background, blue hair, dark hair, two-tone hair, short hair";

    /// Figuration health floor, min per-channel std.
    /// Derived from the audit's plate-stats.json, Prima
    /// plates at the keeper recipe: every collapsed
    /// (truncated-text) plate measures std_min at most
    /// 28.57 and every full-text plate at least 29.64 —
    /// std_min is the one statistic that separates the
    /// two measured sets, so it carries the floor. The
    /// margin is thin (~0.5 a side) and specimen-specific
    /// (this prompt, this seed family); per D-221 the
    /// numbers support the gate, they do not rule alone.
    const STD_FLOOR: f64 = 29.0;
    /// Figuration health floor, mean gradient: catches
    /// the flat-collapse regime (the round plates measured
    /// 0.71–1.27). Grad does NOT separate the sets on its
    /// own (collapsed reaches 2.30, healthy dips to 1.87),
    /// so this floor sits below every healthy plate
    /// measured (min 1.87) and only excludes flat plates.
    const GRAD_FLOOR: f64 = 1.5;

    /// Plate statistics exactly as the audit's
    /// plate_stats.py: per-channel population std, and
    /// grad = (mean |d/dw| + mean |d/dh|) / 2 over the RGB
    /// array.
    fn plate_stats(img: &GeneratedImage) -> ([f64; 3], f64) {
        let (w, h) = (img.width as usize, img.height as usize);
        let px = |x: usize, y: usize, c: usize| f64::from(img.rgb[(y * w + x) * 3 + c]);
        let mut stds = [0.0; 3];
        for (c, std) in stds.iter_mut().enumerate() {
            let n = (w * h) as f64;
            let mean = (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .map(|(x, y)| px(x, y, c))
                .sum::<f64>()
                / n;
            let var = (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .map(|(x, y)| (px(x, y, c) - mean).powi(2))
                .sum::<f64>()
                / n;
            *std = var.sqrt();
        }
        let mut dx = 0.0;
        for y in 0..h {
            for x in 0..w - 1 {
                for c in 0..3 {
                    dx += (px(x + 1, y, c) - px(x, y, c)).abs();
                }
            }
        }
        dx /= (h * (w - 1) * 3) as f64;
        let mut dy = 0.0;
        for y in 0..h - 1 {
            for x in 0..w {
                for c in 0..3 {
                    dy += (px(x, y + 1, c) - px(x, y, c)).abs();
                }
            }
        }
        dy /= ((h - 1) * w * 3) as f64;
        (stds, (dx + dy) / 2.0)
    }

    #[test]
    #[ignore = "GPU battery: needs the A6000 lane and TOROGAO_GEN_TEST_WEIGHTS/OUT"]
    fn battery_long_prompt_prima_keeper() {
        let weights = std::env::var("TOROGAO_GEN_TEST_WEIGHTS")
            .expect("TOROGAO_GEN_TEST_WEIGHTS must name the converted SDXL weights dir");
        let out_dir = std::env::var("TOROGAO_GEN_TEST_OUT")
            .expect("TOROGAO_GEN_TEST_OUT must name the record output dir");
        let out_dir = PathBuf::from(out_dir);
        std::fs::create_dir_all(&out_dir).expect("create out dir");
        let device = Device::new_cuda(0).expect("CUDA device 0");
        let model = SdxlModel::load(Path::new(&weights), &device).expect("load weights");
        // The record's token facts, from the crate's own
        // path: content streams and block counts.
        let prompt_content = model
            .content_ids(&model.tokenizer, PRIMA_PROMPT)
            .expect("tokenize prompt");
        let negative_content = model
            .content_ids(&model.tokenizer, PRIMA_NEGATIVE)
            .expect("tokenize negative");
        let prompt_blocks = crate::text::batch_blocks(&prompt_content, PAD_ID)
            .expect("batch prompt")
            .len();
        let negative_blocks = crate::text::batch_blocks(&negative_content, PAD_ID)
            .expect("batch negative")
            .len();
        assert_eq!(prompt_content.len(), 109);
        assert_eq!(prompt_blocks, 2);
        assert_eq!(negative_blocks, 2);
        // Battery settings (the Stage 2 WAI items' shape):
        // 832x1216, 30 steps, CFG 6.0; seed is the keeper
        // seed so the plate is comparable to the round.
        let params = GenParams {
            prompt: PRIMA_PROMPT.to_string(),
            negative: PRIMA_NEGATIVE.to_string(),
            seed: 91001,
            steps: 30,
            sampler: SamplerKind::Dpmpp2m,
            scheduler: SchedulerKind::Karras,
            cfg: 6.0,
            cfg_rescale: 0.0,
            apg: None,
            width: 832,
            height: 1216,
        };
        let img = model.generate(&params).expect("generate");
        let png_path = out_dir.join("battery-long-prima.png");
        write_png(&img, &png_path).expect("write png");
        let (stds, grad) = plate_stats(&img);
        let std_min = stds.iter().copied().fold(f64::INFINITY, f64::min);
        let record = format!(
            "{{\n  \"run_id\": \"d980-battery-long-prima\",\n  \"prompt_content_tokens\": {},\n  \"prompt_blocks\": {},\n  \"negative_content_tokens\": {},\n  \"negative_blocks\": {},\n  \"seed\": {},\n  \"steps\": {},\n  \"cfg\": {},\n  \"width\": {},\n  \"height\": {},\n  \"noise_sha256\": \"{}\",\n  \"elapsed_ms\": {},\n  \"channel_std\": [{:.3}, {:.3}, {:.3}],\n  \"std_min\": {:.3},\n  \"grad\": {:.4},\n  \"std_floor\": {},\n  \"grad_floor\": {},\n  \"png\": \"battery-long-prima.png\"\n}}\n",
            prompt_content.len(),
            prompt_blocks,
            negative_content.len(),
            negative_blocks,
            params.seed,
            params.steps,
            params.cfg,
            params.width,
            params.height,
            img.noise_sha256,
            img.elapsed_ms,
            stds[0],
            stds[1],
            stds[2],
            std_min,
            grad,
            STD_FLOOR,
            GRAD_FLOOR,
        );
        std::fs::write(out_dir.join("battery-long-prima.json"), record).expect("write record");
        assert!(
            std_min >= STD_FLOOR && grad >= GRAD_FLOOR,
            "figuration health floor missed: std_min {std_min:.2} (floor {STD_FLOOR}), \
             grad {grad:.3} (floor {GRAD_FLOOR}) — the D-976 collapsed Prima plates \
             measured std_min <= 28.57; a miss here means long-prompt conditioning \
             regressed"
        );
    }
}

#[cfg(test)]
mod img2img_tests {
    //! Lane A (R-2) img2img gates. The CPU half is the
    //! validation suite below — it runs in the default
    //! `cargo test`. The GPU half is the battery at the
    //! bottom, in the Stage 1/2 battery's own shape:
    //! `cargo test -p torogao-gen --release -- --ignored`
    //! with `TOROGAO_GEN_TEST_CKPT` (single-file SDXL
    //! checkpoint), `TOROGAO_GEN_TEST_TOK` (tokenizer
    //! dir), and `TOROGAO_GEN_TEST_OUT` set.
    use super::*;

    fn params(strength: f32) -> Img2ImgParams {
        Img2ImgParams {
            prompt: "nudge".to_string(),
            negative: String::new(),
            seed: 2701,
            steps: 28,
            sampler: SamplerKind::EulerAncestral,
            scheduler: SchedulerKind::Karras,
            cfg: 6.0,
            init_rgb: vec![0u8; 64 * 64 * 3],
            init_width: 64,
            init_height: 64,
            strength,
        }
    }

    #[test]
    fn guidance_bounds_are_enforced_by_name() {
        // The img2img params carry guidance off; mutate the
        // equivalent GenParams directly.
        let base = params(1.0).gen_params();
        assert!(base.validate().is_ok());
        let mut p = base.clone();
        p.cfg_rescale = 0.7;
        p.apg = Some(ApgParams::default());
        assert!(p.validate().is_ok());
        for bad in [-0.1, 1.1, f32::NAN] {
            let mut p = base.clone();
            p.cfg_rescale = bad;
            let err = p.validate().err();
            assert!(
                matches!(
                    err,
                    Some(GenError::Limit {
                        field: "cfg_rescale",
                        ..
                    })
                ),
                "cfg_rescale {bad} gave {err:?}"
            );
        }
        let mut p = base.clone();
        p.apg = Some(ApgParams {
            eta: 10.5,
            ..ApgParams::default()
        });
        assert!(matches!(
            p.validate().err(),
            Some(GenError::Limit {
                field: "apg_eta",
                ..
            })
        ));
        let mut p = base.clone();
        p.apg = Some(ApgParams {
            norm_threshold: 51.0,
            ..ApgParams::default()
        });
        assert!(matches!(
            p.validate().err(),
            Some(GenError::Limit {
                field: "apg_norm_threshold",
                ..
            })
        ));
        let mut p = base;
        p.apg = Some(ApgParams {
            momentum: -5.5,
            ..ApgParams::default()
        });
        assert!(matches!(
            p.validate().err(),
            Some(GenError::Limit {
                field: "apg_momentum",
                ..
            })
        ));
    }

    #[test]
    fn strength_bounds_are_enforced_by_name() {
        // Validation half: the endpoints of the lever
        // are accepted.
        assert!(params(0.0).validate().is_ok());
        assert!(params(1.0).validate().is_ok());
        assert!(params(0.5).validate().is_ok());
        // Adversarial half: outside the lever, and the
        // non-finite values a caller's float math can
        // produce, are refused as gen_limit(strength).
        for bad in [-0.25, 1.5, f32::NAN, f32::INFINITY] {
            let err = params(bad).validate().err();
            assert!(
                matches!(
                    err,
                    Some(GenError::Limit {
                        field: "strength",
                        ..
                    })
                ),
                "strength {bad} gave {err:?}"
            );
        }
    }

    #[test]
    fn implied_ladder_is_bounded_by_name() {
        // strength 0.001 at 60 steps implies a 60_000-step
        // ladder: refused before any allocation.
        let mut p = params(0.001);
        p.steps = 60;
        let err = p.validate().err();
        assert!(matches!(
            err,
            Some(GenError::Limit {
                field: "strength",
                ..
            })
        ));
    }

    #[test]
    fn init_buffer_must_match_declared_dimensions() {
        let mut p = params(0.5);
        p.init_rgb.truncate(100);
        let err = p.validate().err();
        assert!(matches!(err, Some(GenError::Image { .. })), "{err:?}");
    }

    #[test]
    fn init_dimensions_follow_the_genparams_bounds() {
        // 63 is not a multiple of 8: the shared
        // GenParams validation refuses it as width.
        let mut p = params(0.5);
        p.init_width = 63;
        p.init_rgb = vec![0u8; 63 * 64 * 3];
        let err = p.validate().err();
        assert!(matches!(err, Some(GenError::Limit { field: "width", .. })));
    }

    /// A deterministic synthetic init image: a smooth
    /// gradient plus hard-edged blocks, so the VAE sees
    /// both low- and high-frequency content.
    fn synthetic_init(width: u32, height: u32) -> Vec<u8> {
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height {
            for x in 0..width {
                let block = if (x / 64 + y / 64) % 2 == 0 {
                    40u8
                } else {
                    0u8
                };
                rgb.push(((x * 255 / width.max(1)) as u8).saturating_add(block));
                rgb.push(((y * 255 / height.max(1)) as u8).saturating_add(block));
                rgb.push(128u8.saturating_add(block));
            }
        }
        rgb
    }

    /// Mean absolute per-channel pixel delta between two
    /// same-sized RGB buffers — the battery's one
    /// distance measure, stated once here.
    fn mean_abs_delta(a: &[u8], b: &[u8]) -> f64 {
        assert_eq!(a.len(), b.len());
        let sum: u64 = a
            .iter()
            .zip(b.iter())
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum();
        sum as f64 / a.len() as f64
    }

    fn battery_model() -> SdxlModel {
        let ckpt = std::env::var("TOROGAO_GEN_TEST_CKPT")
            .expect("TOROGAO_GEN_TEST_CKPT must name the single-file checkpoint");
        let tok = std::env::var("TOROGAO_GEN_TEST_TOK")
            .expect("TOROGAO_GEN_TEST_TOK must name the tokenizer dir");
        let device = Device::new_cuda(0).expect("CUDA device 0");
        SdxlModel::load_single_file(Path::new(&ckpt), Path::new(&tok), &device, &[])
            .expect("load checkpoint")
    }

    fn battery_params(init_rgb: Vec<u8>, strength: f32) -> Img2ImgParams {
        Img2ImgParams {
            prompt: "masterpiece, best quality, 1girl, solo, standing, full body".to_string(),
            negative: "lowres, bad anatomy, bad hands, worst quality, low quality, \
                       blurry, deformed, extra fingers, missing fingers"
                .to_string(),
            seed: 2701,
            steps: 28,
            sampler: SamplerKind::EulerAncestral,
            scheduler: SchedulerKind::Karras,
            cfg: 6.0,
            init_rgb,
            init_width: 512,
            init_height: 512,
            strength,
        }
    }

    #[test]
    #[ignore = "GPU battery: needs the A6000 lane and TOROGAO_GEN_TEST_CKPT/TOK/OUT"]
    fn battery_img2img_strength_zero_is_identity() {
        // Positive control: the zero end of the lever
        // returns the init image pixel-for-pixel.
        let model = battery_model();
        let init = synthetic_init(512, 512);
        let out = model
            .generate_img2img(&battery_params(init.clone(), 0.0))
            .expect("img2img at strength 0");
        assert_eq!(out.rgb, init, "strength 0 must be the identity");
        let record = out.img2img.expect("img2img record");
        assert!(record.identity);
        assert_eq!(record.start_sigma, 0.0);
    }

    #[test]
    #[ignore = "GPU battery: needs the A6000 lane and TOROGAO_GEN_TEST_CKPT/TOK/OUT"]
    fn battery_img2img_determinism_and_monotonic_distance() {
        let out_dir = std::env::var("TOROGAO_GEN_TEST_OUT")
            .expect("TOROGAO_GEN_TEST_OUT must name the record output dir");
        let out_dir = PathBuf::from(out_dir);
        std::fs::create_dir_all(&out_dir).expect("create out dir");
        let model = battery_model();
        let init = synthetic_init(512, 512);
        // Twin-run determinism at strength 0.5: same
        // inputs + seed, byte-identical pixels and PNG.
        let a = model
            .generate_img2img(&battery_params(init.clone(), 0.5))
            .expect("img2img run a");
        let b = model
            .generate_img2img(&battery_params(init.clone(), 0.5))
            .expect("img2img run b");
        assert_eq!(a.rgb, b.rgb, "twin runs must be byte-identical");
        assert_eq!(a.noise_sha256, b.noise_sha256);
        write_png(&a, &out_dir.join("battery-img2img-s050-a.png")).expect("write a");
        write_png(&b, &out_dir.join("battery-img2img-s050-b.png")).expect("write b");
        let png_a = std::fs::read(out_dir.join("battery-img2img-s050-a.png")).expect("read a");
        let png_b = std::fs::read(out_dir.join("battery-img2img-s050-b.png")).expect("read b");
        assert_eq!(png_a, png_b, "twin-run PNG files must be byte-identical");
        // Monotonic distance: the output's mean abs pixel
        // delta from the init grows with strength.
        let d25 = mean_abs_delta(
            &model
                .generate_img2img(&battery_params(init.clone(), 0.25))
                .expect("img2img 0.25")
                .rgb,
            &init,
        );
        let d50 = mean_abs_delta(&a.rgb, &init);
        let d75 = mean_abs_delta(
            &model
                .generate_img2img(&battery_params(init.clone(), 0.75))
                .expect("img2img 0.75")
                .rgb,
            &init,
        );
        assert!(
            d25 < d50 && d50 < d75,
            "distance must increase with strength: {d25:.3} < {d50:.3} < {d75:.3}"
        );
    }
}
