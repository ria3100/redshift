// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The menu bar, which lists every action. Commands of the app are answered by the app delegate,
//! at the end of the responder chain.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuDelegate, NSMenuItem};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString, ns_string};
use redshift_i18n::tr;
use redshift_protocol::contract::{SnoozeUntil, Step};
use redshift_screen::menus::{Command, List, NUMBERED, Row};

use crate::app::APP_NAME;
use crate::cocoa::menu_item;
use crate::shortcuts::{self, Does, Standard};
use crate::{run, updates};

thread_local! {
    /// The item of macOS that is hidden, and the key it had.
    static RIVAL: RefCell<Option<(Retained<NSMenuItem>, Retained<NSString>)>> =
        const { RefCell::new(None) };
}

/// What the items are for, by the action that each sends. Without those of a [`List`] and those of
/// [`Entry::Command`], which have theirs with them.
fn commands() -> [(Sel, Command); 76] {
    [
        (sel!(openSettings:), Command::OpenSettings),
        (sel!(quitAndStop:), Command::QuitAndStop),
        (sel!(openLicenses:), Command::OpenLicenses),
        (sel!(openHelp:), Command::OpenHelp),
        (sel!(reportProblem:), Command::ReportProblem),
        (sel!(showLogs:), Command::ShowLogs),
        (sel!(newSession:), Command::NewSession),
        (sel!(newSessionInFolder:), Command::NewSessionInFolder),
        (sel!(newSessionFromGithub:), Command::NewSessionFromGithub),
        (sel!(newSchedule:), Command::NewSchedule),
        (sel!(showInbox:), Command::ShowInbox),
        (sel!(showProjects:), Command::ShowProjects),
        (sel!(showSchedules:), Command::ShowSchedules),
        (sel!(addProject:), Command::AddProject),
        (sel!(nextWaiting:), Command::NextWaiting),
        (sel!(findInChat:), Command::FindInChat),
        (sel!(findNextInChat:), Command::FindNext),
        (sel!(findPreviousInChat:), Command::FindPrevious),
        (sel!(allowApproval:), Command::Allow),
        (sel!(denyApproval:), Command::Deny),
        (sel!(goToWaiting:), Command::GoToWaiting),
        (sel!(goToMessage:), Command::GoToMessage),
        (sel!(nextSession:), Command::NextSession),
        (sel!(previousSession:), Command::PreviousSession),
        (sel!(stopSession:), Command::Stop),
        (sel!(resumeQueue:), Command::ResumeQueue),
        (sel!(sendNextQueued:), Command::SendNextQueued),
        (sel!(resumeAfterLimit:), Command::ResumeAfterLimit),
        (sel!(tryAtLimit:), Command::TryAtLimit),
        (sel!(continueCutOff:), Command::ContinueCutOff),
        (sel!(stopErrand:), Command::StopErrand),
        (sel!(continueRequest:), Command::ContinueRequest),
        (sel!(renewConversation:), Command::RenewConversation),
        (sel!(undoStartingOver:), Command::UndoStartingOver),
        (sel!(undoPutAway:), Command::UndoPutAway),
        (sel!(pickAbove:), Command::PickAbove),
        (sel!(pickBelow:), Command::PickBelow),
        (sel!(leavePicked:), Command::LeavePicked),
        (sel!(attachFiles:), Command::AttachFiles),
        (sel!(chooseEffort:), Command::ChooseEffort),
        (sel!(commitChanges:), Command::Take(Step::Commit)),
        (sel!(pushBranch:), Command::Take(Step::Push)),
        (sel!(createPullRequest:), Command::Take(Step::CreatePull)),
        (sel!(fixChecks:), Command::Take(Step::FixChecks)),
        (
            sel!(resolveConflicts:),
            Command::Take(Step::ResolveConflicts),
        ),
        (sel!(updateBranch:), Command::Take(Step::UpdateBranch)),
        (sel!(openPullRequest:), Command::OpenPull),
        (sel!(watchPullRequest:), Command::WatchPull),
        (sel!(resumeWatch:), Command::ResumeWatch),
        (sel!(retryWatch:), Command::RetryWatch),
        (sel!(pushAutomatically:), Command::PushAutomatically),
        (sel!(deleteSession:), Command::Delete),
        (sel!(renameSession:), Command::Rename),
        (sel!(editBot:), Command::EditBot),
        (sel!(showMemory:), Command::ShowMemory),
        (sel!(copyFolder:), Command::CopyFolder),
        (sel!(revealSession:), Command::Reveal),
        (sel!(markUnread:), Command::MarkUnread),
        (sel!(archiveSession:), Command::Archive),
        (sel!(snoozeForHour:), Command::Snooze(SnoozeUntil::Hour)),
        (
            sel!(snoozeUntilTomorrow:),
            Command::Snooze(SnoozeUntil::Tomorrow),
        ),
        (
            sel!(snoozeUntilNextWeek:),
            Command::Snooze(SnoozeUntil::NextWeek),
        ),
        (
            sel!(snoozeUntilChosen:),
            Command::Snooze(SnoozeUntil::Choose),
        ),
        (sel!(endSnooze:), Command::EndSnooze),
        (sel!(toggleSessionSidebar:), Command::ToggleSidebar),
        (sel!(toggleChanges:), Command::ToggleChanges),
        (sel!(togglePull:), Command::TogglePull),
        (sel!(toggleTerminal:), Command::ToggleTerminal),
        (sel!(runFirstOperation:), Command::RunFirstOperation),
        (sel!(newTerminal:), Command::NewTerminal),
        (sel!(stopOperations:), Command::StopOperations),
        (sel!(editCommands:), Command::EditCommands),
        (sel!(declineResume:), Command::DeclineResume),
        (sel!(leaveRedo:), Command::LeaveRedo),
        (sel!(declineWatch:), Command::DeclineWatch),
        (sel!(keepInList:), Command::KeepInList),
    ]
}

