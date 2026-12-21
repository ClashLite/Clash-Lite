//! Download scheduler and worker state machine.  Network IO runs without the runtime lock;
//! every commit re-checks the per-record generation so late responses are discarded.
use super::*;

struct FetchPlan {
    url: String,
    settings: core::DownloadSettings,
    auth: Option<String>,
    extra: Vec<(String, String)>,
    current_proxy: Option<String>,
    fingerprint: String,
    conditional: bool,
}

struct WorkerJob {
    epoch: u64,
    task_id: String,
    record_id: String,
    generation: u64,
    cancel: Arc<AtomicBool>,
    transport: Arc<dyn Transport>,
    clock: Arc<dyn Clock>,
}

struct AttemptFailure<'a> {
    code: &'a str,
    retryable: bool,
    needs_user: bool,
    retry_after_ms: Option<u64>,
    attempt: u32,
}

fn worker_current(
    rt: &Runtime,
    epoch: u64,
    task_id: &str,
    record_id: &str,
    generation: u64,
) -> bool {
    if !rt.initialized || rt.epoch != epoch {
        return false;
    }
    if rt.generations.get(record_id).copied().unwrap_or(0) != generation {
        return false;
    }
    if rt
        .active_tasks
        .get(record_id)
        .map(|x| x != task_id)
        .unwrap_or(true)
    {
        return false;
    }
    rt.tasks
        .get(task_id)
        .map(|t| !t.terminal())
        .unwrap_or(false)
}

fn make_plan(rt: &Runtime, rec: &Record) -> Result<FetchPlan, (&'static str, bool, bool)> {
    let link = rec.link.as_deref().ok_or(("link.missing", false, false))?;
    let url = core::unseal(link).map_err(|_| ("link.unseal", false, true))?;
    let auth = match rec.settings.auth_header.as_deref() {
        Some(sealed) => Some(core::unseal(sealed).map_err(|_| ("auth.unseal", false, true))?),
        None => None,
    };
    let fingerprint = fetch_fingerprint(&url, &rec.settings);
    let same_fp = rec.cache.fetch_fingerprint.as_deref() == Some(fingerprint.as_str());
    let same_override = rec.cache.override_sha.as_deref()
        == Some(override_sha(rt.state.settings.override_yaml.as_deref()).as_str());
    let mut extra = Vec::new();
    let conditional = same_fp && same_override && rec.current_digest.is_some();
    if conditional {
        if let Some(etag) = rec.cache.etag.as_deref() {
            extra.push(("If-None-Match".into(), etag.to_string()));
        }
        if let Some(lm) = rec.cache.last_modified.as_deref() {
            extra.push(("If-Modified-Since".into(), lm.to_string()));
        }
    }
    Ok(FetchPlan {
        url,
        settings: rec.settings.clone(),
        auth,
        extra,
        current_proxy: rt.state.settings.current_proxy.clone(),
        fingerprint,
        conditional,
    })
}

fn terminate_task(rt: &mut Runtime, task_id: &str, record_id: &str, now: u64) {
    if let Some(t) = rt.tasks.get_mut(task_id) {
        t.phase = "done".into();
        t.finished_at = Some(now);
        t.retry_at = None;
        t.error = None;
    }
    if rt
        .active_tasks
        .get(record_id)
        .map(|x| x == task_id)
        .unwrap_or(false)
    {
        rt.active_tasks.remove(record_id);
    }
    rt.last_error = None;
    rt.persist_error = None;
    let _ = spawn_ready_locked(rt);
}

fn stage_commit(rt: &mut Runtime, task_id: &str, record_id: &str, phase: &str) {
    if let Some(t) = rt.tasks.get_mut(task_id) {
        t.phase = phase.into();
    }
    let mut candidate = rt.state.clone();
    if let Some(r) = candidate.record_mut(record_id) {
        r.phase = phase.into();
    }
    let _ = commit_state(rt, candidate);
}

