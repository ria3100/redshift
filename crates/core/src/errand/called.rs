// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the agent calls the bots that the user pointed at. Two can have one name, as one of the
//! user's own and one of the project, so each is called by a name that no other ever had in the
//! conversation. Which one the agent means is never guessed.

use std::fmt::Write as _;

use super::{Helper, MAX_ROLE, Mention, one_line};
use crate::bot::same_name;
use crate::schedule::BotRef;
use crate::timeline::Item;

/// The bots that the user pointed at in a conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Called<'a> {
    bots: Vec<Known<'a>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Known<'a> {
    /// As the user pointed at it the last time.
    helper: &'a Helper,
    addition: Addition,
    /// All that it was ever called, and that the agent could take for that.
    names: Vec<String>,
}

/// What follows the name of a bot, to tell it from others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Addition {
    None,
    /// Whose it is.
    Origin,
    /// A folder is one bot's only, and has no parenthesis in its name.
    Folder,
}

impl Known<'_> {
    fn name(&self) -> String {
        self.name_with(self.addition)
    }

    fn name_with(&self, addition: Addition) -> String {
        let name = one_line(&self.helper.name);
        let (origin, folder) = match &self.helper.bot {
            BotRef::Own(folder) => ("user", folder),
            BotRef::Project(folder) => ("project", folder),
        };
        match addition {
            Addition::None => name,
            Addition::Origin => format!("{name} ({origin})"),
            Addition::Folder => format!("{name} ({origin}, {folder})"),
        }
    }

    fn was_called(&self, name: &str) -> bool {
        self.names.iter().any(|known| same_name(known, name))
    }

    fn note_names(&mut self) {
        for addition in [Addition::None, Addition::Origin, Addition::Folder] {
            let name = self.name_with(addition);
            if addition <= self.addition && !self.names.contains(&name) {
                self.names.push(name);
            }
        }
    }
}

impl<'a> Called<'a> {
    pub fn in_items(items: &'a [Item]) -> Self {
        let mut called = Self::default();
        for item in items {
            if let Item::User { mentions, .. } = item
                && !mentions.is_empty()
            {
                called.add(mentions);
            }
        }
        called
    }

    /// Those of one more message.
    fn add(&mut self, mentions: &'a [Mention]) {
        for Mention { helper, .. } in mentions {
            let mut bots = self.bots.iter_mut();
            if let Some(known) = bots.find(|known| known.helper.bot == helper.bot) {
                known.helper = helper;
            } else {
                self.bots.push(Known {
                    helper,
                    addition: Addition::None,
                    names: Vec::new(),
                });
            }
        }
        self.bots.iter_mut().for_each(Known::note_names);
        while self.tell_apart() {
            self.bots.iter_mut().for_each(Known::note_names);
        }
    }

    /// Adds to the names that could mean another bot too. Returns whether there were any.
    fn tell_apart(&mut self) -> bool {
        let names: Vec<String> = self.bots.iter().map(Known::name).collect();
        let is_shared = |at: usize| {
            let mut others = self.bots.iter().zip(&names).enumerate();
            others.any(|(other, (known, name))| {
                other != at && (same_name(name, &names[at]) || known.was_called(&names[at]))
            })
        };
        let shared: Vec<bool> = (0..names.len()).map(is_shared).collect();
        let mut has_changed = false;
        for (known, _) in self.bots.iter_mut().zip(shared).filter(|(_, is)| *is) {
            let more = match known.addition {
                Addition::None => Addition::Origin,
                Addition::Origin | Addition::Folder => Addition::Folder,
            };
            has_changed |= more != known.addition;
            known.addition = more;
        }
        has_changed
    }

