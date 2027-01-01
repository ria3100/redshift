// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Draws an icon that is an SVG. It can be by anyone: nothing that it names is loaded, and one that
//! could take long or much memory to draw is not drawn.

use std::panic::catch_unwind;

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::roxmltree::{Document, Node, ParsingOptions};
use resvg::usvg::{ImageHrefResolver, Options, Resolvers, Tree};

/// Elements that take as much time or memory as the SVG says.
const COSTLY: [&str; 5] = [
    "feTurbulence",
    "feConvolveMatrix",
    "feMorphology",
    "marker",
    "pattern",
];
/// Elements that would be missing in what is drawn.
const UNSUPPORTED: [&str; 4] = ["text", "image", "feImage", "foreignObject"];
/// Those that are not drawn again for each element that names them.
const CHEAP: [&str; 2] = ["linearGradient", "radialGradient"];
const MAX_NODES: u32 = 5000;
/// Elements that are drawn, counted again wherever another names them, and how deep they are.
const MAX_DRAWN: usize = 20_000;
const MAX_DEPTH: usize = 50;
/// What a line of dashes counts as.
const DASHES: usize = 1000;

/// At most `side` pixels wide and high, as PNG.
pub(super) fn icon(text: &str, side: u32) -> Option<Vec<u8>> {
    catch_unwind(|| draw(text, side)).ok().flatten()
}

fn draw(text: &str, side: u32) -> Option<Vec<u8>> {
    // Names for texts can stand for more of them.
    if text.contains("<!ENTITY") {
        return None;
    }
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: MAX_NODES,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(text, options).ok()?;
    if !is_simple(&document) {
        return None;
    }
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = Tree::from_xmltree(&document, &Options::default(), &resolvers).ok()?;
    let whole = tree.size().to_int_size();
    let fitted = whole.scale_to_width(side)?;
    let fitted = if fitted.height() > side {
        whole.scale_to_height(side)?
    } else {
        fitted
    };
    let mut image = Pixmap::new(fitted.width(), fitted.height())?;
    let scale = Transform::from_scale(
        f32::from(u16::try_from(fitted.width()).ok()?) / tree.size().width(),
        f32::from(u16::try_from(fitted.height()).ok()?) / tree.size().height(),
    );
    resvg::render(&tree, scale, &mut image.as_mut());
    let shows = image.pixels().iter().any(|pixel| pixel.alpha() > 0);
    shows.then(|| image.encode_png().ok()).flatten()
}

fn is_simple(document: &Document<'_>) -> bool {
    let mut elements = document.descendants().filter(Node::is_element);
    let is_allowed = |node: Node<'_, '_>| {
        let name = node.tag_name().name();
        if name == "style" {
            let style = node.text().unwrap_or_default();
            // It can be about all elements.
            return !style.contains("stroke-dasharray")
                && named_in(style).all(|id| {
                    let named = with_id(document, id);
                    named.is_none_or(|node| CHEAP.contains(&node.tag_name().name()))
                });
        }
        !COSTLY.contains(&name) && !UNSUPPORTED.contains(&name)
    };
    let mut left = MAX_DRAWN;
    elements.all(is_allowed) && is_short(document.root_element(), 0, &mut left)
}

/// Whether drawing `node` takes no more than is `left`.
fn is_short(node: Node<'_, '_>, depth: usize, left: &mut usize) -> bool {
    let has_dashes = node
        .attributes()
        .any(|it| it.name() == "stroke-dasharray" || it.value().contains("stroke-dasharray"));
    let cost = if has_dashes { DASHES } else { 1 };
    if depth > MAX_DEPTH || *left < cost {
        return false;
    }
    *left -= cost;
    let named = node.attributes().flat_map(|attribute| {
        let value = attribute.value();
        let whole = (attribute.name() == "href").then(|| value.trim().strip_prefix('#'));
        whole.flatten().into_iter().chain(named_in(value))
    });
    let named = named.filter_map(|id| with_id(node.document(), id));
    let named = named.filter(|node| !CHEAP.contains(&node.tag_name().name()));
    named
        .chain(node.children().filter(Node::is_element))
        .all(|node| is_short(node, depth + 1, left))
}

