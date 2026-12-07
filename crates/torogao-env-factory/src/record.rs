//! The frozen level record: canonical text (`level-factory/1`),
//! byte-stable for a given (catalogue, spec) pair — assembling the
//! same spec twice yields identical bytes (the twin-run control),
//! and `verify` re-derives the freeze hash so one flipped byte in
//! the record is a named refusal (T-G7-shaped tamper control).

use crate::assemble::Assembled;
use crate::check::GateResult;
use crate::model::*;
use crate::sha256::sha256_hex;

fn lock_line(lock: &Lock) -> String {
    format!(
        "lock module={} character_height={} door_width={} palette_anchor={} light_anchor={}",
        lock.module, lock.character_height, lock.door_width, lock.palette_anchor, lock.light_anchor
    )
}

/// Emit the canonical record for an assembled, checked level.
/// The returned string ends with the `freeze_sha256` line.
pub fn emit_record(
    spec: &LevelSpec,
    catalogue: &Catalogue,
    asm: &Assembled,
    gates: &[GateResult],
) -> String {
    let mut out = String::new();
    out.push_str("level-factory/1\n");
    out.push_str(&format!("level {}\n", spec.level_id));
    let ll = lock_line(&spec.lock);
    out.push_str(&ll);
    out.push('\n');
    out.push_str(&format!("lock_sha256 {}\n", sha256_hex(ll.as_bytes())));

    let mut pieces: Vec<&PieceDef> = catalogue.pieces.iter().collect();
    pieces.sort_by(|a, b| a.id.cmp(&b.id));
    out.push_str(&format!("catalogue pieces={}\n", pieces.len()));
    for p in pieces {
        out.push_str(&format!(
            "piece {} role={} size={}x{} walkable={} blocking={} material={} palette={}\n",
            p.id,
            p.role,
            p.w,
            p.h,
            p.walkable.len(),
            p.blocking.len(),
            p.material_anchor,
            p.palette_anchor
        ));
    }
    for inst in &asm.instances {
        out.push_str(&format!(
            "placement {} piece={} floor={} at={},{} rot={} room={}\n",
            inst.index,
            inst.piece_id,
            inst.floor,
            inst.origin.0,
            inst.origin.1,
            inst.rot,
            inst.room.as_deref().unwrap_or("-")
        ));
    }
    for (cell, class) in &asm.cells {
        let occ: Vec<String> = asm
            .occupants
            .get(cell)
            .map(|v| v.iter().map(|i| i.to_string()).collect())
            .unwrap_or_default();
        out.push_str(&format!(
            "cell {} {} {} {} occupants={}\n",
            cell.0,
            cell.1,
            cell.2,
            class.name(),
            occ.join(",")
        ));
    }
    let mut conns: Vec<_> = asm.connectors.iter().collect();
    conns.sort_by(|a, b| {
        (a.instance, &a.name, a.side.name()).cmp(&(b.instance, &b.name, b.side.name()))
    });
    for c in conns {
        let cells: Vec<String> = c
            .cells
            .iter()
            .map(|(f, x, y)| format!("{f}:{x},{y}"))
            .collect();
        out.push_str(&format!(
            "connector {} {} {} side={} kind={} external={} cells={}\n",
            c.instance,
            c.piece_id,
            c.name,
            c.side.name(),
            c.kind,
            c.external,
            cells.join(";")
        ));
    }
    for (room, cells) in &asm.rooms {
        out.push_str(&format!("room {room} walkable_cells={}\n", cells.len()));
    }
    for s in &spec.spawns {
        out.push_str(&format!(
            "spawn {} {},{},{}\n",
            s.name, s.floor, s.at.0, s.at.1
        ));
    }
    for e in &spec.exits {
        out.push_str(&format!(
            "exit {} {},{},{} target={}\n",
            e.name, e.floor, e.at.0, e.at.1, e.target
        ));
    }
    for i in &spec.interactives {
        out.push_str(&format!(
            "interactive {} {},{},{}\n",
            i.id, i.floor, i.at.0, i.at.1
        ));
    }
    for g in gates {
        out.push_str(&format!(
            "gate {} {}\n",
            g.gate,
            if g.pass { "PASS" } else { "FAIL" }
        ));
        for line in &g.evidence {
            out.push_str(&format!("gate-evidence {} {}\n", g.gate, line));
        }
    }
    let freeze = sha256_hex(out.as_bytes());
    out.push_str(&format!("freeze_sha256 {freeze}\n"));
    out
}

