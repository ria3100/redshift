// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Launch, quit, the window, and the commands of the menu bar.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer as _, NSApplication, NSApplicationDelegate,
    NSApplicationTerminateReply, NSBackingStoreType, NSColor, NSControlStateValue,
    NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuDelegate,
    NSMenuDidAddItemNotification, NSMenuDidChangeItemNotification, NSMenuItem, NSSplitView,
    NSSplitViewController, NSSplitViewItem, NSView, NSViewController, NSWindow, NSWindowDelegate,
    NSWindowStyleMask, NSWindowTitleVisibility, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{
    NSBundle, NSInteger, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint,
    NSRect, NSSize, NSString, NSUserDefaults, ns_string,
};
use redshift_i18n::tr;
use redshift_os::after;
use redshift_protocol::contract::{
    Action, ApprovalKey, Decision, Departure, LimitOffer, SidePanel, SidebarPlace, SnoozeUntil,
    Step,
};
use redshift_protocol::marks;
use redshift_protocol::message::{
    Choice, FromScreen, Menus, PROTOCOL, Part, Selected, Shown, Sight, ToScreen, Wish, Work,
};

use crate::cocoa::{choose, confirm, fill, keep_tab_order, keep_when_closed, menu_item};
use crate::swift_ui::Finding;
use crate::views::Views;
use crate::window_glass::WindowGlass;
use crate::{drafts, front, guard, link, views};
use redshift_screen::quitting::{
    Answer, Done, Greeting, Quitting, Reply, Use, choices, chosen, question,
};

/// Seconds that the host has to end its work. It may have to put files back that it was changing.
const END_PATIENCE: f64 = 60.0;
/// Seconds between looks whether the user still is in a dialog.
const USE_POLL: f64 = 1.0;
const END_POLL: f64 = 0.01;
/// That a shared host has to take what the user is writing, before they are asked whether to wait.
const PART_PATIENCE: f64 = 10.0;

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
/// Below the title bar, so that the message field has room in the lowest window.
const CHAT_MIN_HEIGHT: f64 = 300.0;
const TERMINAL_HEIGHT: f64 = 270.0;
const TERMINAL_MIN_HEIGHT: f64 = 120.0;
/// Between two panels; `Spacing.standard` in Swift.
const PANEL_GAP: f64 = 8.0;

const SETTINGS_SIZE: NSSize = NSSize::new(560.0, 560.0);
const SETTINGS_MIN_SIZE: NSSize = NSSize::new(420.0, 320.0);

/// Under these names macOS remembers the window's frame and the sizes of its parts.
const WINDOW_AUTOSAVE: &str = "main";
const SIDEBAR_AUTOSAVE: &str = "main-sidebar";
const COLUMNS_AUTOSAVE: &str = "main-chat-and-panel";
const TERMINAL_AUTOSAVE: &str = "main-terminal";
/// Where the width of the sidebar may be saved from when all columns were in one split view, and
/// how much of the sidebar that is without.
const EARLIER_SIDEBARS: [(&str, f64); 2] = [
    ("NSSplitView Subview Frames main-columns-with-rail", 0.0),
    ("NSSplitView Subview Frames main-columns", RAIL_WIDTH),
];

thread_local! {
    static MAIN_WINDOW: OnceCell<MainWindow> = const { OnceCell::new() };
    static SETTINGS: OnceCell<Retained<NSWindow>> = const { OnceCell::new() };
    static MENUS: RefCell<Menus> = RefCell::default();
    /// The approval that the items of the open menu answer.
    static MENU_TARGET: RefCell<Option<redshift_screen::guard::Target>> = const { RefCell::new(None) };
    /// Until the window is open.
    static DELEGATE: RefCell<Option<Retained<AppDelegate>>> = const { RefCell::new(None) };
    /// The settings window opens once there is something to show in it.
    static AWAITS_SETTINGS: Cell<bool> = const { Cell::new(false) };
    /// The user wants all work to end with the app, also if the host is shared.
    static ENDS_ALL: Cell<bool> = const { Cell::new(false) };
    /// macOS waits to hear whether the app quits.
    static IS_AWAITED: Cell<bool> = const { Cell::new(false) };
    static QUITTING: RefCell<Quitting> = RefCell::default();
}

