// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the types of the protocol look like. [`contract!`] declares types and also tells of them as
//! values, from which `protocol.json` and the types of a screen in another language are made.
//!
//! Every type is written alike: a struct as its fields, and a choice as `{"type": "variant", …}`.

mod json;

pub use json::{description, missing};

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
    Choice(Vec<Variant>),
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
    bool => Kind::Bool,
    u32 => Kind::Number("u32"),
    u64 => Kind::Number("u64"),
    i64 => Kind::Number("i64"),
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

/// Declares types and the function `declared`, which tells of them.
#[macro_export]
macro_rules! contract {
    (
        structs { $( $(#[$smeta:meta])* struct $name:ident { $( $(#[$fmeta:meta])* $field:ident : $ty:ty ),* $(,)? } )* }
        enums { $( $(#[$emeta:meta])* enum $ename:ident { $( $(#[$vmeta:meta])* $variant:ident $( { $( $(#[$wmeta:meta])* $vfield:ident : $vty:ty ),* $(,)? } )? ),* $(,)? } )* }
    ) => {
        $(
            #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            $(#[$smeta])*
            pub struct $name { $( $(#[$fmeta])* pub $field: $ty, )* }

            impl $crate::Shape for $name {
                fn kind() -> $crate::Kind { $crate::Kind::Named(stringify!($name)) }
            }
        )*
        $(
            #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
            #[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
            $(#[$emeta])*
            pub enum $ename { $( $(#[$vmeta])* $variant $( { $( $(#[$wmeta])* $vfield: $vty ),* } )?, )* }

            impl $crate::Shape for $ename {
                fn kind() -> $crate::Kind { $crate::Kind::Named(stringify!($ename)) }
            }
        )*

        /// The types that are declared here.
        #[must_use]
        pub fn declared() -> Vec<$crate::Declared> {
            vec![
                $( $crate::Declared {
                    name: stringify!($name),
                    body: $crate::Body::Struct(vec![ $( $crate::field::<$ty>(stringify!($field)) ),* ]),
                }, )*
                $( $crate::Declared {
                    name: stringify!($ename),
                    body: $crate::Body::Choice(vec![ $( $crate::Variant {
                        name: $crate::camel(stringify!($variant)),
                        fields: vec![ $( $( $crate::field::<$vty>(stringify!($vfield)) ),* )? ],
                    } ),* ]),
                }, )*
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
