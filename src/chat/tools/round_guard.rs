//! Stops a model that keeps proposing tool calls within one turn of the user.

/// Enough for a task of several steps, and a stuck loop still ends soon.
const MOST_ROUNDS: u32 = 8;

#[derive(Debug, Default)]
pub struct ToolRoundGuard {
    rounds: u32,
}

impl ToolRoundGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn exceeded(&self) -> bool {
        self.rounds > MOST_ROUNDS
    }

    /// For the next turn of the user.
    pub fn reset(&mut self) {
        self.rounds = 0;
    }

    pub fn rounds(&self) -> u32 {
        self.rounds
    }

    /// A number too large to hold counts as too many, never as few.
    pub fn set_rounds(&mut self, rounds: usize) {
        self.rounds = u32::try_from(rounds).unwrap_or(u32::MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_is_exact_and_a_new_turn_starts_again() {
        let mut guard = ToolRoundGuard::new();
        assert!(!guard.exceeded());
        guard.set_rounds(MOST_ROUNDS as usize);
        assert!(!guard.exceeded());
        guard.set_rounds(MOST_ROUNDS as usize + 1);
        assert!(guard.exceeded());
        assert_eq!(guard.rounds(), MOST_ROUNDS + 1);
        guard.reset();
        assert!(!guard.exceeded());
        guard.set_rounds(usize::MAX);
        assert!(guard.exceeded());
    }
}
