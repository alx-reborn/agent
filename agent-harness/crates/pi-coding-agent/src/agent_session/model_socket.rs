//! ALX: the model range and the usage meter are sockets.
//!
//! - A [`ModelRange`] says which models the session may use. A session has none by default:
//!   every model. It is enforced where the session's requests are sent, so it also holds for
//!   routed models and summaries, and where a model is chosen. A virtual selection needs both
//!   itself and what it routes to in the range.
//! - A [`UsageMeter`] tracks what the session used and says when a run limit is reached;
//!   [`SessionUsage`] is pi-rust: the cost in the session's entries against `--max-turns` and
//!   `--max-cost`. With none, nothing is limited.
//!
//! Not covered: requests extensions send through a model runtime of their own, and the totals the
//! footer, `/session` and exports show, which are read from the session's entries.

use std::sync::{Arc, Weak};

use pi_agent::StreamFn;
use pi_ai::{Model, StopReason, error_stream};

use super::{AgentSession, RunLimitKind, RunLimits, lock};
use crate::session::usage::usage_totals;

pub trait ModelRange: Send + Sync {
    fn allows(&self, model: &Model) -> bool;
}

pub trait UsageMeter: Send + Sync {
    /// The session's total cost in US dollars.
    fn cost(&self, session: &AgentSession) -> f64;

    /// The limit that is used up after `turns` responses of the current run, if one is. Asked
    /// before a run with zero `turns`.
    fn exhausted(&self, session: &AgentSession, limits: RunLimits, turns: u32) -> Option<RunLimitKind> {
        if limits.max_turns.is_some_and(|max| turns > 0 && turns >= max) {
            Some(RunLimitKind::Turns)
        } else if limits.max_cost.is_some_and(|max| self.cost(session) >= max) {
            Some(RunLimitKind::Cost)
        } else {
            None
        }
    }
}

/// pi-rust's usage: the cost recorded in the session, as the footer sums it.
pub struct SessionUsage;

impl UsageMeter for SessionUsage {
    fn cost(&self, session: &AgentSession) -> f64 {
        usage_totals(session.session_manager().entries()).cost
    }
}

pub(crate) fn outside_range(model: &Model) -> String {
    format!("Model {}/{} is outside this session's model range", model.provider, model.id)
}

/// `inner` for the models in the session's range, an error response for others.
pub(crate) fn ranged_stream_fn(session: Weak<AgentSession>, inner: StreamFn) -> StreamFn {
    Arc::new(move |model: &Model, context: &pi_ai::Context, options: pi_ai::StreamOptions| {
        match session.upgrade().and_then(|session| session.model_refusal(model)) {
            Some(refusal) => error_stream(model, StopReason::Error, refusal),
            None => inner(model, context, options),
        }
    })
}

impl AgentSession {
    /// Replace the model range of this session; `None` allows every model.
    pub fn set_model_range(&self, range: Option<Arc<dyn ModelRange>>) {
        lock(&self.pieces).model_range = range;
    }

    pub fn allows_model(&self, model: &Model) -> bool {
        let range = lock(&self.pieces).model_range.clone();
        range.is_none_or(|range| range.allows(model))
    }

    /// Replace the usage meter of this session; `None` removes it and every run limit.
    pub fn set_usage_meter(&self, meter: Option<Arc<dyn UsageMeter>>) {
        lock(&self.pieces).usage = meter;
    }

    pub(crate) fn usage_meter(&self) -> Option<Arc<dyn UsageMeter>> {
        lock(&self.pieces).usage.clone()
    }
}
