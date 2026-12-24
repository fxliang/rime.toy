use crate::protocol::key::{KeyAction, KeyEvent, Modifiers};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardState, HKL, ToUnicodeEx,
};
use windows::Win32::UI::WindowsAndMessaging::{KBDLLHOOKSTRUCT, KBDLLHOOKSTRUCT_FLAGS};

pub(super) struct KeyboardState {
    keys: [u8; 256],
    last_keysyms: [u32; 256],
    pub(super) caps_lock: bool,
    layout: HKL,
}

impl Default for KeyboardState {
    fn default() -> Self {
        Self {
            keys: [0; 256],
            last_keysyms: [0; 256],
            caps_lock: false,
            layout: HKL::default(),
        }
    }
}

impl KeyboardState {
    pub(super) fn initialize() -> Self {
        let mut state = Self::default();
        let _ = unsafe { GetKeyboardState(&mut state.keys) };
        state.caps_lock = state.keys[0x14] & 1 != 0;
        state.layout = unsafe { GetKeyboardLayout(0) };
        state
    }

    pub(super) fn event(
        &mut self,
        key: &KBDLLHOOKSTRUCT,
        action: KeyAction,
    ) -> Option<(KeyEvent, bool)> {
        let vk = key.vkCode as usize;
        if vk >= self.keys.len() {
            return None;
        }
        let repeat = action == KeyAction::Press && self.keys[vk] & 0x80 != 0;

        if key.vkCode != 0x14 {
            match action {
                KeyAction::Press => self.keys[vk] |= 0x80,
                KeyAction::Release => self.keys[vk] &= !0x80,
            }
        }
        self.keys[0x10] = self.keys[0xa0] | self.keys[0xa1];
        self.keys[0x11] = self.keys[0xa2] | self.keys[0xa3];
        self.keys[0x12] = self.keys[0xa4] | self.keys[0xa5];

        let keysym = if action == KeyAction::Release {
            self.last_keysyms[vk]
        } else {
            key_to_keysym(key, &self.keys, self.layout)?
        };
        if keysym == 0 {
            return None;
        }
        if action == KeyAction::Press {
            self.last_keysyms[vk] = keysym;
        } else {
            self.last_keysyms[vk] = 0;
        }

        let mut bits = 0;
        if self.keys[0x10] & 0x80 != 0 {
            bits |= Modifiers::SHIFT;
        }
        if self.keys[0x11] & 0x80 != 0 {
            bits |= Modifiers::CONTROL;
        }
        if self.keys[0x12] & 0x80 != 0 {
            bits |= Modifiers::ALT;
        }
        if self.keys[0x5b] & 0x80 != 0 || self.keys[0x5c] & 0x80 != 0 {
            bits |= Modifiers::SUPER;
        }
        if self.caps_lock {
            bits |= Modifiers::CAPS_LOCK;
        }
        if self.keys[0x90] & 1 != 0 {
            bits |= Modifiers::NUM_LOCK;
        }

        Some((
            KeyEvent {
                keysym,
                scan_code: key.scanCode,
                modifiers: Modifiers::from_bits(bits),
                action,
                repeat,
            },
            repeat,
        ))
    }
}