    fn known(&self, bot: &BotRef) -> Option<&Known<'a>> {
        self.bots.iter().find(|known| known.helper.bot == *bot)
    }

    /// Whether the user also pointed at another bot of that name.
    pub fn shares_name(&self, helper: &Helper) -> bool {
        self.bots.iter().any(|Known { helper: other, .. }| {
            other.bot != helper.bot && same_name(&other.name, &helper.name)
        })
    }

    /// The bot that the agent means by `name`, or why it is none, for the agent.
    pub fn find(&self, name: &str) -> Result<&'a Helper, String> {
        let name = one_line(name.trim().trim_start_matches('@'));
        let fits: Vec<&Known<'_>> = (self.bots.iter())
            .filter(|known| known.was_called(&name))
            .collect();
        match fits[..] {
            [only] => Ok(only.helper),
            [] if self.bots.is_empty() => Err(format!(
                "The user pointed at no bot with @ in this conversation, so \"{name}\" cannot be \
                 used."
            )),
            [] => Err(format!(
                "The user pointed at no bot called \"{name}\" with @ in this conversation, so it \
                 cannot be used. They pointed at: {}.",
                quoted(&self.bots.iter().collect::<Vec<_>>(), ", ")
            )),
            _ => Err(format!(
                "\"{name}\" can mean more than one bot. Use the whole name: {}.",
                quoted(&fits, " or ")
            )),
        }
    }

    /// What the agent gets for `text`: the bots that are marked in it by the names it calls them.
    pub fn told(&self, text: &str, mentions: &[Mention]) -> String {
        let mut told = String::with_capacity(text.len());
        let mut rest = text;
        // UTF-16 units before `rest`.
        let mut before = 0;
        for Mention { at, helper } in mentions {
            let (Some(known), Some(units)) = (self.known(&helper.bot), at.checked_sub(before))
            else {
                continue;
            };
            let marked = split_at_units(rest, units).and_then(|(between, marked)| {
                let after = marked.strip_prefix('@')?.strip_prefix(&*helper.name)?;
                Some((between, after))
            });
            let Some((between, after)) = marked else {
                continue;
            };
            let _ = write!(told, "{between}@{}", known.name());
            before = at + 1 + helper.name.encode_utf16().count();
            rest = after;
        }
        told.push_str(rest);
        told
    }

    /// What the agent hears with a message that has `mentions`: what it calls each bot, and what that
    /// is for by `role`. `before` has those of the messages before it.
    pub fn introduction(
        &self,
        mentions: &[Mention],
        before: &Called<'_>,
        role: impl Fn(&BotRef) -> String,
    ) -> Option<String> {
        let mut bots: Vec<&Known<'_>> = Vec::new();
        for known in mentions.iter().filter_map(|it| self.known(&it.helper.bot)) {
            if !bots.iter().any(|bot| bot.helper.bot == known.helper.bot) {
                bots.push(known);
            }
        }
        if bots.is_empty() {
            return None;
        }
        let mut text = String::from(
            "The user pointed at bots with @ in the message below. If it wants something from one, \
             use the `ask_bot` tool with the bot's name:",
        );
        for known in &bots {
            let _ = write!(text, "\n- \"{}\"", known.name());
            let role = one_line(&role(&known.helper.bot));
            let role: String = role.chars().take(MAX_ROLE).collect();
            if !role.is_empty() {
                let _ = write!(text, ": {role}");
            }
        }
        if bots.iter().any(|known| known.addition != Addition::None) {
            text.push_str(
                "\nOther bots have the same name, so use the whole name. \"(user)\" is one of the \
                 user's own, \"(project)\" comes with this repository.",
            );
        }
        for known in &self.bots {
            let old = before.known(&known.helper.bot).map(Known::name);
            if let Some(old) = old.filter(|old| *old != known.name()) {
                let _ = write!(text, "\n\"{}\" was called \"{old}\" before.", known.name());
            }
        }
        Some(text)
    }
}

