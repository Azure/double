//! Exhaustive checks of the runner protocol model within its bounds: the five properties hold,
//! the states that make recovery hard are reached, and each deliberately faulty runner breaks
//! the property it targets.
#![cfg(test)]

use factory_runner_model::{Bounds, Fault, Finding, Kind, Report, check};

/// About three steps, one of them side-effecting, two crashes, one failed write, and one budget
/// increase, starting from a budget that runs short and one that covers a passing run.
fn bounds() -> Bounds {
    Bounds {
        crashes: 2,
        failed_writes: 1,
        budget_increases: 1,
        initial_budgets: vec![1, 2],
    }
}

fn finding<'a>(report: &'a Report, name: &str) -> &'a Finding {
    report
        .properties
        .iter()
        .find(|finding| finding.name == name)
        .unwrap_or_else(|| panic!("the report has no `{name}` property: {report:#?}"))
}

#[test]
fn model_properties_hold() {
    let report = check(&bounds(), &[]);
    let invariants: Vec<&Finding> = report
        .properties
        .iter()
        .filter(|finding| finding.kind == Kind::Invariant)
        .collect();
    let names: Vec<&str> = invariants.iter().map(|finding| finding.name).collect();
    assert_eq!(
        names,
        [
            "charges-within-authorization",
            "complete-requires-checks",
            "spending-never-reset",
            "failed-write-blocks-dispatch",
            "unknown-outcome-not-repeated",
        ]
    );
    for finding in invariants {
        assert!(
            finding.holds,
            "`{}` has a counterexample: {:?}",
            finding.name, finding.path
        );
    }
    assert_eq!(report.bounds, bounds());
    assert_eq!((report.steps, report.side_effecting_steps), (3, 1));
    assert!(
        report.states > 1000 && report.max_depth > 10,
        "explored only {} states to depth {}",
        report.states,
        report.max_depth
    );
}

#[test]
fn model_reaches_hard_states() {
    let report = check(&bounds(), &[]);
    for name in [
        "crash-after-charge",
        "unknown-outcome",
        "spending-block",
        "complete",
        "rerun-past-attempts",
    ] {
        let finding = finding(&report, name);
        assert_eq!(finding.kind, Kind::Reachable);
        assert!(
            finding.holds && !finding.path.is_empty(),
            "`{name}` was not reached"
        );
    }
}

#[test]
fn faulty_runners_fail() {
    let faulty = [
        (Fault::ResetsSpending, "spending-never-reset"),
        (
            Fault::RetriesWithoutVerifying,
            "unknown-outcome-not-repeated",
        ),
        (
            Fault::DispatchesAfterFailedWrite,
            "failed-write-blocks-dispatch",
        ),
    ];
    for (fault, property) in faulty {
        let report = check(&bounds(), &[fault]);
        let finding = finding(&report, property);
        assert!(
            !finding.holds && !finding.path.is_empty(),
            "{fault:?} produced no counterexample against `{property}`"
        );
    }
}
