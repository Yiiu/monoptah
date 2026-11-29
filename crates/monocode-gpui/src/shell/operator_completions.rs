//! Durable completion groups for ordinary project sessions.
use super::*;
use monocode_core::store::{OperatorCompletionGroup, OperatorSubscription, WorkerOutcome};
use std::collections::VecDeque;

type Report = (Vec<OperatorSubscription>, String, HashSet<String>);

type Deferred = Box<dyn FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)>;

#[derive(Default)]
pub(super) struct Writes {
    active: HashSet<i64>,
    waiting: HashMap<i64, VecDeque<Deferred>>,
    retrying: HashSet<i64>,
    dispatched: HashSet<(i64, String)>,
    // SessionChanged may arrive while the previous SQLite snapshot is in flight.
    settled: HashMap<(i64, String), (WorkerOutcome, String)>,
}

impl Shell {
    fn operator_worker_in_scope(&self, caller: i64, worker: i64, cx: &App) -> bool {
        let Some(parent) = self.session_summaries.get(&caller) else {
            return false;
        };
        self.session_summaries.get(&worker).is_some_and(|child| {
            !child.cwd.starts_with("remote://")
                && !self.is_cloud(worker)
                && monocode_core::files::path_key(&child.cwd)
                    == monocode_core::files::path_key(&parent.cwd)
                && caller != worker
                && !self.orchestration_worker(worker)
                && !self.is_terminal(worker)
                && self
                    .monos
                    .as_ref()
                    .is_none_or(|monos| !monos.read(cx).is_mono_session(worker))
        })
    }

    pub(super) fn observe_operator_completions(
        &mut self,
        view: &Entity<Conversation>,
        caller: i64,
        cx: &mut Context<Self>,
    ) {
        let input = view.read(cx).input.clone();
        let mut empty = input.read(cx).content.is_empty();
        self.observations
            .push(cx.observe(&input, move |this, input, cx| {
                let was_empty = empty;
                empty = input.read(cx).content.is_empty();
                if empty && !was_empty && this.operator_subscriptions.contains_key(&caller) {
                    this.check_operator_completions(cx);
                }
            }));
    }
    fn armed_operator_subscriptions(
        &self,
        caller: i64,
        group: OperatorCompletionGroup,
        session: i64,
        title: String,
        request: String,
    ) -> Vec<OperatorSubscription> {
        let mut subscriptions = self
            .operator_subscriptions
            .get(&caller)
            .cloned()
            .unwrap_or_default();
        subscriptions.retain(|s| !s.delivered);
        if subscriptions.iter().any(|s| s.request == request) {
            return subscriptions;
        }
        subscriptions.push(OperatorSubscription {
            session,
            title,
            group,
            outcome: None,
            delivered: false,
            request,
            response: None,
            report_id: None,
        });
        subscriptions
    }

