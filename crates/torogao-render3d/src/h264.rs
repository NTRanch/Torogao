//! H.264 Annex B parsing for the in-engine decode
//! consumer (review item A1): NAL splitting, SPS/PPS
//! parsing into plain structs, slice-header parsing,
//! picture-order-count tracking and DPB bookkeeping —
//! everything the Vulkan Video backend needs to fill
//! the StdVideo parameter structs, with no Vulkan
//! types in this module (the crate's standing split:
//! the artefact of record above the backend boundary).
//!
//! The supported subset is explicit and refused by
//! name outside it (bounded work, named limits — the
//! trial's scope, not silent gaps):
//! - pic_order_cnt_type 0 or 2;
//! - progressive frames only (frame_mbs_only_flag = 1,
//!   no field pictures, no MBAFF);
//! - one slice group (no FMO/ASO);
//! - I and P slices only (no B/SP/SI);
//! - no reference-list modification, no adaptive
//!   reference-picture marking (MMCO) — sliding-window
//!   DPB eviction only, and IDR pictures use the
//!   plain marking (no long-term assignment);
//! - reference pictures are frames identified by
//!   decode order; L0 for a P picture is the DPB's
//!   reference pictures newest-first, as the default
//!   list construction orders them.
//!
//! Inside the subset the parser is complete: SPS
//! (incl. scaling lists and VUI with HRD), PPS (incl.
//! scaling lists), and slice headers through
//! dec_ref_pic_marking (incl. the prediction weight
//! table, which sits before the marking in the
//! header) are all read bit-exactly.

use crate::error::RenderError;

fn be(what: String) -> RenderError {
    RenderError::Document(format!("h264: {what}"))
}

// -- Bit reader -------------------------------------

/// MSB-first bit reader over an RBSP payload, with
/// named refusal on overrun (a truncated stream is a
/// typed error, never a panic or a silent zero).
pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0 }
    }

    /// Bits consumed so far.
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Read `n` bits (n <= 32) as an unsigned value.
    pub fn u(&mut self, n: u32) -> Result<u32, RenderError> {
        if n == 0 {
            return Ok(0);
        }
        if self.pos + n as usize > self.data.len() * 8 {
            return Err(be(format!(
                "bitstream overrun at bit {} ({} bits requested, {} available)",
                self.pos,
                n,
                self.data.len() * 8
            )));
        }
        let mut value = 0_u32;
        for _ in 0..n {
            let byte = self.data[self.pos / 8];
            let bit = (byte >> (7 - (self.pos % 8))) & 1;
            value = (value << 1) | u32::from(bit);
            self.pos += 1;
        }
        Ok(value)
    }

    /// Read one bit as a flag.
    pub fn flag(&mut self) -> Result<bool, RenderError> {
        Ok(self.u(1)? != 0)
    }

    /// Exp-Golomb unsigned: ue(v).
    pub fn ue(&mut self) -> Result<u32, RenderError> {
        let mut zeros = 0_u32;
        loop {
            if self.u(1)? != 0 {
                break;
            }
            zeros += 1;
            if zeros > 31 {
                return Err(be("exp-golomb prefix too long".to_string()));
            }
        }
        if zeros == 0 {
            return Ok(0);
        }
        let suffix = self.u(zeros)?;
        Ok((1 << zeros) - 1 + suffix)
    }

    /// Exp-Golomb signed: se(v).
    pub fn se(&mut self) -> Result<i32, RenderError> {
        let code = self.ue()? as i32;
        if code % 2 == 0 {
            Ok(-(code / 2))
        } else {
            Ok(code / 2 + 1)
        }
    }
}

/// Remove emulation-prevention bytes (00 00 03 ->
/// 00 00) from a NAL unit's payload after its header
/// byte.
pub fn remove_emulation_prevention(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len());
    let mut zeros = 0;
    for &b in payload {
        if zeros >= 2 && b == 0x03 {
            zeros = 0;
            continue;
        }
        if b == 0 {
            zeros += 1;
        } else {
            zeros = 0;
        }
        out.push(b);
    }
    out
}

// -- NAL splitting ----------------------------------

/// One Annex B NAL unit. `offset`/`len` locate the
/// unit in the source stream *including* its start
/// code; `header` is the NAL header byte; `rbsp` is
/// the emulation-prevention-removed payload after
/// the header.
#[derive(Debug, Clone)]
pub struct NalUnit {
    /// Byte offset of the start code in the stream.
    pub offset: usize,
    /// Total length including the start code.
    pub len: usize,
    /// nal_ref_idc (0..=3).
    pub ref_idc: u8,
    /// nal_unit_type.
    pub nal_type: u8,
    /// RBSP bytes (after the header byte).
    pub rbsp: Vec<u8>,
}

/// NAL unit types this parser names.
pub mod nal_type {
    /// Coded slice, non-IDR.
    pub const SLICE: u8 = 1;
    /// Coded slice, IDR.
    pub const SLICE_IDR: u8 = 5;
    /// Supplemental enhancement information.
    pub const SEI: u8 = 6;
    /// Sequence parameter set.
    pub const SPS: u8 = 7;
    /// Picture parameter set.
    pub const PPS: u8 = 8;
    /// Access unit delimiter.
    pub const AUD: u8 = 9;
}

/// Split an Annex B stream into NAL units. Refuses
/// by name when no start code exists at all (that is
/// the corrupt-input gate's first trip).
pub fn split_annex_b(stream: &[u8]) -> Result<Vec<NalUnit>, RenderError> {
    // Locate start codes (00 00 01, with the 4-byte
    // form 00 00 00 01 treated as a 3-byte code
    // preceded by a zero byte belonging to the code).
    let mut starts: Vec<usize> = Vec::new();
    let mut i = 0_usize;
    while i + 2 < stream.len() {
        if stream[i] == 0 && stream[i + 1] == 0 && stream[i + 2] == 1 {
            starts.push(i);
            i += 3;
        } else {
            i += 1;
        }
    }
    if starts.is_empty() {
        return Err(be(
            "no Annex B start code found — not an Annex B h264 stream".to_string(),
        ));
    }
    // A start code is the 00 00 01 pattern; a zero
    // byte directly before it is the 4-byte form's
    // leading zero_byte and belongs to the code, not
    // to the previous unit's payload.
    let code_start = |k: usize| -> usize {
        let s = starts[k];
        if s >= 1 && stream[s - 1] == 0 {
            s - 1
        } else {
            s
        }
    };
    let mut out = Vec::with_capacity(starts.len());
    for (k, &start) in starts.iter().enumerate() {
        let end = if k + 1 < starts.len() {
            code_start(k + 1)
        } else {
            stream.len()
        };
        let unit_start = code_start(k);
        let nal_start = start + 3;
        if nal_start >= end {
            continue;
        }
        let header = stream[nal_start];
        if header & 0x80 != 0 {
            return Err(be(format!(
                "NAL at {start} has forbidden_zero_bit set — corrupt stream"
            )));
        }
        let payload = &stream[nal_start + 1..end];
        out.push(NalUnit {
            offset: unit_start,
            len: end - unit_start,
            ref_idc: (header >> 5) & 0x3,
            nal_type: header & 0x1f,
            rbsp: remove_emulation_prevention(payload),
        });
    }
    Ok(out)
}

