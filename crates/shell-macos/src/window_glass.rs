// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The one piece of frosted glass under everything in the window, and its color. The sidebar, the
//! top bars and the margins rest on it and draw no background of their own; the panels of content
//! lay a denser layer of the window color on it, which the screens draw (`panel()` in Swift).

use std::cell::Cell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAccessibilityHighContrastAqua,
    NSAppearanceNameAccessibilityHighContrastDarkAqua, NSAppearanceNameAqua,
    NSAppearanceNameDarkAqua, NSBox, NSBoxType, NSColor, NSResponder, NSTitlePosition, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindow, NSWorkspace,
};
use objc2_foundation::{NSArray, NSObject, NSPoint};

use crate::cocoa::fill;
use crate::debug::previews;
use crate::swift_ui::set_panel_opacity;

/// How much of the window color lies on the glass, as (light, dark) alpha. An inactive window shows
/// more of what is behind it.
const ACTIVE: (f64, f64) = (0.4, 0.4);
const INACTIVE: (f64, f64) = (0.25, 0.25);

/// The same with Increase Contrast.
const ACTIVE_STRONG: (f64, f64) = (0.7, 0.85);
const INACTIVE_STRONG: (f64, f64) = (0.55, 0.75);

/// Shown instead of the glass with Reduce Transparency, as white: apart from the panels on it.
const OPAQUE_WHITE: (f64, f64) = (0.92, 0.19);

/// How much of the window color a panel of content (the conversation, the changes) lays on the
/// glass, in an active window and in an inactive one. With the layer on the glass, 15% and 25% of
/// what is behind the window shows through.
const PANEL_ACTIVE: f64 = 0.75;
const PANEL_INACTIVE: f64 = 0.667;

define_class!(
    /// Fills the window behind everything else, and leaves clicks to the window's content.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftWindowGlass"]
    #[ivars = Parts]
    pub(crate) struct WindowGlass;

    impl WindowGlass {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> {
            None
        }
    }
);

pub(crate) struct Parts {
    /// Not Liquid Glass, which in an active window spreads the colors around the window far inward:
    /// those of the menu bar, over the top bars and the sidebar.
    glass: Retained<NSVisualEffectView>,
    /// On the glass, which hides what is under it.
    color: Retained<NSBox>,
}

impl WindowGlass {
    /// Lays the glass at the back of `root`, the content of `window`.
    pub(crate) fn install(
        window: &NSWindow,
        root: &NSView,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let glass = NSVisualEffectView::new(mtm);
        // Keeps the colors behind the window through the blur.
        glass.setMaterial(NSVisualEffectMaterial::FullScreenUI);
        glass.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        // By itself it turns opaque in an inactive window, in light almost the color of the panels.
        glass.setState(NSVisualEffectState::Active);
        let color = NSBox::new(mtm);
        color.setBoxType(NSBoxType::Custom);
        color.setTitlePosition(NSTitlePosition::NoTitle);
        color.setBorderWidth(0.0);
        let this = Self::alloc(mtm).set_ivars(Parts { glass, color });
        // SAFETY: Calls NSView's `init`.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let Parts { glass, color } = this.ivars();
        fill(root, &this);
        fill(&this, glass);
        fill(&this, color);
        this.refresh(window);
        // The glass shows what is behind the window only through a clear one.
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        this
    }

    /// Matches the glass and the panels on it to whether the window is active and to the
    /// accessibility settings. The colors follow the theme by themselves.
    pub(crate) fn refresh(&self, window: &NSWindow) {
        let active = window.isKeyWindow() || window.isMainWindow();
        let opaque = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
            || previews("opaque");
        set_panel_opacity(match (opaque, active) {
            (true, _) => 1.0,
            (false, true) => PANEL_ACTIVE,
            (false, false) => PANEL_INACTIVE,
        });
        let Parts { glass, color } = self.ivars();
        glass.setHidden(opaque);
        color.setFillColor(&by_theme(move |dark, contrast| {
            if opaque {
                return NSColor::colorWithWhite_alpha(of_theme(OPAQUE_WHITE, dark), 1.0);
            }
            let alpha = match (active, contrast || previews("contrast")) {
                (true, false) => ACTIVE,
                (false, false) => INACTIVE,
                (true, true) => ACTIVE_STRONG,
                (false, true) => INACTIVE_STRONG,
            };
            NSColor::windowBackgroundColor().colorWithAlphaComponent(of_theme(alpha, dark))
        }));
    }
}

fn of_theme((light, dark): (f64, f64), is_dark: bool) -> f64 {
    if is_dark { dark } else { light }
}

/// A color resolved where it is drawn. `make` takes whether the theme is dark and whether Increase
/// Contrast is on; the system colors it uses are those of that appearance.
fn by_theme(make: impl Fn(bool, bool) -> Retained<NSColor>) -> Retained<NSColor> {
    // SAFETY: Reads AppKit-defined constants.
    let names = unsafe {
        [
            NSAppearanceNameAqua,
            NSAppearanceNameDarkAqua,
            NSAppearanceNameAccessibilityHighContrastAqua,
            NSAppearanceNameAccessibilityHighContrastDarkAqua,
        ]
    };
    let settings = [(false, false), (true, false), (false, true), (true, true)];
    let colors: [Retained<NSColor>; 4] = std::array::from_fn(|index| {
        let (dark, contrast) = settings[index];
        let color = Cell::new(None);
        if let Some(appearance) = NSAppearance::appearanceNamed(names[index]) {
            let set = RcBlock::new(|| color.set(Some(make(dark, contrast))));
            appearance.performAsCurrentDrawingAppearance(&set);
        }
        color.take().unwrap_or_else(|| make(dark, contrast))
    });
    let provider = RcBlock::new(move |appearance: NonNull<NSAppearance>| {
        // SAFETY: AppKit passes an appearance valid while the color is resolved.
        let best = unsafe { appearance.as_ref() }
            .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&names));
        let index = best
            .and_then(|best| names.iter().position(|name| best.isEqualToString(name)))
            .unwrap_or(0);
        NonNull::from(&*colors[index])
    });
    // SAFETY: The color retains the provider block, which owns the returned colors.
    unsafe { NSColor::colorWithName_dynamicProvider(None, &provider) }
}
