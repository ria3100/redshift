// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Values between a screen and the host as bytes: the length in four of them, then JSON. What is
//! in an envelope is never logged.

use std::io::{Error, ErrorKind, Read, Result, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Bytes of what a screen sends, with a pasted image.
pub const FROM_SCREEN: usize = 32 << 20;
/// Bytes of what the host sends, with a whole conversation or many changes.
pub const TO_SCREEN: usize = 256 << 20;

const HEAD: usize = 4;

/// `None` if it is more than `limit` or cannot be written as JSON, which is logged.
pub(crate) fn seal(value: &impl Serialize, limit: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; HEAD];
    if let Err(error) = serde_json::to_writer(&mut bytes, value) {
        eprintln!(
            "redshift: an envelope could not be made: {:?}",
            error.classify()
        );
        return None;
    }
    let length = bytes.len() - HEAD;
    let Some(head) = u32::try_from(length).ok().filter(|_| length <= limit) else {
        eprintln!("redshift: an envelope of {length} bytes is too large to send");
        return None;
    };
    bytes[..HEAD].copy_from_slice(&head.to_be_bytes());
    Some(bytes)
}

/// The value in the next envelope, or `None` if it is not readable or more than `limit`, which is
/// logged; the one after it can be read then.
///
/// # Errors
///
/// There are no more envelopes, or the last one is cut off.
pub(crate) fn open<T: DeserializeOwned>(from: &mut impl Read, limit: usize) -> Result<Option<T>> {
    let mut head = [0; HEAD];
    from.read_exact(&mut head)?;
    let length = u32::from_be_bytes(head);
    let mut rest = from.take(length.into());
    let mut bytes = Vec::new();
    let fits = usize::try_from(length).is_ok_and(|length| length <= limit);
    let read = if fits {
        rest.read_to_end(&mut bytes)? as u64
    } else {
        std::io::copy(&mut rest, &mut std::io::sink())?
    };
    if read < length.into() {
        return Err(Error::from(ErrorKind::UnexpectedEof));
    }
    if !fits {
        eprintln!("redshift: an envelope of {length} bytes is too large to read");
        return Ok(None);
    }
    let value = serde_json::from_slice(&bytes).inspect_err(|error| {
        // The error itself can have parts of the text.
        let (kind, column) = (error.classify(), error.column());
        eprintln!("redshift: an envelope of {length} bytes is unreadable: {kind:?} at {column}");
    });
    Ok(value.ok())
}

pub(crate) fn send(to: &mut impl Write, envelope: &[u8]) -> Result<()> {
    to.write_all(envelope)?;
    to.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: usize = 64;

    fn sealed(text: &str) -> Vec<u8> {
        seal(&text, 1024).unwrap()
    }

    fn read(bytes: &[u8]) -> Vec<Option<String>> {
        let mut from = bytes;
        std::iter::from_fn(|| open(&mut from, LIMIT).ok()).collect()
    }

    #[test]
    fn envelopes_are_read_as_they_were_sent() {
        let (first, second) = ("one", "二\n\"two\"");
        let bytes = [sealed(first), sealed(second)].concat();
        let expected = [first, second].map(|text| Some(text.to_owned()));
        assert_eq!(read(&bytes), expected);
    }

    #[test]
    fn what_cannot_be_read_is_left_out_and_the_next_is_read() {
        let mut broken = 5_u32.to_be_bytes().to_vec();
        broken.extend(b"\"one}");
        let number = seal(&7, LIMIT).unwrap();
        let large = sealed(&"x".repeat(LIMIT));
        let next = Some("next".to_owned());
        for bad in [broken, number, large, 0_u32.to_be_bytes().to_vec()] {
            let bytes = [bad, sealed("next")].concat();
            assert_eq!(read(&bytes), [None, next.clone()], "{bytes:?}");
        }
    }

    #[test]
    fn a_cut_envelope_ends_the_reading() {
        let whole = sealed("one");
        let large = sealed(&"x".repeat(LIMIT));
        for bytes in [&whole[..], &large[..]] {
            for end in 1..bytes.len() {
                let mut from = &bytes[..end];
                assert!(open::<String>(&mut from, LIMIT).is_err(), "{end} bytes");
            }
        }
    }

    #[test]
    fn what_is_too_large_is_not_sent() {
        assert!(seal(&"x".repeat(LIMIT), LIMIT).is_none());
        assert!(seal(&"x".repeat(LIMIT - 2), LIMIT).is_some());
    }
}
