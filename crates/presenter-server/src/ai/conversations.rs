//! The AI chat's conversations, one per browser (#1076).
//!
//! Until #1076 the server kept ONE conversation for every browser: two people
//! preparing Bible presentations at the same time (SNV, 13.12.2026) saw each
//! other's turns and the model updated the other person's presentation. Each
//! browser now sends its own conversation id (a random id the page keeps in
//! `localStorage`); a request without one is refused, there is no shared
//! fallback.
//!
//! - **Bounded:** [`MAX_CONVERSATIONS`]; a new id evicts the one used the
//!   longest ago that no turn holds. With every one in a turn (never seen in
//!   practice) the map grows past the cap rather than drop a running turn.
//! - **Turns of one conversation are serialized:** a [`Turn`] holds the
//!   conversation's turn lock from the idle check to the store, so a second
//!   turn waits and both turns' messages are kept. Only a `Turn` writes the
//!   messages (the fields are private). `GET /ai/conversation` reads the
//!   committed messages without waiting for a running turn.
//! - **Clear** empties the conversation in place and bumps its generation: a
//!   turn still running then drops its messages at the end instead of bringing
//!   them back, and the next turn still waits for it.
//! - **Idle clear per conversation (#665)** at the start of each turn.

use super::ChatMessage;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;
use tokio::sync::{Mutex, MutexGuard, RwLock};
use tracing::{info, warn};

/// How many conversations the server keeps at once (one per browser that
/// used the AI recently). SNV has a handful of operators.
pub(crate) const MAX_CONVERSATIONS: usize = 32;

/// A conversation id a browser sent: 8–64 characters of `[A-Za-z0-9_-]`
/// (the page sends a UUID v4).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ConversationId(String);

impl ConversationId {
    /// `None` for anything that is not a valid id.
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let valid_len = (8..=64).contains(&raw.len());
        let valid_chars = raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        (valid_len && valid_chars).then(|| Self(raw.to_string()))
    }

    /// The first 8 characters, for log lines.
    pub(crate) fn prefix(&self) -> &str {
        self.0.get(..8).unwrap_or(&self.0)
    }
}

/// One browser's conversation.
#[derive(Default)]
pub(crate) struct Conversation {
    /// Held by a [`Turn`]: one turn at a time per conversation.
    turn: Mutex<()>,
    committed: RwLock<Committed>,
}

#[derive(Default)]
struct Committed {
    messages: Vec<ChatMessage>,
    /// Last time a turn started or finished (#665 idle clear); `None` until
    /// the first turn and after a clear.
    last_activity: Option<SystemTime>,
    /// Bumped by every clear, so a turn that started before it drops its
    /// messages instead of storing them.
    generation: u64,
}

/// A running turn: holds the conversation's turn lock until
/// [`Turn::finish`] stores what the agent produced.
pub(crate) struct Turn<'a> {
    conversation: &'a Conversation,
    _lock: MutexGuard<'a, ()>,
    generation: u64,
}

impl Conversation {
    /// Wait for this conversation's previous turn, then start one: clear the
    /// messages when `idle(last_activity)` says it went idle (#665), stamp the
    /// activity, and return the turn with the messages the agent works on.
    pub(crate) async fn begin_turn(
        &self,
        idle: impl FnOnce(Option<SystemTime>) -> bool,
    ) -> (Turn<'_>, Vec<ChatMessage>) {
        let lock = self.turn.lock().await;
        let mut committed = self.committed.write().await;
        if idle(committed.last_activity) {
            info!(
                dropped = committed.messages.len(),
                "AI conversation idle-cleared before the new turn"
            );
            committed.messages.clear();
        }
        committed.last_activity = Some(SystemTime::now());
        let turn = Turn {
            conversation: self,
            _lock: lock,
            generation: committed.generation,
        };
        (turn, committed.messages.clone())
    }

    /// The committed messages (never waits for a running turn).
    pub(crate) async fn messages(&self) -> Vec<ChatMessage> {
        self.committed.read().await.messages.clone()
    }

    /// The Clear button: empty the conversation now; a running turn drops its
    /// messages when it ends.
    pub(crate) async fn clear(&self) {
        let mut committed = self.committed.write().await;
        committed.messages.clear();
        committed.last_activity = None;
        committed.generation += 1;
    }

    /// Test seam: replace the messages and the last activity.
    #[cfg(test)]
    pub(crate) async fn seed(&self, messages: Vec<ChatMessage>, last_activity: SystemTime) {
        let mut committed = self.committed.write().await;
        committed.messages = messages;
        committed.last_activity = Some(last_activity);
    }
}

