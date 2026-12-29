//! What a person can set.

use crate::keys::Keys;

/// The default is hiroen without any settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub keys: Keys,
}
