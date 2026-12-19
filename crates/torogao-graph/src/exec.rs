//! The executor: demand-pull evaluation of a linted
//! graph over torogao-gen's native SDXL core.
//!
//! Semantics, stated once and kept: the whole graph is
//! linted before anything executes (unknown class,
//! dangling link, out-of-range slot, unresolvable name,
//! or an out-of-bound literal refuses the run whole);
//! execution then pulls from the graph's SaveImage
//! sinks, evaluating only the branches they reach, in
//! deterministic node order. At most one checkpoint is
//! resident at a time ([`MAX_RESIDENT_MODELS`]); a
//! second distinct checkpoint in one run is refused
//! rather than silently swapping weights mid-graph.
//!
//! The Phase A op set is the SDXL serving set:
//! CheckpointLoaderSimple, CLIPTextEncode,
//! EmptyLatentImage, FaceDetail, LoadImage, VAEEncode,
//! KSampler, VAEDecode, SaveImage,
//! IPAdapterUnifiedLoader, and IPAdapterAdvanced. The
//! conditioning tier adds ControlNetLoader and
//! ControlNetApplyAdvanced (the ControlNet half of
//! Stage 2 conditioning; the IP-Adapter half is the
//! IPAdapter pair above). Every other class is refused
//! at lint by name — the
//! executor never improvises an op.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use candle_core::{Device, Tensor};
use serde_json::Value;
use torogao_gen::pipeline::{ConditioningAssets, DecodedImage, EncodedText, InitLatent, SdxlModel};
use torogao_gen::{
    CnType, ConditioningSpec, ControlSpec, GenParams, IpSpec, SamplerKind, SchedulerKind,
};

use crate::detail::{FaceBox, composite, crop_resize, plan_crop, resize_rgb, sort_faces};
use crate::error::{GraphError, Result, lint};
use crate::facedet::FaceDetector;
use crate::graph::{Graph, Node, as_link, sha256_hex};
use crate::registry::Registry;

/// The model family this phase serves.
pub const FAMILY_SDXL: &str = "sdxl";

/// Maximum checkpoints resident at once in one run.
/// Phase A serves one checkpoint per graph; the bound
/// is named so a later phase raises it deliberately.
pub const MAX_RESIDENT_MODELS: usize = 1;

/// The IPAdapterUnifiedLoader preset the Phase A graphs
/// use; the only preset whose artefacts are registered.
pub const PRESET_PLUS: &str = "PLUS (high strength)";

/// The implemented op classes, in registry order.
pub const IMPLEMENTED_CLASSES: [&str; 13] = [
    "CheckpointLoaderSimple",
    "CLIPTextEncode",
    "ControlNetApplyAdvanced",
    "ControlNetLoader",
    "EmptyLatentImage",
    "FaceDetail",
    "IPAdapterAdvanced",
    "IPAdapterUnifiedLoader",
    "KSampler",
    "LoadImage",
    "SaveImage",
    "VAEDecode",
    "VAEEncode",
];

/// Output arity per class (slot indices run 0..arity).
/// SaveImage is a sink and produces no value.
fn output_arity(class_type: &str) -> Option<usize> {
    match class_type {
        "CheckpointLoaderSimple" => Some(3),
        "ControlNetApplyAdvanced" | "IPAdapterUnifiedLoader" => Some(2),
        "ControlNetLoader" => Some(1),
        "LoadImage" => Some(2),
        "CLIPTextEncode" | "EmptyLatentImage" | "FaceDetail" | "IPAdapterAdvanced" | "KSampler"
        | "VAEDecode" | "VAEEncode" => Some(1),
        "SaveImage" => Some(0),
        _ => None,
    }
}

/// A value flowing along a graph link.
#[derive(Clone)]
enum Value2 {
    /// A loaded checkpoint plus its IP-Adapter state.
    Model(ModelValue),
    /// A handle to the checkpoint a CLIP or VAE output
    /// belongs to (the artefact id).
    ModelRef(String),
    /// An IPAdapterUnifiedLoader's IPADAPTER output: the
    /// resolved artefact paths, awaiting a reference
    /// image.
    IpLoader(IpPaths),
    /// A ControlNetLoader output: the resolved ControlNet
    /// artefact id, awaiting an apply node.
    ControlNet(String),
    /// Encoded text (CLIPTextEncode output), plus any
    /// ControlNet state a ControlNetApplyAdvanced node
    /// attached to it.
    Text(TextValue),
    /// A ControlNetApplyAdvanced output pair:
    /// (positive, negative), each carrying the same
    /// ControlNet state.
    TextPair(Rc<TextValue>, Rc<TextValue>),
    /// A latent: a real tensor with its source hash, or
    /// an empty shape.
    Latent(LatentValue),
    /// An image, in memory, with its source path when it
    /// came from a file and the SHA-256 of its bytes.
    Image(ImageValue),
}

/// A model value: the checkpoint artefact id plus any
/// IP-Adapter state the loader/advanced ops attached.
#[derive(Clone)]
struct ModelValue {
    checkpoint_id: String,
    ip_loader: Option<IpPaths>,
    ip_applied: Option<IpApplied>,
}

/// The resolved IP-Adapter artefact paths.
#[derive(Clone)]
struct IpPaths {
    ipadapter: PathBuf,
    clip_vision: PathBuf,
}

/// An encoded text value: the CLIP encoding plus the
/// ControlNet state an apply node attached (None on a
/// plain CLIPTextEncode output).
#[derive(Clone)]
struct TextValue {
    encoded: Rc<EncodedText>,
    control: Option<ControlApplied>,
}

/// An applied ControlNet: the artefact, the conditioning
/// image, and the run parameters from
/// ControlNetApplyAdvanced. The state rides on the
/// CONDITIONING values (ComfyUI's own plumbing shape);
/// the KSampler reads it from its positive input and
/// requires the negative's state to agree.
#[derive(Clone)]
struct ControlApplied {
    controlnet_id: String,
    image: ImageValue,
    strength: f64,
    start: f64,
    end: f64,
    cn_type: CnType,
}

/// An applied IP-Adapter: paths plus the reference image
/// and scale from IPAdapterAdvanced.
#[derive(Clone)]
struct IpApplied {
    paths: IpPaths,
    reference: ImageValue,
    scale: f64,
}

/// A latent value.
#[derive(Clone)]
enum LatentValue {
    /// A real latent tensor; `source_sha256` is the hash
    /// the img2img provenance record names (the source
    /// image's hash for VAEEncode output, the run's noise
    /// hash for KSampler output).
    Real {
        /// The latent tensor.
        tensor: Tensor,
        /// Provenance hash of the latent's source.
        source_sha256: String,
    },
    /// An empty latent shape (EmptyLatentImage output).
    Empty {
        /// Image width in pixels.
        width: u32,
        /// Image height in pixels.
        height: u32,
    },
}