/// `None` for an item that macOS answers, or Sparkle.
pub(crate) fn command_of(item: &NSMenuItem) -> Option<Command> {
    let action = item.action()?;
    if action == sel!(chooseListed:) {
        let listed = item.representedObject()?.downcast::<Listed>().ok()?;
        return Some(listed.ivars().clone());
    }
    sent_by(action)
}

fn sent_by(action: Sel) -> Option<Command> {
    let mut commands = commands().into_iter();
    commands.find_map(|(sent, command)| (sent == action).then_some(command))
}

fn does(action: Sel) -> Option<Does> {
    let command = sent_by(action).map(Does::Command);
    command.or_else(|| Standard::of(action).map(Does::Standard))
}

/// The menu named after the app.
pub(crate) fn app_menu(mtm: MainThreadMarker) -> Option<Retained<NSMenu>> {
    let main = NSApplication::sharedApplication(mtm).mainMenu()?;
    main.itemAtIndex(0)?.submenu()
}

/// Quitting only closes the window while the host is shared, so another item ends all.
pub(crate) fn set_shared(mtm: MainThreadMarker, on: bool) {
    let Some(menu) = app_menu(mtm) else {
        return;
    };
    match (own_item(&menu), on) {
        (None, true) => {
            // Before the shortcut is there twice.
            hide_rival(&menu);
            add(mtm, &menu, &tr!("menu-quit-all"), sel!(quitAndStop:), 1);
        }
        (Some(item), false) => {
            menu.removeItem(&item);
            if let Some((rival, key)) = RIVAL.take() {
                if !key.is_empty() {
                    rival.setKeyEquivalent(&key);
                }
                rival.setHidden(false);
            }
        }
        _ => {}
    }
}

