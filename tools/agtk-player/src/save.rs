//! Save-data parity: the runtime state serialised in the PGMMV
//! save family's key structure (the same top-level keys the
//! engine's own save files and the family's census of record use:
//! sceneData, playerDataList, initObjDataList,
//! initEndTakeoverObjList, reappearDataList, notReappearDataList,
//! commandReappearDataList, scriptPluginInternals), plus the
//! project-common stores the save plugins (016/021–027/045) and the
//! loadFile command operate on.
//!
//! The interpreter's own save slots are these documents; the
//! round-trip gate is snapshot -> stringify -> parse -> restore ->
//! snapshot with byte-identical output.
//!
//! Port extension (G-T14): the snapshot also carries a
//! `runnerData` section — world tick/frame, RNG state, link edge
//! memory, and per-instance runner positions — plus per-instance
//! `actionStarted`, `prevSwitches`, and animation state. A data-
//! only restore re-runs the current action's program from its
//! start; the resumed-execution gate (restore, then the hash chain
//! must match the uninterrupted run's suffix) needs the execution
//! state, so the port captures it. `loadFile` ignores the section,
//! as it ignores any key outside its own list.

use crate::interp::*;
use crate::json::{self, Json};
use std::collections::HashMap;

fn num_map_f64(m: &HashMap<i64, f64>) -> Json {
    let mut kv: Vec<(String, Json)> = m
        .iter()
        .map(|(k, v)| (k.to_string(), Json::Num(*v)))
        .collect();
    kv.sort_by(|a, b| {
        a.0.parse::<i64>()
            .unwrap_or(0)
            .cmp(&b.0.parse::<i64>().unwrap_or(0))
    });
    Json::Obj(kv)
}

fn num_map_bool(m: &HashMap<i64, bool>) -> Json {
    let mut kv: Vec<(String, Json)> = m
        .iter()
        .map(|(k, v)| (k.to_string(), Json::Bool(*v)))
        .collect();
    kv.sort_by(|a, b| {
        a.0.parse::<i64>()
            .unwrap_or(0)
            .cmp(&b.0.parse::<i64>().unwrap_or(0))
    });
    Json::Obj(kv)
}

fn instance_json(_w: &World, inst: &Instance) -> Json {
    json::obj(vec![
        ("objectId", Json::Num(inst.object_id as f64)),
        ("instanceId", Json::Num(inst.uid as f64)),
        ("partId", Json::Num(inst.part_id as f64)),
        ("x", Json::Num(inst.x)),
        ("y", Json::Num(inst.y)),
        ("actionId", Json::Num(inst.action_id as f64)),
        ("actionStarted", Json::Num(inst.action_started as f64)),
        ("facing", Json::Num(inst.facing as f64)),
        ("visible", Json::Bool(inst.visible)),
        ("switches", num_map_bool(&inst.switches)),
        ("prevSwitches", num_map_bool(&inst.prev_switches)),
        ("variables", num_map_f64(&inst.vars)),
        (
            "anim",
            json::obj(vec![
                ("animId", Json::Num(inst.anim.anim_id as f64)),
                ("motionId", Json::Num(inst.anim.motion_id as f64)),
                ("directionId", Json::Num(inst.anim.direction_id as f64)),
                ("frameIdx", Json::Num(inst.anim.frame_idx as f64)),
                ("frameElapsed", Json::Num(inst.anim.frame_elapsed as f64)),
                ("loopsDone", Json::Num(inst.anim.loops_done as f64)),
                ("finished", Json::Bool(inst.anim.finished)),
            ]),
        ),
        ("vx", Json::Num(inst.vx)),
        ("vy", Json::Num(inst.vy)),
        ("prevActionId", Json::Num(inst.prev_action_id as f64)),
        (
            "lockTarget",
            Json::Num(inst.lock_target.map(|u| u as f64).unwrap_or(-1.0)),
        ),
        (
            "parent",
            Json::Num(inst.parent.map(|u| u as f64).unwrap_or(-1.0)),
        ),
        ("invincibleUntil", Json::Num(inst.invincible_until as f64)),
        ("lastHitTick", Json::Num(inst.last_hit_tick as f64)),
        ("onGround", Json::Bool(inst.on_ground)),
        (
            "touch",
            json::obj(vec![
                ("left", Json::Bool(inst.touch.left)),
                ("right", Json::Bool(inst.touch.right)),
                ("top", Json::Bool(inst.touch.top)),
                ("bottom", Json::Bool(inst.touch.bottom)),
            ]),
        ),
        ("moveMode", move_mode_json(inst)),
    ])
}

