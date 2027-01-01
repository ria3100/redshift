// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Launch, quit, the window, and the commands of the menu bar.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer as _, NSApplication, NSApplicationDelegate,
    NSApplicationTerminateReply, NSBackingStoreType, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSMenuDidAddItemNotification, NSMenuDidChangeItemNotification,
    NSMenuItem, NSSplitView, NSSplitViewController, NSSplitViewItem, NSView, NSViewController,
    NSWindow, NSWindowDelegate, NSWindowStyleMask, NSWindowTitleVisibility, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification, NSWorkspaceDidWakeNotification,
};
use objc2_foundation::{
    NSBundle, NSInteger, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSPoint,
    NSRect, NSSize, NSString, NSUserDefaults, ns_string,
};
use redshift_i18n::tr;
use redshift_os::after;
use redshift_os::macos::{network, open_login_items};
use redshift_protocol::contract::{Action, ReportSnapshot, SidePanel};
use redshift_protocol::message::{FromScreen, Part, Shown, Sight, ToScreen};
use redshift_protocol::place;
use redshift_screen::app::{App, Event, To};
use redshift_screen::connection;
use redshift_screen::hosts::HostId;
use redshift_screen::leaving::{self, How, Reply};
use redshift_screen::log;
use redshift_screen::machine::{self, Wake};
use redshift_screen::menus::{Command, OnQuestion};

use crate::cocoa::{fill, keep_tab_order, keep_when_closed};
use crate::swift_ui::Finding;
use crate::views::Views;
use crate::window_glass::WindowGlass;
use crate::{front, menu, preview, run, views};

/// The app name as shown to the user (menus, window titles).
pub(crate) const APP_NAME: &str = "Redshift";
const HELP: &str = "https://github.com/ria3100/redshift#readme";

const WINDOW_SIZE: NSSize = NSSize::new(1180.0, 780.0);
const WINDOW_MIN_SIZE: NSSize = NSSize::new(760.0, 480.0);
const SIDEBAR_WIDTH: f64 = 300.0;
const SIDEBAR_MIN_WIDTH: f64 = 240.0;
const SIDEBAR_MAX_WIDTH: f64 = 460.0;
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
const REPORT_SIZE: NSSize = NSSize::new(640.0, 520.0);
const REPORT_MIN_SIZE: NSSize = NSSize::new(480.0, 320.0);

/// Under these names macOS remembers the window's frame and the sizes of its parts.
const WINDOW_AUTOSAVE: &str = "main";
const SIDEBAR_AUTOSAVE: &str = "main-sidebar";
const COLUMNS_AUTOSAVE: &str = "main-chat-and-panel";
const TERMINAL_AUTOSAVE: &str = "main-terminal";
/// Where the width of the sidebar may be saved from when all columns were in one split view.
const EARLIER_SIDEBARS: [&str; 2] = [
    "NSSplitView Subview Frames main-columns-with-rail",
    "NSSplitView Subview Frames main-columns",
];

thread_local! {
    static MAIN_WINDOW: OnceCell<MainWindow> = const { OnceCell::new() };
    static SETTINGS: OnceCell<Retained<NSWindow>> = const { OnceCell::new() };
    /// With the report of a problem.
    static REPORT: OnceCell<Retained<NSWindow>> = const { OnceCell::new() };
    /// Until the window is open.
    static DELEGATE: RefCell<Option<Retained<AppDelegate>>> = const { RefCell::new(None) };
    /// The settings window opens once there is something to show in it.
    static AWAITS_SETTINGS: Cell<bool> = const { Cell::new(false) };
    /// The chat that had it went away for one that is to come.
    static LOST_KEYBOARD: Cell<bool> = const { Cell::new(false) };
    /// The user wants all work to end with the app, also if the host is shared.
    static ENDS_ALL: Cell<bool> = const { Cell::new(false) };
}

/// Where what shows of a session is.
struct Places {
    chat: Retained<NSView>,
    beside: Retained<NSView>,
    terminal: Retained<NSView>,
}