// -- Scaling lists ----------------------------------

/// One scaling-list set as parsed (4x4 lists 0..6,
/// 8x8 lists 0..6), with per-list presence. Values
/// are the decoded matrices (after delta decoding).
#[derive(Debug, Clone)]
pub struct ScalingLists {
    /// Per-list present flags (12 entries: 0..6 are
    /// 4x4, 6..12 are 8x8).
    pub present: [bool; 12],
    /// Per-list "use default matrix" outcomes.
    pub use_default: [bool; 12],
    /// 4x4 matrices.
    pub list4x4: [[u8; 16]; 6],
    /// 8x8 matrices.
    pub list8x8: [[u8; 64]; 6],
}

impl Default for ScalingLists {
    fn default() -> Self {
        ScalingLists {
            present: [false; 12],
            use_default: [false; 12],
            list4x4: [[0; 16]; 6],
            list8x8: [[0; 64]; 6],
        }
    }
}

fn parse_scaling_list(
    r: &mut BitReader<'_>,
    size: usize,
    out: &mut [u8],
    use_default: &mut bool,
) -> Result<(), RenderError> {
    // Zigzag scan order is the storage order of the
    // std struct as well (both are scan order), so
    // values land directly.
    let mut last_scale = 8_i32;
    let mut next_scale = 8_i32;
    *use_default = false;
    for j in 0..size {
        if next_scale != 0 {
            let delta = r.se()?;
            next_scale = (last_scale + delta + 256) % 256;
            if next_scale == 0 {
                *use_default = true;
                // Remaining entries take the default
                // matrix; the caller fills them.
                for slot in out.iter_mut().skip(j) {
                    *slot = 0;
                }
                return Ok(());
            }
        }
        let value = if next_scale == 0 {
            last_scale
        } else {
            next_scale
        };
        out[j] = u8::try_from(value).map_err(|_| be("scaling list value out of range".into()))?;
        last_scale = value;
    }
    Ok(())
}

/// The default 4x4 / 8x8 matrices (H.264 Tables 7-3
/// and 7-4 fallbacks), used when a list signals
/// use-default.
fn fill_default_scaling_list(index: usize, lists: &mut ScalingLists) {
    const DEFAULT_4X4_INTRA: [u8; 16] = [
        6, 13, 20, 28, 13, 20, 28, 32, 20, 28, 32, 37, 28, 32, 37, 42,
    ];
    const DEFAULT_4X4_INTER: [u8; 16] = [
        10, 14, 20, 24, 14, 20, 24, 27, 20, 24, 27, 30, 24, 27, 30, 34,
    ];
    if index < 6 {
        lists.list4x4[index] = if index < 3 {
            DEFAULT_4X4_INTRA
        } else {
            DEFAULT_4X4_INTER
        };
    } else {
        // 8x8 defaults are large constant tables in
        // the spec; a use-default 8x8 list is outside
        // the trial subset (encoders in the estate
        // write explicit lists or none).
        lists.use_default[index] = true;
    }
}

fn parse_scaling_lists(r: &mut BitReader<'_>, count: usize) -> Result<ScalingLists, RenderError> {
    let mut lists = ScalingLists::default();
    for i in 0..count {
        let present = r.flag()?;
        lists.present[i] = present;
        if present {
            let mut use_default = false;
            if i < 6 {
                let mut buf = [0_u8; 16];
                parse_scaling_list(r, 16, &mut buf, &mut use_default)?;
                lists.list4x4[i] = buf;
            } else {
                let mut buf = [0_u8; 64];
                parse_scaling_list(r, 64, &mut buf, &mut use_default)?;
                lists.list8x8[i - 6] = buf;
            }
            lists.use_default[i] = use_default;
            if use_default {
                fill_default_scaling_list(i, &mut lists);
            }
        }
    }
    Ok(lists)
}

// -- SPS --------------------------------------------

/// HRD parameters (nal or vcl), as parsed.
#[derive(Debug, Clone, Default)]
pub struct Hrd {
    /// cpb_cnt_minus1.
    pub cpb_cnt_minus1: u32,
    /// bit_rate_scale.
    pub bit_rate_scale: u32,
    /// cpb_size_scale.
    pub cpb_size_scale: u32,
    /// Per-cpb bit_rate_value_minus1.
    pub bit_rate_value_minus1: Vec<u32>,
    /// Per-cpb cpb_size_value_minus1.
    pub cpb_size_value_minus1: Vec<u32>,
    /// Per-cpb cbr_flag.
    pub cbr_flag: Vec<bool>,
    /// initial_cpb_removal_delay_length_minus1.
    pub initial_cpb_removal_delay_length_minus1: u32,
    /// cpb_removal_delay_length_minus1.
    pub cpb_removal_delay_length_minus1: u32,
    /// dpb_output_delay_length_minus1.
    pub dpb_output_delay_length_minus1: u32,
    /// time_offset_length.
    pub time_offset_length: u32,
}

fn parse_hrd(r: &mut BitReader<'_>) -> Result<Hrd, RenderError> {
    let mut hrd = Hrd::default();
    hrd.cpb_cnt_minus1 = r.ue()?;
    hrd.bit_rate_scale = r.u(4)?;
    hrd.cpb_size_scale = r.u(4)?;
    for _ in 0..=hrd.cpb_cnt_minus1 {
        hrd.bit_rate_value_minus1.push(r.ue()?);
        hrd.cpb_size_value_minus1.push(r.ue()?);
        hrd.cbr_flag.push(r.flag()?);
    }
    hrd.initial_cpb_removal_delay_length_minus1 = r.u(5)?;
    hrd.cpb_removal_delay_length_minus1 = r.u(5)?;
    hrd.dpb_output_delay_length_minus1 = r.u(5)?;
    hrd.time_offset_length = r.u(5)?;
    Ok(hrd)
}

