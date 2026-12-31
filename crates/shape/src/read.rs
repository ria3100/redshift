// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reading a message in two steps: what it is, and then all of it as that. serde would keep a tagged
//! enum in between, so a large one would be there twice, and nothing in it could be passed on unread.

use std::borrow::Cow;

use serde::Deserialize;

/// Read from one JSON object.
pub trait Readable: Sized {
    /// # Errors
    ///
    /// It is no such object, or something in it is not known ([`is_unknown`]).
    fn read(bytes: &[u8]) -> serde_json::Result<Self>;
}

/// What `bytes`, a JSON object, says as its `type`. It is looked for in all of it only if it does
/// not come first, as that costs as much again as reading the rest.
///
/// # Errors
///
/// If it has none, or is no such object.
pub fn type_of(bytes: &[u8]) -> serde_json::Result<Cow<'_, str>> {
    #[derive(Deserialize)]
    struct Typed<'a> {
        #[serde(borrow)]
        r#type: Cow<'a, str>,
    }
    if let Some(name) = first(bytes) {
        return Ok(Cow::Borrowed(name));
    }
    serde_json::from_slice(bytes).map(|Typed { r#type }| r#type)
}

/// Whether `error` is only that something, however deep in it, is of a kind that is not known here, as
/// a later version can have more. serde has no other way to tell that from what is broken.
#[must_use]
pub fn is_unknown(error: &serde_json::Error) -> bool {
    error.is_data() && error.to_string().starts_with("unknown variant")
}

/// As serde writes it. A name with an escape is left to serde.
fn first(bytes: &[u8]) -> Option<&str> {
    let rest = bytes.strip_prefix(br#"{"type":""#)?;
    let is_end = |&byte: &u8| byte == b'"' || byte == b'\\';
    let end = rest.iter().position(is_end)?;
    (rest[end] == b'"').then(|| std::str::from_utf8(&rest[..end]).ok())?
}

/// For [`contract!`](crate::contract): [`Readable`] for an enum, which can have one parameter.
#[doc(hidden)]
#[macro_export]
macro_rules! readable {
    ($name:ident [] $variants:tt) => {
        impl $crate::Readable for $name {
            $crate::readable! { @read [] $variants }
        }
    };
    ($name:ident [$of:ident] $variants:tt) => {
        impl<$of: serde::de::DeserializeOwned> $crate::Readable for $name<$of> {
            $crate::readable! { @read [$of] $variants }
        }
    };
    (@read $of:tt { $( $variant:ident $fields:tt )* }) => {
        fn read(bytes: &[u8]) -> serde_json::Result<Self> {
            let kind = $crate::type_of(bytes)?;
            $(
                if kind == $crate::camel(stringify!($variant)) {
                    return $crate::readable! { @variant $of $variant $fields bytes };
                }
            )*
            Err(serde::de::Error::unknown_variant(&kind, &[]))
        }
    };
    (@variant $of:tt $variant:ident {} $bytes:ident) => {
        // It has to be whole all the same.
        serde_json::from_slice::<serde::de::IgnoredAny>($bytes).map(|_| Self::$variant)
    };
    (@variant [] $variant:ident { $( $field:ident : $ty:ty, )+ } $bytes:ident) => {{
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Fields { $( $field: $ty, )+ }
        serde_json::from_slice($bytes)
            .map(|Fields { $( $field, )+ }| Self::$variant { $( $field, )+ })
    }};
    (@variant [$of:ident] $variant:ident { $( $field:ident : $ty:ty, )+ } $bytes:ident) => {{
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Fields<$of> {
            $( $field: $ty, )+
            #[serde(skip)]
            of: std::marker::PhantomData<$of>,
        }
        serde_json::from_slice($bytes)
            .map(|Fields::<$of> { $( $field, )+ of: _ }| Self::$variant { $( $field, )+ })
    }};
}
