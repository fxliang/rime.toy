//! Presentation feedback and held navigation keys, without renderer knowledge.
use crate::protocol::key::{KeyAction, KeyEvent, Modifiers};
use crate::protocol::view::{NavigationKey, NavigationMap, UiPresentation};

#[derive(Default)]
pub(super) struct Navigation {
    map: NavigationMap,
    floor: u64,
    revision: u64,
    held: [Option<NavigationKey>; 4],
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(direction: NavigationKey, action: KeyAction) -> KeyEvent {
        KeyEvent {
            keysym: direction.keysym(),
            scan_code: 0x48,
            modifiers: Default::default(),
            action,
            repeat: false,
        }
    }
    fn reversed(revision: u64) -> UiPresentation {
        let mut navigation = NavigationMap::default();
        navigation.0.swap(0, 1);
        UiPresentation {
            revision,
            navigation,
        }
    }

    #[test]
    fn feedback_is_generic_revision_scoped_and_held_press_repeat_release_stay_paired() {
        use NavigationKey::*;
        let mut state = Navigation::default();
        state.invalidate(10);
        state.accept(reversed(9), 10); // old composition
        assert_eq!(
            state.translate(key(Up, KeyAction::Release), true).keysym,
            Up.keysym()
        );
        state.accept(reversed(11), 10); // unissued revision
        assert_eq!(state.map, NavigationMap::default());
        state.accept(reversed(10), 11); // screen may trail engine highlight/position
        assert_eq!(
            state.translate(key(Up, KeyAction::Press), true).keysym,
            Down.keysym()
        );
        state.accept(
            UiPresentation {
                revision: 11,
                navigation: Default::default(),
            },
            11,
        );
        let mut repeat = key(Up, KeyAction::Press);
        repeat.repeat = true;
        assert_eq!(state.translate(repeat, true).keysym, Down.keysym());
        state.invalidate(12); // hidden surface still must release the held direction
        assert_eq!(
            state.translate(key(Up, KeyAction::Release), false).keysym,
            Down.keysym()
        );
        assert_eq!(
            state.translate(key(Up, KeyAction::Press), true).keysym,
            Up.keysym()
        );
        state.clear_keys();
        // Arbitrary navigation permutations work without a legacy-specific flag.
        let rotated = NavigationMap([Left, Right, Down, Up]);
        state.accept(
            UiPresentation {
                revision: 12,
                navigation: rotated,
            },
            12,
        );
        assert_eq!(
            state.translate(key(Up, KeyAction::Press), true).keysym,
            Left.keysym()
        );
        state.clear_keys();
        state.accept(reversed(11), 12); // cannot overwrite newer presentation
        assert_eq!(state.map, rotated);
        state.accept(
            UiPresentation {
                revision: 12,
                navigation: NavigationMap([Up; 4]),
            },
            12,
        );
        assert_eq!(state.map, rotated);
    }

    #[test]
    fn shortcuts_empty_candidates_and_unmatched_releases_keep_original_direction() {
        use NavigationKey::*;
        let mut state = Navigation::default();
        state.accept(reversed(0), 0);
        for modifier in [
            Modifiers::SHIFT,
            Modifiers::CONTROL,
            Modifiers::ALT,
            Modifiers::SUPER,
        ] {
            let mut event = key(Down, KeyAction::Press);
            event.modifiers = Modifiers::from_bits(modifier);
            assert_eq!(state.translate(event, true), event);
            assert_eq!(
                state.translate(key(Down, KeyAction::Release), true).keysym,
                Down.keysym()
            );
        }
        assert_eq!(
            state.translate(key(Down, KeyAction::Press), false).keysym,
            Down.keysym()
        );
        assert_eq!(
            state.translate(key(Down, KeyAction::Release), true).keysym,
            Down.keysym()
        );
        assert_eq!(
            state.translate(key(Down, KeyAction::Release), true).keysym,
            Down.keysym()
        );
        let mut event = key(Down, KeyAction::Press);
        event.modifiers = Modifiers::from_bits(Modifiers::NUM_LOCK);
        let translated = state.translate(event, true);
        assert_eq!(translated.keysym, Up.keysym());
        assert_eq!(translated.modifiers, event.modifiers);
        assert_eq!(translated.scan_code, event.scan_code);
    }
}

impl Navigation {
    /// Invalidate delayed feedback. Keep held keys paired across repaint/hide.
    pub fn invalidate(&mut self, revision: u64) {
        self.map = Default::default();
        self.floor = revision;
        self.revision = revision;
    }
    pub fn clear_keys(&mut self) {
        self.held = [None; 4];
    }

    pub fn accept(&mut self, feedback: UiPresentation, current: u64) {
        if feedback.revision >= self.floor
            && feedback.revision >= self.revision
            && feedback.revision <= current
            && feedback.navigation.is_valid()
        {
            self.revision = feedback.revision;
            self.map = feedback.navigation;
        }
    }

    pub fn translate(&mut self, mut key: KeyEvent, candidates: bool) -> KeyEvent {
        let Some(direction) = NavigationKey::from_keysym(key.keysym) else {
            return key;
        };
        let slot = &mut self.held[direction.index()];
        let mapped = match key.action {
            KeyAction::Press => *slot.get_or_insert_with(|| {
                let modified =
                    key.modifiers.bits() & !(Modifiers::CAPS_LOCK | Modifiers::NUM_LOCK) != 0;
                if candidates && !modified {
                    self.map.map(direction)
                } else {
                    direction
                }
            }),
            // An unmatched release must never acquire a newly arrived mapping.
            KeyAction::Release => slot.take().unwrap_or(direction),
        };
        key.keysym = mapped.keysym();
        key
    }
}
