// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! UI strings. Each language has Fluent catalogs in `locales/<language>/*.ftl`, embedded at build
//! time; English is the source and the fallback for missing messages. Look strings up with
//! `tr!`. The app's own language is resolved once from its localizations (which follow
//! `AppleLanguages`), so a change applies after a restart. What is made for a screen is in the
//! language of that ([`within`]).

use std::cell::Cell;
use std::sync::OnceLock;

pub use fluent_bundle::FluentArgs;
use fluent_bundle::FluentResource;
use fluent_bundle::concurrent::FluentBundle;

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

pub const SOURCE_LANGUAGE: &str = "en";

/// Supported languages: the `.lproj` / `AppleLanguages` code and the language's own name.
pub const LANGUAGES: &[(&str, &str)] = &[("en", "English"), ("ja", "日本語")];

/// In the order of [`LANGUAGES`].
static BUNDLES: [OnceLock<FluentBundle<FluentResource>>; LANGUAGES.len()] =
    [const { OnceLock::new() }; LANGUAGES.len()];

thread_local! {
    /// The language of [`within`].
    static CURRENT: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Looks up a UI string by key, with optional named arguments (`name = value`).
#[macro_export]
macro_rules! tr {
    ($key:literal) => {
        $crate::text($key, None)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::FluentArgs::new();
        $(args.set(stringify!($name), $value);)+
        $crate::text($key, Some(&args))
    }};
}

/// The app's own language, one of [`LANGUAGES`].
pub fn language() -> &'static str {
    static LANGUAGE: OnceLock<&'static str> = OnceLock::new();
    LANGUAGE.get_or_init(|| {
        let preferred = redshift_os::languages();
        preferred
            .iter()
            .find_map(|code| supported(code))
            .unwrap_or(SOURCE_LANGUAGE)
    })
}

/// Runs `make` with the strings of `language`, one of [`LANGUAGES`], on this thread.
pub fn within<R>(language: &'static str, make: impl FnOnce() -> R) -> R {
    struct Before(Option<&'static str>);
    impl Drop for Before {
        fn drop(&mut self) {
            CURRENT.set(self.0);
        }
    }
    let _before = Before(CURRENT.replace(Some(language)));
    make()
}

/// Maps a localization code (e.g. `en_US`, `ja-JP`) to a supported language.
pub fn supported(code: &str) -> Option<&'static str> {
    let code = code.replace('_', "-");
    let exact = LANGUAGES
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(&code));
    let base = || {
        let prefix = code.split('-').next().unwrap_or_default();
        LANGUAGES
            .iter()
            .find(|(c, _)| c.eq_ignore_ascii_case(prefix))
    };
    exact.or_else(base).map(|(c, _)| *c)
}

pub fn text(key: &str, args: Option<&FluentArgs<'_>>) -> String {
    let language = CURRENT.get().unwrap_or_else(language);
    let at = LANGUAGES.iter().position(|(code, _)| *code == language);
    let bundle = BUNDLES[at.unwrap_or_default()].get_or_init(|| build(language));
    let Some(pattern) = bundle.get_message(key).and_then(|m| m.value()) else {
        debug_assert!(false, "missing UI string: {key}");
        return key.to_owned();
    };
    let mut errors = Vec::new();
    let value = bundle.format_pattern(pattern, args, &mut errors);
    debug_assert!(errors.is_empty(), "formatting {key}: {errors:?}");
    value.into_owned()
}

fn build(language: &str) -> FluentBundle<FluentResource> {
    let locale = language.parse().unwrap_or_default();
    let mut bundle = FluentBundle::new_concurrent(vec![locale]);
    // Isolation marks would show up as stray characters in AppKit labels.
    bundle.set_use_isolating(false);
    for source in catalog(SOURCE_LANGUAGE) {
        bundle.add_resource_overriding(resource(source));
    }
    if language != SOURCE_LANGUAGE {
        for source in catalog(language) {
            bundle.add_resource_overriding(resource(source));
        }
    }
    bundle
}

fn catalog(language: &str) -> &'static [&'static str] {
    CATALOGS
        .iter()
        .find(|(l, _)| *l == language)
        .map_or(&[], |(_, files)| files)
}

