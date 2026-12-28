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
    NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuDelegate, NSMenuItem, NSSplitView,
    NSSplitViewController, NSSplitViewItem, NSView, NSViewController, NSWindow, NSWindowDelegate,
    NSWindowStyleMask, NSWindowTitleVisibility, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{
    NSBundle, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
    NSUserDefaults, ns_string,
};

use crate::cocoa::{confirm, fill, keep_when_closed, menu_item};
use crate::controller::{self, attention, delegation, limit, lost, operation, rewind, watch};
use crate::publish::Step;
use crate::swift_ui::Action;
use crate::swift_ui::contract::{SidePanel, SidebarPlace, SnoozeUntil};
use crate::window_glass::WindowGlass;

/// The app name as shown to the user (menus, window titles).
pub(crate) const APP_NAME: &str = "Redshift";

const WINDOW_SIZE: NSSize = NSSize::new(1180.0, 780.0);
const WINDOW_MIN_SIZE: NSSize = NSSize::new(760.0, 480.0);
/// The column of symbols at the sidebar's left; `Sizing.rail` in Swift.
const RAIL_WIDTH: f64 = 40.0;
const SIDEBAR_WIDTH: f64 = RAIL_WIDTH + 280.0;
const SIDEBAR_MIN_WIDTH: f64 = RAIL_WIDTH + 240.0;
const SIDEBAR_MAX_WIDTH: f64 = RAIL_WIDTH + 420.0;
const CHAT_MIN_WIDTH: f64 = 400.0;
const PANEL_WIDTH: f64 = 480.0;
const PANEL_MIN_WIDTH: f64 = 320.0;

const SETTINGS_SIZE: NSSize = NSSize::new(560.0, 560.0);
const SETTINGS_MIN_SIZE: NSSize = NSSize::new(420.0, 320.0);

/// Under these names macOS remembers the window's frame and the sidebar's width.
const WINDOW_AUTOSAVE: &str = "main";
const SPLIT_AUTOSAVE: &str = "main-columns-with-rail";
/// Where a width without the rail may be saved.
const SPLIT_AUTOSAVE_WITHOUT_RAIL: &str = "NSSplitView Subview Frames main-columns";

thread_local! {
    static MAIN_WINDOW: OnceCell<MainWindow> = const { OnceCell::new() };
    static SETTINGS: OnceCell<Retained<NSWindow>> = const { OnceCell::new() };
}

struct MainWindow {
    window: Retained<NSWindow>,
    glass: Retained<WindowGlass>,
    split: Retained<NSSplitViewController>,
    sidebar: Retained<NSSplitViewItem>,
    /// Shows one of `views`.
    panel: Retained<NSSplitViewItem>,
    views: Vec<(SidePanel, Retained<NSView>)>,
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
            crate::updates::start(self.mtm());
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