/// Record a failed attempt.  Returns the retry delay while another attempt will
/// run, or None after the task has entered a terminal failed state.
fn fail_attempt(
    rt: &mut Runtime,
    task_id: &str,
    record_id: &str,
    failure: AttemptFailure<'_>,
) -> Option<u64> {
    let AttemptFailure {
        code,
        retryable,
        needs_user,
        retry_after_ms,
        attempt,
    } = failure;
    let now = rt.clock.now_ms();
    let max_attempts = rt.tasks.get(task_id).map(|t| t.max_attempts).unwrap_or(1);
    if retryable && !needs_user && attempt < max_attempts {
        let delay = retry_delay_ms(attempt, retry_after_ms);
        if let Some(t) = rt.tasks.get_mut(task_id) {
            t.phase = "waiting".into();
            t.retry_at = Some(now.saturating_add(delay));
            t.error = Some(code.into());
        }
        let mut candidate = rt.state.clone();
        if let Some(r) = candidate.record_mut(record_id) {
            r.phase = "waiting".into();
            r.failure = Some(code.into());
            r.retryable = true;
            r.needs_user = false;
            r.attempts = attempt;
            r.next_attempt_at = None;
        }
        let _ = commit_state(rt, candidate);
        rt.last_error = Some(json!({"code": code, "message": err_text(code)}));
        return Some(delay);
    }
    if let Some(t) = rt.tasks.get_mut(task_id) {
        t.phase = "failed".into();
        t.finished_at = Some(now);
        t.retry_at = None;
        t.error = Some(code.into());
    }
    if rt
        .active_tasks
        .get(record_id)
        .map(|x| x == task_id)
        .unwrap_or(false)
    {
        rt.active_tasks.remove(record_id);
    }
    let mut candidate = rt.state.clone();
    if let Some(r) = candidate.record_mut(record_id) {
        r.phase = "failed".into();
        r.failure = Some(code.into());
        r.retryable = retryable;
        r.needs_user = needs_user;
        r.attempts = attempt;
        r.next_attempt_at = None;
        if matches!(code, "auth.rejected" | "auth.invalid" | "auth.unseal") {
            r.settings.auth_invalid = true;
        }
    }
    let _ = commit_state(rt, candidate);
    rt.last_error = Some(json!({"code": code, "message": err_text(code)}));
    let _ = spawn_ready_locked(rt);
    None
}

pub(super) fn start_update_locked(
    rt: &mut Runtime,
    id: &str,
    kind: &str,
    batch: Option<String>,
) -> Result<(String, bool), ActionError> {
    if let Some(tid) = rt.active_tasks.get(id) {
        return Ok((tid.clone(), true));
    }
    let rec = rt
        .state
        .record(id)
        .ok_or_else(|| ActionError::code("record.not_found"))?
        .clone();
    if rec.link.is_none() {
        return Err(ActionError::code("link.missing"));
    }
    let now = rt.clock.now_ms();
    let mut candidate = rt.state.clone();
    if let Some(r) = candidate.record_mut(id) {
        r.phase = "waiting".into();
        r.failure = None;
        r.retryable = false;
        r.needs_user = false;
        r.attempts = 0;
        r.next_attempt_at = None;
    }
    commit_state(rt, candidate)?;
    rt.next_task = rt.next_task.saturating_add(1);
    let tid = format!("task-{}", rt.next_task);
    let task = TaskState {
        id: tid.clone(),
        record_id: id.to_string(),
        kind: kind.to_string(),
        batch,
        phase: "waiting".into(),
        attempt: 0,
        max_attempts: rt.state.settings.max_attempts.max(1),
        cancel: Arc::new(AtomicBool::new(false)),
        started_at: now,
        finished_at: None,
        retry_at: None,
        error: None,
        spawned: false,
    };
    rt.tasks.insert(tid.clone(), task);
    rt.task_order.push(tid.clone());
    rt.active_tasks.insert(id.to_string(), tid.clone());
    let _ = spawn_ready_locked(rt);
    Ok((tid, false))
}

