//! Versions of the engines, and the bounds of what depends on them.
//!
//! What only some versions of an engine have (a word, an operator, a clause)
//! carries its bounds: the first version that has it, the first that no
//! longer does. Supporting one more version is a matter of bounds, never of
//! a second grammar.

use std::fmt;
use std::str::FromStr;

/// Version of an engine: `8.0.19`, `26.12.4.14`. The numbers left out count
/// as 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub [u32; 4]);

/// A text that starts with no number, so that names no version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidVersion(pub String);

impl fmt::Display for InvalidVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` is not a version", self.0)
    }
}

impl std::error::Error for InvalidVersion {}

impl FromStr for Version {
    type Err = InvalidVersion;

    /// Reads a version as a server tells it: the numbers it starts with,
    /// whatever follows (`10.11.11-MariaDB`, `8.0.36-0ubuntu0.22.04.1`).
    fn from_str(text: &str) -> Result<Self, InvalidVersion> {
        let numbers = text
            .trim()
            .split(|c: char| !c.is_ascii_digit() && c != '.')
            .next()
            .unwrap_or_default();
        let mut version = [0; 4];
        let mut any = false;
        for (part, number) in version
            .iter_mut()
            .zip(numbers.split('.').take_while(|number| !number.is_empty()))
        {
            *part = number
                .parse()
                .map_err(|_| InvalidVersion(text.to_string()))?;
            any = true;
        }
        any.then_some(Self(version))
            .ok_or_else(|| InvalidVersion(text.to_string()))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch, build] = self.0;
        write!(f, "{major}.{minor}")?;
        if patch != 0 || build != 0 {
            write!(f, ".{patch}")?;
        }
        if build != 0 {
            write!(f, ".{build}")?;
        }
        Ok(())
    }
}

/// Versions that have something.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bounds {
    /// First version that has it; `None` when every version supported does,
    /// or when its first one is not verified.
    pub since: Option<Version>,
    /// First version that no longer has it.
    pub until: Option<Version>,
}

impl Bounds {
    /// Every version.
    pub const ALL: Self = Self {
        since: None,
        until: None,
    };

    /// From a version on.
    pub const fn since(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            since: Some(Version([major, minor, patch, 0])),
            until: None,
        }
    }

    /// Up to a version, left out.
    pub const fn until(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            since: None,
            until: Some(Version([major, minor, patch, 0])),
        }
    }

    /// Is `version` within the bounds?
    pub fn contain(self, version: Version) -> bool {
        self.since.is_none_or(|since| version >= since)
            && self.until.is_none_or(|until| version < until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_versions_the_servers_tell() {
        for (text, version) in [
            ("8.0.36-0ubuntu0.22.04.1", [8, 0, 36, 0]),
            ("10.11.11-MariaDB-ubu2204", [10, 11, 11, 0]),
            ("26.12.4.14", [26, 12, 4, 14]),
            (" 19", [19, 0, 0, 0]),
        ] {
            assert_eq!(text.parse(), Ok(Version(version)), "{text}");
        }
        assert!("abc".parse::<Version>().is_err());
        assert!("".parse::<Version>().is_err());
    }

    #[test]
    fn keeps_the_first_version_and_leaves_the_last_out() {
        let bounds = Bounds {
            since: Some(Version([8, 0, 17, 0])),
            until: Some(Version([8, 0, 19, 0])),
        };
        let within = |text: &str| bounds.contain(text.parse().unwrap());
        assert!(!within("8.0.16"));
        assert!(within("8.0.17"));
        assert!(within("8.0.18"));
        assert!(!within("8.0.19"));
    }
}
