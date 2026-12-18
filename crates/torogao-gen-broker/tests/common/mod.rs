//! Shared descriptor-hygiene helpers for the broker's
//! integration tests: planting a descriptor that WILL cross
//! exec (the way an outside launcher such as flock(1) leaves
//! one) and censusing a child's descriptor table for it.
//!
//! The 2026-12-07 incident (T8 record §4): a finished
//! contract run's broker and stub children, orphaned when
//! their test process was killed, held the estate
//! heavy-compute lock for ~3 h through an inherited
//! descriptor. These helpers exist so the regression tests
//! can prove no child of this crate holds a planted
//! descriptor.

use std::path::{Path, PathBuf};

/// A python child that reports whether it holds a descriptor
/// pointing at the path named in argv[2], writing YES or NO
/// to the file named in argv[1].
pub const FD_PROBE: &str = r#"
import os, sys
out, target = sys.argv[1], sys.argv[2]
held = "NO"
for name in os.listdir("/proc/self/fd"):
    try:
        if os.readlink("/proc/self/fd/" + name) == target:
            held = "YES"
    except OSError:
        pass
with open(out, "w") as f:
    f.write(held)
"#;

/// A self-contained positive-control driver: opens the path
/// named in argv[3], marks the descriptor inheritable (the
/// state flock(1) leaves a lock descriptor in), and execs
/// the probe (script argv[1], verdict argv[2]). The probe
/// must answer YES — otherwise a clean census elsewhere
/// proves nothing.
pub const FD_DRIVER: &str = r#"
import os, sys
fd = os.open(sys.argv[3], os.O_RDONLY)
os.set_inheritable(fd, True)
os.execvp("python3", ["python3", sys.argv[1], sys.argv[2], sys.argv[3]])
"#;

/// Open `path` and clear FD_CLOEXEC on the descriptor, the
/// state an outside launcher leaves a descriptor in (Rust's
/// own opens are close-on-exec, which would never reproduce
/// the incident). Keep the returned File alive for as long
/// as the plant must be held.
#[allow(unsafe_code)]
pub fn plant_inheritable_fd(path: &Path) -> std::fs::File {
    use std::os::unix::io::AsRawFd;
    let file = std::fs::File::open(path).expect("plant file opens");
    // SAFETY: fcntl on a descriptor this process owns (the
    // File above, kept alive by the caller); F_SETFD changes
    // only what exec does with the descriptor.
    unsafe {
        let fd = file.as_raw_fd();
        let flags = libc::fcntl(fd, libc::F_GETFD);
        assert!(flags >= 0, "plant: fcntl F_GETFD failed");
        let rc = libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
        assert_eq!(rc, 0, "plant: fcntl F_SETFD failed");
    }
    file
}

/// Whether any descriptor of process `pid` points at `path`
/// (an exact /proc/<pid>/fd readlink match).
pub fn fd_points_at(pid: u32, path: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    entries.flatten().any(|entry| {
        std::fs::read_link(entry.path())
            .map(|target| target == path)
            .unwrap_or(false)
    })
}

/// A unique scratch directory for a hygiene test.
pub fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("torogao-gen-broker-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}
