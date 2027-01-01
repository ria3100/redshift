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
use redshift_protocol::link::Outlet;
use redshift_protocol::message::{Bytes, Display, FromShell, ToScreen, ToShell};

thread_local! {
    /// By the ID of the shell.
    static LINES: RefCell<HashMap<String, Line>> = RefCell::new(HashMap::new());
}

/// Screens can watch and use the shell from now on.
pub(crate) fn open(shell: String, line: Line) {
    LINES.with_borrow_mut(|lines| lines.insert(shell, line));
}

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
                    News::Fitted(number, is_done) => FromShell::Fitted { number, is_done },
                    News::Input(outcome) => FromShell::Input { outcome },
                };
                outlet.send(ToScreen::Shell { shell, what });
            };
            line.watch(at, Box::new(tell));
        }
        ToShell::Unwatch => line.unwatch(at),
        ToShell::Input { input } => line.enter(at, input),
        ToShell::Fit { number, fit } => {
            let (size, cell) = fit.grid.into();
            let colors = fit.colors();
            line.fit(at, number, Fit { size, cell, colors });
        }
        ToShell::Ack { number } => line.shown(at, number),
        ToShell::Find { text, below } => line.find(at, text, below),
        ToShell::FindBeside { forward } => line.find_beside(at, forward),
    }
}

pub(crate) fn leave(at: ScreenId) {
    LINES.with_borrow(|lines| lines.values().for_each(|line| line.unwatch(at)));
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
        Told::Bytes(bytes) => Display::Bytes {
            bytes: Bytes(bytes),
        },
        Told::Size(size, cell) => Display::Size {
            grid: (size, cell).into(),
        },
        Told::Found(found) => Display::Found { found },
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use redshift_vt::{CellSize, Colors, Rgb, Scheme, Size, Terminal, View};

    use super::*;
    use crate::line::{Carrier, Flow};
    use redshift_protocol::link::{Heard, Link};
    use redshift_protocol::message::{self, FromScreen, Grid, Input, Outcome, Speaks, Typed};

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
        let own = Link::new(&host, LIMITS, None, |_| true, |_: Heard<FromScreen>| {}).unwrap();
        let (to, heard) = channel();
        let theirs = Link::new(
            &screen,
            LIMITS,
            None,
            |_| true,
            move |what| drop(to.send(what)),
        )
        .unwrap();
        // A screen hears of shells once it is welcome.
        own.send(ToScreen::Welcome {
            speaks: Speaks::own(),
            version: String::new(),
            working: 0,
            machine: None,
            host: None,
            now: None,
        });
        let welcome = heard.recv_timeout(PATIENCE);
        assert!(matches!(
            welcome,
            Ok(Heard::Message(ToScreen::Welcome { .. }))
        ));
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
        ask("two", ToShell::Ack { number });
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
        assert_eq!(
            next(&heard),
            (
                "two".into(),
                FromShell::Fitted {
                    number: 7,
                    is_done: true
                }
            )
        );

        // It lost something.
        ask("two", ToShell::Watch);
        go(&mut one);
        go(&mut two);
        // The size may have been due before.
        let new = loop {
            match next(&heard).1 {
                FromShell::Display {
                    what: Display::Size { grid },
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
        go(&mut two);
        drop(host);
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(Heard::Closed));
    }

    fn fit(columns: u16) -> message::Fit {
        message::Fit {
            grid: Grid { columns, ..GRID },
            is_dark: true,
            foreground: [250; 3],
            background: [10; 3],
            named: [[100; 3]; 16],
        }
    }

    fn paste(number: u64, text: &str) -> ToShell {
        ToShell::Input {
            input: Input::Text {
                number,
                text: Typed(text.into()),
                is_pasted: true,
            },
        }
    }

    #[test]
    fn a_screen_that_was_cut_off_begins_anew_when_it_returns() {
        let mut carrier = carrier("one");
        let (mut side, mut there) = UnixStream::pair().unwrap();
        side.set_nonblocking(true).unwrap();
        there.set_nonblocking(true).unwrap();
        let mut sizes = Vec::new();
        let mut go = |carrier: &mut Carrier| {
            let resize = |size: Size, _| {
                sizes.push(size.columns);
                Ok(())
            };
            assert_eq!(carrier.carry(&mut side, resize), Flow::Open);
        };
        let (host, _screen, heard) = connection();
        let ask = |what, host: &Link<ToScreen>| {
            take(ScreenId::WINDOW, "one".into(), what, host.outlet());
        };
        ask(ToShell::Watch, &host);
        let number = 1;
        ask(
            ToShell::Fit {
                number,
                fit: fit(50),
            },
            &host,
        );
        ask(paste(1, "rm a\nrm b"), &host);
        ask(paste(2, "later"), &host);
        there.write_all(b"before\r\n").unwrap();
        go(&mut carrier);
        let asks = Outcome::Asks {
            number: 1,
            lines: 2,
        };
        while next(&heard).1
            != (FromShell::Input {
                outcome: asks.clone(),
            })
        {}

        // As when the connection breaks off.
        drop(host);
        leave(ScreenId::WINDOW);
        go(&mut carrier);
        there.write_all(b"meanwhile\r\n").unwrap();
        go(&mut carrier);

        let (host, _screen, heard) = connection();
        ask(ToShell::Watch, &host);
        ask(
            ToShell::Fit {
                number,
                fit: fit(60),
            },
            &host,
        );
        // It was asked on the other connection.
        ask(
            ToShell::Input {
                input: Input::Answer {
                    number: 1,
                    goes: true,
                },
            },
            &host,
        );
        ask(paste(1, "new"), &host);
        go(&mut carrier);
        let (mut snapshot, mut told) = (None, Vec::new());
        while snapshot.is_none() || told.len() < 2 {
            match next(&heard).1 {
                FromShell::Display {
                    what:
                        Display::Whole {
                            snapshot: Bytes(bytes),
                            ..
                        },
                    ..
                } => {
                    snapshot = Some(bytes);
                }
                what => told.push(what),
            }
        }
        let fitted = FromShell::Fitted {
            number,
            is_done: true,
        };
        assert_eq!(
            told,
            [
                fitted,
                FromShell::Input {
                    outcome: Outcome::Settled { number: 1 }
                }
            ]
        );
        let terminal = Terminal::restore(&snapshot.unwrap(), 100).unwrap();
        assert_eq!(terminal.size().columns, 60);
        assert_eq!(shown(terminal), ["before", "meanwhile"]);
        assert_eq!(sizes, [50, 60]);
        let mut typed = [0; 64];
        let length = there.read(&mut typed).unwrap();
        assert_eq!(&typed[..length], b"new", "nothing from before");
    }

    /// The lines that are not empty.
    fn shown(mut terminal: Terminal) -> Vec<String> {
        let mut view = View::new().unwrap();
        view.update(&mut terminal).unwrap();
        let mut lines = Vec::new();
        view.each_row(|_, mut cells| {
            let mut line = String::new();
            while let Some(cell) = cells.next() {
                line += cell.text;
            }
            lines.extend(Some(line).filter(|line| !line.is_empty()));
        })
        .unwrap();
        lines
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