/// Shows the item for what was put away, or not if that is `None`, and gives it the keys of Undo or
/// leaves them to the fields.
pub(crate) fn set_undo(mtm: MainThreadMarker, has_keys: Option<bool>) {
    let (Some(own), Some(fields)) = (
        find_item(mtm, sel!(undoPutAway:)),
        find_item(mtm, sel!(undo:)),
    ) else {
        return;
    };
    let (holder, other) = if has_keys == Some(true) {
        (&own, &fields)
    } else {
        (&fields, &own)
    };
    // Before the keys are there twice.
    other.setKeyEquivalent(ns_string!(""));
    if let [stroke, ..] = shortcuts::strokes(&Does::Standard(Standard::Undo)) {
        holder.setKeyEquivalent(&NSString::from_str(stroke.key));
        holder.setKeyEquivalentModifierMask(stroke.held);
    }
    own.setHidden(has_keys.is_none());
}

/// Those of the menu of Undo that can be seen, each with its key and whether it can be chosen.
pub(crate) fn edit_items(mtm: MainThreadMarker) -> Vec<(String, String, bool)> {
    let undo = find_item(mtm, sel!(undo:));
    // SAFETY: The menu lives as long as the menu bar, which holds it.
    let menu = undo.and_then(|item| unsafe { item.menu() });
    let Some(menu) = menu else {
        return Vec::new();
    };
    menu.update();
    let items = menu.itemArray().into_iter();
    let seen = items.filter(|item| !item.isHidden() && !item.isSeparatorItem());
    seen.map(|item| {
        let (title, key) = (item.title(), item.keyEquivalent());
        (title.to_string(), key.to_string(), item.isEnabled())
    })
    .collect()
}

/// In one of the menus of the menu bar.
fn find_item(mtm: MainThreadMarker, action: Sel) -> Option<Retained<NSMenuItem>> {
    let main = NSApplication::sharedApplication(mtm).mainMenu()?;
    let menus = main.itemArray().into_iter().filter_map(|it| it.submenu());
    let mut items = menus.flat_map(|menu| menu.itemArray());
    items.find(|item| item.action() == Some(action))
}

/// macOS may have added an item.
pub(crate) fn app_menu_changed(mtm: MainThreadMarker) {
    if let Some(menu) = app_menu(mtm)
        && own_item(&menu).is_some()
    {
        hide_rival(&menu);
    }
}

/// macOS adds an item of its own with ⌥⌘Q after Quit, the last one here. Of two items with the same
/// shortcut in a menu, only the first one has it.
fn hide_rival(menu: &NSMenu) {
    let items = menu.itemArray().into_iter();
    let after_quit = items
        .skip_while(|item| item.action() != Some(sel!(terminate:)))
        .skip(1);
    for item in after_quit {
        if item.action() != Some(sel!(quitAndStop:)) && !item.isHidden() {
            let key = item.keyEquivalent();
            // Each of these tells of a change of the menu.
            item.setHidden(true);
            if !key.is_empty() {
                item.setKeyEquivalent(&NSString::new());
            }
            RIVAL.set(Some((item, key)));
        }
    }
}

fn own_item(menu: &NSMenu) -> Option<Retained<NSMenuItem>> {
    let mut items = menu.itemArray().into_iter();
    items.find(|item| item.action() == Some(sel!(quitAndStop:)))
}

/// What a menu has. Values, so that the keys of the whole menu bar can be checked.
enum Entry {
    Item(String, Sel),
    /// Not seen, and there only for its keys: what it does is shown elsewhere.
    Keys(String, Sel),
    /// Of a command that is told apart by a value, which the item keeps.
    Command(String, Command),
    Line,
    Menu(String, Vec<Self>),
    /// Filled each time it opens.
    List(String, List),
}

define_class!(
    /// What an item of a [`List`] is for.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftListed"]
    #[ivars = Command]
    struct Listed;
);

impl Listed {
    fn new(mtm: MainThreadMarker, command: Command) -> Retained<Self> {
        let this = mtm.alloc().set_ivars(command);
        // SAFETY: `init` of `NSObject` has no preconditions.
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    /// Fills the menu of a [`List`].
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RedshiftLister"]
    #[ivars = List]
    struct Lister;

    unsafe impl NSObjectProtocol for Lister {}

    unsafe impl NSMenuDelegate for Lister {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            fill(self.mtm(), menu, *self.ivars());
        }
    }
);