    unsafe impl NSMenuDelegate for AppDelegate {
        /// Lists the operations of the selected session's project.
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            menu.removeAllItems();
            let session = controller::selected_session();
            for operation in session.as_deref().map_or_default(operation::list) {
                let action = Some(sel!(runOperation:));
                let item = menu_item(self.mtm(), &operation.name, action, "");
                // SAFETY: The item keeps the string, which is taken for one when it is chosen.
                unsafe { item.setRepresentedObject(Some(&NSString::from_str(&operation.id))) };
                menu.addItem(&item);
            }
        }
    }

    impl AppDelegate {
        /// Reduce Transparency, Increase Contrast and the like.
        #[unsafe(method(displayOptionsDidChange:))]
        fn display_options_did_change(&self, _notification: &NSNotification) {
            refresh_window_glass();
        }

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            controller::perform(Action::OpenSettings { agent: None });
        }

        #[unsafe(method(openLicenses:))]
        fn open_licenses(&self, _sender: Option<&AnyObject>) {
            open_licenses();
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

        #[unsafe(method(newSchedule:))]
        fn new_schedule(&self, _sender: Option<&AnyObject>) {
            show_window();
            controller::perform(Action::EditSchedule { schedule: None });
        }

        #[unsafe(method(showSessions:))]
        fn show_sessions(&self, _sender: Option<&AnyObject>) {
            show_window();
            controller::perform(Action::ShowPlace { place: SidebarPlace::Sessions });
        }

        #[unsafe(method(showSchedules:))]
        fn show_schedules(&self, _sender: Option<&AnyObject>) {
            show_window();
            controller::perform(Action::ShowPlace { place: SidebarPlace::Schedules });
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

        #[unsafe(method(resumeAfterLimit:))]
        fn resume_after_limit(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| {
                if limit::is_booked(&session) == Some(true) {
                    Action::CancelResume { session }
                } else {
                    Action::ResumeAfterLimit { session }
                }
            });
        }

        #[unsafe(method(stopWorker:))]
        fn stop_worker(&self, _sender: Option<&AnyObject>) {
            if let Some(session) = controller::selected_session()
                && let Some(errand) = delegation::last_worker(&session)
            {
                controller::perform(Action::StopWorker { session, errand });
            }
        }

        #[unsafe(method(continueRequest:))]
        fn continue_request(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::ContinueRequest { session });
        }

        #[unsafe(method(renewConversation:))]
        fn renew_conversation(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::RenewConversation { session });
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

        #[unsafe(method(toggleOutput:))]
        fn toggle_output(&self, _sender: Option<&AnyObject>) {
            show_window();
            toggle_output();
        }

        #[unsafe(method(runFirstOperation:))]
        fn run_first_operation(&self, _sender: Option<&AnyObject>) {
            show_window();
            if let Some(session) = controller::selected_session()
                && let Some(first) = operation::list(&session).into_iter().next()
            {
                controller::perform(Action::RunOperation { session, operation: first.id });
            }
        }

        /// Of the menu that lists them.
        #[unsafe(method(runOperation:))]
        fn run_operation(&self, sender: Option<&AnyObject>) {
            show_window();
            let item = sender.and_then(|sender| sender.downcast_ref::<NSMenuItem>());
            let id = item
                .and_then(NSMenuItem::representedObject)
                .and_then(|id| id.downcast::<NSString>().ok());
            if let Some(operation) = id {
                on_selected(|session| Action::RunOperation {
                    session,
                    operation: operation.to_string(),
                });
            }
        }

        #[unsafe(method(stopOperations:))]
        fn stop_operations(&self, _sender: Option<&AnyObject>) {
            if let Some(session) = controller::selected_session() {
                for run in operation::active_runs(&session) {
                    controller::perform(Action::StopRun { session: session.clone(), run });
                }
            }
        }

        #[unsafe(method(editCommands:))]
        fn edit_commands(&self, _sender: Option<&AnyObject>) {
            show_window();
            let session = controller::selected_session();
            if let Some(project) = session.and_then(|session| operation::project_of(&session)) {
                controller::perform(Action::EditCommands { project });
            }
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let action = item.action();
            let selected = controller::selected_session();
            if action == Some(sel!(newSession:))
                || action == Some(sel!(newSessionInFolder:))
                || action == Some(sel!(newSchedule:))
            {
                controller::has_projects()
            } else if action == Some(sel!(showSessions:)) {
                check(item, !controller::shows_schedules())
            } else if action == Some(sel!(showSchedules:)) {
                check(item, controller::shows_schedules())
            } else if action == Some(sel!(nextWaiting:)) {
                controller::others_wait()
            } else if action == Some(sel!(stopSession:)) {
                selected.is_some_and(|session| controller::is_working(&session))
            } else if action == Some(sel!(resumeQueue:)) {
                selected.is_some_and(|session| controller::has_queue_on_hold(&session))
            } else if action == Some(sel!(resumeAfterLimit:)) {
                let booked = selected.as_deref().and_then(limit::is_booked);
                item.setTitle(&NSString::from_str(&if booked == Some(true) {
                    tr!("limit-menu-cancel")
                } else {
                    tr!("limit-menu")
                }));
                booked.is_some()
            } else if action == Some(sel!(stopWorker:)) {
                let worker = selected.as_deref().and_then(delegation::last_worker);
                worker.is_some()
            } else if action == Some(sel!(continueRequest:)) {
                selected.as_deref().is_some_and(delegation::asks_to_go_on)
            } else if action == Some(sel!(renewConversation:)) {
                selected.as_deref().is_some_and(lost::is_lost)
            } else if action == Some(sel!(undoStartingOver:)) {
                selected.as_deref().is_some_and(rewind::can_undo)
            } else if action == Some(sel!(runFirstOperation:)) {
                let first = selected.as_deref().map_or_default(operation::list);
                item.setTitle(&NSString::from_str(&match first.first() {
                    Some(first) => tr!("operation-run-named", name = first.name.clone()),
                    None => tr!("operation-run"),
                }));
                !first.is_empty() && selected.as_deref().is_some_and(operation::can_run)
            } else if action == Some(sel!(runOperation:)) {
                selected.as_deref().is_some_and(operation::can_run)
            } else if action == Some(sel!(stopOperations:)) {
                selected.is_some_and(|session| !operation::active_runs(&session).is_empty())
            } else if action == Some(sel!(editCommands:)) {
                selected.is_some()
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

fn check(item: &NSMenuItem, on: bool) -> bool {
    item.setState(state_of(on));
    true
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
    let holder = NSView::new(mtm);
    for (_, view) in &columns.beside {
        // `fill` goes by the autoresizing mask.
        view.setTranslatesAutoresizingMaskIntoConstraints(true);
        fill(&holder, view);
        view.setHidden(true);
    }
    let panel = split_item(&holder, PANEL_MIN_WIDTH, mtm);
    panel.setCanCollapse(true);
    panel.setHoldingPriority(sidebar.holdingPriority() - 0.5);
    split.addSplitViewItem(&panel);
    panel.setCollapsed(true);
    split
        .splitView()
        .setDividerStyle(objc2_app_kit::NSSplitViewDividerStyle::Thin);
    let root = NSViewController::new(mtm);
    root.setView(&NSView::new(mtm));
    root.addChildViewController(&split);
    let glass = WindowGlass::install(&window, &root.view(), mtm);
    fill(&root.view(), &split.view());
    window.setContentViewController(Some(&root));
    // Panels and parts that come later join the loop of Tab.
    window.setAutorecalculatesKeyViewLoop(true);
    window.setContentMinSize(WINDOW_MIN_SIZE);
    window.setContentSize(WINDOW_SIZE);
    window.center();
    split.splitView().setPosition_ofDividerAtIndex(
        width_without_rail().map_or(SIDEBAR_WIDTH, |width| width + RAIL_WIDTH),
        0,
    );
    split
        .splitView()
        .setAutosaveName(Some(&NSString::from_str(SPLIT_AUTOSAVE)));
    window.setFrameAutosaveName(&NSString::from_str(WINDOW_AUTOSAVE));
    // Opens closed: reading changes at every launch is for nothing if they are not looked at.
    panel.setCollapsed(true);
    let collapsed = sidebar.isCollapsed();
    MAIN_WINDOW.with(|main| {
        let _ = main.set(MainWindow {
            window,
            glass,
            split,
            sidebar,
            panel,
            views: columns.beside,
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
}

/// Opens the licenses that `scripts/bundle.sh` puts into the app.
fn open_licenses() {
    let (name, kind) = (ns_string!("ThirdPartyLicenses"), ns_string!("html"));
    match NSBundle::mainBundle().URLForResource_withExtension(Some(name), Some(kind)) {
        Some(url) => {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
        None => eprintln!("redshift: there are no licenses outside of the .app"),
    }
}

/// The width of the sidebar as saved without the rail.
fn width_without_rail() -> Option<f64> {
    let key = NSString::from_str(SPLIT_AUTOSAVE_WITHOUT_RAIL);
    let frames = NSUserDefaults::standardUserDefaults().stringArrayForKey(&key)?;
    let width = frames.firstObject()?.to_string();
    let width = width.split(", ").nth(2)?.parse().ok()?;
    (width >= SIDEBAR_MIN_WIDTH - RAIL_WIDTH).then_some(width)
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

/// Makes the settings window the first time.
pub(crate) fn show_settings() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let window = SETTINGS.with(|settings| {
        if settings.get().is_none()
            && let Some(window) = make_settings_window(mtm)
        {
            let _ = settings.set(window);
        }
        settings.get().cloned()
    });
    if let Some(window) = window {
        if crate::debug::reads_actions() {
            window.orderBack(None);
        } else {
            window.makeKeyAndOrderFront(None);
        }
    }
}

fn make_settings_window(mtm: MainThreadMarker) -> Option<Retained<NSWindow>> {
    let content = controller::make_settings()?;
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: NSWindow's designated initializer; the window is kept in `SETTINGS`.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::ZERO, SETTINGS_SIZE),
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    keep_when_closed(&window);
    window.setTitle(&NSString::from_str(&tr!("settings-title")));
    let root = NSView::new(mtm);
    content.setTranslatesAutoresizingMaskIntoConstraints(true);
    window.setAutorecalculatesKeyViewLoop(true);
    window.setContentView(Some(&root));
    fill(&root, &content);
    window.setContentMinSize(SETTINGS_MIN_SIZE);
    window.center();
    Some(window)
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
    controller::perform(if controller::schedule::is_notification(&session) {
        Action::ShowPlace {
            place: SidebarPlace::Schedules,
        }
    } else {
        Action::SelectSession { session }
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

pub(crate) fn toggle_changes() {
    toggle(SidePanel::Changes);
}

pub(crate) fn toggle_output() {
    toggle(SidePanel::Output);
}

/// Opens the changes panel, or reads its changes again when it is open.
pub(crate) fn show_changes() {
    show(Some(SidePanel::Changes));
}

pub(crate) fn show_errand() {
    show(Some(SidePanel::Errand));
}

pub(crate) fn close_errand() {
    if shown_panel() == Some(SidePanel::Errand) {
        show(None);
    }
}

pub(crate) fn show_output() {
    show(Some(SidePanel::Output));
}

fn shown_panel() -> Option<SidePanel> {
    MAIN_WINDOW.with(|main| {
        let main = main.get().filter(|main| !main.panel.isCollapsed())?;
        let shown = main.views.iter().find(|(_, view)| !view.isHidden())?;
        Some(shown.0.clone())
    })
}

fn toggle(panel: SidePanel) {
    show((shown_panel().as_ref() != Some(&panel)).then_some(panel));
}

/// Closes it without a `panel`.
fn show(panel: Option<SidePanel>) {
    MAIN_WINDOW.with(|main| {
        let Some(main) = main.get() else {
            return;
        };
        if let Some(panel) = &panel {
            for (other, view) in &main.views {
                view.setHidden(other != panel);
            }
        }
        let shown = panel.is_some();
        if main.panel.isCollapsed() == shown {
            main.panel.setCollapsed(!shown);
            let split = main.split.splitView();
            let width = main.views.first();
            let width = width.map_or(0.0, |(_, view)| view.frame().size.width);
            if shown && width <= PANEL_MIN_WIDTH {
                split.setPosition_ofDividerAtIndex(split.frame().size.width - PANEL_WIDTH, 1);
            }
        }
    });
    controller::set_panel(panel);
}