impl LatentValue {
    fn dims(&self) -> (u32, u32) {
        match self {
            Self::Real { tensor, .. } => {
                let d = tensor.dims();
                ((d[3] * 8) as u32, (d[2] * 8) as u32)
            }
            Self::Empty { width, height } => (*width, *height),
        }
    }
}

/// An image value.
#[derive(Clone)]
struct ImageValue {
    path: Option<PathBuf>,
    rgb: Vec<u8>,
    width: u32,
    height: u32,
    sha256: String,
}

/// What one run produced.
#[derive(Debug, Clone, Default)]
pub struct RunReport {
    /// The graph's identity hash.
    pub graph_sha256: String,
    /// Nodes actually executed, in execution order.
    pub executed: Vec<String>,
    /// Files written by SaveImage nodes.
    pub outputs: Vec<PathBuf>,
    /// Per-KSampler facts for the run record: (node id,
    /// noise sha256) in execution order.
    pub sampler_facts: Vec<(String, String)>,
}

/// The executor: a registry, a device, and the model
/// cache for one run.
pub struct Executor<'a> {
    registry: &'a Registry,
    device: Device,
    models: HashMap<String, Rc<SdxlModel>>,
    tokenizer_dir: Option<PathBuf>,
    detector: Option<FaceDetector>,
}

impl<'a> Executor<'a> {
    /// Build an executor over a loaded registry.
    pub fn new(registry: &'a Registry, device: Device) -> Self {
        Self {
            registry,
            device,
            models: HashMap::new(),
            tokenizer_dir: None,
            detector: None,
        }
    }

    /// Lint, then execute a graph, writing SaveImage
    /// outputs under `output_dir`.
    ///
    /// # Errors
    /// Returns `graph lint` for any lint refusal,
    /// `registry` for an unresolvable artefact, and the
    /// generation core's typed errors for a failed run.
    pub fn run(&mut self, graph: &Graph, output_dir: &Path) -> Result<RunReport> {
        lint_graph(graph, self.registry)?;
        let sinks: Vec<&str> = graph
            .ordered_ids()
            .into_iter()
            .filter(|id| graph.node(id).is_some_and(|n| n.class_type == "SaveImage"))
            .collect();
        if sinks.is_empty() {
            return Err(lint("", "graph has no SaveImage sink to pull from"));
        }
        std::fs::create_dir_all(output_dir).map_err(|e| crate::error::io_err("output dir", &e))?;
        let mut ctx = RunCtx {
            graph,
            output_dir: output_dir.to_path_buf(),
            memo: HashMap::new(),
            active: Vec::new(),
            report: RunReport {
                graph_sha256: graph.sha256.clone(),
                ..RunReport::default()
            },
        };
        for sink in sinks {
            self.eval(&mut ctx, sink)?;
        }
        Ok(ctx.report)
    }