pub(super) fn spawn_ready_locked(rt: &mut Runtime) -> usize {
    if !rt.initialized {
        return 0;
    }
    let max = rt.state.settings.max_concurrency.max(1) as usize;
    let mut running = rt
        .tasks
        .values()
        .filter(|t| t.spawned && !t.terminal())
        .count();
    if running >= max {
        return 0;
    }
    let waiting: Vec<String> = rt
        .task_order
        .iter()
        .filter(|tid| {
            rt.tasks
                .get(*tid)
                .map(|t| !t.spawned && t.phase == "waiting")
                .unwrap_or(false)
        })
        .cloned()
        .collect();
    let mut started = 0;
    for tid in waiting {
        if running >= max {
            break;
        }
        let Some(t) = rt.tasks.get_mut(&tid) else {
            continue;
        };
        t.spawned = true;
        let record_id = t.record_id.clone();
        let cancel = t.cancel.clone();
        let generation = rt.generations.get(&record_id).copied().unwrap_or(0);
        let epoch = rt.epoch;
        let transport = rt.transport.clone();
        let clock = rt.clock.clone();
        let task_id = tid.clone();
        let job = WorkerJob {
            epoch,
            task_id,
            record_id,
            generation,
            cancel,
            transport,
            clock,
        };
        std::thread::spawn(move || worker_run(job));
        running += 1;
        started += 1;
    }
    started
}

pub(super) fn tick_locked(rt: &mut Runtime, now: u64) -> usize {
    if !rt.initialized {
        return 0;
    }
    let due: Vec<String> = rt
        .state
        .records
        .iter()
        .filter(|r| {
            r.auto_update
                && r.link.is_some()
                && !r.needs_user
                && !rt.active_tasks.contains_key(&r.id)
                && r.next_attempt_at.map(|t| t <= now).unwrap_or(false)
        })
        .map(|r| r.id.clone())
        .collect();
    let before = rt.active_tasks.len();
    for id in due {
        let _ = start_update_locked(rt, &id, "scheduled", None);
    }
    let added = rt.active_tasks.len().saturating_sub(before);
    let spawned = spawn_ready_locked(rt);
    added + spawned
}