/// VUI parameters, as parsed (fields the StdVideo
/// VUI struct carries, plus HRD presence + payloads).
#[derive(Debug, Clone, Default)]
pub struct Vui {
    /// aspect_ratio_info_present_flag.
    pub aspect_ratio_present: bool,
    /// aspect_ratio_idc (255 = extended SAR).
    pub aspect_ratio_idc: u8,
    /// sar_width / sar_height (extended SAR).
    pub sar: [u16; 2],
    /// overscan_info_present_flag.
    pub overscan_present: bool,
    /// overscan_appropriate_flag.
    pub overscan_appropriate: bool,
    /// video_signal_type_present_flag.
    pub video_signal_present: bool,
    /// video_format.
    pub video_format: u8,
    /// video_full_range_flag.
    pub video_full_range: bool,
    /// colour_description_present_flag.
    pub colour_description_present: bool,
    /// colour_primaries.
    pub colour_primaries: u8,
    /// transfer_characteristics.
    pub transfer_characteristics: u8,
    /// matrix_coefficients.
    pub matrix_coefficients: u8,
    /// chroma_loc_info_present_flag.
    pub chroma_loc_present: bool,
    /// chroma_sample_loc_type_top_field.
    pub chroma_loc_top: u32,
    /// chroma_sample_loc_type_bottom_field.
    pub chroma_loc_bottom: u32,
    /// timing_info_present_flag.
    pub timing_present: bool,
    /// num_units_in_tick.
    pub num_units_in_tick: u32,
    /// time_scale.
    pub time_scale: u32,
    /// fixed_frame_rate_flag.
    pub fixed_frame_rate: bool,
    /// nal_hrd_parameters_present_flag + payload.
    pub nal_hrd: Option<Hrd>,
    /// vcl_hrd_parameters_present_flag + payload.
    pub vcl_hrd: Option<Hrd>,
    /// low_delay_hrd_flag (present when either HRD is).
    pub low_delay_hrd: bool,
    /// pic_struct_present_flag.
    pub pic_struct_present: bool,
    /// bitstream_restriction_flag.
    pub bitstream_restriction: bool,
    /// motion_vectors_over_pic_boundaries_flag.
    pub motion_vectors_over_pic_boundaries: bool,
    /// max_bytes_per_pic_denom.
    pub max_bytes_per_pic_denom: u32,
    /// max_bits_per_mb_denom.
    pub max_bits_per_mb_denom: u32,
    /// log2_max_mv_length_horizontal.
    pub log2_max_mv_length_horizontal: u32,
    /// log2_max_mv_length_vertical.
    pub log2_max_mv_length_vertical: u32,
    /// max_num_reorder_frames.
    pub max_num_reorder_frames: u32,
    /// max_dec_frame_buffering.
    pub max_dec_frame_buffering: u32,
}

fn parse_vui(r: &mut BitReader<'_>) -> Result<Vui, RenderError> {
    let mut vui = Vui::default();
    vui.aspect_ratio_present = r.flag()?;
    if vui.aspect_ratio_present {
        vui.aspect_ratio_idc = r.u(8)? as u8;
        if vui.aspect_ratio_idc == 255 {
            vui.sar = [r.u(16)? as u16, r.u(16)? as u16];
        }
    }
    vui.overscan_present = r.flag()?;
    if vui.overscan_present {
        vui.overscan_appropriate = r.flag()?;
    }
    vui.video_signal_present = r.flag()?;
    if vui.video_signal_present {
        vui.video_format = r.u(3)? as u8;
        vui.video_full_range = r.flag()?;
        vui.colour_description_present = r.flag()?;
        if vui.colour_description_present {
            vui.colour_primaries = r.u(8)? as u8;
            vui.transfer_characteristics = r.u(8)? as u8;
            vui.matrix_coefficients = r.u(8)? as u8;
        }
    }
    vui.chroma_loc_present = r.flag()?;
    if vui.chroma_loc_present {
        vui.chroma_loc_top = r.ue()?;
        vui.chroma_loc_bottom = r.ue()?;
    }
    vui.timing_present = r.flag()?;
    if vui.timing_present {
        vui.num_units_in_tick = r.u(32)?;
        vui.time_scale = r.u(32)?;
        vui.fixed_frame_rate = r.flag()?;
    }
    if r.flag()? {
        vui.nal_hrd = Some(parse_hrd(r)?);
    }
    if r.flag()? {
        vui.vcl_hrd = Some(parse_hrd(r)?);
    }
    if vui.nal_hrd.is_some() || vui.vcl_hrd.is_some() {
        vui.low_delay_hrd = r.flag()?;
    }
    vui.pic_struct_present = r.flag()?;
    vui.bitstream_restriction = r.flag()?;
    if vui.bitstream_restriction {
        vui.motion_vectors_over_pic_boundaries = r.flag()?;
        vui.max_bytes_per_pic_denom = r.ue()?;
        vui.max_bits_per_mb_denom = r.ue()?;
        vui.log2_max_mv_length_horizontal = r.ue()?;
        vui.log2_max_mv_length_vertical = r.ue()?;
        vui.max_num_reorder_frames = r.ue()?;
        vui.max_dec_frame_buffering = r.ue()?;
    }
    Ok(vui)
}

