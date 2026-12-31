// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Codex runs most commands through a shell, as `/bin/zsh -lc 'ls -a'`, and tells them so.

use std::iter::Peekable;
use std::str::Chars;

const SHELLS: [&str; 3] = ["zsh", "bash", "sh"];
const OPTIONS: [&str; 2] = ["-lc", "-c"];

/// The command that the shell was given, or all of `command` if that is not certain.
pub(super) fn without_shell(command: &str) -> String {
    let script = words(command).and_then(|words| script(&words));
    script.unwrap_or_else(|| command.to_owned())
}

/// What comes after the script would be its arguments, so there must be none.
fn script(words: &[String]) -> Option<String> {
    let [program, option, script] = words else {
        return None;
    };
    let name = program.rsplit('/').next()?;
    let is_shell = SHELLS.contains(&name) && OPTIONS.contains(&&**option);
    let script = script.trim();
    (is_shell && !script.is_empty()).then(|| script.to_owned())
}

/// The words of a command line that says nothing but words. `None` if a shell would do anything
/// else with it, or if a quote does not end.
fn words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut rest = line.trim().chars().peekable();
    while rest.peek().is_some() {
        words.push(word(&mut rest)?);
        while rest.next_if(|next| *next == ' ').is_some() {}
    }
    Some(words)
}

fn word(rest: &mut Peekable<Chars<'_>>) -> Option<String> {
    let mut word = String::new();
    while let Some(next) = rest.next_if(|next| *next != ' ') {
        match next {
            '\'' => loop {
                match rest.next()? {
                    '\'' => break,
                    other => word.push(other),
                }
            },
            '"' => quoted(rest, &mut word)?,
            '\\' => word.push(rest.next().filter(|escaped| *escaped != '\n')?),
            plain if plain.is_ascii_alphanumeric() || "/.-_+:,@%".contains(plain) => {
                word.push(plain);
            }
            _ => return None,
        }
    }
    Some(word)
}

/// The rest of a word in double quotes, where some characters still mean something.
fn quoted(rest: &mut Peekable<Chars<'_>>, word: &mut String) -> Option<()> {
    loop {
        match rest.next()? {
            '"' => return Some(()),
            '$' | '`' => return None,
            '\\' => match rest.next()? {
                escaped @ ('$' | '`' | '"' | '\\') => word.push(escaped),
                '\n' => {}
                other => word.extend(['\\', other]),
            },
            other => word.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_shown_without_its_shell() {
        for (command, shown) in [
            ("/bin/zsh -lc 'ls -a'", "ls -a"),
            ("/bin/zsh -lc \"cargo test\"", "cargo test"),
            ("bash -c ls", "ls"),
            ("/opt/homebrew/bin/bash -lc 'a && b | c'", "a && b | c"),
            (r#"/bin/sh -c "echo \"\$HOME\" 'a'""#, "echo \"$HOME\" 'a'"),
            (r"/bin/zsh -lc 'echo '\''a'\'''", "echo 'a'"),
            ("/bin/zsh -lc 'echo '\"'\"'a'\"'\"", "echo 'a'"),
            ("/bin/zsh -lc 'a\nb'", "a\nb"),
        ] {
            assert_eq!(without_shell(command), shown, "{command}");
        }
    }

    #[test]
    fn a_command_that_is_not_certain_is_shown_as_it_is() {
        for command in [
            "ls -a",
            "",
            "/bin/zsh -lc",
            "/bin/zsh -lc ''",
            "/bin/zsh -lc 'ls' extra",
            "/bin/zsh -lc 'ls' > out",
            "/bin/zsh -lc 'ls'; rm a",
            "/bin/zsh -lc 'ls' && rm a",
            "/bin/zsh -lc 'ls'\nrm a",
            "/bin/zsh -lc \"echo $HOME\"",
            "/bin/zsh -lc \"echo `ls`\"",
            "/bin/zsh -lc \"echo \"a b\"\"",
            "/bin/zsh -lc 'ls",
            "/bin/zsh -lc $'ls'",
            "/bin/zsh -x -c 'ls'",
            "PATH=/tmp /bin/zsh -lc 'ls'",
            "/usr/bin/env zsh -lc 'ls'",
            "python3 -c 'print(1)'",
        ] {
            assert_eq!(without_shell(command), command);
        }
    }
}