impl Lister {
    fn new(mtm: MainThreadMarker, list: List) -> Retained<Self> {
        let this = mtm.alloc().set_ivars(list);
        // SAFETY: `init` of `NSObject` has no preconditions.
        unsafe { msg_send![super(this), init] }
    }
}

fn fill(mtm: MainThreadMarker, menu: &NSMenu, list: List) {
    menu.removeAllItems();
    let rows = run::rows(list);
    if rows.is_empty() {
        // Without an action it cannot be chosen.
        menu.addItem(&menu_item(mtm, &tr!("menu-nothing-listed"), None, ""));
    }
    for row in rows {
        let item = match row {
            Row::Title(title) => {
                NSMenuItem::sectionHeaderWithTitle(&NSString::from_str(&title), mtm)
            }
            Row::Line => NSMenuItem::separatorItem(mtm),
            Row::Item(title, command) => command_item(mtm, &title, command),
        };
        menu.addItem(&item);
    }
}

/// An item that keeps its command, with the keys of that.
fn command_item(mtm: MainThreadMarker, title: &str, command: Command) -> Retained<NSMenuItem> {
    let item = menu_item(mtm, title, Some(sel!(chooseListed:)), "");
    if let [stroke, ..] = shortcuts::strokes(&Does::Command(command.clone())) {
        item.setKeyEquivalent(&NSString::from_str(stroke.key));
        item.setKeyEquivalentModifierMask(stroke.held);
    }
    // SAFETY: The item keeps the object, which is taken for one of its class when it is chosen.
    unsafe { item.setRepresentedObject(Some(&Listed::new(mtm, command))) };
    item
}

pub(crate) fn build(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let main = menu(mtm, "", bar());
    let at = |place: isize| main.itemAtIndex(place)?.submenu();
    if let (Some(app), Some(updates)) = (at(0), updates::command(mtm)) {
        app.insertItem_atIndex(&updates, 1);
    }
    let last = main.numberOfItems() - 1;
    let app = NSApplication::sharedApplication(mtm);
    app.setWindowsMenu(at(last - 1).as_deref());
    app.setHelpMenu(at(last).as_deref());
    main
}

fn menu(mtm: MainThreadMarker, title: &str, entries: Vec<Entry>) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    let hold = |title: &str, submenu: &NSMenu| {
        let holder = menu_item(mtm, title, None, "");
        holder.setSubmenu(Some(submenu));
        menu.addItem(&holder);
        holder
    };
    for entry in entries {
        match entry {
            Entry::Item(title, action) => add(mtm, &menu, &title, action, 1),
            Entry::Keys(title, action) => add(mtm, &menu, &title, action, 0),
            Entry::Command(title, command) => {
                menu.addItem(&command_item(mtm, &title, command));
            }
            Entry::Line => menu.addItem(&NSMenuItem::separatorItem(mtm)),
            Entry::Menu(title, entries) => {
                hold(&title, &self::menu(mtm, &title, entries));
            }
            Entry::List(title, list) => {
                let submenu = self::menu(mtm, &title, Vec::new());
                let lister = Lister::new(mtm, list);
                submenu.setDelegate(Some(ProtocolObject::from_ref(&*lister)));
                // SAFETY: Nothing takes the object for anything. The menu holds its delegate weakly,
                // so the item keeps it.
                unsafe { hold(&title, &submenu).setRepresentedObject(Some(&lister)) };
            }
        }
    }
    menu
}

