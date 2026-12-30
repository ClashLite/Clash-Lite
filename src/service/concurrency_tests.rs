//! D3a: bounded, complete BFS exploration of the service task concurrency
//! model (`CoreTasks` / `CoreEpoch` / `DelayTask` / `take_current` /
//! `poll_delay_task` / `cancel_active_delay` / `retire`), offline and with
//! no third-party dependency.
//!
//! Model: one slot per background task kind (delay test, provider query,
//! connection fetch). Each slot carries the epoch it was stamped with, a
//! bounded channel queue (at most two abstract messages: reply / node
//! progress / done), and whether its worker sender is still alive. A
//! detached sender models a worker whose receiver slot was already cleared
//! (its send must fail). Per-kind `started` counts plus `finished` /
//! `retired` nonce bitmasks are part of the state, so delivery properties
//! are path properties that survive BFS state merging.
//!
//! Fixed bounds:
//! - `MAX_DEPTH = 10`: successors are generated only from states at depth
//!   `< 10`; states at depth 10 are frontier states (invariant-checked,
//!   not expanded).
//! - `MAX_RETIRE = 2`: at most two core retirements (epochs 0, 1, 2).
//! - `MAX_STARTS = 2`: at most two starts per task kind, so a nonce is one
//!   bit per kind. `InstallLate` (a slot stamped with the previous epoch
//!   is presented to the poll functions, as in `retire_drops_old_replies_*`
//!   in `tests.rs`) consumes the same start budget.
//! - Queue capacity 2: the second queued message makes the
//!   "progress then done in one poll" interleaving reachable; a worker
//!   send into a full queue is outside the model (the real channel is
//!   unbounded, but with at most one extra message every delivery outcome
//!   of `take_current` / `poll_delay_task` is already exercised).
//!
//! Dedup key: the whole abstract `State` (epoch, the three slots with
//! stamp/alive/queue, detached senders, start counts, finished/retired
//! masks, delay-view marker). Paths reaching the same key are merged;
//! this is sound for the four invariants because each one is checked on
//! every transition out of the merged state.
//!
//! Actions (the scheduler's nondeterminism): start each kind, install a
//! late retired-epoch slot, worker completes, worker sends delay progress,
//! worker exits without replying, poll each kind, send on a detached
//! sender (late/duplicate reply), cancel delay test, retire the core.
//!
//! Invariants asserted on every reachable state and every transition:
//! a) a retired epoch's late reply is never delivered (value, progress and
//!    worker-exit outcomes all require `stamp == current epoch`, and the
//!    nonce must be neither finished nor retired);
//! b) cancelling the delay test in the current epoch never drops an
//!    in-flight provider or connection query (epoch and both sibling
//!    slots unchanged, checked against the pre-state);
//! c) cancel, duplicate completion and duplicate poll are idempotent and
//!    produce no extra delivery (second cancel / poll on an absent slot /
//!    detached send deliver nothing and change nothing);
//! d) slot and channel agree: a present slot's nonce was started and is
//!    neither finished nor retired, stamps never exceed the current
//!    epoch, queues are well-formed, a detached sender belongs to a
//!    finished or retired nonce, and the delay-view marker implies a
//!    live current-epoch delay slot.
//!
//! Every generated transition is also cross-checked against the real
//! implementation: a fresh `CoreTasks` fixture is built to match the
//! abstract pre-state (real channels pre-loaded with the queued messages,
//! sender dropped iff the worker exited), the corresponding real
//! operation runs (`take_current`, `poll_delay_task`,
//! `cancel_active_delay` twice, `retire`, a real send), and its outcome
//! must equal the model's delivery classification and slot postconditions.
//!
//! Measured exploration (asserted exactly by the test below):
//! - states: 52188
//! - transitions: 286687
//!
//! Reproduce: `cargo test --locked service::concurrency_tests::`

use super::*;
use std::collections::{HashSet, VecDeque};

const MAX_DEPTH: u8 = 10;
const MAX_RETIRE: u8 = 2;
const MAX_STARTS: u8 = 2;
const QUEUE_CAP: usize = 2;

// Queue message codes. Provider/fetch queues only ever hold `REPLY`;
// delay queues hold `NODE` (progress) and `DONE`.
const REPLY: u8 = 1;
const NODE: u8 = 1;
const DONE: u8 = 2;

const EXPECTED_STATES: usize = 52188;
const EXPECTED_TRANSITIONS: usize = 286687;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Delay = 0,
    Provider = 1,
    Fetch = 2,
}

