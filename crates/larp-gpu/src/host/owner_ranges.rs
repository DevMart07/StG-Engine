//! Address index for repeated ownership queries against a submission snapshot.
//! The snapshot is immutable while a card plan is built. It includes owner
//! zero for readbacks, just like the sequential checks.

type Range = (usize, usize, usize);

#[derive(Clone, Copy)]
struct End {
    owner: usize,
    at: usize,
}

#[derive(Clone, Copy, Default)]
struct Farthest {
    first: Option<End>,
    second: Option<End>,
}

impl Farthest {
    fn add(&mut self, end: End) {
        if self.first.is_none_or(|first| end.at > first.at) {
            if self.first.is_some_and(|first| first.owner != end.owner) {
                self.second = self.first;
            }
            self.first = Some(end);
        } else if self.first.is_some_and(|first| first.owner != end.owner)
            && self.second.is_none_or(|second| end.at > second.at)
        {
            self.second = Some(end);
        }
    }

    fn other(self, owner: usize, from: usize) -> bool {
        self.first
            .filter(|end| end.owner != owner)
            .or(self.second.filter(|end| end.owner != owner))
            .is_some_and(|end| end.at > from)
    }

    fn sole(self, from: usize) -> Option<usize> {
        self.first
            .filter(|end| end.at > from && self.second.is_none_or(|other| other.at <= from))
            .map(|end| end.owner)
    }
}

#[derive(Default)]
pub(super) struct OwnerIndex {
    prefixes: Vec<(usize, Farthest)>,
}

impl OwnerIndex {
    fn build(&mut self, ranges: &[Range]) {
        self.prefixes.clear();
        self.prefixes
            .extend(ranges.iter().map(|&(owner, from, to)| {
                (
                    from,
                    Farthest {
                        first: Some(End { owner, at: to }),
                        second: None,
                    },
                )
            }));
        self.prefixes.sort_unstable_by_key(|&(from, _)| from);
        let mut ends = Farthest::default();
        for (_, prefix) in &mut self.prefixes {
            ends.add(prefix.first.expect("one entry per input range"));
            *prefix = ends;
        }
    }

    // Among ranges starting before `to`, only the two latest endpoints
    // from distinct owners matter. An endpoint after `from` overlaps.
    // Keeping two also handles excluding whichever owner has the latest end.
    fn at(&self, to: usize) -> Farthest {
        let limit = self.prefixes.partition_point(|&(from, _)| from < to);
        if limit == 0 {
            Farthest::default()
        } else {
            self.prefixes[limit - 1].1
        }
    }

    pub(super) fn clear(&mut self) {
        self.prefixes.clear();
        // A single large flight should not permanently grow thread-local scratch.
        if self.prefixes.capacity() > 4096 {
            self.prefixes = Vec::new();
        }
    }
}

pub(super) struct OwnerQueries<'a> {
    ranges: &'a [Range],
    index: &'a mut OwnerIndex,
    eligible: bool,
    linear_work: usize,
    pub(super) checks: u64,
    pub(super) built: bool,
}

impl<'a> OwnerQueries<'a> {
    pub(super) fn new(ranges: &'a [Range], index: &'a mut OwnerIndex, enabled: bool) -> Self {
        Self {
            ranges,
            index,
            eligible: enabled && ranges.len() >= 32,
            linear_work: 0,
            checks: 0,
            built: false,
        }
    }

    fn lookup(&mut self, to: usize) -> Option<Farthest> {
        self.checks += 1;
        // Build only after the actual scans justify the sort. Many overlapping
        // intervals can make the linear checks short even in a large plan.
        if self.eligible
            && !self.built
            && self.linear_work >= self.ranges.len().saturating_mul(8)
            && self.linear_work >= (self.checks as usize).saturating_mul(12)
        {
            self.index.build(self.ranges);
            self.built = true;
        }
        self.built.then(|| self.index.at(to))
    }

    pub(super) fn other(&mut self, owner: usize, from: usize, to: usize) -> bool {
        if let Some(prefix) = self.lookup(to) {
            return prefix.other(owner, from);
        }
        let matches = |&(o, a, b): &Range| o != owner && a < to && b > from;
        if !self.eligible {
            return self.ranges.iter().any(matches);
        }
        let first = self.ranges.iter().position(matches);
        self.linear_work = self
            .linear_work
            .saturating_add(first.map_or(self.ranges.len(), |at| at + 1));
        first.is_some()
    }

    pub(super) fn sole(&mut self, from: usize, to: usize) -> Option<usize> {
        if let Some(prefix) = self.lookup(to) {
            return prefix.sole(from);
        }
        let intersects = |&&(_, a, b): &&Range| a < to && b > from;
        if !self.eligible {
            let mut owners = self
                .ranges
                .iter()
                .filter(intersects)
                .map(|&(owner, _, _)| owner);
            let first = owners.next()?;
            return owners.all(|owner| owner == first).then_some(first);
        }
        let mut owner = None;
        for (i, &(o, a, b)) in self.ranges.iter().enumerate() {
            if a < to && b > from {
                if owner.is_some_and(|first| first != o) {
                    self.linear_work = self.linear_work.saturating_add(i + 1);
                    return None;
                }
                owner = Some(o);
            }
        }
        self.linear_work = self.linear_work.saturating_add(self.ranges.len());
        owner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_queries_match_the_old_planner() {
        let mut seed = 43_u64;
        let mut n = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) as usize
        };
        let mut scratch = OwnerIndex::default();
        let mut linear = OwnerIndex::default();
        for count in [0, 7, 32, 63, 512] {
            for keys in [1, 2, 11] {
                let mut ranges: Vec<_> = (0..count)
                    .map(|_| {
                        let start = n() % 4096;
                        (n() % keys, start, start + 1 + n() % 140)
                    })
                    .collect();
                ranges.sort_unstable_by_key(|range| range.0);
                let mut indexed = OwnerQueries::new(&ranges, &mut scratch, true);
                let mut reference = OwnerQueries::new(&ranges, &mut linear, false);
                for _ in 0..4000 {
                    let from = n() % 4250;
                    let to = from + n() % 180;
                    let owner = n() % keys;
                    assert_eq!(
                        indexed.other(owner, from, to),
                        reference.other(owner, from, to)
                    );
                    assert_eq!(indexed.sole(from, to), reference.sole(from, to));
                }
                assert_eq!(indexed.built, count >= 32);
                scratch.clear();
            }
        }
    }

    #[test]
    fn boundary_ties_and_readbacks_keep_distinct_owners() {
        let mut index = OwnerIndex::default();
        index.build(&[(1, 2, 22), (1, 3, 25), (0, 8, 24), (3, 24, 25)]);
        assert_eq!(index.at(8).sole(4), Some(1));
        assert_eq!(index.at(9).sole(8), None);
        assert!(index.at(9).other(1, 8));
        assert!(!index.at(24).other(1, 24));
        assert_eq!(index.at(25).sole(24), None);
        assert!(!index.at(25).other(3, 25));
    }
}
