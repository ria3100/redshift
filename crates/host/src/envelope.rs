// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Values between a screen and the host as bytes. An envelope is JSON, and goes in pieces, so that
//! what is large does not hold up what is small. A piece begins with four bytes: its [`Lane`],
//! whether more of the envelope follows in that lane, and its length. What is in an envelope is never
//! logged.

use std::io::{Error, ErrorKind, Read, Result, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Bytes of what a screen sends, with a pasted image.
pub const FROM_SCREEN: usize = 32 << 20;
/// Bytes of what the host sends, with a whole conversation or many changes.
pub const TO_SCREEN: usize = 256 << 20;
/// The most bytes of a piece. At 1 Mbit/s it takes a quarter of a second.
pub(crate) const PIECE: usize = 32 << 10;

const HEAD: usize = 4;
const LANE_SHIFT: u32 = 30;
const MORE: u32 = 1 << 29;

/// Envelopes in one lane stay in order. Those in different ones overtake each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    /// Whether the other side is there. Goes before all else, and is never in pieces.
    Pulse,
    /// What a shell and those who use it have for each other.
    Shell,
    /// Everything else.
    Main,
}

impl Lane {
    const ALL: [Self; 3] = [Self::Pulse, Self::Shell, Self::Main];

    fn bits(self) -> u32 {
        (match self {
            Self::Pulse => 1,
            Self::Shell => 2,
            Self::Main => 0,
        }) << LANE_SHIFT
    }

    fn of(head: u32) -> Option<Self> {
        let bits = head >> LANE_SHIFT << LANE_SHIFT;
        Self::ALL.into_iter().find(|lane| lane.bits() == bits)
    }
}

/// An envelope of which some was sent.
pub(crate) struct Sealed {
    lane: Lane,
    /// With room for the head of the first piece.
    bytes: Vec<u8>,
    sent: usize,
}

impl Sealed {
    /// `None` if it is more than `limit` or cannot be written as JSON, which is logged.
    pub(crate) fn new(value: &impl Serialize, lane: Lane, limit: usize) -> Option<Self> {
        let mut bytes = vec![0; HEAD];
        if let Err(error) = serde_json::to_writer(&mut bytes, value) {
            eprintln!(
                "redshift: an envelope could not be made: {:?}",
                error.classify()
            );
            return None;
        }
        let length = bytes.len() - HEAD;
        if length > limit {
            eprintln!("redshift: an envelope of {length} bytes is too large to send");
            return None;
        }
        let sent = 0;
        Some(Self { lane, bytes, sent })
    }

    /// It takes more than one piece.
    pub(crate) fn is_large(&self) -> bool {
        self.bytes.len() - HEAD > PIECE
    }

    /// Sends the next piece. Returns whether it was the last.
    pub(crate) fn send_piece(&mut self, to: &mut impl Write) -> Result<bool> {
        let rest = self.bytes.len() - HEAD - self.sent;
        let length = rest.min(PIECE);
        let is_last = length == rest;
        let more = if is_last { 0 } else { MORE };
        let head = self.lane.bits() | more | u32::try_from(length).map_err(Error::other)?;
        // Takes the place of what was sent before.
        let piece = &mut self.bytes[self.sent..][..HEAD + length];
        piece[..HEAD].copy_from_slice(&head.to_be_bytes());
        to.write_all(piece)?;
        to.flush()?;
        self.sent += length;
        Ok(is_last)
    }
}

/// What came with a piece.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Opened<T> {
    /// It was the last one.
    Whole(T),
    /// The same, but it could not be read, which is logged.
    Unreadable,
    /// More has to come first.
    Part(Lane),
}

/// Puts together what comes.
pub(crate) struct Reader {
    limit: usize,
    /// One in pieces is taken.
    takes_large: bool,
    begun: [Vec<u8>; Lane::ALL.len()],
}

