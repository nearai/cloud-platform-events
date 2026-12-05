//! Registries of the v3 schema: closed enum sets, numeric code tables, scope kinds and
//! window ids. Adding a value is additive (consumers deploy first); changing or removing
//! one is a breaking change.

use serde::{Deserialize, Serialize};

macro_rules! wire_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $var:ident = $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$vm])* #[serde(rename = $s)] $var),+
        }

        impl $name {
            /// Every wire value, in declaration order.
            pub const NAMES: &'static [&'static str] = &[$($s),+];

            /// The wire value.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$var => $s),+
                }
            }
        }
    };
}

wire_enum! {
    /// Header `type`. Each type has its own `schema_version`.
    EventType {
        Usage = "usage",
        Telemetry = "telemetry",
        Signature = "signature",
        BalanceChange = "balance_change",
    }
}

impl EventType {
    /// Current `schema_version` of the type: usage 3, the others 1.
    pub fn schema_version(self) -> u16 {
        match self {
            Self::Usage => 3,
            Self::Telemetry | Self::Signature | Self::BalanceChange => 1,
        }
    }
}

/// Kind of a budget or rate scope (`scope_kind` smallint). Values 8 and above are future
/// composite kinds: they are additive, so a reader accepts any value and asks
/// [`ScopeKind::name`] whether it knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ScopeKind(pub u16);

impl ScopeKind {
    pub const ORG: Self = Self(0);
    pub const KEY: Self = Self(1);
    pub const WORKSPACE: Self = Self(2);
    pub const PROJECT: Self = Self(3);
    pub const MODEL: Self = Self(4);
    pub const TAG: Self = Self(5);
    pub const PAYER: Self = Self(6);
    pub const KEY_MODEL: Self = Self(7);

    /// Name of a registered kind (0 to 7).
    pub fn name(self) -> Option<&'static str> {
        Some(match self.0 {
            0 => "org",
            1 => "key",
            2 => "workspace",
            3 => "project",
            4 => "model",
            5 => "tag",
            6 => "payer",
            7 => "key_model",
            _ => return None,
        })
    }

    /// Whether the value fits the `smallint` column.
    pub fn fits_smallint(self) -> bool {
        self.0 <= i16::MAX as u16
    }
}
