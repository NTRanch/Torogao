//! The crate's one Vulkan Video h264 decode consumer
//! (Vulkan top-3 trial A1, REVIEW §A1: ADAPT — decode
//! only, no encode).
//!
//! Shape: a [`VideoDecoder`] owns its own instance and
//! device on a caller-named GPU, builds one video
//! session from the parsed parameter sets, and decodes
//! access units one at a time. Decoded pictures stay
//! GPU-resident: reference pictures live in per-slot
//! images that double as the DPB, and the only host
//! copy is the explicit plane-wise readback the trial
//! gate compares against ffmpeg. Everything the parser
//! refused by name upstream never reaches this module —
//! the accepted subset is progressive, POC type 0,
//! I/P slices, 8-bit 4:2:0.
//!
//! Synchronization is deliberately simple: one queue,
//! one command buffer per access unit, a fence wait
//! after each submit. Throughput is not the trial's
//! question; bit-exactness is.

use std::ffi::CStr;

use ash::vk;

use crate::error::RenderError;
use crate::h264::{AccessUnit, ParsedStream, Picture, Pps, ScalingLists, Sps};

fn be(detail: impl Into<String>) -> RenderError {
    RenderError::Backend(detail.into())
}

fn vk_err(context: &str) -> impl Fn(vk::Result) -> RenderError + '_ {
    move |result| be(format!("{context}: {result:?}"))
}

/// One decoded frame, read back as tightly packed
/// NV12 (Y plane, then interleaved CbCr) — the byte
/// shape ffmpeg's rawvideo NV12 output uses.
pub struct DecodedFrame {
    /// Access-unit index in stream order.
    pub au_index: usize,
    /// Picture order count.
    pub poc: i32,
    /// Tightly packed NV12 bytes.
    pub nv12: Vec<u8>,
}

