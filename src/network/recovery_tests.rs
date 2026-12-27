//! D4a: exhaustive offline enumeration of the pure recovery decision.
//!
//! Decision under test: [`super::recovery_decision`] plus its only caller
//! (`Session::restore_single` via `Session::restore`), which adds the
//! backup-file lifecycle on top of the decision.
//!
//! Discrete state-space dimensions (single `Settings` tuple):
//! - `flags`   relation to two tuples: ours (3) | before | other (7)   (3)
//! - `server`  relation: ours | before | other loopback port           (3)
//! - `bypass`  relation: ours | before | redundant `127.0.0.1` entry
//!   (accepted only with empty extra) | other                          (4)
//! - extra bypass hosts carried by the backup: empty | `["*.corp.example"]` (2)
//! - `before`: distinct direct settings | identical to our own tuple   (2)
//!   (the second makes the `ours` and `already restored` relations overlap,
//!   pinning the documented precedence: match wins over equality)
//! - backend outcome, integration pass only: write succeeds |
//!   write fails | write reports success but verify-read mismatches |
//!   read fails outright                                                 (4)
//!
//! Totals: pure decisions 3*3*4*2*2 = 144; integration cases 144*4 = 576.
//! Assertions count the iterations so a silently skipped dimension fails.
//!
//! Assumptions / exclusions (kept out of this space on purpose):
//! - macOS per-service rows (`services: Some`) are a separate decision in
//!   `macos::restore` and are covered by the existing macOS tests; here
//!   `services` is always `None`, i.e. the `restore_single` fallback that
//!   Windows/Linux always take.
//! - Port reservation by binding a real socket (`recover_orphan`), TUN,
//!   the desktop exception list, and multi-process races are OS effects,
//!   not part of the pure decision; only the missing-backup no-op of
//!   `recover_orphan` is checked below.
//! - In the overlap point (`before` == current) a no-op write verifies
//!   successfully; the verify-mismatch outcome is only detectable elsewhere.
//! - `ExternalChanged` is a *confirmed* external state: restore writes
//!   nothing, then retires the backup so a later startup cannot overwrite
//!   the new owner, and reports the change. The keep-the-backup property
//!   applies to the unconfirmed/failed paths (read, write, verify), which
//!   is what the assertions below pin, together with takeover staying
//!   paused (`pending()` blocks `switch` to System) while a backup is kept.

use super::*;
use std::cell::RefCell;
use std::path::Path;

const PORT: u16 = 17891;
const OTHER_PORT: u16 = 19999;
const OTHER_FLAGS: u32 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Succeed,
    WriteFails,
    VerifyMismatch,
    ReadFails,
}

struct Scripted {
    state: RefCell<Settings>,
    writes: RefCell<usize>,
    outcome: Outcome,
}

impl Scripted {
    fn new(state: Settings, outcome: Outcome) -> Self {
        Self {
            state: RefCell::new(state),
            writes: RefCell::new(0),
            outcome,
        }
    }
    fn writes(&self) -> usize {
        *self.writes.borrow()
    }
    fn state(&self) -> Settings {
        self.state.borrow().clone()
    }
}

impl Backend for Scripted {
    fn read(&self) -> Result<Settings> {
        if self.outcome == Outcome::ReadFails {
            Err("read-test")
        } else {
            Ok(self.state())
        }
    }
    fn replace(&self, _old: &Settings, value: &Settings) -> Result<()> {
        *self.writes.borrow_mut() += 1;
        match self.outcome {
            Outcome::Succeed => {
                self.state.replace(value.clone());
                Ok(())
            }
            // A no-op "success": the verify-read afterwards must catch it.
            Outcome::VerifyMismatch => Ok(()),
            Outcome::WriteFails => Err("write-test"),
            Outcome::ReadFails => Err("read-test"),
        }
    }
    fn tun(&self, _enable: bool) -> Result<()> {
        Ok(())
    }
    fn elevated(&self) -> bool {
        true
    }
}

