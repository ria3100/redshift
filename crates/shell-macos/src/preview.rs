// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The window that shows what is in a file. Nothing there can open or run it.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSView, NSWindow, NSWindowDelegate};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSSize, NSString};
use redshift_os::on_main;
use redshift_protocol::message::Showing;
use redshift_protocol::place;
use redshift_screen::app::Event;
use redshift_screen::log;

use crate::app::{bring_up, make_window};
use crate::copies::{self, Copy, Look, look_at};
use crate::{run, swift_ui};

const SIZE: NSSize = NSSize::new(800.0, 600.0);
const MIN_SIZE: NSSize = NSSize::new(320.0, 240.0);

struct Preview {
    window: Retained<NSWindow>,
    content: Retained<NSView>,
    /// The window does not keep it.
    _watcher: Retained<Watcher>,
}

thread_local! {
    /// Made for the first file, and shown again for the next ones.
    static PREVIEW: OnceCell<Preview> = const { OnceCell::new() };
    /// What the window shows, unless it is text.
    static SHOWN: RefCell<Option<Copy>> = const { RefCell::new(None) };
    /// The number of the last file that was asked for.
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftPreviewWatcher"]
    struct Watcher;

    unsafe impl NSObjectProtocol for Watcher {}

    unsafe impl NSWindowDelegate for Watcher {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            SHOWN.take();
        }
    }
);

impl Watcher {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `init` of `NSObject` has no preconditions.
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

/// Shows the file once it was read, unless the user asks for another one before.
pub(crate) fn show(path: String, title: String, how: Showing) {
    let number = ASKED.get() + 1;
    ASKED.set(number);
    let work = move || {
        let look = look_at(Path::new(&path), &how, &place::shown());
        on_main(move || {
            if ASKED.get() == number {
                came(&path, &title, look);
            }
        });
    };
    let thread = std::thread::Builder::new().name("preview".into());
    if let Err(error) = thread.spawn(work) {
        could_not_show(&error);
    }
}

fn came(path: &str, title: &str, look: std::io::Result<Look>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let look = match look {
        Ok(look) => look,
        Err(error) => return could_not_show(&error),
    };
    if crate::debug::reads_actions() {
        eprintln!("redshift: shown: {path}");
    }
    PREVIEW.with(|preview| {
        if preview.get().is_none()
            && let Some(made) = make(mtm, title)
        {
            let _ = preview.set(made);
        }
        let Some(Preview {
            window, content, ..
        }) = preview.get()
        else {
            return;
        };
        window.setTitle(&NSString::from_str(title));
        let copy = match look {
            Look::Text { text, is_cut } => {
                swift_ui::preview_text(content, &text, is_cut);
                None
            }
            Look::Copy(copy) => {
                swift_ui::preview(content, &copy.path().to_string_lossy());
                Some(copy)
            }
            Look::Itself => {
                swift_ui::preview(content, path);
                None
            }
        };
        // The one before is not shown any more.
        SHOWN.replace(copy);
        bring_up(window);
        window.makeFirstResponder(Some(content));
    });
}

fn make(mtm: MainThreadMarker, title: &str) -> Option<Preview> {
    let content = swift_ui::make_preview()?;
    let window = make_window(mtm, &content, title, (SIZE, MIN_SIZE));
    let watcher = Watcher::new(mtm);
    window.setDelegate(Some(ProtocolObject::from_ref(&*watcher)));
    Some(Preview {
        window,
        content,
        _watcher: watcher,
    })
}

fn could_not_show(error: &std::io::Error) {
    log::could_not("read a file to show", error);
    run::tell(Event::CouldNotShowFile);
}

/// At launch, once no other app with the same data is there, and at the end.
pub(crate) fn clear() {
    SHOWN.take();
    copies::clear(&place::shown());
}
