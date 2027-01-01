// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Values between a screen and the host as bytes. An envelope is JSON, and goes in pieces, so that
//! what is large does not hold up what is small. A piece begins with four bytes: its [`Lane`], its
//! flags ([`MORE`], [`CAME`]), and two for its length, the higher first. What is in an envelope is never
//! logged.

use std::io::{Error, ErrorKind, Read, Result, Write};

use redshift_core::log::{self, Unusable};
use redshift_shape::is_unknown;
use serde::Serialize;

/// Bytes of what a screen sends, with a pasted image.
pub const FROM_SCREEN: usize = 32 << 20;
/// Bytes of what the host sends, with a whole conversation or many changes.
pub const TO_SCREEN: usize = 256 << 20;
/// The most bytes of a piece. At 1 Mbit/s it takes a quarter of a second.
pub(crate) const PIECE: usize = 32 << 10;

const HEAD: usize = 4;
/// More of the envelope follows in the same lane.
const MORE: u8 = 1;
/// Nothing follows: the length is how many bytes of [`Lane::Bulk`] came to who sends this.
const CAME: u8 = 2;

/// All that a piece can begin with. Two sides can only talk to each other if they have the same.
pub(crate) const HEADS: [u8; 6] = [
    Lane::Main.number(),
    Lane::Pulse.number(),
    Lane::Shell.number(),
    Lane::Bulk.number(),
    MORE,
    CAME,
];

/// Envelopes in one lane stay in order. Those in different ones overtake each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    /// Whether the other side is there. Goes before all else, and is never in pieces.
    Pulse,
    /// What a shell and those who use it have for each other.
    Shell,
    /// Everything else.
    Main,
    /// What is large and can wait. Of it only some is on its way at once ([`crate::flow`]).
    Bulk,
}

impl Lane {
    const ALL: [Self; 4] = [Self::Pulse, Self::Shell, Self::Main, Self::Bulk];

    const fn number(self) -> u8 {
        match self {
            Self::Main => 0,
            Self::Pulse => 1,
            Self::Shell => 2,
            Self::Bulk => 3,
        }
    }

    fn of(number: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|lane| lane.number() == number)
    }
}

/// Notes an envelope of so many bytes.
fn tell(is: Unusable, bytes: usize) {
    let words = format_args!("an envelope of {bytes} bytes: {is:?}");
    log::tell(log::Entry::Message { is, bytes }, words);
}

/// Says that so many bytes of [`Lane::Bulk`] came.
pub(crate) fn tell_came(bytes: u16, to: &mut impl Write) -> Result<()> {
    let [high, low] = bytes.to_be_bytes();
    to.write_all(&[Lane::Bulk.number(), CAME, high, low])?;
    to.flush()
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
            let why = format_args!("{:?}", error.classify());
            log::could_not_for("make an envelope", why);
            return None;
        }
        let length = bytes.len() - HEAD;
        if length > limit {
            tell(Unusable::TooLarge, length);
            return None;
        }
        let sent = 0;
        Some(Self { lane, bytes, sent })
    }

    /// It takes more than one piece.
    pub(crate) fn is_large(&self) -> bool {
        self.rest() > PIECE
    }

    /// Bytes that were not sent yet.
    pub(crate) fn rest(&self) -> usize {
        self.bytes.len() - HEAD - self.sent
    }

    /// Sends the next piece. Returns whether it was the last.
    pub(crate) fn send_piece(&mut self, to: &mut impl Write) -> Result<bool> {
        let rest = self.rest();
        let length = rest.min(PIECE);
        let is_last = length == rest;
        let flags = if is_last { 0 } else { MORE };
        let [high, low] = u16::try_from(length).map_err(Error::other)?.to_be_bytes();
        // Takes the place of what was sent before.
        let piece = &mut self.bytes[self.sent..][..HEAD + length];
        piece[..HEAD].copy_from_slice(&[self.lane.number(), flags, high, low]);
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
    /// The same, but it has something of a later version, and is only for those that know it.
    Unknown(Lane),
    /// More has to come first.
    Part(Lane),
    /// So many bytes of [`Lane::Bulk`] came to the other side.
    Came(usize),
}

/// Puts together what comes.
pub(crate) struct Reader {
    limit: usize,
    /// One in pieces is taken.
    takes_large: bool,
    begun: [Vec<u8>; Lane::ALL.len()],
    /// Bytes of [`Lane::Bulk`] that nobody [took](Reader::take_bulk) yet.
    bulk: usize,
}