struct MainWindow {
    window: Retained<NSWindow>,
    glass: Retained<WindowGlass>,
    sidebar: Retained<NSSplitViewItem>,
    /// The chat and `panel`.
    columns: Retained<NSSplitViewController>,
    /// Shows one of `views`.
    panel: Retained<NSSplitViewItem>,
    views: Vec<(SidePanel, Retained<NSView>)>,
    /// `columns` and `terminal`.
    rows: Retained<NSSplitViewController>,
    terminal: Retained<NSSplitViewItem>,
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
            crate::notify::start();
            watch_app_menu(self);
            front::watch_typing();
            keep_tab_order(self.mtm());
            DELEGATE.set(Some(self.retain()));
            link::connect();
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _notification: &NSNotification) {
            tell_sight();
            link::send(FromScreen::Activated);
            // The user may come from the settings of macOS.
            if SETTINGS.with(|settings| settings.get().is_some_and(|window| window.isVisible())) {
                settings_shown();
            }
        }

        #[unsafe(method(applicationDidResignActive:))]
        fn did_resign_active(&self, _notification: &NSNotification) {
            tell_sight();
        }

        /// Agents go on while the window is closed; the Dock icon opens it again.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            show_window();
            false
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            if crate::debug::is_far() && !is_quitting() {
                with_quitting(Quitting::leave);
                link::send(FromScreen::Bye);
            }
            let parts = !ENDS_ALL.take() && host_goes_on();
            let mut work = work();
            // A disk that is full is not to hold up macOS.
            if crate::cocoa::ends_login() && !work.goes_on() {
                work.is_unsaved = false;
            }
            let reply = with_quitting(|quitting| quitting.asked(parts, &work));
            let reply = if reply == Reply::Ask {
                self.ask_whether_to_quit(&work)
            } else {
                reply
            };
            reply_with(&reply)
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            refresh_window_glass();
            tell_sight();
            link::send(FromScreen::CameForward);
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn window_did_miniaturize(&self, _notification: &NSNotification) {
            tell_sight();
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn window_did_deminiaturize(&self, _notification: &NSNotification) {
            tell_sight();
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            // It can still be seen now.
            after(0.0, tell_sight);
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
            for operation in selected().map_or_default(|selected| selected.operations) {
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
            perform(Action::OpenSettings { agent: None });
        }

        #[unsafe(method(appMenuDidChange:))]
        fn app_menu_did_change(&self, _notification: &NSNotification) {
            crate::menu::app_menu_changed(self.mtm());
        }

        #[unsafe(method(quitAndStop:))]
        fn quit_and_stop(&self, _sender: Option<&AnyObject>) {
            ENDS_ALL.set(true);
            NSApplication::sharedApplication(self.mtm()).terminate(None);
            // It was not asked for if that quits already.
            ENDS_ALL.set(false);
        }

        #[unsafe(method(openLicenses:))]
        fn open_licenses(&self, _sender: Option<&AnyObject>) {
            open_licenses();
        }

        #[unsafe(method(newSession:))]
        fn new_session(&self, _sender: Option<&AnyObject>) {
            show_window();
            perform(Action::NewSession { project: None, bot: None, in_folder: false });
        }

        #[unsafe(method(newSessionInFolder:))]
        fn new_session_in_folder(&self, _sender: Option<&AnyObject>) {
            show_window();
            perform(Action::NewSession { project: None, bot: None, in_folder: true });
        }

        #[unsafe(method(newSchedule:))]
        fn new_schedule(&self, _sender: Option<&AnyObject>) {
            show_window();
            perform(Action::EditSchedule { schedule: None });
        }

        #[unsafe(method(showSessions:))]
        fn show_sessions(&self, _sender: Option<&AnyObject>) {
            show_window();
            perform(Action::ShowPlace { place: SidebarPlace::Sessions });
        }

        #[unsafe(method(showSchedules:))]
        fn show_schedules(&self, _sender: Option<&AnyObject>) {
            show_window();
            perform(Action::ShowPlace { place: SidebarPlace::Schedules });
        }

        #[unsafe(method(addProject:))]
        fn add_project(&self, _sender: Option<&AnyObject>) {
            show_window();
            perform(Action::AddProject);
        }

        #[unsafe(method(nextWaiting:))]
        fn next_waiting(&self, _sender: Option<&AnyObject>) {
            show_window();
            perform(Action::NextWaiting);
        }

        #[unsafe(method(findInChat:))]
        fn find_in_chat(&self, _sender: Option<&AnyObject>) {
            show_window();
            views::find(Finding::Begin);
        }

        #[unsafe(method(findNextInChat:))]
        fn find_next_in_chat(&self, _sender: Option<&AnyObject>) {
            show_window();
            views::find(Finding::Next);
        }

        #[unsafe(method(findPreviousInChat:))]
        fn find_previous_in_chat(&self, _sender: Option<&AnyObject>) {
            show_window();
            views::find(Finding::Previous);
        }

        #[unsafe(method(allowApproval:))]
        fn allow_approval(&self, _sender: Option<&AnyObject>) {
            decide(Decision::Allow);
        }

        #[unsafe(method(denyApproval:))]
        fn deny_approval(&self, _sender: Option<&AnyObject>) {
            decide(Decision::Deny);
        }

        #[unsafe(method(goToWaiting:))]
        fn go_to_waiting(&self, _sender: Option<&AnyObject>) {
            show_window();
            views::show_waiting();
        }

        #[unsafe(method(nextSession:))]
        fn next_session(&self, _sender: Option<&AnyObject>) {
            show_window();
            perform(Action::SelectBeside { forward: true });
        }

        #[unsafe(method(previousSession:))]
        fn previous_session(&self, _sender: Option<&AnyObject>) {
            show_window();
            perform(Action::SelectBeside { forward: false });
        }

        #[unsafe(method(stopSession:))]
        fn stop_session(&self, _sender: Option<&AnyObject>) {
            let forces = selected().is_some_and(|selected| selected.can_force_stop);
            on_selected(|session| {
                if forces {
                    Action::ForceStop { session }
                } else {
                    Action::Stop { session }
                }
            });
        }

        #[unsafe(method(resumeQueue:))]
        fn resume_queue(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::ResumeQueue { session });
        }

        #[unsafe(method(resumeAfterLimit:))]
        fn resume_after_limit(&self, _sender: Option<&AnyObject>) {
            let is_booked = selected().is_some_and(|selected| selected.is_booked);
            on_selected(|session| {
                if is_booked {
                    Action::CancelResume { session }
                } else {
                    Action::ResumeAfterLimit { session }
                }
            });
        }

        #[unsafe(method(tryAtLimit:))]
        fn try_at_limit(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::TryAtLimit { session });
        }

        #[unsafe(method(continueCutOff:))]
        fn continue_cut_off(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::ContinueCutOff { session });
        }

        #[unsafe(method(stopWorker:))]
        fn stop_worker(&self, _sender: Option<&AnyObject>) {
            if let Some(Selected {
                session,
                worker: Some(errand),
                ..
            }) = selected()
            {
                perform(Action::StopErrand { session, errand });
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
            on_selected(|session| Action::TakeStep { session, step: Step::Commit });
        }

        #[unsafe(method(pushBranch:))]
        fn push_branch(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::TakeStep { session, step: Step::Push });
        }

        #[unsafe(method(createPullRequest:))]
        fn create_pull_request(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::TakeStep { session, step: Step::CreatePull });
        }

        #[unsafe(method(fixChecks:))]
        fn fix_checks(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::TakeStep { session, step: Step::FixChecks });
        }

        #[unsafe(method(resolveConflicts:))]
        fn resolve_conflicts(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::TakeStep { session, step: Step::ResolveConflicts });
        }

        #[unsafe(method(openPullRequest:))]
        fn open_pull_request(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::OpenPull { session });
        }

        #[unsafe(method(watchPullRequest:))]
        fn watch_pull_request(&self, _sender: Option<&AnyObject>) {
            let on = selected().is_some_and(|selected| !selected.is_watched);
            on_selected(|session| Action::SetWatch { session, on });
        }

        #[unsafe(method(resumeWatch:))]
        fn resume_watch(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::ResumeWatch { session });
        }

        #[unsafe(method(retryWatch:))]
        fn retry_watch(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::RetryWatch { session });
        }

        #[unsafe(method(pushAutomatically:))]
        fn push_automatically(&self, _sender: Option<&AnyObject>) {
            let on = selected().is_some_and(|selected| !selected.pushes_itself);
            on_selected(|session| Action::SetAutoPush { session, on });
        }

        #[unsafe(method(deleteSession:))]
        fn delete_session(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::DeleteSession { session });
        }

        #[unsafe(method(renameSession:))]
        fn rename_session(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::AskToRename { session });
        }

        #[unsafe(method(copyFolder:))]
        fn copy_folder(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::CopyFolder { session });
        }

        #[unsafe(method(revealSession:))]
        fn reveal_session(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::RevealSession { session });
        }

        #[unsafe(method(markUnread:))]
        fn mark_unread(&self, _sender: Option<&AnyObject>) {
            on_selected(|session| Action::MarkUnread { session });
        }

        #[unsafe(method(archiveSession:))]
        fn archive_session(&self, _sender: Option<&AnyObject>) {
            let on = selected().is_some_and(|selected| !selected.is_archived);
            on_selected(|session| Action::SetArchived { session, on });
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
            toggle(SidePanel::Changes);
        }

        #[unsafe(method(toggleTerminal:))]
        fn toggle_terminal(&self, _sender: Option<&AnyObject>) {
            show_window();
            set_terminal_shown(!is_terminal_shown());
        }

        #[unsafe(method(runFirstOperation:))]
        fn run_first_operation(&self, _sender: Option<&AnyObject>) {
            show_window();
            let first = selected().and_then(|selected| selected.operations.into_iter().next());
            if let Some(first) = first {
                on_selected(|session| Action::RunOperation { session, operation: first.id });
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

        #[unsafe(method(newTerminal:))]
        fn new_terminal(&self, _sender: Option<&AnyObject>) {
            show_window();
            on_selected(|session| Action::NewShell { session });
        }

        #[unsafe(method(stopOperations:))]
        fn stop_operations(&self, _sender: Option<&AnyObject>) {
            if let Some(selected) = selected() {
                for run in selected.runs {
                    perform(Action::StopRun { session: selected.session.clone(), run });
                }
            }
        }

        #[unsafe(method(editCommands:))]
        fn edit_commands(&self, _sender: Option<&AnyObject>) {
            show_window();
            if let Some(Selected { project, .. }) = selected() {
                perform(Action::EditCommands { project });
            }
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            MENUS.with_borrow(|menus| validate(item, menus))
        }
    }
);

