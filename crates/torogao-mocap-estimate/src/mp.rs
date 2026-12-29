//! Bounded FFI over the MediaPipe Tasks C API in the pinned
//! `libmediapipe.so` (dlopened; see `tools/mocap/fetch_lib.sh`).
//! This is the identical native library the Python Tasks API
//! wrapped, called with the identical option values (verified
//! against the Python layer's wire bytes at lane time):
//! IMAGE running mode, CPU delegate, the config's confidences.
//!
//! Struct layouts mirror the C API's ctypes definitions shipped
//! in the mediapipe package (`*_c.py`), with compile-time size
//! assertions. All `unsafe` in the crate's inference half lives in
//! this module, behind RAII handles; results are copied into owned
//! Rust values before the C result is closed.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr;
use std::sync::Arc;

use libloading::Library;

use crate::{EstimateError, HAND_LANDMARKS, LANDMARKS, Result};

const RUNNING_MODE_IMAGE: c_int = 1;
const DELEGATE_CPU: c_int = 1;
const HOST_SYSTEM_LINUX: c_int = 1;
const IMAGE_FORMAT_SRGB: c_int = 1;

// ----------------------------------------------------------------
// C struct mirrors (layouts probed from the shipped ctypes defs).

#[repr(C)]
struct MpBaseOptions {
    model_asset_buffer: *const c_char,
    model_asset_buffer_count: u32,
    _pad0: u32,
    model_asset_path: *const c_char,
    file_descriptor: c_int,
    delegate: c_int,
    host_environment: c_int,
    host_system: c_int,
    host_version: *const c_char,
    ca_bundle_path: *const c_char,
    app_id: *const c_char,
    app_version: *const c_char,
    npu_dispatch_library_dir: *const c_char,
}

#[repr(C)]
struct MpPoseOptions {
    base: MpBaseOptions,
    running_mode: c_int,
    num_poses: c_int,
    min_pose_detection_confidence: f32,
    min_pose_presence_confidence: f32,
    min_tracking_confidence: f32,
    output_segmentation_masks: u8,
    _pad: [u8; 3],
    result_callback: *const c_void,
}

#[repr(C)]
struct MpFaceOptions {
    base: MpBaseOptions,
    running_mode: c_int,
    num_faces: c_int,
    min_face_detection_confidence: f32,
    min_face_presence_confidence: f32,
    min_tracking_confidence: f32,
    output_face_blendshapes: u8,
    output_facial_transformation_matrixes: u8,
    _pad: [u8; 2],
    result_callback: *const c_void,
}

