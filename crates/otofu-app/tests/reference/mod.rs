//! Snapshot references are not kept in git, so a missing one is made from the
//! current rendering instead of failing the test.

use std::fs;

use egui_kittest::Harness;

pub trait HarnessExt {
    /// Like `snapshot`, but a missing reference is written first, so that the
    /// first run on a fresh clone passes. An existing reference is compared
    /// as usual, and `UPDATE_SNAPSHOTS` still replaces it.
    fn snapshot_or_create(&mut self, name: impl Into<String>);
}

impl<State> HarnessExt for Harness<'_, State> {
    fn snapshot_or_create(&mut self, name: impl Into<String>) {
        let name = name.into();
        let path = self.options().output_path.join(format!("{name}.png"));
        if !path.exists() {
            let image = self.render().expect("render the snapshot reference");
            fs::create_dir_all(path.parent().expect("reference path has a parent")).unwrap();
            image.save(&path).unwrap();
            eprintln!("created snapshot reference {}", path.display());
        }
        // Still compared, so the accessibility check and the result handling stay as before.
        self.snapshot(name);
    }
}
