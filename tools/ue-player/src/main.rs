//! ue-player — a build route for the Unreal class (G-T13).
//!
//! Stage one: IoStore containers (TOC v2/3/5/6/8) + Zen
//! packages (zen-package/0 and zen-package/1) + deterministic
//! scene composition from a level package's export map.
//! Stage two (G-T17): legacy pak containers (footer v5/v8/
//! v9/v11/v12, legacy + encoded path-hash indexes) + the
//! legacy package front-end feeding the same composition.
//! Schema-driven property decoding and Blueprint bytecode
//! execution remain named non-goal work (GT13-DESIGN.md).
//!
//! Verbs:
//!   ue-player census <title-dir|.pak> [--ooz <path>] [--limit <n>]
//!   ue-player play <title-dir|.pak> [--map <container-path>]
//!                  [--ooz <path>]
//!                  [--save-at <n> --bookmark <file>]
//!                  [--resume <file>]
//!
//! Oodle blocks decode through an external ooz binary named
//! by --ooz or the UE_PLAYER_OOZ environment variable; without
//! one they are refused as decoder_unavailable, never faked.

#![forbid(unsafe_code)]

mod blake3;
mod err;
mod inflate;
mod iostore;
mod legacy;
mod pak;
mod sha1;
mod trace;
mod zen;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use err::{Result, UeError};
use iostore::Container;

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

struct Options {
    ooz: Option<PathBuf>,
    map: Option<String>,
    limit: Option<usize>,
    save_at: Option<usize>,
    bookmark: Option<PathBuf>,
    resume: Option<PathBuf>,
}

fn parse_options(args: &[String]) -> Result<(String, Option<String>, Options)> {
    let mut opts = Options {
        ooz: std::env::var_os("UE_PLAYER_OOZ").map(PathBuf::from),
        map: None,
        limit: None,
        save_at: None,
        bookmark: None,
        resume: None,
    };
    let mut positional: Option<String> = None;
    let mut second: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let take = |i: &mut usize| -> Result<String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| UeError::Usage(format!("{arg} needs a value")))
        };
        match arg.as_str() {
            "--ooz" => opts.ooz = Some(PathBuf::from(take(&mut i)?)),
            "--map" => opts.map = Some(take(&mut i)?),
            "--limit" => {
                opts.limit = Some(
                    take(&mut i)?
                        .parse()
                        .map_err(|_| UeError::Usage("--limit needs a number".into()))?,
                )
            }
            "--save-at" => {
                opts.save_at = Some(
                    take(&mut i)?
                        .parse()
                        .map_err(|_| UeError::Usage("--save-at needs a number".into()))?,
                )
            }
            "--bookmark" => opts.bookmark = Some(PathBuf::from(take(&mut i)?)),
            "--resume" => opts.resume = Some(PathBuf::from(take(&mut i)?)),
            _ if arg.starts_with("--") => {
                return Err(UeError::Usage(format!("unknown option {arg}")));
            }
            _ => {
                if positional.is_none() {
                    positional = Some(arg.clone());
                } else if second.is_none() {
                    second = Some(arg.clone());
                } else {
                    return Err(UeError::Usage("more than two paths".into()));
                }
            }
        }
        i += 1;
    }
    positional
        .ok_or_else(|| UeError::Usage("a title directory is required".into()))
        .map(|p| (p, second, opts))
}

fn open_primary(title_dir: &Path) -> Result<(Container, Vec<PathBuf>)> {
    let containers = iostore::find_containers(title_dir)?;
    let (primary, rest) = containers.split_first().expect("non-empty");
    let container = Container::open(primary)?;
    Ok((container, rest.to_vec()))
}