impl Reader {
    /// `limit` is the most bytes of an envelope.
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            takes_large: false,
            begun: Default::default(),
        }
    }

    /// From now on, an envelope can come in pieces.
    pub(crate) fn take_large(&mut self) {
        self.takes_large = true;
    }

    /// Waits for the next piece.
    ///
    /// # Errors
    ///
    /// Nothing more comes, or something that the other side never sends. The rest cannot be read then.
    pub(crate) fn next<T: DeserializeOwned>(&mut self, from: &mut impl Read) -> Result<Opened<T>> {
        let mut head = [0; HEAD];
        from.read_exact(&mut head)?;
        let head = u32::from_be_bytes(head);
        let refuse = |why: &str| {
            eprintln!("redshift: a connection is ended, as a piece {why}");
            Err(Error::from(ErrorKind::InvalidData))
        };
        let Some(lane) = Lane::of(head) else {
            return refuse("is in no lane");
        };
        let has_more = head & MORE != 0;
        let size = head & (MORE - 1);
        let length = usize::try_from(size).unwrap_or(usize::MAX);
        if length > PIECE {
            return refuse("is too large");
        }
        if has_more && (!self.takes_large || lane == Lane::Pulse) {
            return refuse("is not all there");
        }
        let begun = &mut self.begun[lane as usize];
        if begun.len() + length > self.limit {
            return refuse("makes an envelope too large");
        }
        if from.take(size.into()).read_to_end(begun)? < length {
            return Err(Error::from(ErrorKind::UnexpectedEof));
        }
        if has_more {
            return Ok(Opened::Part(lane));
        }
        let bytes = std::mem::take(begun);
        Ok(match serde_json::from_slice(&bytes) {
            Ok(value) => Opened::Whole(value),
            Err(error) => {
                let (kind, column) = (error.classify(), error.column());
                let length = bytes.len();
                eprintln!(
                    "redshift: an envelope of {length} bytes is unreadable: {kind:?} at {column}"
                );
                Opened::Unreadable
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: usize = 4 * PIECE;

    fn sealed(text: &str, lane: Lane) -> Sealed {
        Sealed::new(&text, lane, LIMIT).unwrap()
    }

    /// The pieces of an envelope, one by one.
    fn pieces(text: &str, lane: Lane) -> Vec<Vec<u8>> {
        let mut sealed = sealed(text, lane);
        let mut pieces = Vec::new();
        loop {
            let mut piece = Vec::new();
            let is_last = sealed.send_piece(&mut piece).unwrap();
            pieces.push(piece);
            if is_last {
                return pieces;
            }
        }
    }

    fn piece(head: u32, bytes: &[u8]) -> Vec<u8> {
        [&head.to_be_bytes(), bytes].concat()
    }

    fn reader() -> Reader {
        let mut reader = Reader::new(LIMIT);
        reader.take_large();
        reader
    }

    /// What is in the bytes, and why the reading ended.
    fn read(mut reader: Reader, bytes: &[u8]) -> (Vec<Opened<String>>, ErrorKind) {
        let mut from = bytes;
        let mut all = Vec::new();
        loop {
            match reader.next(&mut from) {
                Ok(opened) => all.push(opened),
                Err(error) => return (all, error.kind()),
            }
        }
    }

    fn whole(text: &str) -> Opened<String> {
        Opened::Whole(text.to_owned())
    }

    #[test]
    fn what_is_small_is_a_length_and_json() {
        // As apps and hosts of any version read it.
        assert_eq!(pieces("one", Lane::Main), [b"\0\0\0\x05\"one\""]);
    }

    #[test]
    fn envelopes_are_read_as_they_were_sent() {
        let all = [
            String::new(),
            "二\n\"two\"".to_owned(),
            "x".repeat(PIECE - 2),
            "x".repeat(PIECE - 1),
            "二".repeat(PIECE),
        ];
        for (text, count) in all.iter().zip([1, 1, 1, 2, 4]) {
            let pieces = pieces(text, Lane::Main);
            assert_eq!(pieces.len(), count);
            assert!(pieces.iter().all(|piece| piece.len() <= HEAD + PIECE));
            let (mut opened, end) = read(reader(), &pieces.concat());
            assert_eq!(opened.pop(), Some(whole(text)));
            assert!(opened.iter().all(|it| *it == Opened::Part(Lane::Main)));
            assert_eq!((opened.len(), end), (count - 1, ErrorKind::UnexpectedEof));
        }
    }

    #[test]
    fn the_pieces_of_two_lanes_do_not_mix() {
        let texts = [Lane::Shell, Lane::Main].map(|lane| format!("{lane:?}").repeat(PIECE / 3));
        let shell = pieces(&texts[0], Lane::Shell);
        let main = pieces(&texts[1], Lane::Main);
        let pulse = pieces("pulse", Lane::Pulse);
        assert_eq!((shell.len(), main.len()), (2, 2));
        let bytes = [&shell[0], &main[0], &pulse[0], &shell[1], &main[1]];
        let bytes = bytes.map(Vec::as_slice).concat();
        let expected = [
            Opened::Part(Lane::Shell),
            Opened::Part(Lane::Main),
            whole("pulse"),
            whole(&texts[0]),
            whole(&texts[1]),
        ];
        assert_eq!(read(reader(), &bytes).0, expected);
    }

    #[test]
    fn what_cannot_be_read_is_left_out_and_the_next_is_read() {
        for bad in [&b"\"one}"[..], b"7", b""] {
            let bad = piece(u32::try_from(bad.len()).unwrap(), bad);
            let bytes = [bad, pieces("next", Lane::Main).concat()].concat();
            assert_eq!(
                read(reader(), &bytes).0,
                [Opened::Unreadable, whole("next")]
            );
        }
    }

    #[test]
    fn a_cut_envelope_ends_the_reading() {
        for text in ["one".to_owned(), "x".repeat(PIECE)] {
            let whole = pieces(&text, Lane::Main).concat();
            for end in [1, 3, 5, whole.len() - 5, whole.len() - 1] {
                let (opened, why) = read(reader(), &whole[..end]);
                assert!(!opened.iter().any(|it| matches!(it, Opened::Whole(_))));
                assert_eq!(why, ErrorKind::UnexpectedEof, "{end} bytes");
            }
        }
    }

    #[test]
    fn what_is_never_sent_ends_the_reading() {
        let next = pieces("next", Lane::Main).concat();
        let size = u32::try_from(PIECE).unwrap();
        let full = vec![b' '; PIECE];
        let main = piece(MORE | size, &full);
        for bad in [
            piece(3 << LANE_SHIFT, b""),
            piece(size + 1, &full),
            piece(Lane::Pulse.bits() | MORE | size, &full),
            // More than an envelope may have, before its end.
            main.repeat(5),
        ] {
            let (opened, why) = read(reader(), &[bad, next.clone()].concat());
            assert!(!opened.contains(&whole("next")));
            assert_eq!(why, ErrorKind::InvalidData);
        }
    }

    #[test]
    fn nothing_large_is_taken_before_it_is_allowed() {
        let small = pieces("one", Lane::Main).concat();
        let large = pieces(&"x".repeat(PIECE), Lane::Main).concat();
        let bytes = [small, large].concat();
        let expected = (vec![whole("one")], ErrorKind::InvalidData);
        assert_eq!(read(Reader::new(LIMIT), &bytes), expected);
    }

    #[test]
    fn what_is_too_large_is_not_sent() {
        assert!(Sealed::new(&"x".repeat(63), Lane::Main, 64).is_none());
        assert!(Sealed::new(&"x".repeat(62), Lane::Main, 64).is_some());
    }
}
