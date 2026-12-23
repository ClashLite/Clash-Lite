//! Boundary tests.
use super::*;

/// What the settings entry and the subscriptions page offer to continue.
#[test]
fn only_an_import_that_stopped_halfway_counts_as_unfinished() {
    let mut snapshot = Snapshot::default();
    // The engine was never initialized.
    assert!(!unfinished_snapshot(&snapshot));
    snapshot.schema = 1;
    // A wizard only looked at waits for nobody, nor does a result that was undone.
    for stage in [
        Stage::Welcome,
        Stage::Source,
        Stage::Select,
        Stage::Review,
        Stage::Validate,
        Stage::Empty,
        Stage::Skipped,
    ] {
        snapshot.stage = stage;
        assert!(!unfinished_snapshot(&snapshot), "{stage:?}");
    }
    snapshot.stage = Stage::Result;
    snapshot.tx_status = Some(TxStatus::Undone);
    assert!(!unfinished_snapshot(&snapshot));
    snapshot.tx_status = Some(TxStatus::Completed);
    assert!(!unfinished_snapshot(&snapshot));
    // Everything that stopped before that has to be continued, undone or dropped.
    for stage in [
        Stage::Commit,
        Stage::Recovery,
        Stage::Error,
        Stage::CancelPending,
    ] {
        snapshot.stage = stage;
        assert!(unfinished_snapshot(&snapshot), "{stage:?}");
    }
    snapshot.stage = Stage::Result;
    snapshot.completion_pending = true;
    assert!(unfinished_snapshot(&snapshot));
    snapshot.completion_pending = false;
    snapshot.tx_status = Some(TxStatus::Failed);
    assert!(unfinished_snapshot(&snapshot));
    snapshot.tx_status = Some(TxStatus::Committing);
    assert!(unfinished_snapshot(&snapshot));
    snapshot.tx_status = None;
    snapshot.busy = true;
    assert!(unfinished_snapshot(&snapshot));
    // Leaving the page recorded a skip; nothing waits after that.
    snapshot.busy = false;
    snapshot.stage = Stage::Error;
    snapshot.skipped = true;
    assert!(!unfinished_snapshot(&snapshot));
}
