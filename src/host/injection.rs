use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
};

// Mark only our own commits; other software's remapped keys must reach Rime.
pub(super) const COMMIT_INPUT_TAG: usize = 0x5254_434d;

pub(super) fn inject_unicode(text: &str) {
    let mut inputs = Vec::with_capacity(text.encode_utf16().count() * 2);
    for unit in text.encode_utf16() {
        inputs.push(unicode_input(unit, false));
        inputs.push(unicode_input(unit, true));
    }
    if !inputs.is_empty() {
        let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            crate::startup::event(format_args!(
                "COMMIT INJECT ERROR sent={sent} expected={}",
                inputs.len()
            ));
        }
    }
}

fn unicode_input(unit: u16, release: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: Default::default(),
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE
                    | if release {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                time: 0,
                dwExtraInfo: COMMIT_INPUT_TAG,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{KBDLLHOOKSTRUCT, LLKHF_INJECTED};

    #[test]
    fn unicode_press_and_release_are_marked_to_prevent_engine_reentry() {
        for release in [false, true] {
            let input = unicode_input('中' as u16, release);
            let keyboard = unsafe { input.Anonymous.ki };
            assert_eq!(keyboard.wScan, '中' as u16);
            assert_eq!(keyboard.dwExtraInfo, COMMIT_INPUT_TAG);
            assert!(keyboard.dwFlags.contains(KEYEVENTF_UNICODE));
            assert_eq!(keyboard.dwFlags.contains(KEYEVENTF_KEYUP), release);
            assert!(super::super::keyboard::bypass_engine(&KBDLLHOOKSTRUCT {
                vkCode: 0xe7,
                flags: LLKHF_INJECTED,
                dwExtraInfo: keyboard.dwExtraInfo,
                ..Default::default()
            }));
        }
    }
}
