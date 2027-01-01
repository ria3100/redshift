// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Views that can be tried on their own, each with a program in `tests/swift` that shows nothing.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use redshift_core::find::{Said, Search};
use redshift_core::fold::ranges;
use redshift_core::text::visible;

const FLAGS: [&str; 6] = [
    "-swift-version",
    "6",
    "-default-isolation",
    "MainActor",
    "-target",
    "arm64-apple-macos26.0",
];

/// Builds the program of `test` with the files of the app that it tries.
fn build(name: &str, source: &str, test: &str) -> PathBuf {
    build_all(name, &[Path::new(source)], test)
}

/// `sources` are in the folder of the screens, unless their paths are whole.
#[expect(clippy::unwrap_used, reason = "only tests build it")]
fn build_all(name: &str, sources: &[&Path], test: &str) -> PathBuf {
    let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let program = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    // As the build script does: a nix shell sets these to an SDK that Xcode's compiler cannot use.
    let status = Command::new("/usr/bin/xcrun")
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .args(["--sdk", "macosx", "swiftc", "-parse-as-library"])
        .args(FLAGS)
        .arg("-o")
        .arg(&program)
        .args(
            sources
                .iter()
                .map(|source| crate_folder.join("swift/UI").join(source)),
        )
        .arg(crate_folder.join("tests/swift").join(test))
        .status()
        .unwrap();
    assert!(status.success(), "{test} does not build");
    program
}

#[test]
fn a_menu_marks_what_holds_when_a_choice_does_not_come_about() {
    let program = build(
        "answerable-picker",
        "Sources/AnswerablePicker.swift",
        "AnswerablePickerTest.swift",
    );
    let output = Command::new(&program).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
}

#[expect(clippy::unwrap_used, reason = "only tests read them")]
fn read_blocks(what: &str, texts: &[&str]) -> Vec<Vec<String>> {
    static PROGRAM: LazyLock<PathBuf> = LazyLock::new(|| {
        build(
            "markdown-blocks",
            "Sources/MarkdownBlocks.swift",
            "MarkdownBlocksTest.swift",
        )
    });
    let hidden =
        ('\0'..=char::MAX).filter(|c| matches!(visible(c.encode_utf8(&mut [0; 4])), Cow::Owned(_)));
    let hidden = serde_json::to_string(&hidden.map(u32::from).collect::<Vec<_>>()).unwrap();
    let output = Command::new(&*PROGRAM)
        .args([what, &serde_json::to_string(texts).unwrap(), &hidden])
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn only_links_that_can_be_opened_are_links() {
    let read = read_blocks(
        "links",
        &[
            "[a](https://a.b) **[c](file:///etc/hosts)** [d](notes.txt) [e](x-other:f)",
            "- <https://a.b>\n- <file:///etc/hosts>",
            "|a|\n|-|\n|[b](https://a.b) [c](file:///etc/hosts)|",
        ],
    );
    assert_eq!(read, [["https://a.b"]; 3]);
}

#[test]
fn files_are_links_where_they_are_named_as_code_or_linked_to() {
    let read = read_blocks(
        "links",
        &[
            "`a.rs` [b](b.rs) b.rs `b.txt` [c](c.txt)",
            "[`a.rs`](https://a.b) [`a.rs`](x-other:f) **`a.rs`**",
            "```\na.rs\n```\n\n    a.rs",
            "|a|\n|-|\n|`a.rs`|",
        ],
    );
    let links: [&[&str]; 4] = [
        &["code:a.rs", "link:b.rs"],
        &["https://a.b", "code:a.rs"],
        &[],
        &["code:a.rs"],
    ];
    assert_eq!(read, links);
}

/// Written in the text or as codes of Markdown.
#[test]
fn characters_that_do_not_show_are_shown_but_not_in_code() {
    let read = read_blocks(
        "texts",
        &[
            "a\u{202E}b&#x202E;c&rlm;d **e&#8203;** `f\u{202E}`",
            "|&#x202E;a|\n|-|\n|b\u{200B}|",
            "# &#x202E;a\n\n- b&#x202E;",
            "```\na\u{202E}b &#x202E;\n```",
            "[a&#x202E;b](https://a.b)",
            "👩\u{200D}💻 &amp; 日本語",
        ],
    );
    let shown: [&[&str]; 6] = [
        &["a⟨U+202E⟩b⟨U+202E⟩c⟨U+200F⟩d e⟨U+200B⟩ f⟨U+202E⟩"],
        &["⟨U+202E⟩a", "b⟨U+200B⟩"],
        &["⟨U+202E⟩a", "b⟨U+202E⟩"],
        &["a\u{202E}b &#x202E;"],
        &["a⟨U+202E⟩b"],
        &["👩\u{200D}💻 & 日本語"],
    ];
    assert_eq!(read, shown);
}

#[test]
fn a_text_is_told_before_composing_ends() {
    let program = build(
        "message-text-view",
        "Sources/MessageTextView.swift",
        "MessageTextViewTest.swift",
    );
    let output = Command::new(&program).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
}

#[test]
fn esc_goes_back_only_when_nothing_else_uses_it() {
    let program = build(
        "last-cancel-button",
        "Sources/LastCancelButton.swift",
        "LastCancelButtonTest.swift",
    );
    let output = Command::new(&program).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
}

#[test]
fn a_part_of_a_text_tells_its_height() {
    let program = build(
        "message-height",
        "Sources/MessageHeight.swift",
        "MessageHeightTest.swift",
    );
    let output = Command::new(&program).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
}

#[test]
fn rows_stay_when_another_of_them_holds_the_place() {
    let program = build(
        "row-places",
        "Sources/RowPlaces.swift",
        "RowPlacesTest.swift",
    );
    let output = Command::new(&program).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
}

#[test]
fn text_gets_the_size_that_the_user_chose() {
    let program = build(
        "text-sizes",
        "../DesignSystem/Sources/Foundations/Typography.swift",
        "TextSizesTest.swift",
    );
    let output = Command::new(&program).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
}

#[test]
fn a_text_that_grows_reads_as_the_whole_does() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Result {
        different: Vec<String>,
        whole: usize,
        parsed: usize,
        defined_late: usize,
        lists: Vec<usize>,
    }
    let program = build_all(
        "markdown-growth",
        &[
            Path::new("Sources/MarkdownBlocks.swift"),
            Path::new("Sources/MarkdownGrowth.swift"),
        ],
        "MarkdownGrowthTest.swift",
    );
    let output = Command::new(program).output().unwrap();
    assert!(output.status.success());
    let result: Result = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result.different, Vec::<String>::new());
    assert!(result.parsed < result.whole * 3, "{}", result.parsed);
    for parsed in result.lists {
        assert!(parsed < result.whole * 3, "{parsed}");
    }
    assert!(
        result.defined_late > result.parsed + result.whole,
        "a definition is for all of it"
    );
}

