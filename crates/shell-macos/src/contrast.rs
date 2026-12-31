// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Text that programs write in colors that cannot be read on what is behind it. Only its lightness
//! is changed, and only as far as needed.

use std::collections::HashMap;

/// The least contrast on a light and on a dark background. More would change colors in dark that
/// were chosen well.
const LEAST: (f32, f32) = (4.5, 3.0);
/// The same with Increase Contrast.
const LEAST_STRONG: (f32, f32) = (7.0, 4.5);
/// Faint text has to be told from other text, so it needs only this part of the contrast.
const FAINT_SHARE: f32 = 0.5;
/// Of the color of faint text on what is behind it.
const FAINT_ALPHA: f32 = 0.5;
const FAINT: u32 = 0x8000_0000;
/// The window's glass lets this much of white through a dark panel at most.
const GLASS: f32 = 0.095;
/// Backgrounds with less than this luminance are as far from white as from black, or farther.
const MIDDLE: f32 = 0.18;
/// Pairs of colors that are kept.
const MOST_KEPT: usize = 4096;

type Linear = [f32; 3];

/// Colors are alpha, red, green and blue.
pub(crate) struct Contrast {
    /// What the background of the terminal looks like.
    surface: u32,
    least: f32,
    is_strong: bool,
    kept: HashMap<(u32, u32, bool), u32>,
}

impl Contrast {
    pub(crate) fn new() -> Self {
        Self {
            surface: 0,
            least: 1.0,
            is_strong: false,
            kept: HashMap::new(),
        }
    }

    /// `is_own` is one that a program chose for the whole terminal, which hides the glass.
    pub(crate) fn set_background(&mut self, background: u32, is_own: bool) {
        let is_light = luminance(linear(background)) > MIDDLE;
        let surface = if is_own || is_light {
            background
        } else {
            mix(background, u32::MAX, GLASS)
        };
        let (light, dark) = if self.is_strong { LEAST_STRONG } else { LEAST };
        let least = if is_light { light } else { dark };
        if self.surface != surface || self.least.to_bits() != least.to_bits() {
            self.kept.clear();
        }
        (self.surface, self.least) = (surface, least);
    }

    /// Whether to go for more, from the next [`Self::set_background`] on. Returns whether that is new.
    pub(crate) fn set_strong(&mut self, is_strong: bool) -> bool {
        std::mem::replace(&mut self.is_strong, is_strong) != is_strong
    }

    /// The color for text of the color `text` on `behind`, which is 0 for the terminal's own.
    pub(crate) fn readable(&mut self, text: u32, behind: u32, is_faint: bool) -> u32 {
        let key = (text, behind, is_faint);
        if let Some(color) = self.kept.get(&key) {
            return *color;
        }
        let seen = if behind == 0 { self.surface } else { behind };
        // A program that gives both the same color hides the text. One that gives none for behind
        // does not know what is there, and may have meant white for a dark terminal.
        let is_hidden = text == behind;
        let color = if is_hidden {
            text
        } else {
            apart(text, seen, self.least)
        };
        let color = if is_faint {
            let shown = mix(seen, color, FAINT_ALPHA);
            let least = self.least * FAINT_SHARE;
            if is_hidden || ratio(shown, seen) >= least {
                color & 0x00ff_ffff | FAINT
            } else {
                apart(shown, seen, least)
            }
        } else {
            color
        };
        if self.kept.len() >= MOST_KEPT {
            self.kept.clear();
        }
        self.kept.insert(key, color);
        color
    }
}

/// Shapes, which are to look like one with a background or a line beside them.
pub(crate) fn is_shape(text: &str) -> bool {
    let shapes = [
        '\u{2500}'..='\u{259f}',
        '\u{e0b0}'..='\u{e0d7}',
        '\u{1fb00}'..='\u{1fbaf}',
    ];
    let first = text.chars().next();
    first.is_some_and(|first| shapes.iter().any(|range| range.contains(&first)))
}

/// Symbols that a program and its user have agreed on, such as those of Nerd Fonts.
pub(crate) fn is_symbol(text: &str) -> bool {
    let is_private = |char| matches!(char, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}');
    text.chars().next().is_some_and(is_private) && !is_shape(text)
}

