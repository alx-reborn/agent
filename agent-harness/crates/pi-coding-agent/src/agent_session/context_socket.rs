//! ALX: the context is two sockets.
//!
//! - A [`Prompt`] assembles the system prompt's sections; [`DefaultPrompt`] is pi-rust's. With
//!   none, requests carry no system prompt (a `before_agent_start` handler can still force one).
//! - A [`Memory`] decides what the model is given of the conversation; [`ChatHistory`] is pi-rust:
//!   the history itself. With none, a request holds only the current run.
//!
//! Both act on requests. The stored session keeps the whole conversation either way, and so do
//! compaction and branch summaries.

use pi_ai::transcript::system_message_text;
use pi_ai::{Message, SystemMessage, UserContent};

use std::sync::Arc;

use super::{AgentSession, lock};
use crate::system_prompt::{
    BuildSystemPromptOptions, SystemPromptSections, SystemPromptState, build_system_prompt_sections, sections_to_json,
};

pub trait Prompt: Send + Sync {
    /// The ordered `(name, text)` sections of the system prompt, built from `options`.
    fn sections(
        &self,
        session: &AgentSession,
        options: &BuildSystemPromptOptions,
    ) -> anyhow::Result<SystemPromptSections>;
}

/// pi-rust's system prompt.
pub struct DefaultPrompt;

impl Prompt for DefaultPrompt {
    fn sections(&self, _: &AgentSession, options: &BuildSystemPromptOptions) -> anyhow::Result<SystemPromptSections> {
        build_system_prompt_sections(options)
    }
}

pub trait Memory: Send + Sync {
    /// The messages of the next request, given the conversation so far (system messages included,
    /// which declare the prompt and the tools).
    fn recall(&self, session: &AgentSession, history: Vec<Message>) -> Vec<Message>;
}

/// pi-rust's memory: the chat history.
pub struct ChatHistory;

impl Memory for ChatHistory {
    fn recall(&self, _: &AgentSession, history: Vec<Message>) -> Vec<Message> {
        history
    }
}

impl AgentSession {
    /// Replace the system prompt assembly, or remove it with `None`. Takes effect with the next
    /// request.
    pub fn set_prompt(&self, prompt: Option<Arc<dyn Prompt>>) {
        lock(&self.pieces).prompt = prompt;
    }

    /// Replace the memory, or remove it with `None`.
    pub fn set_memory(&self, memory: Option<Arc<dyn Memory>>) {
        lock(&self.pieces).memory = memory;
    }

    pub(crate) fn prompt_sections(&self, options: &BuildSystemPromptOptions) -> anyhow::Result<SystemPromptSections> {
        let prompt = lock(&self.pieces).prompt.clone();
        match prompt {
            Some(prompt) => prompt.sections(self, options),
            None => Ok(Vec::new()),
        }
    }

    /// [`crate::system_prompt::build_system_prompt_state`] through the socket.
    pub(crate) fn prompt_state(&self, options: &BuildSystemPromptOptions) -> anyhow::Result<SystemPromptState> {
        if let Some(forced) = &options.force_system_prompt {
            return Ok(SystemPromptState { content: forced.clone(), sections: None });
        }
        Ok(SystemPromptState { content: String::new(), sections: Some(self.prompt_sections(options)?) })
    }

    /// The prompt text as the transcript's system message replays it.
    pub(crate) fn render_prompt(&self, options: &BuildSystemPromptOptions) -> anyhow::Result<String> {
        let state = self.prompt_state(options)?;
        Ok(system_message_text(&SystemMessage {
            content: UserContent::Text(state.content),
            sections: state.sections.as_ref().map(sections_to_json),
            tools_added: None,
            tools_removed: None,
            timestamp: 0,
        }))
    }

    pub(crate) fn recall(&self, history: Vec<Message>) -> Vec<Message> {
        let memory = lock(&self.pieces).memory.clone();
        match memory {
            Some(memory) => memory.recall(self, history),
            None => current_run_only(history, lock(&self.state).run_since),
        }
    }
}

/// The system messages and everything from the prompt on: the message stamped `since` that follows
/// the `older` ones.
fn current_run_only(history: Vec<Message>, since: Option<(i64, usize)>) -> Vec<Message> {
    // Messages added to the prompt follow it and can share its millisecond, as older ones can.
    let start = since.and_then(|(since, older)| {
        let mut same = history.iter().enumerate().filter(|(_, message)| timestamp(message) == Some(since));
        let first = same.next();
        let prompt = if older == 0 { first } else { same.nth(older - 1).or(first) };
        prompt.map(|(index, _)| index)
    });
    // The prompt is gone only when compaction summarized it, so nothing older is left.
    let Some(start) = start else { return history };
    let keep = |(index, message): (usize, Message)| {
        (index >= start || matches!(message, Message::System(_))).then_some(message)
    };
    history.into_iter().enumerate().filter_map(keep).collect()
}

/// The timestamp of a message a run can start with.
pub(crate) fn timestamp(message: &Message) -> Option<i64> {
    match message {
        Message::User(user) => Some(user.timestamp),
        Message::Custom(custom) => Some(custom.timestamp()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use pi_ai::UserMessage;

    use super::*;

    fn user(text: &str, timestamp: i64) -> Message {
        Message::User(UserMessage { content: UserContent::Text(text.into()), timestamp })
    }

    #[test]
    fn a_message_added_to_the_prompt_in_the_same_millisecond_does_not_drop_the_prompt() {
        let history = vec![user("old", 1), user("prompt", 2), user("added", 2)];
        assert_eq!(current_run_only(history.clone(), Some((2, 0))), history[1..]);
    }

    #[test]
    fn an_older_message_of_the_prompts_millisecond_is_not_replayed() {
        let history = vec![user("older", 2), user("reply", 3), user("prompt", 2)];
        assert_eq!(current_run_only(history.clone(), Some((2, 1))), history[2..]);
    }
}