fn stop_title(selected: &Selected) -> String {
    if selected.can_force_stop {
        tr!("chat-force-stop")
    } else {
        tr!("menu-stop")
    }
}

fn queue_title(selected: &Selected) -> String {
    if selected.queue_awaits_reset {
        tr!("menu-resume-queue-later")
    } else {
        tr!("menu-resume-queue")
    }
}

fn limit_title(selected: &Selected) -> String {
    match selected.limit_offer {
        _ if selected.is_booked => tr!("limit-cancel"),
        Some(LimitOffer::Now) => tr!("limit-resume"),
        Some(LimitOffer::Again) => tr!("limit-try"),
        Some(LimitOffer::AfterReset) | None => tr!("limit-book"),
    }
}

/// Whether the item can be chosen; also gives it the title and the mark that it has now.
fn validate(item: &NSMenuItem, menus: &Menus) -> bool {
    let action = item.action();
    if !link::is_open() {
        return action == Some(sel!(openLicenses:));
    }
    if action == Some(sel!(newSession:))
        || action == Some(sel!(newSessionInFolder:))
        || action == Some(sel!(newSchedule:))
    {
        return menus.has_projects;
    } else if action == Some(sel!(showSessions:)) {
        return check(item, !menus.shows_schedules);
    } else if action == Some(sel!(showSchedules:)) {
        return check(item, menus.shows_schedules);
    } else if action == Some(sel!(nextWaiting:)) {
        return menus.others_wait;
    } else if let Some(is_on) = action.and_then(validate_waiting) {
        return is_on;
    } else if action == Some(sel!(nextSession:)) || action == Some(sel!(previousSession:)) {
        return menus.has_beside;
    }
    // Without a session, its items are as for one that nothing can be done with.
    let none = Selected::default();
    let selected = menus.selected.as_ref().unwrap_or(&none);
    if action == Some(sel!(stopSession:)) {
        item.setTitle(&NSString::from_str(&stop_title(selected)));
        selected.is_working && (!selected.is_stopping || selected.can_force_stop)
    } else if action.is_some_and(finds) {
        selected.can_find
    } else if action == Some(sel!(resumeQueue:)) {
        item.setTitle(&NSString::from_str(&queue_title(selected)));
        selected.has_queue_on_hold
    } else if action == Some(sel!(resumeAfterLimit:)) {
        item.setTitle(&NSString::from_str(&limit_title(selected)));
        selected.is_booked || selected.limit_offer.is_some()
    } else if action == Some(sel!(tryAtLimit:)) {
        selected.can_try
    } else if action == Some(sel!(continueCutOff:)) {
        selected.can_continue
    } else if action == Some(sel!(stopWorker:)) {
        selected.worker.is_some()
    } else if action == Some(sel!(continueRequest:)) {
        selected.asks_to_go_on
    } else if action == Some(sel!(renewConversation:)) {
        selected.is_lost
    } else if action == Some(sel!(undoStartingOver:)) {
        selected.can_undo
    } else if action == Some(sel!(runFirstOperation:)) {
        let first = selected.operations.first();
        item.setTitle(&NSString::from_str(&match first {
            Some(first) => tr!("operation-run-named", name = first.name.clone()),
            None => tr!("operation-run"),
        }));
        first.is_some() && selected.can_run
    } else if action == Some(sel!(runOperation:)) || action == Some(sel!(newTerminal:)) {
        selected.can_run
    } else if action == Some(sel!(stopOperations:)) {
        !selected.runs.is_empty()
    } else if action == Some(sel!(markUnread:)) {
        selected.can_mark_unread
    } else if action == Some(sel!(archiveSession:)) {
        item.setTitle(&NSString::from_str(&archive_title(selected)));
        selected.is_archived || selected.can_archive
    } else if action == Some(sel!(renameSession:)) {
        selected.can_rename
    } else if action == Some(sel!(copyFolder:)) {
        selected.has_folder
    } else if action == Some(sel!(revealSession:)) {
        selected.can_reveal
    } else if action == Some(sel!(openPullRequest:)) {
        selected.has_pull
    } else if action == Some(sel!(watchPullRequest:)) {
        item.setState(state_of(selected.is_watched));
        selected.is_watched || selected.can_watch
    } else if action == Some(sel!(resumeWatch:)) {
        selected.can_resume_watch
    } else if action == Some(sel!(retryWatch:)) {
        selected.can_retry_watch
    } else if action == Some(sel!(pushAutomatically:)) {
        item.setState(state_of(selected.pushes_itself));
        selected.is_watched
    } else if snoozes(action) {
        selected.can_snooze
    } else if action == Some(sel!(endSnooze:)) {
        selected.is_snoozed
    } else if action == Some(sel!(deleteSession:)) {
        selected.can_delete
    } else if action == Some(sel!(attachFiles:)) || action == Some(sel!(editCommands:)) {
        menus.selected.is_some()
    } else if let Some(step) = action.and_then(step_of) {
        selected.steps.contains(&step)
    } else {
        true
    }
}