/// The IDs in each `url(#…)`.
fn named_in(text: &str) -> impl Iterator<Item = &str> {
    text.split("url(").skip(1).filter_map(|rest| {
        let (name, _) = rest.split_once(')')?;
        let quotes = |c: char| c.is_whitespace() || "\"'".contains(c);
        name.trim_matches(quotes).strip_prefix('#')
    })
}

fn with_id<'a, 'input>(document: &'a Document<'input>, id: &str) -> Option<Node<'a, 'input>> {
    let mut all = document.descendants();
    all.find(|node| node.attribute("id") == Some(id))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn with(content: &str) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 20 10">{content}</svg>"#
        )
    }

    fn draws(content: &str) -> bool {
        icon(&with(content), 64).is_some()
    }

    const RECT: &str = r#"<rect width="20" height="10"/>"#;

    #[test]
    fn a_simple_one_is_drawn_to_its_shape() {
        let png = icon(&with(RECT), 64).unwrap();
        let image = Pixmap::decode_png(&png).unwrap();
        assert_eq!((image.width(), image.height()), (64, 32));
        assert!(image.pixels().iter().all(|pixel| pixel.alpha() == 255));
        for content in [
            r#"<linearGradient id="g"><stop stop-color="red"/></linearGradient><style>.a{fill:url(#g)}</style><rect class="a" width="9" height="9"/>"#,
            r##"<defs><g id="a"><rect width="9" height="9"/></g></defs><use href="#a"/><use xlink:href="#a" x="2"/>"##,
            r#"<clipPath id="c"><rect width="9" height="9"/></clipPath><g clip-path="url(#c)"><rect width="9" height="9"/></g>"#,
        ] {
            assert!(draws(content), "{content}");
        }
        let doctype = r#"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">"#;
        assert!(icon(&format!("{doctype}{}", with(RECT)), 64).is_some());
    }

    #[test]
    fn nothing_outside_is_read() {
        let folder = std::env::temp_dir().join(redshift_core::id::new_id());
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("a.svg");
        std::fs::write(&file, with(RECT)).unwrap();
        let file = file.display();
        for content in [
            format!(r#"<image href="{file}" width="20" height="10"/>"#),
            format!(r#"<image href="file://{file}" width="20" height="10"/>"#),
            format!(r#"<use href="{file}#a"/>"#),
            format!(r#"<style>@import url("{file}");</style><image href="{file}"/>"#),
            format!(
                r#"<filter id="f"><feImage href="{file}"/></filter><g filter="url(#f)">{RECT}</g>"#
            ),
        ] {
            assert!(!draws(&content), "{content}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_could_take_long_is_not_drawn() {
        let begun = Instant::now();
        let groups = (1..40).map(|n| {
            let before = n - 1;
            format!(r##"<g id="a{n}"><use href="#a{before}"/><use href="#a{before}"/></g>"##)
        });
        let groups: String = groups.collect();
        let doubled = format!(r##"<defs><g id="a0">{RECT}</g>{groups}</defs><use href="#a39"/>"##);
        for content in [
            doubled,
            r##"<g id="a"><use href="#a"/></g>"##.into(),
            format!("{}{RECT}{}", "<g>".repeat(4000), "</g>".repeat(4000)),
            format!("{RECT}{}", "<g/>".repeat(6000)),
            format!(
                r#"<filter id="f"><feMorphology radius="999"/></filter><g filter="url(#f)">{RECT}</g>"#
            ),
            r#"<path stroke="red" stroke-dasharray="0.001" d="M0 0H20"/>"#.repeat(21),
        ] {
            assert!(!draws(&content));
        }
        let entities = format!(r#"<!DOCTYPE svg [<!ENTITY a "aaaa">]>{}"#, with(RECT));
        assert_eq!(icon(&entities, 64), None);
        assert!(begun.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn one_that_shows_nothing_or_is_none_is_not_an_icon() {
        for content in [
            "",
            "<text>A</text>",
            r#"<g opacity="0"><rect width="9" height="9"/></g>"#,
        ] {
            assert!(!draws(content), "{content}");
        }
        for text in ["", "<svg", "<html/>", "{}"] {
            assert_eq!(icon(text, 64), None, "{text}");
        }
        let long = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1e9"><rect width="1" height="9"/></svg>"#;
        assert_eq!(icon(long, 64), None);
    }
}