struct ImageRes {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

// -- std parameter-set mapping -----------------------

fn std_scaling(lists: &ScalingLists) -> vk::native::StdVideoH264ScalingLists {
    let mut present: u16 = 0;
    let mut use_default: u16 = 0;
    for i in 0..12 {
        if lists.present[i] {
            present |= 1 << i;
        }
        if lists.use_default[i] {
            use_default |= 1 << i;
        }
    }
    vk::native::StdVideoH264ScalingLists {
        scaling_list_present_mask: present,
        use_default_scaling_matrix_mask: use_default,
        ScalingList4x4: lists.list4x4,
        ScalingList8x8: lists.list8x8,
    }
}

fn std_hrd(h: &crate::h264::Hrd) -> vk::native::StdVideoH264HrdParameters {
    let mut bit_rate = [0_u32; 32];
    let mut cpb_size = [0_u32; 32];
    let mut cbr = [0_u8; 32];
    for i in 0..32 {
        if i < h.bit_rate_value_minus1.len() {
            bit_rate[i] = h.bit_rate_value_minus1[i];
        }
        if i < h.cpb_size_value_minus1.len() {
            cpb_size[i] = h.cpb_size_value_minus1[i];
        }
        if i < h.cbr_flag.len() {
            cbr[i] = u8::from(h.cbr_flag[i]);
        }
    }
    vk::native::StdVideoH264HrdParameters {
        cpb_cnt_minus1: h.cpb_cnt_minus1 as u8,
        bit_rate_scale: h.bit_rate_scale as u8,
        cpb_size_scale: h.cpb_size_scale as u8,
        reserved1: 0,
        bit_rate_value_minus1: bit_rate,
        cpb_size_value_minus1: cpb_size,
        cbr_flag: cbr,
        initial_cpb_removal_delay_length_minus1: h.initial_cpb_removal_delay_length_minus1,
        cpb_removal_delay_length_minus1: h.cpb_removal_delay_length_minus1,
        dpb_output_delay_length_minus1: h.dpb_output_delay_length_minus1,
        time_offset_length: h.time_offset_length,
    }
}

/// An SPS translated to its std form, owning the
/// pointed-to side values (scaling lists, VUI, HRD)
/// in boxes whose addresses stay stable while the
/// session-parameters create call reads them.
struct SpsBundle {
    #[allow(dead_code)]
    scaling: Option<Box<vk::native::StdVideoH264ScalingLists>>,
    #[allow(dead_code)]
    hrd: Option<Box<vk::native::StdVideoH264HrdParameters>>,
    #[allow(dead_code)]
    vui: Option<Box<vk::native::StdVideoH264SequenceParameterSetVui>>,
    std: vk::native::StdVideoH264SequenceParameterSet,
}

fn sps_bundle(s: &Sps) -> SpsBundle {
    let scaling = s.scaling_lists.as_ref().map(|l| Box::new(std_scaling(l)));
    let mut vui_flags = unsafe { std::mem::zeroed::<vk::native::StdVideoH264SpsVuiFlags>() };
    let (hrd, vui) = match &s.vui {
        Some(v) => {
            vui_flags.set_overscan_info_present_flag(u32::from(v.overscan_present));
            vui_flags.set_overscan_appropriate_flag(u32::from(v.overscan_appropriate));
            vui_flags.set_video_signal_type_present_flag(u32::from(v.video_signal_present));
            vui_flags.set_video_full_range_flag(u32::from(v.video_full_range));
            vui_flags.set_color_description_present_flag(u32::from(v.colour_description_present));
            vui_flags.set_chroma_loc_info_present_flag(u32::from(v.chroma_loc_present));
            vui_flags.set_timing_info_present_flag(u32::from(v.timing_present));
            vui_flags.set_fixed_frame_rate_flag(u32::from(v.fixed_frame_rate));
            vui_flags.set_bitstream_restriction_flag(u32::from(v.bitstream_restriction));
            vui_flags.set_nal_hrd_parameters_present_flag(u32::from(v.nal_hrd.is_some()));
            vui_flags.set_vcl_hrd_parameters_present_flag(u32::from(v.vcl_hrd.is_some()));
            let hrd = v
                .nal_hrd
                .as_ref()
                .or(v.vcl_hrd.as_ref())
                .map(|h| Box::new(std_hrd(h)));
            let vui = Box::new(vk::native::StdVideoH264SequenceParameterSetVui {
                flags: vui_flags,
                aspect_ratio_idc: u32::from(v.aspect_ratio_idc),
                sar_width: v.sar[0],
                sar_height: v.sar[1],
                video_format: v.video_format,
                colour_primaries: v.colour_primaries,
                transfer_characteristics: v.transfer_characteristics,
                matrix_coefficients: v.matrix_coefficients,
                num_units_in_tick: v.num_units_in_tick,
                time_scale: v.time_scale,
                max_num_reorder_frames: v.max_num_reorder_frames as u8,
                max_dec_frame_buffering: v.max_dec_frame_buffering as u8,
                chroma_sample_loc_type_top_field: v.chroma_loc_top as u8,
                chroma_sample_loc_type_bottom_field: v.chroma_loc_bottom as u8,
                reserved1: 0,
                pHrdParameters: match &hrd {
                    Some(h) => &raw const **h,
                    None => std::ptr::null(),
                },
            });
            (hrd, Some(vui))
        }
        None => (None, None),
    };
    let mut flags = unsafe { std::mem::zeroed::<vk::native::StdVideoH264SpsFlags>() };
    flags.set_constraint_set0_flag(u32::from(s.constraint_flags[0]));
    flags.set_constraint_set1_flag(u32::from(s.constraint_flags[1]));
    flags.set_constraint_set2_flag(u32::from(s.constraint_flags[2]));
    flags.set_constraint_set3_flag(u32::from(s.constraint_flags[3]));
    flags.set_constraint_set4_flag(u32::from(s.constraint_flags[4]));
    flags.set_constraint_set5_flag(u32::from(s.constraint_flags[5]));
    flags.set_direct_8x8_inference_flag(u32::from(s.direct_8x8_inference));
    flags.set_mb_adaptive_frame_field_flag(u32::from(s.mb_adaptive_frame_field));
    flags.set_frame_mbs_only_flag(u32::from(s.frame_mbs_only));
    flags.set_seq_scaling_matrix_present_flag(u32::from(s.scaling_lists.is_some()));
    let std = vk::native::StdVideoH264SequenceParameterSet {
        flags,
        profile_idc: u32::from(s.profile_idc),
        level_idc: u32::from(s.level_idc),
        chroma_format_idc: s.chroma_format_idc,
        seq_parameter_set_id: s.id as u8,
        bit_depth_luma_minus8: s.bit_depth_luma_minus8 as u8,
        bit_depth_chroma_minus8: s.bit_depth_chroma_minus8 as u8,
        log2_max_frame_num_minus4: s.log2_max_frame_num_minus4 as u8,
        pic_order_cnt_type: s.pic_order_cnt_type,
        offset_for_non_ref_pic: s.offset_for_non_ref_pic,
        offset_for_top_to_bottom_field: s.offset_for_top_to_bottom_field,
        log2_max_pic_order_cnt_lsb_minus4: s.log2_max_pic_order_cnt_lsb_minus4 as u8,
        num_ref_frames_in_pic_order_cnt_cycle: s.num_ref_frames_in_poc_cycle as u8,
        max_num_ref_frames: s.max_num_ref_frames as u8,
        reserved1: 0,
        pic_width_in_mbs_minus1: s.pic_width_in_mbs_minus1,
        pic_height_in_map_units_minus1: s.pic_height_in_map_units_minus1,
        frame_crop_left_offset: s.crop[0],
        frame_crop_right_offset: s.crop[1],
        frame_crop_top_offset: s.crop[2],
        frame_crop_bottom_offset: s.crop[3],
        reserved2: 0,
        pOffsetForRefFrame: if s.offset_for_ref_frame.is_empty() {
            std::ptr::null()
        } else {
            s.offset_for_ref_frame.as_ptr()
        },
        pScalingLists: match &scaling {
            Some(b) => &raw const **b,
            None => std::ptr::null(),
        },
        pSequenceParameterSetVui: match &vui {
            Some(b) => &raw const **b,
            None => std::ptr::null(),
        },
    };
    SpsBundle {
        scaling,
        hrd,
        vui,
        std,
    }
}

/// A PPS translated to its std form, owning its
/// scaling lists the same way.
struct PpsBundle {
    #[allow(dead_code)]
    scaling: Option<Box<vk::native::StdVideoH264ScalingLists>>,
    std: vk::native::StdVideoH264PictureParameterSet,
}

fn pps_bundle(p: &Pps) -> PpsBundle {
    let scaling = p.scaling_lists.as_ref().map(|l| Box::new(std_scaling(l)));
    let mut flags = unsafe { std::mem::zeroed::<vk::native::StdVideoH264PpsFlags>() };
    flags.set_entropy_coding_mode_flag(u32::from(p.cabac));
    flags.set_bottom_field_pic_order_in_frame_present_flag(u32::from(
        p.bottom_field_pic_order_present,
    ));
    flags.set_weighted_pred_flag(u32::from(p.weighted_pred));
    flags
        .set_deblocking_filter_control_present_flag(u32::from(p.deblocking_filter_control_present));
    flags.set_constrained_intra_pred_flag(u32::from(p.constrained_intra_pred));
    flags.set_redundant_pic_cnt_present_flag(u32::from(p.redundant_pic_cnt_present));
    flags.set_transform_8x8_mode_flag(u32::from(p.transform_8x8_mode));
    flags.set_pic_scaling_matrix_present_flag(u32::from(p.scaling_lists.is_some()));
    let std = vk::native::StdVideoH264PictureParameterSet {
        flags,
        seq_parameter_set_id: p.sps_id as u8,
        pic_parameter_set_id: p.id as u8,
        num_ref_idx_l0_default_active_minus1: p.num_ref_idx_l0_default_active_minus1 as u8,
        num_ref_idx_l1_default_active_minus1: p.num_ref_idx_l1_default_active_minus1 as u8,
        weighted_bipred_idc: p.weighted_bipred_idc,
        pic_init_qp_minus26: p.pic_init_qp_minus26 as i8,
        pic_init_qs_minus26: p.pic_init_qs_minus26 as i8,
        chroma_qp_index_offset: p.chroma_qp_index_offset as i8,
        second_chroma_qp_index_offset: p.second_chroma_qp_index_offset as i8,
        pScalingLists: match &scaling {
            Some(b) => &raw const **b,
            None => std::ptr::null(),
        },
    };
    PpsBundle { scaling, std }
}

fn std_ref_info(picture: &Picture) -> vk::native::StdVideoDecodeH264ReferenceInfo {
    let mut flags =
        unsafe { std::mem::zeroed::<vk::native::StdVideoDecodeH264ReferenceInfoFlags>() };
    // Frame picture: both field flags set is the
    // video-decode convention for a complete frame
    // reference (the gate's bit-exactness judges it).
    flags.set_top_field_flag(1);
    flags.set_bottom_field_flag(1);
    flags.set_used_for_long_term_reference(0);
    flags.set_is_non_existing(0);
    vk::native::StdVideoDecodeH264ReferenceInfo {
        flags,
        FrameNum: picture.frame_num,
        reserved: 0,
        PicOrderCnt: [picture.poc, picture.poc],
    }
}

// -- device plumbing ---------------------------------

fn find_memory_type(
    props: &vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
    want: vk::MemoryPropertyFlags,
) -> Result<u32, RenderError> {
    for i in 0..props.memory_type_count {
        if type_bits & (1 << i) != 0 && props.memory_types[i as usize].property_flags.contains(want)
        {
            return Ok(i);
        }
    }
    Err(be("no memory type satisfies the decode allocations"))
}

/// The decode consumer. Construct with
/// [`VideoDecoder::open`], feed access units with
/// [`VideoDecoder::decode`].
pub struct VideoDecoder {
    _entry: ash::Entry,
    instance: ash::Instance,
    device: ash::Device,
    video: ash::khr::video_queue::Device,
    decode: ash::khr::video_decode_queue::Device,
    /// Name of the GPU in use (the run names its GPU).
    pub device_name: String,
    queue: vk::Queue,
    session: vk::VideoSessionKHR,
    session_memory: Vec<vk::DeviceMemory>,
    params: vk::VideoSessionParametersKHR,
    width: u32,
    height: u32,
    slot_images: Vec<ImageRes>,
    slot_info: Vec<Option<vk::native::StdVideoDecodeH264ReferenceInfo>>,
    slot_layouts: Vec<vk::ImageLayout>,
    slot_owner: Vec<Option<usize>>,
    au_slots: Vec<Option<u32>>,
    au_frame_nums: Vec<u16>,
    scratch: ImageRes,
    scratch_layout: vk::ImageLayout,
    bitstream: vk::Buffer,
    bitstream_align: u64,
    bitstream_memory: vk::DeviceMemory,
    bitstream_ptr: *mut u8,
    readback: vk::Buffer,
    readback_memory: vk::DeviceMemory,
    readback_ptr: *const u8,
    pool: vk::CommandPool,
    fence: vk::Fence,
}

impl VideoDecoder {
    /// Open a decoder for `stream`'s parameter sets on
    /// the first GPU whose name contains
    /// `device_substring` (case-insensitive).
    pub fn open(
        stream: &ParsedStream,
        device_substring: &str,
    ) -> Result<VideoDecoder, RenderError> {
        let first = stream
            .access_units
            .first()
            .ok_or_else(|| be("stream carries no access units"))?;
        let sps = stream
            .sps
            .get(first.picture.sps_id as usize)
            .and_then(|s| s.as_ref())
            .ok_or_else(|| be("first access unit's SPS is missing"))?;
        let width = sps.coded_width();
        let height = sps.coded_height();
        let max_slots = sps.max_num_ref_frames + 1;

        let entry = unsafe { ash::Entry::load() }.map_err(|e| be(format!("vulkan loader: {e}")))?;
        let app = vk::ApplicationInfo::default()
            .application_name(c"torogao-render3d-decode")
            .api_version(vk::API_VERSION_1_3);
        let instance = unsafe {
            entry.create_instance(
                &vk::InstanceCreateInfo::default().application_info(&app),
                None,
            )
        }
        .map_err(vk_err("create decode instance"))?;
        let instance_fn = ash::khr::video_queue::Instance::new(&entry, &instance);

        // Pick the named GPU: it must expose a queue
        // family with the h264 decode operation.
        let needle = device_substring.to_lowercase();
        let mut chosen: Option<(vk::PhysicalDevice, u32, String)> = None;
        let physicals = unsafe { instance.enumerate_physical_devices() }
            .map_err(vk_err("enumerate physical devices"))?;
        for physical in physicals {
            let props = unsafe { instance.get_physical_device_properties(physical) };
            let name = unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            if !name.to_lowercase().contains(&needle) {
                continue;
            }
            let families =
                unsafe { instance.get_physical_device_queue_family_properties2_len(physical) };
            let mut video_props: Vec<vk::QueueFamilyVideoPropertiesKHR<'_>> = (0..families)
                .map(|_| vk::QueueFamilyVideoPropertiesKHR::default())
                .collect();
            let mut family_props: Vec<vk::QueueFamilyProperties2<'_>> = video_props
                .iter_mut()
                .map(|vp| vk::QueueFamilyProperties2::default().push_next(vp))
                .collect();
            unsafe {
                instance.get_physical_device_queue_family_properties2(physical, &mut family_props)
            };
            drop(family_props);
            for (index, vp) in video_props.iter().enumerate() {
                let ops = vp.video_codec_operations;
                if ops.contains(vk::VideoCodecOperationFlagsKHR::DECODE_H264) {
                    chosen = Some((physical, index as u32, name.clone()));
                    break;
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        let (physical, queue_family, device_name) = chosen.ok_or_else(|| {
            be(format!(
                "no GPU matching '{device_substring}' exposes an \
                 h264 decode queue family"
            ))
        })?;

        // Profile + capabilities for the parsed SPS.
        let mut h264_profile = vk::VideoDecodeH264ProfileInfoKHR::default()
            .std_profile_idc(u32::from(sps.profile_idc))
            .picture_layout(vk::VideoDecodeH264PictureLayoutFlagsKHR::PROGRESSIVE);
        let profile = vk::VideoProfileInfoKHR::default()
            .video_codec_operation(vk::VideoCodecOperationFlagsKHR::DECODE_H264)
            .chroma_subsampling(vk::VideoChromaSubsamplingFlagsKHR::TYPE_420)
            .luma_bit_depth(vk::VideoComponentBitDepthFlagsKHR::TYPE_8)
            .chroma_bit_depth(vk::VideoComponentBitDepthFlagsKHR::TYPE_8)
            .push_next(&mut h264_profile);

        let mut decode_caps = vk::VideoDecodeCapabilitiesKHR::default();
        let mut h264_caps = vk::VideoDecodeH264CapabilitiesKHR::default();
        let mut caps = vk::VideoCapabilitiesKHR::default()
            .push_next(&mut decode_caps)
            .push_next(&mut h264_caps);
        let video_fp = instance_fn.fp();
        let caps_result = unsafe {
            (video_fp.get_physical_device_video_capabilities_khr)(physical, &profile, &mut caps)
        };
        if caps_result != vk::Result::SUCCESS {
            return Err(vk_err("video capabilities")(caps_result));
        }
        let bitstream_align = caps.min_bitstream_buffer_size_alignment;
        if !decode_caps
            .flags
            .contains(vk::VideoDecodeCapabilityFlagsKHR::DPB_AND_OUTPUT_COINCIDE)
            && !decode_caps
                .flags
                .contains(vk::VideoDecodeCapabilityFlagsKHR::DPB_AND_OUTPUT_DISTINCT)
        {
            return Err(be("device reports neither DPB/output layout capability"));
        }

        // Formats: one 2-plane 420 format serving both
        // DPB and output.
        let mut profile_list =
            vk::VideoProfileListInfoKHR::default().profiles(std::slice::from_ref(&profile));
        let format_info = vk::PhysicalDeviceVideoFormatInfoKHR::default()
            .image_usage(
                vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR
                    | vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR,
            )
            .push_next(&mut profile_list);
        let mut format_count = 0_u32;
        let count_result = unsafe {
            (video_fp.get_physical_device_video_format_properties_khr)(
                physical,
                &format_info,
                &mut format_count,
                std::ptr::null_mut(),
            )
        };
        if count_result != vk::Result::SUCCESS {
            return Err(vk_err("video format property count")(count_result));
        }
        let mut formats = vec![vk::VideoFormatPropertiesKHR::default(); format_count as usize];
        let props_result = unsafe {
            (video_fp.get_physical_device_video_format_properties_khr)(
                physical,
                &format_info,
                &mut format_count,
                formats.as_mut_ptr(),
            )
        };
        if props_result != vk::Result::SUCCESS {
            return Err(vk_err("video format properties")(props_result));
        }
        let format = formats
            .drain(..)
            .find(|f| {
                f.format == vk::Format::G8_B8R8_2PLANE_420_UNORM
                    && f.image_usage_flags.contains(
                        vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR
                            | vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR,
                    )
            })
            .map(|f| f.format)
            .ok_or_else(|| be("no G8_B8R8_2PLANE_420 format serves DPB + output"))?;

        let priorities = [1.0_f32];
        let queue_info = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family)
            .queue_priorities(&priorities);
        let ext_names: Vec<*const i8> = vec![
            vk::KHR_VIDEO_QUEUE_NAME.as_ptr(),
            vk::KHR_VIDEO_DECODE_QUEUE_NAME.as_ptr(),
            vk::KHR_VIDEO_DECODE_H264_NAME.as_ptr(),
            vk::KHR_SYNCHRONIZATION2_NAME.as_ptr(),
            vk::KHR_VIDEO_MAINTENANCE1_NAME.as_ptr(),
        ];
        let mut maintenance1_features =
            vk::PhysicalDeviceVideoMaintenance1FeaturesKHR::default().video_maintenance1(true);
        let mut sync2_features =
            vk::PhysicalDeviceSynchronization2Features::default().synchronization2(true);
        sync2_features.p_next = &mut maintenance1_features as *mut _ as *mut std::ffi::c_void;
        let device = unsafe {
            instance.create_device(
                physical,
                &vk::DeviceCreateInfo::default()
                    .queue_create_infos(std::slice::from_ref(&queue_info))
                    .enabled_extension_names(&ext_names)
                    .push_next(&mut sync2_features),
                None,
            )
        }
        .map_err(vk_err("create decode device"))?;
        let video = ash::khr::video_queue::Device::new(&instance, &device);
        let decode = ash::khr::video_decode_queue::Device::new(&instance, &device);
        let queue = unsafe { device.get_device_queue(queue_family, 0) };
        let mem_props = unsafe { instance.get_physical_device_memory_properties(physical) };

        // Session. (ash 0.38 wraps none of the video
        // device calls; everything goes through the
        // raw function pointers.)
        let vfp = video.fp();
        let mut header_version = vk::ExtensionProperties::default();
        {
            let src = c"VK_STD_vulkan_video_codec_h264_decode";
            for (i, b) in src.to_bytes_with_nul().iter().enumerate() {
                header_version.extension_name[i] = *b as i8;
            }
            header_version.spec_version = vk::make_api_version(0, 1, 0, 0);
        }
        let session_info = vk::VideoSessionCreateInfoKHR::default()
            .queue_family_index(queue_family)
            .video_profile(&profile)
            .picture_format(format)
            .max_coded_extent(vk::Extent2D { width, height })
            .reference_picture_format(format)
            .max_dpb_slots(max_slots)
            .max_active_reference_pictures(max_slots)
            .std_header_version(&header_version);
        let mut session = vk::VideoSessionKHR::null();
        let r = unsafe {
            (vfp.create_video_session_khr)(
                device.handle(),
                &session_info,
                std::ptr::null(),
                &mut session,
            )
        };
        if r != vk::Result::SUCCESS {
            return Err(vk_err("create video session")(r));
        }
        let mut req_count = 0_u32;
        let r = unsafe {
            (vfp.get_video_session_memory_requirements_khr)(
                device.handle(),
                session,
                &mut req_count,
                std::ptr::null_mut(),
            )
        };
        if r != vk::Result::SUCCESS {
            return Err(vk_err("session memory requirement count")(r));
        }
        let mut requirements =
            vec![vk::VideoSessionMemoryRequirementsKHR::default(); req_count as usize];
        let r = unsafe {
            (vfp.get_video_session_memory_requirements_khr)(
                device.handle(),
                session,
                &mut req_count,
                requirements.as_mut_ptr(),
            )
        };
        if r != vk::Result::SUCCESS {
            return Err(vk_err("session memory requirements")(r));
        }
        let mut session_memory = Vec::new();
        let mut binds = Vec::new();
        for req in &requirements {
            let type_index = find_memory_type(
                &mem_props,
                req.memory_requirements.memory_type_bits,
                vk::MemoryPropertyFlags::empty(),
            )?;
            let memory = unsafe {
                device.allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.memory_requirements.size)
                        .memory_type_index(type_index),
                    None,
                )
            }
            .map_err(vk_err("allocate session memory"))?;
            session_memory.push(memory);
            binds.push(
                vk::BindVideoSessionMemoryInfoKHR::default()
                    .memory_bind_index(req.memory_bind_index)
                    .memory(memory)
                    .memory_offset(0)
                    .memory_size(req.memory_requirements.size),
            );
        }
        let r = unsafe {
            (vfp.bind_video_session_memory_khr)(
                device.handle(),
                session,
                binds.len() as u32,
                binds.as_ptr(),
            )
        };
        if r != vk::Result::SUCCESS {
            return Err(vk_err("bind session memory")(r));
        }

        // Session parameters from every parsed set.
        let sps_bundles: Vec<SpsBundle> = stream.sps.iter().flatten().map(sps_bundle).collect();
        let pps_bundles: Vec<PpsBundle> = stream.pps.iter().flatten().map(pps_bundle).collect();
        let std_sps_list: Vec<vk::native::StdVideoH264SequenceParameterSet> =
            sps_bundles.iter().map(|b| b.std).collect();
        let std_pps_list: Vec<vk::native::StdVideoH264PictureParameterSet> =
            pps_bundles.iter().map(|b| b.std).collect();
        let add_info = vk::VideoDecodeH264SessionParametersAddInfoKHR::default()
            .std_sp_ss(&std_sps_list)
            .std_pp_ss(&std_pps_list);
        let mut h264_params = vk::VideoDecodeH264SessionParametersCreateInfoKHR::default()
            .max_std_sps_count(std_sps_list.len() as u32)
            .max_std_pps_count(std_pps_list.len() as u32)
            .parameters_add_info(&add_info);
        let params_info = vk::VideoSessionParametersCreateInfoKHR::default()
            .video_session(session)
            .push_next(&mut h264_params);
        let mut params = vk::VideoSessionParametersKHR::null();
        let r = unsafe {
            (vfp.create_video_session_parameters_khr)(
                device.handle(),
                &params_info,
                std::ptr::null(),
                &mut params,
            )
        };
        if r != vk::Result::SUCCESS {
            return Err(vk_err("create session parameters")(r));
        }

        // Images: one per DPB slot + one scratch output
        // for non-reference pictures.
        let make_image = |usage: vk::ImageUsageFlags| -> Result<ImageRes, RenderError> {
            let image = unsafe {
                device.create_image(
                    &vk::ImageCreateInfo::default()
                        .flags(vk::ImageCreateFlags::VIDEO_PROFILE_INDEPENDENT_KHR)
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(format)
                        .extent(vk::Extent3D {
                            width,
                            height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(usage)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
            }
            .map_err(vk_err("create decode image"))?;
            let reqs = unsafe { device.get_image_memory_requirements(image) };
            let type_index = find_memory_type(
                &mem_props,
                reqs.memory_type_bits,
                vk::MemoryPropertyFlags::empty(),
            )?;
            let memory = unsafe {
                device.allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(reqs.size)
                        .memory_type_index(type_index),
                    None,
                )
            }
            .map_err(vk_err("allocate decode image"))?;
            unsafe { device.bind_image_memory(image, memory, 0) }
                .map_err(vk_err("bind decode image"))?;
            let view = unsafe {
                device.create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: vk::ImageAspectFlags::COLOR,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 1,
                        }),
                    None,
                )
            }
            .map_err(vk_err("create decode image view"))?;
            Ok(ImageRes {
                image,
                memory,
                view,
            })
        };
        let mut slot_images = Vec::new();
        for _ in 0..max_slots {
            slot_images.push(make_image(
                vk::ImageUsageFlags::VIDEO_DECODE_DPB_KHR
                    | vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR
                    | vk::ImageUsageFlags::TRANSFER_SRC,
            )?);
        }
        let scratch = make_image(
            vk::ImageUsageFlags::VIDEO_DECODE_DST_KHR | vk::ImageUsageFlags::TRANSFER_SRC,
        )?;