fn key_to_keysym(key: &KBDLLHOOKSTRUCT, keyboard: &[u8; 256], layout: HKL) -> Option<u32> {
    let vk = key.vkCode;
    let extended = key.flags & KBDLLHOOKSTRUCT_FLAGS(1) != KBDLLHOOKSTRUCT_FLAGS(0);
    let special = match vk {
        0x08 => Some(0xff08), // BackSpace
        0x09 => Some(0xff09), // Tab
        0x0d => Some(if extended { 0xff8d } else { 0xff0d }),
        0x10 => Some(if key.scanCode == 0x36 { 0xffe2 } else { 0xffe1 }),
        0xa0 => Some(0xffe1),
        0xa1 => Some(0xffe2),
        0x11 => Some(if extended { 0xffe4 } else { 0xffe3 }),
        0xa2 => Some(0xffe3),
        0xa3 => Some(0xffe4),
        0x12 | 0xa4 => Some(0xffe9),
        0xa5 => Some(0xffea),
        0x13 => Some(0xff13),
        0x0c => Some(0xff0b),        // Clear
        0x15 => Some(0xff27),        // Hiragana_Katakana
        0x19 => Some(0xff21),        // Kanji
        0x1c => Some(0xff23),        // Henkan
        0x1d => Some(0xff22),        // Muhenkan
        0x29 => Some(0xff60),        // Select
        0x2a => Some(0xff61),        // Print
        0x2b => Some(0xff62),        // Execute
        0x2f => Some(0xff6a),        // Help
        0x6c => Some(0xffac),        // KP_Separator
        0xf3 | 0xf4 => Some(0xff2a), // Zenkaku_Hankaku
        0x14 => Some(0xffe5),
        0x1b => Some(0xff1b),
        0x20 => Some(0x20),
        0x21 => Some(0xff55),
        0x22 => Some(0xff56),
        0x23 => Some(0xff57),
        0x24 => Some(0xff50),
        0x25 => Some(0xff51),
        0x26 => Some(0xff52),
        0x27 => Some(0xff53),
        0x28 => Some(0xff54),
        0x2d => Some(0xff63),
        0x2e => Some(0xffff),
        0x5b => Some(0xffeb),
        0x5c => Some(0xffec),
        0x90 => Some(0xff7f),
        0x91 => Some(0xff14),
        0x60..=0x69 => Some(0xffb0 + vk - 0x60),
        0x6a => Some(0xffaa),
        0x6b => Some(0xffab),
        0x6d => Some(0xffad),
        0x6e => Some(0xffae),
        0x6f => Some(0xffaf),
        0x70..=0x87 => Some(0xffbe + vk - 0x70),
        _ => None,
    };
    if special.is_some() {
        return special;
    }

    let mut key_state = *keyboard;
    key_state[0x11] = 0;
    key_state[0x12] = 0;
    key_state[0x14] = 0; // CapsLock is represented by LOCK_MASK, not text case.
    let mut text = [0u16; 8];
    let count = unsafe { ToUnicodeEx(vk, key.scanCode, &key_state, &mut text, 0, Some(layout)) };
    if count == 1 {
        let ch = text[0] as u32;
        Some(if ch < 0x80 { ch } else { 0x0100_0000 | ch })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_windows_keys_preserve_super_on_letter_press_repeat_and_release() {
        for win in [0x5b, 0x5c] {
            let mut state = KeyboardState::default();
            let windows_key = KBDLLHOOKSTRUCT {
                vkCode: win,
                ..Default::default()
            };
            let letter = KBDLLHOOKSTRUCT {
                vkCode: 0x45,
                scanCode: 0x12,
                ..Default::default()
            };
            let (event, _) = state.event(&windows_key, KeyAction::Press).unwrap();
            assert!(event.modifiers.contains(Modifiers::SUPER));
            for (action, repeat) in [
                (KeyAction::Press, false),
                (KeyAction::Press, true),
                (KeyAction::Release, false),
            ] {
                let (event, actual_repeat) = state.event(&letter, action).unwrap();
                assert_eq!(event.keysym, 'e' as u32);
                assert_eq!(event.action, action);
                assert_eq!(actual_repeat, repeat);
                assert!(event.modifiers.contains(Modifiers::SUPER));
            }
            let (event, _) = state.event(&windows_key, KeyAction::Release).unwrap();
            assert!(!event.modifiers.contains(Modifiers::SUPER));
            let (event, _) = state.event(&letter, KeyAction::Press).unwrap();
            assert!(!event.modifiers.contains(Modifiers::SUPER));
        }
    }

    #[test]
    fn maps_extended_enter_and_function_keys_to_rime_keysyms() {
        let enter = KBDLLHOOKSTRUCT {
            vkCode: 0x0d,
            flags: KBDLLHOOKSTRUCT_FLAGS(1),
            ..Default::default()
        };
        assert_eq!(
            key_to_keysym(&enter, &[0; 256], HKL::default()),
            Some(0xff8d)
        );

        let f1 = KBDLLHOOKSTRUCT {
            vkCode: 0x70,
            ..Default::default()
        };
        assert_eq!(key_to_keysym(&f1, &[0; 256], HKL::default()), Some(0xffbe));
        for (vk, expected) in [
            (0x0c, 0xff0b),
            (0x15, 0xff27),
            (0x19, 0xff21),
            (0x1c, 0xff23),
            (0x1d, 0xff22),
            (0x29, 0xff60),
            (0x2a, 0xff61),
            (0x2b, 0xff62),
            (0x2f, 0xff6a),
            (0x6c, 0xffac),
            (0xf3, 0xff2a),
            (0xf4, 0xff2a),
        ] {
            let key = KBDLLHOOKSTRUCT {
                vkCode: vk,
                ..Default::default()
            };
            assert_eq!(
                key_to_keysym(&key, &[0; 256], HKL::default()),
                Some(expected)
            );
        }
    }
}
