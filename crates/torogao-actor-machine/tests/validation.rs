//! Validation (positive) tests: the flows the machine exists to serve,
//! including the director-slaved pair B1's scene player needs, and the
//! MEC-5 strategy traits exercised as distinct types.

use actor_machine::{
    builtin_registry, resolve_hit, ActorMachine, BossHitStrategy, ChangeRequest,
    ConnectionStrategy, DefaultConnectionStrategy, DefaultHitStrategy, HitContext, HitPacket,
    HitStrategy, ProjectileConnectionStrategy, DIRECTOR_STATE,
};

fn machine() -> ActorMachine {
    ActorMachine::new(builtin_registry().expect("registry"), "tpl-leash-idle").expect("machine")
}

#[test]
fn requests_are_queued_and_inspectable_before_the_tick() {
    let mut m = machine();
    m.request(ChangeRequest::replace("tpl-engage", "target acquired"))
        .expect("queue");
    // Not applied yet — inspectable, and the current state is untouched.
    assert_eq!(m.current().name, "tpl-leash-idle");
    let pending = m.pending_requests();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].target, "tpl-engage");
    assert_eq!(pending[0].reason, "target acquired");
    m.tick().expect("tick");
    assert_eq!(m.current().name, "tpl-engage");
    assert_eq!(m.pending_requests().len(), 0);
}

#[test]
fn push_then_pop_restores_the_interrupted_state() {
    let mut m = machine();
    m.request(ChangeRequest::push("tpl-defend", "incoming attack"))
        .expect("queue push");
    m.tick().expect("tick");
    assert_eq!(m.current().name, "tpl-defend");
    assert_eq!(m.history().len(), 1);
    assert_eq!(m.history()[0].name, "tpl-leash-idle");
    m.request(ChangeRequest::pop("attack over"))
        .expect("queue pop");
    m.tick().expect("tick");
    assert_eq!(m.current().name, "tpl-leash-idle");
    assert_eq!(m.history().len(), 0);
}

#[test]
fn director_slaved_state_preserves_and_restores_the_interrupted_state() {
    let mut m = machine();
    m.request(ChangeRequest::replace("tpl-engage", "close in"))
        .expect("queue");
    m.tick().expect("tick");
    assert_eq!(m.current().name, "tpl-engage");

    m.enter_director_slaved().expect("slave to director");
    assert_eq!(m.current().name, DIRECTOR_STATE);
    assert_eq!(m.history().len(), 1);
    assert_eq!(m.history()[0].name, "tpl-engage");
    m.tick_n(10).expect("scene plays while slaved");
    assert_eq!(m.current().name, DIRECTOR_STATE);

    m.exit_director_slaved().expect("release from director");
    assert_eq!(m.current().name, "tpl-engage");
    assert_eq!(m.history().len(), 0);
}

#[test]
fn director_pair_also_works_as_queued_requests() {
    let mut m = machine();
    m.request(ChangeRequest::enter_director("scene starts"))
        .expect("queue enter");
    m.tick().expect("tick");
    assert_eq!(m.current().name, DIRECTOR_STATE);
    m.request(ChangeRequest::exit_director("scene ends"))
        .expect("queue exit");
    m.tick().expect("tick");
    assert_eq!(m.current().name, "tpl-leash-idle");
}

#[test]
fn timed_states_expire_along_the_reaction_chain() {
    let mut m = machine();
    m.request(ChangeRequest::replace("tpl-launched", "launch"))
        .expect("queue");
    m.tick_n(36).expect("air time");
    assert_eq!(m.current().name, "tpl-knocked-down");
    m.tick_n(48).expect("down time");
    assert_eq!(m.current().name, "tpl-getting-up");
    m.tick_n(24).expect("get-up time");
    assert_eq!(m.current().name, "tpl-leash-idle");
}

#[test]
fn death_is_terminal() {
    let mut m = machine();
    m.request(ChangeRequest::replace("tpl-death", "fatal hit"))
        .expect("queue");
    m.tick_n(600).expect("ticks");
    assert_eq!(m.current().name, "tpl-death");
}

fn ctx(range: i64, facing: i64, guarding: bool) -> HitContext {
    HitContext {
        range_milli: range,
        facing_milli: facing,
        target_guarding: guarding,
        target_airborne: false,
    }
}

fn packet() -> HitPacket {
    HitPacket {
        hp_damage: 100,
        poise_damage: 40,
        knockdown: true,
        stun_frames: 30,
    }
}

#[test]
fn connection_and_hit_strategies_are_separate_traits() {
    let melee = DefaultConnectionStrategy {
        max_range_milli: 2000,
    };
    let projectile = ProjectileConnectionStrategy {
        max_range_milli: 20_000,
    };
    // Same context: melee refuses on facing, projectile does not.
    let turned = ctx(1500, -500, false);
    assert!(!melee.evaluate(&turned).connected());
    assert!(projectile.evaluate(&turned).connected());
    // Out of range refuses for both.
    assert!(!melee.evaluate(&ctx(99_000, 1000, false)).connected());
    assert!(!projectile.evaluate(&ctx(99_000, 1000, false)).connected());
    assert_ne!(melee.name(), projectile.name());
}

#[test]
fn boss_hit_strategy_is_a_distinct_type_with_distinct_resolution() {
    let default = DefaultHitStrategy;
    let boss = BossHitStrategy;
    assert_ne!(default.name(), boss.name());
    let open = ctx(1000, 1000, false);
    let d = default.resolve(&open, &packet());
    let b = boss.resolve(&open, &packet());
    assert_eq!(d.hp_damage, 100);
    assert_eq!(d.poise_damage, 40);
    assert!(d.knockdown);
    assert_eq!(d.stun_frames, 30);
    // Boss: reduced damage, half poise, never knocked down, stun capped.
    assert_eq!(b.hp_damage, 75);
    assert_eq!(b.poise_damage, 20);
    assert!(!b.knockdown);
    assert_eq!(b.stun_frames, BossHitStrategy::STUN_CAP_FRAMES);
}

#[test]
fn resolve_hit_only_runs_the_hit_strategy_on_a_connected_hit() {
    let melee = DefaultConnectionStrategy {
        max_range_milli: 2000,
    };
    let boss = BossHitStrategy;
    assert!(resolve_hit(&melee, &boss, &ctx(99_000, 1000, false), &packet()).is_none());
    let resolved = resolve_hit(&melee, &boss, &ctx(1000, 1000, false), &packet())
        .expect("connected hit resolves");
    assert_eq!(resolved.hp_damage, 75);
}

#[test]
fn guarding_target_absorbs_the_hit_under_both_hit_strategies() {
    let guarded = ctx(1000, 1000, true);
    let d = DefaultHitStrategy.resolve(&guarded, &packet());
    assert!(d.guarded && d.hp_damage == 0 && !d.knockdown);
    let b = BossHitStrategy.resolve(&guarded, &packet());
    assert!(b.guarded && b.hp_damage == 0 && !b.knockdown);
}