        // Buffers: bitstream in, NV12 readback out.
        let max_au_bytes = stream
            .access_units
            .iter()
            .map(|au| au.data.len())
            .max()
            .unwrap_or(0);
        let make_buffer = |size: u64,
                           usage: vk::BufferUsageFlags,
                           want: vk::MemoryPropertyFlags|
         -> Result<(vk::Buffer, vk::DeviceMemory, *mut u8), RenderError> {
            let buffer = unsafe {
                device.create_buffer(
                    &vk::BufferCreateInfo::default()
                        .flags(vk::BufferCreateFlags::VIDEO_PROFILE_INDEPENDENT_KHR)
                        .size(size)
                        .usage(usage)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
            }
            .map_err(vk_err("create decode buffer"))?;
            let reqs = unsafe { device.get_buffer_memory_requirements(buffer) };
            let type_index = find_memory_type(&mem_props, reqs.memory_type_bits, want)?;
            let memory = unsafe {
                device.allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(reqs.size)
                        .memory_type_index(type_index),
                    None,
                )
            }
            .map_err(vk_err("allocate decode buffer"))?;
            unsafe { device.bind_buffer_memory(buffer, memory, 0) }
                .map_err(vk_err("bind decode buffer"))?;
            let ptr = unsafe { device.map_memory(memory, 0, size, vk::MemoryMapFlags::empty()) }
                .map_err(vk_err("map decode buffer"))? as *mut u8;
            Ok((buffer, memory, ptr))
        };
        let (bitstream, bitstream_memory, bitstream_ptr) = make_buffer(
            (max_au_bytes as u64)
                .max(1)
                .next_multiple_of(bitstream_align.max(1)),
            vk::BufferUsageFlags::VIDEO_DECODE_SRC_KHR,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        let frame_bytes = (width * height * 3 / 2) as u64;
        let (readback, readback_memory, readback_ptr) = make_buffer(
            frame_bytes,
            vk::BufferUsageFlags::TRANSFER_DST,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;

        let pool = unsafe {
            device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(queue_family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
        }
        .map_err(vk_err("create decode command pool"))?;
        let fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }
            .map_err(vk_err("create decode fence"))?;

        let mut decoder = VideoDecoder {
            _entry: entry,
            instance,
            device,
            video,
            decode,
            device_name,
            queue,
            session,
            session_memory,
            params,
            width,
            height,
            slot_images,
            slot_info: (0..max_slots).map(|_| None).collect(),
            slot_layouts: (0..max_slots).map(|_| vk::ImageLayout::UNDEFINED).collect(),
            slot_owner: (0..max_slots).map(|_| None).collect(),
            au_slots: Vec::new(),
            au_frame_nums: Vec::new(),
            scratch,
            scratch_layout: vk::ImageLayout::UNDEFINED,
            bitstream,
            bitstream_align,
            bitstream_memory,
            bitstream_ptr,
            readback,
            readback_memory,
            readback_ptr,
            pool,
            fence,
        };
        decoder.reset_session()?;
        Ok(decoder)
    }

    /// Put the session into its initialized state:
    /// a begin/control(RESET)/end scope with no
    /// reference slots, recorded once before the
    /// first decode (VUID-vkCmdDecodeVideoKHR-
    /// None-07011 — the driver tolerates skipping
    /// it; the spec does not).
    fn reset_session(&mut self) -> Result<(), RenderError> {
        let cmd = unsafe {
            self.device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
        }
        .map_err(vk_err("allocate reset command buffer"))?[0];
        unsafe {
            self.device.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
        }
        .map_err(vk_err("begin reset command buffer"))?;
        let begin_info = vk::VideoBeginCodingInfoKHR::default()
            .video_session(self.session)
            .video_session_parameters(self.params);
        unsafe {
            (self.video.fp().cmd_begin_video_coding_khr)(cmd, &begin_info);
            (self.video.fp().cmd_control_video_coding_khr)(
                cmd,
                &vk::VideoCodingControlInfoKHR::default()
                    .flags(vk::VideoCodingControlFlagsKHR::RESET),
            );
            (self.video.fp().cmd_end_video_coding_khr)(cmd, &vk::VideoEndCodingInfoKHR::default());
            self.device.end_command_buffer(cmd)
        }
        .map_err(vk_err("record session reset"))?;
        let submits = [vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&cmd))];
        unsafe { self.device.queue_submit(self.queue, &submits, self.fence) }
            .map_err(vk_err("submit session reset"))?;
        unsafe { self.device.wait_for_fences(&[self.fence], true, u64::MAX) }
            .map_err(vk_err("wait reset fence"))?;
        unsafe { self.device.reset_fences(&[self.fence]) }
            .map_err(vk_err("reset fence after session reset"))?;
        unsafe {
            self.device
                .reset_command_pool(self.pool, vk::CommandPoolResetFlags::empty())
        }
        .map_err(vk_err("reset pool after session reset"))?;
        Ok(())
    }

