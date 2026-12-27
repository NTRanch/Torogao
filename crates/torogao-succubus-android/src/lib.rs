//! torogao-succubus-android: the Android shell for the
//! clean-room Delilah (Succubus Successor) player — the
//! verification build that closes the title's Android
//! closure gap.
//!
//! Route: the workspace's proven torogao-coin-android route
//! (Route 1, Hands-On configuration) — a winit window under
//! `android.app.NativeActivity` (android-activity
//! native-activity backend), softbuffer CPU surface,
//! Gradle-free packaging (see packaging/build-apk.sh). The
//! same route the torogao-maji-iki-android shell of record
//! took; this crate mirrors its shape.
//!
//! The game itself is NOT reimplemented here: the shell
//! includes the player's front-end source whole
//! (`crates/torogao-succubus/src/play_main.rs`, the same file
//! the desktop `succubus-play` binary builds) as the
//! `play_front` module, and enters it through the cfg(android)
//! port hooks that file carries (`SUCCUBUS_ANDROID_APP` +
//! `android_run`, plus the `SUCCUBUS_FONT_DIR` hook in its
//! font loader and the modelled-only audio reduction in its
//! AudioEngine). Everything else about the player — sim,
//! rendering, the font fallback chain — is the desktop
//! build's own code, unmodified.
//!
//! What `android_main` does, in order:
//! 1. init android_logger (tag `delilah-android`);
//! 2. extract the APK-bundled game data (assets enumerated
//!    by succubus-assets.txt: the seat's recovered
//!    setting-values.json, the r5 keyed locale tables, and
//!    the font chain's three faces) into the app's internal
//!    data dir — the player's data layer reads real files,
//!    so the assets cannot stay inside the APK;
//! 3. point the player's own env contract at the extracted
//!    tree (SUCCUBUS_SETTINGS_JSON / SUCCUBUS_TEXT_DIR /
//!    SUCCUBUS_SAVE_DIR / SUCCUBUS_FONT_DIR);
//! 4. if a file named `autoplay` stands in the app's
//!    external files dir, set SUCCUBUS_AUTOPLAY — the
//!    verification driver's switch for the build's own
//!    scripted playthrough driver (the desktop windowed
//!    play gate's driver); absent the file, the build waits
//!    for real input;
//! 5. stash the AndroidApp in the player's slot and call
//!    `android_run` (the desktop `run()` minus process exit).
//!
//! Named reductions of this shell, never silent: audio is
//! modelled-only (the player's AudioEngine carries no cpal
//! device backend on Android; cues are logged, exactly the
//! desktop build's no-device reduction), and
//! SUCCUBUS_AUDIO_DIR is never set here.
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
#[path = "../../torogao-succubus/src/play_main.rs"]
mod play_front;

#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;

/// Extract the bundled game data into `dest` (the app
/// internal data dir), driven by succubus-assets.txt.
/// Idempotent across launches: a completed extraction leaves
/// a `.delilah-extracted` marker and later launches skip the
/// copy. Returns the number of files written (0 when the
/// marker was already present).
#[cfg(target_os = "android")]
fn extract_assets(app: &AndroidApp, dest: &std::path::Path) -> Result<usize, String> {
    use std::io::Read;
    let marker = dest.join(".delilah-extracted");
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
    let manifest = open("succubus-assets.txt")?;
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
/// player's own SUCCUBUS_* names; the player's readers all
/// run later, on threads the player's own startup spawns
/// after this function has finished writing.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("delilah-android"),
    );
    log::info!("delilah-android: android_main entered");

    let Some(internal) = app.internal_data_path() else {
        log::error!("delilah-android: activity reports no internal data path");
        return;
    };
    match extract_assets(&app, &internal) {
        Ok(0) => log::info!("delilah-android: assets already extracted (marker present)"),
        Ok(n) => log::info!("delilah-android: extracted {n} asset files"),
        Err(e) => {
            log::error!("delilah-android: asset extraction failed: {e}");
            return;
        }
    }
    let data = internal.join("succubus-data");
    let save = internal.join("save");
    if let Err(e) = std::fs::create_dir_all(&save) {
        log::error!("delilah-android: save dir create failed: {e}");
        return;
    }
    // The verification driver's switch (see the crate
    // docs, step 4): a file named `autoplay` in the app's
    // external files dir asks for the build's own scripted
    // playthrough driver on this launch.
    let autoplay = app
        .external_data_path()
        .map(|p| p.join("autoplay").exists())
        .unwrap_or(false);
    // SAFETY: one-time writes of this app's own variable
    // names, before any reader exists (see the fn docs).
    unsafe {
        std::env::set_var("SUCCUBUS_SETTINGS_JSON", data.join("setting-values.json"));
        std::env::set_var("SUCCUBUS_TEXT_DIR", data.join("text"));
        std::env::set_var("SUCCUBUS_SAVE_DIR", &save);
        std::env::set_var("SUCCUBUS_FONT_DIR", data.join("fonts"));
        if autoplay {
            std::env::set_var("SUCCUBUS_AUTOPLAY", "1");
        }
    }
    log::info!("delilah-android: env contract set (autoplay={autoplay})");

    match play_front::SUCCUBUS_ANDROID_APP.lock() {
        Ok(mut slot) => *slot = Some(app),
        Err(e) => {
            log::error!("delilah-android: app slot poisoned: {e}");
            return;
        }
    }
    play_front::android_run();
    log::info!("delilah-android: player run ended");
}