impl Turn<'_> {
    /// Store the turn's messages and stamp the activity (a long turn followed
    /// by a pause is not idle from the moment it STARTED, #665), unless the
    /// conversation was cleared meanwhile. Releases the turn lock.
    pub(crate) async fn finish(self, messages: Vec<ChatMessage>) {
        let mut committed = self.conversation.committed.write().await;
        if committed.generation == self.generation {
            committed.messages = messages;
            committed.last_activity = Some(SystemTime::now());
        } else {
            info!("AI turn ended after a clear: its messages are dropped");
        }
    }
}

struct Slot {
    conversation: Arc<Conversation>,
    /// The map's use counter when the slot was last used (a counter, not a
    /// clock: two uses never tie).
    touched: u64,
}

#[derive(Default)]
struct Slots {
    by_id: HashMap<ConversationId, Slot>,
    uses: u64,
}

/// Every browser's conversation, keyed by [`ConversationId`].
#[derive(Default)]
pub(crate) struct AiConversations {
    slots: Mutex<Slots>,
}

impl AiConversations {
    /// The conversation of `id`, created when new (evicting the one idle the
    /// longest when the map is full).
    pub(crate) async fn get_or_create(&self, id: &ConversationId) -> Arc<Conversation> {
        let mut guard = self.slots.lock().await;
        let slots = &mut *guard;
        slots.uses += 1;
        let now = slots.uses;
        if let Some(slot) = slots.by_id.get_mut(id) {
            slot.touched = now;
            return slot.conversation.clone();
        }
        if slots.by_id.len() >= MAX_CONVERSATIONS {
            match eviction_victim(&slots.by_id) {
                Some(victim) => {
                    slots.by_id.remove(&victim);
                    info!(
                        conversation = victim.prefix(),
                        "AI conversation evicted (the longest idle of {MAX_CONVERSATIONS})"
                    );
                }
                None => warn!(
                    conversations = slots.by_id.len(),
                    "every AI conversation is in a turn: keeping them all, over the cap"
                ),
            }
        }
        let conversation = Arc::new(Conversation::default());
        slots.by_id.insert(
            id.clone(),
            Slot {
                conversation: conversation.clone(),
                touched: now,
            },
        );
        info!(conversation = id.prefix(), "AI conversation started");
        conversation
    }

    /// The conversation of `id` if the server has it (a read never creates
    /// one).
    pub(crate) async fn get(&self, id: &ConversationId) -> Option<Arc<Conversation>> {
        self.slots
            .lock()
            .await
            .by_id
            .get(id)
            .map(|slot| slot.conversation.clone())
    }

    /// The Clear button for `id` (see [`Conversation::clear`]); an unknown id
    /// has nothing to clear.
    pub(crate) async fn clear(&self, id: &ConversationId) {
        if let Some(conversation) = self.get(id).await {
            conversation.clear().await;
            info!(conversation = id.prefix(), "AI conversation cleared");
        }
    }

    #[cfg(test)]
    pub(crate) async fn len(&self) -> usize {
        self.slots.lock().await.by_id.len()
    }
}

