// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Whom the keys of Undo are for: a session that the user has just put away, or the field that they
//! are in.

use redshift_protocol::contract::PutAwayNotice;

/// A key that the user pressed, before anything takes it. One that only modifies others is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pressed {
    /// With the modifiers it is that of Undo.
    pub is_undo: bool,
    pub at: KeysAt,
}

/// Where the keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeysAt {
    Window,
    Shell,
    /// An input method makes a word of them.
    Composing,
    /// A sheet, or another window.
    Elsewhere,
}

/// What can be undone, as it is to be shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub notice: PutAwayNotice,
    /// The keys of Undo are for it.
    pub has_keys: bool,
}

/// Right after something was put away the keys are for that, and go back to the fields with the next
/// thing that the user does with the keyboard or in a field.
#[derive(Debug, Default)]
pub(crate) struct PutAway {
    notice: Option<PutAwayNotice>,
    has_keys: bool,
}

impl PutAway {
    /// What the host tells of it now.
    pub(crate) fn came(&mut self, notice: Option<&PutAwayNotice>) {
        let id = |notice: &PutAwayNotice| notice.id.clone();
        if notice.map(id) != self.notice.as_ref().map(id) {
            self.has_keys = notice.is_some_and(can_undo);
        }
        self.notice = notice.cloned();
    }

    pub(crate) fn pressed(&mut self, key: Pressed) {
        self.has_keys &= key.is_undo && key.at == KeysAt::Window;
    }

    /// The user changed a text or begins to, or has undone it.
    pub(crate) fn leave_keys(&mut self) {
        self.has_keys = false;
    }

    pub(crate) fn shown(&self) -> Option<Shown> {
        let notice = self.notice.clone()?;
        let has_keys = self.has_keys;
        Some(Shown { notice, has_keys })
    }
}

/// Else it only tells what came of that.
pub(crate) fn can_undo(notice: &PutAwayNotice) -> bool {
    notice.left.is_none()
}

#[cfg(test)]
mod tests {
    use redshift_protocol::contract::PutAwayKind;

    use super::*;

    const UNDO: Pressed = Pressed {
        is_undo: true,
        at: KeysAt::Window,
    };

    fn notice(id: &str) -> PutAwayNotice {
        PutAwayNotice {
            id: id.into(),
            kind: PutAwayKind::Archived,
            count: 1,
            stopped: false,
            kept: 0,
            left: None,
        }
    }

    fn just_put_away() -> PutAway {
        let mut put_away = PutAway::default();
        put_away.came(Some(&notice("1")));
        assert!(put_away.has_keys);
        put_away
    }

    #[test]
    fn the_keys_are_for_it_until_another_key_or_a_change() {
        let mut put_away = just_put_away();
        put_away.pressed(UNDO);
        assert!(put_away.has_keys, "the menu is asked after this");

        put_away.pressed(Pressed {
            is_undo: false,
            ..UNDO
        });
        assert!(!put_away.has_keys);
        put_away.came(Some(&notice("1")));
        assert!(!put_away.has_keys, "it is the same one");
        assert!(put_away.shown().is_some(), "the button stays");

        put_away.came(Some(&notice("2")));
        assert!(put_away.has_keys);
        put_away.leave_keys();
        assert!(!put_away.has_keys);
    }

    #[test]
    fn they_are_never_taken_from_an_input_method_a_shell_or_another_window() {
        for at in [KeysAt::Composing, KeysAt::Shell, KeysAt::Elsewhere] {
            let mut put_away = just_put_away();
            put_away.pressed(Pressed { at, ..UNDO });
            assert!(!put_away.has_keys, "{at:?}");
        }
    }

    #[test]
    fn what_only_tells_has_no_keys() {
        let mut put_away = just_put_away();
        put_away.came(Some(&PutAwayNotice {
            left: Some(1),
            ..notice("2")
        }));
        assert!(!put_away.has_keys);

        let mut put_away = just_put_away();
        put_away.came(None);
        assert_eq!(put_away.shown(), None);
        assert!(!put_away.has_keys);
    }
}