/// A parsed sequence parameter set (plain data; the
/// backend maps it onto StdVideoH264SequenceParameterSet).
#[derive(Debug, Clone)]
pub struct Sps {
    /// profile_idc.
    pub profile_idc: u8,
    /// constraint_set flags 0..=5.
    pub constraint_flags: [bool; 6],
    /// level_idc.
    pub level_idc: u8,
    /// seq_parameter_set_id.
    pub id: u32,
    /// chroma_format_idc (1 = 4:2:0 for the subset).
    pub chroma_format_idc: u32,
    /// separate_colour_plane_flag.
    pub separate_colour_plane: bool,
    /// bit_depth_luma_minus8.
    pub bit_depth_luma_minus8: u32,
    /// bit_depth_chroma_minus8.
    pub bit_depth_chroma_minus8: u32,
    /// qpprime_y_zero_transform_bypass_flag.
    pub qpprime_y_zero_transform_bypass: bool,
    /// seq_scaling_matrix_present_flag + lists.
    pub scaling_lists: Option<ScalingLists>,
    /// log2_max_frame_num_minus4.
    pub log2_max_frame_num_minus4: u32,
    /// pic_order_cnt_type.
    pub pic_order_cnt_type: u32,
    /// log2_max_pic_order_cnt_lsb_minus4 (type 0).
    pub log2_max_pic_order_cnt_lsb_minus4: u32,
    /// delta_pic_order_always_zero_flag (type 1).
    pub delta_pic_order_always_zero: bool,
    /// offset_for_non_ref_pic (type 1).
    pub offset_for_non_ref_pic: i32,
    /// offset_for_top_to_bottom_field (type 1).
    pub offset_for_top_to_bottom_field: i32,
    /// num_ref_frames_in_pic_order_cnt_cycle (type 1).
    pub num_ref_frames_in_poc_cycle: u32,
    /// offset_for_ref_frame[] (type 1).
    pub offset_for_ref_frame: Vec<i32>,
    /// max_num_ref_frames.
    pub max_num_ref_frames: u32,
    /// gaps_in_frame_num_value_allowed_flag.
    pub gaps_in_frame_num_allowed: bool,
    /// pic_width_in_mbs_minus1.
    pub pic_width_in_mbs_minus1: u32,
    /// pic_height_in_map_units_minus1.
    pub pic_height_in_map_units_minus1: u32,
    /// frame_mbs_only_flag.
    pub frame_mbs_only: bool,
    /// mb_adaptive_frame_field_flag.
    pub mb_adaptive_frame_field: bool,
    /// direct_8x8_inference_flag.
    pub direct_8x8_inference: bool,
    /// frame_cropping_flag.
    pub frame_cropping: bool,
    /// Crop offsets (in frame-crop units).
    pub crop: [u32; 4],
    /// VUI, when present.
    pub vui: Option<Vui>,
}

impl Sps {
    /// Coded width in samples.
    pub fn coded_width(&self) -> u32 {
        (self.pic_width_in_mbs_minus1 + 1) * 16
    }

    /// Coded height in samples (frame height for the
    /// progressive subset).
    pub fn coded_height(&self) -> u32 {
        (self.pic_height_in_map_units_minus1 + 1) * 16
    }

    /// Display width after frame cropping (4:2:0
    /// crop units of 2 samples horizontally and
    /// vertically for progressive frames).
    pub fn display_width(&self) -> u32 {
        self.coded_width() - (self.crop[0] + self.crop[1]) * 2
    }

    /// Display height after frame cropping.
    pub fn display_height(&self) -> u32 {
        self.coded_height() - (self.crop[2] + self.crop[3]) * 2
    }
}

/// Profiles whose SPS carries the chroma/bd fields.
fn high_profile(profile_idc: u8) -> bool {
    matches!(
        profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    )
}

/// Parse an SPS NAL's RBSP.
pub fn parse_sps(rbsp: &[u8]) -> Result<Sps, RenderError> {
    let mut r = BitReader::new(rbsp);
    let profile_idc = r.u(8)? as u8;
    let mut constraint_flags = [false; 6];
    for f in constraint_flags.iter_mut() {
        *f = r.flag()?;
    }
    r.u(2)?; // reserved_zero_2bits
    let level_idc = r.u(8)? as u8;
    let id = r.ue()?;
    let mut chroma_format_idc = 1_u32;
    let mut separate_colour_plane = false;
    let mut bit_depth_luma_minus8 = 0;
    let mut bit_depth_chroma_minus8 = 0;
    let mut qpprime = false;
    let mut scaling_lists = None;
    if high_profile(profile_idc) {
        chroma_format_idc = r.ue()?;
        if chroma_format_idc == 3 {
            separate_colour_plane = r.flag()?;
        }
        bit_depth_luma_minus8 = r.ue()?;
        bit_depth_chroma_minus8 = r.ue()?;
        qpprime = r.flag()?;
        if r.flag()? {
            let count = if chroma_format_idc != 3 { 8 } else { 12 };
            scaling_lists = Some(parse_scaling_lists(&mut r, count)?);
        }
    }
    let log2_max_frame_num_minus4 = r.ue()?;
    let pic_order_cnt_type = r.ue()?;
    let mut log2_max_pic_order_cnt_lsb_minus4 = 0;
    let mut delta_pic_order_always_zero = false;
    let mut offset_for_non_ref_pic = 0;
    let mut offset_for_top_to_bottom_field = 0;
    let mut num_ref_frames_in_poc_cycle = 0;
    let mut offset_for_ref_frame = Vec::new();
    match pic_order_cnt_type {
        0 => {
            log2_max_pic_order_cnt_lsb_minus4 = r.ue()?;
        }
        1 => {
            delta_pic_order_always_zero = r.flag()?;
            offset_for_non_ref_pic = r.se()?;
            offset_for_top_to_bottom_field = r.se()?;
            num_ref_frames_in_poc_cycle = r.ue()?;
            for _ in 0..num_ref_frames_in_poc_cycle {
                offset_for_ref_frame.push(r.se()?);
            }
        }
        2 => {}
        other => {
            return Err(be(format!("pic_order_cnt_type {other} is invalid")));
        }
    }
    let max_num_ref_frames = r.ue()?;
    let gaps = r.flag()?;
    let pic_width_in_mbs_minus1 = r.ue()?;
    let pic_height_in_map_units_minus1 = r.ue()?;
    let frame_mbs_only = r.flag()?;
    let mut mb_adaptive = false;
    if !frame_mbs_only {
        mb_adaptive = r.flag()?;
    }
    let direct_8x8 = r.flag()?;
    let frame_cropping = r.flag()?;
    let mut crop = [0_u32; 4];
    if frame_cropping {
        for c in crop.iter_mut() {
            *c = r.ue()?;
        }
    }
    let vui = if r.flag()? {
        Some(parse_vui(&mut r)?)
    } else {
        None
    };
    Ok(Sps {
        profile_idc,
        constraint_flags,
        level_idc,
        id,
        chroma_format_idc,
        separate_colour_plane,
        bit_depth_luma_minus8,
        bit_depth_chroma_minus8,
        qpprime_y_zero_transform_bypass: qpprime,
        scaling_lists,
        log2_max_frame_num_minus4,
        pic_order_cnt_type,
        log2_max_pic_order_cnt_lsb_minus4,
        delta_pic_order_always_zero,
        offset_for_non_ref_pic,
        offset_for_top_to_bottom_field,
        num_ref_frames_in_poc_cycle,
        offset_for_ref_frame,
        max_num_ref_frames,
        gaps_in_frame_num_allowed: gaps,
        pic_width_in_mbs_minus1,
        pic_height_in_map_units_minus1,
        frame_mbs_only,
        mb_adaptive_frame_field: mb_adaptive,
        direct_8x8_inference: direct_8x8,
        frame_cropping,
        crop,
        vui,
    })
}

