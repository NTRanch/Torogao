//! Minimal, bounded FFI over the system FFmpeg libraries for
//! sequential video decode to packed RGB24 — the same decode stack
//! OpenCV's `VideoCapture` drives (libavformat demux + libavcodec
//! H.264 decode + libswscale colour conversion with SWS_BICUBIC,
//! the settings under which decoded frames were verified
//! byte-identical to `cv2`'s on the differential corpus).
//!
//! Struct field offsets below were measured from the installed
//! headers (libavformat/libavcodec 63, libavutil 61, libswscale 10;
//! FFmpeg 9.1) with an offsetof probe at lane time; they are
//! asserted at open time against the stream's own reported values
//! where a cross-check exists (frame dimensions vs codec
//! parameters). All `unsafe` in the crate's decode half lives in
//! this module, behind RAII handles.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr;

use crate::{EstimateError, Result};

const AVMEDIA_TYPE_VIDEO: c_int = 0;
const AV_PIX_FMT_RGB24: c_int = 2;
const SWS_BICUBIC: c_int = 4;
const AVERROR_EAGAIN: c_int = -11;
const AVERROR_EOF: c_int = -541478725;

// AVFormatContext field offsets (measured).
const FMT_NB_STREAMS: usize = 44;
const FMT_STREAMS: usize = 48;
// AVStream field offsets (measured).
const ST_CODECPAR: usize = 16;
const ST_NB_FRAMES: usize = 56;
const ST_AVG_FRAME_RATE: usize = 88;
const ST_R_FRAME_RATE: usize = 204;
// AVCodecParameters field offsets (measured).
const PAR_CODEC_ID: usize = 4;
const PAR_WIDTH: usize = 72;
const PAR_HEIGHT: usize = 76;
// AVFrame field offsets (measured).
const FR_DATA: usize = 0;
const FR_LINESIZE: usize = 64;
const FR_WIDTH: usize = 104;
const FR_HEIGHT: usize = 108;
const FR_FORMAT: usize = 116;
// AVPacket field offsets (measured).
const PKT_STREAM_INDEX: usize = 36;

#[repr(C)]
#[derive(Clone, Copy)]
struct AvRational {
    num: c_int,
    den: c_int,
}

enum AVFormatContext {}
enum AVCodecContext {}
enum AVCodec {}
enum AVStream {}
enum AVFrame {}
enum AVPacket {}
enum SwsContext {}

unsafe extern "C" {
    fn avformat_open_input(
        ps: *mut *mut AVFormatContext,
        url: *const c_char,
        fmt: *mut c_void,
        opts: *mut c_void,
    ) -> c_int;
    fn avformat_find_stream_info(ic: *mut AVFormatContext, opts: *mut c_void) -> c_int;
    fn avformat_close_input(s: *mut *mut AVFormatContext);
    fn av_find_best_stream(
        ic: *mut AVFormatContext,
        kind: c_int,
        wanted: c_int,
        related: c_int,
        decoder_ret: *mut *const AVCodec,
        flags: c_int,
    ) -> c_int;
    fn avcodec_find_decoder(id: c_int) -> *const AVCodec;
    fn avcodec_alloc_context3(codec: *const AVCodec) -> *mut AVCodecContext;
    fn avcodec_parameters_to_context(codec: *mut AVCodecContext, par: *const c_void) -> c_int;
    fn avcodec_open2(avctx: *mut AVCodecContext, codec: *const AVCodec, opts: *mut c_void)
    -> c_int;
    fn avcodec_free_context(avctx: *mut *mut AVCodecContext);
    fn avcodec_send_packet(avctx: *mut AVCodecContext, pkt: *const AVPacket) -> c_int;
    fn avcodec_receive_frame(avctx: *mut AVCodecContext, frame: *mut AVFrame) -> c_int;
    fn av_read_frame(s: *mut AVFormatContext, pkt: *mut AVPacket) -> c_int;
    fn av_packet_alloc() -> *mut AVPacket;
    fn av_packet_unref(pkt: *mut AVPacket);
    fn av_packet_free(pkt: *mut *mut AVPacket);
    fn av_frame_alloc() -> *mut AVFrame;
    fn av_frame_unref(frame: *mut AVFrame);
    fn av_frame_free(frame: *mut *mut AVFrame);
    fn sws_getContext(
        src_w: c_int,
        src_h: c_int,
        src_fmt: c_int,
        dst_w: c_int,
        dst_h: c_int,
        dst_fmt: c_int,
        flags: c_int,
        src_filter: *mut c_void,
        dst_filter: *mut c_void,
        param: *const f64,
    ) -> *mut SwsContext;
    fn sws_scale(
        c: *mut SwsContext,
        src_slice: *const *const u8,
        src_stride: *const c_int,
        src_slice_y: c_int,
        src_slice_h: c_int,
        dst: *const *mut u8,
        dst_stride: *const c_int,
    ) -> c_int;
    fn sws_freeContext(ctx: *mut SwsContext);
}

