// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Which files or commands the user may mean while typing.

use std::collections::BTreeSet;

/// The candidates that fit `query` best, at most `limit`. A candidate's name is what follows its
/// last `/` (a file) or `:` (a command of a plugin).
pub fn rank<'a>(
    query: &str,
    candidates: impl IntoIterator<Item = &'a str>,
    limit: usize,
) -> Vec<&'a str> {
    let query = query.to_lowercase();
    let mut found: Vec<_> = candidates
        .into_iter()
        .filter_map(|candidate| Some((score(&query, &candidate.to_lowercase())?, candidate)))
        .collect();
    found.sort_by_key(|(score, candidate)| (*score, candidate.len()));
    // Scattered letters are a guess, for when nothing else fits.
    if found.first().is_some_and(|(score, _)| *score < SCATTERED) {
        found.retain(|(score, _)| *score < SCATTERED);
    }
    found.truncate(limit);
    found.into_iter().map(|(_, candidate)| candidate).collect()
}

/// The score of a candidate that only has the letters in their order.
const SCATTERED: usize = 5;

/// Lower is better.
fn score(query: &str, candidate: &str) -> Option<usize> {
    let whole = candidate.trim_end_matches('/');
    if query.is_empty() {
        return Some(whole.matches(['/', ':']).count().min(SCATTERED - 1));
    }
    let name = whole.rsplit(['/', ':']).next().unwrap_or(whole);
    [
        name == query,
        name.starts_with(query),
        candidate.starts_with(query),
        name.contains(query),
        candidate.contains(query),
        has_in_order(candidate, query),
    ]
    .iter()
    .position(|fits| *fits)
}

fn has_in_order(text: &str, letters: &str) -> bool {
    let mut text = text.chars();
    letters.chars().all(|letter| text.any(|c| c == letter))
}

/// `files` with the folders they are in, which end with `/`.
pub fn with_folders(files: Vec<String>) -> Vec<String> {
    let mut folders = BTreeSet::new();
    for file in &files {
        for (index, _) in file.match_indices('/').rev() {
            if !folders.insert(file[..=index].to_owned()) {
                break;
            }
        }
    }
    folders.into_iter().chain(files).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_counts_more_than_the_path() {
        let files = [
            "chat/notes.md",
            "src/chat.rs",
            "src/my_chat.rs",
            "src/c_h_a_t.rs",
            "readme.md",
        ];
        assert_eq!(
            rank("Chat", files, 9),
            ["src/chat.rs", "chat/notes.md", "src/my_chat.rs"]
        );
        assert_eq!(rank("rdme", files, 9), ["readme.md"]);
        assert_eq!(rank("chat", files, 1), ["src/chat.rs"]);
        assert_eq!(
            rank("use", ["figma:use-it", "because", "use"], 9),
            ["use", "figma:use-it", "because"]
        );
    }

    #[test]
    fn without_a_query_the_top_comes_first() {
        assert_eq!(rank("", ["a/b/c", "a/", "d"], 9), ["d", "a/", "a/b/c"]);
    }

    #[test]
    fn folders_are_listed_once() {
        let files = ["a/b/c", "a/b/d", "e"].map(str::to_owned).to_vec();
        assert_eq!(with_folders(files), ["a/", "a/b/", "a/b/c", "a/b/d", "e"]);
    }
}