fn archive_title(selected: &Selected) -> String {
    if selected.is_archived {
        tr!("attention-unarchive")
    } else if selected.archive_stops {
        tr!("attention-archive-stops")
    } else {
        tr!("attention-archive")
    }
}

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
    ]
    .into_iter()
    .find_map(|(selector, step)| (selector == action).then_some(step))
}

fn check(item: &NSMenuItem, on: bool) -> bool {
    item.setState(state_of(on));
    true
}

fn finds(action: Sel) -> bool {
    action == sel!(findInChat:)
        || action == sel!(findNextInChat:)
        || action == sel!(findPreviousInChat:)
}

/// Whether an item about what waits for the user can be used. Keeps the approval that it answers.
fn validate_waiting(action: Sel) -> Option<bool> {
    if action == sel!(allowApproval:) || action == sel!(denyApproval:) {
        let target = guard::target();
        let is_there = target.is_some();
        MENU_TARGET.set(target);
        Some(is_there)
    } else {
        (action == sel!(goToWaiting:)).then(guard::has_waiting)
    }
}

/// Answers the approval that was the oldest when the menu opened.
fn decide(decision: Decision) {
    if let Some(target) = MENU_TARGET.take() {
        perform(target.decide(decision));
    }
}

fn on_selected(action: impl FnOnce(String) -> Action) {
    if let Some(selected) = selected() {
        perform(action(selected.session));
    }
}

/// Without one, the window has no place for a line about the host.
pub(crate) fn has_session() -> bool {
    MENUS.with_borrow(|menus| menus.selected.is_some())
}

/// The session that is selected in the window, with what its menus can do.
fn selected() -> Option<Selected> {
    MENUS.with_borrow(|menus| menus.selected.clone())
}

/// Runs an action from the window, its menus or the settings.
pub(crate) fn perform(action: Action) {
    match action {
        Action::RestartHost => {
            if link::is_silent() {
                front::ask_about_silence();
            }
        }
        Action::OpenNotificationSettings => crate::notify::open_settings(),
        Action::CancelDeparture => stay(),
        Action::DepartNow => {
            let (loses, updates) = with_quitting(|quitting| {
                let loses = quitting.would_lose(host_goes_on(), &work());
                (loses, quitting.is_to_update())
            });
            if !loses || agrees_to_lose(updates) {
                depart_now();
            }
        }
        Action::SeeApproval {
            session,
            errand,
            approval,
            in_view,
        } => guard::see(&session, ApprovalKey { errand, approval }, in_view),
        Action::Compose { session, place, on } => guard::compose(&session, place, on),
        action => link::act(action),
    }
}

/// Whether the host is shared, so that it stays when the app quits.
fn host_goes_on() -> bool {
    marks::is_shared() && !marks::is_updated()
}

/// Asks the user whether something that would stop the work waits for it.
pub(crate) fn ask_about_work(
    mtm: MainThreadMarker,
    title: &str,
    message: &str,
    when_done: String,
    now: String,
) -> Answer {
    chosen(choose(mtm, title, message, "", &choices(when_done, now)))
}

/// Asks the user whether to quit, or to update, although some changes cannot be saved.
fn agrees_to_lose(updates: bool) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    if updates {
        return crate::updates::agrees_to_lose(mtm, &work());
    }
    let title = tr!("dialog-quit-unsaved-title");
    let message = tr!("dialog-quit-unsaved-message");
    confirm(mtm, &title, &message, &tr!("dialog-quit-button"))
}

/// What would be cut off if the app quit now.
pub(crate) fn work() -> Work {
    if link::is_host_running() {
        MENUS.with_borrow(|menus| menus.work.clone())
    } else {
        Work::default()
    }
}

/// Never holds it while something else runs.
fn with_quitting<R>(f: impl FnOnce(&mut Quitting) -> R) -> R {
    QUITTING.with_borrow_mut(f)
}