/// `text`, lighter or darker if it has to be for `least` on `behind`. It goes on to the side that it
/// is on, or to the other if there is no room.
fn apart(text: u32, behind: u32, least: f32) -> u32 {
    if ratio(text, behind) >= least {
        return text;
    }
    let (color, ground) = (linear(text), luminance(linear(behind)));
    let (lighter, darker) = (
        least * (ground + 0.05) - 0.05,
        (ground + 0.05) / least - 0.05,
    );
    let light = (lighter <= 1.0).then(|| lightened(color, lighter));
    let dark = (darker >= 0.0).then(|| darkened(color, darker));
    let is_lighter = luminance(color) >= ground;
    let best = if is_lighter {
        light.or(dark)
    } else {
        dark.or(light)
    };
    best.unwrap_or(if ground > MIDDLE {
        0xff00_0000
    } else {
        u32::MAX
    })
}

/// As much of each color as before in relation to the others, until one is full, and white from there.
fn lightened(color: Linear, wanted: f32) -> u32 {
    let most = color.into_iter().fold(0.0, f32::max);
    let full = if most > 0.0 {
        color.map(|part| part / most)
    } else {
        [0.0; 3]
    };
    let reached = luminance(full);
    let color = if reached >= wanted {
        full.map(|part| part * wanted / reached)
    } else {
        let white = (wanted - reached) / (1.0 - reached);
        full.map(|part| part + (1.0 - part) * white)
    };
    encoded(color, f32::ceil)
}

fn darkened(color: Linear, wanted: f32) -> u32 {
    let share = wanted / luminance(color);
    encoded(color.map(|part| part * share), f32::floor)
}

