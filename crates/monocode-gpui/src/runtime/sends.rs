//! Durable local Claude/Codex input attempts. The transport may write only
//! after the exact attempt transitions to Writing under the current lease.
use super::*;
use monocode_core::{
    follow_up::{Message, SendAttempt, SendSettings, SendState, State},
    provider::{SendOutcome, SendTracker, SendingAttempt},
};

pub(super) struct TrackedSends {
    store: Database,
    lease: TurnLease,
    cancel: Arc<AtomicBool>,
    session: i64,
    provider: Kind,
    initial: SendAttempt,
    delivered: AtomicBool,
}

impl TrackedSends {
    pub(super) fn prepare(
        store: &Database,
        lease: &TurnLease,
        cancel: &Arc<AtomicBool>,
        summary: &Session,
        settings: &mut Settings,
        prompt: &str,
    ) -> Result<Option<Arc<Self>>, String> {
        let Some(provider @ (Kind::Claude | Kind::Codex)) = Kind::parse(&summary.provider) else {
            return Ok(None);
        };
        if settings.text_only || settings.mono.is_some() || settings.internal_message {
            return Ok(None);
        }
        let id = settings
            .mono_message_id
            .clone()
            .unwrap_or_else(monocode_core::mono::new_id);
        let (directory, previous) = {
            let db = lease.lock(store)?;
            (
                db.data_dir().map(std::path::Path::to_path_buf),
                db.send_attempts(summary.id)?
                    .into_iter()
                    .find(|attempt| attempt.message.id == id),
            )
        };
        // In-memory app fixtures have no sidecar and cannot exercise restart
        // semantics. Real local chat stores provide a data directory.
        let Some(directory) = directory else {
            return Ok(None);
        };
        if let Some(previous) = &previous {
            if previous.provider != summary.provider
                || previous.settings.account_id != settings.account.id
            {
                return Err("Choose the message's original provider and account to retry.".into());
            }
            if previous
                .binding
                .as_deref()
                .is_some_and(|binding| Some(binding) != summary.provider_id.as_deref())
            {
                return Err("The message's original agent conversation is unavailable.".into());
            }
            previous.settings.apply(settings);
            if settings.plan
                || settings.orchestrator
                || settings.access == monocode_core::agent::AccessMode::ReadOnly
            {
                lease.restrict_app_actions();
            }
        }
        let mode = if settings.orchestrator {
            Some("orchestrator".to_owned())
        } else if settings.plan {
            Some("plan".to_owned())
        } else if settings.operator {
            Some("operator".to_owned())
        } else {
            None
        };
        let mut snapshot = State {
            messages: vec![Message {
                id,
                text: prompt.into(),
                prepared_prompt: settings.prepared_prompt.clone(),
                attachments: settings.attachments.clone(),
                sent_at: settings
                    .turn_model
                    .as_ref()
                    .and_then(|turn| turn.started_at),
                mode,
                ..Default::default()
            }],
            ..Default::default()
        };
        snapshot.retain_attachments(summary.id, Some(&directory))?;
        let message = snapshot.messages.pop().expect("one submitted message");
        settings.attachments = message.attachments.clone();
        let launch = SendSettings::capture(settings.model.as_deref(), settings);
        let initial = lease.lock(store)?.prepare_send_attempt(
            summary.id,
            message,
            launch,
            provider,
            summary.provider_id.as_deref(),
        )?;
        Ok(Some(Arc::new(Self {
            store: store.clone(),
            lease: lease.clone(),
            cancel: cancel.clone(),
            session: summary.id,
            provider,
            initial,
            delivered: AtomicBool::new(false),
        })))
    }

    pub(super) fn initial_id(&self) -> &str {
        &self.initial.message.id
    }

    pub(super) fn initial_message(&self) -> &Message {
        &self.initial.message
    }

    pub(super) fn delivered(&self) -> bool {
        self.delivered.load(Ordering::Acquire)
    }

    pub(super) fn initial_state(&self) -> Option<SendState> {
        locked(&self.store)
            .ok()?
            .send_attempts(self.session)
            .ok()?
            .into_iter()
            .find(|attempt| attempt.id == self.initial.id)
            .map(|attempt| attempt.state)
    }
}

impl SendTracker for TrackedSends {
    fn begin(
        &self,
        message: Option<&Message>,
        binding: Option<&str>,
    ) -> Result<SendingAttempt, String> {
        stop_requested(&self.cancel)?;
        let db = self.lease.lock(&self.store)?;
        let steer = message
            .map(|message| {
                db.prepare_send_attempt(
                    self.session,
                    message.clone(),
                    self.initial.settings.clone(),
                    self.provider,
                    binding,
                )
            })
            .transpose()?;
        let attempt = steer.as_ref().unwrap_or(&self.initial);
        if attempt
            .binding
            .as_deref()
            .is_some_and(|saved| Some(saved) != binding)
        {
            return Err("The agent did not resume the conversation used by this message.".into());
        }
        db.mark_send_writing(self.session, &attempt.message.id, &attempt.id, binding)?;
        let sending = SendingAttempt {
            message_id: attempt.message.id.clone(),
            id: attempt.id.clone(),
        };
        drop(db);
        if !self.lease.current() || self.cancel.load(Ordering::Relaxed) {
            self.settle(&sending, SendOutcome::Rejected);
            return Err("Stopped".into());
        }
        Ok(sending)
    }

    fn settle(&self, attempt: &SendingAttempt, outcome: SendOutcome) {
        let state = match outcome {
            SendOutcome::Delivered => SendState::Delivered,
            SendOutcome::Rejected => SendState::Rejected,
        };
        // An old worker may still carry reliable evidence for its own attempt.
        // The exact attempt ID fences this receipt independently of row writes.
        let advanced = locked(&self.store).and_then(|store| {
            store.settle_send_attempt(self.session, &attempt.message_id, &attempt.id, state)
        });
        if advanced == Ok(true) && state == SendState::Delivered && attempt.id == self.initial.id {
            self.delivered.store(true, Ordering::Release);
        }
    }
}