/// Does what follows from being asked to quit, and answers macOS.
fn reply_with(reply: &Reply) -> NSApplicationTerminateReply {
    match reply {
        Reply::Quit => NSApplicationTerminateReply::TerminateNow,
        Reply::Wait => NSApplicationTerminateReply::TerminateLater,
        Reply::Part => {
            crate::updates::forget();
            IS_AWAITED.set(true);
            // Else with the next connection.
            if link::is_welcome() {
                part();
            }
            NSApplicationTerminateReply::TerminateLater
        }
        Reply::End if !link::is_host_running() => NSApplicationTerminateReply::TerminateNow,
        Reply::End => {
            // Without a connection it goes with the next one.
            link::send(FromScreen::Bye);
            end_host_in_time();
            IS_AWAITED.set(true);
            NSApplicationTerminateReply::TerminateLater
        }
        Reply::Depart(wish) => {
            link::send(FromScreen::GoOn);
            crate::updates::forget();
            depart(wish.clone());
            NSApplicationTerminateReply::TerminateCancel
        }
        Reply::Ask | Reply::Stay => {
            link::send(FromScreen::GoOn);
            NSApplicationTerminateReply::TerminateCancel
        }
    }
}

/// The next time that the app is to quit, it is for the update: the user is not asked about the work,
/// and the host ends too.
pub(crate) fn agree_to_update() {
    with_quitting(|quitting| quitting.set_agreed(Some(Departure::Update)));
    // It may not come to that.
    after(END_PATIENCE, || {
        with_quitting(|quitting| quitting.set_agreed(None));
    });
}

/// The app is to do that once the work is done.
pub(crate) fn depart(wish: Wish) {
    with_quitting(|quitting| quitting.wish_for(wish.clone()));
    link::send(FromScreen::Depart(Some(wish)));
}

/// The user agreed not to wait for the work.
pub(crate) fn depart_now() {
    if let Some(purpose) = with_quitting(Quitting::go) {
        go(&purpose);
    }
}

/// The app does not quit once the work is done.
pub(crate) fn stay() {
    with_quitting(Quitting::forget_wish);
    crate::updates::forget();
    link::send(FromScreen::Depart(None));
}

/// The host says that nothing goes on any more.
fn work_is_done() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let is_busy = front::is_busy(mtm);
    match with_quitting(|quitting| quitting.work_is_done(is_busy)) {
        Done::Nothing => {}
        Done::InUse { is_new } => {
            link::send(FromScreen::InUse);
            if is_new {
                look_at_use();
            }
        }
        Done::Go(purpose) => go(&purpose),
    }
}

/// Has the host wait anew once the user closed what kept the app from quitting.
fn look_at_use() {
    after(USE_POLL, || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let is_busy = front::is_busy(mtm);
        match with_quitting(|quitting| quitting.look_at_use(is_busy)) {
            Use::Goes => look_at_use(),
            Use::Ended(wish) => link::send(FromScreen::Depart(Some(wish))),
            Use::Moot => {}
        }
    });
}

/// Goes on with what waited for the work. The user agreed to it.
fn go(purpose: &Departure) {
    match purpose {
        Departure::Quit => after(0.0, || {
            if let Some(mtm) = MainThreadMarker::new() {
                NSApplication::sharedApplication(mtm).terminate(None);
            }
        }),
        Departure::Update => {
            agree_to_update();
            crate::updates::go_on();
        }
    }
}

/// No dialog of the host may open.
pub(crate) fn is_quitting() -> bool {
    with_quitting(|quitting| quitting.has_begun())
}

/// The user quits, and the host is to end.
pub(crate) fn is_ending() -> bool {
    with_quitting(|quitting| quitting.is_ending())
}

/// The app quits, whatever becomes of the host.
pub(crate) fn is_leaving() -> bool {
    with_quitting(|quitting| quitting.is_leaving())
}

fn end_host_in_time() {
    after(END_PATIENCE, || {
        eprintln!("redshift: the host does not end");
        link::kill_host();
        quit_once_gone();
    });
}

/// The user stopped the host from elsewhere. Without the app nobody starts another.
pub(crate) fn stop_with_host() {
    link::send(FromScreen::Bye);
    if with_quitting(Quitting::host_stopped) {
        end_host_in_time();
        quit_once_gone();
    }
}

/// Quits after the host, so that nothing of Redshift runs once the app is gone.
pub(crate) fn quit_once_gone() {
    if link::is_host_running() {
        after(END_POLL, quit_once_gone);
    } else {
        quit_without_host();
    }
}

/// Quits an app that has no part in what the host does.
pub(crate) fn quit_without_host() {
    with_quitting(Quitting::leave);
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        if IS_AWAITED.take() {
            app.replyToApplicationShouldTerminate(true);
        } else {
            app.terminate(None);
        }
    }
}

fn is_parting() -> bool {
    with_quitting(|quitting| quitting.is_parting())
}

/// Tells the host, after what the user did before. It answers `Parted`.
fn part() {
    link::send(FromScreen::Leave);
    after(PART_PATIENCE, || {
        if is_parting() && link::is_welcome() {
            ask_to_wait();
        }
    });
}

/// The host does not answer. It may still have all of it.
fn ask_to_wait() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let choices = [
        Choice::Cancel(tr!("dialog-part-wait")),
        Choice::Destructive(tr!("dialog-quit-button")),
    ];
    let answer = choose(
        mtm,
        &tr!("dialog-part-title"),
        &tr!("dialog-part-message"),
        "",
        &choices,
    );
    if !is_parting() {
        return;
    }
    if answer == 1 {
        quit_without_host();
    } else {
        after(PART_PATIENCE, || {
            if is_parting() && link::is_welcome() {
                ask_to_wait();
            }
        });
    }
}

