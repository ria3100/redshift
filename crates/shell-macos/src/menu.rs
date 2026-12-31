// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The menu bar, which lists every action. Commands of the app are answered by the app delegate,
//! at the end of the responder chain.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly as _, sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuDelegate, NSMenuItem};
use objc2_foundation::NSString;
use redshift_i18n::tr;
use redshift_protocol::contract::{SnoozeUntil, Step};
use redshift_screen::menus::Command;

use crate::app::APP_NAME;
use crate::cocoa::menu_item;
use crate::updates;

const COMMAND_SHIFT: NSEventModifierFlags =
    NSEventModifierFlags(NSEventModifierFlags::Command.0 | NSEventModifierFlags::Shift.0);
const COMMAND_OPTION: NSEventModifierFlags =
    NSEventModifierFlags(NSEventModifierFlags::Command.0 | NSEventModifierFlags::Option.0);
const COMMAND_CONTROL: NSEventModifierFlags =
    NSEventModifierFlags(NSEventModifierFlags::Command.0 | NSEventModifierFlags::Control.0);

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
    let mut commands = commands().into_iter();
    commands.find_map(|(sent, command)| (sent == action).then_some(command))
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
            let item = menu_item(mtm, &tr!("menu-quit-all"), Some(sel!(quitAndStop:)), "q");
            item.setKeyEquivalentModifierMask(COMMAND_OPTION);
            menu.addItem(&item);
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

/// `lister` fills the menu of operations each time it opens.
pub(crate) fn build(
    mtm: MainThreadMarker,
    lister: &ProtocolObject<dyn NSMenuDelegate>,
) -> Retained<NSMenu> {
    let item = |title: &str, action: Sel, key: &str| menu_item(mtm, title, Some(action), key);
    let with = |item: Retained<NSMenuItem>, modifiers: NSEventModifierFlags| {
        item.setKeyEquivalentModifierMask(modifiers);
        item
    };
    let line = || NSMenuItem::separatorItem(mtm);

    let app = submenu(
        mtm,
        APP_NAME,
        &[
            item(
                &tr!("menu-about", app = APP_NAME),
                sel!(orderFrontStandardAboutPanel:),
                "",
            ),
            item(&tr!("menu-licenses"), sel!(openLicenses:), ""),
            line(),
            item(&tr!("menu-settings"), sel!(openSettings:), ","),
            line(),
            item(&tr!("menu-hide", app = APP_NAME), sel!(hide:), "h"),
            with(
                item(&tr!("menu-hide-others"), sel!(hideOtherApplications:), "h"),
                COMMAND_OPTION,
            ),
            item(&tr!("menu-show-all"), sel!(unhideAllApplications:), ""),
            line(),
            item(&tr!("menu-quit", app = APP_NAME), sel!(terminate:), "q"),
        ],
    );
    if let (Some(menu), Some(updates)) = (app.submenu(), updates::command(mtm)) {
        menu.insertItem_atIndex(&updates, 1);
    }
    let file = submenu(
        mtm,
        &tr!("menu-file"),
        &[
            item(&tr!("menu-new-session"), sel!(newSession:), "n"),
            with(
                item(
                    &tr!("menu-new-session-in-folder"),
                    sel!(newSessionInFolder:),
                    "n",
                ),
                COMMAND_SHIFT,
            ),
            item(&tr!("menu-add-project"), sel!(addProject:), "o"),
            item(&tr!("schedules-menu-new"), sel!(newSchedule:), ""),
            line(),
            item(&tr!("menu-close-window"), sel!(performClose:), "w"),
        ],
    );
    let edit = submenu(
        mtm,
        &tr!("menu-edit"),
        &[
            item(&tr!("menu-undo"), sel!(undo:), "z"),
            with(item(&tr!("menu-redo"), sel!(redo:), "z"), COMMAND_SHIFT),
            line(),
            item(&tr!("menu-cut"), sel!(cut:), "x"),
            item(&tr!("menu-copy"), sel!(copy:), "c"),
            item(&tr!("menu-paste"), sel!(pasteAsPlainText:), "v"),
            item(&tr!("menu-select-all"), sel!(selectAll:), "a"),
            item(&tr!("terminal-quote"), sel!(quoteSelection:), ""),
            line(),
            item(&tr!("menu-find"), sel!(findInChat:), "f"),
            item(&tr!("menu-find-next"), sel!(findNextInChat:), "g"),
            with(
                item(&tr!("menu-find-previous"), sel!(findPreviousInChat:), "g"),
                COMMAND_SHIFT,
            ),
        ],
    );
    let session = session_menu(mtm);
    let run = run_menu(mtm, lister);
    let view = view_menu(mtm);
    let window = submenu(
        mtm,
        &tr!("menu-window"),
        &[
            item(&tr!("menu-minimize"), sel!(performMiniaturize:), "m"),
            item(&tr!("menu-zoom"), sel!(performZoom:), ""),
        ],
    );
    let main = NSMenu::new(mtm);
    for menu in [&app, &file, &edit, &view, &session, &run, &window] {
        main.addItem(menu);
    }
    NSApplication::sharedApplication(mtm).setWindowsMenu(window.submenu().as_deref());
    main
}