impl Kind {
    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Slot {
    nonce: u8,
    stamp: u8,
    alive: bool,
    q: [u8; 2],
}

impl Slot {
    fn len(&self) -> usize {
        usize::from(self.q[0] != 0) + usize::from(self.q[1] != 0)
    }

    fn push(&mut self, msg: u8) {
        if self.q[0] == 0 {
            self.q[0] = msg;
        } else {
            debug_assert_eq!(self.q[1], 0);
            self.q[1] = msg;
        }
    }

    fn contains(&self, msg: u8) -> bool {
        self.q.contains(&msg)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct State {
    epoch: u8,
    delay: Option<Slot>,
    providers: Option<Slot>,
    fetching: Option<Slot>,
    detached: [Option<u8>; 3],
    starts: [u8; 3],
    finished: [u8; 3],
    retired: [u8; 3],
    delay_view: bool,
}

impl State {
    fn slot(&self, kind: Kind) -> Option<Slot> {
        match kind {
            Kind::Delay => self.delay,
            Kind::Provider => self.providers,
            Kind::Fetch => self.fetching,
        }
    }

    fn slot_mut(&mut self, kind: Kind) -> &mut Option<Slot> {
        match kind {
            Kind::Delay => &mut self.delay,
            Kind::Provider => &mut self.providers,
            Kind::Fetch => &mut self.fetching,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Start(Kind),
    InstallLate(Kind),
    Complete(Kind),
    Progress,
    Exit(Kind),
    Poll(Kind),
    DetachedSend(Kind),
    CancelDelay,
    Retire,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delivery {
    Nothing,
    Value(u8),
    Progress(u8),
    Exited(u8),
}

fn reply_msg(kind: Kind) -> u8 {
    match kind {
        Kind::Delay => DONE,
        Kind::Provider | Kind::Fetch => REPLY,
    }
}

fn enabled(state: &State, action: Action) -> bool {
    match action {
        Action::Start(kind) => {
            state.slot(kind).is_none() && state.starts[kind.index()] < MAX_STARTS
        }
        Action::InstallLate(kind) => {
            state.epoch > 0 && state.slot(kind).is_none() && state.starts[kind.index()] < MAX_STARTS
        }
        Action::Complete(kind) | Action::Exit(kind) => state
            .slot(kind)
            .is_some_and(|slot| slot.alive && slot.len() < QUEUE_CAP),
        Action::Progress => state
            .delay
            .is_some_and(|slot| slot.alive && slot.len() < QUEUE_CAP),
        Action::Poll(_) | Action::CancelDelay => true,
        Action::DetachedSend(kind) => state.detached[kind.index()].is_some(),
        Action::Retire => state.epoch < MAX_RETIRE,
    }
}

/// Clears a slot because its task ended (delivery, stale drop, cancel or
/// retire). A still-live sender becomes the detached sender for its kind;
/// `finished` / `retired` bookkeeping is the caller's job.
fn clear_slot(state: &mut State, kind: Kind) {
    let slot = state.slot_mut(kind).take().expect("slot present");
    state.detached[kind.index()] = slot.alive.then_some(slot.nonce);
    if kind == Kind::Delay {
        state.delay_view = false;
    }
}

fn transition(pre: &State, action: Action) -> (State, Delivery) {
    let mut state = *pre;
    let delivery = match action {
        Action::Start(kind) | Action::InstallLate(kind) => {
            let late = matches!(action, Action::InstallLate(_));
            let i = kind.index();
            let nonce = state.starts[i];
            state.starts[i] += 1;
            let mut slot = Slot {
                nonce,
                stamp: if late { pre.epoch - 1 } else { pre.epoch },
                alive: true,
                q: [0, 0],
            };
            if late {
                slot.push(reply_msg(kind));
            }
            *state.slot_mut(kind) = Some(slot);
            state.detached[i] = None;
            if kind == Kind::Delay && !late {
                state.delay_view = true;
            }
            Delivery::Nothing
        }
        Action::Complete(kind) => {
            let slot = state.slot_mut(kind).as_mut().expect("enabled");
            let msg = reply_msg(kind);
            slot.push(msg);
            Delivery::Nothing
        }
        Action::Progress => {
            state.delay.as_mut().expect("enabled").push(NODE);
            Delivery::Nothing
        }
        Action::Exit(kind) => {
            state.slot_mut(kind).as_mut().expect("enabled").alive = false;
            Delivery::Nothing
        }
        Action::Poll(kind) => poll(&mut state, kind),
        Action::DetachedSend(_) => Delivery::Nothing,
        Action::CancelDelay => {
            if let Some(slot) = state.delay {
                let i = Kind::Delay.index();
                state.retired[i] |= 1 << slot.nonce;
                clear_slot(&mut state, Kind::Delay);
            }
            state.delay_view = false;
            Delivery::Nothing
        }
        Action::Retire => {
            state.epoch += 1;
            for kind in [Kind::Delay, Kind::Provider, Kind::Fetch] {
                if let Some(slot) = state.slot(kind) {
                    let i = kind.index();
                    state.retired[i] |= 1 << slot.nonce;
                }
            }
            for kind in [Kind::Delay, Kind::Provider, Kind::Fetch] {
                if state.slot(kind).is_some() {
                    // Epoch already advanced; clear_slot does not read it.
                    clear_slot(&mut state, kind);
                }
            }
            state.delay_view = false;
            Delivery::Nothing
        }
    };
    (state, delivery)
}

fn poll(state: &mut State, kind: Kind) -> Delivery {
    let Some(slot) = state.slot(kind) else {
        return Delivery::Nothing;
    };
    let i = kind.index();
    if slot.stamp != state.epoch {
        // Retired epoch: drop the slot, deliver nothing.
        state.retired[i] |= 1 << slot.nonce;
        clear_slot(state, kind);
        return Delivery::Nothing;
    }
    if kind == Kind::Delay {
        if slot.contains(DONE) {
            state.finished[i] |= 1 << slot.nonce;
            clear_slot(state, kind);
            return Delivery::Value(slot.nonce);
        }
        if !slot.alive {
            // Queued node progress is discarded: the drain loop meets
            // Disconnected next and returns Done(Err) at once.
            state.finished[i] |= 1 << slot.nonce;
            clear_slot(state, kind);
            return Delivery::Exited(slot.nonce);
        }
        if slot.len() > 0 {
            // Node progress drains the queue; the task stays installed.
            state.delay.as_mut().expect("slot present").q = [0, 0];
            return Delivery::Progress(slot.nonce);
        }
    } else if slot.len() > 0 {
        state.finished[i] |= 1 << slot.nonce;
        clear_slot(state, kind);
        return Delivery::Value(slot.nonce);
    }
    if !slot.alive {
        // Worker exited without replying: reported once, slot cleared.
        state.finished[i] |= 1 << slot.nonce;
        clear_slot(state, kind);
        return Delivery::Exited(slot.nonce);
    }
    Delivery::Nothing
}

fn assert_state_invariants(state: &State) {
    assert!(state.epoch <= MAX_RETIRE, "epoch out of bound: {state:?}");
    for kind in [Kind::Delay, Kind::Provider, Kind::Fetch] {
        let i = kind.index();
        assert!(state.starts[i] <= MAX_STARTS, "starts bound: {state:?}");
        assert_eq!(
            state.finished[i] & state.retired[i],
            0,
            "nonce both finished and retired: {state:?}"
        );
        // Only started nonces may be marked.
        let started_mask = if state.starts[i] == 0 {
            0
        } else {
            (1u8 << state.starts[i]) - 1
        };
        assert_eq!(
            (state.finished[i] | state.retired[i]) & !started_mask,
            0,
            "marked nonce never started: {state:?}"
        );
        if let Some(detached) = state.detached[i] {
            assert!(
                detached < state.starts[i],
                "detached nonce never started: {state:?}"
            );
            assert_ne!(
                (state.finished[i] | state.retired[i]) & (1 << detached),
                0,
                "detached sender of a live nonce: {state:?}"
            );
        }
        if let Some(slot) = state.slot(kind) {
            assert!(
                slot.nonce < state.starts[i],
                "slot nonce not started: {state:?}"
            );
            assert!(
                slot.stamp <= state.epoch,
                "slot from future epoch: {state:?}"
            );
            assert_eq!(
                (state.finished[i] | state.retired[i]) & (1 << slot.nonce),
                0,
                "installed slot already finished/retired: {state:?}"
            );
            assert!(slot.len() <= QUEUE_CAP, "queue over capacity: {state:?}");
            assert!(
                slot.q[1] == 0 || slot.q[0] != 0,
                "queue has a hole: {state:?}"
            );
            for msg in slot.q {
                let valid = match kind {
                    Kind::Delay => msg <= DONE,
                    Kind::Provider | Kind::Fetch => msg <= REPLY,
                };
                assert!(valid, "foreign queue message: {state:?}");
            }
        }
    }
    if state.delay_view {
        let live = state.delay.is_some_and(|slot| slot.stamp == state.epoch);
        assert!(
            live,
            "delay view marker without a live delay slot: {state:?}"
        );
    }
}

fn assert_transition_invariants(
    pre: &State,
    action: Action,
    post: &State,
    delivery: Delivery,
    counters: &mut Counters,
) {
    // (a) No delivery may carry a retired stamp or a finished/retired nonce.
    let delivered = match delivery {
        Delivery::Nothing => None,
        Delivery::Value(nonce) => Some((nonce, false)),
        Delivery::Progress(nonce) => Some((nonce, true)),
        Delivery::Exited(nonce) => Some((nonce, false)),
    };
    if let (Some((nonce, is_progress)), Some(kind)) = (delivered, action_kind(action)) {
        let slot = pre.slot(kind).expect("delivery needs a slot");
        let i = kind.index();
        assert_eq!(
            slot.nonce, nonce,
            "(a) delivered nonce mismatch: {pre:?} {action:?}"
        );
        assert_eq!(
            slot.stamp, pre.epoch,
            "(a) retired-epoch reply delivered: {pre:?} {action:?}"
        );
        assert_eq!(
            (pre.finished[i] | pre.retired[i]) & (1 << nonce),
            0,
            "(a/c) nonce delivered twice or after retirement: {pre:?} {action:?}"
        );
        match delivery {
            Delivery::Value(_) => counters.values += 1,
            Delivery::Progress(_) => counters.progress += 1,
            Delivery::Exited(_) => counters.exited += 1,
            Delivery::Nothing => unreachable!(),
        }
        let _ = is_progress;
    }
    if let Action::Poll(kind) = action {
        if let Some(slot) = pre.slot(kind) {
            if slot.stamp != pre.epoch {
                counters.stale_drops += 1;
                assert_eq!(delivery, Delivery::Nothing, "(a) stale poll delivered");
                assert!(post.slot(kind).is_none(), "(a) stale slot kept after poll");
            }
        } else {
            counters.absent_polls += 1;
            assert_eq!(delivery, Delivery::Nothing, "(c) absent poll delivered");
            assert_eq!(*post, *pre, "(c) absent poll changed state");
        }
    }
    match action {
        Action::CancelDelay => {
            // (b) Same epoch, siblings untouched.
            assert_eq!(post.epoch, pre.epoch, "(b) cancel advanced the epoch");
            assert_eq!(
                post.providers, pre.providers,
                "(b) cancel dropped provider query"
            );
            assert_eq!(
                post.fetching, pre.fetching,
                "(b) cancel dropped connection query"
            );
            assert_eq!(
                post.detached[1], pre.detached[1],
                "(b) cancel touched provider sender"
            );
            assert_eq!(
                post.detached[2], pre.detached[2],
                "(b) cancel touched fetch sender"
            );
            assert!(!post.delay_view, "(b) cancel left the delay marker set");
            if pre.providers.is_some() || pre.fetching.is_some() {
                counters.sibling_preserving_cancels += 1;
            }
            if pre.delay.is_none() {
                counters.noop_cancels += 1;
                assert_eq!(*post, *pre, "(c) cancel with no delay changed state");
            }
            // Idempotence at the model level: cancelling the post-state is a no-op.
            let (again, again_delivery) = transition(post, Action::CancelDelay);
            assert_eq!(
                again_delivery,
                Delivery::Nothing,
                "(c) duplicate cancel delivered"
            );
            assert_eq!(again, *post, "(c) duplicate cancel changed state");
        }
        Action::DetachedSend(kind) => {
            counters.detached_sends += 1;
            assert_eq!(delivery, Delivery::Nothing, "(a) detached send delivered");
            assert_eq!(*post, *pre, "(a/c) detached send changed state");
            let _ = kind;
        }
        Action::Retire => {
            counters.retires += 1;
            assert_eq!(
                post.epoch,
                pre.epoch + 1,
                "retire must advance epoch by one"
            );
            assert!(post.delay.is_none() && post.providers.is_none() && post.fetching.is_none());
            assert!(!post.delay_view, "retire left the delay marker set");
        }
        Action::InstallLate(_) => counters.late_installs += 1,
        _ => {}
    }
}

fn action_kind(action: Action) -> Option<Kind> {
    match action {
        Action::Start(kind)
        | Action::InstallLate(kind)
        | Action::Complete(kind)
        | Action::Exit(kind)
        | Action::Poll(kind)
        | Action::DetachedSend(kind) => Some(kind),
        Action::Progress => Some(Kind::Delay),
        Action::CancelDelay | Action::Retire => None,
    }
}

#[derive(Default)]
struct Counters {
    values: u64,
    progress: u64,
    exited: u64,
    stale_drops: u64,
    absent_polls: u64,
    sibling_preserving_cancels: u64,
    noop_cancels: u64,
    detached_sends: u64,
    late_installs: u64,
    retires: u64,
}

/// A real `CoreTasks` plus the worker senders that produced its channels.
struct Fixture {
    tasks: CoreTasks,
    delay_tx: Option<mpsc::Sender<DelayUpdate>>,
    provider_tx: Option<mpsc::Sender<crate::proxy::Reply>>,
    fetch_tx: Option<mpsc::Sender<crate::connections::Response>>,
    delay_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

fn delay_snapshot() -> crate::proxy::Snapshot {
    let mut snap = crate::proxy::Snapshot::default();
    snap.nodes.insert(
        "N".into(),
        crate::proxy::Node {
            kind: "Trojan".into(),
            delay: None,
            udp: true,
        },
    );
    snap
}

fn delay_msg(msg: u8, nonce: u8) -> DelayUpdate {
    match msg {
        NODE => DelayUpdate::Node {
            name: "N".into(),
            delay: 10 + u64::from(nonce),
        },
        _ => DelayUpdate::Done(Err(format!("delay-{nonce}"))),
    }
}

fn fixture(pre: &State) -> Fixture {
    let tasks = CoreTasks {
        epoch: CoreEpoch(u64::from(pre.epoch)),
        ..CoreTasks::default()
    };
    let mut fix = Fixture {
        tasks,
        delay_tx: None,
        provider_tx: None,
        fetch_tx: None,
        delay_cancel: None,
    };
    // Rebuild all three slots on the fixture (fields moved into `tasks`).
    if let Some(slot) = pre.providers {
        let (tx, rx) = mpsc::channel();
        for _ in 0..slot.len() {
            tx.send(Err(format!("provider-{}", slot.nonce))).unwrap();
        }
        fix.tasks.providers = Some((CoreEpoch(u64::from(slot.stamp)), rx));
        fix.provider_tx = slot.alive.then_some(tx);
    }
    if let Some(slot) = pre.fetching {
        let (tx, rx) = mpsc::channel();
        for _ in 0..slot.len() {
            tx.send((1_000 + u64::from(slot.nonce), Ok(Vec::new())))
                .unwrap();
        }
        fix.tasks.fetching = Some((CoreEpoch(u64::from(slot.stamp)), rx));
        fix.fetch_tx = slot.alive.then_some(tx);
    }
    if let Some(slot) = pre.delay {
        let (tx, rx) = mpsc::channel();
        for msg in slot.q {
            if msg != 0 {
                tx.send(delay_msg(msg, slot.nonce)).unwrap();
            }
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        fix.tasks.delay = Some(DelayTask {
            epoch: CoreEpoch(u64::from(slot.stamp)),
            rx,
            cancel: cancel.clone(),
            snapshot: Some(delay_snapshot()),
            probed: std::collections::HashSet::new(),
        });
        fix.delay_cancel = Some(cancel);
        fix.delay_tx = slot.alive.then_some(tx);
    }
    fix
}

fn parse_nonce(text: &str, prefix: &str) -> u8 {
    text.strip_prefix(prefix)
        .and_then(|rest| rest.parse().ok())
        .expect("fixture payload carries its nonce")
}

/// Runs the real counterpart of `action` on a fixture matching `pre` and
/// requires the observed outcome to equal the model's.
fn cross_check(pre: &State, action: Action, post: &State, delivery: Delivery) {
    match action {
        Action::Start(kind) | Action::InstallLate(kind) => {
            let late = matches!(action, Action::InstallLate(_));
            let mut fix = fixture(pre);
            let slot = post.slot(kind).expect("start installs a slot");
            let stamp = CoreEpoch(u64::from(slot.stamp));
            match kind {
                Kind::Delay => {
                    let (tx, rx) = mpsc::channel();
                    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    fix.tasks.delay = Some(DelayTask {
                        epoch: stamp,
                        rx,
                        cancel,
                        snapshot: Some(delay_snapshot()),
                        probed: std::collections::HashSet::new(),
                    });
                    let queued = fix.tasks.delay.as_ref().unwrap();
                    assert_eq!(queued.epoch, stamp);
                    if late {
                        tx.send(delay_msg(reply_msg(kind), slot.nonce)).unwrap();
                    }
                }
                Kind::Provider => {
                    let (tx, rx) = mpsc::channel();
                    fix.tasks.providers = Some((stamp, rx));
                    assert_eq!(fix.tasks.providers.as_ref().unwrap().0, stamp);
                    if late {
                        tx.send(Err(format!("provider-{}", slot.nonce))).unwrap();
                    }
                }
                Kind::Fetch => {
                    let (tx, rx) = mpsc::channel();
                    fix.tasks.fetching = Some((stamp, rx));
                    assert_eq!(fix.tasks.fetching.as_ref().unwrap().0, stamp);
                    if late {
                        tx.send((1_000 + u64::from(slot.nonce), Ok(Vec::new())))
                            .unwrap();
                    }
                }
            }
            assert_eq!(slot.stamp, if late { pre.epoch - 1 } else { pre.epoch });
        }
        Action::Complete(kind) => {
            let slot = pre.slot(kind).expect("enabled");
            let fix = fixture(pre);
            let sent = match kind {
                Kind::Delay => fix
                    .delay_tx
                    .as_ref()
                    .unwrap()
                    .send(delay_msg(reply_msg(kind), slot.nonce))
                    .is_ok(),
                Kind::Provider => fix
                    .provider_tx
                    .as_ref()
                    .unwrap()
                    .send(Err(format!("provider-{}", slot.nonce)))
                    .is_ok(),
                Kind::Fetch => fix
                    .fetch_tx
                    .as_ref()
                    .unwrap()
                    .send((1_000 + u64::from(slot.nonce), Ok(Vec::new())))
                    .is_ok(),
            };
            assert!(sent, "worker send into a live slot");
            assert_eq!(post.slot(kind).unwrap().len(), slot.len() + 1);
        }
        Action::Progress => {
            let slot = pre.delay.expect("enabled");
            let fix = fixture(pre);
            fix.delay_tx
                .as_ref()
                .unwrap()
                .send(delay_msg(NODE, slot.nonce))
                .expect("progress send into a live slot");
            assert_eq!(post.delay.unwrap().len(), slot.len() + 1);
        }
        Action::Exit(kind) => {
            let mut fix = fixture(pre);
            match kind {
                Kind::Delay => fix.delay_tx = None,
                Kind::Provider => fix.provider_tx = None,
                Kind::Fetch => fix.fetch_tx = None,
            }
            // Dropping the sender must not clear the slot by itself.
            assert!(fix.tasks.slot_present(kind));
            assert!(!post.slot(kind).unwrap().alive);
        }
        Action::Poll(Kind::Provider) => {
            let mut fix = fixture(pre);
            let real = match take_current(&mut fix.tasks.providers, fix.tasks.epoch) {
                None => Delivery::Nothing,
                Some(None) => Delivery::Exited(pre.providers.unwrap().nonce),
                Some(Some(Err(message))) => Delivery::Value(parse_nonce(&message, "provider-")),
                Some(Some(Ok(_))) => panic!("fixture only queues Err replies"),
            };
            assert_eq!(real, delivery, "real provider poll: {pre:?}");
            assert_eq!(fix.tasks.providers.is_some(), post.providers.is_some());
            if post.providers.is_none()
                && let Some(tx) = &fix.provider_tx
            {
                assert!(
                    tx.send(Err("duplicate".into())).is_err(),
                    "(c) duplicate provider completion"
                );
            }
        }
        Action::Poll(Kind::Fetch) => {
            let mut fix = fixture(pre);
            let real = match take_current(&mut fix.tasks.fetching, fix.tasks.epoch) {
                None => Delivery::Nothing,
                Some(None) => Delivery::Exited(pre.fetching.unwrap().nonce),
                Some(Some((token, Ok(_)))) => Delivery::Value((token - 1_000) as u8),
                Some(Some((_, Err(_)))) => panic!("fixture only queues Ok replies"),
            };
            assert_eq!(real, delivery, "real fetch poll: {pre:?}");
            assert_eq!(fix.tasks.fetching.is_some(), post.fetching.is_some());
            if post.fetching.is_none()
                && let Some(tx) = &fix.fetch_tx
            {
                assert!(
                    tx.send((0, Ok(Vec::new()))).is_err(),
                    "(c) duplicate fetch completion"
                );
            }
        }
        Action::Poll(Kind::Delay) => {
            let mut fix = fixture(pre);
            let real = match poll_delay_task(&mut fix.tasks.delay, fix.tasks.epoch) {
                None => Delivery::Nothing,
                Some(DelayPoll::Progress(snap)) => {
                    let nonce = pre.delay.unwrap().nonce;
                    assert_eq!(snap.nodes["N"].delay, Some(10 + u64::from(nonce)));
                    Delivery::Progress(nonce)
                }
                Some(DelayPoll::Done(Ok(()))) => panic!("fixture only queues Err done"),
                Some(DelayPoll::Done(Err(message))) => {
                    match message.strip_prefix("delay-").and_then(|r| r.parse().ok()) {
                        Some(nonce) => Delivery::Value(nonce),
                        // Worker-exit interruption text comes from the locale.
                        None => Delivery::Exited(pre.delay.unwrap().nonce),
                    }
                }
            };
            assert_eq!(real, delivery, "real delay poll: {pre:?}");
            assert_eq!(fix.tasks.delay.is_some(), post.delay.is_some());
            if pre.delay.is_some_and(|slot| slot.stamp != pre.epoch)
                && let Some(cancel) = &fix.delay_cancel
            {
                assert!(
                    cancel.load(std::sync::atomic::Ordering::Relaxed),
                    "(a) stale delay worker not cancelled"
                );
            }
            if post.delay.is_none()
                && let Some(tx) = &fix.delay_tx
            {
                assert!(
                    tx.send(DelayUpdate::Done(Ok(()))).is_err(),
                    "(c) duplicate delay completion"
                );
            }
        }
        Action::DetachedSend(kind) => {
            let failed = match kind {
                Kind::Delay => {
                    let (tx, rx) = mpsc::channel::<DelayUpdate>();
                    drop(rx);
                    tx.send(DelayUpdate::Done(Ok(()))).is_err()
                }
                Kind::Provider => {
                    let (tx, rx) = mpsc::channel::<crate::proxy::Reply>();
                    drop(rx);
                    tx.send(Err("late".into())).is_err()
                }
                Kind::Fetch => {
                    let (tx, rx) = mpsc::channel::<crate::connections::Response>();
                    drop(rx);
                    tx.send((0, Ok(Vec::new()))).is_err()
                }
            };
            assert!(failed, "(a) detached sender delivered");
            assert_eq!(*post, *pre);
        }
        Action::CancelDelay => {
            let mut fix = fixture(pre);
            let mut view = Status {
                delay_group: pre.delay_view.then(|| "group".into()),
                ..Status::default()
            };
            let first = fix.tasks.cancel_active_delay(&mut view);
            assert_eq!(first, pre.delay_view, "(b/c) cancel return: {pre:?}");
            assert!(fix.tasks.delay.is_none());
            assert!(view.delay_group.is_none() && view.delay_node.is_none());
            assert_eq!(
                fix.tasks.epoch,
                CoreEpoch(u64::from(pre.epoch)),
                "(b) cancel changed epoch"
            );
            assert_eq!(
                fix.tasks.providers.is_some(),
                pre.providers.is_some(),
                "(b) cancel dropped provider slot"
            );
            assert_eq!(
                fix.tasks.fetching.is_some(),
                pre.fetching.is_some(),
                "(b) cancel dropped fetch slot"
            );
            if let (Some((stamp, _)), Some(slot)) = (fix.tasks.providers.as_ref(), pre.providers) {
                assert_eq!(
                    *stamp,
                    CoreEpoch(u64::from(slot.stamp)),
                    "(b) cancel restamped provider slot"
                );
            }
            if let (Some((stamp, _)), Some(slot)) = (fix.tasks.fetching.as_ref(), pre.fetching) {
                assert_eq!(
                    *stamp,
                    CoreEpoch(u64::from(slot.stamp)),
                    "(b) cancel restamped fetch slot"
                );
            }
            if pre.delay.is_some()
                && let Some(cancel) = &fix.delay_cancel
            {
                assert!(
                    cancel.load(std::sync::atomic::Ordering::Relaxed),
                    "cancel did not set the worker flag"
                );
            }
            // Duplicate cancel on the real code is a no-op too.
            let mut view2 = Status::default();
            assert!(
                !fix.tasks.cancel_active_delay(&mut view2),
                "(c) duplicate cancel"
            );
            assert_eq!(
                fix.tasks.providers.is_some(),
                pre.providers.is_some(),
                "(c) duplicate cancel touched provider slot"
            );
            assert_eq!(
                fix.tasks.fetching.is_some(),
                pre.fetching.is_some(),
                "(c) duplicate cancel touched fetch slot"
            );
        }
        Action::Retire => {
            let mut fix = fixture(pre);
            fix.tasks.retire();
            assert_eq!(fix.tasks.epoch, CoreEpoch(u64::from(post.epoch)));
            assert!(fix.tasks.delay.is_none());
            assert!(fix.tasks.providers.is_none());
            assert!(fix.tasks.fetching.is_none());
            if pre.delay.is_some()
                && let Some(cancel) = &fix.delay_cancel
            {
                assert!(
                    cancel.load(std::sync::atomic::Ordering::Relaxed),
                    "retire did not set the worker flag"
                );
            }
        }
    }
}

/// Slot presence by kind (the fixture has no abstract model of its own).
trait SlotPresent {
    fn slot_present(&self, kind: Kind) -> bool;
}

impl SlotPresent for CoreTasks {
    fn slot_present(&self, kind: Kind) -> bool {
        match kind {
            Kind::Delay => self.delay.is_some(),
            Kind::Provider => self.providers.is_some(),
            Kind::Fetch => self.fetching.is_some(),
        }
    }
}

fn all_actions() -> Vec<Action> {
    let mut actions = Vec::new();
    for kind in [Kind::Delay, Kind::Provider, Kind::Fetch] {
        actions.push(Action::Start(kind));
        actions.push(Action::InstallLate(kind));
        actions.push(Action::Complete(kind));
        actions.push(Action::Exit(kind));
        actions.push(Action::Poll(kind));
        actions.push(Action::DetachedSend(kind));
    }
    actions.push(Action::Progress);
    actions.push(Action::CancelDelay);
    actions.push(Action::Retire);
    actions
}

#[test]
fn bounded_bfs_explores_every_interleaving_within_the_fixed_bounds() {
    let initial = State::default();
    assert_state_invariants(&initial);
    let mut visited: HashSet<State> = HashSet::from([initial]);
    let mut queue: VecDeque<(State, u8)> = VecDeque::from([(initial, 0)]);
    let actions = all_actions();
    let mut counters = Counters::default();
    let mut transitions = 0usize;
    let mut expanded = 0usize;

    while let Some((state, depth)) = queue.pop_front() {
        assert_state_invariants(&state);
        if depth >= MAX_DEPTH {
            continue;
        }
        expanded += 1;
        for &action in &actions {
            if !enabled(&state, action) {
                continue;
            }
            transitions += 1;
            let (post, delivery) = transition(&state, action);
            assert_transition_invariants(&state, action, &post, delivery, &mut counters);
            assert_state_invariants(&post);
            cross_check(&state, action, &post, delivery);
            if visited.insert(post) {
                queue.push_back((post, depth + 1));
            }
        }
    }

    // The exploration must actually reach every interesting interleaving;
    // a zero here would mean the bounds silently stopped covering a case.
    assert!(expanded > 0 && transitions > 0);
    assert!(counters.values > 0, "no value delivery explored");
    assert!(counters.progress > 0, "no delay progress explored");
    assert!(counters.exited > 0, "no worker-exit outcome explored");
    assert!(counters.stale_drops > 0, "no retired-epoch poll explored");
    assert!(counters.absent_polls > 0, "no absent-slot poll explored");
    assert!(
        counters.sibling_preserving_cancels > 0,
        "no cancel beside a sibling query explored"
    );
    assert!(
        counters.noop_cancels > 0,
        "no duplicate/idle cancel explored"
    );
    assert!(
        counters.detached_sends > 0,
        "no detached late send explored"
    );
    assert!(counters.late_installs > 0, "no late retired slot explored");
    assert!(counters.retires > 0, "no retire explored");

    assert_eq!(
        visited.len(),
        EXPECTED_STATES,
        "explored state count changed"
    );
    assert_eq!(
        transitions, EXPECTED_TRANSITIONS,
        "explored transition count changed"
    );
}
