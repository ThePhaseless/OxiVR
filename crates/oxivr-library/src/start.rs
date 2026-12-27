//! How a start of a game goes on, how it ended, and how the window draws its steps.

use crate::texts::Problem;

/// The steps are the game, OxiVR, OpenXR and the headset, counted from 0. Each one is done with the
/// stage of `oxivr_core::names::Stage` in the same place.
pub const STEPS: usize = 4;

/// How many steps are done, from the events that are set. The highest one counts, because an earlier
/// one can be missing: a game that starts by itself has no launcher to set the first.
pub fn done(set: [bool; STEPS]) -> usize {
    set.iter().rposition(|set| *set).map_or(0, |last| last + 1)
}

/// The player may be playing already: in the headset, or on the monitor in a visible window.
pub fn plays(done: usize, had_window: bool) -> bool {
    done == STEPS || (done > 0 && had_window)
}

/// How a start ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    /// The exit code of the launcher, which passes on the one of the game.
    pub code: i32,
    /// How many steps it reached.
    pub done: usize,
    /// A program of the game ran without OxiVR.
    pub is_blocked: bool,
    /// The game showed a window at some time.
    pub had_window: bool,
    pub was_killed: bool,
}

impl End {
    /// The step that failed. `None`: the game ended as it should.
    pub fn failed_step(&self) -> Option<usize> {
        if self.was_killed {
            return None;
        }
        match self.done {
            STEPS.. => None,
            0 => match self.problem() {
                // The game ran already.
                Some(Problem::Running) => None,
                Some(Problem::Blocked | Problem::Incomplete) => Some(1),
                _ => (self.code != 0).then_some(0),
            },
            1 if self.is_blocked => Some(1),
            // It never asked for LibOVR: a game for the monitor.
            1 if self.code == 0 || self.had_window => None,
            // It played on the monitor, and the player closed it.
            _ if self.done > 1 && self.code == 0 && self.had_window => None,
            done => Some(done),
        }
    }

    /// What the launcher says. Once the game has started, the code is the game's own, whatever its
    /// number.
    pub fn problem(&self) -> Option<Problem> {
        match self.done {
            0 => Problem::from_code(self.code),
            _ => None,
        }
    }
}

/// Where the drawing of the steps has to go. It moves in half steps: a circle, the line behind it,
/// the next circle.
pub fn target(done: usize) -> usize {
    // No line follows the last circle.
    if done == STEPS {
        2 * STEPS - 1
    } else {
        2 * done
    }
}

/// The next half step: one up, or down at once.
pub fn next(shown: usize, target: usize) -> usize {
    target.min(shown + 1)
}

pub fn is_circle_filled(shown: usize, step: usize) -> bool {
    shown > 2 * step
}

/// The line behind this step.
pub fn is_line_filled(shown: usize, step: usize) -> bool {
    shown > 2 * step + 1
}

/// The step with the ring, once the drawing has come to it.
pub fn ring(shown: usize, done: usize) -> Option<usize> {
    (done < STEPS && shown == 2 * done).then_some(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(done: usize, code: i32) -> End {
        End {
            code,
            done,
            is_blocked: false,
            had_window: false,
            was_killed: false,
        }
    }

    fn with_window(done: usize, code: i32) -> End {
        End {
            had_window: true,
            ..end(done, code)
        }
    }

    #[test]
    fn reached_steps() {
        for (set, expected) in [
            ([false, false, false, false], 0),
            ([true, false, false, false], 1),
            ([true, true, false, false], 2),
            ([false, true, false, false], 2),
            ([true, true, true, false], 3),
            ([false, false, false, true], 4),
        ] {
            assert_eq!(done(set), expected, "{set:?}");
        }
    }

    #[test]
    fn games_that_play() {
        for (done, without, with) in [
            (0, false, false),
            (1, false, true),
            (2, false, true),
            (3, false, true),
            (4, true, true),
        ] {
            assert_eq!(plays(done, false), without, "{done}");
            assert_eq!(plays(done, true), with, "{done}");
        }
    }

    #[test]
    fn a_launcher_that_started_nothing() {
        for (code, step) in [
            (0, None),
            (Problem::Running.code(), None),
            (Problem::Blocked.code(), Some(1)),
            (Problem::Incomplete.code(), Some(1)),
            (Problem::Away.code(), Some(0)),
            (Problem::NotListed.code(), Some(0)),
            (1, Some(0)),
            (-1, Some(0)),
        ] {
            assert_eq!(end(0, code).failed_step(), step, "{code}");
            assert_eq!(end(0, code).problem(), Problem::from_code(code));
        }
    }

    #[test]
    fn a_game_that_never_asked_for_libovr() {
        let same_as_a_problem = end(1, Problem::Updating.code());
        assert_eq!(same_as_a_problem.failed_step(), Some(1));
        assert_eq!(same_as_a_problem.problem(), None);
        assert_eq!(end(1, 0).failed_step(), None);
        assert_eq!(with_window(1, 5).failed_step(), None);
        let blocked = End {
            is_blocked: true,
            ..with_window(1, 0)
        };
        assert_eq!(blocked.failed_step(), Some(1));
    }

    #[test]
    fn a_game_that_asked_for_libovr() {
        for done in [2, 3] {
            assert_eq!(with_window(done, 0).failed_step(), None);
            assert_eq!(with_window(done, 5).failed_step(), Some(done));
            assert_eq!(end(done, 0).failed_step(), Some(done));
            assert_eq!(end(done, 5).failed_step(), Some(done));
        }
        assert_eq!(end(4, 5).failed_step(), None);
    }

    #[test]
    fn a_killed_game_did_not_fail() {
        for done in 0..=STEPS {
            let killed = End {
                is_blocked: true,
                was_killed: true,
                ..end(done, 1)
            };
            assert_eq!(killed.failed_step(), None);
        }
    }

    #[test]
    fn nothing_is_drawn_ahead() {
        for from in 0..=STEPS {
            for done in 0..=STEPS {
                let mut shown = target(from);
                let mut moves = 0;
                loop {
                    for step in 0..STEPS {
                        if from <= done || moves > 0 {
                            assert!(!is_circle_filled(shown, step) || step < done);
                            assert!(!is_line_filled(shown, step) || step < done);
                        }
                    }
                    assert!(ring(shown, done).is_none_or(|ring| ring == done));
                    if shown == target(done) {
                        break;
                    }
                    shown = next(shown, target(done));
                    moves += 1;
                }
                assert_eq!(
                    moves,
                    target(done)
                        .saturating_sub(target(from))
                        .max((from > done).into())
                );
                let circles = (0..STEPS).filter(|step| is_circle_filled(shown, *step));
                assert_eq!(circles.count(), done);
                let lines = (0..STEPS - 1).filter(|step| is_line_filled(shown, *step));
                assert_eq!(lines.count(), done.min(STEPS - 1));
                assert_eq!(ring(shown, done), (done < STEPS).then_some(done));
            }
        }
    }
}