fn census(title_dir: &Path, opts: &Options) -> Result<()> {
    let (mut container, rest) = open_primary(title_dir)?;
    // Copy the TOC facts out first: extraction borrows the
    // container mutably, so no &toc borrow may live across it.
    let (version, flags, chunk_count, block_count, methods, partitions, index_size) = {
        let toc = &container.toc;
        (
            toc.version,
            toc.flags,
            toc.chunk_records.len(),
            toc.blocks.len(),
            toc.methods.clone(),
            toc.partition_count,
            toc.directory_index_size,
        )
    };
    let mut flag_names: Vec<&str> = Vec::new();
    if flags & iostore::FLAG_COMPRESSED != 0 {
        flag_names.push("compressed");
    }
    if flags & iostore::FLAG_ENCRYPTED != 0 {
        flag_names.push("encrypted");
    }
    if flags & iostore::FLAG_SIGNED != 0 {
        flag_names.push("signed");
    }
    if flags & iostore::FLAG_INDEXED != 0 {
        flag_names.push("indexed");
    }
    let (mount, dir_count, string_count, files, chunk_types, chunk_lengths) = {
        let toc = &container.toc;
        (
            toc.index.mount.clone(),
            toc.index.dir_count,
            toc.index.string_count,
            toc.index.files.clone(),
            toc.chunk_ids
                .iter()
                .map(|id| id.chunk_type)
                .collect::<Vec<u8>>(),
            toc.chunk_records
                .iter()
                .map(|rec| rec.1)
                .collect::<Vec<u64>>(),
        )
    };
    println!("container {}", container.utoc_path.display());
    for extra in &rest {
        println!("also-present {}", extra.display());
    }
    println!(
        "toc version {} flags {} ({}) chunks {} blocks {} methods {} partitions {}",
        version,
        flags,
        if flag_names.is_empty() {
            "-".to_string()
        } else {
            flag_names.join("|")
        },
        chunk_count,
        block_count,
        if methods.is_empty() {
            "-".to_string()
        } else {
            methods.join(",")
        },
        partitions,
    );
    println!(
        "index mount {} dirs {} files {} strings {} bytes {}",
        mount,
        dir_count,
        files.len(),
        string_count,
        index_size,
    );
    let mut type_counts: Vec<(u8, usize)> = Vec::new();
    for t in &chunk_types {
        match type_counts.iter_mut().find(|(x, _)| x == t) {
            Some((_, n)) => *n += 1,
            None => type_counts.push((*t, 1)),
        }
    }
    type_counts.sort();
    let types: Vec<String> = type_counts
        .iter()
        .map(|(t, n)| format!("{t}:{n}"))
        .collect();
    println!("chunk-types {}", types.join(" "));
    let mut packages = 0usize;
    let mut errors = 0usize;
    for (path, chunk_index) in &files {
        let ci = *chunk_index as usize;
        let (chunk_type, length) = match (chunk_types.get(ci), chunk_lengths.get(ci)) {
            (Some(t), Some(l)) => (*t, *l),
            _ => {
                println!("file {path} chunk {chunk_index} unresolved");
                errors += 1;
                continue;
            }
        };
        let over_limit = opts.limit.map(|l| packages + errors >= l).unwrap_or(false);
        if chunk_type != 1 || over_limit {
            println!("file {path} chunk {chunk_index} type {chunk_type} bytes {length}");
            continue;
        }
        match container.extract_chunk(*chunk_index, opts.ooz.as_deref()) {
            Ok(bytes) => match zen::parse_package(&bytes) {
                Ok(pkg) => {
                    println!(
                        "package {path} chunk {chunk_index} name {} dialect {} exports {}",
                        pkg.name,
                        pkg.dialect.label(),
                        pkg.exports.len()
                    );
                    packages += 1;
                }
                Err(e) => {
                    println!("package-error {path} chunk {chunk_index} {e}");
                    errors += 1;
                }
            },
            Err(e) => {
                println!("package-error {path} chunk {chunk_index} {e}");
                errors += 1;
            }
        }
    }
    println!(
        "census packages {} errors {} files {}",
        packages,
        errors,
        files.len()
    );
    Ok(())
}