    /// Decode one access unit; returns its NV12
    /// readback.
    pub fn decode(&mut self, au: &AccessUnit) -> Result<DecodedFrame, RenderError> {
        let picture = &au.picture;
        while self.au_slots.len() <= picture.au_index {
            self.au_slots.push(None);
            self.au_frame_nums.push(0);
        }
        // An IDR picture empties the DPB (spec 8.2.5):
        // every prior slot frees before this picture's
        // own setup.
        if picture.is_idr {
            for slot in 0..self.slot_owner.len() {
                if let Some(owner) = self.slot_owner[slot].take() {
                    self.au_slots[owner] = None;
                }
                self.slot_info[slot] = None;
            }
        }
        // Resolve this picture's references (prior AU
        // indices from the parser) to DPB slots.
        let mut ref_slot_idx: Vec<u32> = Vec::new();
        for &ref_au in &picture.references {
            let slot = self
                .au_slots
                .get(ref_au)
                .copied()
                .flatten()
                .ok_or_else(|| {
                    be(format!(
                        "AU {} references AU {ref_au}, whose DPB                          slot is gone",
                        picture.au_index
                    ))
                })?;
            ref_slot_idx.push(slot);
        }
        // Allocate the setup slot for a reference
        // picture: a free slot, else the oldest
        // (smallest frame_num) slot this picture does
        // not reference — the sliding-window mirror.
        let setup_slot = if picture.is_reference {
            let slot = self.alloc_slot(&ref_slot_idx, picture)?;
            self.au_slots[picture.au_index] = Some(slot);
            self.au_frame_nums[picture.au_index] = picture.frame_num;
            Some(slot)
        } else {
            None
        };

        // Upload the access unit's bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(au.data.as_ptr(), self.bitstream_ptr, au.data.len());
        }
        let (target_image, target_view) = match setup_slot {
            Some(slot) => {
                let res = &self.slot_images[slot as usize];
                (res.image, res.view)
            }
            None => (self.scratch.image, self.scratch.view),
        };