#[repr(C)]
struct MpHandOptions {
    base: MpBaseOptions,
    running_mode: c_int,
    num_hands: c_int,
    min_hand_detection_confidence: f32,
    min_hand_presence_confidence: f32,
    min_tracking_confidence: f32,
    _pad: [u8; 4],
    result_callback: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpLandmark {
    x: f32,
    y: f32,
    z: f32,
    has_visibility: u8,
    _pad0: [u8; 3],
    visibility: f32,
    has_presence: u8,
    _pad1: [u8; 3],
    presence: f32,
    _pad2: u32,
    name: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpLandmarks {
    landmarks: *const MpLandmark,
    landmarks_count: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpCategory {
    index: c_int,
    score: f32,
    category_name: *const c_char,
    display_name: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpCategories {
    categories: *const MpCategory,
    categories_count: u32,
    _pad: u32,
}

#[repr(C)]
struct MpPoseResult {
    segmentation_masks: *const *mut c_void,
    segmentation_masks_count: u32,
    _pad0: u32,
    pose_landmarks: *const MpLandmarks,
    pose_landmarks_count: u32,
    _pad1: u32,
    pose_world_landmarks: *const MpLandmarks,
    pose_world_landmarks_count: u32,
    _pad2: u32,
}

#[repr(C)]
struct MpHandResult {
    handedness: *const MpCategories,
    handedness_count: u32,
    _pad0: u32,
    hand_landmarks: *const MpLandmarks,
    hand_landmarks_count: u32,
    _pad1: u32,
    hand_world_landmarks: *const MpLandmarks,
    hand_world_landmarks_count: u32,
    _pad2: u32,
}

#[repr(C)]
struct MpFaceResult {
    face_landmarks: *const MpLandmarks,
    face_landmarks_count: u32,
    _pad0: u32,
    face_blendshapes: *const MpCategories,
    face_blendshapes_count: u32,
    _pad1: u32,
    facial_transformation_matrixes: *const c_void,
    facial_transformation_matrixes_count: u32,
    _pad2: u32,
}

const _: () = assert!(std::mem::size_of::<MpBaseOptions>() == 80);
const _: () = assert!(std::mem::size_of::<MpPoseOptions>() == 112);
const _: () = assert!(std::mem::size_of::<MpFaceOptions>() == 112);
const _: () = assert!(std::mem::size_of::<MpHandOptions>() == 112);
const _: () = assert!(std::mem::size_of::<MpLandmark>() == 40);
const _: () = assert!(std::mem::size_of::<MpPoseResult>() == 48);
const _: () = assert!(std::mem::size_of::<MpHandResult>() == 48);
const _: () = assert!(std::mem::size_of::<MpFaceResult>() == 48);

// ----------------------------------------------------------------
// Function pointer types (CStatusFunction: status + trailing
// `char** error` out-parameter, freed with MpErrorFree).

type FnCreate<Opts> =
    unsafe extern "C" fn(*const Opts, *mut *mut c_void, *mut *mut c_char) -> c_int;
type FnDetectPose = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    *const c_void,
    *mut MpPoseResult,
    *mut *mut c_char,
) -> c_int;
type FnDetectHand = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    *const c_void,
    *mut MpHandResult,
    *mut *mut c_char,
) -> c_int;
type FnDetectFace = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    *const c_void,
    *mut MpFaceResult,
    *mut *mut c_char,
) -> c_int;
type FnCloseResult<T> = unsafe extern "C" fn(*mut T);
type FnClose = unsafe extern "C" fn(*mut c_void, *mut *mut c_char) -> c_int;
type FnImageCreate = unsafe extern "C" fn(
    c_int,
    c_int,
    c_int,
    *const u8,
    c_int,
    *mut *mut c_void,
    *mut *mut c_char,
) -> c_int;
type FnImageFree = unsafe extern "C" fn(*mut c_void);
type FnErrorFree = unsafe extern "C" fn(*mut c_char);

/// The loaded native library + resolved entry points.
pub struct MpLib {
    _lib: Library,
    image_create: FnImageCreate,
    image_free: FnImageFree,
    error_free: FnErrorFree,
    pose_create: FnCreate<MpPoseOptions>,
    pose_detect: FnDetectPose,
    pose_close_result: FnCloseResult<MpPoseResult>,
    pose_close: FnClose,
    face_create: FnCreate<MpFaceOptions>,
    face_detect: FnDetectFace,
    face_close_result: FnCloseResult<MpFaceResult>,
    face_close: FnClose,
    hand_create: FnCreate<MpHandOptions>,
    hand_detect: FnDetectHand,
    hand_close_result: FnCloseResult<MpHandResult>,
    hand_close: FnClose,
}

macro_rules! sym {
    ($lib:expr, $name:literal) => {{
        let s = unsafe { $lib.get($name.as_bytes()) }
            .map_err(|e| EstimateError::Native(format!("libmediapipe symbol {}: {e}", $name)))?;
        *s
    }};
}

impl MpLib {
    pub fn load(path: &Path) -> Result<Arc<MpLib>> {
        // One load per process, kept for the process lifetime:
        // the native runtime installs process-global state (absl
        // malloc hooks, a thread-liveness watcher, thread pools)
        // that does not survive dlclose — unloading after the
        // first video and reloading for the second crashed inside
        // the second dlopen. A different path after the first
        // load is a contract error, never a reload.
        static CACHE: std::sync::Mutex<Option<(std::path::PathBuf, Arc<MpLib>)>> =
            std::sync::Mutex::new(None);
        let mut cache = CACHE.lock().unwrap();
        if let Some((loaded_path, lib)) = cache.as_ref() {
            if loaded_path == path {
                return Ok(Arc::clone(lib));
            }
            return Err(EstimateError::Native(format!(
                "libmediapipe already loaded from {}; one native library per process",
                loaded_path.display()
            )));
        }
        let lib = unsafe { Library::new(path) }
            .map_err(|e| EstimateError::Native(format!("load {}: {e}", path.display())))?;
        let this = MpLib {
            image_create: sym!(lib, "MpImageCreateFromUint8Data"),
            image_free: sym!(lib, "MpImageFree"),
            error_free: sym!(lib, "MpErrorFree"),
            pose_create: sym!(lib, "MpPoseLandmarkerCreate"),
            pose_detect: sym!(lib, "MpPoseLandmarkerDetectImage"),
            pose_close_result: sym!(lib, "MpPoseLandmarkerCloseResult"),
            pose_close: sym!(lib, "MpPoseLandmarkerClose"),
            face_create: sym!(lib, "MpFaceLandmarkerCreate"),
            face_detect: sym!(lib, "MpFaceLandmarkerDetectImage"),
            face_close_result: sym!(lib, "MpFaceLandmarkerCloseResult"),
            face_close: sym!(lib, "MpFaceLandmarkerClose"),
            hand_create: sym!(lib, "MpHandLandmarkerCreate"),
            hand_detect: sym!(lib, "MpHandLandmarkerDetectImage"),
            hand_close_result: sym!(lib, "MpHandLandmarkerCloseResult"),
            hand_close: sym!(lib, "MpHandLandmarkerClose"),
            _lib: lib,
        };
        let this = Arc::new(this);
        *cache = Some((path.to_path_buf(), Arc::clone(&this)));
        Ok(this)
    }

