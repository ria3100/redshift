// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The menu bar, which lists every action. Commands of the app are answered by the app delegate,
//! at the end of the responder chain.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly as _, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuDelegate, NSMenuItem};
use objc2_foundation::NSString;
use redshift_i18n::tr;
use redshift_protocol::contract::{SnoozeUntil, Step};
use redshift_screen::menus::Command;

use crate::app::APP_NAME;
use crate::cocoa::menu_item;
use crate::shortcuts::{self, Does, Standard};
use crate::updates;

thread_local! {
    /// The item of macOS that is hidden, and the key it had.
    static RIVAL: RefCell<Option<(Retained<NSMenuItem>, Retained<NSString>)>> =
        const { RefCell::new(None) };
}

/// What the items are for, by the action that each sends. Without those of the list of commands to
/// run, which name theirs.
fn commands() -> [(Sel, Command); 56] {
    [
        (sel!(openSettings:), Command::OpenSettings),
        (sel!(quitAndStop:), Command::QuitAndStop),
        (sel!(openLicenses:), Command::OpenLicenses),
        (sel!(newSession:), Command::NewSession),
        (sel!(newSessionInFolder:), Command::NewSessionInFolder),
        (sel!(newSchedule:), Command::NewSchedule),
        (sel!(showSessions:), Command::ShowSessions),
        (sel!(showSchedules:), Command::ShowSchedules),
        (sel!(addProject:), Command::AddProject),
        (sel!(nextWaiting:), Command::NextWaiting),
        (sel!(findInChat:), Command::FindInChat),
        (sel!(findNextInChat:), Command::FindNext),
        (sel!(findPreviousInChat:), Command::FindPrevious),
        (sel!(allowApproval:), Command::Allow),
        (sel!(denyApproval:), Command::Deny),
        (sel!(goToWaiting:), Command::GoToWaiting),
        (sel!(nextSession:), Command::NextSession),
        (sel!(previousSession:), Command::PreviousSession),
        (sel!(stopSession:), Command::Stop),
        (sel!(resumeQueue:), Command::ResumeQueue),
        (sel!(resumeAfterLimit:), Command::ResumeAfterLimit),
        (sel!(tryAtLimit:), Command::TryAtLimit),
        (sel!(continueCutOff:), Command::ContinueCutOff),
        (sel!(stopWorker:), Command::StopWorker),
        (sel!(continueRequest:), Command::ContinueRequest),
        (sel!(renewConversation:), Command::RenewConversation),
        (sel!(undoStartingOver:), Command::UndoStartingOver),
        (sel!(attachFiles:), Command::AttachFiles),
        (sel!(commitChanges:), Command::Take(Step::Commit)),
        (sel!(pushBranch:), Command::Take(Step::Push)),
        (sel!(createPullRequest:), Command::Take(Step::CreatePull)),
        (sel!(fixChecks:), Command::Take(Step::FixChecks)),
        (
            sel!(resolveConflicts:),
            Command::Take(Step::ResolveConflicts),
        ),
        (sel!(openPullRequest:), Command::OpenPull),
        (sel!(watchPullRequest:), Command::WatchPull),
        (sel!(resumeWatch:), Command::ResumeWatch),
        (sel!(retryWatch:), Command::RetryWatch),
        (sel!(pushAutomatically:), Command::PushAutomatically),
        (sel!(deleteSession:), Command::Delete),
        (sel!(renameSession:), Command::Rename),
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
        (sel!(toggleTerminal:), Command::ToggleTerminal),
        (sel!(runFirstOperation:), Command::RunFirstOperation),
        (sel!(newTerminal:), Command::NewTerminal),
        (sel!(stopOperations:), Command::StopOperations),
        (sel!(editCommands:), Command::EditCommands),
    ]
}

/// `None` for an item that macOS answers, or Sparkle.
pub(crate) fn command_of(item: &NSMenuItem) -> Option<Command> {
    let action = item.action()?;
    if action == sel!(runOperation:) {
        let id = item.representedObject()?.downcast::<NSString>().ok()?;
        return Some(Command::RunOperation(id.to_string()));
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
            add(mtm, &menu, &tr!("menu-quit-all"), sel!(quitAndStop:));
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
    Line,
    Menu(String, Vec<Self>),
    /// The list of commands to run.
    Operations(String),
}

/// `lister` fills the menu of operations each time it opens.
pub(crate) fn build(
    mtm: MainThreadMarker,
    lister: &ProtocolObject<dyn NSMenuDelegate>,
) -> Retained<NSMenu> {
    let main = menu(mtm, "", bar(), lister);
    let at = |place: isize| main.itemAtIndex(place)?.submenu();
    if let (Some(app), Some(updates)) = (at(0), updates::command(mtm)) {
        app.insertItem_atIndex(&updates, 1);
    }
    let window = at(main.numberOfItems() - 1);
    NSApplication::sharedApplication(mtm).setWindowsMenu(window.as_deref());
    main
}

fn menu(
    mtm: MainThreadMarker,
    title: &str,
    entries: Vec<Entry>,
    lister: &ProtocolObject<dyn NSMenuDelegate>,
) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    let hold = |title: &str, held: &NSMenu| {
        let holder = menu_item(mtm, title, None, "");
        holder.setSubmenu(Some(held));
        menu.addItem(&holder);
    };
    for entry in entries {
        match entry {
            Entry::Item(title, action) => add(mtm, &menu, &title, action),
            Entry::Line => menu.addItem(&NSMenuItem::separatorItem(mtm)),
            Entry::Menu(title, entries) => {
                hold(&title, &self::menu(mtm, &title, entries, lister));
            }
            Entry::Operations(title) => {
                let list = self::menu(mtm, &title, Vec::new(), lister);
                list.setDelegate(Some(lister));
                hold(&title, &list);
            }
        }
    }
    menu
}