fn settings(flags: u32, server: Vec<u16>, bypass: Vec<u16>) -> Settings {
    Settings {
        #[cfg(target_os = "linux")]
        gnome: None,
        #[cfg(target_os = "linux")]
        kde: None,
        #[cfg(target_os = "macos")]
        services: None,
        flags,
        server,
        bypass,
    }
}

/// One point of the state space: indices pick each field's relation.
fn case_with_port(
    port: u16,
    flags_rel: usize,
    server_rel: usize,
    bypass_rel: usize,
    extra_empty: bool,
    before_is_ours: bool,
) -> (Settings, Backup) {
    let extra: Vec<String> = if extra_empty {
        vec![]
    } else {
        vec!["*.corp.example".to_string()]
    };
    let ours = Settings::local_with(port, &extra);
    let before = if before_is_ours {
        ours.clone()
    } else {
        settings(1, vec![], vec![])
    };
    let flags = [ours.flags, before.flags, OTHER_FLAGS][flags_rel];
    let server = [
        ours.server.clone(),
        before.server.clone(),
        Settings::local(OTHER_PORT).server,
    ][server_rel]
        .clone();
    let bypass = [
        ours.bypass.clone(),
        before.bypass.clone(),
        "localhost;127.*;[::1];127.0.0.1;<local>"
            .encode_utf16()
            .collect(),
        "external.example;<local>".encode_utf16().collect(),
    ][bypass_rel]
        .clone();
    (
        settings(flags, server, bypass),
        Backup {
            before,
            port,
            extra,
            exceptions: None,
            #[cfg(windows)]
            env_proxy: None,
        },
    )
}

fn case(
    flags_rel: usize,
    server_rel: usize,
    bypass_rel: usize,
    extra_empty: bool,
    before_is_ours: bool,
) -> (Settings, Backup) {
    case_with_port(
        PORT,
        flags_rel,
        server_rel,
        bypass_rel,
        extra_empty,
        before_is_ours,
    )
}

const REL2: [&str; 3] = ["ours", "before", "other"];
const REL4: [&str; 4] = ["ours", "before", "redundant-loopback", "other"];
const OUTCOMES: [Outcome; 4] = [
    Outcome::Succeed,
    Outcome::WriteFails,
    Outcome::VerifyMismatch,
    Outcome::ReadFails,
];

fn label(
    flags_rel: usize,
    server_rel: usize,
    bypass_rel: usize,
    extra_empty: bool,
    before_is_ours: bool,
    outcome: Outcome,
) -> String {
    format!(
        "flags={} server={} bypass={} extra_empty={extra_empty} before_is_ours={before_is_ours} outcome={outcome:?}",
        REL2[flags_rel], REL2[server_rel], REL4[bypass_rel],
    )
}

/// While a backup is retained, a fresh (Local) session must refuse to take
/// over again: `pending()` gates `switch` before any backend write.
fn assert_takeover_paused(dir: &Path, backend: &Scripted, ctx: &str) {
    let mut cold = Session::new(dir);
    assert!(cold.pending(), "{ctx}: retained backup must stay pending");
    let writes = backend.writes();
    assert_eq!(
        cold.switch(backend, Mode::System, Some(PORT)),
        Err(crate::i18n::t().network.pending_backup),
        "{ctx}: takeover must stay paused while a backup is retained"
    );
    assert_eq!(
        backend.writes(),
        writes,
        "{ctx}: paused switch must not write"
    );
}