/// Tells a host how the window is. One that is new does not know.
fn welcomed() {
    link::welcomed();
    front::watch_for_older();
    match with_quitting(|quitting| quitting.welcomed()) {
        Greeting::End => return link::send(FromScreen::Bye),
        Greeting::Part => return part(),
        Greeting::Go(None) => {}
        Greeting::Go(wish) => link::send(FromScreen::Depart(wish)),
    }
    tell_sight();
    if let Some(shown) = is_sidebar_shown() {
        link::send(FromScreen::SidebarShown(shown));
        link::send(FromScreen::PanelShown(shown_panel()));
    }
    if SETTINGS.with(|settings| settings.get().is_some()) {
        settings_shown();
    }
}

/// Does what the host has for the window, the only screen.
pub(crate) fn carry_out(what: ToScreen<Shown>) {
    match what {
        ToScreen::Welcome { protocol, .. } if protocol == PROTOCOL => welcomed(),
        ToScreen::Welcome {
            version, working, ..
        } => {
            eprintln!("redshift: the host is of another version: {version}");
            link::refuse(working);
        }
        ToScreen::Show { number, snapshots } => {
            let mut is_read = true;
            let mut chat = None;
            for snapshot in snapshots {
                let part = snapshot.part;
                if part == Part::Chat {
                    chat = Some(snapshot.body.clone());
                }
                is_read &= views::show(snapshot);
                open_what_came(part);
            }
            // The snapshots may have ended what kept a draft from showing. That comes first, as it may
            // have the answer to a question that the chat is without now.
            drafts::show();
            if let Some(chat) = chat {
                guard::show(chat.get());
            }
            link::send(if is_read {
                FromScreen::Ack(number)
            } else {
                FromScreen::Lost
            });
        }
        ToScreen::Taken { app } => {
            if !crate::debug::reads_actions() {
                front::bring_forward(app);
            }
            quit_without_host();
        }
        ToScreen::ComeForward => show_window(),
        ToScreen::Draft {
            session,
            writing,
            revision,
            heard,
            goes_on,
        } => {
            let came = redshift_screen::drafts::Came {
                writing,
                revision,
                goes_on,
            };
            drafts::came(&session, came, heard.as_deref());
        }
        ToScreen::Ask { id, question } => front::ask(id, question),
        ToScreen::OpenUrl(url) => front::open_url(&url),
        ToScreen::OpenLoginItems => redshift_os::login_item::open_login_items(),
        ToScreen::Reveal(path) => front::reveal(&path),
        ToScreen::Copy(text) => front::copy(&text),
        ToScreen::ToggleSidebar => toggle_sidebar(),
        ToScreen::ShowSidebar => {
            if is_sidebar_shown() == Some(false) {
                toggle_sidebar();
            }
        }
        ToScreen::TogglePanel(panel) => toggle(panel),
        ToScreen::ShowPanel(panel) => show(Some(panel)),
        ToScreen::ClosePanel(panel) => {
            if shown_panel() == Some(panel) {
                show(None);
            }
        }
        ToScreen::ToggleTerminal => set_terminal_shown(!is_terminal_shown()),
        ToScreen::ShowTerminal { shell } => {
            set_terminal_shown(true);
            if let Some(shell) = shell {
                crate::shells::give_keyboard(shell);
            }
        }
        ToScreen::ShowSettings => show_settings(),
        ToScreen::Notify(notification) => crate::notify::post(notification),
        ToScreen::Withdraw(old) => crate::notify::withdraw(&old),
        ToScreen::Standing(ids) => crate::notify::withdraw_others(&ids),
        ToScreen::CallUser => front::call_user(),
        ToScreen::Menus(menus) => {
            if let Some(mtm) = MainThreadMarker::new() {
                crate::menu::set_shared(mtm, menus.is_shared);
            }
            MENUS.set(*menus);
        }
        ToScreen::Done => work_is_done(),
        ToScreen::Stopped => stop_with_host(),
        ToScreen::Parted => quit_without_host(),
        ToScreen::Shell { shell, what } => crate::shells::hear(&shell, what),
        ToScreen::Lost => crate::shells::watch_again(),
        // The link takes in the first four, and only a command gets a report. After the last the
        // connection ends, and the host soon after.
        ToScreen::Greet { .. }
        | ToScreen::Ticket(_)
        | ToScreen::Pong
        | ToScreen::Kept(_)
        | ToScreen::Report(_)
        | ToScreen::Ended => {}
    }
}

/// macOS adds an item to it when the app comes to the front.
fn watch_app_menu(delegate: &AppDelegate) {
    let Some(menu) = crate::menu::app_menu(delegate.mtm()) else {
        return;
    };
    // SAFETY: The delegate lives as long as the app; appMenuDidChange: takes the notification.
    unsafe {
        for name in [
            NSMenuDidAddItemNotification,
            NSMenuDidChangeItemNotification,
        ] {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                delegate,
                sel!(appMenuDidChange:),
                Some(name),
                Some(&menu),
            );
        }
    }
}

/// Opens a window once there is something to show in all of it.
fn open_what_came(part: Part) {
    if part == Part::Settings {
        if AWAITS_SETTINGS.get() {
            show_settings();
        }
    } else if DELEGATE.with_borrow(Option::is_some)
        && let Some(views) = views::make(perform)
        && let Some(delegate) = DELEGATE.take()
    {
        open_window(&delegate, views);
        guard::look();
        if !crate::debug::reads_actions() {
            NSApplication::sharedApplication(delegate.mtm()).activate();
        }
        crate::swift_ui::show_debug_gallery();
        crate::debug::start();
        crate::updates::start(delegate.mtm());
    }
}

