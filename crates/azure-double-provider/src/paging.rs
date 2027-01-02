//! The positions that one page of a collection holds, and the offset of the next page.
//!
//! Microsoft Graph collections and Key Vault secret lists share this calculation. A proof package
//! also builds this file as its own library, and Verus checks [`page`] against its contract for
//! every count, offset and page size. Filtering, ordering, link encoding, authorization and HTTP
//! stay with the caller, as does the answer to an offset past the end.

#[cfg(feature = "verus")]
use vstd::prelude::*;

use std::num::NonZeroUsize;

/// The positions `start..end` of the results that one page holds, and the offset of the next
/// page when results remain after it.
#[cfg_attr(feature = "verus", vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    /// The first position on the page.
    pub start: usize,
    /// The position after the last one on the page.
    pub end: usize,
    /// The offset of the next page, which is `end` when results remain. It is always past
    /// `start`, so each request for a next page advances or ends the walk.
    pub next: Option<usize>,
}

/// The page of `count` results that starts at offset `start` and holds at most `limit` of them,
/// or `None` when `start` is past the end.
#[cfg_attr(feature = "verus", vstd::prelude::verus_spec(result =>
    ensures
        match result {
            None => start > count,
            Some(page) => start <= count
                && page.start == start
                && page.end == page_end(count as int, start as int, limit.get() as int)
                && page.end - page.start == if limit.get() < count - start {
                    limit.get() as int
                } else {
                    count - start
                }
                && match page.next {
                    Some(next) => start < next && next == page.end && page.end < count,
                    None => page.end == count,
                },
        },
))]
#[must_use]
pub fn page(count: usize, start: usize, limit: NonZeroUsize) -> Option<Page> {
    if start > count {
        return None;
    }
    let limit = limit.get();
    if count - start > limit {
        let end = start + limit;
        Some(Page {
            start,
            end,
            next: Some(end),
        })
    } else {
        Some(Page {
            start,
            end: count,
            next: None,
        })
    }
}

#[cfg(feature = "verus")]
verus! {

/// Where the page that starts at `start` ends, for `count` results and at most `limit` a page.
pub open spec fn page_end(count: int, start: int, limit: int) -> int {
    if count - start > limit {
        start + limit
    } else {
        count
    }
}

/// The positions that a client visits from offset `start` when it follows each next offset
/// until a page has none, in the order the pages return them.
pub open spec fn visited(count: int, start: int, limit: int) -> Seq<int>
    decreases count - start,
{
    if limit <= 0 || start < 0 || start >= count {
        Seq::empty()
    } else {
        let end = page_end(count, start, limit);
        Seq::new((end - start) as nat, |i: int| start + i) + visited(count, end, limit)
    }
}

/// Following next offsets from `start` visits each remaining position once, in order, and
/// stops after the last one.
pub proof fn visits_each_remaining_position_once(count: int, start: int, limit: int)
    requires
        0 <= start <= count,
        limit > 0,
    ensures
        visited(count, start, limit) =~= Seq::new((count - start) as nat, |i: int| start + i),
    decreases count - start,
{
    if start < count {
        visits_each_remaining_position_once(count, page_end(count, start, limit), limit);
    }
}

/// Following next offsets from zero visits every position once, in order, and stops.
pub proof fn visits_every_position_once(count: usize, limit: NonZeroUsize)
    ensures
        visited(count as int, 0, limit.get() as int) =~= Seq::new(count as nat, |i: int| i),
{
    visits_each_remaining_position_once(count as int, 0, limit.get() as int);
}

} // verus!

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use super::{Page, page};

    fn limit(value: usize) -> NonZeroUsize {
        NonZeroUsize::new(value).expect("a positive page size")
    }

    fn of(start: usize, end: usize, next: Option<usize>) -> Page {
        Page { start, end, next }
    }

    #[test]
    fn pages_the_empty_exact_one_extra_and_end_cases() {
        assert_eq!(page(0, 0, limit(1)), Some(of(0, 0, None)));
        assert_eq!(page(0, 1, limit(1)), None);
        assert_eq!(page(3, 0, limit(3)), Some(of(0, 3, None)));
        assert_eq!(page(4, 0, limit(3)), Some(of(0, 3, Some(3))));
        assert_eq!(page(4, 3, limit(3)), Some(of(3, 4, None)));
        assert_eq!(page(4, 4, limit(3)), Some(of(4, 4, None)));
        assert_eq!(page(4, 5, limit(3)), None);
    }

    #[test]
    fn never_wraps_near_the_largest_offset() {
        let max = usize::MAX;
        assert_eq!(page(max, max, limit(1)), Some(of(max, max, None)));
        assert_eq!(page(max, max - 1, limit(max)), Some(of(max - 1, max, None)));
        let next = Some(max - 1);
        assert_eq!(
            page(max, max - 2, limit(1)),
            Some(of(max - 2, max - 1, next))
        );
        assert_eq!(page(max, 0, limit(max - 1)), Some(of(0, max - 1, next)));
        assert_eq!(page(max, 0, limit(max)), Some(of(0, max, None)));
        assert_eq!(page(max - 1, max, limit(1)), None);
    }

    #[test]
    fn following_offsets_from_zero_visits_each_position_once() {
        for count in 0..12 {
            for size in 1..14 {
                let mut visited = Vec::new();
                let mut offset = Some(0);
                while let Some(start) = offset {
                    let page = page(count, start, limit(size)).expect("an offset in range");
                    assert!(page.end - page.start <= size);
                    visited.extend(page.start..page.end);
                    offset = page.next;
                }
                assert_eq!(visited, (0..count).collect::<Vec<_>>(), "{count} by {size}");
            }
        }
    }
}