unsafe fn read_at<T: Copy>(base: *const u8, off: usize) -> T {
    unsafe { ptr::read_unaligned(base.add(off) as *const T) }
}

/// Video-level properties, mirroring what OpenCV's `VideoCapture`
/// reported to the Python estimator.
#[derive(Debug, Clone, Copy)]
pub struct VideoInfo {
    pub fps: f64,
    pub frame_count: i64,
    pub width: i32,
    pub height: i32,
}

/// Sequential RGB24 frame reader over one video file.
pub struct VideoReader {
    fmt: *mut AVFormatContext,
    codec: *mut AVCodecContext,
    pkt: *mut AVPacket,
    frame: *mut AVFrame,
    sws: *mut SwsContext,
    stream_index: c_int,
    pub info: VideoInfo,
    /// A packet is loaded in `pkt` and not yet accepted by the decoder.
    have_pkt: bool,
    /// The NULL flush packet has been sent.
    flushed: bool,
}

impl VideoReader {
    pub fn open(path: &Path) -> Result<VideoReader> {
        let c_path = CString::new(path.as_os_str().to_string_lossy().as_bytes())
            .map_err(|_| EstimateError::CannotOpen(path.display().to_string()))?;
        unsafe {
            let mut fmt: *mut AVFormatContext = ptr::null_mut();
            if avformat_open_input(&mut fmt, c_path.as_ptr(), ptr::null_mut(), ptr::null_mut()) < 0
            {
                return Err(EstimateError::CannotOpen(path.display().to_string()));
            }
            let guard = FmtGuard(fmt);
            if avformat_find_stream_info(fmt, ptr::null_mut()) < 0 {
                return Err(EstimateError::Native(
                    "avformat_find_stream_info failed".into(),
                ));
            }
            let idx = av_find_best_stream(fmt, AVMEDIA_TYPE_VIDEO, -1, -1, ptr::null_mut(), 0);
            if idx < 0 {
                return Err(EstimateError::Native("no video stream".into()));
            }
            let nb_streams = read_at::<u32>(fmt as *const u8, FMT_NB_STREAMS) as usize;
            if (idx as usize) >= nb_streams {
                return Err(EstimateError::Native(
                    "video stream index out of range".into(),
                ));
            }
            let streams = read_at::<*const *mut AVStream>(fmt as *const u8, FMT_STREAMS);
            let stream = *streams.add(idx as usize);
            let codecpar = read_at::<*const c_void>(stream as *const u8, ST_CODECPAR);
            let codec_id = read_at::<c_int>(codecpar as *const u8, PAR_CODEC_ID);
            let width = read_at::<c_int>(codecpar as *const u8, PAR_WIDTH);
            let height = read_at::<c_int>(codecpar as *const u8, PAR_HEIGHT);
            let nb_frames = read_at::<i64>(stream as *const u8, ST_NB_FRAMES);
            let avg = read_at::<AvRational>(stream as *const u8, ST_AVG_FRAME_RATE);
            let rfr = read_at::<AvRational>(stream as *const u8, ST_R_FRAME_RATE);
            let fps = if avg.num > 0 && avg.den > 0 {
                avg.num as f64 / avg.den as f64
            } else {
                rfr.num as f64 / rfr.den as f64
            };
            let decoder = avcodec_find_decoder(codec_id);
            if decoder.is_null() {
                return Err(EstimateError::Native(format!(
                    "no decoder for codec id {codec_id}"
                )));
            }
            let codec = avcodec_alloc_context3(decoder);
            if codec.is_null() {
                return Err(EstimateError::Native(
                    "avcodec_alloc_context3 failed".into(),
                ));
            }
            let mut codec_guard = CodecGuard(codec);
            if avcodec_parameters_to_context(codec, codecpar) < 0 {
                return Err(EstimateError::Native(
                    "avcodec_parameters_to_context failed".into(),
                ));
            }
            if avcodec_open2(codec, decoder, ptr::null_mut()) < 0 {
                return Err(EstimateError::Native("avcodec_open2 failed".into()));
            }
            let pkt = av_packet_alloc();
            let frame = av_frame_alloc();
            if pkt.is_null() || frame.is_null() {
                return Err(EstimateError::Native("av alloc failed".into()));
            }
            let fmt = guard.0;
            std::mem::forget(guard);
            codec_guard.0 = ptr::null_mut();
            std::mem::forget(codec_guard);
            Ok(VideoReader {
                fmt,
                codec,
                pkt,
                frame,
                sws: ptr::null_mut(),
                stream_index: idx,
                info: VideoInfo {
                    fps,
                    frame_count: nb_frames,
                    width,
                    height,
                },
                have_pkt: false,
                flushed: false,
            })
        }
    }

