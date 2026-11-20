//! Reads every decoded EnigmaXML file (`*.xml`) and every `.musx` container in
//! the directories `OTOFU_MUSX_SAMPLES` lists, separated by `:`, so that scores
//! outside the repository can be checked. Nothing from those files is kept in the repository.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use otofu_format::Imported;
use otofu_model::{DirectionKind, Event, Score, SpannerKind};
use otofu_musx::{MusxError, read_enigma, read_musx};

/// Every `*.xml` and `*.musx` under a directory, in path order.
fn sample_files(directory: &Path, found: &mut Vec<PathBuf>) {
    let mut paths: Vec<_> = fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("{}: {error}", directory.display()))
        .map(|entry| entry.expect("read a directory entry").path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            sample_files(&path, found);
        } else if path.extension().is_some_and(|extension| {
            extension.eq_ignore_ascii_case("xml") || extension.eq_ignore_ascii_case("musx")
        }) {
            found.push(path);
        }
    }
}

/// One row of `counts-otofu.tsv`, after the file name.
fn counts(score: &Score) -> [usize; 16] {
    let mut counts = [0; 16];
    let [
        staves,
        measures,
        chords,
        notes,
        rests,
        tuplets,
        ties,
        slurs,
        hairpins,
        articulations,
        dynamics,
        words,
        lyrics,
        harmonies,
        overfull,
        underfull,
    ] = &mut counts;
    *measures = score
        .parts
        .first()
        .and_then(|part| part.staves.first())
        .map_or(0, |staff| staff.measures.len());
    for part in &score.parts {
        *staves += part.staves.len();
        for spanner in &part.spanners {
            match spanner.kind {
                SpannerKind::Tie => *ties += 1,
                SpannerKind::Slur => *slurs += 1,
                _ => {}
            }
        }
        for staff in &part.staves {
            let mut time = None;
            for (index, measure) in staff.measures.iter().enumerate() {
                time = measure.attributes.time.as_ref().or(time);
                let last = index + 1 == staff.measures.len();
                for voice in &measure.voices {
                    if let Some(time) = time {
                        let length = voice.length(time);
                        if length > time.measure_length() {
                            *overfull += 1;
                        } else if voice.number == 1
                            && length < time.measure_length()
                            && index > 0
                            && !last
                        {
                            *underfull += 1;
                        }
                    }
                    for event in &voice.events {
                        for direction in event.directions() {
                            match direction.kind {
                                DirectionKind::Dynamic(_) => *dynamics += 1,
                                DirectionKind::Words { .. } => *words += 1,
                                DirectionKind::HairpinStart { .. } => *hairpins += 1,
                                DirectionKind::Harmony(_) => *harmonies += 1,
                                _ => {}
                            }
                        }
                        match event {
                            Event::Chord(chord) => {
                                *chords += 1;
                                *notes += chord.notes.len();
                                *tuplets += usize::from(chord.tuplet_start);
                                *articulations += chord.articulations.len();
                                *lyrics += chord.lyrics.len();
                            }
                            Event::Rest(rest) => {
                                *rests += 1;
                                *tuplets += usize::from(rest.tuplet_start);
                            }
                        }
                    }
                }
            }
        }
    }
    counts
}

#[test]
fn samples_read() {
    let Some(directories) = std::env::var_os("OTOFU_MUSX_SAMPLES") else {
        println!("OTOFU_MUSX_SAMPLES not set");
        return;
    };
    // Cargo runs the test inside the package, but the variable names
    // directories from the workspace root.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (mut read, mut failures) = (0, Vec::new());
    let mut table = String::from(
        "file\tstaves\tmeasures\tchords\tnotes\trests\ttuplets\tties\tslurs\thairpins\t\
         articulations\tdynamics\twords\tlyrics\tharmonies\toverfull\tunderfull\n",
    );
    for directory in std::env::split_paths(&directories) {
        let directory = root.join(directory);
        let mut paths = Vec::new();
        sample_files(&directory, &mut paths);
        for path in paths {
            let name = path
                .strip_prefix(&directory)
                .expect("a file under its directory")
                .display()
                .to_string();
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    read += 1;
                    failures.push(format!("{name}: {error}"));
                    continue;
                }
            };
            let imported = if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("musx"))
            {
                read_musx(&bytes)
            } else {
                match String::from_utf8(bytes) {
                    Ok(text) => read_enigma(&text),
                    Err(_) => Err(MusxError::Encoding),
                }
            };
            match imported {
                // An XML file that is not Finale's is not a sample.
                Err(MusxError::NotEnigma(_)) => {}
                Err(error) => {
                    read += 1;
                    failures.push(format!("{name}: {error}"));
                }
                Ok(Imported { score, .. }) => {
                    read += 1;
                    let problems = otofu_document::lint(&score);
                    if !problems.is_empty() {
                        failures.push(format!("{name}: {} lint problems", problems.len()));
                    }
                    write!(table, "{name}").expect("write to a string");
                    for count in counts(&score) {
                        write!(table, "\t{count}").expect("write to a string");
                    }
                    table.push('\n');
                }
            }
        }
    }

    let out = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("the target directory has a parent")
        .join("musx-samples");
    fs::create_dir_all(&out).expect("create the samples directory");
    fs::write(out.join("counts-otofu.tsv"), table).expect("write the counts");

    println!("read {read} files, {} failed", failures.len());
    for failure in &failures {
        println!("{failure}");
    }
    assert!(failures.is_empty(), "{} samples failed", failures.len());
    assert!(
        read > 0,
        "OTOFU_MUSX_SAMPLES holds no EnigmaXML or .musx files"
    );
}
