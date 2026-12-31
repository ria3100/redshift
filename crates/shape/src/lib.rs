// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the types of the protocol look like. [`contract!`] declares types and also tells of them as
//! values, from which `protocol.json` and the types of a screen in another language are made.
//!
//! Every type is written alike: a struct as its fields, a choice as `{"type": "variant", …}`, and
//! one between mere names as the name.

mod json;
mod read;

pub use json::{description, missing};
pub use read::{Readable, is_unknown, type_of};

/// How a value is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Text,
    Bool,
    /// By its name in Rust, which says how much it holds.
    Number(&'static str),
    List(Box<Kind>),
    /// May be left out, or be null.
    Optional(Box<Kind>),
    /// Always as many of them.
    Array(Box<Kind>, usize),
    /// One of [`Declared`].
    Named(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// As it is written.
    pub name: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    /// As it is written.
    pub name: String,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Struct(Vec<Field>),
    Choice {
        variants: Vec<Variant>,
        /// The one that stands for all that are not known. The others have its fields too.
        other: Option<String>,
    },
    Names(Vec<String>),
    /// Text of its own kind, as the words say.
    Written(&'static str),
}

/// A type, in the order it was declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub name: &'static str,
    pub body: Body,
}

pub trait Shape {
    fn kind() -> Kind;
}

macro_rules! kinds {
    ($($rust:ty => $kind:expr),* $(,)?) => {
        $(impl Shape for $rust {
            fn kind() -> Kind { $kind }
        })*
    };
}

kinds!(
    String => Kind::Text,
    // One character.
    char => Kind::Text,
    bool => Kind::Bool,
    u8 => Kind::Number("u8"),
    u16 => Kind::Number("u16"),
    u32 => Kind::Number("u32"),
    u64 => Kind::Number("u64"),
    usize => Kind::Number("u64"),
    i32 => Kind::Number("i32"),
    i64 => Kind::Number("i64"),
    f32 => Kind::Number("f32"),
    f64 => Kind::Number("f64"),
);

impl<T: Shape> Shape for Vec<T> {
    fn kind() -> Kind {
        Kind::List(Box::new(T::kind()))
    }
}

impl<T: Shape> Shape for Option<T> {
    fn kind() -> Kind {
        Kind::Optional(Box::new(T::kind()))
    }
}

impl<T: Shape> Shape for Box<T> {
    fn kind() -> Kind {
        T::kind()
    }
}

impl<T: Shape, const N: usize> Shape for [T; N] {
    fn kind() -> Kind {
        Kind::Array(Box::new(T::kind()), N)
    }
}

impl<T: Shape> Shape for (T, T) {
    fn kind() -> Kind {
        Kind::Array(Box::new(T::kind()), 2)
    }
}

/// `snake_case` or `PascalCase` to `lowerCamelCase`, as serde's `camelCase` spells it.
#[must_use]
pub fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for (index, c) in name.chars().enumerate() {
        if c == '_' {
            upper = true;
        } else if index == 0 {
            out.extend(c.to_lowercase());
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// Declares types and the function `declared`, which tells of them. Each part may be left out:
///
/// - `structs` and `enums` are what they say. `enum Name else Variant` is for one that later versions
///   can add variants to: a screen takes those that it does not know for this one. If Rust reads the
///   type, the variant needs `#[serde(other)]`.
/// - `messages` are enums that are read with [`Readable`] only. One can have a type as its parameter; the
///   description has what is given for it.
/// - `names` are enums without fields.
///
/// In tests there is also `written_back`, which reads a type by its name and writes it again.
#[macro_export]
macro_rules! contract {
    (
        $(structs { $( $(#[$smeta:meta])* struct $name:ident { $( $(#[$fmeta:meta])* $field:ident : $ty:ty ),* $(,)? } )* })?
        $(enums { $( $(#[$emeta:meta])* enum $ename:ident $(else $other:ident)? { $( $(#[$vmeta:meta])* $variant:ident $( { $( $(#[$wmeta:meta])* $vfield:ident : $vty:ty ),* $(,)? } )? ),* $(,)? } )* })?
        $(messages { $( $(#[$gmeta:meta])* enum $gname:ident $(< $of:ident = $given:ty >)? { $( $(#[$hmeta:meta])* $message:ident $( { $( $(#[$imeta:meta])* $mfield:ident : $mty:ty ),* $(,)? } )? ),* $(,)? } )* })?
        $(names { $( $(#[$nmeta:meta])* enum $nname:ident { $( $(#[$mmeta:meta])* $mere:ident ),* $(,)? } )* })?
    ) => {
        $($(
            #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            $(#[$smeta])*
            pub struct $name { $( $(#[$fmeta])* pub $field: $ty, )* }

            impl $crate::Shape for $name {
                fn kind() -> $crate::Kind { $crate::Kind::Named(stringify!($name)) }
            }
        )*)?
        $($(
            #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
            #[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
            $(#[$emeta])*
            pub enum $ename { $( $(#[$vmeta])* $variant $( { $( $(#[$wmeta])* $vfield: $vty ),* } )?, )* }

            impl $crate::Shape for $ename {
                fn kind() -> $crate::Kind { $crate::Kind::Named(stringify!($ename)) }
            }
        )*)?
        $($(
            #[derive(Debug, Clone, PartialEq, serde::Serialize)]
            #[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
            $(#[$gmeta])*
            pub enum $gname $(<$of = $given>)? { $( $(#[$hmeta])* $message $( { $( $(#[$imeta])* $mfield: $mty ),* } )?, )* }

            impl $(<$of>)? $crate::Shape for $gname $(<$of>)? {
                fn kind() -> $crate::Kind { $crate::Kind::Named(stringify!($gname)) }
            }

            $crate::readable! { $gname [$($of)?] { $( $message { $( $( $mfield: $mty, )* )? } )* } }
        )*)?
        $($(
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            $(#[$nmeta])*
            pub enum $nname { $( $(#[$mmeta])* $mere, )* }

            impl $crate::Shape for $nname {
                fn kind() -> $crate::Kind { $crate::Kind::Named(stringify!($nname)) }
            }
        )*)?

        /// The types that are declared here.
        #[must_use]
        pub fn declared() -> Vec<$crate::Declared> {
            vec![
                $($( $crate::Declared {
                    name: stringify!($name),
                    body: $crate::Body::Struct(vec![ $( $crate::field::<$ty>(stringify!($field)) ),* ]),
                }, )*)?
                $($( $crate::Declared {
                    name: stringify!($ename),
                    body: $crate::Body::Choice {
                        variants: vec![ $( $crate::Variant {
                            name: $crate::camel(stringify!($variant)),
                            fields: vec![ $( $( $crate::field::<$vty>(stringify!($vfield)) ),* )? ],
                        } ),* ],
                        other: [ $( $crate::camel(stringify!($other)) )? ].into_iter().next(),
                    },
                }, )*)?
                $($( {
                    $( type $of = $given; )?
                    $crate::Declared {
                        name: stringify!($gname),
                        body: $crate::Body::Choice {
                            variants: vec![ $( $crate::Variant {
                                name: $crate::camel(stringify!($message)),
                                fields: vec![ $( $( $crate::field::<$mty>(stringify!($mfield)) ),* )? ],
                            } ),* ],
                            other: None,
                        },
                    }
                }, )*)?
                $($( $crate::Declared {
                    name: stringify!($nname),
                    body: $crate::Body::Names(vec![ $( $crate::camel(stringify!($mere)) ),* ]),
                }, )*)?
            ]
        }

        #[cfg(test)]
        pub(crate) fn written_back(name: &str, json: &str) -> Option<serde_json::Result<String>> {
            $($( if name == stringify!($name) {
                return Some(serde_json::from_str::<$name>(json).and_then(|it| serde_json::to_string(&it)));
            } )*)?
            $($( if name == stringify!($ename) {
                return Some(serde_json::from_str::<$ename>(json).and_then(|it| serde_json::to_string(&it)));
            } )*)?
            $($( if name == stringify!($gname) {
                let read = <$gname as $crate::Readable>::read(json.as_bytes());
                return Some(read.and_then(|it| serde_json::to_string(&it)));
            } )*)?
            $($( if name == stringify!($nname) {
                return Some(serde_json::from_str::<$nname>(json).and_then(|it| serde_json::to_string(&it)));
            } )*)?
            None
        }
    };
}

/// For types that are declared elsewhere: how they are written, which has to be as serde does it.
#[macro_export]
macro_rules! describe {
    (
        $(structs { $( $name:ident { $( $field:ident : $ty:ty ),* $(,)? } )* })?
        $(names { $( $nname:ident { $( $mere:ident ),* $(,)? } )* })?
    ) => {
        $($( impl $crate::Shape for $name {
            fn kind() -> $crate::Kind { $crate::Kind::Named(stringify!($name)) }
        } )*)?
        $($( impl $crate::Shape for $nname {
            fn kind() -> $crate::Kind { $crate::Kind::Named(stringify!($nname)) }
        } )*)?

        /// How the types that a screen sends are written.
        #[must_use]
        pub fn declared() -> Vec<$crate::Declared> {
            vec![
                $($( $crate::Declared {
                    name: stringify!($name),
                    body: $crate::Body::Struct(vec![ $( $crate::field::<$ty>(stringify!($field)) ),* ]),
                }, )*)?
                $($( $crate::Declared {
                    name: stringify!($nname),
                    body: $crate::Body::Names(vec![ $( $crate::camel(stringify!($mere)) ),* ]),
                }, )*)?
            ]
        }
    };
}

/// For [`contract!`].
#[must_use]
pub fn field<T: Shape>(name: &str) -> Field {
    Field {
        name: camel(name),
        kind: T::kind(),
    }
}