fn resource(source: &str) -> FluentResource {
    FluentResource::try_new(source.to_owned()).unwrap_or_else(|(resource, errors)| {
        debug_assert!(false, "invalid catalog: {errors:?}");
        resource
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use fluent_syntax::ast;

    use super::{CATALOGS, LANGUAGES, SOURCE_LANGUAGE, catalog, supported, within};

    /// Message ids with the variables each uses.
    fn messages(language: &str) -> Vec<(String, BTreeSet<String>)> {
        let mut found = Vec::new();
        for source in catalog(language) {
            let parsed = fluent_syntax::parser::parse(*source)
                .unwrap_or_else(|(_, errors)| panic!("{language}: {errors:?}"));
            for entry in parsed.body {
                if let ast::Entry::Message(message) = entry {
                    let mut variables = BTreeSet::new();
                    if let Some(pattern) = &message.value {
                        collect_variables(pattern, &mut variables);
                    }
                    found.push((message.id.name.to_owned(), variables));
                }
            }
        }
        found
    }

    fn collect_variables(pattern: &ast::Pattern<&str>, out: &mut BTreeSet<String>) {
        for element in &pattern.elements {
            if let ast::PatternElement::Placeable { expression } = element {
                collect_expression(expression, out);
            }
        }
    }

    fn collect_expression(expression: &ast::Expression<&str>, out: &mut BTreeSet<String>) {
        match expression {
            ast::Expression::Inline(inline) => collect_inline(inline, out),
            ast::Expression::Select { selector, variants } => {
                collect_inline(selector, out);
                for variant in variants {
                    collect_variables(&variant.value, out);
                }
            }
        }
    }

    fn collect_inline(inline: &ast::InlineExpression<&str>, out: &mut BTreeSet<String>) {
        match inline {
            ast::InlineExpression::VariableReference { id } => {
                out.insert(id.name.to_owned());
            }
            ast::InlineExpression::FunctionReference { arguments, .. } => {
                for argument in &arguments.positional {
                    collect_inline(argument, out);
                }
            }
            ast::InlineExpression::Placeable { expression } => collect_expression(expression, out),
            _ => {}
        }
    }

    #[test]
    fn every_language_has_a_catalog() {
        for (language, _) in LANGUAGES {
            assert!(
                CATALOGS.iter().any(|(l, _)| l == language),
                "no locales/{language}"
            );
        }
        assert_eq!(
            CATALOGS.len(),
            LANGUAGES.len(),
            "unexpected locale directory"
        );
    }

    #[test]
    fn catalogs_match_the_source() {
        let source = messages(SOURCE_LANGUAGE);
        let mut ids = BTreeSet::new();
        for (id, _) in &source {
            assert!(ids.insert(id.clone()), "duplicate message {id}");
        }
        for (language, _) in LANGUAGES.iter().filter(|(l, _)| *l != SOURCE_LANGUAGE) {
            let translated = messages(language);
            for (id, variables) in &source {
                let found = translated.iter().find(|(t, _)| t == id);
                let Some((_, theirs)) = found else {
                    panic!("{language} is missing {id}");
                };
                assert_eq!(theirs, variables, "{language}: variables of {id}");
            }
            for (id, _) in &translated {
                assert!(ids.contains(id), "{language} has unknown message {id}");
            }
        }
    }

    /// See "Words" in the `redshift-ui` skill.
    #[test]
    fn japanese_keeps_to_its_words_and_forms() {
        const AVOIDED: [&str; 9] = [
            "承認",
            "版",
            "据え置",
            "手元",
            "シェル",
            "サーバー",
            "クライアント",
            "後片付け",
            "プルリクエスト",
        ];
        const ONE_LINE_AREAS: [&str; 8] = [
            "chat-",
            "limit-",
            "lost-",
            "menu-",
            "queue-",
            "sidebar-",
            "watch-state-",
            "watch-wait-",
        ];
        const ONE_LINE_KINDS: [&str; 3] = ["-title", "-button", "-tooltip"];
        for source in catalog("ja") {
            for line in source.lines().filter(|line| !line.starts_with('#')) {
                let avoided = AVOIDED.iter().find(|word| line.contains(**word));
                assert_eq!(avoided, None, "{line}");
                let Some((id, text)) = line.split_once(" = ") else {
                    continue;
                };
                let is_one_line = ONE_LINE_KINDS.iter().any(|kind| id.ends_with(kind))
                    || ONE_LINE_AREAS.iter().any(|area| id.starts_with(area))
                        && !id.ends_with("-message");
                assert!(!(is_one_line && text.ends_with('。')), "{line}");
            }
        }
    }

    #[test]
    fn english_is_spelled_as_apple_does() {
        for source in catalog("en") {
            for line in source.lines().filter(|line| !line.starts_with('#')) {
                let line = line.to_lowercase();
                let is_british = line.contains("cancelled") || line.contains("cancelling");
                assert!(!is_british, "{line}");
            }
        }
    }

    /// Whether `line` breaks "Words" in the `redshift-ui` skill: a count has a space before its
    /// unit, a date or a time has none.
    fn is_spaced_wrongly(line: &str) -> bool {
        const COUNTS: [&str; 9] = [
            "件",
            "個",
            "回",
            "行",
            "番目",
            "ファイル",
            "ターン",
            "KB",
            "MB",
        ];
        const TIMES: [&str; 6] = ["分", "秒", "時間", "日", "週間", "つ"];
        line.char_indices().any(|(at, last)| {
            let rest = &line[at + last.len_utf8()..];
            let is_number = last.is_ascii_digit() || last == '}';
            let begins =
                |text: &str, units: &[&str]| units.iter().any(|unit| text.starts_with(unit));
            is_number
                && (begins(rest, &COUNTS)
                    || (rest.strip_prefix(' ')).is_some_and(|rest| begins(rest, &TIMES)))
        })
    }

    #[test]
    fn japanese_spaces_its_numbers_in_one_way() {
        for right in [
            "3 件",
            "{ $count } 件",
            "14日後",
            "{ $minutes }分",
            "{ $time } 時点",
            "1つの",
        ] {
            assert!(!is_spaced_wrongly(right), "{right}");
        }
        for wrong in ["3件", "{ $count }件", "1 日", "{ $minutes } 分", "1 つの"] {
            assert!(is_spaced_wrongly(wrong), "{wrong}");
        }
        for source in catalog("ja") {
            for line in source.lines().filter(|line| !line.starts_with('#')) {
                assert!(!is_spaced_wrongly(line), "{line}");
            }
        }
    }

    /// Every key looked up with `tr!` in the sources names a message in the source catalog.
    #[test]
    fn used_keys_exist() {
        let ids: BTreeSet<String> = messages(SOURCE_LANGUAGE)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let own = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut stack = vec![
            own.join("../host/src"),
            own.join("../screen/src"),
            own.join("../shell-macos/src"),
        ];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir)
                .expect("readable source directory")
                .flatten()
            {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let code = std::fs::read_to_string(&path).expect("readable source");
                    for (index, _) in code.match_indices("tr!(\"") {
                        let before = code[..index].chars().next_back();
                        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let rest = &code[index + 5..];
                        let key = &rest[..rest.find('"').unwrap_or(0)];
                        assert!(ids.contains(key), "{}: unknown key {key}", path.display());
                    }
                }
            }
        }
    }

    #[test]
    fn strings_are_in_the_language_they_are_made_within() {
        let cancel = || tr!("dialog-cancel");
        let own = cancel();
        let both = within("ja", || (cancel(), within("en", cancel), cancel()));
        assert_eq!(
            both,
            ("キャンセル".into(), "Cancel".into(), "キャンセル".into())
        );
        assert!(std::panic::catch_unwind(|| within("ja", || panic!("deliberate"))).is_err());
        assert_eq!(cancel(), own, "also after a panic");
    }

    #[test]
    fn maps_localization_codes() {
        assert_eq!(supported("ja"), Some("ja"));
        assert_eq!(supported("en_US"), Some("en"));
        assert_eq!(supported("ar"), None);
    }
}