#[test]
fn recovery_decision_matches_predicates_across_state_space() {
    let mut count = 0usize;
    for flags_rel in 0..3 {
        for server_rel in 0..3 {
            for bypass_rel in 0..4 {
                for extra_empty in [true, false] {
                    for before_is_ours in [true, false] {
                        count += 1;
                        let (current, backup) = case(
                            flags_rel,
                            server_rel,
                            bypass_rel,
                            extra_empty,
                            before_is_ours,
                        );
                        let ctx = label(
                            flags_rel,
                            server_rel,
                            bypass_rel,
                            extra_empty,
                            before_is_ours,
                            Outcome::Succeed,
                        );
                        // Oracle precedence: ours-match, then equality, then external.
                        let expected = if current.matches_with(backup.port, &backup.extra) {
                            RecoveryDecision::RestoreBackup
                        } else if current == backup.before {
                            RecoveryDecision::AlreadyRestored
                        } else {
                            RecoveryDecision::ExternalChanged
                        };
                        assert_eq!(recovery_decision(&current, &backup), expected, "{ctx}");
                        // The pure decision has no side effects: repeat agrees.
                        assert_eq!(recovery_decision(&current, &backup), expected, "{ctx}");
                    }
                }
            }
        }
    }
    assert_eq!(count, 144, "state space must be enumerated completely");
}

