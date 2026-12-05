//! Recovery copies of unsaved documents.
//!
//! A directory holds, per running process, `<slot>.lock`, `<slot>.otofu` (the
//! copy) and `<slot>.name` (the document's name). An exclusive lock on the
//! lock file marks the slot as live, and the operating system releases it when
//! the process goes, however it goes. A lock file that can be locked, with a
//! copy beside it, is a copy to offer.

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Seconds of quiet after an edit before the copy is written.
pub const QUIET: f64 = 2.0;
/// The longest an edit waits for its copy while edits keep coming.
pub const LONGEST: f64 = 30.0;

const UNTITLED: &str = "untitled.otofu";

/// When to write the copy, by egui's input time in seconds.
#[derive(Debug, Clone)]
pub struct Schedule {
    seen: u64,
    oldest: Option<f64>,
    latest: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Poll {
    /// Nothing waits to be written.
    Idle,
    /// Write now.
    Write,
    /// Ask for a frame this many seconds from now.
    Wait(f64),
}

impl Schedule {
    /// Nothing waits; `revision` is taken as already kept.
    pub fn new(revision: u64) -> Self {
        Schedule {
            seen: revision,
            oldest: None,
            latest: 0.0,
        }
    }

    /// Notes the document's revision at `now`. A revision different from the
    /// last one seen is a change. Due at the earlier of the latest change +
    /// `QUIET` and the oldest unwritten change + `LONGEST`.
    pub fn poll(&mut self, revision: u64, now: f64) -> Poll {
        if revision != self.seen {
            self.seen = revision;
            self.oldest.get_or_insert(now);
            self.latest = now;
        }
        let Some(oldest) = self.oldest else {
            return Poll::Idle;
        };
        let due = (self.latest + QUIET).min(oldest + LONGEST);
        if now >= due {
            Poll::Write
        } else {
            Poll::Wait(due - now)
        }
    }

    /// The copy was written: nothing waits until the next change.
    pub fn wrote(&mut self) {
        self.oldest = None;
    }
}

/// Writes `bytes` to `path` through a `.tmp` file renamed into place, so a
/// reader never sees a torn copy.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let written = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Removes `path`; a file that is already gone is what was wanted.
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// This process's slot, held by an exclusive lock on its lock file for as
/// long as the value lives.
#[derive(Debug)]
pub struct Recovery {
    dir: PathBuf,
    slot: String,
    // Taken in `drop`, since Windows will not remove a file that is open.
    lock: Option<File>,
    has_copy: bool,
}

impl Recovery {
    /// `recovery/` in the directory eframe keeps the app's settings in;
    /// `None` where the platform has none.
    pub fn app_dir() -> Option<PathBuf> {
        eframe::storage_dir("Otofu").map(|dir| dir.join("recovery"))
    }

    /// Creates `dir` if needed and claims a new slot in it.
    pub fn claim(dir: &Path) -> io::Result<Recovery> {
        fs::create_dir_all(dir)?;
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_millis();
        let slot = format!("{}-{millis}", std::process::id());
        // Locked under a `.lock.tmp` name and renamed, so the lock is already
        // held when `<slot>.lock` appears; `orphans` would otherwise find the
        // new file unlocked and remove it.
        let pending = dir.join(format!("{slot}.lock.tmp"));
        let lock = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending)?;
        let claimed = lock
            .try_lock()
            .map_err(|error| match error {
                TryLockError::Error(error) => error,
                TryLockError::WouldBlock => {
                    io::Error::new(io::ErrorKind::WouldBlock, "slot is locked")
                }
            })
            .and_then(|()| fs::rename(&pending, dir.join(format!("{slot}.lock"))));
        if let Err(error) = claimed {
            drop(lock);
            let _ = remove(&pending);
            return Err(error);
        }
        Ok(Recovery {
            dir: dir.to_path_buf(),
            slot,
            lock: Some(lock),
            has_copy: false,
        })
    }

    fn file(&self, extension: &str) -> PathBuf {
        self.dir.join(format!("{}.{extension}", self.slot))
    }

    /// Writes the copy and the name, each through a `.tmp` file renamed into
    /// place.
    pub fn write(&mut self, bytes: &[u8], name: &str) -> io::Result<()> {
        // The name first: a crash between the two leaves a slot with no copy,
        // which is cleaned up, rather than a copy under the wrong name.
        replace(&self.file("name"), name.as_bytes())?;
        replace(&self.file("otofu"), bytes)?;
        self.has_copy = true;
        Ok(())
    }

    /// Removes the copy and the name, if written. The slot stays claimed.
    pub fn clear(&mut self) -> io::Result<()> {
        if !self.has_copy {
            return Ok(());
        }
        remove(&self.file("otofu"))?;
        remove(&self.file("name"))?;
        self.has_copy = false;
        Ok(())
    }

    /// Whether a copy of this slot is on disk.
    pub fn holds_copy(&self) -> bool {
        self.has_copy
    }
}

impl Drop for Recovery {
    /// Closes the lock, then removes the lock file unless a copy is left: the
    /// copy is found through its lock file, and only `clear` removes it.
    fn drop(&mut self) {
        drop(self.lock.take());
        if !self.has_copy {
            let _ = remove(&self.file("lock"));
        }
    }
}

/// A copy whose process is gone, locked by this process while it is offered.
#[derive(Debug)]
pub struct Orphan {
    dir: PathBuf,
    slot: String,
    lock: File,
    name: String,
    modified: SystemTime,
}

impl Orphan {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn bytes(&self) -> io::Result<Vec<u8>> {
        fs::read(self.dir.join(format!("{}.otofu", self.slot)))
    }

    /// Removes the copy and the name, then closes and removes the lock file.
    pub fn discard(self) -> io::Result<()> {
        remove(&self.dir.join(format!("{}.otofu", self.slot)))?;
        remove(&self.dir.join(format!("{}.name", self.slot)))?;
        drop(self.lock);
        remove(&self.dir.join(format!("{}.lock", self.slot)))
    }
}

/// The copies in `dir` that no running Otofu holds, newest first.
pub fn orphans(dir: &Path) -> Vec<Orphan> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
        if path.extension().is_none_or(|extension| extension != "lock") {
            continue;
        }
        let Some(slot) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        // A lock held elsewhere is a live process; any other failure leaves
        // the slot alone, since it cannot be told from one.
        let Ok(lock) = OpenOptions::new().write(true).open(&path) else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        let copy = dir.join(format!("{slot}.otofu"));
        let name_file = dir.join(format!("{slot}.name"));
        // A write cut short by a crash leaves its `.tmp` file behind.
        let _ = remove(&dir.join(format!("{slot}.otofu.tmp")));
        let _ = remove(&dir.join(format!("{slot}.name.tmp")));
        let Ok(modified) = fs::metadata(&copy).and_then(|meta| meta.modified()) else {
            // A process that exited or crashed with nothing unsaved.
            if !copy.exists() {
                drop(lock);
                let _ = remove(&name_file);
                let _ = remove(&path);
            }
            continue;
        };
        let name = fs::read_to_string(&name_file)
            .ok()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| UNTITLED.to_string());
        found.push(Orphan {
            dir: dir.to_path_buf(),
            slot: slot.to_string(),
            lock,
            name,
            modified,
        });
    }
    found.sort_by_key(|orphan| std::cmp::Reverse(orphan.modified));
    found
}
