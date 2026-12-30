use super::spawn_catalog;
use crate::subscriptions::{Catalog, Operation, Prepared};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// Whether an undone removal becomes the enabled card again: only when it was
/// active before removal and the card it fell back to is still the enabled one.
fn undo_reclaim(was_active: bool, active: Option<u64>, fallback: Option<u64>) -> bool {
    was_active && active == fallback
}

pub(super) enum UndoStart {
    Busy,
    Empty,
    Started,
}

pub(super) fn start_undo(
    pending: &mut Option<mpsc::Receiver<Prepared>>,
    profiles: &Catalog,
) -> UndoStart {
    if pending.is_some() {
        return UndoStart::Busy;
    }
    let Some(kept) = profiles.removed_card() else {
        return UndoStart::Empty;
    };
    let reclaim = undo_reclaim(kept.was_active(), profiles.active_id(), kept.fallback());
    let catalog = profiles.clone();
    spawn_catalog(pending, move || Ok(catalog.undo_remove(reclaim)?));
    UndoStart::Started
}

/// The service-loop state a subscription operation needs to start its catalog
/// job. The loop keeps ownership of publishing and continuing.
pub(super) struct OperationCx<'a> {
    pub(super) pending: &'a mut Option<mpsc::Receiver<Prepared>>,
    pub(super) update_cancel: &'a mut Option<Arc<AtomicBool>>,
    pub(super) smart_retry: &'a mut Option<(u64, u64)>,
    pub(super) now: u64,
    pub(super) files: &'a super::Files,
    pub(super) folder: &'a Path,
    pub(super) port: Option<u16>,
}

pub(super) enum OperationStart {
    Busy,
    Started(bool),
}

pub(super) fn start_operation(cx: OperationCx<'_>, op: Operation) -> OperationStart {
    if cx.pending.is_some() {
        return OperationStart::Busy;
    }
    if let Operation::RefreshSmart(id) = &op {
        *cx.smart_retry = Some((*id, cx.now.saturating_add(3600)));
    }
    let batch = matches!(op, Operation::UpdateAll | Operation::UpdateMany(_));
    let OperationCx {
        pending,
        update_cancel,
        files,
        folder,
        port,
        ..
    } = cx;
    let (catalog, exe, folder) = (files.profiles.clone(), files.exe.clone(), folder.to_owned());
    // Only one catalog job runs at a time, so one flag serves the batch.
    *update_cancel = None;
    if batch {
        let cancel = Arc::new(AtomicBool::new(false));
        *update_cancel = Some(Arc::clone(&cancel));
        spawn_catalog(pending, move || {
            catalog.apply_via_cancellable(op, &folder, &exe, port, Some(&cancel))
        });
    } else {
        spawn_catalog(pending, move || {
            catalog.apply_via_isolated(op, &folder, &exe, port)
        });
    }
    OperationStart::Started(batch)
}

/// Flags the running batch for cancellation. True only on the first call, so
/// repeat cancels neither re-publish nor disturb the cancelling state.
pub(super) fn cancel_updates(cancel: &Option<Arc<AtomicBool>>) -> bool {
    cancel
        .as_ref()
        .is_some_and(|flag| !flag.swap(true, Ordering::SeqCst))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy_pending() -> (Option<mpsc::Receiver<Prepared>>, mpsc::Sender<Prepared>) {
        let (tx, rx) = mpsc::channel();
        (Some(rx), tx)
    }

    #[test]
    fn busy_operation_is_rejected_without_side_effects() {
        let (mut pending, _tx) = busy_pending();
        let flag = Arc::new(AtomicBool::new(false));
        let mut update_cancel = Some(Arc::clone(&flag));
        let mut smart_retry = Some((9, 99));
        let start = start_operation(
            OperationCx {
                pending: &mut pending,
                update_cancel: &mut update_cancel,
                smart_retry: &mut smart_retry,
                now: 10,
                files: &super::super::Files::default(),
                folder: Path::new("dir"),
                port: None,
            },
            Operation::RefreshSmart(7),
        );
        assert!(matches!(start, OperationStart::Busy));
        assert!(pending.is_some());
        assert!(Arc::ptr_eq(update_cancel.as_ref().unwrap(), &flag));
        assert!(!flag.load(Ordering::SeqCst));
        assert_eq!(smart_retry, Some((9, 99)));
    }

    #[test]
    fn busy_undo_is_rejected_before_the_empty_check() {
        let (mut pending, _tx) = busy_pending();
        let start = start_undo(&mut pending, &Catalog::default());
        assert!(matches!(start, UndoStart::Busy));
        assert!(pending.is_some());
    }

    #[test]
    fn idle_undo_without_a_removed_card_is_empty() {
        let mut pending = None;
        let start = start_undo(&mut pending, &Catalog::default());
        assert!(matches!(start, UndoStart::Empty));
        assert!(pending.is_none());
    }

    #[test]
    fn cancel_is_idempotent() {
        assert!(!cancel_updates(&None));
        let flag = Arc::new(AtomicBool::new(false));
        let cancel = Some(Arc::clone(&flag));
        assert!(cancel_updates(&cancel));
        assert!(flag.load(Ordering::SeqCst));
        assert!(!cancel_updates(&cancel));
        assert!(flag.load(Ordering::SeqCst));
    }

    #[test]
    fn reclaim_only_when_the_fallback_is_still_enabled() {
        assert!(undo_reclaim(true, Some(2), Some(2)));
        assert!(!undo_reclaim(true, Some(3), Some(2)));
        assert!(!undo_reclaim(false, Some(2), Some(2)));
        assert!(!undo_reclaim(true, Some(2), None));
        assert!(!undo_reclaim(true, None, Some(2)));
    }
}
