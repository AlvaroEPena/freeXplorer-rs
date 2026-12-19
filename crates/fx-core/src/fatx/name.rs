use std::borrow::Cow;

use super::geometry::MAX_FILE_NAME_LENGTH;
use crate::error::{Error, ErrorKind, Result};

pub const MAX_LENGTH: usize = MAX_FILE_NAME_LENGTH;
pub const MAX_PATH_LENGTH: usize = 240;

const PUNCTUATION: &str = " !#$%&'()-.@[]^_`{}~";

pub fn is_valid_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || PUNCTUATION.contains(c)
}

pub fn is_valid(name: &str) -> bool {
    if name.is_empty() || name.chars().count() > MAX_LENGTH {
        return false;
    }
    if name == "." || name == ".." {
        return false;
    }
    name.chars().all(is_valid_char)
}

pub fn require(name: &str) -> Result<()> {
    if name.chars().count() > MAX_LENGTH {
        // the same error a name that is too long gets everywhere else, ENAMETOOLONG on Linux
        return Err(Error::fatx(
            ErrorKind::PathTooLong,
            format!("\"{name}\" is longer than {MAX_LENGTH} characters"),
        ));
    }
    if !is_valid(name) {
        return Err(Error::fatx(
            ErrorKind::InvalidName,
            format!("\"{name}\" has characters FATX can't store"),
        ));
    }
    Ok(())
}

/// How many hex digits of the hash `shorten` puts in a name it has cut.
const HASH_DIGITS: usize = 6;

/// A name that fits in 42 characters, made from one that doesn't.
///
/// Names that already fit come back as they are. A longer one keeps its start and its extension
/// (anything after a last dot that is eight characters or less) and gets a "~" and six hex
/// digits of a hash of the whole name in between, like `A very long game name that goes on~3f9a1c`.
/// The same long name always gives the same short one, and two long names that only differ
/// after the cut give different short ones, which plain cutting can't promise: with that, a
/// second file copied in would silently land on top of the first. Capitals don't matter, the
/// same as on the console.
pub fn shorten(name: &str) -> Cow<'_, str> {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= MAX_LENGTH {
        return Cow::Borrowed(name);
    }
    let extension_start = chars
        .iter()
        .rposition(|&c| c == '.')
        .filter(|&dot| dot > 0 && chars.len() - dot <= 9)
        .unwrap_or(chars.len());
    let extension: String = chars[extension_start..].iter().collect();

    // FNV-1a, on the lower case name
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in name.to_lowercase().bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let digits = format!("{:0width$x}", hash & 0xFF_FFFF, width = HASH_DIGITS);

    let tail = 1 + HASH_DIGITS + extension.chars().count();
    let keep = MAX_LENGTH - tail;
    let start: String = chars[..keep.min(extension_start)].iter().collect();
    Cow::Owned(format!("{start}~{digits}{extension}"))
}

/// Splits on either slash and drops the empty pieces.
pub fn split_path(path: &str) -> Vec<&str> {
    path.split(['\\', '/']).filter(|part| !part.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_names_pass() {
        for name in ["Content", "0000000000000000", "my save-1.bin", "A (copy)", "x"] {
            assert!(is_valid(name), "{name}");
        }
    }

    #[test]
    fn what_fatx_cant_store_is_refused() {
        for name in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "a:b",
            "a*b",
            "a?b",
            "a\"b",
            "a<b",
            "tab\there",
            "caf\u{e9}",
        ] {
            assert!(!is_valid(name), "{name:?}");
        }
        assert!(!is_valid(&"x".repeat(43)));
        assert!(is_valid(&"x".repeat(42)));
    }

    #[test]
    fn names_that_fit_are_left_alone() {
        for name in ["short", &"x".repeat(42), "a.b"] {
            assert!(matches!(shorten(name), Cow::Borrowed(_)), "{name}");
        }
    }

    #[test]
    fn a_long_name_is_cut_to_a_valid_name_of_at_most_42_characters() {
        let long = "Halo 3 (USA) (Rev 1) with every language you can think of";
        let short = shorten(long);
        assert!(short.chars().count() <= MAX_LENGTH, "{short}");
        assert!(is_valid(&short), "{short}");
        assert!(short.starts_with("Halo 3 (USA)"));
        // the same name gives the same result, a capital makes no difference
        assert_eq!(shorten(long), short);
        // the hash part is the same whatever the capitals
        let upper = shorten(&long.to_uppercase()).into_owned();
        assert_eq!(upper.chars().count(), short.chars().count());
        assert_eq!(&upper[upper.len() - 6..], &short[short.len() - 6..]);
    }

    #[test]
    fn the_extension_is_kept() {
        let long = format!("{}.xex", "g".repeat(60));
        let short = shorten(&long);
        assert!(short.ends_with(".xex"), "{short}");
        assert_eq!(short.chars().count(), MAX_LENGTH);
        // a dot far from the end isn't an extension
        let odd = format!("{}.{}", "a".repeat(30), "b".repeat(30));
        assert!(!shorten(&odd).ends_with(&"b".repeat(30)));
    }

    #[test]
    fn two_long_names_that_differ_after_the_cut_stay_different() {
        let base = "x".repeat(50);
        let a = shorten(&format!("{base}A")).into_owned();
        let b = shorten(&format!("{base}B")).into_owned();
        assert_ne!(a, b);
    }

    #[test]
    fn require_says_why() {
        assert!(require(&"x".repeat(43)).unwrap_err().to_string().contains("longer"));
        assert!(require("a:b").unwrap_err().to_string().contains("can't store"));
    }

    #[test]
    fn paths_split_on_both_slashes() {
        assert_eq!(split_path("\\Content/A\\\\B"), vec!["Content", "A", "B"]);
        assert!(split_path("\\").is_empty());
    }
}
