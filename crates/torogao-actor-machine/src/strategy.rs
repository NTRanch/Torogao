//! MEC-5 — strategy-pattern hit resolution.
//!
//! *Connection* strategy (does the hit connect) is a separate trait
//! from *hit* strategy (what a connected hit does). Bosses get their
//! own hit-strategy **type** ([`BossHitStrategy`]) — never a boolean
//! flag on shared code. All quantities are integers (milli-units /
//! frame counts); resolution is pure and deterministic.

/// Everything a strategy may look at about one attempted hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitContext {
    /// Range from attacker to target, milli-units.
    pub range_milli: i64,
    /// Attacker facing toward the target: 1000 = dead-on, 0 = side-on,
    /// negative = behind.
    pub facing_milli: i64,
    /// Whether the target is currently guarding (in a defend state).
    pub target_guarding: bool,
    /// Whether the target is airborne (launched).
    pub target_airborne: bool,
}

/// The damage payload of one attack, as carried on an `attack/1`-style
/// record (typed HP/poise pair, MEC-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitPacket {
    pub hp_damage: i64,
    pub poise_damage: i64,
    /// The packet asks for a knockdown (record's knockdown policy
    /// already resolved to yes/no before this point).
    pub knockdown: bool,
    /// Stun the packet would inflict on a normal target, frames.
    pub stun_frames: u64,
}

/// Why a hit did or did not connect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionOutcome {
    Connected,
    OutOfRange,
    OffFacing,
}

impl ConnectionOutcome {
    #[must_use]
    pub fn connected(self) -> bool {
        self == Self::Connected
    }
}

/// What a connected hit does, after the hit strategy has had its say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitResolution {
    pub hp_damage: i64,
    pub poise_damage: i64,
    pub knockdown: bool,
    pub stun_frames: u64,
    /// Whether the hit was absorbed by the target's guard.
    pub guarded: bool,
}

/// Does the hit connect? One trait, interchangeable implementations.
pub trait ConnectionStrategy {
    fn name(&self) -> &'static str;
    fn evaluate(&self, ctx: &HitContext) -> ConnectionOutcome;
}

/// Melee connection: in range and roughly facing the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultConnectionStrategy {
    pub max_range_milli: i64,
}

impl ConnectionStrategy for DefaultConnectionStrategy {
    fn name(&self) -> &'static str {
        "default-connection"
    }

    fn evaluate(&self, ctx: &HitContext) -> ConnectionOutcome {
        if ctx.range_milli > self.max_range_milli {
            return ConnectionOutcome::OutOfRange;
        }
        if ctx.facing_milli < 0 {
            return ConnectionOutcome::OffFacing;
        }
        ConnectionOutcome::Connected
    }
}

/// Projectile connection: range only — a projectile does not care
/// which way its firer ended up facing once it is in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectileConnectionStrategy {
    pub max_range_milli: i64,
}

impl ConnectionStrategy for ProjectileConnectionStrategy {
    fn name(&self) -> &'static str {
        "projectile-connection"
    }

    fn evaluate(&self, ctx: &HitContext) -> ConnectionOutcome {
        if ctx.range_milli > self.max_range_milli {
            ConnectionOutcome::OutOfRange
        } else {
            ConnectionOutcome::Connected
        }
    }
}

/// What a connected hit does. One trait; the boss implementation is a
/// distinct type, [`BossHitStrategy`].
pub trait HitStrategy {
    fn name(&self) -> &'static str;
    fn resolve(&self, ctx: &HitContext, packet: &HitPacket) -> HitResolution;
}

/// The ordinary target's hit resolution: full damage; a guarding
/// target takes no HP damage and no knockdown, at reduced poise cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DefaultHitStrategy;

impl HitStrategy for DefaultHitStrategy {
    fn name(&self) -> &'static str {
        "default-hit"
    }

    fn resolve(&self, ctx: &HitContext, packet: &HitPacket) -> HitResolution {
        if ctx.target_guarding {
            return HitResolution {
                hp_damage: 0,
                poise_damage: packet.poise_damage / 2,
                knockdown: false,
                stun_frames: 0,
                guarded: true,
            };
        }
        HitResolution {
            hp_damage: packet.hp_damage,
            poise_damage: packet.poise_damage,
            knockdown: packet.knockdown,
            stun_frames: packet.stun_frames,
            guarded: false,
        }
    }
}

/// The boss hit resolution — a distinct type, not a flag: bosses take
/// reduced HP damage (3/4, integer), half poise damage, are never
/// knocked down by an ordinary packet, and any stun is capped at
/// [`BossHitStrategy::STUN_CAP_FRAMES`] frames. Guarding behaves as
/// the default strategy's guard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BossHitStrategy;

impl BossHitStrategy {
    /// The longest stun a boss can be put in by one packet, frames.
    pub const STUN_CAP_FRAMES: u64 = 15;
}

impl HitStrategy for BossHitStrategy {
    fn name(&self) -> &'static str {
        "boss-hit"
    }

    fn resolve(&self, ctx: &HitContext, packet: &HitPacket) -> HitResolution {
        if ctx.target_guarding {
            return HitResolution {
                hp_damage: 0,
                poise_damage: packet.poise_damage / 4,
                knockdown: false,
                stun_frames: 0,
                guarded: true,
            };
        }
        HitResolution {
            hp_damage: packet.hp_damage * 3 / 4,
            poise_damage: packet.poise_damage / 2,
            knockdown: false,
            stun_frames: packet.stun_frames.min(Self::STUN_CAP_FRAMES),
            guarded: false,
        }
    }
}

/// Resolve one attempted hit end to end: connection first, and the hit
/// strategy only runs on a connected hit.
#[must_use]
pub fn resolve_hit<C: ConnectionStrategy, H: HitStrategy>(
    connection: &C,
    hit: &H,
    ctx: &HitContext,
    packet: &HitPacket,
) -> Option<HitResolution> {
    if connection.evaluate(ctx).connected() {
        Some(hit.resolve(ctx, packet))
    } else {
        None
    }
}
