// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Launch, quit, the window, and the commands of the menu bar.

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer as _, NSApplication, NSApplicationDelegate,
    NSApplicationTerminateReply, NSBackingStoreType, NSColor, NSControlStateValue,
    NSControlStateValueOff, NSControlStateValueOn, NSMenuItem, NSSplitView, NSSplitViewController,
    NSSplitViewItem, NSView, NSViewController, NSWindow, NSWindowDelegate, NSWindowStyleMask,
    NSWindowTitleVisibility, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};

use crate::cocoa::{confirm, fill, keep_when_closed};
use crate::controller::{self, attention, rewind, watch};
use crate::publish::Step;
use crate::swift_ui::Action;
use crate::swift_ui::contract::SnoozeUntil;
use crate::window_glass::WindowGlass;

/// The app name as shown to the user (menus, window titles).
pub(crate) const APP_NAME: &str = "Redshift";

const WINDOW_SIZE: NSSize = NSSize::new(1180.0, 780.0);
const WINDOW_MIN_SIZE: NSSize = NSSize::new(760.0, 480.0);
const SIDEBAR_WIDTH: f64 = 280.0;
const SIDEBAR_MIN_WIDTH: f64 = 240.0;
const SIDEBAR_MAX_WIDTH: f64 = 420.0;
const CHAT_MIN_WIDTH: f64 = 400.0;
const CHANGES_WIDTH: f64 = 480.0;
const CHANGES_MIN_WIDTH: f64 = 320.0;

/// Under these names macOS remembers the window's frame and the sidebar's width.
const WINDOW_AUTOSAVE: &str = "main";
const SPLIT_AUTOSAVE: &str = "main-columns";

thread_local! {
    static MAIN_WINDOW: OnceCell<MainWindow> = const { OnceCell::new() };
}