    /// Next frame as packed RGB24 bytes (width*height*3), in
    /// presentation order; `None` at end of stream.
    pub fn next_rgb(&mut self) -> Result<Option<Vec<u8>>> {
        unsafe {
            loop {
                let rc = avcodec_receive_frame(self.codec, self.frame);
                if rc == 0 {
                    let out = self.convert_frame()?;
                    av_frame_unref(self.frame);
                    return Ok(Some(out));
                }
                if rc == AVERROR_EOF {
                    return Ok(None);
                }
                if rc != AVERROR_EAGAIN {
                    return Err(EstimateError::Native(format!(
                        "avcodec_receive_frame failed: {rc}"
                    )));
                }
                // EAGAIN: the decoder needs more input.
                if self.have_pkt {
                    let rc = avcodec_send_packet(self.codec, self.pkt);
                    if rc == 0 {
                        av_packet_unref(self.pkt);
                        self.have_pkt = false;
                        continue;
                    }
                    if rc == AVERROR_EAGAIN {
                        // Contract violation (receive also said
                        // EAGAIN); fail rather than spin.
                        return Err(EstimateError::Native(
                            "decoder send/receive both EAGAIN".into(),
                        ));
                    }
                    return Err(EstimateError::Native(format!(
                        "avcodec_send_packet failed: {rc}"
                    )));
                }
                if self.flushed {
                    // Flush sent but receive never said EOF: treat
                    // as end (defensive; does not occur for the
                    // supported codecs).
                    return Ok(None);
                }
                let rc = av_read_frame(self.fmt, self.pkt);
                if rc < 0 {
                    // End of packets: flush the decoder.
                    let rc = avcodec_send_packet(self.codec, ptr::null());
                    if rc < 0 && rc != AVERROR_EOF {
                        return Err(EstimateError::Native(format!(
                            "avcodec_send_packet(flush) failed: {rc}"
                        )));
                    }
                    self.flushed = true;
                    continue;
                }
                let pkt_stream = read_at::<c_int>(self.pkt as *const u8, PKT_STREAM_INDEX);
                if pkt_stream == self.stream_index {
                    self.have_pkt = true;
                } else {
                    av_packet_unref(self.pkt);
                }
            }
        }
    }

    unsafe fn convert_frame(&mut self) -> Result<Vec<u8>> {
        let f = self.frame as *const u8;
        let w = unsafe { read_at::<c_int>(f, FR_WIDTH) };
        let h = unsafe { read_at::<c_int>(f, FR_HEIGHT) };
        if w != self.info.width || h != self.info.height {
            return Err(EstimateError::Native(format!(
                "frame size {w}x{h} != stream {}x{}",
                self.info.width, self.info.height
            )));
        }
        let src_fmt = unsafe { read_at::<c_int>(f, FR_FORMAT) };
        if self.sws.is_null() {
            self.sws = unsafe {
                sws_getContext(
                    w,
                    h,
                    src_fmt,
                    w,
                    h,
                    AV_PIX_FMT_RGB24,
                    SWS_BICUBIC,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                )
            };
            if self.sws.is_null() {
                return Err(EstimateError::Native("sws_getContext failed".into()));
            }
        }
        let mut out = vec![0u8; (w * h * 3) as usize];
        let dst_data: [*mut u8; 4] = [
            out.as_mut_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        ];
        let dst_stride: [c_int; 4] = [w * 3, 0, 0, 0];
        let src_data = unsafe { (self.frame as *const u8).add(FR_DATA) } as *const *const u8;
        let src_stride = unsafe { (self.frame as *const u8).add(FR_LINESIZE) } as *const c_int;
        let scaled = unsafe {
            sws_scale(
                self.sws,
                src_data,
                src_stride,
                0,
                h,
                dst_data.as_ptr(),
                dst_stride.as_ptr(),
            )
        };
        if scaled != h {
            return Err(EstimateError::Native(format!(
                "sws_scale returned {scaled}, expected {h}"
            )));
        }
        Ok(out)
    }
}

struct FmtGuard(*mut AVFormatContext);
impl Drop for FmtGuard {
    fn drop(&mut self) {
        unsafe { avformat_close_input(&mut self.0) }
    }
}
struct CodecGuard(*mut AVCodecContext);
impl Drop for CodecGuard {
    fn drop(&mut self) {
        unsafe { avcodec_free_context(&mut self.0) }
    }
}

impl Drop for VideoReader {
    fn drop(&mut self) {
        unsafe {
            if !self.sws.is_null() {
                sws_freeContext(self.sws);
            }
            if !self.frame.is_null() {
                av_frame_free(&mut self.frame);
            }
            if !self.pkt.is_null() {
                av_packet_free(&mut self.pkt);
            }
            if !self.codec.is_null() {
                avcodec_free_context(&mut self.codec);
            }
            if !self.fmt.is_null() {
                avformat_close_input(&mut self.fmt);
            }
        }
    }
}