    #[cfg(test)]
    pub(super) fn arm_operator_completion(
        &mut self,
        caller: i64,
        group: OperatorCompletionGroup,
        session: i64,
        title: String,
    ) -> Result<(), String> {
        let request = self
            .operator_subscriptions
            .get(&caller)
            .and_then(|subs| {
                subs.iter()
                    .find(|s| s.session == session && s.group == group && !s.delivered)
            })
            .map(|s| s.request.clone())
            .unwrap_or_else(monocode_core::mono::new_id);
        // Fixture workers simulate the start of a new turn after installing a real app send.
        if let Some(subs) = self.operator_subscriptions.get_mut(&caller) {
            subs.retain(|s| s.request != request);
        }
        let subscriptions =
            self.armed_operator_subscriptions(caller, group, session, title, request);
        self.operator_completion_storage_ready()?;
        locked(&self.store)?.save_operator_subscriptions(caller, &subscriptions)?;
        self.install_operator_completions(caller, subscriptions);
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn dismiss_operator_completion(
        &mut self,
        caller: i64,
        session: i64,
    ) -> Result<(), String> {
        self.operator_completion_storage_ready()?;
        let Some(mut subscriptions) = self.operator_subscriptions.get(&caller).cloned() else {
            return Ok(());
        };
        subscriptions.retain(|s| s.session != session);
        locked(&self.store)?.save_operator_subscriptions(caller, &subscriptions)?;
        self.install_operator_completions(caller, subscriptions);
        Ok(())
    }
    fn operator_completion_storage_ready(&self) -> Result<(), String> {
        match &self.operator_subscription_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
    fn install_operator_completions(
        &mut self,
        caller: i64,
        subscriptions: Vec<OperatorSubscription>,
    ) {
        self.operator_writes.dispatched.retain(|(owner, id)| {
            *owner != caller
                || subscriptions
                    .iter()
                    .any(|s| !s.delivered && s.report_id.as_ref() == Some(id))
        });
        self.operator_writes.settled.retain(|(owner, request), _| {
            *owner != caller
                || subscriptions
                    .iter()
                    .any(|s| &s.request == request && s.outcome.is_none())
        });
        if subscriptions.is_empty() {
            self.operator_subscriptions.remove(&caller);
        } else {
            self.operator_subscriptions.insert(caller, subscriptions);
        }
    }

    fn after_operator_write(
        &mut self,
        caller: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.operator_writes.active.contains(&caller) {
            self.operator_writes
                .waiting
                .entry(caller)
                .or_default()
                .push_back(Box::new(action));
        } else {
            action(self, window, cx);
        }
    }

    pub(super) fn save_operator_completions(
        &mut self,
        caller: i64,
        subscriptions: Vec<OperatorSubscription>,
        cx: &mut Context<Self>,
        after: impl FnOnce(&mut Self, Result<(), String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let started = self.operator_writes.active.insert(caller);
        debug_assert!(started);
        let store = self.store.clone();
        let storage = self.operator_completion_storage_ready();
        let saved = cx.background_executor().spawn(async move {
            let result = storage
                .and_then(|()| locked(&store)?.save_operator_subscriptions(caller, &subscriptions));
            (subscriptions, result)
        });
        cx.spawn(async move |this, cx| {
            let (subscriptions, result) = saved.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.operator_writes.active.remove(&caller);
                if result.is_ok() {
                    this.install_operator_completions(caller, subscriptions);
                }
                let saved = result.is_ok();
                after(this, result, window, cx);
                while !this.operator_writes.active.contains(&caller) {
                    let next = this
                        .operator_writes
                        .waiting
                        .get_mut(&caller)
                        .and_then(VecDeque::pop_front);
                    let Some(next) = next else {
                        this.operator_writes.waiting.remove(&caller);
                        break;
                    };
                    next(this, window, cx);
                }
                if saved {
                    this.check_operator_completions(cx);
                } else {
                    this.retry_operator_completions(caller, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn register_operator_completion(
        &mut self,
        source: (i64, String),
        group: OperatorCompletionGroup,
        child: &Session,
        window: &mut Window,
        cx: &mut Context<Self>,
        after: impl FnOnce(
            &mut Self,
            Result<Vec<OperatorSubscription>, String>,
            &mut Window,
            &mut Context<Self>,
        ) + 'static,
    ) {
        let (caller, request) = source;
        let (session, title) = (child.id, child.title.clone());
        self.after_operator_write(caller, window, cx, move |this, window, cx| {
            if this
                .session_summaries
                .get(&caller)
                .is_none_or(|session| session.archived)
                || this.deleting.contains(&caller)
                || this.archiving.contains(&caller)
            {
                after(
                    this,
                    Err("The Operator session is no longer available".into()),
                    window,
                    cx,
                );
                return;
            }
            let previous = this
                .operator_subscriptions
                .get(&caller)
                .cloned()
                .unwrap_or_default();
            let subscriptions =
                this.armed_operator_subscriptions(caller, group, session, title, request);
            this.save_operator_completions(
                caller,
                subscriptions,
                cx,
                move |this, result, window, cx| {
                    after(this, result.map(|()| previous), window, cx);
                },
            );
        });
    }

    pub(super) fn has_operator_completion(&self, caller: i64, session: i64) -> bool {
        self.operator_writes.active.contains(&caller)
            || self
                .operator_subscriptions
                .get(&caller)
                .is_some_and(|subscriptions| subscriptions.iter().any(|sub| sub.session == session))
    }

    pub(super) fn cancel_operator_completion(
        &mut self,
        caller: i64,
        session: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
        after: impl FnOnce(&mut Self, Result<(), String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.after_operator_write(caller, window, cx, move |this, window, cx| {
            let Some(mut subscriptions) = this.operator_subscriptions.get(&caller).cloned() else {
                after(this, Ok(()), window, cx);
                return;
            };
            let size = subscriptions.len();
            subscriptions.retain(|s| s.session != session);
            if subscriptions.len() == size {
                after(this, Ok(()), window, cx);
            } else {
                this.save_operator_completions(caller, subscriptions, cx, after);
            }
        });
    }
    pub(super) fn restore_operator_completions(&mut self, cx: &mut Context<Self>) {
        // An unfinished provider turn cannot survive an app restart.
        for (caller, subscriptions) in &mut self.operator_subscriptions {
            for subscription in subscriptions.iter_mut().filter(|s| !s.delivered) {
                if subscription.request.is_empty() {
                    subscription.request = format!("legacy-{caller}-{}", subscription.session);
                }
                subscription.outcome.get_or_insert(WorkerOutcome::Stopped);
            }
        }
        self.check_operator_completions(cx);
    }
    fn retry_operator_completions(&mut self, caller: i64, cx: &mut Context<Self>) {
        if self.operator_subscription_error.is_some()
            || !self.operator_writes.retrying.insert(caller)
        {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.operator_writes.retrying.remove(&caller);
                this.check_operator_completions(cx);
            });
        })
        .detach();
    }

    fn operator_group_ready(&self, caller: i64, group: &OperatorCompletionGroup, cx: &App) -> bool {
        let Some(subscriptions) = self.operator_subscriptions.get(&caller) else {
            return false;
        };
        let group: Vec<_> = subscriptions
            .iter()
            .filter(|s| &s.group == group && !s.delivered)
            .collect();
        !group.is_empty()
            && group.iter().all(|s| {
                !s.delivered
                    && !self.archiving.contains(&s.session)
                    && !self.deleting.contains(&s.session)
                    && s.outcome.is_some()
                    && (s.outcome == Some(WorkerOutcome::Removed)
                        || self.operator_worker_in_scope(caller, s.session, cx))
                    && self.session_summaries.get(&s.session).is_none_or(|_| {
                        let metadata = self.session_metadata(s.session, cx);
                        !metadata.busy
                    })
            })
    }
    pub(super) fn check_operator_completions(&mut self, cx: &mut Context<Self>) {
        let callers: Vec<_> = self.operator_subscriptions.keys().copied().collect();
        for caller in callers {
            let mut subscriptions = self.operator_subscriptions[&caller].clone();
            for sub in subscriptions
                .iter()
                .filter(|s| !s.delivered && s.outcome.is_none())
            {
                if let Some(view) = self.sessions.get(&sub.session) {
                    let view = view.read(cx);
                    if let Some(outcome) = view.worker_outcome() {
                        self.operator_writes
                            .settled
                            .entry((caller, sub.request.clone()))
                            .or_insert_with(|| {
                                (
                                    outcome,
                                    monocode_core::response::limit(
                                        &view.external_outcome(cx).1,
                                        12_000,
                                    ),
                                )
                            });
                    }
                }
            }
            if self.operator_writes.active.contains(&caller)
                || self.operator_writes.retrying.contains(&caller)
            {
                continue;
            }
            if self
                .session_summaries
                .get(&caller)
                .is_none_or(|s| s.archived)
            {
                self.save_operator_completions(caller, Vec::new(), cx, show_save_error);
                continue;
            }
            if self.deleting.contains(&caller) {
                continue;
            }
            let mut changed = false;
            for subscription in subscriptions.iter_mut().filter(|s| !s.delivered) {
                if !self.operator_worker_in_scope(caller, subscription.session, cx) {
                    if subscription.outcome != Some(WorkerOutcome::Removed) {
                        subscription.outcome = Some(WorkerOutcome::Removed);
                        subscription.response = None;
                        changed = true;
                    }
                } else if subscription.outcome.is_none()
                    && let Some((outcome, response)) = self
                        .operator_writes
                        .settled
                        .get(&(caller, subscription.request.clone()))
                {
                    subscription.outcome = Some(*outcome);
                    subscription.response = Some(response.clone());
                    changed = true;
                }
            }
            if changed {
                self.save_operator_completions(caller, subscriptions, cx, show_save_error);
                continue;
            }
            let groups: HashSet<_> = self.operator_subscriptions[&caller]
                .iter()
                .filter(|s| !s.delivered)
                .map(|s| s.group.clone())
                .collect();
            for group in groups {
                if self
                    .operator_completion_work
                    .contains(&(caller, group.clone()))
                    || self.archiving.contains(&caller)
                    || !self.operator_group_ready(caller, &group, cx)
                {
                    continue;
                }
                let Some(origin) = self.ensure_session(caller, cx) else {
                    continue;
                };
                origin.update(cx, |v, cx| v.load(cx));
                if self.composer_draft_sessions.contains(&caller)
                    || !origin.read(cx).ready_for_coordinator_report(cx)
                {
                    continue;
                }
                let children: Vec<_> = self.operator_subscriptions[&caller]
                    .iter()
                    .filter(|s| s.group == group && !s.delivered)
                    .cloned()
                    .collect();
                let responses: Vec<_> = children
                    .iter()
                    .map(|s| {
                        if let Some(response) = &s.response {
                            return Some(response.clone());
                        }
                        if s.outcome == Some(WorkerOutcome::Removed) {
                            return None;
                        }
                        self.sessions
                            .get(&s.session)
                            .filter(|v| v.read(cx).history_loaded())
                            .map(|v| v.read(cx).external_outcome(cx).1)
                    })
                    .collect();
                self.operator_completion_work
                    .insert((caller, group.clone()));
                let store = self.store.clone();
                let work = cx.background_executor().spawn(async move {
                    let mut accepted = HashSet::new();
                    let reservations: HashSet<_> = children
                        .iter()
                        .filter_map(|s| s.report_id.as_ref())
                        .collect();
                    for id in reservations {
                        if locked(&store)?
                            .setting(&format!("mono-delivered:{caller}:{id}"))?
                            .is_some()
                        {
                            accepted.insert(id.clone());
                        }
                    }
                    children
                        .iter()
                        .zip(responses)
                        .map(|(s, response)| {
                            let prose = match response {
                                Some(response) => response,
                                None if s.outcome == Some(WorkerOutcome::Removed) => String::new(),
                                None => {
                                    let transcript = locked(&store)?.load(s.session)?;
                                    monocode_core::response::final_prose(&transcript.rows)
                                }
                            };
                            Ok(format!(
                                "Session {}: {}\nOutcome: {}\n{}",
                                s.session,
                                s.title,
                                s.outcome.unwrap().label(),
                                monocode_core::response::limit(&prose, 12_000)
                            ))
                        })
                        .collect::<Result<Vec<_>, String>>()
                        .map(|blocks| (children, blocks.join("\n\n"), accepted))
                });
                cx.spawn(async move |this, cx| {
                    let report = work.await;
                    let _ = this.update(cx, |this, cx| {
                        this.deliver_operator_completion(caller, group, report, cx);
                    });
                })
                .detach();
            }
        }
    }
    pub(super) fn deliver_operator_completion(
        &mut self,
        caller: i64,
        group: OperatorCompletionGroup,
        report: Result<Report, String>,
        cx: &mut Context<Self>,
    ) {
        self.operator_completion_work
            .remove(&(caller, group.clone()));
        let (children, mut report, accepted) = match report {
            Ok(report) => report,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                self.retry_operator_completions(caller, cx);
                return;
            }
        };
        if self
            .session_summaries
            .get(&caller)
            .is_none_or(|s| s.archived)
            || self.deleting.contains(&caller)
            || self.archiving.contains(&caller)
            || self.operator_writes.active.contains(&caller)
            || !self.operator_group_ready(caller, &group, cx)
        {
            return;
        }
        let current = self.operator_subscriptions[&caller]
            .iter()
            .filter(|s| s.group == group && !s.delivered);
        if !current.eq(children.iter()) {
            self.check_operator_completions(cx);
            return;
        }
        let Some(origin) = self.sessions.get(&caller).cloned() else {
            return;
        };
        if self.composer_draft_sessions.contains(&caller)
            || !origin.read(cx).ready_for_coordinator_report(cx)
        {
            return;
        }
        let mut subscriptions = self.operator_subscriptions[&caller].clone();
        if !accepted.is_empty() {
            for sub in &mut subscriptions {
                if sub
                    .report_id
                    .as_ref()
                    .is_some_and(|id| accepted.contains(id))
                {
                    sub.delivered = true;
                }
            }
            self.save_operator_completions(caller, subscriptions, cx, show_save_error);
            return;
        }
        let reservation = children[0]
            .report_id
            .as_ref()
            .filter(|id| children.iter().all(|s| s.report_id.as_ref() == Some(*id)));
        let Some(id) = reservation.cloned() else {
            let id = format!("operator-report-{}", monocode_core::mono::new_id());
            for sub in subscriptions
                .iter_mut()
                .filter(|s| s.group == group && !s.delivered)
            {
                sub.report_id = Some(id.clone());
            }
            // A reservation remains pending across drafts, failed writes, and process restarts.
            self.save_operator_completions(caller, subscriptions, cx, show_save_error);
            return;
        };
        let pending: Vec<_> = subscriptions
            .iter()
            .filter(|s| !s.delivered && s.group != group)
            .map(|s| format!("Session {}: {}", s.session, s.title))
            .collect();
        if !pending.is_empty() {
            report.push_str(&format!(
                "\n\nOther reports pending:\n{}\nMore reports will follow.",
                pending.join("\n")
            ));
        }
        if !self.operator_writes.dispatched.insert((caller, id.clone())) {
            // The conversation became idle without an acceptance receipt, e.g. after
            // a failed initial transcript write. Retry without spinning in the UI.
            self.operator_writes.dispatched.remove(&(caller, id));
            self.retry_operator_completions(caller, cx);
            return;
        }
        origin.update(cx, |view, cx| view.send_operator_report(id, format!(
            "[Delegated work completed]\nWorker completion is not verification: inspect the results, verify as needed, then tell the user.\n\n{report}"
        ), cx));
    }
}

fn show_save_error(
    shell: &mut Shell,
    result: Result<(), String>,
    _: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Err(error) = result {
        shell.error = Some(error);
        cx.notify();
    }
}