fn worker_run(job: WorkerJob) {
    let WorkerJob {
        epoch,
        task_id,
        record_id,
        generation,
        cancel,
        transport,
        clock,
    } = job;
    loop {
        let plan: FetchPlan;
        let attempt: u32;
        {
            let mut rt = lock_runtime();
            if !worker_current(&rt, epoch, &task_id, &record_id, generation) {
                return;
            }
            let rec = match rt.state.record(&record_id).cloned() {
                Some(r) => r,
                None => return,
            };
            let old_attempt = rt.tasks.get(&task_id).map(|t| t.attempt).unwrap_or(0);
            attempt = old_attempt.saturating_add(1);
            let now = rt.clock.now_ms();
            if let Some(t) = rt.tasks.get_mut(&task_id) {
                t.attempt = attempt;
                t.phase = "fetch".into();
                t.retry_at = None;
                t.error = None;
            }
            let plan_res = make_plan(&rt, &rec);
            let p = match plan_res {
                Ok(p) => p,
                Err((code, retryable, needs_user)) => {
                    let _ = fail_attempt(
                        &mut rt,
                        &task_id,
                        &record_id,
                        AttemptFailure {
                            code,
                            retryable,
                            needs_user,
                            retry_after_ms: None,
                            attempt,
                        },
                    );
                    return;
                }
            };
            let mut candidate = rt.state.clone();
            if let Some(r) = candidate.record_mut(&record_id) {
                r.phase = "fetch".into();
                r.last_attempt_at = Some(now);
                r.attempts = attempt;
            }
            let _ = commit_state(&mut rt, candidate);
            plan = p;
        }
        let fetched = transfer::fetch_with_redirects(
            transport.as_ref(),
            &plan.url,
            &plan.settings,
            plan.current_proxy.as_deref(),
            plan.auth.as_deref(),
            &plan.extra,
            &cancel,
        );
        let mut rt = lock_runtime();
        if !worker_current(&rt, epoch, &task_id, &record_id, generation) {
            return;
        }
        let now = rt.clock.now_ms();
        let fetched = match fetched {
            Ok(f) => f,
            Err(e) => {
                if e == TransferError::Canceled || cancel.load(Ordering::SeqCst) {
                    return;
                }
                let (code, retryable, needs_user, retry_after) = transfer_failure(&e, now);
                if let Some(delay) = fail_attempt(
                    &mut rt,
                    &task_id,
                    &record_id,
                    AttemptFailure {
                        code: &code,
                        retryable,
                        needs_user,
                        retry_after_ms: retry_after,
                        attempt,
                    },
                ) {
                    drop(rt);
                    if !clock.sleep(delay, &cancel) {
                        return;
                    }
                    continue;
                }
                return;
            }
        };
        let rec = match rt.state.record(&record_id).cloned() {
            Some(r) => r,
            None => return,
        };
        let (etag, lm) = transfer::response_digest_headers(&fetched.headers);
        let usage = transfer::parse_usage(&fetched.headers);
        let title = transfer::profile_title(&fetched.headers);
        let status = fetched.status;
        let ov_now = rt.state.settings.override_yaml.clone();
        if status == 304 {
            if !plan.conditional || rec.current_digest.is_none() {
                if let Some(delay) = fail_attempt(
                    &mut rt,
                    &task_id,
                    &record_id,
                    AttemptFailure {
                        code: "http.unexpected_not_modified",
                        retryable: false,
                        needs_user: false,
                        retry_after_ms: None,
                        attempt,
                    },
                ) {
                    drop(rt);
                    if !clock.sleep(delay, &cancel) {
                        return;
                    }
                    continue;
                }
                return;
            }
            stage_commit(&mut rt, &task_id, &record_id, "confirm");
            let mut candidate = rt.state.clone();
            if let Some(r) = candidate.record_mut(&record_id) {
                r.phase = "done".into();
                r.last_success_at = Some(now);
                r.last_attempt_at = Some(now);
                r.failure = None;
                r.retryable = false;
                r.needs_user = false;
                r.attempts = attempt;
                r.settings.auth_invalid = false;
                r.cache.etag = etag.or_else(|| r.cache.etag.clone());
                r.cache.last_modified = lm.or_else(|| r.cache.last_modified.clone());
                r.cache.usage = usage.or_else(|| r.cache.usage.clone());
                r.cache.override_sha = Some(override_sha(ov_now.as_deref()));
                r.cache.fetch_fingerprint = Some(plan.fingerprint.clone());
                r.title_hint = title.or_else(|| r.title_hint.clone());
                r.next_attempt_at = if r.auto_update {
                    Some(now.saturating_add(u64::from(r.interval_minutes) * 60_000))
                } else {
                    None
                };
            }
            match commit_state(&mut rt, candidate) {
                Ok(()) => {
                    terminate_task(&mut rt, &task_id, &record_id, now);
                    return;
                }
                Err(_) => {
                    let _ = fail_attempt(
                        &mut rt,
                        &task_id,
                        &record_id,
                        AttemptFailure {
                            code: "persist.failed",
                            retryable: false,
                            needs_user: false,
                            retry_after_ms: None,
                            attempt,
                        },
                    );
                    return;
                }
            }
        }
        if !(200..=299).contains(&status) {
            let (code, retryable, needs_user, retry_after) =
                status_failure(status, &fetched.headers, now);
            if let Some(delay) = fail_attempt(
                &mut rt,
                &task_id,
                &record_id,
                AttemptFailure {
                    code: &code,
                    retryable,
                    needs_user,
                    retry_after_ms: retry_after,
                    attempt,
                },
            ) {
                drop(rt);
                if !clock.sleep(delay, &cancel) {
                    return;
                }
                continue;
            }
            return;
        }
        stage_commit(&mut rt, &task_id, &record_id, "parse");
        let raw = match core::decode_body(&fetched.body) {
            Ok(s) => s,
            Err(d) => {
                let _ = fail_attempt(
                    &mut rt,
                    &task_id,
                    &record_id,
                    AttemptFailure {
                        code: &d.code,
                        retryable: false,
                        needs_user: true,
                        retry_after_ms: None,
                        attempt,
                    },
                );
                return;
            }
        };
        stage_commit(&mut rt, &task_id, &record_id, "enhance");
        let preview = core::preview(&raw, ov_now.as_deref(), false);
        if !preview.valid {
            let code = preview
                .diagnostics
                .first()
                .map(|d| d.code.clone())
                .unwrap_or_else(|| "validation.failed".into());
            let _ = fail_attempt(
                &mut rt,
                &task_id,
                &record_id,
                AttemptFailure {
                    code: &code,
                    retryable: false,
                    needs_user: true,
                    retry_after_ms: None,
                    attempt,
                },
            );
            return;
        }
        stage_commit(&mut rt, &task_id, &record_id, "validate");
        let raw_sha = core::sha256_hex(raw.as_bytes());
        if write_blob(
            &rt.dir,
            &record_id,
            &raw_blob_name(&raw_sha),
            raw.as_bytes(),
        )
        .is_err()
        {
            if let Some(delay) = fail_attempt(
                &mut rt,
                &task_id,
                &record_id,
                AttemptFailure {
                    code: "persist.failed",
                    retryable: true,
                    needs_user: false,
                    retry_after_ms: None,
                    attempt,
                },
            ) {
                drop(rt);
                if !clock.sleep(delay, &cancel) {
                    return;
                }
                continue;
            }
            return;
        }
        if write_blob(
            &rt.dir,
            &record_id,
            &preview.digest,
            preview.final_yaml.as_bytes(),
        )
        .is_err()
        {
            if let Some(delay) = fail_attempt(
                &mut rt,
                &task_id,
                &record_id,
                AttemptFailure {
                    code: "persist.failed",
                    retryable: true,
                    needs_user: false,
                    retry_after_ms: None,
                    attempt,
                },
            ) {
                drop(rt);
                if !clock.sleep(delay, &cancel) {
                    return;
                }
                continue;
            }
            return;
        }
        let was_active = rt.state.active.as_deref() == Some(record_id.as_str());
        let changed = rec.current_digest.as_deref() != Some(preview.digest.as_str());
        stage_commit(&mut rt, &task_id, &record_id, "confirm");
        if was_active && changed {
            stage_commit(&mut rt, &task_id, &record_id, "apply");
            if let Err(reason) = apply_tx(
                &rt,
                &record_id,
                Some(&preview.digest),
                rec.current_digest.as_deref(),
            ) {
                let _ = fail_attempt(
                    &mut rt,
                    &task_id,
                    &record_id,
                    AttemptFailure {
                        code: apply_failure_code(&reason),
                        retryable: false,
                        needs_user: false,
                        retry_after_ms: None,
                        attempt,
                    },
                );
                return;
            }
        }
        let mut candidate = rt.state.clone();
        let new_revision = rec.revision.saturating_add(if changed { 1 } else { 0 });
        if let Some(r) = candidate.record_mut(&record_id) {
            r.current_digest = Some(preview.digest.clone());
            r.revision = new_revision;
            r.updated_at = now;
            r.last_success_at = Some(now);
            r.last_attempt_at = Some(now);
            r.phase = "done".into();
            r.failure = None;
            r.retryable = false;
            r.needs_user = false;
            r.attempts = attempt;
            r.settings.auth_invalid = false;
            r.cache.etag = etag;
            r.cache.last_modified = lm;
            r.cache.usage = usage.or_else(|| r.cache.usage.clone());
            r.cache.override_sha = Some(override_sha(ov_now.as_deref()));
            r.cache.fetch_fingerprint = Some(plan.fingerprint.clone());
            r.cache.raw_digest = Some(raw_sha.clone());
            r.title_hint = title.or_else(|| r.title_hint.clone());
            if changed {
                r.history.push(HistEntry {
                    digest: preview.digest.clone(),
                    revision: new_revision,
                    saved_at: now,
                    raw_digest: Some(raw_sha.clone()),
                });
                if r.history.len() > 64 {
                    let drop_n = r.history.len() - 64;
                    r.history.drain(0..drop_n);
                }
            }
            r.next_attempt_at = if r.auto_update {
                Some(now.saturating_add(u64::from(r.interval_minutes) * 60_000))
            } else {
                None
            };
        }
        match commit_state(&mut rt, candidate) {
            Ok(()) => {
                terminate_task(&mut rt, &task_id, &record_id, now);
                return;
            }
            Err(_) => {
                if was_active && changed {
                    let _ = apply_tx(
                        &rt,
                        &record_id,
                        rec.current_digest.as_deref(),
                        Some(&preview.digest),
                    );
                }
                let _ = fail_attempt(
                    &mut rt,
                    &task_id,
                    &record_id,
                    AttemptFailure {
                        code: "persist.failed",
                        retryable: false,
                        needs_user: false,
                        retry_after_ms: None,
                        attempt,
                    },
                );
                return;
            }
        }
    }
}