fn view_menu(mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = |title: &str, action: Sel, key: &str| menu_item(mtm, title, Some(action), key);
    let with = |item: Retained<NSMenuItem>, modifiers: NSEventModifierFlags| {
        item.setKeyEquivalentModifierMask(modifiers);
        item
    };
    // A second key, by its character: where it is differs between keyboards.
    let terminal = with(
        item(&tr!("terminal-toggle"), sel!(toggleTerminal:), "`"),
        NSEventModifierFlags::Control,
    );
    terminal.setHidden(true);
    terminal.setAllowsKeyEquivalentWhenHidden(true);
    submenu(
        mtm,
        &tr!("menu-view"),
        &[
            with(
                item(
                    &tr!("menu-toggle-sidebar"),
                    sel!(toggleSessionSidebar:),
                    "s",
                ),
                COMMAND_CONTROL,
            ),
            item(&tr!("sidebar-sessions"), sel!(showSessions:), ""),
            item(&tr!("schedules-title"), sel!(showSchedules:), ""),
            NSMenuItem::separatorItem(mtm),
            item(&tr!("menu-toggle-changes"), sel!(toggleChanges:), "d"),
            with(
                item(&tr!("terminal-toggle"), sel!(toggleTerminal:), "d"),
                COMMAND_SHIFT,
            ),
            terminal,
            with(
                item(&tr!("menu-full-screen"), sel!(toggleFullScreen:), "f"),
                COMMAND_CONTROL,
            ),
        ],
    )
}

fn run_menu(
    mtm: MainThreadMarker,
    lister: &ProtocolObject<dyn NSMenuDelegate>,
) -> Retained<NSMenuItem> {
    let item = |title: &str, action: Sel, key: &str| menu_item(mtm, title, Some(action), key);
    let stop = item(&tr!("operation-stop-all"), sel!(stopOperations:), "r");
    stop.setKeyEquivalentModifierMask(COMMAND_OPTION);
    let list = submenu(mtm, &tr!("operation-all"), &[]);
    if let Some(menu) = list.submenu() {
        menu.setDelegate(Some(lister));
    }
    submenu(
        mtm,
        &tr!("operation-run-menu"),
        &[
            item(&tr!("operation-run"), sel!(runFirstOperation:), "r"),
            list,
            stop,
            NSMenuItem::separatorItem(mtm),
            item(&tr!("terminal-new"), sel!(newTerminal:), ""),
            NSMenuItem::separatorItem(mtm),
            item(&tr!("operation-edit"), sel!(editCommands:), ""),
        ],
    )
}