/// The id to evict: the slot used the longest ago among those no request or
/// turn holds (only the map has them); `None` when every one is in use.
fn eviction_victim(slots: &HashMap<ConversationId, Slot>) -> Option<ConversationId> {
    slots
        .iter()
        .filter(|(_, slot)| Arc::strong_count(&slot.conversation) == 1)
        .min_by_key(|(_, slot)| slot.touched)
        .map(|(id, _)| id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: usize) -> ConversationId {
        ConversationId::parse(&format!("browser-{n:04}")).unwrap()
    }

    #[test]
    fn ids_are_8_to_64_safe_characters() {
        assert!(ConversationId::parse("0f8e9a2c-4b1d-4e7f-9a3b-1c2d3e4f5a6b").is_some());
        assert!(ConversationId::parse("abc_DEF-12").is_some());
        assert!(ConversationId::parse(&"a".repeat(64)).is_some());
        assert!(ConversationId::parse("short").is_none());
        assert!(ConversationId::parse(&"a".repeat(65)).is_none());
        assert!(ConversationId::parse("has space1").is_none());
        assert!(ConversationId::parse("../../etc/x").is_none());
        assert!(ConversationId::parse("").is_none());
    }

    #[test]
    fn the_log_prefix_is_the_first_8_characters() {
        assert_eq!(id(7).prefix(), "browser-");
    }

    #[tokio::test]
    async fn the_map_is_bounded_and_evicts_the_longest_idle() {
        let all = AiConversations::default();
        for n in 0..MAX_CONVERSATIONS {
            let _ = all.get_or_create(&id(n)).await;
        }
        // Touch #0 again: #1 is now the longest idle.
        let _ = all.get_or_create(&id(0)).await;
        let _ = all.get_or_create(&id(1000)).await;

        assert_eq!(all.len().await, MAX_CONVERSATIONS);
        assert!(all.get(&id(0)).await.is_some(), "a recently used one stays");
        assert!(all.get(&id(1)).await.is_none(), "the longest idle one goes");
        assert!(all.get(&id(1000)).await.is_some());
    }

    #[tokio::test]
    async fn a_conversation_in_a_turn_is_never_evicted() {
        let all = AiConversations::default();
        // #0 is the oldest but a turn holds it.
        let busy = all.get_or_create(&id(0)).await;
        for n in 1..MAX_CONVERSATIONS {
            let _ = all.get_or_create(&id(n)).await;
        }
        let _ = all.get_or_create(&id(1000)).await;

        assert!(all.get(&id(0)).await.is_some(), "the busy one stays");
        assert!(all.get(&id(1)).await.is_none(), "the oldest idle one goes");
        drop(busy);
    }

    #[tokio::test]
    async fn with_every_conversation_in_a_turn_none_is_evicted() {
        let all = AiConversations::default();
        let mut busy = Vec::new();
        for n in 0..MAX_CONVERSATIONS {
            busy.push(all.get_or_create(&id(n)).await);
        }
        let _ = all.get_or_create(&id(1000)).await;
        assert_eq!(all.len().await, MAX_CONVERSATIONS + 1);
        assert!(all.get(&id(0)).await.is_some());
        drop(busy);
    }

    fn user(text: &str) -> ChatMessage {
        ChatMessage {
            role: "user".to_string(),
            content: Some(text.to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            preview: None,
        }
    }

    fn texts(messages: &[ChatMessage]) -> Vec<&str> {
        messages
            .iter()
            .filter_map(|m| m.content.as_deref())
            .collect()
    }

    #[tokio::test]
    async fn clear_empties_only_that_conversation() {
        let all = AiConversations::default();
        for n in [1, 2] {
            let conversation = all.get_or_create(&id(n)).await;
            conversation.seed(vec![user("x")], SystemTime::now()).await;
        }
        all.clear(&id(1)).await;
        let one = all.get(&id(1)).await.unwrap().messages().await;
        let two = all.get(&id(2)).await.unwrap().messages().await;
        assert!(one.is_empty());
        assert_eq!(texts(&two), vec!["x"]);
    }

    #[tokio::test]
    async fn a_turn_that_ends_after_a_clear_does_not_bring_its_messages_back() {
        let conversation = Conversation::default();
        let (turn, mut messages) = conversation.begin_turn(|_| false).await;
        messages.push(user("before the clear"));
        conversation.clear().await;
        turn.finish(messages).await;
        assert!(conversation.messages().await.is_empty());

        // The next turn works normally.
        let (turn, mut messages) = conversation.begin_turn(|_| false).await;
        messages.push(user("after"));
        turn.finish(messages).await;
        assert_eq!(texts(&conversation.messages().await), vec!["after"]);
    }

    #[tokio::test]
    async fn a_second_turn_waits_for_the_first() {
        let conversation = Conversation::default();
        let (first, mut messages) = conversation.begin_turn(|_| false).await;
        let second = tokio::time::timeout(
            std::time::Duration::from_millis(50),
            conversation.begin_turn(|_| false),
        )
        .await;
        assert!(second.is_err(), "the second turn must wait");
        messages.push(user("first"));
        first.finish(messages).await;

        let (second, messages) = conversation.begin_turn(|_| false).await;
        assert_eq!(
            texts(&messages),
            vec!["first"],
            "it starts from the first turn's result"
        );
        second.finish(messages).await;
    }

    #[tokio::test]
    async fn an_idle_conversation_is_cleared_when_the_next_turn_starts() {
        let conversation = Conversation::default();
        conversation
            .seed(vec![user("old")], SystemTime::now())
            .await;
        let (turn, messages) = conversation.begin_turn(|last| last.is_some()).await;
        assert!(messages.is_empty());
        turn.finish(messages).await;
    }
}