/// Adds an item for each way to press it, or one without keys. Those after the first `seen` are hidden.
fn add(mtm: MainThreadMarker, menu: &NSMenu, title: &str, action: Sel, seen: usize) {
    let strokes = does(action).map_or(&[][..], |does| shortcuts::strokes(&does));
    if strokes.is_empty() {
        menu.addItem(&menu_item(mtm, title, Some(action), ""));
    }
    for (place, stroke) in strokes.iter().enumerate() {
        let item = menu_item(mtm, title, Some(action), stroke.key);
        item.setKeyEquivalentModifierMask(stroke.held);
        if place >= seen {
            item.setHidden(true);
            item.setAllowsKeyEquivalentWhenHidden(true);
        }
        menu.addItem(&item);
    }
}

/// The menus from left to right. [`build`] tells macOS which the last two are.
fn bar() -> Vec<Entry> {
    vec![
        app_entries(),
        Entry::Menu(
            tr!("menu-file"),
            vec![
                item(tr!("menu-new-session"), sel!(newSession:)),
                item(tr!("menu-new-session-in-folder"), sel!(newSessionInFolder:)),
                item(
                    tr!("menu-new-session-from-github"),
                    sel!(newSessionFromGithub:),
                ),
                item(tr!("menu-add-project"), sel!(addProject:)),
                Entry::List(tr!("menu-remove-project"), List::Projects),
                item(tr!("schedules-menu-new"), sel!(newSchedule:)),
                Entry::Line,
                item(tr!("menu-close-window"), sel!(performClose:)),
            ],
        ),
        Entry::Menu(
            tr!("menu-edit"),
            vec![
                item(tr!("put-away-undo-archive"), sel!(undoPutAway:)),
                item(tr!("menu-undo"), sel!(undo:)),
                item(tr!("menu-redo"), sel!(redo:)),
                Entry::Line,
                item(tr!("menu-cut"), sel!(cut:)),
                item(tr!("menu-copy"), sel!(copy:)),
                item(tr!("menu-paste"), sel!(pasteAsPlainText:)),
                item(tr!("menu-select-all"), sel!(selectAll:)),
                item(tr!("terminal-quote"), sel!(quoteSelection:)),
                Entry::Line,
                item(tr!("menu-find"), sel!(findInChat:)),
                item(tr!("menu-find-next"), sel!(findNextInChat:)),
                item(tr!("menu-find-previous"), sel!(findPreviousInChat:)),
            ],
        ),
        Entry::Menu(
            tr!("menu-view"),
            vec![
                item(tr!("menu-toggle-sidebar"), sel!(toggleSessionSidebar:)),
                item(tr!("sidebar-inbox"), sel!(showInbox:)),
                item(tr!("sidebar-projects"), sel!(showProjects:)),
                item(tr!("schedules-title"), sel!(showSchedules:)),
                Entry::Line,
                item(tr!("menu-toggle-changes"), sel!(toggleChanges:)),
                item(tr!("menu-toggle-pull"), sel!(togglePull:)),
                item(tr!("terminal-toggle"), sel!(toggleTerminal:)),
                Entry::Line,
                item(tr!("menu-go-to-message"), sel!(goToMessage:)),
                Entry::Line,
                item(tr!("menu-full-screen"), sel!(toggleFullScreen:)),
            ],
        ),
        session_entries(),
        Entry::Menu(
            tr!("operation-run-menu"),
            vec![
                item(tr!("operation-run"), sel!(runFirstOperation:)),
                Entry::List(tr!("operation-all"), List::Operations),
                Entry::List(tr!("operation-again"), List::RunsAgain),
                Entry::List(tr!("operation-quote-menu"), List::RunsToQuote),
                item(tr!("operation-stop-all"), sel!(stopOperations:)),
                Entry::Line,
                item(tr!("terminal-new"), sel!(newTerminal:)),
                Entry::Line,
                item(tr!("operation-edit"), sel!(editCommands:)),
            ],
        ),
        Entry::Menu(
            tr!("menu-window"),
            vec![
                item(tr!("menu-minimize"), sel!(performMiniaturize:)),
                item(tr!("menu-zoom"), sel!(performZoom:)),
            ],
        ),
        Entry::Menu(
            tr!("menu-help"),
            vec![
                item(tr!("menu-open-help", app = APP_NAME), sel!(openHelp:)),
                Entry::Line,
                item(tr!("menu-report"), sel!(reportProblem:)),
                item(tr!("menu-show-logs"), sel!(showLogs:)),
            ],
        ),
    ]
}