define_class!(
    /// The parts of the window are set apart by the glass alone: no line between them.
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

define_class!(
    /// Has the whole gap between two panels move them, not only its edge. The gap belongs to the
    /// panel before the divider.
    #[unsafe(super(NSSplitViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftPanelsController"]
    struct PanelsController;

    impl PanelsController {
        #[unsafe(method(splitView:effectiveRect:forDrawnRect:ofDividerAtIndex:))]
        fn effective_rect(
            &self,
            split: &NSSplitView,
            proposed: NSRect,
            drawn: NSRect,
            index: NSInteger,
        ) -> NSRect {
            // SAFETY: The superclass has this method, with these types.
            let rect: NSRect = unsafe {
                msg_send![
                    super(self),
                    splitView: split,
                    effectiveRect: proposed,
                    forDrawnRect: drawn,
                    ofDividerAtIndex: index,
                ]
            };
            if self.splitViewItems().iter().any(|item| item.isCollapsed()) {
                rect
            } else {
                with_gap(rect, drawn, split.isVertical())
            }
        }
    }
);

/// `rect` from where the gap before the divider at `drawn` begins.
fn with_gap(mut rect: NSRect, drawn: NSRect, is_vertical: bool) -> NSRect {
    let (at, length, divider) = if is_vertical {
        (&mut rect.origin.x, &mut rect.size.width, drawn.origin.x)
    } else {
        (&mut rect.origin.y, &mut rect.size.height, drawn.origin.y)
    };
    let more = (*at - (divider - PANEL_GAP)).max(0.0);
    *at -= more;
    *length += more;
    rect
}

impl AppDelegate {
    /// Nothing else is asked until the user has answered. That is told once it is clear what follows.
    fn ask_whether_to_quit(&self, work: &Work) -> Reply {
        link::send(FromScreen::Hold);
        let message = question(work, &Departure::Quit);
        let answer = if !work.has_running() {
            if agrees_to_lose(false) {
                Answer::Now
            } else {
                Answer::Cancel
            }
        } else if !work.goes_on() || crate::cocoa::ends_login() {
            // Programs in shells are not waited for, and it would hold up macOS to wait for the work.
            let (title, button) = if work.goes_on() {
                (tr!("dialog-quit-title-now"), tr!("dialog-quit-now"))
            } else {
                (tr!("dialog-quit-shells-title"), tr!("dialog-quit-button"))
            };
            if confirm(self.mtm(), &title, &message, &button) {
                Answer::Now
            } else {
                Answer::Cancel
            }
        } else {
            ask_about_work(
                self.mtm(),
                &tr!("dialog-quit-title"),
                &message,
                tr!("dialog-quit-when-done"),
                tr!("dialog-quit-now"),
            )
        };
        with_quitting(|quitting| quitting.answered(answer))
    }

    pub(crate) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

fn open_window(delegate: &AppDelegate, views: Views) {
    let mtm = delegate.mtm();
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

    let columns = panels_controller(Divider::Vertical, mtm);
    let chat = split_item(&view_controller(&views.chat, mtm), CHAT_MIN_WIDTH);
    columns.addSplitViewItem(&chat);
    let holder = NSView::new(mtm);
    for (_, view) in &views.beside {
        // `fill` goes by the autoresizing mask.
        view.setTranslatesAutoresizingMaskIntoConstraints(true);
        fill(&holder, view);
        view.setHidden(true);
    }
    let panel = split_item(&view_controller(&holder, mtm), PANEL_MIN_WIDTH);
    panel.setCanCollapse(true);
    // The chat takes up the change when the window is resized.
    panel.setHoldingPriority(chat.holdingPriority() + 1.0);
    columns.addSplitViewItem(&panel);

    let rows = panels_controller(Divider::Horizontal, mtm);
    let upper = split_item(&columns, CHAT_MIN_HEIGHT);
    rows.addSplitViewItem(&upper);
    let terminal = split_item(&view_controller(&views.terminal, mtm), TERMINAL_MIN_HEIGHT);
    terminal.setCanCollapse(true);
    terminal.setHoldingPriority(upper.holdingPriority() + 1.0);
    rows.addSplitViewItem(&terminal);

    let split = split_controller(Divider::Vertical, mtm);
    let sidebar = split_item(&view_controller(&views.sidebar, mtm), SIDEBAR_MIN_WIDTH);
    sidebar.setMaximumThickness(SIDEBAR_MAX_WIDTH);
    sidebar.setCanCollapse(true);
    let rest = split_item(&rows, CHAT_MIN_WIDTH);
    sidebar.setHoldingPriority(rest.holdingPriority() + 1.0);
    split.addSplitViewItem(&sidebar);
    split.addSplitViewItem(&rest);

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
    split
        .splitView()
        .setPosition_ofDividerAtIndex(earlier_sidebar_width().unwrap_or(SIDEBAR_WIDTH), 0);
    for (split, name) in [
        (&split, SIDEBAR_AUTOSAVE),
        (&columns, COLUMNS_AUTOSAVE),
        (&rows, TERMINAL_AUTOSAVE),
    ] {
        let name = NSString::from_str(name);
        split.splitView().setAutosaveName(Some(&name));
    }
    window.setFrameAutosaveName(&NSString::from_str(WINDOW_AUTOSAVE));
    // Opens closed: reading changes at every launch is for nothing if they are not looked at.
    panel.setCollapsed(true);
    terminal.setCollapsed(true);
    MAIN_WINDOW.with(|main| {
        let _ = main.set(MainWindow {
            window,
            glass,
            sidebar,
            columns,
            panel,
            views: views.beside,
            rows,
            terminal,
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
    if let Some(shown) = is_sidebar_shown() {
        link::send(FromScreen::SidebarShown(shown));
    }
    show_window();
    tell_sight();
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

/// The width of the sidebar as saved when all columns were in one split view.
fn earlier_sidebar_width() -> Option<f64> {
    let defaults = NSUserDefaults::standardUserDefaults();
    EARLIER_SIDEBARS.iter().find_map(|(key, missing)| {
        let frames = defaults.stringArrayForKey(&NSString::from_str(key))?;
        let frame = frames.firstObject()?.to_string();
        let width: f64 = frame.split(", ").nth(2)?.parse().ok()?;
        (width + missing >= SIDEBAR_MIN_WIDTH).then_some(width + missing)
    })
}

/// How the parts of a split view are set apart.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Divider {
    Vertical,
    Horizontal,
}

/// For panels with a gap between them.
fn panels_controller(divider: Divider, mtm: MainThreadMarker) -> Retained<NSSplitViewController> {
    // SAFETY: NSViewController's initializer, on a class that adds no state.
    let split: Retained<PanelsController> =
        unsafe { msg_send![PanelsController::alloc(mtm), init] };
    set_apart(split.into_super(), divider, mtm)
}

fn split_controller(divider: Divider, mtm: MainThreadMarker) -> Retained<NSSplitViewController> {
    set_apart(NSSplitViewController::new(mtm), divider, mtm)
}

fn set_apart(
    split: Retained<NSSplitViewController>,
    divider: Divider,
    mtm: MainThreadMarker,
) -> Retained<NSSplitViewController> {
    // SAFETY: NSView's initializer, on a class that adds no state.
    let view: Retained<SplitView> = unsafe { msg_send![SplitView::alloc(mtm), init] };
    view.setVertical(divider == Divider::Vertical);
    split.setSplitView(&view);
    view.setDividerStyle(objc2_app_kit::NSSplitViewDividerStyle::Thin);
    split
}

fn view_controller(view: &NSView, mtm: MainThreadMarker) -> Retained<NSViewController> {
    let controller = NSViewController::new(mtm);
    controller.setView(view);
    controller
}

fn split_item(content: &NSViewController, least: f64) -> Retained<NSSplitViewItem> {
    let item = NSSplitViewItem::splitViewItemWithViewController(content);
    item.setMinimumThickness(least);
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

pub(crate) fn main_window() -> Option<Retained<NSWindow>> {
    MAIN_WINDOW.with(|main| Some(main.get()?.window.clone()))
}

/// What the keys of the window go to.
pub(crate) fn keyboard() -> Option<Retained<objc2_app_kit::NSResponder>> {
    MAIN_WINDOW.with(|main| main.get()?.window.firstResponder())
}

/// Whether it is still in the window, where it can be seen.
pub(crate) fn can_have_keyboard(responder: &objc2_app_kit::NSResponder) -> bool {
    let view = responder.downcast_ref::<NSView>();
    view.is_some_and(|view| view.window().is_some() && !view.isHiddenOrHasHiddenAncestor())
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

/// The user may look at the settings, so what they say of macOS has to be so.
fn settings_shown() {
    link::send(FromScreen::SettingsShown);
    crate::notify::look();
}

/// Makes the settings window the first time.
fn show_settings() {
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
    AWAITS_SETTINGS.set(window.is_none());
    if let Some(window) = window {
        settings_shown();
        if crate::debug::reads_actions() {
            window.orderBack(None);
        } else {
            window.makeKeyAndOrderFront(None);
        }
    }
}

fn make_settings_window(mtm: MainThreadMarker) -> Option<Retained<NSWindow>> {
    let content = views::make_settings(perform)?;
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

/// Tells the host whether the app is in front and whether the user can see the window.
fn tell_sight() {
    let sight = MAIN_WINDOW.with(|main| {
        let window = &main.get()?.window;
        let is_active = NSApplication::sharedApplication(window.mtm()).isActive();
        Some(Sight {
            is_active,
            in_view: is_active && window.isVisible() && !window.isMiniaturized(),
        })
    });
    if let Some(sight) = sight {
        link::send(FromScreen::Seen(sight));
    }
}

/// A notification was clicked.
pub(crate) fn open_notified(id: String) {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).activate();
    }
    show_window();
    link::send(FromScreen::OpenNotified(id));
}

fn is_sidebar_shown() -> Option<bool> {
    MAIN_WINDOW.with(|main| Some(!main.get()?.sidebar.isCollapsed()))
}

fn toggle_sidebar() {
    let shown = MAIN_WINDOW.with(|main| {
        let sidebar = &main.get()?.sidebar;
        let collapse = !sidebar.isCollapsed();
        sidebar.animator().setCollapsed(collapse);
        Some(!collapse)
    });
    if let Some(shown) = shown {
        link::send(FromScreen::SidebarShown(shown));
    }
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
            let split = main.columns.splitView();
            let width = main.views.first();
            let width = width.map_or(0.0, |(_, view)| view.frame().size.width);
            if shown && width <= PANEL_MIN_WIDTH {
                split.setPosition_ofDividerAtIndex(split.frame().size.width - PANEL_WIDTH, 0);
            }
        }
    });
    link::send(FromScreen::PanelShown(panel));
}

fn is_terminal_shown() -> bool {
    MAIN_WINDOW.with(|main| main.get().is_some_and(|main| !main.terminal.isCollapsed()))
}

fn set_terminal_shown(shown: bool) {
    MAIN_WINDOW.with(|main| {
        let Some(main) = main.get() else {
            return;
        };
        if main.terminal.isCollapsed() != shown {
            return;
        }
        main.terminal.setCollapsed(!shown);
        let height = main
            .terminal
            .viewController(main.window.mtm())
            .view()
            .frame()
            .size
            .height;
        if shown && height <= TERMINAL_MIN_HEIGHT {
            let split = main.rows.splitView();
            split.setPosition_ofDividerAtIndex(split.frame().size.height - TERMINAL_HEIGHT, 0);
        }
    });
    link::send(FromScreen::TerminalShown(shown));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
    }

    #[test]
    fn the_whole_gap_before_a_divider_moves_it() {
        let drawn = rect(600.0, 0.0, 1.0, 550.0);
        assert_eq!(with_gap(drawn, drawn, true), rect(592.0, 0.0, 9.0, 550.0));
        let drawn = rect(0.0, 612.0, 1019.0, 1.0);
        assert_eq!(with_gap(drawn, drawn, false), rect(0.0, 604.0, 1019.0, 9.0));
        let wide = rect(0.0, 600.0, 1019.0, 15.0);
        assert_eq!(with_gap(wide, drawn, false), wide);
    }
}