struct MainWindow {
    window: Retained<NSWindow>,
    glass: Retained<WindowGlass>,
    split: Retained<NSSplitViewController>,
    sidebar: Retained<NSSplitViewItem>,
    changes: Retained<NSSplitViewItem>,
    changes_view: Retained<NSView>,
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
            crate::notify::start();
            open_window(self);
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

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            refresh_window_glass();
            controller::window_came_forward();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            refresh_window_glass();
        }

        #[unsafe(method(windowDidBecomeMain:))]
        fn window_did_become_main(&self, _notification: &NSNotification) {
            refresh_window_glass();
        }

        #[unsafe(method(windowDidResignMain:))]
        fn window_did_resign_main(&self, _notification: &NSNotification) {
            refresh_window_glass();
        }
    }

    impl AppDelegate {
        /// Reduce Transparency, Increase Contrast and the like.
        #[unsafe(method(displayOptionsDidChange:))]
        fn display_options_did_change(&self, _notification: &NSNotification) {
            refresh_window_glass();
        }

        #[unsafe(method(newSession:))]
        fn new_session(&self, _sender: Option<&AnyObject>) {
            show_window();
            controller::perform(Action::NewSession { project: None, bot: None, in_folder: false });
        }

        #[unsafe(method(newSessionInFolder:))]
        fn new_session_in_folder(&self, _sender: Option<&AnyObject>) {
            show_window();
            controller::perform(Action::NewSession { project: None, bot: None, in_folder: true });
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

        #[unsafe(method(stopSession:))]
        fn stop_session(&self, _sender: Option<&AnyObject>) {
            if let Some(session) = controller::selected_session() {
                controller::perform(Action::Stop { session });
            }
        }

        #[unsafe(method(resumeQueue:))]
        fn resume_queue(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::ResumeQueue { session });
        }

        #[unsafe(method(undoStartingOver:))]
        fn undo_starting_over(&self, _sender: Option<&AnyObject>) {
            show_window();
            on_selected(|session| Action::BeginUndo { session });
        }

        #[unsafe(method(attachFiles:))]
        fn attach_files(&self, _sender: Option<&AnyObject>) {
            show_window();
            on_selected(|session| Action::ChooseFiles { session });
        }

        #[unsafe(method(commitChanges:))]
        fn commit_changes(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::Commit { session });
        }

        #[unsafe(method(pushBranch:))]
        fn push_branch(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::Push { session });
        }

        #[unsafe(method(createPullRequest:))]
        fn create_pull_request(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::CreatePull { session });
        }

        #[unsafe(method(fixChecks:))]
        fn fix_checks(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::FixChecks { session });
        }

        #[unsafe(method(resolveConflicts:))]
        fn resolve_conflicts(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::ResolveConflicts { session });
        }

        #[unsafe(method(openPullRequest:))]
        fn open_pull_request(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::OpenPull { session });
        }

        #[unsafe(method(watchPullRequest:))]
        fn watch_pull_request(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| {
                let on = !watch::is_watched(&session);
                Action::SetWatch { session, on }
            });
        }

        #[unsafe(method(pushAutomatically:))]
        fn push_automatically(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| {
                let on = !watch::pushes_itself(&session);
                Action::SetAutoPush { session, on }
            });
        }

        #[unsafe(method(deleteSession:))]
        fn delete_session(&self, _sender: Option<&AnyObject>) {
            if let Some(session) = controller::selected_session() {
                controller::perform(Action::DeleteSession { session });
            }
        }

        #[unsafe(method(archiveSession:))]
        fn archive_session(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| {
                let on = !attention::is_archived(&session);
                Action::SetArchived { session, on }
            });
        }

        #[unsafe(method(snoozeForHour:))]
        fn snooze_for_hour(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::Snooze { session, until: SnoozeUntil::Hour });
        }

        #[unsafe(method(snoozeUntilTomorrow:))]
        fn snooze_until_tomorrow(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::Snooze { session, until: SnoozeUntil::Tomorrow });
        }

        #[unsafe(method(snoozeUntilNextWeek:))]
        fn snooze_until_next_week(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::Snooze { session, until: SnoozeUntil::NextWeek });
        }

        #[unsafe(method(snoozeUntilChosen:))]
        fn snooze_until_chosen(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::Snooze { session, until: SnoozeUntil::Choose });
        }

        #[unsafe(method(endSnooze:))]
        fn end_snooze(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::EndSnooze { session });
        }

        #[unsafe(method(toggleSessionSidebar:))]
        fn toggle_session_sidebar(&self, _sender: Option<&AnyObject>) {
            toggle_sidebar();
        }

        #[unsafe(method(toggleChanges:))]
        fn toggle_changes(&self, _sender: Option<&AnyObject>) {
            show_window();
            toggle_changes();
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let action = item.action();
            let selected = controller::selected_session();
            if action == Some(sel!(newSession:)) || action == Some(sel!(newSessionInFolder:)) {
                controller::has_projects()
            } else if action == Some(sel!(nextWaiting:)) {
                controller::others_wait()
            } else if action == Some(sel!(stopSession:)) {
                selected.is_some_and(|session| controller::is_working(&session))
            } else if action == Some(sel!(resumeQueue:)) {
                selected.is_some_and(|session| controller::has_queue_on_hold(&session))
            } else if action == Some(sel!(undoStartingOver:)) {
                selected.as_deref().is_some_and(rewind::can_undo)
            } else if action == Some(sel!(archiveSession:)) {
                let archived = selected.as_deref().is_some_and(attention::is_archived);
                item.setTitle(&NSString::from_str(&if archived {
                    tr!("attention-unarchive")
                } else {
                    tr!("attention-archive")
                }));
                archived || selected.as_deref().is_some_and(attention::can_archive)
            } else if action == Some(sel!(watchPullRequest:)) {
                let watched = selected.as_deref().is_some_and(watch::is_watched);
                item.setState(state_of(watched));
                watched || selected.as_deref().is_some_and(watch::can_watch)
            } else if action == Some(sel!(pushAutomatically:)) {
                let pushes = selected.as_deref().is_some_and(watch::pushes_itself);
                item.setState(state_of(pushes));
                selected.as_deref().is_some_and(watch::is_watched)
            } else if snoozes(action) {
                selected.as_deref().is_some_and(attention::can_snooze)
            } else if action == Some(sel!(endSnooze:)) {
                selected.as_deref().is_some_and(attention::is_snoozed)
            } else if action == Some(sel!(deleteSession:)) || action == Some(sel!(attachFiles:)) {
                selected.is_some()
            } else if let Some(step) = action.and_then(step_of) {
                selected.is_some_and(|session| controller::can_take(&session, step))
            } else {
                true
            }
        }
    }
);

