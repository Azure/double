//! Exhaustive checks of the runner protocol model within its bounds: the five properties hold,
//! also at larger bounds, the states that make recovery hard are reached, and the search reaches
//! each case a property guards against, so no property holds only because its case never occurs.
#![cfg(test)]

use factory_runner_model::{Bounds, Finding, Kind, Report, check};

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
    let report = check(&bounds());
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
fn model_properties_hold_at_larger_bounds() {
    let bounds = Bounds {
        crashes: 4,
        failed_writes: 2,
        budget_increases: 3,
        initial_budgets: vec![0, 1, 2, 3, 4],
    };
    let report = check(&bounds);
    for finding in &report.properties {
        assert!(
            finding.holds,
            "`{}` failed at larger bounds: {:?}",
            finding.name, finding.path
        );
    }
    assert!(
        report.states > 50_000,
        "explored only {} states",
        report.states
    );
}

#[test]
fn model_reaches_hard_states() {
    let report = check(&bounds());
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

/// Each invariant is checked where its guard acts, not only where nothing tests it: the search
/// reaches every case an invariant guards against.
#[test]
fn model_reaches_each_guarded_case() {
    let guarded = [
        (
            "charges-within-authorization",
            &["spending-block", "spent-to-authorization"][..],
        ),
        ("complete-requires-checks", &["required-check-fails"]),
        (
            "spending-never-reset",
            &["crash-after-charge", "authorize-after-charge"],
        ),
        (
            "failed-write-blocks-dispatch",
            &["write-before-dispatch-fails"],
        ),
        (
            "unknown-outcome-not-repeated",
            &["unknown-outcome", "interrupted-command-verified"],
        ),
    ];
    let report = check(&bounds());
    let invariants: Vec<&str> = report
        .properties
        .iter()
        .filter(|finding| finding.kind == Kind::Invariant)
        .map(|finding| finding.name)
        .collect();
    let named: Vec<&str> = guarded.iter().map(|&(invariant, _)| invariant).collect();
    assert_eq!(named, invariants, "every invariant needs its guarded cases");
    for (invariant, cases) in guarded {
        for &name in cases {
            let finding = finding(&report, name);
            assert_eq!(
                finding.kind,
                Kind::Reachable,
                "`{name}` guards `{invariant}`"
            );
            assert!(
                finding.holds && !finding.path.is_empty(),
                "`{name}`, which `{invariant}` guards against, was not reached"
            );
        }
    }
}