/// Choose the game map: the --map path, or the .umap package
/// with the most exports (ties keep index order). The choice
/// is printed by the caller, never silent.
fn choose_map(
    container: &mut Container,
    opts: &Options,
) -> Result<(String, u32, zen::Package, Vec<u8>)> {
    // Owned copies first: extraction borrows the container
    // mutably, so no &toc borrow may live across it.
    let files = container.toc.index.files.clone();
    let chunk_types: Vec<u8> = container
        .toc
        .chunk_ids
        .iter()
        .map(|id| id.chunk_type)
        .collect();
    if let Some(want) = &opts.map {
        let entry = files
            .iter()
            .find(|(p, _)| p == want)
            .ok_or_else(|| UeError::MapNotFound(want.clone()))?;
        let chunk_index = entry.1;
        let bytes = container.extract_chunk(chunk_index, opts.ooz.as_deref())?;
        let pkg = zen::parse_package(&bytes)?;
        return Ok((want.clone(), chunk_index, pkg, bytes));
    }
    // Project maps (anything outside the Engine/ tree) first,
    // most exports wins; Engine maps are the fallback.
    for project_only in [true, false] {
        let mut best: Option<(String, u32, zen::Package, Vec<u8>)> = None;
        for (path, chunk_index) in &files {
            if !path.ends_with(".umap") {
                continue;
            }
            if project_only && path.starts_with("Engine/") {
                continue;
            }
            let ci = *chunk_index as usize;
            if chunk_types.get(ci).copied() != Some(1) {
                continue;
            }
            let bytes = container.extract_chunk(*chunk_index, opts.ooz.as_deref())?;
            if let Ok(pkg) = zen::parse_package(&bytes) {
                let better = match &best {
                    None => true,
                    Some((_, _, best_pkg, _)) => pkg.exports.len() > best_pkg.exports.len(),
                };
                if better {
                    best = Some((path.clone(), *chunk_index, pkg, bytes));
                }
            }
        }
        if best.is_some() {
            return best.ok_or_else(|| UeError::MapNotFound("unreachable".into()));
        }
    }
    Err(UeError::MapNotFound(
        "no parseable .umap package in the container".into(),
    ))
}

/// The container fingerprint a bookmark binds to: file
/// length, container version, record count, index SHA-1.
/// The same four facts exist for a .utoc (TOC version,
/// chunk count) and for a .pak (footer version, entry
/// count), so one bookmark form serves both routes.
struct Fingerprint {
    len: u64,
    version: u32,
    count: usize,
    index_sha1: String,
}

/// The shared play tail: with a bookmark, verify the
/// fingerprint and the recomputed trace hash, then emit
/// the exact suffix; without one, emit the full trace and
/// optionally write the bookmark.
fn finish_play(
    composed: &trace::Trace,
    opts: &Options,
    bookmark: &Option<trace::Bookmark>,
    fp: &Fingerprint,
    map_path: &str,
) -> Result<()> {
    if let Some(b) = bookmark {
        let fingerprint_ok = b.utoc_len == fp.len
            && b.toc_version == fp.version
            && b.chunk_count == fp.count
            && b.index_sha1 == fp.index_sha1;
        if !fingerprint_ok {
            return Err(UeError::BookmarkMismatch(
                "container fingerprint differs from the bookmark".into(),
            ));
        }
        if b.trace_sha1 != composed.sha1 {
            return Err(UeError::BookmarkMismatch(
                "recomputed trace hash differs from the bookmark".into(),
            ));
        }
        if b.at > composed.steps.len() {
            return Err(UeError::BookmarkMismatch(
                "bookmark step past the trace end".into(),
            ));
        }
        for line in composed.suffix_lines(b.at) {
            println!("{line}");
        }
        return Ok(());
    }
    for line in composed.full_lines() {
        println!("{line}");
    }
    if let (Some(at), Some(bookmark_path)) = (opts.save_at, &opts.bookmark) {
        if at > composed.steps.len() {
            return Err(UeError::Usage(format!(
                "--save-at {at} is past the {}-step trace",
                composed.steps.len()
            )));
        }
        let b = trace::Bookmark {
            utoc_len: fp.len,
            toc_version: fp.version,
            chunk_count: fp.count,
            index_sha1: fp.index_sha1.clone(),
            map: map_path.to_string(),
            at,
            trace_sha1: composed.sha1.clone(),
        };
        std::fs::write(bookmark_path, b.to_json() + "\n")?;
        println!("bookmark {} at step {}", bookmark_path.display(), at);
    }
    Ok(())
}