impl Reader {
    /// `limit` is the most bytes of an envelope.
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            takes_large: false,
            begun: Default::default(),
            bulk: 0,
        }
    }

    /// From now on, an envelope can come in pieces.
    pub(crate) fn take_large(&mut self) {
        self.takes_large = true;
    }

    /// How many bytes of [`Lane::Bulk`] came since this was asked.
    pub(crate) fn take_bulk(&mut self) -> usize {
        std::mem::take(&mut self.bulk)
    }

    /// Waits for the next piece. `read` gets a whole envelope.
    ///
    /// # Errors
    ///
    /// Nothing more comes, or something that the other side never sends. The rest cannot be read then.
    pub(crate) fn next<T>(
        &mut self,
        from: &mut impl Read,
        read: impl Fn(&[u8]) -> serde_json::Result<T>,
    ) -> Result<Opened<T>> {
        let mut head = [0; HEAD];
        from.read_exact(&mut head)?;
        let [lane, flags, high, low] = head;
        let refuse = |why| {
            log::refused(
                "more of a connection",
                Some(why),
                format_args!("a piece that {why}"),
            );
            Err(Error::from(ErrorKind::InvalidData))
        };
        let Some(lane) = Lane::of(lane) else {
            return refuse("is in no lane");
        };
        let size = u16::from_be_bytes([high, low]);
        if flags == CAME && lane == Lane::Bulk {
            return Ok(Opened::Came(size.into()));
        }
        if flags & !MORE != 0 {
            return refuse("has an unknown flag");
        }
        let has_more = flags == MORE;
        let length = usize::from(size);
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
        if lane == Lane::Bulk {
            self.bulk += length;
        }
        if has_more {
            return Ok(Opened::Part(lane));
        }
        let bytes = std::mem::take(begun);
        Ok(match read(&bytes) {
            Ok(value) => Opened::Whole(value),
            Err(error) if is_unknown(&error) => {
                tell(Unusable::Unknown, bytes.len());
                Opened::Unknown(lane)
            }
            Err(error) => {
                let at = error.column();
                tell(Unusable::Unreadable { at }, bytes.len());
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

    fn piece(lane: u8, flags: u8, bytes: &[u8]) -> Vec<u8> {
        let length = u16::try_from(bytes.len()).unwrap().to_be_bytes();
        [&[lane, flags], &length[..], bytes].concat()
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
            match reader.next(&mut from, |bytes| serde_json::from_slice(bytes)) {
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
            let bad = piece(0, 0, bad);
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
        let full = vec![b' '; PIECE];
        let mut all = vec![
            piece(Lane::Pulse.number(), MORE, &full),
            // More than an envelope may have, before its end.
            piece(0, MORE, &full).repeat(5),
        ];
        all.extend((4..=u8::MAX).map(|lane| piece(lane, 0, b"7")));
        all.extend((1..8).map(|bit| piece(0, 1 << bit, b"7")));
        all.push(piece(0, MORE | 1 << 7, b"7"));
        for bad in all {
            let (opened, why) = read(reader(), &[bad, next.clone()].concat());
            assert!(!opened.contains(&whole("next")));
            assert_eq!(why, ErrorKind::InvalidData);
        }
    }

    #[test]
    fn a_piece_has_32_kb_and_no_more() {
        let text = "x".repeat(PIECE - 2);
        let json = serde_json::to_vec(&text).unwrap();
        assert_eq!(json.len(), 0x8000);
        let full = [&b"\0\0\x80\0"[..], &json].concat();
        assert_eq!(pieces(&text, Lane::Main).concat(), full);
        let expected = (vec![whole(&text)], ErrorKind::UnexpectedEof);
        assert_eq!(read(Reader::new(LIMIT), &full), expected);

        // One more goes in two, and is not taken in one.
        let text = "x".repeat(PIECE - 1);
        let json = serde_json::to_vec(&text).unwrap();
        let parts = [&b"\0\x01\x80\0"[..], &json[..PIECE], b"\0\0\0\x01\""];
        assert_eq!(pieces(&text, Lane::Main).concat(), parts.concat());
        let large = [&b"\0\0\x80\x01"[..], &json].concat();
        let expected = (Vec::new(), ErrorKind::InvalidData);
        assert_eq!(read(reader(), &large), expected);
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
    fn what_came_is_told_in_a_piece_without_anything() {
        let mut told = Vec::new();
        tell_came(0xff01, &mut told).unwrap();
        assert_eq!(told, [3, CAME, 0xff, 1]);
        let bytes = [&told[..], &pieces("next", Lane::Main).concat()].concat();
        // Also before something large is taken, as nothing has to come of it.
        let expected = vec![Opened::Came(0xff01), whole("next")];
        assert_eq!(read(Reader::new(LIMIT), &bytes).0, expected);
        for (lane, flags) in [(0, CAME), (1, CAME), (2, CAME), (3, CAME | MORE)] {
            let (opened, why) = read(reader(), &[lane, flags, 0, 0]);
            assert_eq!((opened, why), (vec![], ErrorKind::InvalidData));
        }
    }

    #[test]
    fn only_what_is_in_the_bulk_lane_is_counted() {
        let mut reader = reader();
        for (lane, count) in [(Lane::Main, 0), (Lane::Shell, 0), (Lane::Bulk, PIECE + 1)] {
            let bytes = pieces(&"x".repeat(PIECE - 1), lane).concat();
            let mut from = &bytes[..];
            for _ in 0..2 {
                let read = |bytes: &[u8]| serde_json::from_slice::<String>(bytes);
                reader.next(&mut from, read).unwrap();
            }
            assert_eq!((reader.take_bulk(), reader.take_bulk()), (count, 0));
        }
    }

    #[test]
    fn what_is_too_large_is_not_sent() {
        assert!(Sealed::new(&"x".repeat(63), Lane::Main, 64).is_none());
        assert!(Sealed::new(&"x".repeat(62), Lane::Main, 64).is_some());
    }
}