impl Places {
    fn new(mtm: MainThreadMarker) -> Self {
        let place = || NSView::new(mtm);
        Self {
            chat: place(),
            beside: place(),
            terminal: place(),
        }
    }

    fn empty(&self) {
        for place in [&self.chat, &self.beside, &self.terminal] {
            for view in place.subviews() {
                view.removeFromSuperview();
            }
        }
    }

    /// Puts the views in, of which only the one of `panel` shows beside the chat.
    fn fill(&self, views: &Views, panel: Option<&SidePanel>) {
        self.empty();
        put(&self.chat, &views.chat);
        put(&self.terminal, &views.terminal);
        for (kind, view) in &views.beside {
            put(&self.beside, view);
            view.setHidden(panel != Some(kind));
        }
    }
}

/// Has `view` take all of `place`.
fn put(place: &NSView, view: &NSView) {
    // `fill` goes by the autoresizing mask.
    view.setTranslatesAutoresizingMaskIntoConstraints(true);
    fill(place, view);
}

struct MainWindow {
    window: Retained<NSWindow>,
    glass: Retained<WindowGlass>,
    sidebar: Retained<NSSplitViewItem>,
    /// The chat and `panel`.
    columns: Retained<NSSplitViewController>,
    /// Shows one of `beside`.
    panel: Retained<NSSplitViewItem>,
    /// Those of the host in front, as all in the next.
    beside: RefCell<Vec<(SidePanel, Retained<NSView>)>>,
    places: Places,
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
            front::watch_typing(self.mtm());
            keep_tab_order(self.mtm());
            DELEGATE.set(Some(self.retain()));
            run::connect();
            watch_surroundings(self);
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _notification: &NSNotification) {
            tell_sight(To::All);
            run::tell_hosts(To::All, FromScreen::Activated);
            wake_machines(Wake::Returned);
            // The user may come from the settings of macOS.
            if SETTINGS.with(|settings| settings.get().is_some_and(|window| window.isVisible())) {
                settings_shown();
            }
        }

        #[unsafe(method(applicationDidResignActive:))]
        fn did_resign_active(&self, _notification: &NSNotification) {
            tell_sight(To::All);
        }

        /// Agents go on while the window is closed; the Dock icon opens it again.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            show_window();
            false
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            let how = How {
                ends_all: ENDS_ALL.take(),
                is_logout: crate::cocoa::ends_login(),
            };
            match run::asked_to_quit(self.mtm(), how) {
                Reply::Now => NSApplicationTerminateReply::TerminateNow,
                Reply::Later => NSApplicationTerminateReply::TerminateLater,
                Reply::No | Reply::Ask(_) => NSApplicationTerminateReply::TerminateCancel,
            }
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            run::finish();
            preview::clear();
            log::finish(log::Entry::Ended);
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            refresh_window_glass();
            tell_sight(To::All);
            run::tell_hosts(To::Front, FromScreen::CameForward);
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn window_did_miniaturize(&self, _notification: &NSNotification) {
            tell_sight(To::All);
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn window_did_deminiaturize(&self, _notification: &NSNotification) {
            tell_sight(To::All);
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            // It can still be seen now.
            after(0.0, || tell_sight(To::All));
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
        #[unsafe(method(macDidWake:))]
        fn mac_did_wake(&self, _notification: &NSNotification) {
            wake_machines(Wake::Changed);
        }

        /// Reduce Transparency, Increase Contrast and the like.
        #[unsafe(method(displayOptionsDidChange:))]
        fn display_options_did_change(&self, _notification: &NSNotification) {
            refresh_window_glass();
        }

        #[unsafe(method(appMenuDidChange:))]
        fn app_menu_did_change(&self, _notification: &NSNotification) {
            menu::app_menu_changed(self.mtm());
        }

        // The items of the menu bar. What each does is in `menu::commands`.

        #[unsafe(method(openSettings:))]
        fn open_settings(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(quitAndStop:))]
        fn quit_and_stop(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(openLicenses:))]
        fn open_licenses(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(openHelp:))]
        fn open_help(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(reportProblem:))]
        fn report_problem(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(showLogs:))]
        fn show_logs(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(newSession:))]
        fn new_session(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(newSessionInFolder:))]
        fn new_session_in_folder(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(newSessionFromGithub:))]
        fn new_session_from_pull(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(newSchedule:))]
        fn new_schedule(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(showInbox:))]
        fn show_inbox(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(showProjects:))]
        fn show_projects(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(showSchedules:))]
        fn show_schedules(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(addProject:))]
        fn add_project(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(nextWaiting:))]
        fn next_waiting(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(findInChat:))]
        fn find_in_chat(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(findNextInChat:))]
        fn find_next_in_chat(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(findPreviousInChat:))]
        fn find_previous_in_chat(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(allowApproval:))]
        fn allow_approval(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(denyApproval:))]
        fn deny_approval(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(goToWaiting:))]
        fn go_to_waiting(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(goToMessage:))]
        fn go_to_message(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(nextSession:))]
        fn next_session(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(previousSession:))]
        fn previous_session(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(stopSession:))]
        fn stop_session(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(sendNextQueued:))]
        fn send_next_queued(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(resumeQueue:))]
        fn resume_queue(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(resumeAfterLimit:))]
        fn resume_after_limit(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(tryAtLimit:))]
        fn try_at_limit(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(continueCutOff:))]
        fn continue_cut_off(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(stopErrand:))]
        fn stop_errand(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(continueRequest:))]
        fn continue_request(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(renewConversation:))]
        fn renew_conversation(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(undoStartingOver:))]
        fn undo_starting_over(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(chooseEffort:))]
        fn choose_effort(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(undoPutAway:))]
        fn undo_put_away(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(attachFiles:))]
        fn attach_files(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(commitChanges:))]
        fn commit_changes(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(pushBranch:))]
        fn push_branch(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(createPullRequest:))]
        fn create_pull_request(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(fixChecks:))]
        fn fix_checks(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(resolveConflicts:))]
        fn resolve_conflicts(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(updateBranch:))]
        fn update_branch(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(openPullRequest:))]
        fn open_pull_request(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(watchPullRequest:))]
        fn watch_pull_request(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(resumeWatch:))]
        fn resume_watch(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(retryWatch:))]
        fn retry_watch(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(pushAutomatically:))]
        fn push_automatically(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(deleteSession:))]
        fn delete_session(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(renameSession:))]
        fn rename_session(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(copyFolder:))]
        fn copy_folder(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(revealSession:))]
        fn reveal_session(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(markUnread:))]
        fn mark_unread(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(archiveSession:))]
        fn archive_session(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(snoozeForHour:))]
        fn snooze_for_hour(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(snoozeUntilTomorrow:))]
        fn snooze_until_tomorrow(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(snoozeUntilNextWeek:))]
        fn snooze_until_next_week(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(snoozeUntilChosen:))]
        fn snooze_until_chosen(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(endSnooze:))]
        fn end_snooze(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(toggleSessionSidebar:))]
        fn toggle_session_sidebar(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(toggleChanges:))]
        fn toggle_changes(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(togglePull:))]
        fn toggle_pull(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(toggleTerminal:))]
        fn toggle_terminal(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(runFirstOperation:))]
        fn run_first_operation(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(chooseListed:))]
        fn choose_listed(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(newTerminal:))]
        fn new_terminal(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(stopOperations:))]
        fn stop_operations(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(declineResume:))]
        fn decline_resume(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(leaveRedo:))]
        fn leave_redo(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(declineWatch:))]
        fn decline_watch(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(keepInList:))]
        fn keep_in_list(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(editBot:))]
        fn edit_bot(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(showMemory:))]
        fn show_memory(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(editCommands:))]
        fn edit_commands(&self, item: Option<&AnyObject>) {
            choose(self.mtm(), item);
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            validate(item)
        }
    }
);

