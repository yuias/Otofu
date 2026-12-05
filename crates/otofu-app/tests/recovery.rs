//! A copy outlives the process that wrote it, and only a copy no running
//! process holds is offered.

use std::{
    fs,
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

use otofu_app::recovery::{Poll, Recovery, Schedule, orphans};

/// A directory of its own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("otofu-app-recovery-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn files(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_schedule_writes_after_a_pause_or_at_the_cap() {
    let mut schedule = Schedule::new(0);
    assert_eq!(schedule.poll(0, 0.0), Poll::Idle);
    assert_eq!(schedule.poll(1, 1.0), Poll::Wait(2.0));
    assert_eq!(schedule.poll(1, 3.0), Poll::Write);
    schedule.wrote();
    assert_eq!(schedule.poll(1, 4.0), Poll::Idle);

    // An edit every second never pauses long enough, so the cap decides.
    let mut revision = 1;
    for t in 10..40 {
        revision += 1;
        assert!(
            matches!(schedule.poll(revision, f64::from(t)), Poll::Wait(_)),
            "written early at t = {t}"
        );
    }
    revision += 1;
    assert_eq!(schedule.poll(revision, 40.0), Poll::Write);
}

#[test]
fn a_claimed_slot_is_not_an_orphan() {
    let scratch = Scratch::new("claimed");
    let mut slot = Recovery::claim(scratch.path()).unwrap();
    slot.write(b"abc", "Sonata.otofu").unwrap();
    assert!(orphans(scratch.path()).is_empty());
}

#[test]
fn a_dropped_slot_with_a_copy_is_an_orphan() {
    let scratch = Scratch::new("dropped");
    let mut slot = Recovery::claim(scratch.path()).unwrap();
    slot.write(b"abc", "Sonata.otofu").unwrap();
    drop(slot);

    let mut found = orphans(scratch.path());
    assert_eq!(found.len(), 1);
    let orphan = found.pop().unwrap();
    assert_eq!(orphan.name(), "Sonata.otofu");
    assert_eq!(orphan.bytes().unwrap(), b"abc");

    // The first orphan holds the lock, so the copy is not offered twice.
    assert!(orphans(scratch.path()).is_empty());

    orphan.discard().unwrap();
    assert_eq!(scratch.files(), 0);
}

#[test]
fn a_cleared_slot_leaves_nothing_to_offer() {
    let scratch = Scratch::new("cleared");
    let mut slot = Recovery::claim(scratch.path()).unwrap();
    slot.write(b"abc", "Sonata.otofu").unwrap();
    assert!(slot.holds_copy());
    slot.clear().unwrap();
    assert!(!slot.holds_copy());
    drop(slot);
    assert!(orphans(scratch.path()).is_empty());
    assert_eq!(scratch.files(), 0);
}

#[test]
fn orphans_come_newest_first() {
    let scratch = Scratch::new("newest");
    let mut older = Recovery::claim(scratch.path()).unwrap();
    older.write(b"1", "Older.otofu").unwrap();
    drop(older);
    sleep(Duration::from_millis(20));
    let mut newer = Recovery::claim(scratch.path()).unwrap();
    newer.write(b"2", "Newer.otofu").unwrap();
    drop(newer);

    let names: Vec<String> = orphans(scratch.path())
        .iter()
        .map(|orphan| orphan.name().to_string())
        .collect();
    assert_eq!(names, ["Newer.otofu", "Older.otofu"]);
}

#[test]
fn a_copy_without_a_name_is_untitled() {
    let scratch = Scratch::new("untitled");
    let mut slot = Recovery::claim(scratch.path()).unwrap();
    slot.write(b"abc", "Sonata.otofu").unwrap();
    drop(slot);
    for entry in fs::read_dir(scratch.path()).unwrap() {
        let path = entry.unwrap().path();
        if path
            .extension()
            .is_some_and(|extension| extension == "name")
        {
            fs::remove_file(path).unwrap();
        }
    }
    let found = orphans(scratch.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name(), "untitled.otofu");
}