fn move_mode_json(inst: &Instance) -> Json {
    match &inst.move_mode {
        MoveMode::None => json::obj(vec![("mode", Json::Num(0.0))]),
        MoveMode::Timed {
            kind,
            until,
            vx,
            vy,
            target_uid,
        } => json::obj(vec![
            ("mode", Json::Num(1.0)),
            ("kind", Json::Num(*kind as f64)),
            ("until", Json::Num(*until as f64)),
            ("vx", Json::Num(*vx)),
            ("vy", Json::Num(*vy)),
            (
                "target",
                Json::Num(target_uid.map(|u| u as f64).unwrap_or(-1.0)),
            ),
        ]),
    }
}

fn runner_json(r: &Runner) -> Json {
    json::obj(vec![
        ("pc", Json::Num(r.pc as f64)),
        ("waitUntil", Json::Num(r.wait_until as f64)),
        ("done", Json::Bool(r.done)),
    ])
}

/// Execution state beyond the data stores: without it a restore
/// restarts every live action program from its first command.
fn runner_data(w: &World) -> Json {
    let mut link_prev: Vec<(u64, i64, bool)> =
        w.link_prev.iter().map(|((u, l), v)| (*u, *l, *v)).collect();
    link_prev.sort();
    let instances: Vec<Json> = w
        .instances
        .iter()
        .filter(|i| i.alive)
        .map(|inst| {
            let main = match &inst.runner {
                Some(r) => runner_json(r),
                None => Json::Null,
            };
            let common: Vec<Json> = inst
                .common_runners
                .iter()
                .map(|(id, r)| {
                    let mut j = runner_json(r);
                    if let Json::Obj(mut kv) = j {
                        kv.push(("id".into(), Json::Num(*id as f64)));
                        j = Json::Obj(kv);
                    }
                    j
                })
                .collect();
            json::obj(vec![
                ("instanceId", Json::Num(inst.uid as f64)),
                ("main", main),
                ("common", Json::Arr(common)),
            ])
        })
        .collect();
    json::obj(vec![
        ("tick", Json::Num(w.tick as f64)),
        ("frameNo", Json::Num(w.frame_no as f64)),
        ("rng", Json::Num(w.rng.0 as f64)),
        ("prevGSwitches", num_map_bool(&w.prev_g_switches)),
        (
            "linkPrev",
            Json::Arr(
                link_prev
                    .iter()
                    .map(|(u, l, v)| {
                        Json::Arr(vec![
                            Json::Num(*u as f64),
                            Json::Num(*l as f64),
                            Json::Bool(*v),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("instances", Json::Arr(instances)),
    ])
}

pub fn snapshot(w: &World) -> Json {
    let player = w
        .instances
        .iter()
        .find(|i| i.object_id == w.proj.player_object_id && i.alive)
        .map(|i| instance_json(w, i));
    let objs: Vec<Json> = w
        .instances
        .iter()
        .filter(|i| i.alive)
        .map(|i| instance_json(w, i))
        .collect();
    let mut internals: Vec<(String, Json)> = w
        .plugins
        .internals
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    internals.sort_by(|a, b| a.0.cmp(&b.0));
    // plugin runtime state that the engine persists via plugin
    // internals: minimap visited scenes + shown flag. With a
    // JS host attached, plugin 3's real internal (synced from
    // the realm after every entry) already carries this state;
    // the synthetic entry is the no-engine seam's stand-in.
    if w.js.is_none() {
        internals.push((
        "minimap".into(),
        json::obj(vec![
            (
                "visitedSceneId",
                Json::Arr(
                    w.plugins
                        .minimap_visited
                        .iter()
                        .map(|s| Json::Num(*s as f64))
                        .collect(),
                ),
            ),
            ("shown", Json::Bool(w.plugins.minimap_shown)),
        ]),
        ));
    }
    json::obj(vec![
        (
            "sceneData",
            json::obj(vec![("sceneId", Json::Num(w.scene_id as f64))]),
        ),
        ("playerDataList", Json::Arr(player.into_iter().collect())),
        ("initObjDataList", Json::Arr(objs)),
        ("initEndTakeoverObjList", Json::Arr(vec![])),
        ("reappearDataList", Json::Arr(vec![])),
        ("notReappearDataList", Json::Arr(vec![])),
        ("commandReappearDataList", Json::Arr(vec![])),
        ("projectCommonSwitches", num_map_bool(&w.g_switches)),
        ("projectCommonVariables", num_map_f64(&w.g_vars)),
        ("scriptPluginInternals", Json::Obj(internals)),
        ("runnerData", runner_data(w)),
    ])
}

pub fn restore(w: &mut World, save: &Json) {
    if let Some(Json::Obj(kv)) = save.get("projectCommonSwitches") {
        for (k, v) in kv {
            if let (Ok(id), Some(b)) = (k.parse::<i64>(), v.as_bool()) {
                w.g_switches.insert(id, b);
            }
        }
    }
    if let Some(Json::Obj(kv)) = save.get("projectCommonVariables") {
        for (k, v) in kv {
            if let (Ok(id), Some(n)) = (k.parse::<i64>(), v.as_f64()) {
                w.g_vars.insert(id, n);
            }
        }
    }
    if let Some(Json::Obj(kv)) = save.get("scriptPluginInternals") {
        for (k, v) in kv {
            if k == "minimap" {
                if let Some(Json::Arr(a)) = v.get("visitedSceneId") {
                    w.plugins.minimap_visited = a.iter().filter_map(|x| x.as_i64()).collect();
                }
                w.plugins.minimap_shown = v.b("shown", false);
            } else if let Ok(id) = k.parse::<i64>() {
                w.plugins.internals.insert(id, v.clone());
            }
        }
    }
    let scene_id = save
        .get("sceneData")
        .and_then(|s| s.get("sceneId"))
        .and_then(|v| v.as_i64())
        .unwrap_or(-1);
    if scene_id >= 0 {
        w.load_scene(scene_id);
    }
    // Rebuild the instance list in the saved order: scene instances
    // are matched by part id; saved instances with no part (spawned
    // at runtime) are re-spawned. Saved instance ids are restored
    // verbatim so a re-snapshot is byte-identical.
    if let Some(Json::Arr(list)) = save.get("initObjDataList") {
        let mut by_part: HashMap<i64, Instance> = HashMap::new();
        for inst in w.instances.drain(..) {
            by_part.insert(inst.part_id, inst);
        }
        let mut max_uid = 0u64;
        for entry in list.iter() {
            let part_id = entry.i("partId", -1);
            let object_id = entry.i("objectId", -1);
            let saved_uid = entry.i("instanceId", -1);
            let from_part = if part_id >= 0 {
                by_part
                    .remove(&part_id)
                    .filter(|i| i.object_id == object_id)
            } else {
                None
            };
            let idx = match from_part {
                Some(inst) => {
                    w.instances.push(inst);
                    w.instances.len() - 1
                }
                None => {
                    // spawn_object appends the new instance; take
                    // its position directly (idx_of would be wrong
                    // here: forced uids below can collide with the
                    // spawn counter's next values).
                    let before = w.instances.len();
                    let uid = w.spawn_object(
                        object_id,
                        entry.f("x", 0.0),
                        entry.f("y", 0.0),
                        entry.i("actionId", -1),
                        None,
                    );
                    match uid {
                        Some(_) if w.instances.len() > before => w.instances.len() - 1,
                        _ => continue,
                    }
                }
            };
            {
                let inst = &mut w.instances[idx];
                inst.x = entry.f("x", inst.x);
                inst.y = entry.f("y", inst.y);
                inst.facing = entry.i("facing", inst.facing);
                inst.visible = entry.b("visible", inst.visible);
                if saved_uid >= 0 {
                    inst.uid = saved_uid as u64;
                    max_uid = max_uid.max(saved_uid as u64);
                    if w.next_uid <= saved_uid as u64 {
                        w.next_uid = saved_uid as u64 + 1;
                    }
                }
                // The saved document is the whole state: clear the
                // spawn-time defaults before applying it, or entries
                // the spawn initialised and the save lacks leak in.
                inst.switches.clear();
                if let Some(Json::Obj(kv)) = entry.get("switches") {
                    for (k, v) in kv {
                        if let (Ok(id), Some(b)) = (k.parse::<i64>(), v.as_bool()) {
                            inst.switches.insert(id, b);
                        }
                    }
                }
                inst.vars.clear();
                if let Some(Json::Obj(kv)) = entry.get("variables") {
                    for (k, v) in kv {
                        if let (Ok(id), Some(n)) = (k.parse::<i64>(), v.as_f64()) {
                            inst.vars.insert(id, n);
                        }
                    }
                }
                inst.prev_switches.clear();
                if let Some(Json::Obj(kv)) = entry.get("prevSwitches") {
                    for (k, v) in kv {
                        if let (Ok(id), Some(b)) = (k.parse::<i64>(), v.as_bool()) {
                            inst.prev_switches.insert(id, b);
                        }
                    }
                }
            }
            let aid = entry.i("actionId", -1);
            if aid >= 0 && w.instances[idx].action_id != aid {
                w.set_action(idx, aid);
            }
            // set_action stamps action_started with the restoring
            // world's tick and resets the animation; the saved
            // values govern (wait-time conditions measure from
            // action_started, link conditions read anim.finished),
            // so apply both after it.
            w.instances[idx].action_started =
                entry.i("actionStarted", w.instances[idx].action_started);
            if let Some(a) = entry.get("anim") {
                let inst = &mut w.instances[idx];
                inst.anim.anim_id = a.i("animId", inst.anim.anim_id);
                inst.anim.motion_id = a.i("motionId", inst.anim.motion_id);
                inst.anim.direction_id = a.i("directionId", inst.anim.direction_id);
                inst.anim.frame_idx = a.i("frameIdx", inst.anim.frame_idx as i64) as usize;
                inst.anim.frame_elapsed = a.i("frameElapsed", inst.anim.frame_elapsed);
                inst.anim.loops_done = a.i("loopsDone", inst.anim.loops_done);
                inst.anim.finished = a.b("finished", inst.anim.finished);
            }
            {
                let inst = &mut w.instances[idx];
                inst.vx = entry.f("vx", inst.vx);
                inst.vy = entry.f("vy", inst.vy);
                inst.prev_action_id = entry.i("prevActionId", inst.prev_action_id);
                let lt = entry.i("lockTarget", -1);
                inst.lock_target = if lt >= 0 { Some(lt as u64) } else { None };
                let pa = entry.i("parent", -1);
                inst.parent = if pa >= 0 { Some(pa as u64) } else { None };
                inst.invincible_until = entry.i("invincibleUntil", inst.invincible_until);
                inst.last_hit_tick = entry.i("lastHitTick", inst.last_hit_tick);
                inst.on_ground = entry.b("onGround", inst.on_ground);
                if let Some(t) = entry.get("touch") {
                    inst.touch.left = t.b("left", inst.touch.left);
                    inst.touch.right = t.b("right", inst.touch.right);
                    inst.touch.top = t.b("top", inst.touch.top);
                    inst.touch.bottom = t.b("bottom", inst.touch.bottom);
                }
                if let Some(m) = entry.get("moveMode") {
                    inst.move_mode = match m.i("mode", 0) {
                        1 => MoveMode::Timed {
                            kind: m.i("kind", 0),
                            until: m.i("until", 0),
                            vx: m.f("vx", 0.0),
                            vy: m.f("vy", 0.0),
                            target_uid: {
                                let t = m.i("target", -1);
                                if t >= 0 { Some(t as u64) } else { None }
                            },
                        },
                        _ => MoveMode::None,
                    };
                }
            }
        }
        if max_uid >= w.next_uid {
            w.next_uid = max_uid + 1;
        }
    }
    // Execution state (port extension): restore the world clock,
    // RNG, link edge memory, and runner positions so a resumed run
    // continues the saved execution instead of restarting every
    // live action program. Absent in foreign saves — skipped then.
    if let Some(rd) = save.get("runnerData") {
        w.tick = rd.i("tick", w.tick);
        w.frame_no = rd.i("frameNo", w.frame_no);
        if let Some(r) = rd.get("rng").and_then(|v| v.as_f64()) {
            w.rng.0 = r as u64;
        }
        if let Some(Json::Obj(kv)) = rd.get("prevGSwitches") {
            for (k, v) in kv {
                if let (Ok(id), Some(b)) = (k.parse::<i64>(), v.as_bool()) {
                    w.prev_g_switches.insert(id, b);
                }
            }
        }
        if let Some(Json::Arr(list)) = rd.get("linkPrev") {
            for e in list {
                if let Some(a) = e.as_arr()
                    && a.len() == 3
                    && let (Some(u), Some(l), Some(v)) =
                        (a[0].as_i64(), a[1].as_i64(), a[2].as_bool())
                {
                    w.link_prev.insert((u as u64, l), v);
                }
            }
        }
        if let Some(Json::Arr(list)) = rd.get("instances") {
            for entry in list {
                let uid = entry.i("instanceId", -1);
                if uid < 0 {
                    continue;
                }
                let idx = match w.instances.iter().position(|i| i.uid == uid as u64) {
                    Some(i) => i,
                    None => continue,
                };
                match entry.get("main") {
                    Some(Json::Null) | None => {
                        w.instances[idx].runner = None;
                    }
                    Some(m) => {
                        if w.instances[idx].runner.is_none() {
                            let aid = w.instances[idx].action_id;
                            w.set_action(idx, aid);
                        }
                        if let Some(r) = &mut w.instances[idx].runner {
                            r.pc = m.i("pc", r.pc as i64) as usize;
                            r.wait_until = m.i("waitUntil", r.wait_until);
                            r.done = m.b("done", r.done);
                        }
                    }
                }
                if let Some(Json::Arr(commons)) = entry.get("common") {
                    let oid = w.instances[idx].object_id;
                    let defs: Vec<(i64, std::rc::Rc<Vec<crate::project::Cmd>>)> = w
                        .proj
                        .objects
                        .get(&oid)
                        .map(|o| {
                            o.common
                                .iter()
                                .map(|c| (c.id, std::rc::Rc::new(c.action.commands.clone())))
                                .collect()
                        })
                        .unwrap_or_default();
                    w.instances[idx].common_runners.clear();
                    for ce in commons {
                        let cid = ce.i("id", -1);
                        if let Some((_, cmds)) = defs.iter().find(|(id, _)| *id == cid) {
                            let mut r = Runner::new(cmds.clone(), format!("common {cid}"));
                            r.pc = ce.i("pc", 0) as usize;
                            r.wait_until = ce.i("waitUntil", 0);
                            r.done = ce.b("done", false);
                            w.instances[idx].common_runners.push((cid, r));
                        }
                    }
                }
            }
        }
    }
    w.save_data = Some(save.clone());
}
