//! Which measure a beat falls in, and how strong a boundary sits where.
//!
//! A written piece may only cross a boundary it is at least as strong as (see
//! [`interior_boundaries`] and the split rules in `write.rs`), so the levels
//! computed here are the table the splitter reads from rather than a rule of
//! their own.

use otofu_model::{Beats, TimeSignature};

/// A metre that may change partway through a piece.
///
/// `changes` names the measure index each new [`TimeSignature`] starts at;
/// the last entry's metre repeats for every measure after it, which is what
/// lets a piece extend arbitrarily far without naming every measure. Entries
/// are expected sorted by index and to start at 0 — [`MetreMap::new`] sorts
/// defensively, since a caller that got the order wrong would otherwise read
/// silently wrong metres rather than seeing the mistake.
///
/// `min_measures`, set through [`MetreMap::with_measures`], asks `write` and
/// `quantise` to lay out at least that many measures even where the spans or
/// notes given to them would reach fewer (or none at all).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetreMap {
    changes: Vec<(usize, TimeSignature)>,
    min_measures: usize,
}

impl MetreMap {
    /// A map from every time signature change, indexed by the measure it
    /// starts at. Sorts `changes` by that index rather than trusting the
    /// caller got the order right, so a mis-ordered list is read correctly
    /// instead of producing silently wrong metres.
    pub fn new(mut changes: Vec<(usize, TimeSignature)>) -> Self {
        changes.sort_by_key(|(index, _)| *index);
        Self {
            changes,
            min_measures: 0,
        }
    }

    /// A map that never changes metre.
    pub fn constant(time: TimeSignature) -> Self {
        Self::new(vec![(0, time)])
    }

    /// Asks `write` and `quantise` to lay out at least this many measures,
    /// padded with whole-bar rests past wherever the spans or notes given to
    /// them would otherwise reach — including an empty input, which without
    /// this answers zero measures rather than empty ones. Lets a caller that
    /// writes one staff at a time, such as an importer, keep every staff's
    /// measure count equal.
    pub fn with_measures(mut self, min_measures: usize) -> Self {
        self.min_measures = min_measures;
        self
    }

    /// The minimum measure count [`MetreMap::with_measures`] asked for;
    /// zero, its default, asks for nothing beyond what the input reaches.
    pub(crate) fn min_measures(&self) -> usize {
        self.min_measures
    }

    /// The metre in force at this measure.
    ///
    /// Falls back to the first entry for an index before it names any metre
    /// — a caller that did not start its map at measure 0 gets what it has
    /// rather than a panic — and to [`TimeSignature::Free`] for an empty map.
    pub fn at(&self, measure: usize) -> TimeSignature {
        match self
            .changes
            .iter()
            .rposition(|(index, _)| *index <= measure)
        {
            Some(position) => self.changes[position].1.clone(),
            None => self
                .changes
                .first()
                .map_or(TimeSignature::Free, |(_, time)| time.clone()),
        }
    }
}

/// Every interior boundary of a measure in this metre, with its level.
///
/// Barlines (level 0) are not included: they bound every measure and are
/// handled by splitting at them before a piece ever reaches this table. Levels
/// finer than a beat (subdivisions) never force a split — see N2 in
/// `write.rs` — so they are not represented here either.
///
/// An additive metre (`groups().len() > 1`, such as `3+2/8`) is bounded at
/// each group start, at level 1. A level-2 boundary at each group's own
/// subdivisions would duplicate these level-1 group-start positions rather
/// than add a distinct set, so it is not implemented separately.
///
/// An ungrouped metre is bounded at every beat ([`TimeSignature::beat_length`],
/// which is already the dotted unit in a compound metre), at level 2, except
/// that the beat at the exact middle of the bar is promoted to level 1 when
/// the beat count is even and at least four — matching the engraver's own
/// notion of a "middle of the bar" so a tie and a beam never disagree about
/// where one sits.
pub(crate) fn interior_boundaries(time: &TimeSignature) -> Vec<(Beats, u8)> {
    let groups = time.groups();
    if groups.len() > 1 {
        let beat_type = time.beat_type().max(1) as i64;
        let mut boundaries = Vec::with_capacity(groups.len() - 1);
        let mut at = Beats::from_integer(0);
        for &group in &groups[..groups.len() - 1] {
            at += Beats::new(group as i64, beat_type);
            boundaries.push((at, 1));
        }
        return boundaries;
    }
    if !time.is_printed() {
        // Senza misura has no beat to bound by; callers reject this metre
        // before ever asking for its boundaries.
        return Vec::new();
    }

    let beat = time.beat_length();
    let measure_length = time.measure_length();
    let beat_count = (measure_length / beat).to_integer();
    let middle = (beat_count % 2 == 0 && beat_count >= 4)
        .then(|| beat * Beats::from_integer(beat_count / 2));

    let mut boundaries = Vec::new();
    let mut at = beat;
    while at < measure_length {
        let level = if Some(at) == middle { 1 } else { 2 };
        boundaries.push((at, level));
        at += beat;
    }
    boundaries
}