    /// Drain a C error out-parameter into an error value.
    unsafe fn status(&self, rc: c_int, err: *mut c_char, what: &str) -> Result<()> {
        if rc == 0 {
            return Ok(());
        }
        let msg = if err.is_null() {
            format!("{what} failed with status {rc}")
        } else {
            let s = unsafe { std::ffi::CStr::from_ptr(err) }
                .to_string_lossy()
                .into_owned();
            unsafe { (self.error_free)(err) };
            format!("{what}: {s}")
        };
        Err(EstimateError::Native(msg))
    }

    fn base_options(path: &CString) -> MpBaseOptions {
        MpBaseOptions {
            model_asset_buffer: ptr::null(),
            model_asset_buffer_count: 0,
            _pad0: 0,
            model_asset_path: path.as_ptr(),
            file_descriptor: -1,
            delegate: DELEGATE_CPU,
            // Host stamps: environment metadata only (the Python
            // layer stamps its own runtime here); they do not enter
            // inference. 0 = unknown environment, the honest value
            // for a native caller; system is a plain fact.
            host_environment: 0,
            host_system: HOST_SYSTEM_LINUX,
            host_version: ptr::null(),
            ca_bundle_path: ptr::null(),
            app_id: ptr::null(),
            app_version: ptr::null(),
            npu_dispatch_library_dir: ptr::null(),
        }
    }

    fn image(&self, rgb: &[u8], width: i32, height: i32) -> Result<MpImage<'_>> {
        let size = (width as usize) * (height as usize) * 3;
        if rgb.len() != size {
            return Err(EstimateError::Invalid(format!(
                "rgb buffer {} bytes for {width}x{height}",
                rgb.len()
            )));
        }
        if size > c_int::MAX as usize {
            return Err(EstimateError::Invalid("frame too large".into()));
        }
        let mut img: *mut c_void = ptr::null_mut();
        let mut err: *mut c_char = ptr::null_mut();
        let rc = unsafe {
            (self.image_create)(
                IMAGE_FORMAT_SRGB,
                width,
                height,
                rgb.as_ptr(),
                size as c_int,
                &mut img,
                &mut err,
            )
        };
        unsafe { self.status(rc, err, "MpImageCreateFromUint8Data")? };
        Ok(MpImage {
            lib: self,
            ptr: img,
        })
    }