        // The std picture info, built here from the
        // parser's resolved picture.
        let mut pic_flags =
            unsafe { std::mem::zeroed::<vk::native::StdVideoDecodeH264PictureInfoFlags>() };
        pic_flags.set_IdrPicFlag(u32::from(picture.is_idr));
        pic_flags.set_is_reference(u32::from(picture.is_reference));
        pic_flags.set_is_intra(u32::from(picture.is_intra));
        let std_pic = vk::native::StdVideoDecodeH264PictureInfo {
            flags: pic_flags,
            seq_parameter_set_id: picture.sps_id as u8,
            pic_parameter_set_id: picture.pps_id as u8,
            reserved1: 0,
            reserved2: 0,
            frame_num: picture.frame_num,
            idr_pic_id: picture.idr_pic_id,
            PicOrderCnt: [picture.poc, picture.poc],
        };
        let mut pic_info = vk::VideoDecodeH264PictureInfoKHR::default()
            .std_picture_info(&std_pic)
            .slice_offsets(&au.slice_offsets);
        let mut dpb_setup: Option<vk::VideoDecodeH264DpbSlotInfoKHR<'_>> = None;
        let mut setup_ref_info;
        if setup_slot.is_some() {
            setup_ref_info = std_ref_info(picture);
            dpb_setup = Some(
                vk::VideoDecodeH264DpbSlotInfoKHR::default().std_reference_info(&setup_ref_info),
            );
        }