    fn tokenizer_dir(&mut self) -> Result<PathBuf> {
        if let Some(dir) = &self.tokenizer_dir {
            return Ok(dir.clone());
        }
        let tokenizers = self.registry.by_role(FAMILY_SDXL, "tokenizer");
        if tokenizers.len() != 2 {
            return Err(GraphError::Registry {
                artefact: String::new(),
                detail: format!(
                    "family {FAMILY_SDXL} must register exactly 2 tokenizers, found {}",
                    tokenizers.len()
                ),
            });
        }
        let dir = tokenizers[0]
            .file_path()
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| GraphError::Registry {
                artefact: tokenizers[0].id.clone(),
                detail: "tokenizer artefact path has no parent dir".into(),
            })?;
        for name in ["tokenizer.json", "tokenizer2.json"] {
            if !dir.join(name).exists() {
                return Err(GraphError::Registry {
                    artefact: String::new(),
                    detail: format!("tokenizer dir {} lacks {name}", dir.display()),
                });
            }
        }
        self.tokenizer_dir = Some(dir.clone());
        Ok(dir)
    }

    fn model(&mut self, checkpoint_id: &str) -> Result<Rc<SdxlModel>> {
        if let Some(model) = self.models.get(checkpoint_id) {
            return Ok(model.clone());
        }
        if self.models.len() >= MAX_RESIDENT_MODELS {
            return Err(lint(
                "",
                format!(
                    "run reaches a second checkpoint ({checkpoint_id}) past the \
                     {MAX_RESIDENT_MODELS}-resident bound"
                ),
            ));
        }
        let artefact = self
            .registry
            .by_id(checkpoint_id)
            .ok_or_else(|| GraphError::Registry {
                artefact: checkpoint_id.to_string(),
                detail: "checkpoint artefact not in the registry".into(),
            })?;
        let tokenizer_dir = self.tokenizer_dir()?;
        let model =
            SdxlModel::load_single_file(&artefact.file_path(), &tokenizer_dir, &self.device, &[])?;
        let model = Rc::new(model);
        self.models.insert(checkpoint_id.to_string(), model.clone());
        Ok(model)
    }

    fn eval(&mut self, ctx: &mut RunCtx<'_>, id: &str) -> Result<Value2> {
        if let Some(value) = ctx.memo.get(id) {
            return Ok(value.clone());
        }
        if ctx.active.iter().any(|a| a == id) {
            return Err(lint(id, "cycle reaches this node again"));
        }
        let node = ctx
            .graph
            .node(id)
            .ok_or_else(|| lint(id, "link names a node that does not exist"))?
            .clone();
        ctx.active.push(id.to_string());
        let value = self.exec_node(ctx, id, &node);
        ctx.active.pop();
        let value = value?;
        ctx.report.executed.push(id.to_string());
        ctx.memo.insert(id.to_string(), value.clone());
        Ok(value)
    }

    fn input_link(
        &mut self,
        ctx: &mut RunCtx<'_>,
        node: &Node,
        id: &str,
        name: &str,
    ) -> Result<Value2> {
        let raw = node
            .inputs
            .get(name)
            .ok_or_else(|| lint(id, format!("missing required input {name:?}")))?;
        let (src, slot) =
            as_link(raw).ok_or_else(|| lint(id, format!("input {name:?} is not a link")))?;
        let value = self.eval(ctx, src)?;
        // The unified loader's slot 1 is its IPADAPTER
        // output, not the CLIP a plain MODEL value's
        // slot 1 means; route it through the loader's
        // own reduction.
        let src_is_loader = ctx
            .graph
            .node(src)
            .is_some_and(|n| n.class_type == "IPAdapterUnifiedLoader");
        if src_is_loader {
            if let Value2::Model(mv) = &value {
                return loader_slot(mv, slot)
                    .ok_or_else(|| lint(id, format!("input {name:?}: loader has no slot {slot}")));
            }
        }
        slot_of(id, name, value, slot)
    }

    fn exec_node(&mut self, ctx: &mut RunCtx<'_>, id: &str, node: &Node) -> Result<Value2> {
        match node.class_type.as_str() {
            "CheckpointLoaderSimple" => self.exec_checkpoint(id, node),
            "CLIPTextEncode" => {
                let clip = self.input_link(ctx, node, id, "clip")?;
                let Value2::ModelRef(checkpoint_id) = clip else {
                    return Err(lint(id, "clip input is not a CLIP value"));
                };
                let text = lit_string(node, id, "text")?;
                let model = self.model(&checkpoint_id)?;
                let encoded = model.encode_text(&text)?;
                Ok(Value2::Text(TextValue {
                    encoded: Rc::new(encoded),
                    control: None,
                }))
            }
            "EmptyLatentImage" => {
                let width = lit_u32(node, id, "width")?;
                let height = lit_u32(node, id, "height")?;
                let batch = lit_u32(node, id, "batch_size")?;
                if batch != 1 {
                    return Err(lint(
                        id,
                        format!("batch_size {batch} refused: Phase A serves batch 1"),
                    ));
                }
                Ok(Value2::Latent(LatentValue::Empty { width, height }))
            }
            "LoadImage" => {
                let name = lit_string(node, id, "image")?;
                self.exec_load_image(&name)
            }
            "VAEEncode" => {
                let pixels = self.input_link(ctx, node, id, "pixels")?;
                let vae = self.input_link(ctx, node, id, "vae")?;
                let Value2::Image(image) = pixels else {
                    return Err(lint(id, "pixels input is not an IMAGE value"));
                };
                let Value2::ModelRef(checkpoint_id) = vae else {
                    return Err(lint(id, "vae input is not a VAE value"));
                };
                let model = self.model(&checkpoint_id)?;
                let tensor = model.encode_image_latent(&image.rgb, image.width, image.height)?;
                Ok(Value2::Latent(LatentValue::Real {
                    tensor,
                    source_sha256: image.sha256.clone(),
                }))
            }
            "KSampler" => self.exec_ksampler(ctx, id, node),
            "FaceDetail" => self.exec_face_detail(ctx, id, node),
            "VAEDecode" => {
                let samples = self.input_link(ctx, node, id, "samples")?;
                let vae = self.input_link(ctx, node, id, "vae")?;
                let Value2::Latent(LatentValue::Real { tensor, .. }) = samples else {
                    return Err(lint(id, "samples input is not a real LATENT value"));
                };
                let Value2::ModelRef(checkpoint_id) = vae else {
                    return Err(lint(id, "vae input is not a VAE value"));
                };
                let model = self.model(&checkpoint_id)?;
                let decoded: DecodedImage = model.decode_latent(&tensor)?;
                Ok(Value2::Image(ImageValue {
                    path: None,
                    sha256: sha256_hex(&decoded.rgb),
                    rgb: decoded.rgb,
                    width: decoded.width,
                    height: decoded.height,
                }))
            }
            "SaveImage" => {
                let images = self.input_link(ctx, node, id, "images")?;
                let Value2::Image(image) = images else {
                    return Err(lint(id, "images input is not an IMAGE value"));
                };
                let prefix = lit_string(node, id, "filename_prefix")?;
                let path = ctx.output_dir.join(format!("{prefix}_00001_.png"));
                write_png(&image, &path)?;
                ctx.report.outputs.push(path);
                Ok(Value2::Image(image))
            }
            "IPAdapterUnifiedLoader" => {
                let model_v = self.input_link(ctx, node, id, "model")?;
                let Value2::Model(mut mv) = model_v else {
                    return Err(lint(id, "model input is not a MODEL value"));
                };
                let preset = lit_string(node, id, "preset")?;
                if preset != PRESET_PLUS {
                    return Err(lint(
                        id,
                        format!(
                            "preset {preset:?} refused: only {PRESET_PLUS:?} has registered artefacts"
                        ),
                    ));
                }
                let paths = self.ip_paths(id)?;
                mv.ip_loader = Some(paths);
                Ok(Value2::Model(mv))
            }
            "IPAdapterAdvanced" => self.exec_ip_advanced(ctx, id, node),
            "ControlNetLoader" => self.exec_controlnet_loader(id, node),
            "ControlNetApplyAdvanced" => self.exec_controlnet_apply(ctx, id, node),
            other => Err(lint(id, format!("class {other:?} is not implemented"))),
        }
    }

    fn ip_paths(&self, node: &str) -> Result<IpPaths> {
        let pick = |role: &str| -> Result<PathBuf> {
            let found = self.registry.by_role(FAMILY_SDXL, role);
            if found.len() != 1 {
                return Err(GraphError::Registry {
                    artefact: String::new(),
                    detail: format!(
                        "family {FAMILY_SDXL} must register exactly 1 {role} artefact, found {}",
                        found.len()
                    ),
                });
            }
            Ok(found[0].file_path())
        };
        let _ = node;
        Ok(IpPaths {
            ipadapter: pick("ipadapter_model")?,
            clip_vision: pick("clip_vision")?,
        })
    }

    fn exec_checkpoint(&mut self, id: &str, node: &Node) -> Result<Value2> {
        let name = lit_string(node, id, "ckpt_name")?;
        let artefact = self
            .registry
            .resolve_name(FAMILY_SDXL, &name)
            .ok_or_else(|| GraphError::Registry {
                artefact: String::new(),
                detail: format!("checkpoint name {name:?} is not registered"),
            })?;
        if artefact.role != "checkpoint" {
            return Err(GraphError::Registry {
                artefact: artefact.id.clone(),
                detail: format!(
                    "name {name:?} resolves to a {} artefact, not a checkpoint",
                    artefact.role
                ),
            });
        }
        // The load itself is lazy (first use), but the
        // node value carries the artefact identity the
        // CLIP/VAE handles point at.
        Ok(Value2::Model(ModelValue {
            checkpoint_id: artefact.id.clone(),
            ip_loader: None,
            ip_applied: None,
        }))
    }

    fn exec_load_image(&mut self, name: &str) -> Result<Value2> {
        let artefact = self
            .registry
            .resolve_name(FAMILY_SDXL, name)
            .ok_or_else(|| GraphError::Registry {
                artefact: String::new(),
                detail: format!("input image {name:?} is not registered"),
            })?;
        if artefact.role != "input-image" {
            return Err(GraphError::Registry {
                artefact: artefact.id.clone(),
                detail: format!(
                    "name {name:?} resolves to a {} artefact, not an input-image",
                    artefact.role
                ),
            });
        }
        let path = artefact.file_path();
        let bytes = std::fs::read(&path).map_err(|e| crate::error::io_err("input image", &e))?;
        let img = image::load_from_memory(&bytes).map_err(|e| GraphError::Parse {
            what: "input image".into(),
            detail: e.to_string(),
        })?;
        let rgb_img = img.to_rgb8();
        let (width, height) = (rgb_img.width(), rgb_img.height());
        Ok(Value2::Image(ImageValue {
            path: Some(path),
            sha256: sha256_hex(&bytes),
            rgb: rgb_img.into_raw(),
            width,
            height,
        }))
    }

    fn exec_ip_advanced(&mut self, ctx: &mut RunCtx<'_>, id: &str, node: &Node) -> Result<Value2> {
        let model_v = self.input_link(ctx, node, id, "model")?;
        let ipadapter_v = self.input_link(ctx, node, id, "ipadapter")?;
        let image_v = self.input_link(ctx, node, id, "image")?;
        let Value2::Model(mut mv) = model_v else {
            return Err(lint(id, "model input is not a MODEL value"));
        };
        // The ipadapter link of record points at the
        // loader node's MODEL output (slot 0), whose value
        // carries the resolved paths; the IPADAPTER slot
        // (slot 1) carries the same paths directly.
        let paths = match ipadapter_v {
            Value2::IpLoader(paths) => paths,
            Value2::Model(carrier) => carrier
                .ip_loader
                .clone()
                .ok_or_else(|| lint(id, "ipadapter input carries no loader state"))?,
            _ => return Err(lint(id, "ipadapter input is not an IPADAPTER value")),
        };
        let Value2::Image(image) = image_v else {
            return Err(lint(id, "image input is not an IMAGE value"));
        };
        let weight = lit_f64(node, id, "weight")?;
        mv.ip_applied = Some(IpApplied {
            paths,
            reference: image,
            scale: weight,
        });
        Ok(Value2::Model(mv))
    }

    fn exec_controlnet_loader(&mut self, id: &str, node: &Node) -> Result<Value2> {
        let name = lit_string(node, id, "control_net_name")?;
        let artefact = self
            .registry
            .resolve_name(FAMILY_SDXL, &name)
            .ok_or_else(|| GraphError::Registry {
                artefact: String::new(),
                detail: format!("controlnet name {name:?} is not registered"),
            })?;
        if artefact.role != "controlnet" {
            return Err(GraphError::Registry {
                artefact: artefact.id.clone(),
                detail: format!(
                    "name {name:?} resolves to a {} artefact, not a controlnet",
                    artefact.role
                ),
            });
        }
        // The load itself is lazy (at the KSampler, beside
        // the checkpoint), as with CheckpointLoaderSimple.
        Ok(Value2::ControlNet(artefact.id.clone()))
    }

    fn exec_controlnet_apply(
        &mut self,
        ctx: &mut RunCtx<'_>,
        id: &str,
        node: &Node,
    ) -> Result<Value2> {
        let positive = self.input_link(ctx, node, id, "positive")?;
        let negative = self.input_link(ctx, node, id, "negative")?;
        let control_net = self.input_link(ctx, node, id, "control_net")?;
        let image_v = self.input_link(ctx, node, id, "image")?;
        let (Value2::Text(pos), Value2::Text(neg)) = (positive, negative) else {
            return Err(lint(
                id,
                "positive/negative inputs are not CONDITIONING values",
            ));
        };
        let Value2::ControlNet(controlnet_id) = control_net else {
            return Err(lint(id, "control_net input is not a CONTROL_NET value"));
        };
        let Value2::Image(image) = image_v else {
            return Err(lint(id, "image input is not an IMAGE value"));
        };
        let params = parse_control_params(node, id)?;
        let applied = ControlApplied {
            controlnet_id,
            image,
            strength: params.strength,
            start: params.start,
            end: params.end,
            cn_type: params.cn_type,
        };
        let with_state = |text: TextValue| -> Rc<TextValue> {
            Rc::new(TextValue {
                encoded: text.encoded,
                control: Some(applied.clone()),
            })
        };
        Ok(Value2::TextPair(with_state(pos), with_state(neg)))
    }

    fn exec_ksampler(&mut self, ctx: &mut RunCtx<'_>, id: &str, node: &Node) -> Result<Value2> {
        let model_v = self.input_link(ctx, node, id, "model")?;
        let positive = self.input_link(ctx, node, id, "positive")?;
        let negative = self.input_link(ctx, node, id, "negative")?;
        let latent_v = self.input_link(ctx, node, id, "latent_image")?;
        let Value2::Model(mv) = model_v else {
            return Err(lint(id, "model input is not a MODEL value"));
        };
        let (Value2::Text(pos), Value2::Text(neg)) = (positive, negative) else {
            return Err(lint(
                id,
                "positive/negative inputs are not CONDITIONING values",
            ));
        };
        let Value2::Latent(latent) = latent_v else {
            return Err(lint(id, "latent_image input is not a LATENT value"));
        };
        let (width, height) = latent.dims();
        // Guidance inputs are optional literals: absent
        // cfg_rescale is the identity 0; APG is present iff
        // any apg_* literal is given, its missing fields
        // taking the oracle node's defaults.
        let cfg_rescale = opt_lit_f64(node, id, "cfg_rescale")?.unwrap_or(0.0);
        let apg = if node.inputs.contains_key("apg_eta")
            || node.inputs.contains_key("apg_norm_threshold")
            || node.inputs.contains_key("apg_momentum")
        {
            let defaults = torogao_gen::ApgParams::default();
            Some(torogao_gen::ApgParams {
                eta: opt_lit_f64(node, id, "apg_eta")?.unwrap_or(defaults.eta),
                norm_threshold: opt_lit_f64(node, id, "apg_norm_threshold")?
                    .unwrap_or(defaults.norm_threshold),
                momentum: opt_lit_f64(node, id, "apg_momentum")?.unwrap_or(defaults.momentum),
            })
        } else {
            None
        };
        let params = GenParams {
            prompt: String::new(),
            negative: String::new(),
            seed: lit_u64(node, id, "seed")?,
            steps: lit_u32(node, id, "steps")? as usize,
            sampler: SamplerKind::parse(&lit_string(node, id, "sampler_name")?)
                .map_err(gen_to_lint(id))?,
            scheduler: SchedulerKind::parse(&lit_string(node, id, "scheduler")?)
                .map_err(gen_to_lint(id))?,
            cfg: lit_f64(node, id, "cfg")? as f32,
            cfg_rescale: cfg_rescale as f32,
            apg,
            width,
            height,
        };
        let model = self.model(&mv.checkpoint_id)?;
        // Conditioning assembly: the IP half rides on the
        // MODEL value, the ControlNet half on the
        // CONDITIONING values. A scale of exactly 0.0 on
        // either half builds no assets for that half —
        // zero means off, stated here so a zeroed
        // conditioning node reproduces the unconditioned
        // run byte for byte instead of sampling through
        // the conditioned path at zero weight.
        let mut spec = ConditioningSpec::default();
        if let Some(applied) = &mv.ip_applied {
            if applied.scale != 0.0 {
                let reference_path = match &applied.reference.path {
                    Some(path) => path.clone(),
                    None => {
                        let tmp = ctx.output_dir.join(format!("ip-reference-{id}.png"));
                        write_png(&applied.reference, &tmp)?;
                        tmp
                    }
                };
                spec.ip = Some(build_ip_spec(applied, reference_path));
            }
        }
        match (&pos.control, &neg.control) {
            (None, None) => {}
            (Some(control), Some(neg_control)) if control_states_agree(control, neg_control) => {
                if control.strength != 0.0 {
                    let artefact = self.registry.by_id(&control.controlnet_id).ok_or_else(|| {
                        GraphError::Registry {
                            artefact: control.controlnet_id.clone(),
                            detail: "controlnet artefact not in the registry".into(),
                        }
                    })?;
                    let pose_path = match &control.image.path {
                        Some(path) => path.clone(),
                        None => {
                            let tmp = ctx.output_dir.join(format!("control-pose-{id}.png"));
                            write_png(&control.image, &tmp)?;
                            tmp
                        }
                    };
                    spec.control = Some(build_control_spec(control, artefact.file_path(), pose_path));
                }
            }
            _ => {
                return Err(lint(
                    id,
                    "positive/negative control state disagree; one \
                     ControlNetApplyAdvanced must feed both",
                ));
            }
        }
        let assets = if spec.control.is_some() || spec.ip.is_some() {
            Some(ConditioningAssets::load(&spec, width, height, &self.device)?)
        } else {
            None
        };
        let denoise = lit_f64(node, id, "denoise")?;
        let init = match &latent {
            LatentValue::Real {
                tensor,
                source_sha256,
            } => Some(InitLatent::new(
                tensor.clone(),
                denoise as f32,
                source_sha256.clone(),
            )),
            LatentValue::Empty { .. } => None,
        };
        let sampled = model.sample_latent(&params, &pos.encoded, &neg.encoded, assets, init)?;
        ctx.report
            .sampler_facts
            .push((id.to_string(), sampled.noise_sha256.clone()));
        Ok(Value2::Latent(LatentValue::Real {
            tensor: sampled.latent,
            source_sha256: sampled.noise_sha256,
        }))
    }

    /// Build the conditioning assets for a model value's
    /// applied IP-Adapter state, if any, sized to one
    /// run's dimensions. Shared by KSampler and
    /// FaceDetail: the conditioning loader takes the
    /// reference by path, so an in-memory reference is
    /// first written under the output dir.
    fn ip_assets(
        &mut self,
        ctx: &mut RunCtx<'_>,
        id: &str,
        mv: &ModelValue,
        width: u32,
        height: u32,
    ) -> Result<Option<ConditioningAssets>> {
        let Some(applied) = &mv.ip_applied else {
            return Ok(None);
        };
        let reference_path = match &applied.reference.path {
            Some(path) => path.clone(),
            None => {
                let tmp = ctx.output_dir.join(format!("ip-reference-{id}.png"));
                write_png(&applied.reference, &tmp)?;
                tmp
            }
        };
        let spec = ConditioningSpec {
            control: None,
            ip: Some(IpSpec {
                ipadapter_path: applied.paths.ipadapter.clone(),
                clip_vision_path: applied.paths.clip_vision.clone(),
                reference_path,
                scale: applied.scale,
            }),
        };
        let assets = ConditioningAssets::load(&spec, width, height, &self.device)?;
        Ok(Some(assets))
    }

    /// The run's face detector, loaded lazily from the
    /// registry's one family-sdxl `face_detector`
    /// artefact and cached for the executor's lifetime.
    fn detector(&mut self) -> Result<&FaceDetector> {
        if self.detector.is_none() {
            let found = self.registry.by_role(FAMILY_SDXL, "face_detector");
            if found.len() != 1 {
                return Err(GraphError::Registry {
                    artefact: String::new(),
                    detail: format!(
                        "family {FAMILY_SDXL} must register exactly 1 face_detector \
                         artefact, found {}",
                        found.len()
                    ),
                });
            }
            self.detector = Some(FaceDetector::load(&found[0].file_path())?);
        }
        Ok(self.detector.as_ref().expect("detector loaded above"))
    }

    /// The FaceDetail pass: detect faces in the input
    /// image, re-diffuse a crop around each through the
    /// checkpoint's img2img path at the node's denoise,
    /// and composite the results back with a feathered
    /// edge, in the deterministic face order of
    /// [`sort_faces`] with per-face seed `seed + index`.
    /// No detected face (or no plannable crop) returns
    /// the input image value untouched, so a faceless
    /// input is a byte-identical passthrough.
    fn exec_face_detail(&mut self, ctx: &mut RunCtx<'_>, id: &str, node: &Node) -> Result<Value2> {
        // Literals validate before any link is pulled:
        // an out-of-bound value refuses the node before
        // a detector runs or a checkpoint loads.
        let seed = opt_u64(node, id, "seed", 0)?;
        let denoise = opt_f64(node, id, "denoise", 0.45)?;
        if !(denoise > 0.0 && denoise <= 1.0) {
            return Err(lint(
                id,
                format!("denoise {denoise} refused: must be in (0, 1]"),
            ));
        }
        let steps = opt_u64(node, id, "steps", 20)?;
        if !(1..=150).contains(&steps) {
            return Err(lint(
                id,
                format!("steps {steps} refused: must be in 1..=150"),
            ));
        }
        let cfg = opt_f64(node, id, "cfg", 7.0)?;
        if !(0.0..=30.0).contains(&cfg) {
            return Err(lint(id, format!("cfg {cfg} refused: must be in [0, 30]")));
        }
        let sampler = SamplerKind::parse(&opt_string(node, id, "sampler_name", "dpmpp_2m")?)
            .map_err(gen_to_lint(id))?;
        let scheduler = SchedulerKind::parse(&opt_string(node, id, "scheduler", "karras")?)
            .map_err(gen_to_lint(id))?;
        let threshold = opt_f64(node, id, "detector_threshold", 0.5)?;
        if !(0.0..=1.0).contains(&threshold) {
            return Err(lint(
                id,
                format!("detector_threshold {threshold} refused: must be in [0, 1]"),
            ));
        }
        let margin = opt_f64(node, id, "crop_margin", 0.30)?;
        if !(0.0..=1.0).contains(&margin) {
            return Err(lint(
                id,
                format!("crop_margin {margin} refused: must be in [0, 1]"),
            ));
        }
        let target = opt_u64(node, id, "crop_target", 1024)?;
        if !(64..=4096).contains(&target) {
            return Err(lint(
                id,
                format!("crop_target {target} refused: must be in 64..=4096"),
            ));
        }
        let feather = opt_u64(node, id, "feather_px", 16)?;
        if feather > 256 {
            return Err(lint(
                id,
                format!("feather_px {feather} refused: must be in 0..=256"),
            ));
        }
        let max_faces = opt_u64(node, id, "max_faces", 8)?;
        if !(1..=64).contains(&max_faces) {
            return Err(lint(
                id,
                format!("max_faces {max_faces} refused: must be in 1..=64"),
            ));
        }

        let image_v = self.input_link(ctx, node, id, "image")?;
        let Value2::Image(image) = image_v else {
            return Err(lint(id, "image input is not an IMAGE value"));
        };
        let model_v = self.input_link(ctx, node, id, "model")?;
        let Value2::Model(mv) = model_v else {
            return Err(lint(id, "model input is not a MODEL value"));
        };
        let positive = self.input_link(ctx, node, id, "positive")?;
        let negative = self.input_link(ctx, node, id, "negative")?;
        let (Value2::Text(pos), Value2::Text(neg)) = (positive, negative) else {
            return Err(lint(
                id,
                "positive/negative inputs are not CONDITIONING values",
            ));
        };

        let mut faces: Vec<FaceBox> = {
            let detector = self.detector()?;
            detector
                .detect(&image.rgb, image.width, image.height)?
                .into_iter()
                .filter(|f| f64::from(f.score) >= threshold)
                .collect()
        };
        sort_faces(&mut faces);
        faces.truncate(max_faces as usize);
        if faces.is_empty() {
            return Ok(Value2::Image(image));
        }

        let model = self.model(&mv.checkpoint_id)?;
        let mut out_rgb = image.rgb.clone();
        for (index, face) in faces.iter().enumerate() {
            // Each face index is bounded by max_faces
            // (<= 64), so the seed offset cannot wrap
            // past the node's seed in practice; the
            // wrapping add keeps even that case defined.
            let Some(plan) = plan_crop(
                face,
                image.width,
                image.height,
                margin as f32,
                target as u32,
            ) else {
                continue;
            };
            let crop =
                crop_resize(&image.rgb, image.width, image.height, &plan).ok_or_else(|| {
                    GraphError::Io {
                        what: "face crop".into(),
                        detail: "buffer size mismatch".into(),
                    }
                })?;
            let init_latent = model.encode_image_latent(&crop, plan.run_width, plan.run_height)?;
            let init = InitLatent::new(init_latent, denoise as f32, sha256_hex(&crop));
            let params = GenParams {
                prompt: String::new(),
                negative: String::new(),
                seed: seed.wrapping_add(index as u64),
                steps: steps as usize,
                sampler,
                scheduler,
                cfg: cfg as f32,
                // Guidance extensions stay at their
                // identities: cfg_rescale 0 is plain CFG
                // byte for byte, and APG's identity is
                // its absence (the GenParams contract);
                // the op's literals of record carry
                // neither.
                cfg_rescale: 0.0,
                apg: None,
                width: plan.run_width,
                height: plan.run_height,
            };
            let assets = self.ip_assets(ctx, id, &mv, plan.run_width, plan.run_height)?;
            let sampled =
                model.sample_latent(&params, &pos.encoded, &neg.encoded, assets, Some(init))?;
            ctx.report
                .sampler_facts
                .push((format!("{id}/face{index}"), sampled.noise_sha256.clone()));
            let decoded = model.decode_latent(&sampled.latent)?;
            let patch = resize_rgb(
                &decoded.rgb,
                decoded.width,
                decoded.height,
                plan.width,
                plan.height,
            )
            .ok_or_else(|| GraphError::Io {
                what: "face patch".into(),
                detail: "buffer size mismatch".into(),
            })?;
            composite(
                &mut out_rgb,
                image.width,
                image.height,
                &patch,
                &plan,
                feather as u32,
            );
        }
        Ok(Value2::Image(ImageValue {
            path: None,
            sha256: sha256_hex(&out_rgb),
            rgb: out_rgb,
            width: image.width,
            height: image.height,
        }))
    }
}