fn app_entries() -> Entry {
    Entry::Menu(
        APP_NAME.to_owned(),
        vec![
            item(
                tr!("menu-about", app = APP_NAME),
                sel!(orderFrontStandardAboutPanel:),
            ),
            item(tr!("menu-licenses"), sel!(openLicenses:)),
            Entry::Line,
            item(tr!("menu-settings"), sel!(openSettings:)),
            Entry::Line,
            item(tr!("menu-hide", app = APP_NAME), sel!(hide:)),
            item(tr!("menu-hide-others"), sel!(hideOtherApplications:)),
            item(tr!("menu-show-all"), sel!(unhideAllApplications:)),
            Entry::Line,
            item(tr!("menu-quit", app = APP_NAME), sel!(terminate:)),
        ],
    )
}

fn session_entries() -> Entry {
    Entry::Menu(
        tr!("menu-session"),
        vec![
            item(tr!("menu-next-waiting"), sel!(nextWaiting:)),
            item(tr!("menu-previous-session"), sel!(previousSession:)),
            item(tr!("menu-next-session"), sel!(nextSession:)),
            Entry::Menu(tr!("menu-select-session"), numbered_entries()),
            item(tr!("sidebar-pick-above"), sel!(pickAbove:)),
            item(tr!("sidebar-pick-below"), sel!(pickBelow:)),
            item(tr!("sidebar-picked-leave"), sel!(leavePicked:)),
            Entry::Line,
            item(tr!("approval-allow"), sel!(allowApproval:)),
            item(tr!("approval-deny"), sel!(denyApproval:)),
            item(tr!("menu-go-to-waiting"), sel!(goToWaiting:)),
            Entry::List(tr!("question-menu"), List::Question),
            Entry::Line,
            item(tr!("menu-stop"), sel!(stopSession:)),
            item(tr!("delegation-stop-menu"), sel!(stopErrand:)),
            item(tr!("delegation-continue-menu"), sel!(continueRequest:)),
            Entry::List(tr!("errand-show-menu"), List::Errands),
            item(tr!("menu-resume-queue"), sel!(resumeQueue:)),
            item(tr!("menu-send-next-queued"), sel!(sendNextQueued:)),
            item(tr!("chat-continue"), sel!(continueCutOff:)),
            item(tr!("limit-book"), sel!(resumeAfterLimit:)),
            item(tr!("limit-try-now"), sel!(tryAtLimit:)),
            item(tr!("limit-cancel"), sel!(declineResume:)),
            item(tr!("lost-renew"), sel!(renewConversation:)),
            item(tr!("attach-choose"), sel!(attachFiles:)),
            item(tr!("rewind-undo-menu"), sel!(undoStartingOver:)),
            item(tr!("rewind-leave-menu"), sel!(leaveRedo:)),
            Entry::Line,
            Entry::List(tr!("agent-title"), List::Agents),
            Entry::List(tr!("model-title"), List::Models),
            Entry::List(tr!("effort-title"), List::Efforts),
            Entry::Keys(tr!("effort-title"), sel!(chooseEffort:)),
            Entry::List(tr!("mode-title"), List::Modes),
            Entry::List(tr!("delegation-title"), List::Delegation),
            Entry::List(tr!("place-title"), List::Places),
            Entry::Line,
            item(tr!("menu-edit-bot"), sel!(editBot:)),
            item(tr!("menu-bot-memory"), sel!(showMemory:)),
            Entry::Line,
            item(tr!("publish-commit"), sel!(commitChanges:)),
            item(tr!("publish-push"), sel!(pushBranch:)),
            item(tr!("publish-create"), sel!(createPullRequest:)),
            item(tr!("publish-fix"), sel!(fixChecks:)),
            item(tr!("publish-conflicts"), sel!(resolveConflicts:)),
            item(tr!("publish-update"), sel!(updateBranch:)),
            item(tr!("publish-open"), sel!(openPullRequest:)),
            item(tr!("watch-menu"), sel!(watchPullRequest:)),
            item(tr!("watch-decline-menu"), sel!(declineWatch:)),
            item(tr!("watch-resume-menu"), sel!(resumeWatch:)),
            item(tr!("watch-retry-menu"), sel!(retryWatch:)),
            item(tr!("watch-auto-push"), sel!(pushAutomatically:)),
            Entry::Line,
            item(tr!("menu-rename-session"), sel!(renameSession:)),
            item(tr!("attention-mark-unread"), sel!(markUnread:)),
            item(tr!("attention-archive"), sel!(archiveSession:)),
            item(tr!("attention-keep-menu"), sel!(keepInList:)),
            Entry::Menu(
                tr!("attention-snooze"),
                vec![
                    item(tr!("attention-snooze-hour"), sel!(snoozeForHour:)),
                    item(tr!("attention-snooze-tomorrow"), sel!(snoozeUntilTomorrow:)),
                    item(tr!("attention-snooze-week"), sel!(snoozeUntilNextWeek:)),
                    item(tr!("attention-snooze-choose"), sel!(snoozeUntilChosen:)),
                    Entry::Line,
                    item(tr!("attention-snooze-end"), sel!(endSnooze:)),
                ],
            ),
            Entry::Line,
            item(tr!("sidebar-copy-folder"), sel!(copyFolder:)),
            item(tr!("sidebar-reveal"), sel!(revealSession:)),
            Entry::Line,
            item(tr!("menu-delete-session"), sel!(deleteSession:)),
        ],
    )
}

