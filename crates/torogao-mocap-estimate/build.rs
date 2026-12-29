//! Link the system FFmpeg libraries used by the video decode stage.
//! The FFI surface in `av.rs` is written against the libav 63/61/10
//! headers installed on the build host (FFmpeg 9.1 on primo); struct
//! offsets there were measured from those headers.

fn main() {
    for lib in ["avformat", "avcodec", "avutil", "swscale"] {
        println!("cargo:rustc-link-lib={lib}");
    }
}
