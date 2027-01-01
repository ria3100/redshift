// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! How much of an agent's allowance is used.

/// The time an allowance is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Span {
    FiveHours,
    Week,
    Month,
}

impl Span {
    fn seconds(self) -> i64 {
        match self {
            Self::FiveHours => 5 * 60 * 60,
            Self::Week => 7 * 24 * 60 * 60,
            Self::Month => 30 * 24 * 60 * 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub span: Span,
    /// The part of the allowance that is used; 1 is all of it, and it can be more.
    pub used: f64,
    /// Seconds since 1970. `None` if the agent did not say, as when nothing is used.
    pub resets_at: Option<i64>,
}

/// An allowance that some models share.
#[derive(Debug, Clone, PartialEq)]
pub struct Pool {
    /// By the names they are shown with. `None` if it is for all of them.
    pub models: Option<Vec<String>>,
    pub windows: Vec<Window>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    pub pools: Vec<Pool>,
}

/// What an agent said about its allowance, and when.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub usage: Usage,
    /// Seconds since 1970.
    pub at: i64,
}

impl Usage {
    /// The allowance that `model` takes from. `None` if that is not certain.
    pub fn of(&self, model: Option<&str>) -> Option<&Pool> {
        let mut found = self.pools.iter().filter(|pool| match &pool.models {
            None => true,
            Some(names) => model.is_some_and(|model| names.iter().any(|name| name == model)),
        });
        let pool = found.next()?;
        found.next().is_none().then_some(pool)
    }
}

impl Reading {
    fn end(&self, window: &Window) -> i64 {
        window
            .resets_at
            .unwrap_or_else(|| self.at.saturating_add(window.span.seconds()))
    }

    /// Whether `window` still says how much is used. After a reset it does not.
    pub fn holds(&self, window: &Window, now: i64) -> bool {
        now < self.end(window)
    }

    /// When the next of its windows does not hold any more.
    pub fn next(&self, now: i64) -> Option<i64> {
        let windows = self.usage.pools.iter().flat_map(|pool| &pool.windows);
        windows
            .map(|window| self.end(window))
            .filter(|end| *end > now)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(models: Option<&[&str]>) -> Pool {
        Pool {
            models: models.map(|names| names.iter().map(|name| (*name).to_owned()).collect()),
            windows: Vec::new(),
        }
    }

    #[test]
    fn a_model_has_the_allowance_that_names_it() {
        let usage = Usage {
            pools: vec![pool(Some(&["A", "B"])), pool(Some(&["C"]))],
        };
        assert_eq!(usage.of(Some("C")), Some(&usage.pools[1]));
        assert_eq!(usage.of(Some("D")), None);
        assert_eq!(usage.of(None), None, "which model it is is not known");
        let twice = Usage {
            pools: vec![pool(Some(&["A"])), pool(Some(&["A"]))],
        };
        assert_eq!(twice.of(Some("A")), None);
        let all = Usage {
            pools: vec![pool(None)],
        };
        assert!(all.of(None).is_some());
        assert!(all.of(Some("D")).is_some());
    }

    #[test]
    fn a_value_holds_until_its_reset() {
        let window = |resets_at| Window {
            span: Span::FiveHours,
            used: 0.5,
            resets_at,
        };
        let reading = Reading {
            usage: Usage::default(),
            at: 1000,
        };
        assert!(reading.holds(&window(Some(2000)), 1999));
        assert!(!reading.holds(&window(Some(2000)), 2000));
        assert!(reading.holds(&window(None), 1000 + 17_999));
        assert!(!reading.holds(&window(None), 1000 + 18_000));
    }
}