    pub fn pose_landmarker(
        &self,
        model: &Path,
        min_detection: f32,
        min_presence: f32,
    ) -> Result<PoseLandmarker<'_>> {
        let path = c_path(model)?;
        let opts = MpPoseOptions {
            base: Self::base_options(&path),
            running_mode: RUNNING_MODE_IMAGE,
            num_poses: 1,
            min_pose_detection_confidence: min_detection,
            min_pose_presence_confidence: min_presence,
            min_tracking_confidence: 0.5,
            output_segmentation_masks: 0,
            _pad: [0; 3],
            result_callback: ptr::null(),
        };
        let mut handle: *mut c_void = ptr::null_mut();
        let mut err: *mut c_char = ptr::null_mut();
        let rc = unsafe { (self.pose_create)(&opts, &mut handle, &mut err) };
        unsafe { self.status(rc, err, "MpPoseLandmarkerCreate")? };
        Ok(PoseLandmarker { lib: self, handle })
    }

    pub fn face_landmarker(&self, model: &Path) -> Result<FaceLandmarker<'_>> {
        let path = c_path(model)?;
        let opts = MpFaceOptions {
            base: Self::base_options(&path),
            running_mode: RUNNING_MODE_IMAGE,
            num_faces: 1,
            min_face_detection_confidence: 0.5,
            min_face_presence_confidence: 0.5,
            min_tracking_confidence: 0.5,
            output_face_blendshapes: 1,
            output_facial_transformation_matrixes: 0,
            _pad: [0; 2],
            result_callback: ptr::null(),
        };
        let mut handle: *mut c_void = ptr::null_mut();
        let mut err: *mut c_char = ptr::null_mut();
        let rc = unsafe { (self.face_create)(&opts, &mut handle, &mut err) };
        unsafe { self.status(rc, err, "MpFaceLandmarkerCreate")? };
        Ok(FaceLandmarker { lib: self, handle })
    }

    pub fn hand_landmarker(&self, model: &Path) -> Result<HandLandmarker<'_>> {
        let path = c_path(model)?;
        let opts = MpHandOptions {
            base: Self::base_options(&path),
            running_mode: RUNNING_MODE_IMAGE,
            num_hands: 2,
            min_hand_detection_confidence: 0.5,
            min_hand_presence_confidence: 0.5,
            min_tracking_confidence: 0.5,
            _pad: [0; 4],
            result_callback: ptr::null(),
        };
        let mut handle: *mut c_void = ptr::null_mut();
        let mut err: *mut c_char = ptr::null_mut();
        let rc = unsafe { (self.hand_create)(&opts, &mut handle, &mut err) };
        unsafe { self.status(rc, err, "MpHandLandmarkerCreate")? };
        Ok(HandLandmarker { lib: self, handle })
    }
}

fn c_path(p: &Path) -> Result<CString> {
    CString::new(p.as_os_str().to_string_lossy().as_bytes())
        .map_err(|_| EstimateError::Invalid(format!("path not NUL-free: {}", p.display())))
}

struct MpImage<'a> {
    lib: &'a MpLib,
    ptr: *mut c_void,
}
impl Drop for MpImage<'_> {
    fn drop(&mut self) {
        unsafe { (self.lib.image_free)(self.ptr) }
    }
}

/// One frame's pose detection, copied out of the C result.
pub struct PoseDetection {
    pub world: [[f64; 3]; LANDMARKS],
    pub image: [[f64; 2]; LANDMARKS],
    pub visibility: [f64; LANDMARKS],
}

pub struct PoseLandmarker<'a> {
    lib: &'a MpLib,
    handle: *mut c_void,
}

