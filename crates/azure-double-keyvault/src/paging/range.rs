//! The bounds and next offset for one Key Vault secret page.

#[cfg(feature = "verus")]
use vstd::prelude::*;

/// The item range returned by a page and its next offset when items remain.
#[cfg_attr(feature = "verus", vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PageRange {
    /// The first item returned by the page.
    pub(crate) start: usize,
    /// The item after the last item returned by the page.
    pub(crate) end: usize,
    /// The offset of the next page, when more items remain.
    pub(crate) next: Option<usize>,
}

/// The range of the page at `offset` for `count` items and a validated page size.
#[cfg_attr(
    feature = "verus",
    vstd::prelude::verus_spec(result =>
        requires 1 <= limit <= 25,
        ensures
            result.start as int == if offset < count { offset as int } else { count as int },
            result.end as int == page_end(count as int, offset as int, limit as int),
            result.start <= result.end <= count,
            result.end as int - result.start as int
                == if (limit as int) < count as int - result.start as int {
                    limit as int
                } else {
                    count as int - result.start as int
                },
            match result.next {
                Some(next) => result.start < next && next == result.end && result.end < count,
                None => result.end == count,
            },
    )
)]
pub(crate) fn page_range(count: usize, offset: usize, limit: usize) -> PageRange {
    let start = if offset < count { offset } else { count };
    if count - start > limit {
        let end = start + limit;
        PageRange {
            start,
            end,
            next: Some(end),
        }
    } else {
        PageRange {
            start,
            end: count,
            next: None,
        }
    }
}

#[cfg(feature = "verus")]
verus! {

/// The end of the page at `offset`, including the empty page at or beyond `count`.
pub open spec fn page_end(count: int, offset: int, limit: int) -> int {
    let start = if offset < count { offset } else { count };
    if count - start > limit {
        start + limit
    } else {
        count
    }
}

/// The ordered positions visited by following the page ranges from `offset`.
pub open spec fn visited(count: int, offset: int, limit: int) -> Seq<int>
    decreases count - offset,
{
    if limit <= 0 || offset < 0 || offset >= count {
        Seq::empty()
    } else {
        let end = page_end(count, offset, limit);
        Seq::new((end - offset) as nat, |i: int| offset + i)
            + visited(count, end, limit)
    }
}

/// Following page offsets from `offset` visits each remaining position once, in order.
pub proof fn visits_each_remaining_position_once(count: int, offset: int, limit: int)
    requires
        0 <= offset <= count,
        1 <= limit <= 25,
    ensures
        visited(count, offset, limit)
            =~= Seq::new((count - offset) as nat, |i: int| offset + i),
    decreases count - offset,
{
    if offset < count {
        visits_each_remaining_position_once(count, page_end(count, offset, limit), limit);
    }
}

/// Following page offsets from zero visits every position once and ends.
pub proof fn visits_every_position_once(count: usize, limit: usize)
    requires 1 <= limit <= 25,
    ensures
        visited(count as int, 0, limit as int)
            =~= Seq::new(count as nat, |i: int| i),
{
    visits_each_remaining_position_once(count as int, 0, limit as int);
}

} // verus!

#[cfg(test)]
mod tests {
    use super::{PageRange, page_range};

    fn of(start: usize, end: usize, next: Option<usize>) -> PageRange {
        PageRange { start, end, next }
    }

    #[test]
    fn ranges_cover_full_partial_and_final_pages() {
        assert_eq!(page_range(0, 0, 1), of(0, 0, None));
        assert_eq!(page_range(4, 0, 4), of(0, 4, None));
        assert_eq!(page_range(5, 0, 4), of(0, 4, Some(4)));
        assert_eq!(page_range(5, 4, 4), of(4, 5, None));
        assert_eq!(page_range(5, 5, 4), of(5, 5, None));
        assert_eq!(page_range(5, 8, 4), of(5, 5, None));
    }

    #[test]
    fn ranges_do_not_overflow_at_the_largest_count() {
        let max = usize::MAX;
        assert_eq!(page_range(max, max, 1), of(max, max, None));
        assert_eq!(page_range(max, max - 1, 25), of(max - 1, max, None));
        assert_eq!(
            page_range(max, max - 26, 25),
            of(max - 26, max - 1, Some(max - 1))
        );
    }

    #[test]
    fn following_offsets_visits_every_item_once_for_each_page_size() {
        for count in 0..12 {
            for limit in 1..=25 {
                let mut visited = Vec::new();
                let mut offset = 0;
                loop {
                    let page = page_range(count, offset, limit);
                    visited.extend(page.start..page.end);
                    let Some(next) = page.next else {
                        break;
                    };
                    offset = next;
                }
                assert_eq!(
                    visited,
                    (0..count).collect::<Vec<_>>(),
                    "{count} by {limit}"
                );
            }
        }
    }
}
