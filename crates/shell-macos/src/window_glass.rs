// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The one piece of glass under everything in the window, and its color. The sidebar, the top bars
//! and the margins rest on it and draw no background of their own; the panels of content lay a denser
//! layer of the window color on it, which the screens draw (`panel()` in Swift).

use std::cell::Cell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAccessibilityHighContrastAqua,
    NSAppearanceNameAccessibilityHighContrastDarkAqua, NSAppearanceNameAqua,
    NSAppearanceNameDarkAqua, NSBox, NSBoxType, NSColor, NSGlassEffectView, NSGlassEffectViewStyle,
    NSResponder, NSTitlePosition, NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{NSArray, NSObject, NSPoint, NSRect, NSSize};

use crate::cocoa::fill;
use crate::debug::previews;
use crate::swift_ui::set_panel_opacity;

const STYLE: NSGlassEffectViewStyle = NSGlassEffectViewStyle::Regular;

/// How much of the window color is under the glass, as (light, dark) alpha: none, so that it shows
/// as much as it can of what is behind the window.
const ACTIVE: (f64, f64) = (0.0, 0.0);
/// The same in an inactive window.
const INACTIVE: (f64, f64) = (0.0, 0.0);
/// `ACTIVE` with Increase Contrast.
const ACTIVE_STRONG: (f64, f64) = (0.4, 0.6);
/// `INACTIVE` with Increase Contrast.
const INACTIVE_STRONG: (f64, f64) = (0.55, 0.75);

/// Shown instead of the glass with Reduce Transparency, as white: apart from the panels on it.
const OPAQUE_WHITE: (f64, f64) = (0.92, 0.19);

/// How much of the window color a panel of content (the conversation, the changes) lays on the
/// glass.
const PANEL_ACTIVE: f64 = 0.9;
/// The same in an inactive window.
const PANEL_INACTIVE: f64 = 0.87;

/// The corner radius of the glass, in points. Active glass spreads what is behind it inward from
/// its nearest edge, about this deep; with small corners that turns at once where two edges are
/// equally near, which shows as a diagonal line.
const RADIUS: f64 = 300.0;
/// How far the glass reaches past the window, in points, so that neither its round corners nor the
/// light on its edge show in the window.
const OVERHANG: f64 = 100.0;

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
    /// Under the glass, which keeps its strength whether or not the window is active. The glass's
    /// own `tintColor` turns against the theme in an inactive window.
    color: Retained<NSBox>,
    glass: Retained<NSGlassEffectView>,
}

impl WindowGlass {
    /// Lays the glass at the back of `root`, the content of `window`.
    pub(crate) fn install(
        window: &NSWindow,
        root: &NSView,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let color = NSBox::new(mtm);
        color.setBoxType(NSBoxType::Custom);
        color.setTitlePosition(NSTitlePosition::NoTitle);
        color.setBorderWidth(0.0);
        let glass = NSGlassEffectView::new(mtm);
        glass.setCornerRadius(RADIUS);
        glass.setStyle(STYLE);
        let this = Self::alloc(mtm).set_ivars(Parts { color, glass });
        // SAFETY: Calls NSView's `init`.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let Parts { color, glass } = this.ivars();
        fill(root, &this);
        fill(&this, color);
        fill(&this, glass);
        let size = this.bounds().size;
        glass.setFrame(NSRect::new(
            NSPoint::new(-OVERHANG, -OVERHANG),
            NSSize::new(size.width + 2.0 * OVERHANG, size.height + 2.0 * OVERHANG),
        ));
        this.refresh(window);
        // The glass shows what is behind the window only through a clear one.
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        this
    }

    /// Matches the glass and the panels on it to whether `window` is active and to the
    /// accessibility settings. The colors follow the theme by themselves.
    pub(crate) fn refresh(&self, window: &NSWindow) {
        let opaque = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
            || previews("opaque");
        let active = window.isKeyWindow() || window.isMainWindow();
        set_panel_opacity(match (opaque, active) {
            (true, _) => 1.0,
            (false, true) => PANEL_ACTIVE,
            (false, false) => PANEL_INACTIVE,
        });
        let Parts { color, glass } = self.ivars();
        glass.setHidden(opaque);
        let fill = if opaque {
            by_theme(|dark, _| {
                let white = of_theme(OPAQUE_WHITE, dark);
                NSColor::colorWithWhite_alpha(white, 1.0)
            })
        } else {
            let (normal, strong) = if active {
                (ACTIVE, ACTIVE_STRONG)
            } else {
                (INACTIVE, INACTIVE_STRONG)
            };
            by_theme(|dark, contrast| {
                let contrast = contrast || previews("contrast");
                let alpha = of_theme(if contrast { strong } else { normal }, dark);
                NSColor::windowBackgroundColor().colorWithAlphaComponent(alpha)
            })
        };
        color.setFillColor(&fill);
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
