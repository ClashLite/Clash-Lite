//! A failed import must never fall through to an empty, writable library.
//! Otherwise saving even a preference creates files.json and disables retries.
use super::{LegacyLoad, Message, Status};
use crate::subscriptions::legacy::ImportError;
use std::sync::mpsc;

pub(super) fn wait_for_import(
    rx: &mpsc::Receiver<Message>,
    publish: impl Fn(Status),
    mut migrate: impl FnMut(bool) -> Result<(), ImportError>,
) -> bool {
    let mut skip_history = false;
    for attempt in 1.. {
        publish(Status {
            legacy_load: Some(LegacyLoad::Reading),
            ..Status::default()
        });
        let failure = match migrate(skip_history) {
            Ok(()) => return true,
            Err(ImportError::Current) => LegacyLoad::Failed(attempt),
            Err(ImportError::History) => LegacyLoad::HistoryFailed(attempt),
        };
        publish(Status {
            legacy_load: Some(failure),
            error: Some(crate::i18n::t().service.android_upgrade_failed.into()),
            ..Status::default()
        });
        // Block without spinning. Never replay a stale retry or pre-migration
        // operation against a different set of profiles.
        loop {
            match rx.recv() {
                Ok(Message::RetryLegacy {
                    attempt: n,
                    skip_history: skip,
                }) if n == attempt
                    && (!skip || matches!(failure, LegacyLoad::HistoryFailed(_))) =>
                {
                    skip_history = skip;
                    break;
                }
                Ok(Message::Quit) | Err(_) => return false,
                _ => {}
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{core::Files, preferences::Change, subscriptions::legacy};
    use std::path::Path;

    #[test]
    fn after_a_failed_import_ordinary_saves_cannot_prevent_a_future_retry() {
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files.json");
        let (tx, rx) = mpsc::channel();
        tx.send(Message::Set(Change::MixedPort(None))).unwrap();
        tx.send(Message::Quit).unwrap();
        let migrate = |_| {
            legacy::migrate(
                dir.path(),
                Path::new("unused"),
                || Err(()),
                false,
                |_| panic!(),
            )
        };
        if wait_for_import(&rx, |_| {}, |skip| migrate(skip).map_err(ImportError::from)) {
            let (fresh, _) = super::super::store::load_files(&files);
            if matches!(rx.recv().unwrap(), Message::Set(_)) {
                super::super::store::persist(&files, &fresh).unwrap();
            }
        }
        let mut attempted = false;
        legacy::migrate(
            dir.path(),
            Path::new("unused"),
            || {
                attempted = true;
                Ok(String::new())
            },
            false,
            |_: &mut Files| panic!(),
        )
        .unwrap();
        assert!(attempted, "the empty replacement file skipped a retry");
        assert!(!files.exists());
    }

    #[test]
    fn retries_are_explicit_and_tied_to_the_displayed_failure() {
        let (tx, rx) = mpsc::channel();
        tx.send(Message::Run(super::super::Action::Start)).unwrap();
        for n in [8, 1, 1, 2] {
            tx.send(Message::RetryLegacy {
                attempt: n,
                skip_history: false,
            })
            .unwrap();
        }
        tx.send(Message::Quit).unwrap();
        let mut attempts = 0;
        let states = std::cell::RefCell::new(Vec::new());
        assert!(wait_for_import(
            &rx,
            |s| {
                assert_eq!(s.phase, super::super::Phase::Connecting);
                assert!(!s.available);
                states.borrow_mut().push(s.legacy_load.unwrap());
            },
            |skip| {
                assert!(!skip);
                attempts += 1;
                if attempts == 3 {
                    Ok(())
                } else {
                    Err(ImportError::Current)
                }
            }
        ));
        use LegacyLoad::{Failed, Reading};
        assert_eq!(
            states.into_inner(),
            vec![Reading, Failed(1), Reading, Failed(2), Reading]
        );
        assert!(matches!(rx.try_recv(), Ok(Message::Quit)));
    }

    #[test]
    fn only_a_matching_history_failure_permits_a_current_only_attempt() {
        let (tx, rx) = mpsc::channel();
        for (attempt, skip_history) in [(1, true), (1, false), (1, true), (2, true)] {
            tx.send(Message::RetryLegacy {
                attempt,
                skip_history,
            })
            .unwrap();
        }
        drop(tx);
        let mut attempts = Vec::new();
        assert!(wait_for_import(
            &rx,
            |_| {},
            |skip| {
                attempts.push(skip);
                match attempts.len() {
                    1 => Err(ImportError::Current),
                    2 => Err(ImportError::History),
                    _ => Ok(()),
                }
            }
        ));
        assert_eq!(attempts, [false, false, true]);
    }

    #[test]
    fn channel_closed_during_recovery_never_initializes_empty_state() {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        assert!(!wait_for_import(&rx, |_| {}, |_| Err(ImportError::Current)));
    }
}
