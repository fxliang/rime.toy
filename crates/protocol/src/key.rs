//! Platform-neutral key event data shared with the engine port.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyAction {
    Press,
    Release,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifiers(u16);

impl Modifiers {
    pub const SHIFT: u16 = 1 << 0;
    pub const CONTROL: u16 = 1 << 1;
    pub const ALT: u16 = 1 << 2;
    pub const SUPER: u16 = 1 << 3;
    pub const CAPS_LOCK: u16 = 1 << 4;
    pub const NUM_LOCK: u16 = 1 << 5;
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits)
    }
    pub const fn bits(self) -> u16 {
        self.0
    }
    pub const fn contains(self, flag: u16) -> bool {
        self.0 & flag != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEvent {
    /// Rime/IBus-compatible keysym (not a Windows virtual-key code).
    pub keysym: u32,
    pub scan_code: u32,
    pub modifiers: Modifiers,
    pub action: KeyAction,
    pub repeat: bool,
}

/// Tracks held keys without process-global mutable state. A hook adapter should
/// create one tracker per input thread and clear it on focus/session changes.
#[derive(Default)]
pub struct KeyState {
    held: std::collections::HashSet<u32>,
}

impl KeyState {
    pub fn update(&mut self, scan_code: u32, action: KeyAction) -> bool {
        match action {
            KeyAction::Press => !self.held.insert(scan_code),
            KeyAction::Release => {
                self.held.remove(&scan_code);
                false
            }
        }
    }
    pub fn clear(&mut self) {
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_repeat_without_treating_release_as_repeat() {
        let mut state = KeyState::default();
        assert!(!state.update(0x1e, KeyAction::Press));
        assert!(state.update(0x1e, KeyAction::Press));
        assert!(!state.update(0x1e, KeyAction::Release));
        assert!(!state.update(0x1e, KeyAction::Press));
    }
}