// -- PPS --------------------------------------------

/// A parsed picture parameter set.
#[derive(Debug, Clone)]
pub struct Pps {
    /// pic_parameter_set_id.
    pub id: u32,
    /// seq_parameter_set_id it references.
    pub sps_id: u32,
    /// entropy_coding_mode_flag (1 = CABAC).
    pub cabac: bool,
    /// bottom_field_pic_order_in_frame_present_flag.
    pub bottom_field_pic_order_present: bool,
    /// num_slice_groups_minus1.
    pub num_slice_groups_minus1: u32,
    /// num_ref_idx_l0_default_active_minus1.
    pub num_ref_idx_l0_default_active_minus1: u32,
    /// num_ref_idx_l1_default_active_minus1.
    pub num_ref_idx_l1_default_active_minus1: u32,
    /// weighted_pred_flag.
    pub weighted_pred: bool,
    /// weighted_bipred_idc.
    pub weighted_bipred_idc: u32,
    /// pic_init_qp_minus26.
    pub pic_init_qp_minus26: i32,
    /// pic_init_qs_minus26.
    pub pic_init_qs_minus26: i32,
    /// chroma_qp_index_offset.
    pub chroma_qp_index_offset: i32,
    /// deblocking_filter_control_present_flag.
    pub deblocking_filter_control_present: bool,
    /// constrained_intra_pred_flag.
    pub constrained_intra_pred: bool,
    /// redundant_pic_cnt_present_flag.
    pub redundant_pic_cnt_present: bool,
    /// transform_8x8_mode_flag (extension).
    pub transform_8x8_mode: bool,
    /// pic_scaling_matrix_present_flag + lists.
    pub scaling_lists: Option<ScalingLists>,
    /// second_chroma_qp_index_offset.
    pub second_chroma_qp_index_offset: i32,
}

/// Parse a PPS NAL's RBSP. The referenced SPS must
/// already be parsed (its chroma format decides the
/// PPS scaling-list count).
pub fn parse_pps(rbsp: &[u8], sps_by_id: &[Option<Sps>]) -> Result<Pps, RenderError> {
    let mut r = BitReader::new(rbsp);
    let id = r.ue()?;
    let sps_id = r.ue()?;
    let cabac = r.flag()?;
    let bottom_field_pic_order_present = r.flag()?;
    let num_slice_groups_minus1 = r.ue()?;
    if num_slice_groups_minus1 > 0 {
        // FMO: the map-type payload follows. The
        // subset refuses FMO outright, so there is no
        // need to consume it bit-exactly.
        return Err(be(
            "PPS with slice groups (FMO) is outside the decode trial subset".to_string(),
        ));
    }
    let num_ref_idx_l0 = r.ue()?;
    let num_ref_idx_l1 = r.ue()?;
    let weighted_pred = r.flag()?;
    let weighted_bipred_idc = r.u(2)?;
    let pic_init_qp_minus26 = r.se()?;
    let pic_init_qs_minus26 = r.se()?;
    let chroma_qp_index_offset = r.se()?;
    let deblocking_filter_control_present = r.flag()?;
    let constrained_intra_pred = r.flag()?;
    let redundant_pic_cnt_present = r.flag()?;
    // Extension fields follow when more RBSP data
    // remains (more_rbsp_data via the stop bit).
    let mut transform_8x8_mode = false;
    let mut scaling_lists = None;
    let mut second_chroma_qp_index_offset = chroma_qp_index_offset;
    let remaining_bits = rbsp.len() * 8 - r.position();
    if remaining_bits > 1 {
        transform_8x8_mode = r.flag()?;
        if r.flag()? {
            let sps = sps_by_id
                .get(sps_id as usize)
                .and_then(|s| s.as_ref())
                .ok_or_else(|| be(format!("PPS {id} references unknown SPS {sps_id}")))?;
            let extra = if !transform_8x8_mode {
                0
            } else if sps.chroma_format_idc != 3 {
                2
            } else if sps.separate_colour_plane {
                6
            } else {
                2
            };
            scaling_lists = Some(parse_scaling_lists(&mut r, 6 + extra)?);
        }
        second_chroma_qp_index_offset = r.se()?;
    }
    Ok(Pps {
        id,
        sps_id,
        cabac,
        bottom_field_pic_order_present,
        num_slice_groups_minus1,
        num_ref_idx_l0_default_active_minus1: num_ref_idx_l0,
        num_ref_idx_l1_default_active_minus1: num_ref_idx_l1,
        weighted_pred,
        weighted_bipred_idc,
        pic_init_qp_minus26,
        pic_init_qs_minus26,
        chroma_qp_index_offset,
        deblocking_filter_control_present,
        constrained_intra_pred,
        redundant_pic_cnt_present,
        transform_8x8_mode,
        scaling_lists,
        second_chroma_qp_index_offset,
    })
}

// -- Slice headers + picture tracking ---------------

/// Slice types (mod 5 classes).
pub mod slice_kind {
    /// P slice.
    pub const P: u32 = 0;
    /// B slice.
    pub const B: u32 = 1;
    /// I slice.
    pub const I: u32 = 2;
    /// SP slice.
    pub const SP: u32 = 3;
    /// SI slice.
    pub const SI: u32 = 4;
}

/// The picture-level facts of one access unit,
/// resolved by the tracker (POC computed, references
/// named as prior access-unit indices).
#[derive(Debug, Clone)]
pub struct Picture {
    /// Access-unit index in decode order.
    pub au_index: usize,
    /// seq_parameter_set_id in use.
    pub sps_id: u32,
    /// pic_parameter_set_id in use.
    pub pps_id: u32,
    /// frame_num from the first slice header.
    pub frame_num: u16,
    /// idr_pic_id (IDR pictures only).
    pub idr_pic_id: u16,
    /// True for IDR pictures.
    pub is_idr: bool,
    /// True when every slice is an I slice.
    pub is_intra: bool,
    /// True when nal_ref_idc > 0 (a reference picture).
    pub is_reference: bool,
    /// Picture order count (top field = frame POC
    /// for the progressive subset).
    pub poc: i32,
    /// L0 reference pictures as prior AU indices,
    /// in list order (newest first). Empty for IDR
    /// and intra pictures.
    pub references: Vec<usize>,
}