fn session_menu(mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = |title: &str, action: Sel, key: &str| menu_item(mtm, title, Some(action), key);
    let line = || NSMenuItem::separatorItem(mtm);
    submenu(
        mtm,
        &tr!("menu-session"),
        &[
            item(&tr!("menu-next-waiting"), sel!(nextWaiting:), "j"),
            // What ⇧[ and ⇧] type: AppKit finds no item by the bracket and Shift.
            item(&tr!("menu-previous-session"), sel!(previousSession:), "{"),
            item(&tr!("menu-next-session"), sel!(nextSession:), "}"),
            line(),
            // No keys: what is allowed is to be read before.
            item(&tr!("approval-allow"), sel!(allowApproval:), ""),
            item(&tr!("approval-deny"), sel!(denyApproval:), ""),
            item(&tr!("menu-go-to-waiting"), sel!(goToWaiting:), ""),
            line(),
            item(&tr!("menu-stop"), sel!(stopSession:), "."),
            item(&tr!("delegation-stop-menu"), sel!(stopWorker:), ""),
            item(&tr!("delegation-continue-menu"), sel!(continueRequest:), ""),
            item(&tr!("menu-resume-queue"), sel!(resumeQueue:), ""),
            item(&tr!("chat-continue"), sel!(continueCutOff:), ""),
            item(&tr!("limit-book"), sel!(resumeAfterLimit:), ""),
            item(&tr!("limit-try-now"), sel!(tryAtLimit:), ""),
            item(&tr!("lost-renew"), sel!(renewConversation:), ""),
            item(&tr!("attach-choose"), sel!(attachFiles:), ""),
            item(&tr!("rewind-undo-menu"), sel!(undoStartingOver:), ""),
            line(),
            // No keys: these make work public.
            item(&tr!("publish-commit"), sel!(commitChanges:), ""),
            item(&tr!("publish-push"), sel!(pushBranch:), ""),
            item(&tr!("publish-create"), sel!(createPullRequest:), ""),
            item(&tr!("publish-fix"), sel!(fixChecks:), ""),
            item(&tr!("publish-conflicts"), sel!(resolveConflicts:), ""),
            item(&tr!("publish-open"), sel!(openPullRequest:), ""),
            item(&tr!("watch-menu"), sel!(watchPullRequest:), ""),
            item(&tr!("watch-resume-menu"), sel!(resumeWatch:), ""),
            item(&tr!("watch-retry-menu"), sel!(retryWatch:), ""),
            item(&tr!("watch-auto-push"), sel!(pushAutomatically:), ""),
            line(),
            item(&tr!("menu-rename-session"), sel!(renameSession:), ""),
            item(&tr!("attention-mark-unread"), sel!(markUnread:), ""),
            item(&tr!("attention-archive"), sel!(archiveSession:), ""),
            submenu(
                mtm,
                &tr!("attention-snooze"),
                &[
                    item(&tr!("attention-snooze-hour"), sel!(snoozeForHour:), ""),
                    item(
                        &tr!("attention-snooze-tomorrow"),
                        sel!(snoozeUntilTomorrow:),
                        "",
                    ),
                    item(
                        &tr!("attention-snooze-week"),
                        sel!(snoozeUntilNextWeek:),
                        "",
                    ),
                    item(
                        &tr!("attention-snooze-choose"),
                        sel!(snoozeUntilChosen:),
                        "",
                    ),
                    line(),
                    item(&tr!("attention-snooze-end"), sel!(endSnooze:), ""),
                ],
            ),
            line(),
            item(&tr!("sidebar-copy-folder"), sel!(copyFolder:), ""),
            item(&tr!("sidebar-reveal"), sel!(revealSession:), ""),
            line(),
            item(&tr!("menu-delete-session"), sel!(deleteSession:), ""),
        ],
    )
}

fn submenu(
    mtm: MainThreadMarker,
    title: &str,
    items: &[Retained<NSMenuItem>],
) -> Retained<NSMenuItem> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    for item in items {
        menu.addItem(item);
    }
    let holder = menu_item(mtm, title, None, "");
    holder.setSubmenu(Some(&menu));
    holder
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
}
