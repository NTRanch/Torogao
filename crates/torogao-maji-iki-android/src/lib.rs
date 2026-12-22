//! torogao-maji-iki-android: the Android shell for the
//! clean-room Maji_Iki player — the closure-census S1.14
//! verification build.
//!
//! Route: the workspace's proven torogao-coin-android route
//! (Route 1, Hands-On configuration) — a winit window under
//! `android.app.NativeActivity` (android-activity
//! native-activity backend), softbuffer CPU surface,
//! Gradle-free packaging (see packaging/build-apk.sh).
//!
//! The game itself is NOT reimplemented here: the shell
//! includes the player's front-end source whole
//! (`crates/torogao-maji-iki/src/play_main.rs`, the same file
//! the desktop `maji-iki-play` binary builds) as the
//! `play_front` module, and enters it through the two
//! cfg(android) port hooks that file carries
//! (`MAJI_ANDROID_APP` + `android_run`, plus the
//! `MAJI_IKI_FONT` override in its font loader). Everything
//! else about the player — data formats, phase flow,
//! rendering — is the desktop build's own code, unmodified.
//!
//! What `android_main` does, in order:
//! 1. init android_logger (tag `maji-iki-android`);
//! 2. extract the APK-bundled game data (assets/maji-data/**,
//!    enumerated by assets/maji-assets.txt) into the app's
//!    internal data dir — the player's data layer reads real
//!    files, so the assets cannot stay inside the APK;
//! 3. point the player's own env contract at the extracted
//!    tree (MAJI_IKI_CSV_DIR / MAJI_IKI_S1_DIR /
//!    MAJI_IKI_BOUNDS_DIR / MAJI_IKI_TEX_DIR / MAJI_IKI_FONT);
//! 4. stash the AndroidApp in the player's slot and call
//!    `android_run` (the desktop `run()` minus process exit).
//!
//! Safety discipline: `#![deny(unsafe_code)]` holds for
//! everything this crate writes; the single exception point
//! is `android_main` (the symbol export the android-activity
//! runtime calls by name, plus the one-time env writes),
//! carrying its own item-scoped `#[allow(unsafe_code)]`,
//! exactly the coin-android pattern. The included player
//! front-end is the desktop binary's source and keeps its
//! own discipline.

#![deny(unsafe_code)]

// The included player front-end (see the crate docs). On
// non-Android targets the shell has no entry point that
// reaches it — `android_run` is cfg(android) — so in a host
// build the whole front-end reads as dead code. That is a
// property of the host configuration, not of the front-end:
// every item is live on Android through android_main. The
// allowance is scoped to this module for exactly that reason.
#[allow(dead_code)]
#[path = "../../torogao-maji-iki/src/play_main.rs"]
mod play_front;

#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;

/// Extract the bundled game data into `dest` (the app
/// internal data dir), driven by assets/maji-assets.txt.
/// Idempotent across launches: a completed extraction leaves
/// a `.maji-extracted` marker and later launches skip the
/// copy. Returns the number of files written (0 when the
/// marker was already present).
#[cfg(target_os = "android")]
fn extract_assets(app: &AndroidApp, dest: &std::path::Path) -> Result<usize, String> {
    use std::io::Read;
    let marker = dest.join(".maji-extracted");
    if marker.exists() {
        return Ok(0);
    }
    let am = app.asset_manager();
    let open = |name: &str| -> Result<Vec<u8>, String> {
        let cname = std::ffi::CString::new(name).map_err(|e| format!("asset name {name}: {e}"))?;
        let mut asset = am
            .open(&cname)
            .ok_or_else(|| format!("asset missing: {name}"))?;
        let mut bytes = Vec::new();
        asset
            .read_to_end(&mut bytes)
            .map_err(|e| format!("read asset {name}: {e}"))?;
        Ok(bytes)
    };
    let manifest = open("maji-assets.txt")?;
    let manifest = String::from_utf8(manifest).map_err(|e| format!("manifest utf8: {e}"))?;
    let mut written = 0usize;
    for line in manifest.lines() {
        let rel = line.trim();
        if rel.is_empty() {
            continue;
        }
        let bytes = open(rel)?;
        let out = dest.join(rel);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        std::fs::write(&out, &bytes).map_err(|e| format!("write {}: {e}", out.display()))?;
        written += 1;
    }
    std::fs::write(&marker, b"ok\n").map_err(|e| format!("write marker: {e}"))?;
    Ok(written)
}

/// The Android entry point. The android-activity runtime
/// calls this symbol by name; it is the crate's single
/// `#[unsafe(no_mangle)]` point and carries the crate's
/// single `#[allow(unsafe_code)]`, scoped to this item (see
/// the crate docs). The env writes inside are one-time,
/// happen before the player's code runs, and set only the
/// player's own MAJI_IKI_* names; the player's readers all
/// run later, on threads the player's own startup spawns
/// after this function has finished writing.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("maji-iki-android"),
    );
    log::info!("maji-iki-android: android_main entered");

    let Some(internal) = app.internal_data_path() else {
        log::error!("maji-iki-android: activity reports no internal data path");
        return;
    };
    match extract_assets(&app, &internal) {
        Ok(0) => log::info!("maji-iki-android: assets already extracted (marker present)"),
        Ok(n) => log::info!("maji-iki-android: extracted {n} asset files"),
        Err(e) => {
            log::error!("maji-iki-android: asset extraction failed: {e}");
            return;
        }
    }
    let data = internal.join("maji-data");
    // SAFETY: one-time writes of this app's own variable
    // names, before any reader exists (see the fn docs).
    unsafe {
        std::env::set_var("MAJI_IKI_CSV_DIR", data.join("csv"));
        std::env::set_var("MAJI_IKI_S1_DIR", data.join("s1"));
        std::env::set_var("MAJI_IKI_BOUNDS_DIR", data.join("mesh-bounds"));
        std::env::set_var("MAJI_IKI_TEX_DIR", data.join("tex"));
        std::env::set_var("MAJI_IKI_FONT", data.join("font.ttf"));
    }

    match play_front::MAJI_ANDROID_APP.lock() {
        Ok(mut slot) => *slot = Some(app),
        Err(e) => {
            log::error!("maji-iki-android: app slot poisoned: {e}");
            return;
        }
    }
    match play_front::android_run() {
        Ok(()) => log::info!("maji-iki-android: player run ended cleanly"),
        Err(e) => log::error!("maji-iki-android: player run failed: {e}"),
    }
}