impl PoseLandmarker<'_> {
    /// Detect on one RGB24 frame; `None` when no pose is found
    /// (the Python `pose_world_landmarks` empty case).
    pub fn detect(&mut self, rgb: &[u8], width: i32, height: i32) -> Result<Option<PoseDetection>> {
        let img = self.lib.image(rgb, width, height)?;
        let mut result = MpPoseResult {
            segmentation_masks: ptr::null(),
            segmentation_masks_count: 0,
            _pad0: 0,
            pose_landmarks: ptr::null(),
            pose_landmarks_count: 0,
            _pad1: 0,
            pose_world_landmarks: ptr::null(),
            pose_world_landmarks_count: 0,
            _pad2: 0,
        };
        let mut err: *mut c_char = ptr::null_mut();
        let rc = unsafe {
            (self.lib.pose_detect)(self.handle, img.ptr, ptr::null(), &mut result, &mut err)
        };
        // The Python layer's dispatcher raises on a failed status
        // before the result is touched or closed; mirror that.
        unsafe { self.lib.status(rc, err, "MpPoseLandmarkerDetectImage")? };
        unsafe {
            let copied = if result.pose_world_landmarks_count > 0 {
                copy_pose(&result).map(Some)
            } else {
                Ok(None)
            };
            (self.lib.pose_close_result)(&mut result);
            copied
        }
    }
}

impl Drop for PoseLandmarker<'_> {
    fn drop(&mut self) {
        let mut err: *mut c_char = ptr::null_mut();
        unsafe {
            let _ = (self.lib.pose_close)(self.handle, &mut err);
            if !err.is_null() {
                (self.lib.error_free)(err);
            }
        }
    }
}

unsafe fn copy_pose(result: &MpPoseResult) -> Result<PoseDetection> {
    let world_list = unsafe { &*result.pose_world_landmarks };
    let image_list = unsafe { &*result.pose_landmarks };
    if world_list.landmarks_count as usize != LANDMARKS
        || image_list.landmarks_count as usize != LANDMARKS
    {
        return Err(EstimateError::Invalid(format!(
            "pose landmark counts {} / {}, expected {LANDMARKS}",
            world_list.landmarks_count, image_list.landmarks_count
        )));
    }
    let mut det = PoseDetection {
        world: [[0.0; 3]; LANDMARKS],
        image: [[0.0; 2]; LANDMARKS],
        visibility: [0.0; LANDMARKS],
    };
    for j in 0..LANDMARKS {
        let w = unsafe { &*world_list.landmarks.add(j) };
        det.world[j] = [w.x as f64, w.y as f64, w.z as f64];
        let im = unsafe { &*image_list.landmarks.add(j) };
        det.image[j] = [im.x as f64, im.y as f64];
        if im.has_visibility == 0 {
            // The Python put None into a float64 array here and
            // crashed; mirror with a named failure.
            return Err(EstimateError::Invalid(
                "pose landmark visibility absent".into(),
            ));
        }
        det.visibility[j] = im.visibility as f64;
    }
    Ok(det)
}

pub struct FaceLandmarker<'a> {
    lib: &'a MpLib,
    handle: *mut c_void,
}

impl FaceLandmarker<'_> {
    /// Blendshapes for one frame: (names, scores) of the first
    /// face, or `None` when no face is detected.
    pub fn detect_blendshapes(
        &mut self,
        rgb: &[u8],
        width: i32,
        height: i32,
    ) -> Result<Option<(Vec<String>, Vec<f64>)>> {
        let img = self.lib.image(rgb, width, height)?;
        let mut result = MpFaceResult {
            face_landmarks: ptr::null(),
            face_landmarks_count: 0,
            _pad0: 0,
            face_blendshapes: ptr::null(),
            face_blendshapes_count: 0,
            _pad1: 0,
            facial_transformation_matrixes: ptr::null(),
            facial_transformation_matrixes_count: 0,
            _pad2: 0,
        };
        let mut err: *mut c_char = ptr::null_mut();
        let rc = unsafe {
            (self.lib.face_detect)(self.handle, img.ptr, ptr::null(), &mut result, &mut err)
        };
        unsafe { self.lib.status(rc, err, "MpFaceLandmarkerDetectImage")? };
        unsafe {
            let copied = if result.face_blendshapes_count > 0 {
                let cats = &*result.face_blendshapes;
                let mut names = Vec::with_capacity(cats.categories_count as usize);
                let mut scores = Vec::with_capacity(cats.categories_count as usize);
                for j in 0..cats.categories_count as usize {
                    let c = &*cats.categories.add(j);
                    let name = if c.category_name.is_null() {
                        String::new()
                    } else {
                        std::ffi::CStr::from_ptr(c.category_name)
                            .to_string_lossy()
                            .into_owned()
                    };
                    names.push(name);
                    scores.push(c.score as f64);
                }
                Ok(Some((names, scores)))
            } else {
                Ok(None)
            };
            (self.lib.face_close_result)(&mut result);
            copied
        }
    }
}