        // Reference slots (views + stored std infos).
        // Picture resources are owned in a Vec; the
        // slot infos reference them. The DPB slot
        // infos are chained by direct p_next writes
        // after both Vecs are built: chaining through
        // push_next inside the build loop borrows the
        // Vecs mutably while earlier elements are
        // still referenced.
        let resource_for = |view: vk::ImageView| {
            vk::VideoPictureResourceInfoKHR::default()
                .coded_offset(vk::Offset2D { x: 0, y: 0 })
                .coded_extent(vk::Extent2D {
                    width: self.width,
                    height: self.height,
                })
                .base_array_layer(0)
                .image_view_binding(view)
        };
        let mut ref_std: Vec<vk::native::StdVideoDecodeH264ReferenceInfo> = Vec::new();
        let mut ref_resources: Vec<vk::VideoPictureResourceInfoKHR<'_>> = Vec::new();
        for &slot in &ref_slot_idx {
            let info = self.slot_info[slot as usize].ok_or_else(|| {
                be(format!(
                    "AU {} references DPB slot {slot} that was never set up",
                    picture.au_index
                ))
            })?;
            ref_std.push(info);
            ref_resources.push(resource_for(self.slot_images[slot as usize].view));
        }
        let mut ref_infos: Vec<vk::VideoDecodeH264DpbSlotInfoKHR<'_>> = ref_std
            .iter()
            .map(|info| vk::VideoDecodeH264DpbSlotInfoKHR::default().std_reference_info(info))
            .collect();
        let mut ref_slots: Vec<vk::VideoReferenceSlotInfoKHR<'_>> = Vec::new();
        for (i, &slot) in ref_slot_idx.iter().enumerate() {
            ref_slots.push(
                vk::VideoReferenceSlotInfoKHR::default()
                    .slot_index(slot as i32)
                    .picture_resource(&ref_resources[i]),
            );
            ref_slots[i].p_next = &mut ref_infos[i] as *mut _ as *mut std::ffi::c_void;
        }

