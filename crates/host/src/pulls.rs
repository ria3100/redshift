// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Asks GitHub how several pull requests are, in one question.

use std::fmt::Write as _;

use redshift_core::pull::{LastSeen, PullRef};
use redshift_core::watch::Heard;
use serde_json::Value;

use crate::github::{Trouble, nears_limit};
use crate::publish::{Gh, last_seen};

/// Pull requests in one question.
pub(crate) const MOST: usize = 20;

/// How each of `pulls` is, all of them on `host`; `None` for one that GitHub does not tell of.
pub(crate) fn read(
    host: &str,
    pulls: &[PullRef],
    gh: Gh<'_>,
) -> (Result<Vec<Option<LastSeen>>, Trouble>, Heard) {
    match ask(host, pulls, gh) {
        Ok(answer) => {
            let heard = if nears_limit(&answer) {
                Heard::Limit
            } else {
                Heard::Answer
            };
            let of = |at| last_seen(&answer["data"][format!("p{at}")]["pullRequest"]);
            (Ok((0..pulls.len()).map(of).collect()), heard)
        }
        Err(trouble) => {
            let heard = trouble.heard();
            (Err(trouble), heard)
        }
    }
}

fn ask(host: &str, pulls: &[PullRef], gh: Gh<'_>) -> Result<Value, Trouble> {
    let mut given = String::new();
    let mut asked = String::new();
    let mut values = Vec::new();
    for (at, pull) in pulls.iter().enumerate() {
        let (owner, name) = pull.repository.split_once('/').unwrap_or_default();
        let _ = write!(given, "$o{at}: String!, $n{at}: String!, $p{at}: Int!, ");
        let _ = write!(
            asked,
            " p{at}: repository(owner: $o{at}, name: $n{at}) {{ \
             pullRequest(number: $p{at}) {{ title state isDraft }} }}"
        );
        values.push(("-f", format!("o{at}={owner}")));
        values.push(("-f", format!("n{at}={name}")));
        values.push(("-F", format!("p{at}={}", pull.number)));
    }
    let query = format!("query=query({given}) {{ rateLimit {{ remaining }}{asked} }}");
    let mut args = vec!["api", "graphql", "--hostname", host, "-f", &query];
    for (kind, value) in &values {
        args.extend([*kind, value]);
    }
    gh(&args)?.answer_in_part()
}

#[cfg(test)]
mod tests {
    use redshift_core::pull::PullState;

    use super::*;
    use crate::github::tests::output;

    fn pulls() -> [PullRef; 3] {
        [1, 2, 3].map(|number| PullRef {
            host: "github.com".to_owned(),
            repository: "o/r".to_owned(),
            number,
            branch: "work".to_owned(),
        })
    }

    #[test]
    fn those_that_are_gone_do_not_hide_the_others() {
        let answer = |left: u32| {
            format!(
                r#"{{"data":{{"rateLimit":{{"remaining":{left}}},
                "p0":{{"pullRequest":{{"title":"A","state":"OPEN","isDraft":true}}}},
                "p1":{{"pullRequest":null}},"p2":null}},"errors":[{{"type":"NOT_FOUND"}}]}}"#
            )
        };
        for (left, expected) in [(4000, Heard::Answer), (100, Heard::Limit)] {
            let gone = "gh: Could not resolve to a PullRequest with the number of 2.";
            let (found, heard) = read("ghe.example", &pulls(), &|args| {
                assert_eq!(args[..4], ["api", "graphql", "--hostname", "ghe.example"]);
                assert!(args.ends_with(&["-f", "o2=o", "-f", "n2=r", "-F", "p2=3"]));
                Ok(output(1, &answer(left), gone))
            });
            let title = "A".to_owned();
            let state = PullState::Draft;
            assert_eq!(found, Ok(vec![Some(LastSeen { title, state }), None, None]));
            assert_eq!(heard, expected);
        }
    }

    #[test]
    fn no_answer_is_told_from_a_limit() {
        for (stdout, stderr, expected) in [
            ("", "error connecting to api.github.com", Heard::Failure),
            (
                r#"{"errors":[{"type":"RATE_LIMITED"}]}"#,
                "gh: API rate limit exceeded",
                Heard::Limit,
            ),
        ] {
            let (found, heard) = read("github.com", &pulls(), &|_| Ok(output(1, stdout, stderr)));
            assert!(found.is_err());
            assert_eq!(heard, expected);
        }
    }
}
