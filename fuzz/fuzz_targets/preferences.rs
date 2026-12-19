//! What the window reads back of its own settings file, which is a flat JSON object that
//! somebody can have edited, or a crash can have cut short.
#![no_main]
#![allow(dead_code)]

use libfuzzer_sys::fuzz_target;

/// What the settings file needs of the part of the window that has the mount options. The same
/// fields as there.
mod model {
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct MountChoices {
        pub try_out: bool,
        pub changes_file: String,
        pub cut_names: bool,
        pub mount_point: String,
        pub owner: String,
        pub group: String,
        pub mask: String,
    }
}

// the reader itself, not a copy of it
#[path = "../../crates/fx-gui/src/settings.rs"]
mod settings;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let saved = settings::parse(text);
    // what is written can be read back as it was
    let written = settings::render(&saved);
    let again = settings::parse(&written);
    assert_eq!(
        saved, again,
        "writing what was read and reading it again gives something else:\n{written}"
    );
});