        let setup_resource = resource_for(target_view);
        let mut setup_slot_info = setup_slot.map(|slot| {
            vk::VideoReferenceSlotInfoKHR::default()
                .slot_index(slot as i32)
                .picture_resource(&setup_resource)
        });
        if let (Some(info), Some(dpb)) = (&mut setup_slot_info, &mut dpb_setup) {
            info.p_next = dpb as *mut _ as *mut std::ffi::c_void;
        }

        let dst_resource = resource_for(target_view);
        let decode_info = vk::VideoDecodeInfoKHR::default()
            .src_buffer(self.bitstream)
            .src_buffer_offset(0)
            .src_buffer_range((au.data.len() as u64).next_multiple_of(self.bitstream_align.max(1)))
            .dst_picture_resource(dst_resource)
            .reference_slots(&ref_slots)
            .push_next(&mut pic_info);
        let decode_info = match &setup_slot_info {
            Some(info) => decode_info.setup_reference_slot(info),
            None => decode_info,
        };

        let begin_info = vk::VideoBeginCodingInfoKHR::default()
            .video_session(self.session)
            .video_session_parameters(self.params)
            .reference_slots(&ref_slots);

        let cmd = unsafe {
            self.device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
        }
        .map_err(vk_err("allocate decode command buffer"))?[0];
        unsafe {
            self.device.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
        }
        .map_err(vk_err("begin decode command buffer"))?;