/// Whether this ungrouped metre beats in the dotted unit `beam.rs` decides
/// compound metres beat in — `beat_length`'s numerator is 3 rather than 1
/// exactly when it does.
///
/// Only meaningful for N3, which only ever asks about an ungrouped metre: an
/// additive one is handled by its own branch above.
pub(crate) fn is_compound(time: &TimeSignature) -> bool {
    time.groups().len() <= 1 && *time.beat_length().numer() == 3
}

/// Whether a triplet beat, N4 (Soften Syncopations), or a dotted-rest merge
/// makes sense in this metre: no additive grouping, and not already compound
/// — a metre that already divides its beat into three has no single "beat"
/// left for one of these rules to name uniformly. Triplet beats and N4 are
/// each stated as never applying in a compound metre; extending the same
/// gate to additive metres, where a "beat" is a group of uneven size rather
/// than a repeating unit, follows the same reasoning.
pub(crate) fn is_simple_ungrouped(time: &TimeSignature) -> bool {
    time.groups().len() <= 1 && !is_compound(time)
}

/// Every beat edge of a measure: the barlines and every interior boundary
/// [`interior_boundaries`] names, regardless of level — the closed boxes
/// triplet-beat detection and rest-visibility splitting need.
pub(crate) fn beat_edges(time: &TimeSignature) -> Vec<Beats> {
    let mut edges = vec![Beats::from_integer(0)];
    edges.extend(interior_boundaries(time).into_iter().map(|(pos, _)| pos));
    edges.push(time.measure_length());
    edges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_middle_of_the_bar_appears_only_when_the_beat_count_is_even_and_at_least_four() {
        assert_eq!(
            interior_boundaries(&TimeSignature::new(4, 4)),
            vec![
                (Beats::new(1, 4), 2),
                (Beats::new(1, 2), 1),
                (Beats::new(3, 4), 2)
            ]
        );
        assert_eq!(
            interior_boundaries(&TimeSignature::new(3, 4)),
            vec![(Beats::new(1, 4), 2), (Beats::new(1, 2), 2)]
        );
        assert_eq!(
            interior_boundaries(&TimeSignature::new(2, 2)),
            vec![(Beats::new(1, 2), 2)]
        );
    }

    #[test]
    fn a_compound_metre_bounds_at_the_dotted_beat() {
        assert_eq!(
            interior_boundaries(&TimeSignature::new(6, 8)),
            vec![(Beats::new(3, 8), 2)]
        );
        assert_eq!(
            interior_boundaries(&TimeSignature::new(12, 8)),
            vec![
                (Beats::new(3, 8), 2),
                (Beats::new(3, 4), 1),
                (Beats::new(9, 8), 2),
            ]
        );
    }

    #[test]
    fn an_additive_metre_bounds_at_its_group_starts_only() {
        assert_eq!(
            interior_boundaries(&TimeSignature::grouped(vec![3, 2], 8)),
            vec![(Beats::new(3, 8), 1)]
        );
    }

    #[test]
    fn ungrouped_five_and_seven_have_no_middle() {
        assert!(
            interior_boundaries(&TimeSignature::new(5, 4))
                .iter()
                .all(|(_, level)| *level != 1)
        );
        assert!(
            interior_boundaries(&TimeSignature::new(7, 4))
                .iter()
                .all(|(_, level)| *level != 1)
        );
    }

    #[test]
    fn beat_edges_bracket_every_interior_boundary_with_the_barlines() {
        assert_eq!(
            beat_edges(&TimeSignature::new(4, 4)),
            vec![
                Beats::from_integer(0),
                Beats::new(1, 4),
                Beats::new(1, 2),
                Beats::new(3, 4),
                Beats::from_integer(1),
            ]
        );
    }

    #[test]
    fn only_an_ungrouped_non_compound_metre_is_simple() {
        assert!(is_simple_ungrouped(&TimeSignature::new(4, 4)));
        assert!(is_simple_ungrouped(&TimeSignature::new(5, 4)));
        assert!(!is_simple_ungrouped(&TimeSignature::new(6, 8)));
        assert!(!is_simple_ungrouped(&TimeSignature::grouped(vec![3, 2], 8)));
    }

    #[test]
    fn free_metre_has_no_boundaries() {
        assert!(interior_boundaries(&TimeSignature::Free).is_empty());
    }

    #[test]
    fn with_measures_sets_the_minimum_a_constant_map_defaults_to_zero() {
        let map = MetreMap::constant(TimeSignature::new(4, 4));
        assert_eq!(map.min_measures(), 0);
        let padded = map.with_measures(8);
        assert_eq!(padded.min_measures(), 8);
    }

    #[test]
    fn the_last_metre_change_repeats() {
        let map = MetreMap::new(vec![
            (0, TimeSignature::new(4, 4)),
            (2, TimeSignature::new(3, 4)),
        ]);
        assert_eq!(map.at(0), TimeSignature::new(4, 4));
        assert_eq!(map.at(1), TimeSignature::new(4, 4));
        assert_eq!(map.at(2), TimeSignature::new(3, 4));
        assert_eq!(map.at(100), TimeSignature::new(3, 4));
    }
}