/// Adds an item with its keys, and a hidden one for each further way to press it.
fn add(mtm: MainThreadMarker, menu: &NSMenu, title: &str, action: Sel) {
    let strokes = does(action).map_or(&[][..], |does| shortcuts::strokes(&does));
    if strokes.is_empty() {
        menu.addItem(&menu_item(mtm, title, Some(action), ""));
    }
    for (place, stroke) in strokes.iter().enumerate() {
        let item = menu_item(mtm, title, Some(action), stroke.key);
        item.setKeyEquivalentModifierMask(stroke.held);
        if place > 0 {
            item.setHidden(true);
            item.setAllowsKeyEquivalentWhenHidden(true);
        }
        menu.addItem(&item);
    }
}

/// The menus from left to right.
fn bar() -> Vec<Entry> {
    vec![
        app_entries(),
        Entry::Menu(
            tr!("menu-file"),
            vec![
                item(tr!("menu-new-session"), sel!(newSession:)),
                item(tr!("menu-new-session-in-folder"), sel!(newSessionInFolder:)),
                item(tr!("menu-add-project"), sel!(addProject:)),
                item(tr!("schedules-menu-new"), sel!(newSchedule:)),
                Entry::Line,
                item(tr!("menu-close-window"), sel!(performClose:)),
            ],
        ),
        Entry::Menu(
            tr!("menu-edit"),
            vec![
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
                item(tr!("sidebar-sessions"), sel!(showSessions:)),
                item(tr!("schedules-title"), sel!(showSchedules:)),
                Entry::Line,
                item(tr!("menu-toggle-changes"), sel!(toggleChanges:)),
                item(tr!("terminal-toggle"), sel!(toggleTerminal:)),
                item(tr!("menu-full-screen"), sel!(toggleFullScreen:)),
            ],
        ),
        session_entries(),
        Entry::Menu(
            tr!("operation-run-menu"),
            vec![
                item(tr!("operation-run"), sel!(runFirstOperation:)),
                Entry::Operations(tr!("operation-all")),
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
            Entry::Line,
            item(tr!("approval-allow"), sel!(allowApproval:)),
            item(tr!("approval-deny"), sel!(denyApproval:)),
            item(tr!("menu-go-to-waiting"), sel!(goToWaiting:)),
            Entry::Line,
            item(tr!("menu-stop"), sel!(stopSession:)),
            item(tr!("delegation-stop-menu"), sel!(stopWorker:)),
            item(tr!("delegation-continue-menu"), sel!(continueRequest:)),
            item(tr!("menu-resume-queue"), sel!(resumeQueue:)),
            item(tr!("chat-continue"), sel!(continueCutOff:)),
            item(tr!("limit-book"), sel!(resumeAfterLimit:)),
            item(tr!("limit-try-now"), sel!(tryAtLimit:)),
            item(tr!("lost-renew"), sel!(renewConversation:)),
            item(tr!("attach-choose"), sel!(attachFiles:)),
            item(tr!("rewind-undo-menu"), sel!(undoStartingOver:)),
            Entry::Line,
            item(tr!("publish-commit"), sel!(commitChanges:)),
            item(tr!("publish-push"), sel!(pushBranch:)),
            item(tr!("publish-create"), sel!(createPullRequest:)),
            item(tr!("publish-fix"), sel!(fixChecks:)),
            item(tr!("publish-conflicts"), sel!(resolveConflicts:)),
            item(tr!("publish-open"), sel!(openPullRequest:)),
            item(tr!("watch-menu"), sel!(watchPullRequest:)),
            item(tr!("watch-resume-menu"), sel!(resumeWatch:)),
            item(tr!("watch-retry-menu"), sel!(retryWatch:)),
            item(tr!("watch-auto-push"), sel!(pushAutomatically:)),
            Entry::Line,
            item(tr!("menu-rename-session"), sel!(renameSession:)),
            item(tr!("attention-mark-unread"), sel!(markUnread:)),
            item(tr!("attention-archive"), sel!(archiveSession:)),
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

    fn actions(entries: Vec<Entry>) -> Vec<Sel> {
        let of = |entry| match entry {
            Entry::Item(_, action) => vec![action],
            Entry::Menu(_, entries) => actions(entries),
            Entry::Line | Entry::Operations(_) => Vec::new(),
        };
        entries.into_iter().flat_map(of).collect()
    }

    #[test]
    fn every_shortcut_of_a_menu_is_in_the_menu_bar_once() {
        let mut actions = actions(bar());
        // It is there while the host is shared.
        actions.push(sel!(quitAndStop:));
        let done: Vec<_> = actions.into_iter().filter_map(does).collect();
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