/// Per-run mutable state.
struct RunCtx<'g> {
    graph: &'g Graph,
    output_dir: PathBuf,
    memo: HashMap<String, Value2>,
    active: Vec<String>,
    report: RunReport,
}

/// Reduce a linked value to the value at `slot` of its
/// producer's outputs.
fn slot_of(node: &str, input: &str, value: Value2, slot: usize) -> Result<Value2> {
    match &value {
        Value2::TextPair(pos, neg) => match slot {
            0 => Ok(Value2::Text(TextValue {
                encoded: pos.encoded.clone(),
                control: pos.control.clone(),
            })),
            1 => Ok(Value2::Text(TextValue {
                encoded: neg.encoded.clone(),
                control: neg.control.clone(),
            })),
            _ => Err(lint(
                node,
                format!("input {input:?}: CONDITIONING pair has no slot {slot}"),
            )),
        },
        Value2::Model(mv) => match slot {
            0 => Ok(value.clone()),
            1 => Ok(Value2::ModelRef(mv.checkpoint_id.clone())),
            2 => Ok(Value2::ModelRef(mv.checkpoint_id.clone())),
            _ => Err(lint(
                node,
                format!("input {input:?}: MODEL has no slot {slot}"),
            )),
        },
        Value2::IpLoader(_) => Ok(value.clone()),
        _ => {
            if slot == 0 {
                Ok(value)
            } else {
                Err(lint(
                    node,
                    format!("input {input:?}: value has no slot {slot}"),
                ))
            }
        }
    }
}