fn state_of(on: bool) -> NSControlStateValue {
    if on {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
}

fn snoozes(action: Option<Sel>) -> bool {
    [
        sel!(snoozeForHour:),
        sel!(snoozeUntilTomorrow:),
        sel!(snoozeUntilNextWeek:),
        sel!(snoozeUntilChosen:),
    ]
    .into_iter()
    .any(|selector| action == Some(selector))
}

/// What a menu item does about the branch.
fn step_of(action: Sel) -> Option<Step> {
    [
        (sel!(commitChanges:), Step::Commit),
        (sel!(pushBranch:), Step::Push),
        (sel!(createPullRequest:), Step::CreatePull),
        (sel!(fixChecks:), Step::FixChecks),
        (sel!(resolveConflicts:), Step::ResolveConflicts),
        (sel!(openPullRequest:), Step::OpenPull),
    ]
    .into_iter()
    .find_map(|(selector, step)| (selector == action).then_some(step))
}

fn on_selected(action: impl FnOnce(String) -> Action) {
    if let Some(session) = controller::selected_session() {
        controller::perform(action(session));
    }
}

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

fn open_window(delegate: &AppDelegate) {
    let mtm = delegate.mtm();
    let Some(columns) = controller::make_screens() else {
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
    window.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    window.setTitle(&NSString::from_str(APP_NAME));
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarAppearsTransparent(true);

    let split = NSSplitViewController::new(mtm);
    // SAFETY: NSView's initializer, on a class that adds no state.
    let split_view: Retained<SplitView> = unsafe { msg_send![SplitView::alloc(mtm), init] };
    split_view.setVertical(true);
    split.setSplitView(&split_view);
    let sidebar = split_item(&columns.sidebar, SIDEBAR_MIN_WIDTH, mtm);
    sidebar.setMaximumThickness(SIDEBAR_MAX_WIDTH);
    sidebar.setCanCollapse(true);
    let chat = split_item(&columns.chat, CHAT_MIN_WIDTH, mtm);
    // The chat takes up the change when the window is resized.
    chat.setHoldingPriority(sidebar.holdingPriority() - 1.0);
    split.addSplitViewItem(&sidebar);
    split.addSplitViewItem(&chat);
    let changes = split_item(&columns.changes, CHANGES_MIN_WIDTH, mtm);
    changes.setCanCollapse(true);
    changes.setHoldingPriority(sidebar.holdingPriority() - 0.5);
    split.addSplitViewItem(&changes);
    changes.setCollapsed(true);
    split
        .splitView()
        .setDividerStyle(objc2_app_kit::NSSplitViewDividerStyle::Thin);
    let root = NSViewController::new(mtm);
    root.setView(&NSView::new(mtm));
    root.addChildViewController(&split);
    let glass = WindowGlass::install(&window, &root.view(), mtm);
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
    // Opens closed: reading changes at every launch is for nothing if they are not looked at.
    changes.setCollapsed(true);
    let collapsed = sidebar.isCollapsed();
    MAIN_WINDOW.with(|main| {
        let _ = main.set(MainWindow {
            window,
            glass,
            split,
            sidebar,
            changes,
            changes_view: columns.changes,
        });
    });
    // SAFETY: The delegate lives as long as the app; displayOptionsDidChange: takes the
    // notification.
    unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserver_selector_name_object(
                delegate,
                sel!(displayOptionsDidChange:),
                Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                None,
            );
    }
    controller::set_sidebar_shown(!collapsed);
    show_window();
    if controller::selected_session().is_none() {
        // Otherwise the search field takes the focus.
        MAIN_WINDOW.with(|main| {
            if let Some(main) = main.get() {
                main.window.makeFirstResponder(None);
            }
        });
    }
}

fn split_item(view: &NSView, min_width: f64, mtm: MainThreadMarker) -> Retained<NSSplitViewItem> {
    let holder = NSViewController::new(mtm);
    holder.setView(view);
    let item = NSSplitViewItem::splitViewItemWithViewController(&holder);
    item.setMinimumThickness(min_width);
    item
}

/// Matches the glass to whether the window is active and to the accessibility settings.
fn refresh_window_glass() {
    MAIN_WINDOW.with(|main| {
        if let Some(main) = main.get() {
            main.glass.refresh(&main.window);
        }
    });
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

/// The user can see the window.
pub(crate) fn is_in_view() -> bool {
    MAIN_WINDOW.with(|main| {
        main.get().is_some_and(|main| {
            let window = &main.window;
            NSApplication::sharedApplication(window.mtm()).isActive()
                && window.isVisible()
                && !window.isMiniaturized()
        })
    })
}

/// Shows a session because its notification was clicked.
pub(crate) fn open_session(session: String) {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).activate();
    }
    show_window();
    controller::perform(Action::SelectSession { session });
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

pub(crate) fn toggle_changes() {
    let shown = MAIN_WINDOW.with(|main| Some(!main.get()?.changes.isCollapsed()));
    if shown == Some(true) {
        set_changes_shown(false);
    } else {
        show_changes();
    }
}

/// Opens the changes panel, or reads its changes again when it is open.
pub(crate) fn show_changes() {
    set_changes_shown(true);
}

fn set_changes_shown(shown: bool) {
    MAIN_WINDOW.with(|main| {
        let Some(main) = main.get() else {
            return;
        };
        if main.changes.isCollapsed() == shown {
            main.changes.setCollapsed(!shown);
            let split = main.split.splitView();
            let width = main.changes_view.frame().size.width;
            if shown && width <= CHANGES_MIN_WIDTH {
                split.setPosition_ofDividerAtIndex(split.frame().size.width - CHANGES_WIDTH, 1);
            }
        }
    });
    controller::set_changes_shown(shown);
}
