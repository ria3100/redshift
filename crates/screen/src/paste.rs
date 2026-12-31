// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the user is asked before a text goes into a terminal whose lines the program there would run
//! by itself.

use redshift_i18n::tr;
use redshift_protocol::message::Choice;

use crate::dialog::Dialog;

/// The answer is whether the text of so many `lines` is pasted.
pub fn dialog(lines: usize) -> Dialog<bool> {
    Dialog {
        title: tr!("terminal-paste-title", count = lines),
        message: tr!("terminal-paste-message"),
        choices: vec![
            (
                Choice::Cancel {
                    label: tr!("dialog-cancel"),
                },
                false,
            ),
            (
                Choice::Safe {
                    label: tr!("terminal-paste"),
                },
                true,
            ),
        ],
        otherwise: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_button_that_says_so_pastes() {
        let dialog = dialog(3);
        assert_eq!(dialog.title, tr!("terminal-paste-title", count = 3));
        let choices = [
            (
                Choice::Cancel {
                    label: tr!("dialog-cancel"),
                },
                false,
            ),
            (
                Choice::Safe {
                    label: tr!("terminal-paste"),
                },
                true,
            ),
        ];
        assert_eq!(dialog.choices, choices, "Return stands for the first");
        assert!(!dialog.answer(2), "none was made");
    }
}