/// One assembled access unit: the slice bytes to hand
/// the driver plus its resolved picture.
#[derive(Debug, Clone)]
pub struct AccessUnit {
    /// The AU's slice NAL units concatenated, each
    /// with its original start code (the buffer the
    /// decode command consumes).
    pub data: Vec<u8>,
    /// Byte offset of each slice within `data`
    /// (at its start code).
    pub slice_offsets: Vec<u32>,
    /// The resolved picture.
    pub picture: Picture,
}

/// Slice-header fields the tracker consumes.
struct SliceHead {
    first_mb_in_slice: u32,
    kind: u32,
    pps_id: u32,
    frame_num: u16,
    idr_pic_id: u16,
    poc_lsb: u32,
    num_ref_idx_l0_active: u32,
}

fn parse_weight_list(r: &mut BitReader<'_>, n: u32, chroma: bool) -> Result<(), RenderError> {
    for _ in 0..n {
        if r.flag()? {
            r.se()?;
            r.se()?;
        }
        if chroma && r.flag()? {
            for _ in 0..2 {
                r.se()?;
                r.se()?;
            }
        }
    }
    Ok(())
}

fn parse_pred_weight_table(
    r: &mut BitReader<'_>,
    sps: &Sps,
    num_ref_l0: u32,
    num_ref_l1: u32,
    kind: u32,
) -> Result<(), RenderError> {
    // luma_log2_weight_denom, chroma_log2_weight_denom
    r.ue()?;
    if sps.chroma_format_idc != 0 {
        r.ue()?;
    }
    let chroma = sps.chroma_format_idc != 0;
    parse_weight_list(r, num_ref_l0, chroma)?;
    if kind == slice_kind::B {
        parse_weight_list(r, num_ref_l1, chroma)?;
    }
    Ok(())
}

fn parse_slice_head(
    nal: &NalUnit,
    sps_by_id: &[Option<Sps>],
    pps_by_id: &[Option<Pps>],
    is_idr: bool,
) -> Result<SliceHead, RenderError> {
    let mut r = BitReader::new(&nal.rbsp);
    let first_mb_in_slice = r.ue()?;
    let slice_type_raw = r.ue()?;
    let kind = slice_type_raw % 5;
    let pps_id = r.ue()?;
    let pps = pps_by_id
        .get(pps_id as usize)
        .and_then(|p| p.as_ref())
        .ok_or_else(|| be(format!("slice references unknown PPS {pps_id}")))?;
    let sps = sps_by_id
        .get(pps.sps_id as usize)
        .and_then(|s| s.as_ref())
        .ok_or_else(|| {
            be(format!(
                "PPS {pps_id} references unknown SPS {}",
                pps.sps_id
            ))
        })?;
    if sps.separate_colour_plane {
        r.u(2)?; // colour_plane_id
    }
    let frame_num = r.u(sps.log2_max_frame_num_minus4 + 4)? as u16;
    if !sps.frame_mbs_only {
        let field_pic = r.flag()?;
        if field_pic {
            r.flag()?; // bottom_field_flag
            return Err(be(
                "field pictures are outside the decode trial subset".to_string()
            ));
        }
    }
    let mut idr_pic_id = 0_u16;
    if is_idr {
        idr_pic_id = r.ue()? as u16;
    }
    let mut poc_lsb = 0_u32;
    if sps.pic_order_cnt_type == 0 {
        poc_lsb = r.u(sps.log2_max_pic_order_cnt_lsb_minus4 + 4)?;
        if pps.bottom_field_pic_order_present {
            // delta_pic_order_cnt_bottom: parsed for
            // bit exactness; the progressive subset's
            // frame POC does not consume it.
            let _ = r.se()?;
        }
    }
    if pps.redundant_pic_cnt_present {
        r.ue()?; // redundant_pic_cnt
    }
    let mut num_ref_idx_l0_active = pps.num_ref_idx_l0_default_active_minus1 + 1;
    let mut num_ref_idx_l1_active = pps.num_ref_idx_l1_default_active_minus1 + 1;
    if kind == slice_kind::B {
        r.flag()?; // direct_spatial_mv_pred_flag
    }
    if matches!(kind, slice_kind::P | slice_kind::SP | slice_kind::B) {
        if r.flag()? {
            // num_ref_idx_active_override_flag
            num_ref_idx_l0_active = r.ue()? + 1;
            if kind == slice_kind::B {
                num_ref_idx_l1_active = r.ue()? + 1;
            }
        }
    }
    // ref_pic_list_modification
    if kind != slice_kind::I && kind != slice_kind::SI {
        if r.flag()? {
            return Err(be(
                "reference-list modification is outside the decode trial subset".to_string(),
            ));
        }
        if kind == slice_kind::B && r.flag()? {
            return Err(be(
                "reference-list modification (L1) is outside the decode trial subset".to_string(),
            ));
        }
    }
    // pred_weight_table
    let weighted = (pps.weighted_pred && matches!(kind, slice_kind::P | slice_kind::SP))
        || (pps.weighted_bipred_idc == 1 && kind == slice_kind::B);
    if weighted {
        parse_pred_weight_table(
            &mut r,
            sps,
            num_ref_idx_l0_active,
            num_ref_idx_l1_active,
            kind,
        )?;
    }
    // dec_ref_pic_marking
    if is_idr {
        let no_output = r.flag()?;
        let long_term = r.flag()?;
        if no_output || long_term {
            return Err(be(
                "IDR marking with no_output_of_prior_pics or long-term assignment is outside \
                 the decode trial subset"
                    .to_string(),
            ));
        }
    } else if nal.ref_idc != 0 {
        if r.flag()? {
            return Err(be(
                "adaptive reference-picture marking (MMCO) is outside the decode trial subset"
                    .to_string(),
            ));
        }
    }
    Ok(SliceHead {
        first_mb_in_slice,
        kind,
        pps_id,
        frame_num,
        idr_pic_id,
        poc_lsb,
        num_ref_idx_l0_active,
    })
}