fn load_bookmark(opts: &Options) -> Result<Option<trace::Bookmark>> {
    match &opts.resume {
        Some(path) => Ok(Some(trace::Bookmark::from_json(&std::fs::read_to_string(
            path,
        )?)?)),
        None => Ok(None),
    }
}

fn effective_opts(opts: &Options, bookmark: &Option<trace::Bookmark>) -> Options {
    Options {
        ooz: opts.ooz.clone(),
        map: opts
            .map
            .clone()
            .or_else(|| bookmark.as_ref().map(|b| b.map.clone())),
        limit: None,
        save_at: None,
        bookmark: None,
        resume: None,
    }
}

fn play(title_dir: &Path, opts: &Options) -> Result<()> {
    let (mut container, _) = open_primary(title_dir)?;
    // A resume names its map in the bookmark; honour it.
    let bookmark = load_bookmark(opts)?;
    let effective = effective_opts(opts, &bookmark);
    let (map_path, chunk_index, pkg, bytes) = choose_map(&mut container, &effective)?;
    let composed = trace::compose(&pkg, &bytes)?;
    let utoc_len = std::fs::metadata(&container.utoc_path)?.len();
    let chunk_id = container.toc.chunk_ids[chunk_index as usize];
    println!(
        "map {map_path} chunk {chunk_index} id {:016x} type {}",
        chunk_id.hash, chunk_id.chunk_type
    );
    let fp = Fingerprint {
        len: utoc_len,
        version: container.toc.version,
        count: container.toc.chunk_records.len(),
        index_sha1: hex(&container.toc.index_sha1),
    };
    finish_play(&composed, opts, &bookmark, &fp, &map_path)
}

/// An entry-path → entry-index map for companion lookups.
fn entry_map(pak: &pak::Pak) -> std::collections::HashMap<String, usize> {
    pak.entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.path.clone(), i))
        .collect()
}

/// Extract a package file's logical bytes: the entry
/// itself, plus its `.uexp` companion appended when one
/// exists — UE4 packages split the summary (in `.uasset`/
/// `.umap`) from the export payloads (in `.uexp`), and the
/// serial offsets address the concatenated stream.
fn extract_package_bytes(
    pak: &mut pak::Pak,
    map: &std::collections::HashMap<String, usize>,
    index: usize,
    path: &str,
    ooz: Option<&Path>,
) -> Result<Vec<u8>> {
    let mut bytes = pak.extract(index, ooz)?;
    let lower = path.to_lowercase();
    for ext in [".uasset", ".umap"] {
        if lower.ends_with(ext) {
            let companion = format!("{}.uexp", &path[..path.len() - ext.len()]);
            if let Some(companion_index) = map.get(&companion) {
                bytes.extend_from_slice(&pak.extract(*companion_index, ooz)?);
            }
        }
    }
    Ok(bytes)
}

/// Extract one named entry from a pak with full
/// verification (header cross-check + stored SHA-1 +
/// decode) and report its payload size and SHA-1.
fn extract_pak(pak_path: &Path, want: &str, opts: &Options) -> Result<()> {
    let mut pak = pak::Pak::open(pak_path)?;
    let index = pak
        .entries
        .iter()
        .position(|e| e.path == want)
        .ok_or_else(|| UeError::MapNotFound(want.to_string()))?;
    let bytes = pak.extract(index, opts.ooz.as_deref())?;
    println!(
        "extracted {} size {} sha1 {}",
        want,
        bytes.len(),
        sha1::sha1_hex(&bytes)
    );
    Ok(())
}