impl Drop for FaceLandmarker<'_> {
    fn drop(&mut self) {
        let mut err: *mut c_char = ptr::null_mut();
        unsafe {
            let _ = (self.lib.face_close)(self.handle, &mut err);
            if !err.is_null() {
                (self.lib.error_free)(err);
            }
        }
    }
}

pub struct HandLandmarker<'a> {
    lib: &'a MpLib,
    handle: *mut c_void,
}

impl HandLandmarker<'_> {
    /// All hands in one frame: (side, world landmarks) pairs in
    /// result order, as the Python iterated them.
    pub fn detect(
        &mut self,
        rgb: &[u8],
        width: i32,
        height: i32,
    ) -> Result<Vec<(String, [[f64; 3]; HAND_LANDMARKS])>> {
        let img = self.lib.image(rgb, width, height)?;
        let mut result = MpHandResult {
            handedness: ptr::null(),
            handedness_count: 0,
            _pad0: 0,
            hand_landmarks: ptr::null(),
            hand_landmarks_count: 0,
            _pad1: 0,
            hand_world_landmarks: ptr::null(),
            hand_world_landmarks_count: 0,
            _pad2: 0,
        };
        let mut err: *mut c_char = ptr::null_mut();
        let rc = unsafe {
            (self.lib.hand_detect)(self.handle, img.ptr, ptr::null(), &mut result, &mut err)
        };
        unsafe { self.lib.status(rc, err, "MpHandLandmarkerDetectImage")? };
        unsafe {
            let copied = copy_hands(&result);
            (self.lib.hand_close_result)(&mut result);
            copied
        }
    }
}

impl Drop for HandLandmarker<'_> {
    fn drop(&mut self) {
        let mut err: *mut c_char = ptr::null_mut();
        unsafe {
            let _ = (self.lib.hand_close)(self.handle, &mut err);
            if !err.is_null() {
                (self.lib.error_free)(err);
            }
        }
    }
}

unsafe fn copy_hands(result: &MpHandResult) -> Result<Vec<(String, [[f64; 3]; HAND_LANDMARKS])>> {
    let mut out = Vec::with_capacity(result.hand_world_landmarks_count as usize);
    for h in 0..result.hand_world_landmarks_count as usize {
        let world_list = unsafe { &*result.hand_world_landmarks.add(h) };
        if world_list.landmarks_count as usize != HAND_LANDMARKS {
            return Err(EstimateError::Invalid(format!(
                "hand landmark count {}, expected {HAND_LANDMARKS}",
                world_list.landmarks_count
            )));
        }
        if h >= result.handedness_count as usize {
            return Err(EstimateError::Invalid(
                "handedness missing for a detected hand".into(),
            ));
        }
        let cats = unsafe { &*result.handedness.add(h) };
        if cats.categories_count == 0 {
            return Err(EstimateError::Invalid(
                "handedness carries no category".into(),
            ));
        }
        let first = unsafe { &*cats.categories };
        let side = if first.category_name.is_null() {
            String::new()
        } else {
            unsafe { std::ffi::CStr::from_ptr(first.category_name) }
                .to_string_lossy()
                .into_owned()
        };
        let mut pts = [[0.0f64; 3]; HAND_LANDMARKS];
        for (j, pt) in pts.iter_mut().enumerate() {
            let p = unsafe { &*world_list.landmarks.add(j) };
            *pt = [p.x as f64, p.y as f64, p.z as f64];
        }
        out.push((side, pts));
    }
    Ok(out)
}
