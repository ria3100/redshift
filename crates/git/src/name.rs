// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Names for branches and folders. Branches are published, so they say only what the work is.

use std::hash::{BuildHasher as _, RandomState};

const MAX_LENGTH: usize = 40;

/// `text` as a branch name of lowercase ASCII words joined by hyphens; `None` if it has none.
pub fn branch_name(text: &str) -> Option<String> {
    let mut name = String::new();
    for word in text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let length = name.len() + usize::from(!name.is_empty()) + word.len();
        if length > MAX_LENGTH {
            break;
        }
        if !name.is_empty() {
            name.push('-');
        }
        name.push_str(&word.to_ascii_lowercase());
    }
    name.contains(|c: char| c.is_ascii_alphabetic())
        .then_some(name)
}

/// `name` as one folder of a path that needs no quoting in a shell.
pub fn folder_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let safe = safe.trim_matches(['-', '.']);
    if safe.is_empty() {
        "project".to_owned()
    } else {
        safe.to_owned()
    }
}

const ADJECTIVES: &[&str] = &[
    "amber", "brave", "bright", "calm", "clear", "crisp", "early", "gentle", "golden", "happy",
    "light", "lucky", "mellow", "quick", "quiet", "silver", "soft", "sunny", "swift", "warm",
];
const NOUNS: &[&str] = &[
    "breeze", "brook", "cedar", "cloud", "coast", "field", "forest", "garden", "harbor", "hill",
    "island", "lake", "maple", "meadow", "moon", "pine", "rain", "river", "stone", "valley",
];

/// Two words to remember a branch by when nothing tells what it is for. Others may have the same.
pub fn chance_name() -> String {
    // Each `RandomState` has other keys, so this needs no source of random numbers.
    let pick = |words: &[&'static str]| {
        let random = RandomState::new().hash_one(());
        usize::try_from(random % words.len() as u64).map_or("", |index| words[index])
    };
    format!("{}-{}", pick(ADJECTIVES), pick(NOUNS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_names_are_plain_words() {
        assert_eq!(
            branch_name("  Add `zip` shipping!\n").as_deref(),
            Some("add-zip-shipping")
        );
        assert_eq!(
            branch_name("--upload-pack=x").as_deref(),
            Some("upload-pack-x")
        );
        assert_eq!(branch_name("送料を追加"), None);
        assert_eq!(branch_name("123"), None, "could be taken for a commit");
        let long = branch_name(&"word ".repeat(20)).unwrap();
        assert!(long.len() <= MAX_LENGTH && !long.ends_with('-'), "{long}");
    }

    #[test]
    fn folder_names_need_no_quoting() {
        assert_eq!(folder_name("My App (old)"), "My-App--old");
        assert_eq!(folder_name(".."), "project");
        assert_eq!(folder_name("お店"), "お店");
    }

    #[test]
    fn a_name_by_chance_is_a_branch_name() {
        for _ in 0..100 {
            let name = chance_name();
            assert_eq!(branch_name(&name).as_deref(), Some(name.as_str()));
        }
    }
}