fn quoted(bots: &[&Known<'_>], between: &str) -> String {
    let names = bots.iter().map(|known| format!("\"{}\"", known.name()));
    names.collect::<Vec<_>>().join(between)
}

/// `None` if `text` is shorter, or a character goes across.
fn split_at_units(text: &str, units: usize) -> Option<(&str, &str)> {
    let mut left = units;
    for (at, c) in text.char_indices() {
        if left == 0 {
            return Some(text.split_at(at));
        }
        left = left.checked_sub(c.len_utf16())?;
    }
    (left == 0).then_some((text, ""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Look;

    fn helper(bot: BotRef, name: &str) -> Helper {
        Helper {
            bot,
            name: name.into(),
            look: Look::default(),
        }
    }

    fn own(folder: &str, name: &str) -> Helper {
        helper(BotRef::Own(folder.into()), name)
    }

    fn theirs(folder: &str, name: &str) -> Helper {
        helper(BotRef::Project(folder.into()), name)
    }

    /// A message in which each `{}` is one of `helpers`.
    fn said(text: &str, helpers: &[&Helper]) -> Item {
        let mut parts = text.split("{}");
        let mut text = parts.next().unwrap().to_owned();
        let mut mentions = Vec::new();
        for (helper, part) in helpers.iter().zip(parts) {
            mentions.push(Mention {
                at: text.encode_utf16().count(),
                helper: (*helper).clone(),
            });
            let _ = write!(text, "@{}{part}", helper.name);
        }
        Item::User {
            text,
            mentions,
            attachments: Vec::new(),
            quotes: None,
            point: None,
        }
    }

    fn names(items: &[Item]) -> Vec<String> {
        Called::in_items(items)
            .bots
            .iter()
            .map(Known::name)
            .collect()
    }

    fn found(items: &[Item], name: &str) -> Option<BotRef> {
        let helper = Called::in_items(items).find(name).ok()?;
        Some(helper.bot.clone())
    }

    /// What the agent gets for the last message.
    fn told(items: &[Item]) -> String {
        let Some(Item::User { text, mentions, .. }) = items.last() else {
            panic!("there is no message");
        };
        Called::in_items(items).told(text, mentions)
    }

    fn introduced(items: &[Item]) -> Option<String> {
        let (last, before) = items.split_last()?;
        let Item::User { mentions, .. } = last else {
            return None;
        };
        let role = |bot: &BotRef| match bot {
            BotRef::Own(_) => "Finds\nbugs.".to_owned(),
            BotRef::Project(_) => String::new(),
        };
        let called = Called::in_items(items);
        called.introduction(mentions, &Called::in_items(before), role)
    }

    #[test]
    fn a_bot_goes_by_its_name_unless_another_has_it() {
        let (mine, other, project) = (own("r", "Review"), own("l", "Lint"), theirs("r", "review"));
        let one = [said("{} {}", &[&mine, &other])];
        assert_eq!(names(&one), ["Review", "Lint"]);
        assert_eq!(told(&one), "@Review @Lint");
        let two = [said("{} {} {}", &[&mine, &other, &project])];
        assert_eq!(names(&two), ["Review (user)", "Lint", "review (project)"]);
        let twins = [said("{} {}", &[&mine, &own("r-2", "Review")])];
        assert_eq!(names(&twins), ["Review (user, r)", "Review (user, r-2)"]);
        assert_eq!(found(&twins, "Review (user)"), None, "it is both");
    }

    #[test]
    fn names_do_not_depend_on_who_came_first() {
        let (mine, project) = (own("r", "Review"), theirs("r", "Review"));
        for order in [[&mine, &project], [&project, &mine]] {
            let apart = order.map(|helper| said("{}", &[helper]));
            for items in [&apart[..], &[said("{} {}", &order)]] {
                assert_eq!(found(items, "Review (user)"), Some(mine.bot.clone()));
                assert_eq!(found(items, "@Review (project)"), Some(project.bot.clone()));
            }
        }
    }

    #[test]
    fn a_name_that_two_have_means_neither() {
        let (mine, project) = (own("r", "レビュー"), theirs("r", "レビュー"));
        let mut items = vec![said("{}", &[&mine])];
        assert_eq!(found(&items, " @レビュー "), Some(mine.bot.clone()));
        items.push(said("{}", &[&project]));
        let called = Called::in_items(&items);
        assert_eq!(
            called.find("レビュー").unwrap_err(),
            "\"レビュー\" can mean more than one bot. Use the whole name: \"レビュー (user)\" or \
             \"レビュー (project)\"."
        );
        let none = called.find("Lint").unwrap_err();
        assert!(none.ends_with("They pointed at: \"レビュー (user)\", \"レビュー (project)\"."));
        assert!(Called::default().find("Lint").is_err());
    }

    #[test]
    fn a_bot_that_is_really_called_so_is_not_taken_for_another() {
        let (mine, project) = (own("r", "レビュー"), theirs("r", "レビュー"));
        let literal = own("x", "レビュー (project)");
        let mut items = vec![said("{} {}", &[&mine, &project])];
        assert_eq!(
            found(&items, "レビュー (project)"),
            Some(project.bot.clone())
        );
        items.push(said("{}", &[&literal]));
        assert_eq!(
            names(&items),
            [
                "レビュー (user)",
                "レビュー (project, r)",
                "レビュー (project) (user)"
            ]
        );
        assert_eq!(found(&items, "レビュー (project)"), None, "it was both");
        for (name, bot) in names(&items).iter().zip([&mine, &project, &literal]) {
            assert_eq!(found(&items, name), Some(bot.bot.clone()), "{name}");
        }
        let first = [said("{}", &[&literal]), said("{} {}", &[&mine, &project])];
        assert_eq!(found(&first, "レビュー (project)"), None);
    }

    #[test]
    fn what_the_user_wrote_after_a_name_means_no_other_bot() {
        let (mine, project) = (own("r", "レビュー"), theirs("r", "レビュー"));
        let text = "{} (project) と @レビュー (project) と レビュー (project)";
        let one = [said(text, &[&mine])];
        assert_eq!(
            told(&one),
            "@レビュー (project) と @レビュー (project) と レビュー (project)"
        );
        assert_eq!(found(&one, "レビュー (project)"), None);
        let both = [said("{}", &[&project]), said(text, &[&mine])];
        assert_eq!(
            told(&both),
            "@レビュー (user) (project) と @レビュー (project) と レビュー (project)"
        );
        let introduced = introduced(&both).unwrap();
        let listed = introduced.lines().filter(|line| line.starts_with("- "));
        assert_eq!(
            listed.collect::<Vec<_>>(),
            ["- \"レビュー (user)\": Finds bugs."]
        );
    }

    #[test]
    fn the_agent_gets_each_mark_by_its_bot() {
        let (mine, project) = (own("r", "レビュー"), theirs("r", "レビュー"));
        let items = [said(
            "😀{}で見て、{}にも。\n\nf:1\n\n{}と a@レビュー",
            &[&mine, &project, &mine],
        )];
        assert_eq!(
            told(&items),
            "😀@レビュー (user)で見て、@レビュー (project)にも。\n\nf:1\n\n@レビュー (user)と \
             a@レビュー"
        );
        let called = Called::in_items(&items);
        for at in [1, 2, 90] {
            let helper = mine.clone();
            let off = [Mention { at, helper }];
            assert_eq!(called.told("😀 @レビュ", &off), "😀 @レビュ", "{at}");
        }
    }

    #[test]
    fn a_bot_with_a_new_name_goes_by_that_and_is_still_known_by_the_old_one() {
        let (old, new) = (own("r", "Review"), own("r", "Checks"));
        let mut items = vec![said("{}", &[&old]), said("{}", &[&new])];
        assert_eq!(names(&items), ["Checks"]);
        for name in ["Checks", "Review"] {
            assert_eq!(found(&items, name), Some(new.bot.clone()), "{name}");
        }
        let told = introduced(&items).unwrap();
        assert!(
            told.ends_with("\n\"Checks\" was called \"Review\" before."),
            "{told}"
        );
        // Another has the old name now.
        let project = theirs("p", "Review");
        items.push(said("{}", &[&project]));
        assert_eq!(names(&items), ["Checks", "Review (project)"]);
        assert_eq!(found(&items, "Review"), None);
    }

    #[test]
    fn the_agent_hears_who_is_who() {
        let (mine, project) = (own("r", "Review"), theirs("r", "Review"));
        let begins = "The user pointed at bots with @ in the message below. If it wants something \
                      from one, use the `ask_bot` tool with the bot's name:";
        let mut items = vec![said("{} {}", &[&mine, &mine])];
        let one = format!("{begins}\n- \"Review\": Finds bugs.");
        assert_eq!(introduced(&items), Some(one));
        items.push(said("{}", &[&project]));
        let two = format!(
            "{begins}\n- \"Review (project)\"\nOther bots have the same name, so use the whole \
             name. \"(user)\" is one of the user's own, \"(project)\" comes with this \
             repository.\n\"Review (user)\" was called \"Review\" before."
        );
        assert_eq!(introduced(&items), Some(two));
        items.push(said("{}", &[&mine]));
        assert!(!introduced(&items).unwrap().contains("before."), "once");
        items.push(said("none", &[]));
        assert_eq!(introduced(&items), None);
    }
}