#[test]
fn recovery_state_space_exhaustive() {
    // A freshly released ephemeral port is dead for the duration of the pass,
    // so the Windows stale-before normalization is deterministic rather than
    // depending on whether a well-known test port happens to be occupied.
    let port = {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap().port()
    };
    let mut count = 0usize;
    for flags_rel in 0..3 {
        for server_rel in 0..3 {
            for bypass_rel in 0..4 {
                for extra_empty in [true, false] {
                    for before_is_ours in [true, false] {
                        for outcome in OUTCOMES {
                            count += 1;
                            let (current, backup) = case_with_port(
                                port,
                                flags_rel,
                                server_rel,
                                bypass_rel,
                                extra_empty,
                                before_is_ours,
                            );
                            let ctx = label(
                                flags_rel,
                                server_rel,
                                bypass_rel,
                                extra_empty,
                                before_is_ours,
                                outcome,
                            );
                            // On Windows an exact stale loopback `before` is
                            // retired to direct only while we still own the
                            // proxy and its port is dead. The chosen port is
                            // dead, so mirror that effective backup.
                            let backup = {
                                #[cfg(windows)]
                                {
                                    let mut backup = backup;
                                    if current.owns_any(&backup)
                                        && backup.before.local_endpoint().is_some()
                                    {
                                        backup.before = backup.before.clone().without_stale_proxy();
                                    }
                                    backup
                                }
                                #[cfg(not(windows))]
                                {
                                    backup
                                }
                            };
                            let decision = recovery_decision(&current, &backup);

                            let dir = tempfile::tempdir().unwrap();
                            let mut session = Session::new(dir.path());
                            session.mode = Mode::System;
                            let backup_bytes = serde_json::to_vec(&backup).unwrap();
                            std::fs::write(session.path(), &backup_bytes).unwrap();
                            let backend = Scripted::new(current.clone(), outcome);

                            let result = session.restore(&backend);
                            // A verify-mismatch backend is only detectable when
                            // its untouched state differs from `before`; in the
                            // overlap case (before == current) the no-op write
                            // legitimately verifies.
                            let verify_passes =
                                outcome == Outcome::VerifyMismatch && current == backup.before;
                            let kept = outcome == Outcome::ReadFails
                                || (decision == RecoveryDecision::RestoreBackup
                                    && outcome == Outcome::WriteFails)
                                || (decision == RecoveryDecision::RestoreBackup
                                    && outcome == Outcome::VerifyMismatch
                                    && !verify_passes);
                            if outcome == Outcome::ReadFails {
                                // Unconfirmable state: keep backup, write nothing.
                                assert_eq!(result, Err("read-test"), "{ctx}");
                                assert_eq!(backend.writes(), 0, "{ctx}");
                                assert_eq!(backend.state(), current, "{ctx}");
                                assert_eq!(
                                    std::fs::read(session.path()).unwrap(),
                                    backup_bytes,
                                    "{ctx}"
                                );
                                assert_eq!(session.mode, Mode::System, "{ctx}");
                            } else {
                                match decision {
                                    RecoveryDecision::RestoreBackup => {
                                        assert_eq!(backend.writes(), 1, "{ctx}");
                                        if outcome == Outcome::Succeed || verify_passes {
                                            assert_eq!(result, Ok(()), "{ctx}");
                                            assert_eq!(backend.state(), backup.before, "{ctx}");
                                            assert!(!session.path().exists(), "{ctx}");
                                            assert_eq!(session.mode, Mode::Local, "{ctx}");
                                        } else {
                                            // Write/verify failure: backup retained.
                                            assert_eq!(result, Err(retry()), "{ctx}");
                                            assert_eq!(backend.state(), current, "{ctx}");
                                            assert_eq!(
                                                std::fs::read(session.path()).unwrap(),
                                                backup_bytes,
                                                "{ctx}"
                                            );
                                            assert_eq!(session.mode, Mode::System, "{ctx}");
                                        }
                                    }
                                    RecoveryDecision::AlreadyRestored => {
                                        assert_eq!(result, Ok(()), "{ctx}");
                                        assert_eq!(backend.writes(), 0, "{ctx}");
                                        assert_eq!(backend.state(), current, "{ctx}");
                                        assert!(!session.path().exists(), "{ctx}");
                                        assert_eq!(session.mode, Mode::Local, "{ctx}");
                                    }
                                    RecoveryDecision::ExternalChanged => {
                                        // (a) Never write the old backup over a
                                        // settings tuple another owner changed.
                                        assert_eq!(result, Err(externally_changed()), "{ctx}");
                                        assert_eq!(backend.writes(), 0, "{ctx}");
                                        assert_eq!(backend.state(), current, "{ctx}");
                                        assert!(!session.path().exists(), "{ctx}");
                                        assert_eq!(session.mode, Mode::Local, "{ctx}");
                                    }
                                }
                            }

                            if kept {
                                // (b) Retained backup pauses automatic takeover.
                                assert_takeover_paused(dir.path(), &backend, &ctx);
                                // (c) Repeating the failed restore: same error,
                                // same system state, same backup bytes.
                                let state_before = backend.state();
                                assert_eq!(session.restore(&backend), result, "{ctx}");
                                assert_eq!(backend.state(), state_before, "{ctx}");
                                assert_eq!(
                                    std::fs::read(session.path()).unwrap(),
                                    backup_bytes,
                                    "{ctx}"
                                );
                            } else {
                                // (c) After a terminal outcome the backup is
                                // gone; repeating startup recovery is a no-op.
                                let writes = backend.writes();
                                let state_before = backend.state();
                                let mut cold = Session::new(dir.path());
                                assert_eq!(cold.recover_orphan(&backend), Ok(()), "{ctx}");
                                assert_eq!(cold.recover_orphan(&backend), Ok(()), "{ctx}");
                                assert_eq!(backend.writes(), writes, "{ctx}");
                                assert_eq!(backend.state(), state_before, "{ctx}");
                                assert_eq!(recovery_decision(&current, &backup), decision, "{ctx}");
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(count, 576, "state space must be enumerated completely");
}

#[test]
fn missing_backup_restore_and_recovery_are_repeatable_noops() {
    let dir = tempfile::tempdir().unwrap();
    let current = Settings::local(PORT);
    let backend = Scripted::new(current.clone(), Outcome::Succeed);
    let mut session = Session::new(dir.path());
    // Cleanup with nothing pending: restore reports the missing backup,
    // startup recovery treats it as already clean. Both repeat identically
    // and neither touches the backend state.
    for _ in 0..2 {
        assert_eq!(session.restore(&backend), Err(io()));
        assert_eq!(session.recover_orphan(&backend), Ok(()));
    }
    assert_eq!(backend.writes(), 0);
    assert_eq!(backend.state(), current);
}