fn census_pak(pak_path: &Path, opts: &Options, rest: &[PathBuf]) -> Result<()> {
    let mut pak = pak::Pak::open(pak_path)?;
    println!("container {}", pak.path.display());
    for extra in rest {
        println!("also-present {}", extra.display());
    }
    let methods: Vec<String> = pak
        .footer
        .method_slots
        .iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect();
    println!(
        "pak version {} footer-bytes {} entries {} mount {} index {} methods {}",
        pak.footer.version,
        pak.footer.footer_bytes,
        pak.entries.len(),
        pak.mount,
        pak.form.label(),
        if methods.is_empty() {
            "-".to_string()
        } else {
            methods.join(",")
        },
    );
    if pak.form == pak::IndexForm::Encoded {
        let phi = pak
            .phi
            .map(|(o, s)| format!("{o}+{s}"))
            .unwrap_or_else(|| "-".to_string());
        let fdi = pak
            .fdi
            .map(|(o, s)| format!("{o}+{s}"))
            .unwrap_or_else(|| "-".to_string());
        println!("index seed {} phi {} fdi {}", pak.path_hash_seed, phi, fdi);
    }
    // Owned copy: extraction borrows the pak mutably.
    let entries = pak.entries.clone();
    let map = entry_map(&pak);
    let mut packages = 0usize;
    let mut errors = 0usize;
    for (i, entry) in entries.iter().enumerate() {
        if entry.deleted {
            println!("file {} deleted", entry.path);
            continue;
        }
        let method = pak
            .method_name(entry.method_index)
            .unwrap_or_else(|| format!("#{}", entry.method_index));
        println!(
            "file {} offset {} stored {} size {} method {}",
            entry.path, entry.offset, entry.compressed_size, entry.uncompressed_size, method
        );
        let lower = entry.path.to_lowercase();
        if !lower.ends_with(".uasset") && !lower.ends_with(".umap") {
            continue;
        }
        if opts.limit.map(|l| packages + errors >= l).unwrap_or(false) {
            continue;
        }
        match extract_package_bytes(&mut pak, &map, i, &entry.path, opts.ooz.as_deref()) {
            Ok(bytes) => match legacy::parse_package(&bytes, &entry.path) {
                Ok(pkg) => {
                    println!(
                        "package {} name {} dialect {} legacy {} names {} imports {} exports {}",
                        entry.path,
                        pkg.name,
                        pkg.dialect_label(),
                        pkg.legacy_version,
                        pkg.names.len(),
                        pkg.imports.len(),
                        pkg.exports.len()
                    );
                    packages += 1;
                }
                Err(e) => {
                    println!("package-error {} {e}", entry.path);
                    errors += 1;
                }
            },
            Err(e) => {
                println!("package-error {} {e}", entry.path);
                errors += 1;
            }
        }
    }
    println!(
        "census packages {} errors {} files {}",
        packages,
        errors,
        entries.len()
    );
    Ok(())
}

/// A chosen pak map: container path, entry index, the
/// parsed package, and its extracted bytes.
type PakMapChoice = (String, usize, legacy::LegacyPackage, Vec<u8>);