/// IPAdapterUnifiedLoader is special: its slot 1 is the
/// IPADAPTER output, which the Model slot reduction
/// above cannot see (slot 1 of a MODEL value is CLIP).
/// The loader node's own evaluation is therefore split:
/// `eval` routes slot requests from the loader through
/// this helper instead. Kept beside `slot_of` so the two
/// reductions are read together.
fn loader_slot(mv: &ModelValue, slot: usize) -> Option<Value2> {
    match slot {
        0 => Some(Value2::Model(mv.clone())),
        1 => mv.ip_loader.clone().map(Value2::IpLoader),
        _ => None,
    }
}

/// Write an image value as a PNG file.
///
/// # Errors
/// Returns `graph io` on encode or write failure.
fn write_png(image: &ImageValue, path: &Path) -> Result<()> {
    let buf = image::RgbImage::from_raw(image.width, image.height, image.rgb.clone()).ok_or_else(
        || GraphError::Io {
            what: "output image".into(),
            detail: "buffer size mismatch".into(),
        },
    )?;
    buf.save(path).map_err(|e| GraphError::Io {
        what: "output image".into(),
        detail: e.to_string(),
    })
}

/// Read a required string literal input.
fn lit_string(node: &Node, id: &str, name: &str) -> Result<String> {
    node.inputs
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| lint(id, format!("input {name:?} must be a string literal")))
}