        // Layout transitions: target and reference
        // slots into their video layouts. Tracked
        // layouts keep a reference picture's contents
        // intact: UNDEFINED is claimed only for an
        // image that has never held a picture.
        let full_range = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let target_old_layout = match setup_slot {
            Some(slot) => self.slot_layouts[slot as usize],
            None => self.scratch_layout,
        };
        let mut barriers: Vec<vk::ImageMemoryBarrier2<'_>> = Vec::new();
        barriers.push(
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(vk::PipelineStageFlags2::VIDEO_DECODE_KHR)
                .dst_access_mask(vk::AccessFlags2::VIDEO_DECODE_WRITE_KHR)
                .old_layout(target_old_layout)
                .new_layout(if setup_slot.is_some() {
                    vk::ImageLayout::VIDEO_DECODE_DPB_KHR
                } else {
                    vk::ImageLayout::VIDEO_DECODE_DST_KHR
                })
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(target_image)
                .subresource_range(full_range),
        );
        for &slot in &ref_slot_idx {
            if self.slot_layouts[slot as usize] == vk::ImageLayout::VIDEO_DECODE_DPB_KHR {
                continue;
            }
            barriers.push(
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                    .src_access_mask(vk::AccessFlags2::empty())
                    .dst_stage_mask(vk::PipelineStageFlags2::VIDEO_DECODE_KHR)
                    .dst_access_mask(vk::AccessFlags2::VIDEO_DECODE_READ_KHR)
                    .old_layout(self.slot_layouts[slot as usize])
                    .new_layout(vk::ImageLayout::VIDEO_DECODE_DPB_KHR)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(self.slot_images[slot as usize].image)
                    .subresource_range(full_range),
            );
            self.slot_layouts[slot as usize] = vk::ImageLayout::VIDEO_DECODE_DPB_KHR;
        }
        unsafe {
            self.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barriers),
            );
        }

        unsafe {
            (self.video.fp().cmd_begin_video_coding_khr)(cmd, &begin_info);
            (self.decode.fp().cmd_decode_video_khr)(cmd, &decode_info);
            (self.video.fp().cmd_end_video_coding_khr)(cmd, &vk::VideoEndCodingInfoKHR::default());
        }

        // Copy the decoded picture out, plane by
        // plane, tightly packed.
        let out_barrier = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::VIDEO_DECODE_KHR)
            .src_access_mask(vk::AccessFlags2::VIDEO_DECODE_WRITE_KHR)
            .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
            .old_layout(if setup_slot.is_some() {
                vk::ImageLayout::VIDEO_DECODE_DPB_KHR
            } else {
                vk::ImageLayout::VIDEO_DECODE_DST_KHR
            })
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(target_image)
            .subresource_range(full_range);
        unsafe {
            self.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&out_barrier)),
            );
        }
        let (w, h) = (self.width, self.height);
        let copies = [
            vk::BufferImageCopy::default()
                .buffer_offset(0)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::PLANE_0,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
                .image_extent(vk::Extent3D {
                    width: w,
                    height: h,
                    depth: 1,
                }),
            vk::BufferImageCopy::default()
                .buffer_offset((w * h) as u64)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::PLANE_1,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
                .image_extent(vk::Extent3D {
                    width: w / 2,
                    height: h / 2,
                    depth: 1,
                }),
        ];
        unsafe {
            self.device.cmd_copy_image_to_buffer(
                cmd,
                target_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                self.readback,
                &copies,
            );
            self.device.end_command_buffer(cmd)
        }
        .map_err(vk_err("record decode commands"))?;

        let submits = [vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&cmd))];
        unsafe { self.device.queue_submit(self.queue, &submits, self.fence) }
            .map_err(vk_err("submit decode"))?;
        unsafe { self.device.wait_for_fences(&[self.fence], true, u64::MAX) }
            .map_err(vk_err("wait decode fence"))?;
        unsafe { self.device.reset_fences(&[self.fence]) }.map_err(vk_err("reset decode fence"))?;
        unsafe {
            self.device
                .reset_command_pool(self.pool, vk::CommandPoolResetFlags::empty())
        }
        .map_err(vk_err("reset decode pool"))?;

        match setup_slot {
            Some(slot) => {
                self.slot_info[slot as usize] = Some(std_ref_info(picture));
                self.slot_layouts[slot as usize] = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
            }
            None => {
                self.scratch_layout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
            }
        }
        let frame_bytes = (w * h * 3 / 2) as usize;
        let nv12 = unsafe { std::slice::from_raw_parts(self.readback_ptr, frame_bytes) }.to_vec();
        Ok(DecodedFrame {
            au_index: picture.au_index,
            poc: picture.poc,
            nv12,
        })
    }

    /// Pick the DPB slot a new reference picture
    /// occupies: a free slot, else the oldest
    /// (smallest frame_num) slot this picture does
    /// not reference.
    fn alloc_slot(&mut self, in_use: &[u32], picture: &Picture) -> Result<u32, RenderError> {
        for (i, owner) in self.slot_owner.iter().enumerate() {
            if owner.is_none() {
                self.slot_owner[i] = Some(picture.au_index);
                return Ok(i as u32);
            }
        }
        let mut best: Option<u32> = None;
        let mut best_frame = u16::MAX;
        for (i, owner) in self.slot_owner.iter().enumerate() {
            let slot = i as u32;
            if in_use.contains(&slot) {
                continue;
            }
            let owner_au = owner.expect("slots are full here");
            let fnum = self.au_frame_nums[owner_au];
            if fnum < best_frame {
                best_frame = fnum;
                best = Some(slot);
            }
        }
        let slot = best.ok_or_else(|| be("no DPB slot available for a new reference picture"))?;
        let evicted = self.slot_owner[slot as usize].expect("the eviction candidate is owned");
        self.au_slots[evicted] = None;
        self.slot_owner[slot as usize] = Some(picture.au_index);
        Ok(slot)
    }
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_fence(self.fence, None);
            self.device.destroy_command_pool(self.pool, None);
            self.device.destroy_buffer(self.bitstream, None);
            self.device.free_memory(self.bitstream_memory, None);
            self.device.destroy_buffer(self.readback, None);
            self.device.free_memory(self.readback_memory, None);
            for res in self.slot_images.drain(..) {
                self.device.destroy_image_view(res.view, None);
                self.device.destroy_image(res.image, None);
                self.device.free_memory(res.memory, None);
            }
            self.device.destroy_image_view(self.scratch.view, None);
            self.device.destroy_image(self.scratch.image, None);
            self.device.free_memory(self.scratch.memory, None);
            (self.video.fp().destroy_video_session_parameters_khr)(
                self.device.handle(),
                self.params,
                std::ptr::null(),
            );
            (self.video.fp().destroy_video_session_khr)(
                self.device.handle(),
                self.session,
                std::ptr::null(),
            );
            for memory in self.session_memory.drain(..) {
                self.device.free_memory(memory, None);
            }
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}