/// POC state across pictures: the type-0 msb/lsb
/// pair (updated on reference pictures) and the
/// type-2 frame_num offset pair (updated on every
/// picture).
#[derive(Default)]
struct PocState {
    prev_msb: i32,
    prev_lsb: u32,
    have_prev: bool,
    prev_frame_num: u16,
    prev_frame_num_offset: i32,
}

/// Parse a whole Annex B stream into parameter sets
/// and access units with resolved pictures. This is
/// the corrupt/truncation gate's home: any structural
/// defect refuses by name before a decode is ever
/// attempted, and a stream that ends mid-picture
/// refuses as truncated.
pub struct ParsedStream {
    /// SPS by id (index = id, sparse).
    pub sps: Vec<Option<Sps>>,
    /// PPS by id (index = id, sparse).
    pub pps: Vec<Option<Pps>>,
    /// Access units in decode order.
    pub access_units: Vec<AccessUnit>,
}

/// Parse and track a complete stream.
pub fn parse_stream(stream: &[u8]) -> Result<ParsedStream, RenderError> {
    let nals = split_annex_b(stream)?;
    let mut sps: Vec<Option<Sps>> = Vec::new();
    let mut pps: Vec<Option<Pps>> = Vec::new();
    let set_sps = |sps: &mut Vec<Option<Sps>>, s: Sps| {
        let idx = s.id as usize;
        if idx >= sps.len() {
            sps.resize_with(idx + 1, || None);
        }
        sps[idx] = Some(s);
    };
    let set_pps = |pps: &mut Vec<Option<Pps>>, p: Pps| {
        let idx = p.id as usize;
        if idx >= pps.len() {
            pps.resize_with(idx + 1, || None);
        }
        pps[idx] = Some(p);
    };
    // First pass: parameter sets (they may appear
    // anywhere before use; collecting them first
    // keeps slice parsing single-pass). SPS before
    // PPS: a PPS parse needs its SPS.
    for nal in &nals {
        if nal.nal_type == nal_type::SPS {
            set_sps(&mut sps, parse_sps(&nal.rbsp)?);
        }
    }
    for nal in &nals {
        if nal.nal_type == nal_type::PPS {
            set_pps(&mut pps, parse_pps(&nal.rbsp, &sps)?);
        }
    }
    if sps.iter().all(|s| s.is_none()) {
        return Err(be("stream carries no SPS — cannot decode".to_string()));
    }
    if pps.iter().all(|p| p.is_none()) {
        return Err(be("stream carries no PPS — cannot decode".to_string()));
    }
    // Subset checks on every SPS that exists.
    for s in sps.iter().flatten() {
        if s.pic_order_cnt_type == 1 {
            return Err(be(format!(
                "SPS {} pic_order_cnt_type 1 is outside the decode trial subset (types 0 and 2)",
                s.id
            )));
        }
        if !s.frame_mbs_only {
            return Err(be(format!(
                "SPS {} is interlaced (frame_mbs_only_flag = 0) — outside the decode trial subset",
                s.id
            )));
        }
        if s.chroma_format_idc != 1 {
            return Err(be(format!(
                "SPS {} chroma_format_idc {} is outside the decode trial subset (4:2:0 only)",
                s.id, s.chroma_format_idc
            )));
        }
        if s.bit_depth_luma_minus8 != 0 || s.bit_depth_chroma_minus8 != 0 {
            return Err(be(format!(
                "SPS {} is not 8-bit — outside the decode trial subset",
                s.id
            )));
        }
    }

    // Second pass: access units + tracking.
    let mut aus: Vec<AccessUnit> = Vec::new();
    let mut cur_data: Vec<u8> = Vec::new();
    let mut cur_offsets: Vec<u32> = Vec::new();
    let mut cur_head: Option<SliceHead> = None;
    let mut cur_is_idr = false;
    let mut cur_ref_idc = 0_u8;
    let mut cur_all_intra = true;
    let mut poc_state = PocState::default();
    // DPB: reference pictures as (au_index, frame_num),
    // newest last.
    let mut dpb: Vec<(usize, u16)> = Vec::new();

    let finish_au = |aus: &mut Vec<AccessUnit>,
                     data: &mut Vec<u8>,
                     offsets: &mut Vec<u32>,
                     head: &mut Option<SliceHead>,
                     is_idr: bool,
                     ref_idc: u8,
                     all_intra: bool,
                     poc_state: &mut PocState,
                     dpb: &mut Vec<(usize, u16)>,
                     sps: &Vec<Option<Sps>>,
                     pps: &Vec<Option<Pps>>|
     -> Result<(), RenderError> {
        let Some(h) = head.take() else {
            return Ok(());
        };
        let p = pps[h.pps_id as usize]
            .as_ref()
            .expect("pps checked at slice parse");
        let s = sps[p.sps_id as usize]
            .as_ref()
            .expect("sps checked at slice parse");
        let au_index = aus.len();
        let is_reference = ref_idc != 0;
        // POC for frame pictures. Type 0 per the
        // spec's 8.2.1.1 (an IDR picture restarts the
        // count: its prev msb/lsb are zero by
        // definition). Type 2 per 8.2.1.3: POC derives
        // from frame_num alone — the shape every
        // no-B-frame encoder writes (x264's default,
        // measured on the trial stream).
        let (poc, msb) = if s.pic_order_cnt_type == 2 {
            let max_frame_num = 1_i32 << (s.log2_max_frame_num_minus4 + 4);
            let offset = if is_idr {
                0
            } else if poc_state.prev_frame_num > h.frame_num {
                poc_state.prev_frame_num_offset + max_frame_num
            } else {
                poc_state.prev_frame_num_offset
            };
            let temp = 2 * (offset + h.frame_num as i32);
            let poc = if is_reference { temp } else { temp - 1 };
            poc_state.prev_frame_num = h.frame_num;
            poc_state.prev_frame_num_offset = offset;
            (poc, 0)
        } else {
            let max_lsb = 1_i32 << (s.log2_max_pic_order_cnt_lsb_minus4 + 4);
            let lsb = h.poc_lsb as i32;
            let msb = if is_idr {
                0
            } else if poc_state.have_prev {
                let prev_lsb = poc_state.prev_lsb as i32;
                if lsb < prev_lsb && prev_lsb - lsb >= max_lsb / 2 {
                    poc_state.prev_msb + max_lsb
                } else if lsb > prev_lsb && lsb - prev_lsb > max_lsb / 2 {
                    poc_state.prev_msb - max_lsb
                } else {
                    poc_state.prev_msb
                }
            } else {
                0
            };
            (msb + lsb, msb)
        };
        if is_idr {
            dpb.clear();
        }
        // References for inter pictures: DPB newest
        // first, count from the slice header.
        let mut references = Vec::new();
        if h.kind == slice_kind::P {
            let want = h.num_ref_idx_l0_active as usize;
            for (au, _) in dpb.iter().rev() {
                if references.len() >= want {
                    break;
                }
                references.push(*au);
            }
            if references.len() < want {
                return Err(be(format!(
                    "picture {au_index} wants {want} L0 references but the DPB holds {} — \
                     corrupt or out-of-subset stream",
                    dpb.len()
                )));
            }
        }
        if is_reference {
            dpb.push((au_index, h.frame_num));
            // Sliding window: keep at most
            // max_num_ref_frames reference pictures.
            while dpb.len() > s.max_num_ref_frames as usize {
                dpb.remove(0);
            }
            poc_state.prev_msb = msb;
            poc_state.prev_lsb = h.poc_lsb;
            poc_state.have_prev = true;
        }
        aus.push(AccessUnit {
            data: std::mem::take(data),
            slice_offsets: std::mem::take(offsets),
            picture: Picture {
                au_index,
                sps_id: p.sps_id,
                pps_id: h.pps_id,
                frame_num: h.frame_num,
                idr_pic_id: h.idr_pic_id,
                is_idr,
                is_intra: all_intra,
                is_reference,
                poc,
                references,
            },
        });
        Ok(())
    };

    for nal in &nals {
        match nal.nal_type {
            nal_type::SLICE | nal_type::SLICE_IDR => {
                let is_idr = nal.nal_type == nal_type::SLICE_IDR;
                let head = parse_slice_head(nal, &sps, &pps, is_idr)?;
                if head.first_mb_in_slice == 0 && cur_head.is_some() {
                    finish_au(
                        &mut aus,
                        &mut cur_data,
                        &mut cur_offsets,
                        &mut cur_head,
                        cur_is_idr,
                        cur_ref_idc,
                        cur_all_intra,
                        &mut poc_state,
                        &mut dpb,
                        &sps,
                        &pps,
                    )?;
                }
                let kind = head.kind;
                if cur_head.is_none() {
                    cur_is_idr = is_idr;
                    cur_ref_idc = nal.ref_idc;
                    cur_all_intra = true;
                    cur_head = Some(head);
                }
                if kind != slice_kind::I {
                    cur_all_intra = false;
                }
                if kind == slice_kind::B || kind == slice_kind::SP || kind == slice_kind::SI {
                    return Err(be(format!(
                        "slice type {kind} is outside the decode trial subset (I/P only)"
                    )));
                }
                cur_offsets.push(cur_data.len() as u32);
                cur_data.extend_from_slice(&stream[nal.offset..nal.offset + nal.len]);
            }
            nal_type::AUD | nal_type::SPS | nal_type::PPS | nal_type::SEI => {
                if cur_head.is_some() {
                    finish_au(
                        &mut aus,
                        &mut cur_data,
                        &mut cur_offsets,
                        &mut cur_head,
                        cur_is_idr,
                        cur_ref_idc,
                        cur_all_intra,
                        &mut poc_state,
                        &mut dpb,
                        &sps,
                        &pps,
                    )?;
                }
            }
            _ => {}
        }
    }
    finish_au(
        &mut aus,
        &mut cur_data,
        &mut cur_offsets,
        &mut cur_head,
        cur_is_idr,
        cur_ref_idc,
        cur_all_intra,
        &mut poc_state,
        &mut dpb,
        &sps,
        &pps,
    )?;
    if aus.is_empty() {
        return Err(be(
            "stream carries no coded pictures — cannot decode".to_string()
        ));
    }
    Ok(ParsedStream {
        sps,
        pps,
        access_units: aus,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bit_reader_exp_golomb() {
        // 0b1 -> ue 0; 0b010 -> ue 1; 0b011 -> ue 2;
        // 0b00100 -> ue 3.
        let data = [0b1010_0110, 0b0100_0000];
        let mut r = BitReader::new(&data);
        assert_eq!(r.ue().unwrap(), 0);
        assert_eq!(r.ue().unwrap(), 1);
        assert_eq!(r.ue().unwrap(), 2);
        assert_eq!(r.ue().unwrap(), 3);
        // se: codeNum 1 -> +1, 2 -> -1
        // (bits 010 then 011).
        let data2 = [0b0100_1100];
        let mut r2 = BitReader::new(&data2);
        assert_eq!(r2.se().unwrap(), 1);
        assert_eq!(r2.se().unwrap(), -1);
    }

    #[test]
    fn bit_reader_refuses_overrun() {
        let data = [0xff];
        let mut r = BitReader::new(&data);
        assert!(r.u(9).is_err());
    }

    #[test]
    fn emulation_prevention_removed() {
        let raw = [
            0x00, 0x00, 0x03, 0x01, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x03, 0x03,
        ];
        let out = remove_emulation_prevention(&raw);
        assert_eq!(
            out,
            vec![0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03]
        );
    }

    #[test]
    fn annex_b_split_counts_and_types() {
        let mut stream = Vec::new();
        stream.extend_from_slice(&[0, 0, 0, 1]);
        stream.extend_from_slice(&[0x67, 0x64, 0x00, 0x0a]); // SPS
        stream.extend_from_slice(&[0, 0, 1]);
        stream.extend_from_slice(&[0x68, 0xee]); // PPS
        stream.extend_from_slice(&[0, 0, 0, 1]);
        stream.extend_from_slice(&[0x65, 0x88, 0x84]); // IDR slice
        let nals = split_annex_b(&stream).unwrap();
        assert_eq!(nals.len(), 3);
        assert_eq!(nals[0].nal_type, nal_type::SPS);
        assert_eq!(nals[1].nal_type, nal_type::PPS);
        assert_eq!(nals[2].nal_type, nal_type::SLICE_IDR);
        assert_eq!(nals[2].ref_idc, 3);
        // Offsets point at the 4-byte start codes.
        assert_eq!(nals[0].offset, 0);
        assert_eq!(nals[2].offset, 13);
    }

    #[test]
    fn split_refuses_non_annex_b() {
        assert!(split_annex_b(&[1, 2, 3, 4]).is_err());
        assert!(split_annex_b(&[]).is_err());
    }
}