/// Read a required unsigned-integer literal input.
fn lit_u64(node: &Node, id: &str, name: &str) -> Result<u64> {
    node.inputs
        .get(name)
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            lint(
                id,
                format!("input {name:?} must be an unsigned integer literal"),
            )
        })
}

/// Read a required unsigned-integer literal input as u32.
fn lit_u32(node: &Node, id: &str, name: &str) -> Result<u32> {
    let v = lit_u64(node, id, name)?;
    u32::try_from(v).map_err(|_| lint(id, format!("input {name:?} overflows u32")))
}

/// Read a required float literal input (integers count).
fn lit_f64(node: &Node, id: &str, name: &str) -> Result<f64> {
    node.inputs
        .get(name)
        .and_then(Value::as_f64)
        .ok_or_else(|| lint(id, format!("input {name:?} must be a numeric literal")))
}

/// Read an optional float literal input: absent is None;
/// present but non-numeric is a lint error.
fn opt_lit_f64(node: &Node, id: &str, name: &str) -> Result<Option<f64>> {
    match node.inputs.get(name) {
        None => Ok(None),
        Some(value) => value
            .as_f64()
            .map(Some)
            .ok_or_else(|| lint(id, format!("input {name:?} must be a numeric literal"))),
    }
}

/// Read an optional unsigned-integer literal input,
/// falling back to `default` when the graph omits it.
/// A present value of the wrong type refuses, exactly
/// like the required readers above. Used by FaceDetail,
/// whose literals all carry defaults of record.
fn opt_u64(node: &Node, id: &str, name: &str, default: u64) -> Result<u64> {
    match node.inputs.get(name) {
        None => Ok(default),
        Some(v) => v.as_u64().ok_or_else(|| {
            lint(
                id,
                format!("input {name:?} must be an unsigned integer literal"),
            )
        }),
    }
}

