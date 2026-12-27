use super::blocks::{Block, unsupported};
use super::shown::Written;
use crate::finding::Finding;
use crate::form::{self, Item, ItemValue};
use otofu_model::{Beats, Score};

/// The bar items of the script, each of which has to say what is so already.
pub(super) fn items(
    score: &Score,
    written: &Written,
    blocks: &[Block],
    findings: &mut Vec<Finding>,
) {
    let mut key = None;
    let mut time = None;
    // The key and metre in force at each bar.
    let in_force: Vec<(Option<i8>, Option<String>)> = written
        .bars
        .iter()
        .map(|bar| {
            for item in &bar.items {
                match &item.value {
                    ItemValue::Key(fifths) => key = Some(*fifths),
                    ItemValue::Time(said) => time = Some(form::metre(said)),
                    _ => {}
                }
            }
            (key, time.clone())
        })
        .collect();
    for block in blocks {
        let (Some(shown), Some((key, time))) =
            (written.bars.get(block.bar), in_force.get(block.bar))
        else {
            continue;
        };
        let top = score
            .parts
            .first()
            .and_then(|part| part.staves.first())
            .and_then(|staff| staff.measures.get(block.bar));
        for &(item, line) in &block.items {
            let one = |held: &Item| held.value.word() == item.value.word();
            let holds = match &item.value {
                ItemValue::Key(said) => *key == Some(*said),
                ItemValue::Time(said) => time.as_ref() == Some(&form::metre(said)),
                ItemValue::Barline(Some(barline)) => {
                    top.is_some_and(|top| top.right_barline == *barline)
                }
                ItemValue::Tempo(None)
                | ItemValue::TempoChange(None)
                | ItemValue::Rehearsal(None)
                | ItemValue::Metronome(None)
                | ItemValue::Sign(None) => !shown
                    .items
                    .iter()
                    .any(|held| one(held) && held.beat == item.beat),
                ItemValue::Repeat(None)
                | ItemValue::Times(None)
                | ItemValue::Ending(None)
                | ItemValue::Barline(None) => !shown.items.iter().any(one),
                // A sign given no beat stands wherever it stands.
                ItemValue::Sign(_) if item.beat == Beats::from_integer(0) => {
                    shown.items.iter().any(|held| held.value == item.value)
                }
                _ => shown.items.contains(item),
            };
            if !holds {
                let mut finding =
                    unsupported(line, &format!("{}=", item.value.word())).at_bar(score, block.bar);
                finding.line = (line > 0).then_some(line);
                findings.push(finding);
            }
        }
    }
}