fn numbered_entries() -> Vec<Entry> {
    let entry = |number| {
        let title = tr!("menu-session-at", number = number);
        Entry::Command(title, Command::SessionAt(number))
    };
    (1..=NUMBERED).map(entry).collect()
}

fn item(title: String, action: Sel) -> Entry {
    Entry::Item(title, action)
}

#[cfg(test)]
mod tests {
    use objc2::ClassType as _;

    use super::*;
    use crate::app::AppDelegate;

    #[test]
    fn each_action_is_answered_and_for_one_command() {
        let commands = commands();
        for (index, (action, command)) in commands.iter().enumerate() {
            let is_answered = AppDelegate::class().instance_method(*action).is_some();
            assert!(is_answered, "{action}");
            let mut before = commands[..index].iter();
            assert!(
                !before.any(|(other, that)| other == action || that == command),
                "{action}"
            );
        }
    }

    fn done(entries: Vec<Entry>) -> Vec<Does> {
        let of = |entry| match entry {
            Entry::Item(_, action) | Entry::Keys(_, action) => does(action).into_iter().collect(),
            Entry::Command(_, command) => vec![Does::Command(command)],
            Entry::Menu(_, entries) => done(entries),
            Entry::Line | Entry::List(..) => Vec::new(),
        };
        entries.into_iter().flat_map(of).collect()
    }

    #[test]
    fn every_shortcut_of_a_menu_is_in_the_menu_bar_once() {
        let mut done = done(bar());
        // It is there while the host is shared.
        done.extend(does(sel!(quitAndStop:)));
        for of_menu in shortcuts::of_menus() {
            let count = done.iter().filter(|it| *it == of_menu).count();
            assert_eq!(count, 1, "{of_menu:?}");
        }
    }

    #[test]
    fn what_is_asked_and_what_makes_work_public_have_no_keys() {
        for (action, command) in commands() {
            if matches!(command, Command::Allow | Command::Deny | Command::Take(_)) {
                assert_eq!(shortcuts::strokes(&Does::Command(command)), [], "{action}");
            }
        }
    }
}
