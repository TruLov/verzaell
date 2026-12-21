//! Turns raw key events into dictation commands.
//!
//! Hold the chord: push to talk. Tap it twice quickly: hands-free until the next press.
//! Escape cancels a dictation in any phase and is then kept from the focused app.

use std::collections::HashSet;
use std::time::{Duration, Instant};

const TAP_MAX: Duration = Duration::from_millis(250);
const DOUBLE_TAP_GAP: Duration = Duration::from_millis(400);
/// Missed key-ups (secure input, lock screen) leave ghosts in `pressed`. Forget them when idle.
const STALE_AFTER: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Cmd {
    Start,
    Stop,
    Cancel,
    Polish,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum State {
    Idle,
    Holding(Instant),
    /// Released after a short tap. Recording continues while we wait for a second tap.
    TapPending(Instant),
    /// Hands-free. `true` until the chord that locked it is released.
    Locked(bool),
    /// Chord that ended a hands-free session is still down.
    Draining,
}

pub struct Machine {
    chord: Vec<String>,
    polish: Vec<String>,
    pressed: HashSet<&'static str>,
    state: State,
    last_event: Instant,
    /// A finished recording is being transcribed, rewritten or pasted.
    processing: bool,
    /// The Escape that cancelled is still down: its repeats and key-up are ours too.
    escape_owned: bool,
}

fn is_modifier(code: &str) -> bool {
    matches!(
        code,
        "Fn" | "ShiftLeft"
            | "ShiftRight"
            | "ControlLeft"
            | "ControlRight"
            | "AltLeft"
            | "AltRight"
            | "MetaLeft"
            | "MetaRight"
    )
}

impl Machine {
    pub fn new(chord: Vec<String>, polish: Vec<String>) -> Self {
        Self {
            chord,
            polish,
            pressed: HashSet::new(),
            state: State::Idle,
            last_event: Instant::now(),
            processing: false,
            escape_owned: false,
        }
    }

    pub fn set_chords(&mut self, chord: Vec<String>, polish: Vec<String>) {
        self.chord = chord;
        self.polish = polish;
    }

    pub fn set_processing(&mut self, processing: bool) {
        self.processing = processing;
    }

    fn active(&self, chord: &[String]) -> bool {
        !chord.is_empty()
            && self.pressed.len() == chord.len()
            && chord.iter().all(|k| self.pressed.contains(k.as_str()))
    }

    /// Returns the command to run and whether the OS event must be swallowed.
    pub fn on_key(&mut self, code: &'static str, down: bool, now: Instant) -> (Option<Cmd>, bool) {
        self.last_event = now;
        if code == "Escape" {
            return self.on_escape(down);
        }
        if down {
            if !self.pressed.insert(code) {
                // Auto-repeat. Swallow it if we own the key right now.
                return (None, self.owns(code));
            }
        } else {
            self.pressed.remove(code);
        }
        let in_chord = self.chord.iter().any(|k| k == code);
        let chord_down = down && self.active(&self.chord);
        let was_busy = self.state != State::Idle;

        let cmd = match self.state {
            State::Idle if chord_down => {
                self.state = State::Holding(now);
                Some(Cmd::Start)
            }
            State::Idle if down && self.active(&self.polish) => Some(Cmd::Polish),
            State::Holding(since) if !down && in_chord => {
                if now - since < TAP_MAX {
                    self.state = State::TapPending(now);
                    None
                } else {
                    self.state = State::Idle;
                    Some(Cmd::Stop)
                }
            }
            // Chord plus another key is some other shortcut, not dictation.
            State::Holding(_) if down && !in_chord => {
                self.state = State::Idle;
                Some(Cmd::Cancel)
            }
            State::TapPending(_) if chord_down => {
                self.state = State::Locked(true);
                None
            }
            State::Locked(true) if !down && in_chord => {
                self.state = State::Locked(false);
                None
            }
            State::Locked(false) if chord_down => {
                self.state = State::Draining;
                Some(Cmd::Stop)
            }
            State::Draining if !down && in_chord => {
                self.state = State::Idle;
                None
            }
            _ => None,
        };
        let swallow = in_chord && !is_modifier(code) && (was_busy || cmd.is_some());
        (cmd, swallow)
    }

    /// Escape belongs to us only while there is a dictation to cancel. Otherwise apps get it.
    fn on_escape(&mut self, down: bool) -> (Option<Cmd>, bool) {
        if !down {
            return (None, std::mem::take(&mut self.escape_owned));
        }
        if self.escape_owned {
            return (None, true); // auto-repeat
        }
        if self.state == State::Idle && !self.processing {
            return (None, false);
        }
        // Chord keys still down stay in `pressed`: their release in Idle does nothing.
        self.state = State::Idle;
        self.processing = false;
        self.escape_owned = true;
        (Some(Cmd::Cancel), true)
    }

    fn owns(&self, code: &str) -> bool {
        self.state != State::Idle && !is_modifier(code) && self.chord.iter().any(|k| k == code)
    }

    /// Call every ~50 ms. Resolves a single short tap into a cancel.
    pub fn tick(&mut self, now: Instant) -> Option<Cmd> {
        match self.state {
            State::TapPending(at) if now - at > DOUBLE_TAP_GAP => {
                self.state = State::Idle;
                Some(Cmd::Cancel)
            }
            State::Idle if !self.pressed.is_empty() && now - self.last_event > STALE_AFTER => {
                self.pressed.clear();
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> (Machine, Instant) {
        (
            Machine::new(vec!["AltRight".into()], vec![]),
            Instant::now(),
        )
    }
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn hold_then_release_dictates() {
        let (mut m, t) = machine();
        assert_eq!(m.on_key("AltRight", true, t), (Some(Cmd::Start), false));
        assert_eq!(
            m.on_key("AltRight", false, t + ms(900)),
            (Some(Cmd::Stop), false)
        );
    }

    #[test]
    fn double_tap_locks_until_next_press() {
        let (mut m, t) = machine();
        assert_eq!(m.on_key("AltRight", true, t).0, Some(Cmd::Start));
        assert_eq!(m.on_key("AltRight", false, t + ms(100)).0, None);
        assert_eq!(m.tick(t + ms(200)), None);
        assert_eq!(m.on_key("AltRight", true, t + ms(300)).0, None);
        assert_eq!(m.on_key("AltRight", false, t + ms(400)).0, None);
        assert_eq!(m.tick(t + ms(5000)), None);
        assert_eq!(m.on_key("AltRight", true, t + ms(6000)).0, Some(Cmd::Stop));
        assert_eq!(m.on_key("AltRight", false, t + ms(6100)).0, None);
        assert_eq!(m.on_key("AltRight", true, t + ms(7000)).0, Some(Cmd::Start));
    }

    #[test]
    fn single_tap_cancels() {
        let (mut m, t) = machine();
        m.on_key("AltRight", true, t);
        m.on_key("AltRight", false, t + ms(100));
        assert_eq!(m.tick(t + ms(600)), Some(Cmd::Cancel));
    }

    #[test]
    fn chord_with_other_key_cancels() {
        let (mut m, t) = machine();
        m.on_key("AltRight", true, t);
        assert_eq!(m.on_key("KeyE", true, t + ms(50)).0, Some(Cmd::Cancel));
    }

    #[test]
    fn extra_key_held_does_not_start() {
        let (mut m, t) = machine();
        m.on_key("ShiftLeft", true, t);
        assert_eq!(m.on_key("AltRight", true, t).0, None);
    }

    #[test]
    fn non_modifier_chord_key_is_swallowed() {
        let mut m = Machine::new(vec!["ControlLeft".into(), "F9".into()], vec![]);
        let t = Instant::now();
        assert_eq!(m.on_key("ControlLeft", true, t), (None, false));
        assert_eq!(m.on_key("F9", true, t), (Some(Cmd::Start), true));
        assert_eq!(m.on_key("F9", true, t + ms(500)), (None, true));
        assert_eq!(m.on_key("F9", false, t + ms(900)), (Some(Cmd::Stop), true));
    }

    #[test]
    fn escape_cancels_hands_free() {
        let (mut m, t) = machine();
        m.on_key("AltRight", true, t);
        m.on_key("AltRight", false, t + ms(100));
        m.on_key("AltRight", true, t + ms(200));
        m.on_key("AltRight", false, t + ms(300));
        assert_eq!(
            m.on_key("Escape", true, t + ms(900)),
            (Some(Cmd::Cancel), true)
        );
        assert_eq!(m.on_key("Escape", true, t + ms(950)), (None, true));
        assert_eq!(m.on_key("Escape", false, t + ms(990)), (None, true));
        // Nothing to cancel any more: the next Escape goes to the app.
        assert_eq!(m.on_key("Escape", true, t + ms(2000)), (None, false));
        assert_eq!(m.on_key("Escape", false, t + ms(2100)), (None, false));
    }

    #[test]
    fn escape_cancels_while_holding_and_while_processing() {
        let (mut m, t) = machine();
        m.on_key("AltRight", true, t);
        assert_eq!(
            m.on_key("Escape", true, t + ms(500)),
            (Some(Cmd::Cancel), true)
        );
        assert_eq!(m.on_key("Escape", false, t + ms(600)), (None, true));
        assert_eq!(m.on_key("AltRight", false, t + ms(700)), (None, false));

        m.set_processing(true);
        assert_eq!(
            m.on_key("Escape", true, t + ms(900)),
            (Some(Cmd::Cancel), true)
        );
    }

    #[test]
    fn stale_keys_are_forgotten() {
        let (mut m, t) = machine();
        m.on_key("ShiftLeft", true, t); // key-up never arrives
        m.tick(t + ms(4000));
        assert_eq!(m.on_key("AltRight", true, t + ms(4100)).0, Some(Cmd::Start));
    }
}