/// Read an optional float literal input (integers
/// count), with the same contract as [`opt_u64`].
fn opt_f64(node: &Node, id: &str, name: &str, default: f64) -> Result<f64> {
    match node.inputs.get(name) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .ok_or_else(|| lint(id, format!("input {name:?} must be a numeric literal"))),
    }
}

/// Read an optional string literal input, with the
/// same contract as [`opt_u64`].
fn opt_string(node: &Node, id: &str, name: &str, default: &str) -> Result<String> {
    match node.inputs.get(name) {
        None => Ok(default.to_string()),
        Some(v) => v
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| lint(id, format!("input {name:?} must be a string literal"))),
    }
}

fn gen_to_lint(id: &str) -> impl Fn(torogao_gen::GenError) -> GraphError + '_ {
    move |e| lint(id, format!("{e}"))
}

/// The whole-graph lint: every node's class is
/// implemented, every link target exists, every slot is
/// in range for its producer's class, LoadImage's MASK
/// slot is never consumed, and every name a loader
/// resolves is registered. Runs before any execution.
pub fn lint_graph(graph: &Graph, registry: &Registry) -> Result<()> {
    for id in graph.ordered_ids() {
        let node = graph.node(id).expect("ordered id exists");
        output_arity(&node.class_type).ok_or_else(|| {
            lint(
                id,
                format!("class {:?} is not implemented", node.class_type),
            )
        })?;
        for (input_name, input_value) in &node.inputs {
            if let Some((src, slot)) = as_link(input_value) {
                let src_node = graph.node(src).ok_or_else(|| {
                    lint(
                        id,
                        format!("input {input_name:?} links to missing node {src}"),
                    )
                })?;
                let src_arity = output_arity(&src_node.class_type).ok_or_else(|| {
                    lint(
                        id,
                        format!(
                            "input {input_name:?} links from unimplemented class {:?}",
                            src_node.class_type
                        ),
                    )
                })?;
                if slot >= src_arity {
                    return Err(lint(
                        id,
                        format!(
                            "input {input_name:?} takes slot {slot} of node {src} \
                             ({}), which has {src_arity} outputs",
                            src_node.class_type
                        ),
                    ));
                }
                if src_node.class_type == "LoadImage" && slot == 1 {
                    return Err(lint(
                        id,
                        format!(
                            "input {input_name:?} consumes LoadImage's MASK output, \
                             which is not implemented"
                        ),
                    ));
                }
                if src_node.class_type == "IPAdapterUnifiedLoader" && slot > 1 {
                    return Err(lint(
                        id,
                        format!("input {input_name:?} takes unimplemented loader slot {slot}"),
                    ));
                }
            }
        }
        // Name resolution is lint-time: a graph naming an
        // unregistered checkpoint or input image refuses
        // before any weight loads.
        match node.class_type.as_str() {
            "CheckpointLoaderSimple" => {
                let name = lit_string(node, id, "ckpt_name")?;
                if registry.resolve_name(FAMILY_SDXL, &name).is_none() {
                    return Err(lint(
                        id,
                        format!("checkpoint name {name:?} is not registered"),
                    ));
                }
            }
            "LoadImage" => {
                let name = lit_string(node, id, "image")?;
                if registry.resolve_name(FAMILY_SDXL, &name).is_none() {
                    return Err(lint(id, format!("input image {name:?} is not registered")));
                }
            }
            "ControlNetLoader" => {
                let name = lit_string(node, id, "control_net_name")?;
                if registry.resolve_name(FAMILY_SDXL, &name).is_none() {
                    return Err(lint(
                        id,
                        format!("controlnet name {name:?} is not registered"),
                    ));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The validated ControlNet run parameters a
/// ControlNetApplyAdvanced node carries.
struct ControlParams {
    strength: f64,
    start: f64,
    end: f64,
    cn_type: CnType,
}

/// Read and validate a ControlNetApplyAdvanced node's
/// literals: strength / start_percent / end_percent are
/// required numeric literals; cn_type is an optional
/// string literal defaulting to "openpose" (the Stage 2
/// type of record). The window and strength are checked
/// by the core's own validation rule, restated here as a
/// lint refusal so a malformed graph refuses before any
/// weight loads.
///
/// # Errors
/// Returns `graph lint` on a missing or mistyped literal,
/// an out-of-range window, or an unknown type name.
fn parse_control_params(node: &Node, id: &str) -> Result<ControlParams> {
    let strength = lit_f64(node, id, "strength")?;
    let start = lit_f64(node, id, "start_percent")?;
    let end = lit_f64(node, id, "end_percent")?;
    torogao_gen::conditioning::check_control_window(strength, start, end)
        .map_err(gen_to_lint(id))?;
    let cn_type = match node.inputs.get("cn_type") {
        Some(value) => {
            let name = value
                .as_str()
                .ok_or_else(|| lint(id, "input \"cn_type\" must be a string literal"))?;
            CnType::parse(name).map_err(gen_to_lint(id))?
        }
        None => CnType::OpenPose,
    };
    Ok(ControlParams {
        strength,
        start,
        end,
        cn_type,
    })
}

/// Assemble the core's IP request from an applied
/// IP-Adapter state and the resolved reference path.
fn build_ip_spec(applied: &IpApplied, reference_path: PathBuf) -> IpSpec {
    IpSpec {
        ipadapter_path: applied.paths.ipadapter.clone(),
        clip_vision_path: applied.paths.clip_vision.clone(),
        reference_path,
        scale: applied.scale,
    }
}

/// Assemble the core's ControlNet request from an
/// applied control state and the resolved paths.
fn build_control_spec(
    applied: &ControlApplied,
    controlnet_path: PathBuf,
    pose_path: PathBuf,
) -> ControlSpec {
    ControlSpec {
        controlnet_path,
        pose_path,
        strength: applied.strength,
        cn_type: applied.cn_type,
        start: applied.start,
        end: applied.end,
    }
}

/// Whether two applied control states are the same
/// application. The KSampler requires the positive and
/// negative states to agree — they come from one apply
/// node, so any disagreement is a hand-wired graph the
/// executor refuses rather than interprets. Images
/// compare by content hash, not by path.
fn control_states_agree(a: &ControlApplied, b: &ControlApplied) -> bool {
    a.controlnet_id == b.controlnet_id
        && a.strength == b.strength
        && a.start == b.start
        && a.end == b.end
        && a.cn_type == b.cn_type
        && a.image.sha256 == b.image.sha256
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply_node(inputs: serde_json::Value) -> Node {
        let serde_json::Value::Object(map) = inputs else {
            panic!("inputs must be a JSON object");
        };
        Node {
            class_type: "ControlNetApplyAdvanced".to_string(),
            inputs: map,
        }
    }

    fn image(sha256: &str) -> ImageValue {
        ImageValue {
            path: None,
            rgb: vec![0; 3],
            width: 1,
            height: 1,
            sha256: sha256.to_string(),
        }
    }

    fn applied(strength: f64, sha256: &str) -> ControlApplied {
        ControlApplied {
            controlnet_id: "controlnet-union-sdxl-promax".to_string(),
            image: image(sha256),
            strength,
            start: 0.0,
            end: 1.0,
            cn_type: CnType::OpenPose,
        }
    }

    #[test]
    fn control_params_parse_with_openpose_default() {
        // Validation: the graph-of-record literal set,
        // no cn_type — the documented default applies.
        let node = apply_node(serde_json::json!({
            "strength": 1.0, "start_percent": 0.0, "end_percent": 1.0
        }));
        let params = parse_control_params(&node, "7").expect("params parse");
        assert_eq!(params.strength, 1.0);
        assert_eq!(params.start, 0.0);
        assert_eq!(params.end, 1.0);
        assert_eq!(params.cn_type, CnType::OpenPose);
    }

    #[test]
    fn control_params_parse_named_type() {
        // Validation: an explicit union type parses.
        let node = apply_node(serde_json::json!({
            "strength": 0.5, "start_percent": 0.25, "end_percent": 0.75,
            "cn_type": "depth"
        }));
        let params = parse_control_params(&node, "7").expect("params parse");
        assert_eq!(params.cn_type, CnType::Depth);
        assert_eq!(params.start, 0.25);
    }

    #[test]
    fn control_params_refuse_bad_window_and_type() {
        // Adversarial (planted controls): an inverted
        // window, an out-of-range percent, a negative
        // strength, and a typo'd type name each refuse —
        // a parser that accepted any of these would
        // condition steps the graph never asked for.
        for inputs in [
            serde_json::json!({"strength": 1.0, "start_percent": 0.75, "end_percent": 0.25}),
            serde_json::json!({"strength": 1.0, "start_percent": 0.0, "end_percent": 1.5}),
            serde_json::json!({"strength": -1.0, "start_percent": 0.0, "end_percent": 1.0}),
            serde_json::json!({"strength": 1.0, "start_percent": 0.0, "end_percent": 1.0, "cn_type": "openpos"}),
        ] {
            let node = apply_node(inputs);
            assert!(
                parse_control_params(&node, "7").is_err(),
                "must refuse: {}",
                node.inputs.len()
            );
        }
    }

    #[test]
    fn control_states_agree_only_when_identical() {
        // Validation + adversarial: identical states
        // agree; a strength change or a different pose
        // image (by content hash) breaks agreement.
        let a = applied(1.0, "aa");
        assert!(control_states_agree(&a, &applied(1.0, "aa")));
        assert!(!control_states_agree(&a, &applied(0.5, "aa")));
        assert!(!control_states_agree(&a, &applied(1.0, "bb")));
    }

    #[test]
    fn spec_builders_propagate_every_parameter() {
        // Validation: no parameter is dropped or
        // defaulted on the way into the core's specs —
        // the decoupled-attention scale and the
        // ControlNet strength/window/type all arrive.
        let ip = build_ip_spec(
            &IpApplied {
                paths: IpPaths {
                    ipadapter: PathBuf::from("/w/ip.safetensors"),
                    clip_vision: PathBuf::from("/w/vision.safetensors"),
                },
                reference: image("cc"),
                scale: 0.75,
            },
            PathBuf::from("/tmp/ref.png"),
        );
        assert_eq!(ip.scale, 0.75);
        assert_eq!(ip.reference_path, PathBuf::from("/tmp/ref.png"));
        assert_eq!(ip.ipadapter_path, PathBuf::from("/w/ip.safetensors"));
        let control = build_control_spec(
            &applied(0.6, "dd"),
            PathBuf::from("/w/cn.safetensors"),
            PathBuf::from("/tmp/pose.png"),
        );
        assert_eq!(control.strength, 0.6);
        assert_eq!(control.start, 0.0);
        assert_eq!(control.end, 1.0);
        assert_eq!(control.cn_type, CnType::OpenPose);
        assert_eq!(control.pose_path, PathBuf::from("/tmp/pose.png"));
    }
}