/// Choose the game map in a pak: the --map path, or the
/// .umap under the project's Content with the most exports
/// (project maps first, Engine maps as fallback — the
/// stage-one rule). The choice is printed by the caller.
fn choose_map_pak(pak: &mut pak::Pak, opts: &Options) -> Result<PakMapChoice> {
    let paths: Vec<(String, usize)> = pak
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.deleted)
        .map(|(i, e)| (e.path.clone(), i))
        .collect();
    let map = entry_map(pak);
    if let Some(want) = &opts.map {
        let entry = paths
            .iter()
            .find(|(p, _)| p == want)
            .ok_or_else(|| UeError::MapNotFound(want.clone()))?;
        let index = entry.1;
        let bytes = extract_package_bytes(pak, &map, index, want, opts.ooz.as_deref())?;
        let pkg = legacy::parse_package(&bytes, want)?;
        return Ok((want.clone(), index, pkg, bytes));
    }
    for project_only in [true, false] {
        let mut best: Option<PakMapChoice> = None;
        for (path, index) in &paths {
            if !path.to_lowercase().ends_with(".umap") {
                continue;
            }
            if project_only && (path.starts_with("Engine/") || path.contains("/Engine/Content/")) {
                continue;
            }
            let bytes = extract_package_bytes(pak, &map, *index, path, opts.ooz.as_deref())?;
            if let Ok(pkg) = legacy::parse_package(&bytes, path) {
                let better = match &best {
                    None => true,
                    Some((_, _, best_pkg, _)) => pkg.exports.len() > best_pkg.exports.len(),
                };
                if better {
                    best = Some((path.clone(), *index, pkg, bytes));
                }
            }
        }
        if best.is_some() {
            return best.ok_or_else(|| UeError::MapNotFound("unreachable".into()));
        }
    }
    Err(UeError::MapNotFound(
        "no parseable .umap package in the pak".into(),
    ))
}

fn play_pak(pak_path: &Path, opts: &Options) -> Result<()> {
    let mut pak = pak::Pak::open(pak_path)?;
    let bookmark = load_bookmark(opts)?;
    let effective = effective_opts(opts, &bookmark);
    let (map_path, entry_index, pkg, bytes) = choose_map_pak(&mut pak, &effective)?;
    let composed = trace::compose_legacy(&pkg, &bytes)?;
    let entry_offset = pak.entries[entry_index].offset;
    println!("map {map_path} entry {entry_index} offset {entry_offset}");
    let fp = Fingerprint {
        len: pak.len,
        version: pak.footer.version,
        count: pak.entries.len(),
        index_sha1: hex(&pak.footer.index_sha1),
    };
    finish_play(&composed, opts, &bookmark, &fp, &map_path)
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let verb = args.first().cloned().unwrap_or_default();
    if !matches!(verb.as_str(), "census" | "play" | "extract") {
        return Err(UeError::Usage(format!(
            "verb must be census, play or extract, got '{verb}'"
        )));
    }
    let (dir, second, opts) = parse_options(&args[1..])?;
    let target = Path::new(&dir);
    if verb == "extract" {
        let want = second
            .ok_or_else(|| UeError::Usage("extract needs a .pak file and an entry path".into()))?;
        return extract_pak(target, &want, &opts);
    }
    // A direct .pak file path routes to the pak verbs.
    if target.is_file()
        && target
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase().ends_with(".pak"))
            .unwrap_or(false)
    {
        return match verb.as_str() {
            "census" => census_pak(target, &opts, &[]),
            _ => play_pak(target, &opts),
        };
    }
    // A title directory routes to IoStore when it carries a
    // game .utoc (IoStore titles also carry stub paks; the
    // IoStore route stays primary, as in stage one), and to
    // the pak route when it carries only paks.
    if iostore::find_containers(target).is_err()
        && let Ok(paks) = pak::find_paks(target)
    {
        let (primary, rest) = paks.split_first().expect("non-empty");
        return match verb.as_str() {
            "census" => census_pak(primary, &opts, rest),
            _ => play_pak(primary, &opts),
        };
    }
    match verb.as_str() {
        "census" => census(target, &opts),
        _ => play(target, &opts),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::from(0),
        Err(UeError::Usage(m)) => {
            eprintln!("usage: {m}");
            eprintln!(
                "ue-player census|play <title-dir|.pak> [--ooz <path>] [--map <path>] [--limit <n>] [--save-at <n> --bookmark <file>] [--resume <file>]; ue-player extract <pak> <entry-path>"
            );
            ExitCode::from(64)
        }
        Err(e) => {
            eprintln!("error {e}");
            ExitCode::from(2)
        }
    }
}