/// Verify a frozen record: recompute the lock hash and the freeze
/// hash from the record's own bytes. Any mismatch is a refusal
/// naming the check that failed.
pub fn verify_record(text: &str) -> Result<String, Refusal> {
    let freeze_pos = text
        .rfind("freeze_sha256 ")
        .ok_or_else(|| Refusal("record carries no freeze_sha256 line".to_string()))?;
    let claimed = text[freeze_pos + "freeze_sha256 ".len()..]
        .trim()
        .to_string();
    let actual = sha256_hex(&text.as_bytes()[..freeze_pos]);
    if claimed != actual {
        return refuse(format!(
            "freeze hash mismatch: record claims {claimed}, its bytes hash to {actual}"
        ));
    }
    // Lock pin: the lock line must hash to the recorded lock_sha256.
    let mut lock_line_found: Option<&str> = None;
    let mut lock_hash_found: Option<&str> = None;
    for line in text.lines() {
        if line.starts_with("lock ") {
            lock_line_found = Some(line);
        }
        if let Some(rest) = line.strip_prefix("lock_sha256 ") {
            lock_hash_found = Some(rest.trim());
        }
    }
    let (Some(ll), Some(lh)) = (lock_line_found, lock_hash_found) else {
        return refuse("record is missing its lock line or lock_sha256 line");
    };
    if sha256_hex(ll.as_bytes()) != lh {
        return refuse("lock hash mismatch: the lock line does not hash to lock_sha256");
    }
    Ok(claimed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assemble::assemble;
    use crate::check::check_all;

    fn build() -> String {
        let cat = Catalogue::load(
            r#"{"pieces":[{"id":"floor-2","w":2,"h":2,"role":"floor",
              "walkable":[[0,0],[1,0],[0,1],[1,1]],
              "material_anchor":"m","palette_anchor":"p"}]}"#,
        )
        .unwrap();
        let spec = LevelSpec::load(
            r#"{"level_id":"t","lock":{"module":1,"character_height":2,"door_width":1,
              "palette_anchor":"p","light_anchor":"l"},
              "placements":[{"piece":"floor-2","at":[0,0],"room":"r"}],
              "playable_bounds":[{"floor":0,"rect":[0,0,1,1]}],
              "spawns":[{"name":"s","at":[0,0]}],
              "exits":[{"name":"e","at":[1,1],"target":"outside"}]}"#,
        )
        .unwrap();
        let asm = assemble(&spec, &cat).unwrap();
        let gates = check_all(&spec, &asm);
        emit_record(&spec, &cat, &asm, &gates)
    }

    #[test]
    fn twin_run_byte_identical() {
        assert_eq!(build(), build());
    }

    #[test]
    fn verify_accepts_own_record() {
        let rec = build();
        assert!(verify_record(&rec).is_ok());
    }

    #[test]
    fn tampered_record_refused() {
        // T-G7-shaped control: flip one byte in the frozen record.
        let rec = build();
        let mut bytes = rec.clone().into_bytes();
        let pos = rec.find("walkable").unwrap();
        bytes[pos] = b'X';
        let tampered = String::from_utf8(bytes).unwrap();
        let err = verify_record(&tampered).unwrap_err();
        assert!(err.0.contains("freeze hash mismatch"), "{err}");
    }
}
