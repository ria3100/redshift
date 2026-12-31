// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Passes on what screens have for shells. What shells have for screens goes from their threads
//! straight to the connections. Used on the main thread.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::controller::screen::ScreenId;
use crate::display::{Fit, Told};
use crate::line::{Line, News};
use crate::link::Outlet;
use crate::message::{Bytes, Display, FromShell, ToScreen, ToShell};

thread_local! {
    /// By the ID of the shell.
    static LINES: RefCell<HashMap<String, Line>> = RefCell::new(HashMap::new());
}

/// Screens can watch and use the shell from now on.
#[cfg_attr(not(test), expect(dead_code, reason = "no shell is started yet"))]
pub(crate) fn open(shell: String, line: Line) {
    LINES.with_borrow_mut(|lines| lines.insert(shell, line));
}

#[cfg_attr(not(test), expect(dead_code, reason = "no shell is started yet"))]
pub(crate) fn close(shell: &str) {
    if let Some(line) = LINES.with_borrow_mut(|lines| lines.remove(shell)) {
        line.let_go();
    }
}

/// `outlet` is that of the screen. A shell that is gone takes nothing: the screen is about to hear of
/// that.
pub(crate) fn take(at: ScreenId, shell: String, what: ToShell, outlet: Outlet<ToScreen>) {
    let Some(line) = LINES.with_borrow(|lines| lines.get(&shell).cloned()) else {
        return;
    };
    match what {
        ToShell::Watch => {
            let tell = move |news| {
                let shell = shell.clone();
                let what = match news {
                    News::Shows(number, told) => FromShell::Display {
                        number,
                        what: display(told),
                    },
                    News::Fitted(number) => FromShell::Fitted(number),
                };
                outlet.send(ToScreen::Shell { shell, what });
            };
            line.watch(at, Box::new(tell));
        }
        ToShell::Unwatch => line.unwatch(at),
        ToShell::Input(Bytes(bytes)) => line.enter(bytes),
        ToShell::Fit { number, fit } => {
            let (size, cell) = fit.grid.into();
            let colors = fit.colors();
            line.fit(at, number, Fit { size, cell, colors });
        }
        ToShell::Ack(number) => line.shown(at, number),
    }
}

/// Something between the host and the screen was lost: it may have been an answer that a shell waits
/// for.
pub(crate) fn lost(at: ScreenId) {
    for_all(|line| line.tell_again(at));
}

pub(crate) fn leave(at: ScreenId) {
    for_all(|line| line.unwatch(at));
}

fn for_all(act: impl Fn(&Line)) {
    LINES.with_borrow(|lines| lines.values().for_each(act));
}

fn display(told: Told) -> Display {
    match told {
        Told::Whole {
            snapshot,
            has_history,
        } => Display::Whole {
            snapshot: Bytes(snapshot),
            has_history,
        },
        Told::Bytes(bytes) => Display::Bytes(Bytes(bytes)),
        Told::Size(size, cell) => Display::Size((size, cell).into()),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use redshift_vt::{CellSize, Colors, Rgb, Scheme, Size};

    use super::*;
    use crate::line::{Carrier, Flow};
    use crate::link::{Heard, Link};
    use crate::message::{self, FromScreen, Grid};

    const PATIENCE: Duration = Duration::from_secs(10);
    const LIMITS: (usize, usize) = (1 << 20, 1 << 20);
    const GRID: Grid = Grid {
        columns: 70,
        rows: 20,
        cell_width: 8,
        cell_height: 16,
    };

    fn carrier(shell: &str) -> Carrier {
        let (size, cell): (Size, CellSize) = GRID.into();
        let colors = Colors {
            scheme: Scheme::Dark,
            foreground: Rgb([250; 3]),
            background: Rgb([10; 3]),
            named: [Rgb([100; 3]); 16],
        };
        let (line, carrier) = Line::new(&Fit { size, cell, colors }).unwrap();
        open(shell.into(), line);
        carrier
    }

    /// The end of the host, and what comes out at the other one.
    fn connection() -> (
        Link<ToScreen>,
        Link<FromScreen>,
        Receiver<Heard<ToScreen<()>>>,
    ) {
        let (host, screen) = UnixStream::pair().unwrap();
        let own = Link::new(&host, LIMITS, |_| true, |_: Heard<FromScreen>| {}).unwrap();
        let (to, heard) = channel();
        let theirs = Link::new(&screen, LIMITS, |_| true, move |what| drop(to.send(what))).unwrap();
        (own, theirs, heard)
    }

    fn next(heard: &Receiver<Heard<ToScreen<()>>>) -> (String, FromShell) {
        match heard.recv_timeout(PATIENCE).unwrap() {
            Heard::Message(ToScreen::Shell { shell, what }) => (shell, what),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_screen_hears_of_the_shells_it_watches_until_it_leaves() {
        let (mut one, mut two) = (carrier("one"), carrier("two"));
        let (host, _screen, heard) = connection();
        let (mut side, _there) = UnixStream::pair().unwrap();
        side.set_nonblocking(true).unwrap();
        let mut go = |carrier: &mut Carrier| {
            assert_eq!(carrier.carry(&mut side, |_, _| Ok(())), Flow::Open);
        };
        let ask = |shell: &str, what| take(ScreenId::WINDOW, shell.into(), what, host.outlet());
        ask("two", ToShell::Watch);
        ask("three", ToShell::Watch);
        go(&mut one);
        go(&mut two);
        let (shell, what) = next(&heard);
        assert_eq!(shell, "two");
        let FromShell::Display { number, what } = what else {
            panic!("{what:?}");
        };
        assert!(matches!(
            what,
            Display::Whole {
                has_history: true,
                ..
            }
        ));
        ask("two", ToShell::Ack(number));
        let fit = message::Fit {
            grid: Grid {
                columns: 60,
                ..GRID
            },
            is_dark: false,
            foreground: [0; 3],
            background: [255; 3],
            named: [[1; 3]; 16],
        };
        ask("two", ToShell::Fit { number: 7, fit });
        go(&mut two);
        assert_eq!(next(&heard), ("two".into(), FromShell::Fitted(7)));

        lost(ScreenId::WINDOW);
        go(&mut one);
        go(&mut two);
        // The size may have been due before.
        let new = loop {
            match next(&heard).1 {
                FromShell::Display {
                    what: Display::Size(grid),
                    ..
                } => assert_eq!(grid.columns, 60),
                FromShell::Display {
                    number,
                    what: Display::Whole { .. },
                } => break number,
                other => panic!("{other:?}"),
            }
        };
        assert!(new > number);

        leave(ScreenId::WINDOW);
        lost(ScreenId::WINDOW);
        go(&mut two);
        drop(host);
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(Heard::Closed));
    }

    #[test]
    fn a_shell_that_is_closed_lets_go_of_its_thread() {
        let carrier = carrier("one");
        let thread = std::thread::spawn(move || carrier.stay());
        close("one");
        thread.join().unwrap();
        close("one");
    }
}
