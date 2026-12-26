// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Launch, quit, the window, and the commands of the menu bar.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer as _, NSApplication, NSApplicationDelegate,
    NSApplicationTerminateReply, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor,
    NSGlassEffectView, NSMenuItem, NSSplitView, NSSplitViewController, NSSplitViewItem, NSView,
    NSViewController, NSWindow, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};

use crate::cocoa::{confirm, keep_when_closed};
use crate::controller;
use crate::swift_ui::Action;

/// The app name as shown to the user (menus, window titles).
pub(crate) const APP_NAME: &str = "Redshift";

const WINDOW_SIZE: NSSize = NSSize::new(1180.0, 780.0);
const WINDOW_MIN_SIZE: NSSize = NSSize::new(760.0, 480.0);
const SIDEBAR_WIDTH: f64 = 280.0;
const SIDEBAR_MIN_WIDTH: f64 = 240.0;
const SIDEBAR_MAX_WIDTH: f64 = 420.0;
const CHAT_MIN_WIDTH: f64 = 440.0;

/// Under these names macOS remembers the window's frame and the sidebar's width.
const WINDOW_AUTOSAVE: &str = "main";
const SPLIT_AUTOSAVE: &str = "main-split";

thread_local! {
    static MAIN_WINDOW: OnceCell<MainWindow> = const { OnceCell::new() };
}

struct MainWindow {
    window: Retained<NSWindow>,
    sidebar: Retained<NSSplitViewItem>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftAppDelegate"]
    pub(crate) struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            controller::load();
            open_window(self.mtm());
            if !crate::debug::reads_actions() {
                NSApplication::sharedApplication(self.mtm()).activate();
            }
            crate::swift_ui::show_debug_gallery();
            crate::debug::start();
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _notification: &NSNotification) {
            controller::activated();
        }

        /// Agents go on while the window is closed; the Dock icon opens it again.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            show_window();
            false
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            let working = controller::working_count();
            let sure = working == 0
                || confirm(
                    self.mtm(),
                    &tr!("dialog-quit-title", count = working),
                    &tr!("dialog-quit-message"),
                    &tr!("dialog-quit-button"),
                );
            if !sure {
                return NSApplicationTerminateReply::TerminateCancel;
            }
            controller::shut_down();
            NSApplicationTerminateReply::TerminateNow
        }
    }

    impl AppDelegate {
        #[unsafe(method(newTask:))]
        fn new_task(&self, _sender: Option<&AnyObject>) {
            show_window();
            controller::perform(Action::NewTask { project: None, bot: None });
        }

        #[unsafe(method(addProject:))]
        fn add_project(&self, _sender: Option<&AnyObject>) {
            show_window();
            controller::perform(Action::AddProject);
        }

        #[unsafe(method(nextWaiting:))]
        fn next_waiting(&self, _sender: Option<&AnyObject>) {
            show_window();
            controller::perform(Action::NextWaiting);
        }

        #[unsafe(method(stopTask:))]
        fn stop_task(&self, _sender: Option<&AnyObject>) {
            if let Some(task) = controller::selected_task() {
                controller::perform(Action::Stop { task });
            }
        }

        #[unsafe(method(deleteTask:))]
        fn delete_task(&self, _sender: Option<&AnyObject>) {
            if let Some(task) = controller::selected_task() {
                controller::perform(Action::DeleteTask { task });
            }
        }

        #[unsafe(method(toggleTaskSidebar:))]
        fn toggle_task_sidebar(&self, _sender: Option<&AnyObject>) {
            toggle_sidebar();
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let action = item.action();
            let selected = controller::selected_task();
            if action == Some(sel!(newTask:)) {
                controller::has_projects()
            } else if action == Some(sel!(nextWaiting:)) {
                controller::others_wait()
            } else if action == Some(sel!(stopTask:)) {
                selected.is_some_and(|task| controller::is_working(&task))
            } else if action == Some(sel!(deleteTask:)) {
                selected.is_some()
            } else {
                true
            }
        }
    }
);

define_class!(
    /// The sidebar and the chat are set apart by the glass alone: no line between them.
    #[unsafe(super(NSSplitView))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftSplitView"]
    struct SplitView;

    impl SplitView {
        #[unsafe(method_id(dividerColor))]
        fn divider_color(&self) -> Retained<NSColor> {
            NSColor::clearColor()
        }
    }
);