fn ratio(one: u32, other: u32) -> f32 {
    let (one, other) = (luminance(linear(one)), luminance(linear(other)));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

fn luminance([red, green, blue]: Linear) -> f32 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

fn linear(color: u32) -> Linear {
    let [_, parts @ ..] = color.to_be_bytes();
    parts.map(|part| {
        let part = f32::from(part) / 255.0;
        if part <= 0.040_45 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// `round` keeps to the side that has the contrast.
fn encoded(color: Linear, round: fn(f32) -> f32) -> u32 {
    let [red, green, blue] = color.map(|part| {
        let part = if part <= 0.003_130_8 {
            part * 12.92
        } else {
            1.055 * part.powf(1.0 / 2.4) - 0.055
        };
        byte(round(part * 255.0))
    });
    u32::from_be_bytes([0xff, red, green, blue])
}

/// Of the values as they are, as the system does it when it draws.
fn mix(one: u32, other: u32, share: f32) -> u32 {
    let ([_, one @ ..], [_, other @ ..]) = (one.to_be_bytes(), other.to_be_bytes());
    let part = |at: usize| {
        let (one, other) = (f32::from(one[at]), f32::from(other[at]));
        byte((one + (other - one) * share).round())
    };
    u32::from_be_bytes([0xff, part(0), part(1), part(2)])
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "it is clamped"
)]
fn byte(value: f32) -> u8 {
    value.clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: u32 = 0xffff_ffff;
    const BLACK: u32 = 0xff00_0000;
    const DARK: u32 = 0xff1e_1e1e;
    /// The palette of `TerminalColors.swift`.
    const NAMED_LIGHT: [u32; 16] = [
        0xff1d_1d1f,
        0xffb3_262b,
        0xff1e_7035,
        0xff7a_5600,
        0xff1f_5fbf,
        0xff8e_3da6,
        0xff0b_6b7a,
        0xff66_666b,
        0xff6e_6e73,
        0xffc4_353a,
        0xff2a_7a3f,
        0xff8a_6200,
        0xff33_70cc,
        0xff9f_50b5,
        0xff1a_7686,
        0xff3a_3a3c,
    ];
    const NAMED_DARK: [u32; 16] = [
        0xff48_484a,
        0xfff2_777a,
        0xff8c_c98f,
        0xffe3_c078,
        0xff7f_b0f0,
        0xffd3_9be0,
        0xff74_c5ce,
        0xffc8_c8cc,
        0xff98_989d,
        0xffff_9a9c,
        0xffa8_e0aa,
        0xfff5_d796,
        0xffa3_c8fa,
        0xffe6_b8f0,
        0xff98_dee5,
        0xffff_ffff,
    ];

    fn on(background: u32, is_strong: bool) -> Contrast {
        let mut contrast = Contrast::new();
        contrast.set_strong(is_strong);
        contrast.set_background(background, false);
        contrast
    }

    #[test]
    fn the_palette_stays_as_it_is_on_the_usual_background() {
        for color in NAMED_LIGHT {
            assert_eq!(
                on(WHITE, false).readable(color, 0, false),
                color,
                "{color:x}"
            );
        }
        for color in &NAMED_DARK[1..] {
            assert_eq!(
                on(DARK, false).readable(*color, 0, false),
                *color,
                "{color:x}"
            );
        }
        let black = on(DARK, false).readable(NAMED_DARK[0], 0, false);
        assert!(ratio(black, 0xff33_3333) >= 3.0, "{black:x}");
    }

    #[test]
    fn all_can_be_read_and_nothing_changes_that_can() {
        let steps = [0_u32, 0x33, 0x80, 0xcc, 0xff];
        let all = steps.iter().flat_map(|red| {
            let green = steps.iter();
            green.flat_map(move |green| {
                steps.map(|blue| 0xff00_0000 | red << 16 | green << 8 | blue)
            })
        });
        let all: Vec<u32> = all.chain(NAMED_LIGHT).chain(NAMED_DARK).collect();
        for (background, is_strong) in [(WHITE, false), (WHITE, true), (DARK, false), (DARK, true)]
        {
            let mut contrast = on(background, is_strong);
            let least = contrast.least;
            for text in &all {
                for behind in &all {
                    let color = contrast.readable(*text, *behind, false);
                    let (before, after) = (ratio(*text, *behind), ratio(color, *behind));
                    if text == behind || before >= least {
                        assert_eq!(color, *text);
                    } else {
                        // On some in the middle neither white nor black has 7.
                        let most = ratio(WHITE, *behind).max(ratio(BLACK, *behind));
                        assert!(
                            after >= least.min(most) - 0.001,
                            "{text:x} on {behind:x} became {color:x}: {after}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn colors_stay_what_they_are() {
        // Pure blue on dark gets lighter, but is no gray.
        let blue = on(DARK, false).readable(0xff00_00ff, 0, false);
        let [_, red, green, full] = blue.to_be_bytes();
        assert!(full == 0xff && red == green && red < 0x90, "{blue:x}");
        // Yellow on white gets darker, with as much red as green.
        let yellow = on(WHITE, false).readable(0xffff_ff00, 0, false);
        let [_, red, green, none] = yellow.to_be_bytes();
        assert!(red == green && red > 0x60 && none == 0, "{yellow:x}");
        // White has no room above a light color.
        let white = on(DARK, false).readable(WHITE, 0xff98_dee5, false);
        assert!(luminance(linear(white)) < 0.3, "{white:x}");
    }

    #[test]
    fn hidden_text_stays_hidden() {
        let mut contrast = on(DARK, false);
        assert_eq!(
            contrast.readable(0xff12_3456, 0xff12_3456, false),
            0xff12_3456
        );
        assert_eq!(contrast.readable(DARK, DARK, true), 0x801e_1e1e);
        // This was meant for another background.
        assert!(ratio(contrast.readable(DARK, 0, false), DARK) >= 3.0);
        assert!(ratio(on(WHITE, false).readable(WHITE, 0, false), WHITE) >= 4.5);
    }

    #[test]
    fn faint_text_can_be_read_and_told_from_other_text() {
        for (background, named) in [(WHITE, NAMED_LIGHT), (DARK, NAMED_DARK)] {
            let mut contrast = on(background, false);
            let surface = contrast.surface;
            for color in named {
                let usual = contrast.readable(color, 0, false);
                let faint = contrast.readable(color, 0, true);
                let shown = if faint >> 24 == 0xff {
                    faint
                } else {
                    mix(surface, faint, FAINT_ALPHA)
                };
                let (usual, faint) = (ratio(usual, surface), ratio(shown, surface));
                assert!(faint >= contrast.least * FAINT_SHARE, "{color:x}: {faint}");
                assert!(usual > faint * 1.3, "{color:x}: {usual} and {faint}");
            }
        }
    }

    #[test]
    fn shapes_are_known() {
        for shape in ["─", "█", "▟", "\u{e0b0}", "\u{e0b7}", "\u{1fb00}"] {
            assert!(is_shape(shape));
        }
        for text in ["", "a", "日", "\u{e0a0}", "●"] {
            assert!(!is_shape(text));
        }
    }

    #[test]
    fn another_background_is_taken_up() {
        let mut contrast = on(DARK, false);
        assert_eq!(contrast.readable(WHITE, 0, false), WHITE);
        contrast.set_background(WHITE, true);
        let text = contrast.readable(0xffee_eeee, 0, false);
        assert!(ratio(text, WHITE) >= 4.5);
    }
}
