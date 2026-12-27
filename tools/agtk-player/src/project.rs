//! Typed model over PGMMV project.json, extracted from the JSON DOM.
//! Folder trees are flattened exactly as the censuses of record do:
//! a node with a non-empty `children` array is a folder; anything
//! else is a leaf. Commands keep their raw JSON (payload under the
//! single non-bookkeeping key) so the census is exact and the
//! interpreter reads fields on demand.

use crate::json::Json;
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Cmd {
    pub id: i64,
    pub ty: i64,
    pub ignored: bool,
    pub raw: Json,
}

impl Cmd {
    /// The command payload: the value of the one key that is not
    /// id/commandType/ignored/instanceConfigurable (e.g. the object
    /// under `switchVariableChange`).
    pub fn payload(&self) -> Option<&Json> {
        self.raw.as_obj().and_then(|kv| {
            kv.iter()
                .find(|(k, _)| {
                    !matches!(
                        k.as_str(),
                        "id" | "commandType" | "ignored" | "instanceConfigurable"
                    )
                })
                .map(|(_, v)| v)
        })
    }
    pub fn payload_key(&self) -> Option<&str> {
        self.raw.as_obj().and_then(|kv| {
            kv.iter()
                .find(|(k, _)| {
                    !matches!(
                        k.as_str(),
                        "id" | "commandType" | "ignored" | "instanceConfigurable"
                    )
                })
                .map(|(k, _)| k.as_str())
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cond {
    pub id: i64,
    pub ty: i64,
    pub ignored: bool,
    pub cond_and: bool,
    pub not_flag: bool,
    pub raw: Json,
}

impl Cond {
    pub fn payload(&self) -> Option<&Json> {
        self.raw.as_obj().and_then(|kv| {
            kv.iter()
                .find(|(k, _)| {
                    !matches!(
                        k.as_str(),
                        "id" | "type" | "ignored" | "condAnd" | "notFlag"
                    )
                })
                .map(|(_, v)| v)
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct LinkDef {
    pub id: i64,
    pub from_kind: i64, // 0 = action, 2 = common action
    pub from_id: i64,
    pub to_kind: i64,
    pub to_id: i64,
    pub priority: i64,
    pub change_condition_type: i64,
    pub no_input: bool,
    pub use_input: bool,
    pub inputs: Vec<Json>,
    pub conds: Vec<Cond>,
}

#[derive(Clone, Debug, Default)]
pub struct ActionDef {
    pub id: i64,
    pub name: String,
    pub motion_id: i64,
    pub direction_id: i64,
    pub gravity_pct: f64,
    pub move_speed_pct: f64,
    pub width: f64,
    pub height: f64,
    pub commands: Vec<Cmd>,
}

#[derive(Clone, Debug, Default)]
pub struct CommonDef {
    pub id: i64,
    pub action: ActionDef,
    pub link: Option<LinkDef>,
    pub link2: Option<LinkDef>,
}

#[derive(Clone, Debug)]
pub struct SwitchDef {
    pub id: i64,
    pub name: String,
    pub initial: bool,
    pub to_be_saved: bool,
}

#[derive(Clone, Debug)]
pub struct VarDef {
    pub id: i64,
    pub name: String,
    pub initial: f64,
    pub to_be_saved: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Obj {
    pub id: i64,
    pub name: String,
    pub group: i64,
    pub obj_type: i64,
    pub operatable: bool,
    pub animation_id: i64,
    pub initial_action_id: i64,
    pub hp: f64,
    pub max_hp: f64,
    pub min_attack: f64,
    pub max_attack: f64,
    pub damage_variation: f64,
    pub critical: bool,
    pub critical_incidence: f64,
    pub critical_ratio: f64,
    pub gravity: f64,
    pub jump_speed: f64,
    pub h_move: f64,
    pub v_move: f64,
    pub fall_clamp: f64,
    pub limit_fall: bool,
    pub invincible_on_damaged: bool,
    pub invincible_duration300: i64,
    pub collide_tile: bool,
    pub disappear_when_hp0: bool,
    pub actions: HashMap<i64, ActionDef>,
    pub action_order: Vec<i64>,
    pub links: Vec<LinkDef>,
    pub common: Vec<CommonDef>,
    pub switches: Vec<SwitchDef>,
    pub variables: Vec<VarDef>,
    pub fire_bullet_settings: Vec<Json>,
}

#[derive(Clone, Debug, Default)]
pub struct Part {
    pub id: i64,
    pub object_id: i64,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub initial_action_id: i64,
    pub layer_index: i64,
    pub visible: bool,
    pub overrides: HashMap<i64, Vec<Cmd>>,
    pub common_overrides: HashMap<i64, Vec<Cmd>>,
    pub disappear: Vec<Cmd>,
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub id: i64,
    pub name: String,
    pub bgm_id: i64,
    pub gravity_accel: f64,
    pub horz_screens: i64,
    pub vert_screens: i64,
    pub parts: Vec<Part>,
    /// Wall bits per tile cell (only cells with any wall bit set).
    pub walls: HashMap<(i64, i64), u8>,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub count300: i64,
}

#[derive(Clone, Debug)]
pub struct Area {
    pub frame: i64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub valid: bool,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub ty: i64, // 0 wall, 1 hit, 2 attack, 3 connect
    pub areas: Vec<Area>,
}

#[derive(Clone, Debug)]
pub struct Direction {
    pub id: i64,
    pub direction_bit: i64,
    pub frames: Vec<Frame>,
    pub tracks: Vec<Track>,
}

impl Direction {
    pub fn total300(&self) -> i64 {
        self.frames.iter().map(|f| f.count300).sum()
    }
    /// Active area of a track at a given frame index: the last
    /// keyframe with frame <= frame_idx, if valid.
    pub fn area_at(&self, track_ty: i64, frame_idx: i64) -> Option<&Area> {
        let t = self.tracks.iter().find(|t| t.ty == track_ty)?;
        let mut best: Option<&Area> = None;
        for a in &t.areas {
            if a.frame <= frame_idx {
                best = Some(a);
            } else {
                break;
            }
        }
        best.filter(|a| a.valid && a.w > 0.0 && a.h > 0.0)
    }
}

#[derive(Clone, Debug)]
pub struct Motion {
    pub id: i64,
    pub name: String,
    pub infinite_loop: bool,
    pub loop_count: i64,
    pub directions: Vec<Direction>,
}

#[derive(Clone, Debug)]
pub struct Anim {
    pub id: i64,
    pub name: String,
    pub motions: HashMap<i64, Motion>,
}

#[derive(Clone, Debug)]
pub struct PluginDef {
    pub id: i64,
    pub name: String,
    pub filename: String,
    pub enabled: bool,
    pub param_value_json: Json,
    pub internal_json: Json,
}

#[derive(Clone, Debug, Default)]
pub struct Project {
    pub version: String,
    pub player_object_id: i64,
    pub tile_w: f64,
    pub tile_h: f64,
    pub screen_w: f64,
    pub screen_h: f64,
    pub mode30fps: bool,
    pub initial_locale: String,
    pub switches: Vec<SwitchDef>,
    pub variables: Vec<VarDef>,
    pub objects: HashMap<i64, Obj>,
    pub object_order: Vec<i64>,
    pub scenes: Vec<Scene>,
    pub animations: HashMap<i64, Anim>,
    pub texts: HashMap<i64, (String, Vec<(String, String)>)>,
    pub text_id_by_name: HashMap<String, i64>,
    pub plugins: Vec<PluginDef>,
    pub bgm_names: HashMap<i64, String>,
    pub se_names: HashMap<i64, String>,
    pub image_names: HashMap<i64, String>,
    /// Leaf counts per top-level list before folder-marker leaves
    /// (folder:true, no children) are filtered out — the census of
    /// record counts leaves; the loader counts entities.
    pub leaf_counts: HashMap<String, usize>,
    /// Transition-flow successors for scene termination: scene id ->
    /// the unique successor scene reachable through a flow link whose
    /// conditions are termination-only (sceneTerminated, no switch /
    /// time / input conditions). Scenes whose termination successor
    /// depends on switch state are absent — the player refuses those
    /// by name at runtime. Populated from `transitionFlow` in load().
    pub flow_next: HashMap<i64, i64>,
}

fn leaves(v: &Json) -> Vec<&Json> {
    let mut out = Vec::new();
    if let Some(arr) = v.as_arr() {
        for n in arr {
            walk_node(n, &mut out);
        }
    }
    out
}

fn walk_node<'a>(n: &'a Json, out: &mut Vec<&'a Json>) {
    let children = n.get("children");
    match children {
        Some(Json::Arr(c)) if !c.is_empty() => {
            for ch in c {
                walk_node(ch, out);
            }
        }
        _ => out.push(n),
    }
}

fn cmd_list(v: Option<&Json>) -> Vec<Cmd> {
    let mut out = Vec::new();
    if let Some(Json::Arr(a)) = v {
        for c in a {
            out.push(Cmd {
                id: c.i("id", 0),
                ty: c.i("commandType", -1),
                ignored: c.b("ignored", false),
                raw: c.clone(),
            });
        }
    }
    out
}

fn cond_list(v: Option<&Json>) -> Vec<Cond> {
    let mut out = Vec::new();
    if let Some(Json::Arr(a)) = v {
        for c in a {
            out.push(Cond {
                id: c.i("id", 0),
                ty: c.i("type", -1),
                ignored: c.b("ignored", false),
                cond_and: c.b("condAnd", true),
                not_flag: c.b("notFlag", false),
                raw: c.clone(),
            });
        }
    }
    out
}

fn link_of(v: &Json) -> LinkDef {
    let pair = v.get("typeIdPair");
    let (fk, fid, tk, tid) = match pair.and_then(|p| p.as_arr()) {
        Some(a) if a.len() == 2 => {
            let f = a[0].as_arr();
            let t = a[1].as_arr();
            (
                f.and_then(|x| x.first())
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0),
                f.and_then(|x| x.get(1))
                    .and_then(|x| x.as_i64())
                    .unwrap_or(-1),
                t.and_then(|x| x.first())
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0),
                t.and_then(|x| x.get(1))
                    .and_then(|x| x.as_i64())
                    .unwrap_or(-1),
            )
        }
        _ => (0, -1, 0, -1),
    };
    LinkDef {
        id: v.i("id", 0),
        from_kind: fk,
        from_id: fid,
        to_kind: tk,
        to_id: tid,
        priority: v.i("priority", 0),
        change_condition_type: v.i("changeConditionType", 0),
        no_input: v.b("noInput", false),
        use_input: v.b("useInput", false),
        inputs: v
            .get("inputConditionList")
            .and_then(|x| x.as_arr())
            .cloned()
            .unwrap_or_default(),
        conds: cond_list(v.get("linkConditionList")),
    }
}

fn action_of(v: &Json) -> ActionDef {
    ActionDef {
        id: v.i("id", -1),
        name: v.s("name"),
        motion_id: v.i("animMotionId", -1),
        direction_id: v.i("animDirectionId", -1),
        gravity_pct: v.f("gravity", 100.0),
        move_speed_pct: v.f("moveSpeed", 100.0),
        width: v.f("width", 0.0),
        height: v.f("height", 0.0),
        commands: cmd_list(v.get("objCommandList")),
    }
}

fn switch_defs(v: Option<&Json>) -> Vec<SwitchDef> {
    let mut out = Vec::new();
    if let Some(root) = v {
        for n in leaves(root) {
            if n.b("folder", false) {
                continue;
            }
            out.push(SwitchDef {
                id: n.i("id", -1),
                name: n.s("name"),
                initial: n.b("initialValue", false),
                to_be_saved: n.b("toBeSaved", false),
            });
        }
    }
    out
}

fn var_defs(v: Option<&Json>) -> Vec<VarDef> {
    let mut out = Vec::new();
    if let Some(root) = v {
        for n in leaves(root) {
            if n.b("folder", false) {
                continue;
            }
            out.push(VarDef {
                id: n.i("id", -1),
                name: n.s("name"),
                initial: n.f("initialValue", 0.0),
                to_be_saved: n.b("toBeSaved", false),
            });
        }
    }
    out
}

pub fn load(bytes: &[u8]) -> Result<Project, String> {
    let root = crate::json::parse(bytes)?;
    let mut p = Project {
        version: root.s("version"),
        tile_w: root.f("tileWidth", 24.0),
        tile_h: root.f("tileHeight", 24.0),
        screen_w: root.f("screenWidth", 1600.0),
        screen_h: root.f("screenHeight", 900.0),
        mode30fps: root.b("mode30Fps", false),
        initial_locale: root.s("initialLocale"),
        ..Default::default()
    };
    if let Some(pc) = root.get("playerCharacter").and_then(|x| x.as_arr())
        && let Some(first) = pc.first().and_then(|x| x.as_arr())
        && let Some(id) = first.first().and_then(|x| x.as_i64())
    {
        p.player_object_id = id;
    }
    for key in [
        "sceneList",
        "objectList",
        "animationList",
        "textList",
        "pluginList",
        "switchList",
        "variableList",
    ] {
        if let Some(l) = root.get(key) {
            p.leaf_counts.insert(key.to_string(), leaves(l).len());
        }
    }
    p.switches = switch_defs(root.get("switchList"));
    p.variables = var_defs(root.get("variableList"));

    // Transition flow: flow links key on flowScreen ids; sceneMenuId
    // maps a screen to its scene. A link is a termination successor
    // only when it fires on scene termination alone (no switch, time,
    // or input conditions attached).
    if let Some(tf) = root.get("transitionFlow") {
        let mut screen_scene: HashMap<i64, i64> = HashMap::new();
        if let Some(screens) = tf.get("flowScreenList").and_then(|x| x.as_arr()) {
            for s in screens {
                let sid = s.i("id", -1);
                let scene = s.i("sceneMenuId", -1);
                if sid >= 0 && scene >= 0 {
                    screen_scene.insert(sid, scene);
                }
            }
        }
        let mut succ: HashMap<i64, Vec<i64>> = HashMap::new();
        if let Some(links) = tf.get("flowLinkList").and_then(|x| x.as_arr()) {
            for l in links {
                if !l.b("sceneTerminated", false)
                    || l.b("switchVariableChanged", false)
                    || l.b("timeElapsed", false)
                    || l.b("useInput", false)
                {
                    continue;
                }
                if let Some(sv) = l
                    .get("switchVariableConditionList")
                    .and_then(|x| x.as_arr())
                    && !sv.is_empty()
                {
                    continue;
                }
                if let Some(ic) = l.get("inputConditionList").and_then(|x| x.as_arr())
                    && !ic.is_empty()
                {
                    continue;
                }
                let pair = match l.get("typeIdPair").and_then(|x| x.as_arr()) {
                    Some(p) if p.len() == 2 => p,
                    _ => continue,
                };
                let from = pair[0]
                    .as_arr()
                    .and_then(|a| a.get(1))
                    .and_then(|v| v.as_i64());
                let to = pair[1]
                    .as_arr()
                    .and_then(|a| a.get(1))
                    .and_then(|v| v.as_i64());
                if let (Some(f), Some(t)) = (from, to)
                    && let (Some(&fs), Some(&ts)) = (screen_scene.get(&f), screen_scene.get(&t))
                {
                    succ.entry(fs).or_default().push(ts);
                }
            }
        }
        for (scene, mut nexts) in succ {
            nexts.sort_unstable();
            nexts.dedup();
            if nexts.len() == 1 {
                p.flow_next.insert(scene, nexts[0]);
            }
        }
    }

    // tilesets for wall data
    let mut tilesets: HashMap<i64, (i64, Vec<i64>)> = HashMap::new();
    if let Some(tsl) = root.get("tilesetList") {
        for n in leaves(tsl) {
            if n.b("folder", false) {
                continue;
            }
            let walls: Vec<i64> = n
                .get("wallSetting")
                .and_then(|x| x.as_arr())
                .map(|a| a.iter().map(|x| x.as_i64().unwrap_or(0)).collect())
                .unwrap_or_default();
            tilesets.insert(n.i("id", -1), (n.i("horzTileCount", 0), walls));
        }
    }

    // objects
    if let Some(ol) = root.get("objectList") {
        for n in leaves(ol) {
            if n.b("folder", false) {
                continue;
            }
            let mut o = Obj {
                id: n.i("id", -1),
                name: n.s("name"),
                group: n.i("group", 0),
                obj_type: n.i("type", 0),
                operatable: n.b("operatable", false),
                animation_id: n.i("animationId", -1),
                initial_action_id: n.i("initialActionId", -1),
                hp: n.f("hp", 0.0),
                max_hp: n.f("maxHp", 0.0),
                min_attack: n.f("minAttack", 0.0),
                max_attack: n.f("maxAttack", 0.0),
                damage_variation: n.f("damageVariationValue", 0.0),
                critical: n.b("critical", false),
                critical_incidence: n.f("criticalIncidence", 0.0),
                critical_ratio: n.f("criticalRatio", 100.0),
                gravity: n.f("gravity", 0.0),
                jump_speed: n.f("jumpInitialSpeed", 0.0),
                h_move: n.f("horizontalMove", 0.0),
                v_move: n.f("verticalMove", 0.0),
                fall_clamp: n.f("maxFalldownAmount", 0.0),
                limit_fall: n.b("limitFalldownAmount", false),
                invincible_on_damaged: n.b("invincibleOnDamaged", false),
                invincible_duration300: n.i("invincibleDuration300", 0),
                collide_tile: n.b("collideWithTile", false),
                disappear_when_hp0: n.b("disappearWhenHp0", false),
                switches: switch_defs(n.get("switchList")),
                variables: var_defs(n.get("variableList")),
                fire_bullet_settings: n
                    .get("fireBulletSettingList")
                    .and_then(|x| x.as_arr())
                    .cloned()
                    .unwrap_or_default(),
                ..Default::default()
            };
            if let Some(Json::Arr(acts)) = n.get("actionList") {
                for a in acts {
                    let ad = action_of(a);
                    o.action_order.push(ad.id);
                    o.actions.insert(ad.id, ad);
                }
            }
            if let Some(Json::Arr(links)) = n.get("actionLinkList") {
                for l in links {
                    o.links.push(link_of(l));
                }
            }
            if let Some(Json::Arr(cas)) = n.get("commonActionSettingList") {
                for c in cas {
                    let action = c.get("objAction").map(action_of).unwrap_or_default();
                    o.common.push(CommonDef {
                        id: c.i("id", -1),
                        action,
                        link: c.get("objActionLink").map(link_of),
                        link2: c.get("objActionLink2").map(link_of),
                    });
                }
            }
            p.object_order.push(o.id);
            p.objects.insert(o.id, o);
        }
    }

    // scenes
    if let Some(sl) = root.get("sceneList") {
        for n in leaves(sl) {
            if n.b("folder", false) {
                continue;
            }
            let mut sc = Scene {
                id: n.i("id", -1),
                name: n.s("name"),
                bgm_id: n.i("bgmId", -1),
                gravity_accel: n.f("gravityAccel", 0.0),
                horz_screens: n.i("horzScreenCount", 1),
                vert_screens: n.i("vertScreenCount", 1),
                ..Default::default()
            };
            if let Some(Json::Arr(parts)) = n.get("scenePartList") {
                for pt in parts {
                    let mut part = Part {
                        id: pt.i("id", -1),
                        object_id: pt.i("objectId", -1),
                        name: pt.s("name"),
                        x: pt.f("x", 0.0),
                        y: pt.f("y", 0.0),
                        initial_action_id: pt.i("initialActionId", -1),
                        layer_index: pt.i("layerIndex", 0),
                        visible: pt.b("visible", true),
                        disappear: cmd_list(pt.get("disappearActionCommandList")),
                        ..Default::default()
                    };
                    if let Some(Json::Obj(m)) = pt.get("actionCommandListObject") {
                        for (k, v) in m {
                            if let Ok(aid) = k.parse::<i64>() {
                                part.overrides.insert(aid, cmd_list(Some(v)));
                            }
                        }
                    }
                    if let Some(Json::Obj(m)) = pt.get("commonActionCommandListObject") {
                        for (k, v) in m {
                            if let Ok(aid) = k.parse::<i64>() {
                                part.common_overrides.insert(aid, cmd_list(Some(v)));
                            }
                        }
                    }
                    sc.parts.push(part);
                }
            }
            for layer_key in ["layer1", "layer2", "layer3", "layer4"] {
                if let Some(tile) = n
                    .get(layer_key)
                    .and_then(|l| l.get("tile"))
                    .and_then(|t| t.as_obj())
                {
                    for (k, v) in tile {
                        let tsid = v.i("tilesetId", -1);
                        if let Some((horz, walls)) = tilesets.get(&tsid) {
                            let tx = v.i("x", 0);
                            let ty = v.i("y", 0);
                            let idx = (ty * horz + tx) as usize;
                            if let Some(&bits) = walls.get(idx)
                                && bits != 0
                            {
                                let mut parts = k.split(',');
                                if let (Some(cx), Some(cy)) = (parts.next(), parts.next())
                                    && let (Ok(cx), Ok(cy)) = (cx.parse::<i64>(), cy.parse::<i64>())
                                {
                                    *sc.walls.entry((cx, cy)).or_insert(0) |= bits as u8;
                                }
                            }
                        }
                    }
                }
            }
            p.scenes.push(sc);
        }
    }

    // animations
    if let Some(al) = root.get("animationList") {
        for n in leaves(al) {
            if n.b("folder", false) {
                continue;
            }
            let mut anim = Anim {
                id: n.i("id", -1),
                name: n.s("name"),
                motions: HashMap::new(),
            };
            if let Some(Json::Arr(mots)) = n.get("motionList") {
                for m in mots {
                    let mut mo = Motion {
                        id: m.i("id", -1),
                        name: m.s("name"),
                        infinite_loop: m.b("infiniteLoop", false),
                        loop_count: m.i("loopCount", 1),
                        directions: Vec::new(),
                    };
                    if let Some(Json::Arr(dirs)) = m.get("directionList") {
                        for d in dirs {
                            let mut dir = Direction {
                                id: d.i("id", -1),
                                direction_bit: d.i("directionBit", 0),
                                frames: Vec::new(),
                                tracks: Vec::new(),
                            };
                            if let Some(Json::Arr(fr)) = d.get("frameList") {
                                for f in fr {
                                    dir.frames.push(Frame {
                                        count300: f.i("frameCount300", 0),
                                    });
                                }
                            }
                            if let Some(Json::Arr(tl)) = d.get("timelineInfoList") {
                                for t in tl {
                                    let mut track = Track {
                                        ty: t.i("timelineType", -1),
                                        areas: Vec::new(),
                                    };
                                    if let Some(Json::Arr(al2)) = t.get("areaList") {
                                        for a in al2 {
                                            track.areas.push(Area {
                                                frame: a.i("frame", 0),
                                                x: a.f("x", 0.0),
                                                y: a.f("y", 0.0),
                                                w: a.f("width", 0.0),
                                                h: a.f("height", 0.0),
                                                valid: a.b("valid", false),
                                            });
                                        }
                                    }
                                    track.areas.sort_by_key(|a| a.frame);
                                    dir.tracks.push(track);
                                }
                            }
                            mo.directions.push(dir);
                        }
                    }
                    anim.motions.insert(mo.id, mo);
                }
            }
            p.animations.insert(anim.id, anim);
        }
    }

    // texts
    if let Some(tl) = root.get("textList") {
        for n in leaves(tl) {
            if n.b("folder", false) {
                continue;
            }
            let id = n.i("id", -1);
            let name = n.s("name");
            let mut locales = Vec::new();
            if let Some(Json::Obj(m)) = n.get("text") {
                for (k, v) in m {
                    if let Some(s) = v.as_str() {
                        locales.push((k.clone(), s.to_string()));
                    }
                }
            }
            p.text_id_by_name.insert(name.clone(), id);
            p.texts.insert(id, (name, locales));
        }
    }

    // plugins
    if let Some(pl) = root.get("pluginList") {
        for n in leaves(pl) {
            if n.b("folder", false) {
                continue;
            }
            p.plugins.push(PluginDef {
                id: n.i("id", -1),
                name: n.s("name"),
                filename: n.s("filename"),
                enabled: n.b("enabled", false),
                param_value_json: n.get("paramValueJson").cloned().unwrap_or(Json::Null),
                internal_json: n.get("internalJson").cloned().unwrap_or(Json::Null),
            });
        }
    }

    // id->name lists for transcripts
    for (key, map) in [
        ("bgmList", &mut p.bgm_names),
        ("seList", &mut p.se_names),
        ("imageList", &mut p.image_names),
    ] {
        if let Some(l) = root.get(key) {
            for n in leaves(l) {
                if n.b("folder", false) {
                    continue;
                }
                map.insert(n.i("id", -1), n.s("name"));
            }
        }
    }

    Ok(p)
}

/// Census over the loaded project: counts by scope and command type,
/// link-condition type counts — the numbers the parity gate checks
/// against the independent Python census.
pub struct Census {
    pub objects: usize,
    pub scenes: usize,
    pub animations: usize,
    pub motions: usize,
    pub actions: usize,
    pub links: usize,
    /// Non-`children` keys across object-action command objects —
    /// the counting rule of fathom's PGMMV census, reproduced so
    /// the two censuses reconcile number-for-number at that scope.
    pub object_cmd_keys: usize,
    pub cmd_by_scope: Vec<(String, usize)>,
    pub cmd_types: Vec<(i64, usize)>,
    pub cond_types: Vec<(i64, usize)>,
    pub total_commands: usize,
}

pub fn census(p: &Project) -> Census {
    use std::collections::BTreeMap;
    let mut types: BTreeMap<i64, usize> = BTreeMap::new();
    let mut conds: BTreeMap<i64, usize> = BTreeMap::new();
    let mut obj_cmds = 0usize;
    let mut obj_cmd_keys = 0usize;
    let mut common_cmds = 0usize;
    let mut scene_cmds = 0usize;
    let mut actions = 0usize;
    let mut links = 0usize;
    let mut motions = 0usize;
    for o in p.objects.values() {
        actions += o.actions.len();
        links += o.links.len();
        for a in o.actions.values() {
            for c in &a.commands {
                obj_cmds += 1;
                if let Some(kv) = c.raw.as_obj() {
                    obj_cmd_keys += kv.iter().filter(|(k, _)| k != "children").count();
                }
                *types.entry(c.ty).or_insert(0) += 1;
            }
        }
        for cm in &o.common {
            for c in &cm.action.commands {
                common_cmds += 1;
                *types.entry(c.ty).or_insert(0) += 1;
            }
        }
        for l in &o.links {
            for cd in &l.conds {
                *conds.entry(cd.ty).or_insert(0) += 1;
            }
        }
    }
    for s in &p.scenes {
        for part in &s.parts {
            for cmds in part.overrides.values() {
                for c in cmds {
                    scene_cmds += 1;
                    *types.entry(c.ty).or_insert(0) += 1;
                }
            }
            for cmds in part.common_overrides.values() {
                for c in cmds {
                    scene_cmds += 1;
                    *types.entry(c.ty).or_insert(0) += 1;
                }
            }
            for c in &part.disappear {
                scene_cmds += 1;
                *types.entry(c.ty).or_insert(0) += 1;
            }
        }
    }
    for a in p.animations.values() {
        motions += a.motions.len();
    }
    Census {
        objects: p.objects.len(),
        scenes: p.scenes.len(),
        animations: p.animations.len(),
        motions,
        actions,
        links,
        object_cmd_keys: obj_cmd_keys,
        cmd_by_scope: vec![
            ("object".into(), obj_cmds),
            ("common".into(), common_cmds),
            ("scene".into(), scene_cmds),
        ],
        cmd_types: types.into_iter().collect(),
        cond_types: conds.into_iter().collect(),
        total_commands: obj_cmds + common_cmds + scene_cmds,
    }
}