impl AppDelegate {
    pub(crate) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

fn open_window(mtm: MainThreadMarker) {
    let Some((sidebar, chat)) = controller::make_screens() else {
        eprintln!("redshift: the window's screens could not be made");
        return;
    };
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::FullSizeContentView;
    // SAFETY: NSWindow's designated initializer; the window is kept in `MAIN_WINDOW`.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::ZERO, WINDOW_SIZE),
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    keep_when_closed(&window);
    window.setTitle(&NSString::from_str(APP_NAME));
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarAppearsTransparent(true);

    // The glass behind everything shows what is behind the window.
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));

    let split = NSSplitViewController::new(mtm);
    // SAFETY: NSView's initializer, on a class that adds no state.
    let split_view: Retained<SplitView> = unsafe { msg_send![SplitView::alloc(mtm), init] };
    split_view.setVertical(true);
    split.setSplitView(&split_view);
    let sidebar = split_item(&sidebar, SIDEBAR_MIN_WIDTH, mtm);
    sidebar.setMaximumThickness(SIDEBAR_MAX_WIDTH);
    sidebar.setCanCollapse(true);
    let chat = split_item(&chat, CHAT_MIN_WIDTH, mtm);
    // The chat takes up the change when the window is resized.
    chat.setHoldingPriority(sidebar.holdingPriority() - 1.0);
    split.addSplitViewItem(&sidebar);
    split.addSplitViewItem(&chat);
    split
        .splitView()
        .setDividerStyle(objc2_app_kit::NSSplitViewDividerStyle::Thin);
    let root = NSViewController::new(mtm);
    root.setView(&NSView::new(mtm));
    root.addChildViewController(&split);
    let glass = NSGlassEffectView::new(mtm);
    glass.setCornerRadius(0.0);
    fill(&root.view(), &glass);
    fill(&root.view(), &split.view());
    window.setContentViewController(Some(&root));
    window.setContentMinSize(WINDOW_MIN_SIZE);
    window.setContentSize(WINDOW_SIZE);
    window.center();
    split
        .splitView()
        .setPosition_ofDividerAtIndex(SIDEBAR_WIDTH, 0);
    split
        .splitView()
        .setAutosaveName(Some(&NSString::from_str(SPLIT_AUTOSAVE)));
    window.setFrameAutosaveName(&NSString::from_str(WINDOW_AUTOSAVE));
    let collapsed = sidebar.isCollapsed();
    MAIN_WINDOW.with(|main| {
        let _ = main.set(MainWindow { window, sidebar });
    });
    controller::set_sidebar_shown(!collapsed);
    show_window();
    if controller::selected_task().is_none() {
        // Otherwise the search field takes the focus.
        MAIN_WINDOW.with(|main| {
            if let Some(main) = main.get() {
                main.window.makeFirstResponder(None);
            }
        });
    }
}

/// Adds `view` to `parent`, always as large as it.
fn fill(parent: &NSView, view: &NSView) {
    view.setFrame(parent.bounds());
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    parent.addSubview(view);
}

fn split_item(view: &NSView, min_width: f64, mtm: MainThreadMarker) -> Retained<NSSplitViewItem> {
    let holder = NSViewController::new(mtm);
    holder.setView(view);
    let item = NSSplitViewItem::splitViewItemWithViewController(&holder);
    item.setMinimumThickness(min_width);
    item
}

fn show_window() {
    MAIN_WINDOW.with(|main| {
        if let Some(main) = main.get() {
            if crate::debug::reads_actions() {
                main.window.orderBack(None);
            } else {
                main.window.makeKeyAndOrderFront(None);
            }
        }
    });
}

pub(crate) fn toggle_sidebar() {
    let shown = MAIN_WINDOW.with(|main| {
        let sidebar = &main.get()?.sidebar;
        let collapse = !sidebar.isCollapsed();
        sidebar.animator().setCollapsed(collapse);
        Some(!collapse)
    });
    if let Some(shown) = shown {
        controller::set_sidebar_shown(shown);
    }
}
