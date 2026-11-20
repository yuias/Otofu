//! What the MIDI tests share: a small file on disk.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// A Standard MIDI File of two quarter notes, C4 then E4, on channel 1.
pub const SONG: [u8; 45] = [
    // Header: format 0, one track, 480 ticks per quarter.
    b'M', b'T', b'h', b'd', 0, 0, 0, 6, 0, 0, 0, 1, 0x01, 0xE0, //
    b'M', b'T', b'r', b'k', 0, 0, 0, 23, //
    0x00, 0x90, 0x3C, 0x40, //
    0x83, 0x60, 0x80, 0x3C, 0x00, //
    0x83, 0x60, 0x90, 0x40, 0x40, //
    0x83, 0x60, 0x80, 0x40, 0x00, //
    0x00, 0xFF, 0x2F, 0x00,
];

/// A directory of its own, removed when the test ends.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(test: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("otofu-app-midi-{}-{test}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// Writes `SONG` as `name` and returns its path.
    pub fn song(&self, name: &str) -> PathBuf {
        self.write(name, &SONG)
    }

    /// Writes `bytes` as `name` and returns its path.
    pub fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(Path::new(&self.0));
    }
}
