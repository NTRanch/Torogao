//! Descriptor hygiene of the broker binary itself: spawned
//! the way an outside launcher spawns it (plain exec, a
//! descriptor left inheritable — the state flock(1) leaves
//! its lock descriptor in), the broker must shed every
//! inherited descriptor above stderr at startup. In the
//! 2026-12-07 incident (T8 record §4) an orphaned broker
//! held the estate heavy-compute lock for ~3 h through such
//! a descriptor.

#![deny(unsafe_code)]

use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

mod common;

use common::{FD_DRIVER, FD_PROBE, fd_points_at, plant_inheritable_fd, scratch_dir};

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .expect("bind ephemeral")
        .local_addr()
        .expect("local addr")
        .port()
}

/// Kill and reap the child however the test ends.
struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Positive control: the probe machinery must SEE an
/// inheritable descriptor when one is deliberately handed
/// down (a self-contained driver opens the plant, marks it
/// inheritable, and execs the probe). Without this, the
/// broker test's clean census would prove nothing.
#[test]
fn an_unscrubbed_child_does_inherit() {
    let dir = scratch_dir("fdcontrol");
    let plant_path = dir.join("plant.bin");
    std::fs::write(&plant_path, b"plant").expect("plant file");
    let probe_path = dir.join("probe.py");
    std::fs::write(&probe_path, FD_PROBE).expect("probe script");
    let verdict_path = dir.join("verdict.txt");
    let mut control = Command::new("python3")
        .args([
            "-c",
            FD_DRIVER,
            probe_path.to_str().expect("probe path"),
            verdict_path.to_str().expect("verdict path"),
            plant_path.to_str().expect("plant path"),
        ])
        .spawn()
        .expect("control spawns");
    control.wait().expect("control exits");
    assert_eq!(
        std::fs::read_to_string(&verdict_path).expect("verdict"),
        "YES",
        "positive control: the probe must see an inheritable descriptor"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn broker_sheds_inherited_descriptors() {
    let dir = scratch_dir("fdbroker");
    let plant_path = dir.join("plant.bin");
    std::fs::write(&plant_path, b"plant").expect("plant file");
    let headroom_path = dir.join("headroom.json");
    std::fs::write(&headroom_path, "{\"free_mib\":45507,\"total_mib\":46068}")
        .expect("headroom file");
    let _plant = plant_inheritable_fd(&plant_path);
    let port = free_port();
    let work_dir = dir.join("work");
    // Deliberately a PLAIN spawn — no scrub anywhere: this
    // is the flock(1) launch shape, and the broker's own
    // startup sweep is the only thing that can save it.
    let mut broker = KillOnDrop(
        Command::new(env!("CARGO_BIN_EXE_torogao-gen-broker"))
            .args([
                "--port",
                &port.to_string(),
                "--work-dir",
                work_dir.to_str().expect("work path"),
                "--headroom-file",
                headroom_path.to_str().expect("headroom path"),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("broker spawns"),
    );
    // Wait until the broker is provably up (its listener
    // accepts): by then main() has run well past the sweep,
    // which is its first statement.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        assert!(
            broker.0.try_wait().expect("poll broker").is_none(),
            "broker exited before coming up"
        );
        assert!(Instant::now() < deadline, "broker did not come up");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        broker.0.try_wait().expect("poll broker").is_none(),
        "broker exited before the census"
    );
    assert!(
        !fd_points_at(broker.0.id(), &plant_path),
        "broker inherited the planted descriptor"
    );
    drop(broker);
    let _ = std::fs::remove_dir_all(&dir);
}