/// Whether the item can be chosen; also gives it the title and the mark that it has now.
fn validate(item: &NSMenuItem) -> bool {
    let Some(command) = menu::command_of(item) else {
        return true;
    };
    let now = run::menu_item(&command);
    if let Some(title) = now.title {
        item.setTitle(&NSString::from_str(&title));
    }
    if let Some(is_on) = now.is_on {
        item.setState(if is_on {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
    }
    now.is_enabled
}

/// Does what an item of the menu bar is for.
fn choose(mtm: MainThreadMarker, item: Option<&AnyObject>) {
    let item = item.and_then(|item| item.downcast_ref::<NSMenuItem>());
    let Some(command) = item.and_then(menu::command_of) else {
        return;
    };
    if command.shows_window() {
        show_window();
    }
    let front = run::with(App::front);
    let perform_all = || {
        for (on, action) in run::chosen(&command) {
            perform(&on, action);
        }
    };
    match command {
        Command::OpenLicenses => open_licenses(),
        Command::OpenHelp => front::open_url(HELP),
        Command::ReportProblem => run::tell(Event::Reports),
        Command::ShowLogs => front::open_folder(&place::logs()),
        Command::QuitAndStop => {
            ENDS_ALL.set(true);
            NSApplication::sharedApplication(mtm).terminate(None);
            // It was not asked for if that quits already.
            ENDS_ALL.set(false);
        }
        Command::FindInChat => views::find(&front, Finding::Begin),
        Command::FindNext => views::find(&front, Finding::Next),
        Command::FindPrevious => views::find(&front, Finding::Previous),
        Command::GoToWaiting => views::show_waiting(&front),
        Command::OnQuestion(_, OnQuestion::Previous | OnQuestion::Next) => {
            perform_all();
            views::show_question(&front);
        }
        Command::ChooseEffort => views::choose_effort(&front),
        Command::GoToMessage => crate::swift_ui::go_to_message(),
        Command::ToggleSidebar => toggle_sidebar(),
        Command::ToggleChanges => toggle(SidePanel::Changes),
        Command::TogglePull => toggle(SidePanel::Pull),
        Command::ToggleTerminal => set_terminal_shown(!is_terminal_shown()),
        _ => perform_all(),
    }
}

/// Runs an action from the window, its menus or the settings, which is about `on`.
pub(crate) fn perform(on: &HostId, action: Action) {
    match action {
        Action::RestartHost => {
            let (own, user) = (run::own_host(), run::user());
            let asks = connection::Event::AsksAboutSilence { own, user };
            run::tell(Event::Connection(asks));
        }
        Action::OpenNotificationSettings => crate::notify::open_settings(),
        Action::DepartNow => run::tell(Event::WantsNow {
            own: run::own_host(),
        }),
        action => run::tell(Event::Did {
            on: on.clone(),
            action,
        }),
    }
}

/// Tells a host how the window is. One that is new does not know.
pub(crate) fn tell_window(host: HostId) {
    tell_sight(To::One(host.clone()));
    let Some(is_shown) = is_sidebar_shown() else {
        return;
    };
    run::tell_hosts(To::One(host.clone()), FromScreen::SidebarShown { is_shown });
    if host != HostId::Own {
        return;
    }
    let panel = shown_panel();
    run::tell_hosts(To::One(host), FromScreen::PanelShown { panel });
    if SETTINGS.with(|settings| settings.get().is_some()) {
        settings_shown();
    }
}

/// Tells a host what shows beside its chat and below.
pub(crate) fn tell_panels(host: &HostId) {
    let to = || To::One(host.clone());
    let panel = shown_panel();
    run::tell_hosts(to(), FromScreen::PanelShown { panel });
    let is_shown = is_terminal_shown();
    run::tell_hosts(to(), FromScreen::TerminalShown { is_shown });
}

/// Has the window show the session of `host`.
pub(crate) fn show_front(host: &HostId) {
    let Some(views) = views::of_session(host) else {
        log::could_not_for("show a session", "not all of it came");
        return;
    };
    let panel = shown_panel();
    let has_keyboard = is_keyboard_in_chat();
    crate::swift_ui::forget_completions();
    MAIN_WINDOW.with(|main| {
        if let Some(main) = main.get() {
            main.places.fill(&views, panel.as_ref());
            main.beside.replace(views.beside);
        }
    });
    if has_keyboard || LOST_KEYBOARD.take() {
        crate::swift_ui::go_to_message();
    }
}

/// Has the window show only the title of a session that is to come.
pub(crate) fn show_blank(title: &str) {
    LOST_KEYBOARD.set(LOST_KEYBOARD.get() || is_keyboard_in_chat());
    let blank = crate::swift_ui::make_blank(title, is_sidebar_shown() == Some(true));
    MAIN_WINDOW.with(|main| {
        if let Some(main) = main.get() {
            main.places.empty();
            if let Some(blank) = &blank {
                put(&main.places.chat, blank);
            }
        }
    });
}

fn is_keyboard_in_chat() -> bool {
    MAIN_WINDOW.with(|main| {
        let Some(main) = main.get() else {
            return false;
        };
        let keyboard = main.window.firstResponder();
        let view = keyboard.as_ref().and_then(|it| it.downcast_ref::<NSView>());
        view.is_some_and(|view| view.isDescendantOf(&main.places.chat))
    })
}

/// Does what the host `from` has for the window, its only screen.
pub(crate) fn carry_out(from: HostId, what: ToScreen<Shown>) {
    match what {
        ToScreen::Show { number, snapshots } => {
            let mut is_read = true;
            let mut chat = None;
            for snapshot in snapshots {
                let part = snapshot.part;
                if part == Part::Chat {
                    chat = Some(snapshot.body.get().to_owned());
                }
                is_read &= views::show(&from, snapshot);
                open_what_came(part);
            }
            // The snapshots may have ended what kept a draft from showing. That comes first, as it may
            // have the answer to a question that the chat is without now.
            run::show_drafts(from.clone());
            run::tell(Event::Showed {
                on: from,
                number,
                is_read,
                chat,
            });
        }
        ToScreen::ComeForward => show_window(),
        ToScreen::OpenUrl { url } => front::open_url(&url),
        ToScreen::OpenLoginItems => open_login_items(),
        ToScreen::Reveal { path } => front::reveal(&path),
        ToScreen::ShowFile { path, title, how } => preview::show(path, title, how),
        ToScreen::Copy { text } => front::copy(&text),
        ToScreen::ToggleSidebar => toggle_sidebar(),
        ToScreen::ShowSidebar => {
            if is_sidebar_shown() == Some(false) {
                toggle_sidebar();
            }
        }
        ToScreen::TogglePanel { panel } => toggle(panel),
        ToScreen::ShowPanel { panel } => show(Some(panel)),
        ToScreen::ClosePanel { panel } => {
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
        ToScreen::Notify { notification } => crate::notify::post(&from, notification),
        ToScreen::Withdraw { ids: old } => crate::notify::withdraw(&from, &old),
        ToScreen::Standing { ids } => crate::notify::withdraw_others(&from, &ids),
        ToScreen::CallUser => front::call_user(),
        ToScreen::Done => {
            let is_busy = run::user().is_busy;
            run::tell(Event::Leaving(leaving::Event::WorkIsDone { is_busy }));
        }
        ToScreen::Shell { shell, what } => crate::shells::hear(&shell, what),
        // `App` takes these in.
        ToScreen::Greet { .. }
        | ToScreen::Welcome { .. }
        | ToScreen::Ticket { .. }
        | ToScreen::Menus { .. }
        | ToScreen::Taken { .. }
        | ToScreen::Pong
        | ToScreen::Ping
        | ToScreen::Picture { .. }
        | ToScreen::Brought { .. }
        | ToScreen::Kept { .. }
        | ToScreen::Draft { .. }
        | ToScreen::Ask { .. }
        | ToScreen::Lost
        | ToScreen::Refused { .. }
        | ToScreen::Began { .. }
        | ToScreen::Stopped
        | ToScreen::Parted
        | ToScreen::Report { .. }
        | ToScreen::Ended => {}
    }
}

/// Connections to other machines may have ended without a word, or become possible.
fn watch_surroundings(delegate: &AppDelegate) {
    // SAFETY: The delegate lives as long as the app; macDidWake: takes the notification.
    unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserver_selector_name_object(
                delegate,
                sel!(macDidWake:),
                Some(NSWorkspaceDidWakeNotification),
                None,
            );
    }
    network::watch(|| wake_machines(Wake::Changed));
}

fn wake_machines(wake: Wake) {
    run::tell(Event::Machine(machine::Event::Wakes(wake)));
}

/// macOS adds an item to it when the app comes to the front.
fn watch_app_menu(delegate: &AppDelegate) {
    let Some(menu) = menu::app_menu(delegate.mtm()) else {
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
        && let Some((sidebar, views)) = views::make(perform)
        && let Some(delegate) = DELEGATE.take()
    {
        open_window(&delegate, &sidebar, views);
        // Of the apps with the same data, only one gets this far.
        preview::clear();
        run::tell(Event::WindowOpened);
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
    pub(crate) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

fn open_window(delegate: &AppDelegate, sidebar: &NSView, views: Views) {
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
    let places = Places::new(mtm);
    places.fill(&views, None);
    let chat = split_item(&view_controller(&places.chat, mtm), CHAT_MIN_WIDTH);
    columns.addSplitViewItem(&chat);
    let panel = split_item(&view_controller(&places.beside, mtm), PANEL_MIN_WIDTH);
    panel.setCanCollapse(true);
    // The chat takes up the change when the window is resized.
    panel.setHoldingPriority(chat.holdingPriority() + 1.0);
    columns.addSplitViewItem(&panel);

    let rows = panels_controller(Divider::Horizontal, mtm);
    let upper = split_item(&columns, CHAT_MIN_HEIGHT);
    rows.addSplitViewItem(&upper);
    let terminal = split_item(&view_controller(&places.terminal, mtm), TERMINAL_MIN_HEIGHT);
    terminal.setCanCollapse(true);
    terminal.setHoldingPriority(upper.holdingPriority() + 1.0);
    rows.addSplitViewItem(&terminal);

    let split = split_controller(Divider::Vertical, mtm);
    let sidebar = split_item(&view_controller(sidebar, mtm), SIDEBAR_MIN_WIDTH);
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
            beside: RefCell::new(views.beside),
            places,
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
        run::send(FromScreen::SidebarShown { is_shown: shown });
    }
    show_window();
    tell_sight(To::All);
}

/// Opens the licenses that `scripts/bundle.sh` puts into the app.
fn open_licenses() {
    let (name, kind) = (ns_string!("ThirdPartyLicenses"), ns_string!("html"));
    match NSBundle::mainBundle().URLForResource_withExtension(Some(name), Some(kind)) {
        Some(url) => {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
        None => log::could_not_for("open the licenses", "they are only in the .app"),
    }
}

/// The width of the sidebar as saved when all columns were in one split view.
fn earlier_sidebar_width() -> Option<f64> {
    let defaults = NSUserDefaults::standardUserDefaults();
    EARLIER_SIDEBARS.iter().find_map(|key| {
        let frames = defaults.stringArrayForKey(&NSString::from_str(key))?;
        let frame = frames.firstObject()?.to_string();
        let width: f64 = frame.split(", ").nth(2)?.parse().ok()?;
        (width >= SIDEBAR_MIN_WIDTH).then_some(width)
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
    if let Some(window) = main_window() {
        bring_up(&window);
    }
}

pub(crate) fn bring_up(window: &NSWindow) {
    if crate::debug::reads_actions() {
        window.orderBack(None);
    } else {
        window.makeKeyAndOrderFront(None);
    }
}

/// The user may look at the settings, so what they say of macOS has to be so.
fn settings_shown() {
    run::send(FromScreen::SettingsShown);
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
        bring_up(&window);
    }
}

pub(crate) fn settings_window() -> Option<Retained<NSWindow>> {
    SETTINGS.with(|window| window.get().cloned())
}

fn make_settings_window(mtm: MainThreadMarker) -> Option<Retained<NSWindow>> {
    let content = views::make_settings(perform)?;
    let sizes = (SETTINGS_SIZE, SETTINGS_MIN_SIZE);
    Some(make_window(mtm, &content, &tr!("settings-title"), sizes))
}

/// Shows the report of a problem in a window of its own, which needs neither a host nor the main one.
pub(crate) fn open_report(report: &ReportSnapshot) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let window = REPORT.with(|window| {
        if !views::show_report(report)
            && let Some(content) = views::make_report(report, perform)
        {
            let sizes = (REPORT_SIZE, REPORT_MIN_SIZE);
            let made = make_window(mtm, &content, &tr!("report-title"), sizes);
            let _ = window.set(made);
        }
        window.get().cloned()
    });
    if let Some(window) = window {
        bring_up(&window);
    }
}

pub(crate) fn close_report() {
    if let Some(window) = REPORT.with(|window| window.get().cloned()) {
        window.close();
    }
}

/// A window beside the main one, which is there again after it was closed. `sizes` are the first and
/// the least of its content.
pub(crate) fn make_window(
    mtm: MainThreadMarker,
    content: &NSView,
    title: &str,
    (size, least): (NSSize, NSSize),
) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: NSWindow's designated initializer; the caller keeps the window.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::ZERO, size),
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    keep_when_closed(&window);
    window.setTitle(&NSString::from_str(title));
    let root = NSView::new(mtm);
    content.setTranslatesAutoresizingMaskIntoConstraints(true);
    window.setAutorecalculatesKeyViewLoop(true);
    window.setContentView(Some(&root));
    fill(&root, content);
    window.setContentMinSize(least);
    window.center();
    window
}

/// Tells hosts whether the app is in front and whether the user can see the window.
fn tell_sight(to: To) {
    let sight = MAIN_WINDOW.with(|main| {
        let window = &main.get()?.window;
        let is_active = NSApplication::sharedApplication(window.mtm()).isActive();
        Some(Sight {
            is_active,
            in_view: is_active && window.isVisible() && !window.isMiniaturized(),
        })
    });
    if let Some(sight) = sight {
        run::tell_hosts(to, FromScreen::Seen { sight });
    }
}

/// The notification of this name was clicked.
pub(crate) fn open_notified(name: &str) {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).activate();
    }
    show_window();
    if let Some((HostId::Own, id)) = HostId::split(name) {
        run::send(FromScreen::OpenNotified { id: id.into() });
    }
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
        run::tell_hosts(To::All, FromScreen::SidebarShown { is_shown: shown });
    }
}

fn shown_panel() -> Option<SidePanel> {
    MAIN_WINDOW.with(|main| {
        let main = main.get().filter(|main| !main.panel.isCollapsed())?;
        let beside = main.beside.borrow();
        let shown = beside.iter().find(|(_, view)| !view.isHidden())?;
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
            for (other, view) in &*main.beside.borrow() {
                view.setHidden(other != panel);
            }
        }
        let shown = panel.is_some();
        if main.panel.isCollapsed() == shown {
            main.panel.setCollapsed(!shown);
            let split = main.columns.splitView();
            let width = main.places.beside.frame().size.width;
            if shown && width <= PANEL_MIN_WIDTH {
                split.setPosition_ofDividerAtIndex(split.frame().size.width - PANEL_WIDTH, 0);
            }
        }
    });
    run::tell_hosts(To::Front, FromScreen::PanelShown { panel });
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
    run::tell_hosts(To::Front, FromScreen::TerminalShown { is_shown: shown });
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
