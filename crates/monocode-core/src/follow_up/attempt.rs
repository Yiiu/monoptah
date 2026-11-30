//! A Native local send's recovery snapshot and transport evidence.
use super::Message;
use crate::agent::{AccessMode, Settings};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendState {
    /// The transport has no permission to write until this attempt advances.
    Prepared,
    /// The write boundary was crossed. Recovery must not automatically replay.
    Writing,
    Delivered,
    Rejected,
    Discarded,
}

impl SendState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::Writing => "writing",
            Self::Delivered => "delivered",
            Self::Rejected => "rejected",
            Self::Discarded => "discarded",
        }
    }

    pub(super) fn recovery_error(self) -> Option<&'static str> {
        match self {
            Self::Prepared | Self::Rejected => Some(super::NOT_DELIVERED),
            Self::Writing => Some(super::DELIVERY_UNCONFIRMED),
            Self::Delivered | Self::Discarded => None,
        }
    }

    pub(crate) fn parse(state: &str) -> Result<Self, String> {
        match state {
            "prepared" => Ok(Self::Prepared),
            "writing" => Ok(Self::Writing),
            "delivered" => Ok(Self::Delivered),
            "rejected" => Ok(Self::Rejected),
            "discarded" => Ok(Self::Discarded),
            _ => Err("Unknown local send state".into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SendSettings {
    pub model: Option<String>,
    pub access: AccessMode,
    pub account_id: String,
    pub effort: Option<String>,
    pub fast: bool,
    pub thinking: Option<bool>,
    pub service_tier: Option<String>,
    pub model_settings: HashMap<String, String>,
    pub plan: bool,
    pub operator: bool,
    pub orchestrator: bool,
    pub new_worktree: bool,
    pub worktree_base: Option<String>,
}

impl Default for SendSettings {
    fn default() -> Self {
        Self::capture(None, &Settings::default())
    }
}

impl SendSettings {
    pub fn capture(model: Option<&str>, settings: &Settings) -> Self {
        Self {
            model: model.map(str::to_owned).or_else(|| settings.model.clone()),
            access: settings.access,
            account_id: settings.account.id.clone(),
            effort: settings.effort.clone(),
            fast: settings.fast,
            thinking: settings.thinking,
            service_tier: settings.service_tier.clone(),
            model_settings: settings.model_settings.clone(),
            plan: settings.plan,
            operator: settings.operator,
            orchestrator: settings.orchestrator,
            new_worktree: settings.new_worktree,
            worktree_base: settings.worktree_base.clone(),
        }
    }

    pub fn apply(&self, settings: &mut Settings) {
        settings.model.clone_from(&self.model);
        settings.access = self.access;
        if settings.account.id != self.account_id {
            settings.account.id.clone_from(&self.account_id);
            settings.account.root = None;
        }
        settings.effort.clone_from(&self.effort);
        settings.fast = self.fast;
        settings.thinking = self.thinking;
        settings.service_tier.clone_from(&self.service_tier);
        settings.model_settings.clone_from(&self.model_settings);
        settings.plan = self.plan;
        settings.operator = self.operator;
        settings.orchestrator = self.orchestrator;
        settings.new_worktree = self.new_worktree;
        settings.worktree_base.clone_from(&self.worktree_base);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendAttempt {
    pub id: String,
    pub message: Message,
    pub settings: SendSettings,
    pub provider: String,
    pub binding: Option<String>,
    pub state: SendState,
}