/// The host finds a text by its own reading of the Markdown, and the screen marks it by that of
/// Foundation.
#[test]
fn the_host_reads_markdown_as_the_screen_does() {
    let texts = [
        "**か**\u{3099} か\u{3099}き `ｶﾞｷ` がき",
        "|ＡＢＣ|abc|\n|-|-|\n|カタカナ|ｶﾀｶﾅ ひらかな|",
        "cafe\u{301} **café** “it’s”…",
        "a **b** c",
        "one\ntwo",
        "one  \ntwo",
        "one\\\ntwo",
        "# h `x`\n\ntext",
        "- a\n- b\n  - c\n\n    more\n- [ ] task",
        "1. a\n2. b",
        "> q\n> r\n>\n> s",
        "```rust\nlet x;\n\nlet y;\n```",
        "    ind\n    b",
        "|a|b|\n|-|-|\n|c|d `e`|",
        "|a|\n|-|\n|`x\\|y`|",
        "<b>x</b> y <!-- c -->",
        "<div>\nraw\n</div>\n\nafter",
        "![alt text](x.png) [l](u \"title\")",
        "~~gone~~ ~x~ stay",
        "a&amp;b &lt; \\*c\\*",
        "https://example.com <https://example.com>",
        "---\n\na",
        "日本**語**\n次",
        "```\nopen",
        "- a\n\n  ```\n  code\n  ```\n- b\nc",
        "\"quoted\" -- it's...",
        "*un closed **x",
        "",
        "[ref]\n\n[ref]: http://a.b",
        "a\u{202E}b&#x202E;c `d\u{200B}` **&rlm;**",
        "```\na\u{202E}b\n```\n\n    c\u{202E}",
        "|a\u{200B}|\n|-|\n|&#8203;|",
        "<b>\u{202E}</b>\n\n<div>\n\u{202E}\n</div>",
        "a\r\nb\u{85}c\u{7}d",
    ];
    let screen = read_blocks("texts", &texts);
    assert_eq!(screen.len(), texts.len());
    let trimmed = |blocks: Vec<String>| {
        let blocks = blocks
            .iter()
            .map(|block| block.trim_matches('\n').to_owned());
        blocks.collect::<Vec<_>>()
    };
    for (text, screen) in texts.iter().zip(&screen) {
        for wanted in [
            "か",
            "がき",
            "か\u{3099}",
            "abc",
            "かな",
            "cafe",
            "café",
            "'",
            ".",
            "a",
            "202e",
        ] {
            let mut search = Search::default();
            search.look_for(wanted.into(), 0);
            let host = search.look([(0, Said::Markdown(text))].into_iter()).total;
            let marked: usize = (screen.iter())
                .map(|block| ranges(wanted, block).len())
                .sum();
            assert_eq!(host as usize, marked, "{wanted:?} in {text:?}");
        }
        let host = trimmed(redshift_core::find::blocks(text));
        assert_eq!(host, trimmed(screen.clone()), "{text:?}");
    }
}

/// The samples are what Rust reads and writes.
#[test]
fn swift_reads_and_writes_the_types_as_rust_does() {
    let types = redshift_protocol::contract::declared().into_iter();
    let lines = types.map(|one| format!("    \"{0}\": {0}.self,\n", one.name));
    let list = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ContractTypes.swift");
    let text = lines.collect::<String>();
    let text = format!("nonisolated var types: [String: any Codable.Type] {{ [\n{text}] }}\n");
    std::fs::write(&list, text).unwrap();
    let sources = [Path::new("Generated/Contract.swift"), &list];
    let program = build_all("contract", &sources, "ContractTest.swift");
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../protocol/samples.json");
    let output = Command::new(&program).arg(samples).output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
}
