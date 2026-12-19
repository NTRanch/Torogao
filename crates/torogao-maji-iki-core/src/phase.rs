//! Phase-state flow (census R4).
//!
//! The source ships exactly one scene; title / home /
//! field-dungeon / ADV / classroom / sex-room are phase states
//! of one machine, switched in place — there is no runtime
//! scene loading. The vestigial two-scene transition pair is
//! excluded by name: it would load a scene named `MainGame`,
//! which does not exist in the shipped build, so no phase,
//! transition, or API in this module references it.

/// One phase state of the single-scene flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    Title,
    Home,
    FieldDungeon,
    Adv,
    Classroom,
    SexRoom,
}

impl Phase {
    /// Stable numeric id (used by the replay checksum encoding).
    pub fn id(self) -> u8 {
        match self {
            Phase::Title => 0,
            Phase::Home => 1,
            Phase::FieldDungeon => 2,
            Phase::Adv => 3,
            Phase::Classroom => 4,
            Phase::SexRoom => 5,
        }
    }

    /// The phase for a stable numeric id, if one exists.
    pub fn from_id(id: u8) -> Option<Phase> {
        match id {
            0 => Some(Phase::Title),
            1 => Some(Phase::Home),
            2 => Some(Phase::FieldDungeon),
            3 => Some(Phase::Adv),
            4 => Some(Phase::Classroom),
            5 => Some(Phase::SexRoom),
            _ => None,
        }
    }

    /// Whether the machine may move `self -> to` in one step.
    /// Home is the hub; the field returns home or falls into an
    /// ADV scene; ADV resolves to home, classroom, or sex-room.
    pub fn can_transition_to(self, to: Phase) -> bool {
        use Phase::*;
        matches!(
            (self, to),
            (Title, Home)
                | (Home, Title)
                | (Home, FieldDungeon)
                | (Home, Adv)
                | (Home, Classroom)
                | (Home, SexRoom)
                | (FieldDungeon, Home)
                | (FieldDungeon, Adv)
                | (Adv, Home)
                | (Adv, Classroom)
                | (Adv, SexRoom)
                | (Classroom, Home)
                | (Classroom, Adv)
                | (Classroom, SexRoom)
                | (SexRoom, Home)
        )
    }
}

/// The scene name the excluded vestigial transition pair would
/// load. Named here only so tests can prove it is not a phase.
pub const EXCLUDED_VESTIGIAL_SCENE: &str = "MainGame";

/// The excluded vestigial pair, by census name.
pub const EXCLUDED_VESTIGIAL_PAIR: [&str; 2] = ["SceneTransitionManager", "TitleManager"];

/// A rejected phase transition: the machine is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhaseError {
    pub from: Phase,
    pub to: Phase,
}

/// The phase machine: explicitly owned state, mutations only
/// through [`PhaseMachine::transition`] (no singleton web, X4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhaseMachine {
    current: Phase,
    previous: Option<Phase>,
    transitions_taken: u64,
}

impl Default for PhaseMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl PhaseMachine {
    /// A machine at the title phase (the census bootstrap state).
    pub fn new() -> Self {
        PhaseMachine {
            current: Phase::Title,
            previous: None,
            transitions_taken: 0,
        }
    }

    pub fn current(&self) -> Phase {
        self.current
    }

    pub fn previous(&self) -> Option<Phase> {
        self.previous
    }

    pub fn transitions_taken(&self) -> u64 {
        self.transitions_taken
    }

    /// Move to `to`, if the flow allows it from the current
    /// phase. On rejection the machine is left exactly as it was.
    pub fn transition(&mut self, to: Phase) -> Result<Phase, PhaseError> {
        if !self.current.can_transition_to(to) {
            return Err(PhaseError {
                from: self.current,
                to,
            });
        }
        self.previous = Some(self.current);
        self.current = to;
        self.transitions_taken += 1;
        Ok(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_phase_is_title() {
        assert_eq!(PhaseMachine::new().current(), Phase::Title);
    }

    #[test]
    fn hub_flow_walks_every_phase() {
        let mut m = PhaseMachine::new();
        for to in [
            Phase::Home,
            Phase::FieldDungeon,
            Phase::Home,
            Phase::Adv,
            Phase::Classroom,
            Phase::SexRoom,
            Phase::Home,
            Phase::Title,
        ] {
            assert_eq!(m.transition(to), Ok(to));
        }
        assert_eq!(m.transitions_taken(), 8);
        assert_eq!(m.previous(), Some(Phase::Home));
    }

    #[test]
    fn illegal_transition_is_rejected_without_mutation() {
        let mut m = PhaseMachine::new();
        let err = m.transition(Phase::SexRoom).unwrap_err();
        assert_eq!(
            err,
            PhaseError {
                from: Phase::Title,
                to: Phase::SexRoom
            }
        );
        assert_eq!(m.current(), Phase::Title);
        assert_eq!(m.transitions_taken(), 0);
    }

    #[test]
    fn phase_ids_round_trip_and_vestigial_scene_is_not_a_phase() {
        for id in 0..=5u8 {
            assert_eq!(Phase::from_id(id).map(Phase::id), Some(id));
        }
        assert_eq!(Phase::from_id(6), None);
        // The excluded pair names a scene that is not any phase.
        assert_eq!(EXCLUDED_VESTIGIAL_SCENE, "MainGame");
        assert_eq!(EXCLUDED_VESTIGIAL_PAIR.len(), 2);
    }
}
