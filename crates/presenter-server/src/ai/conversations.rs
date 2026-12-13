//! The AI chat's conversations, one per browser (#1076).
//!
//! Until #1076 the server kept ONE conversation for every browser: two people
//! preparing Bible presentations at the same time (SNV, 13.12.2026) saw each
//! other's turns and the model updated the other person's presentation. Each
//! browser now sends its own conversation id (a random id the page keeps in
//! `localStorage`); a request without one is refused, there is no shared
//! fallback.
//!
//! - **Bounded:** at most [`MAX_CONVERSATIONS`]; a new id evicts the one idle
//!   the longest, never one whose turn is running.
//! - **Turns of one conversation are serialized:** [`Conversation::turn`] is
//!   held for the whole turn (idle check → agent → store), so a second turn
//!   waits and both turns' messages are kept. `GET /ai/conversation` reads the
//!   committed [`Conversation::messages`] without waiting for a running turn.
//! - **Idle clear per conversation (#665):** [`Conversation::last_activity`].

use super::ChatMessage;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;
use tokio::sync::{Mutex, RwLock};
use tracing::info;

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
    /// Held for a whole turn: one turn at a time per conversation.
    pub(crate) turn: Mutex<()>,
    /// The committed messages (written only by the holder of `turn`).
    pub(crate) messages: RwLock<Vec<ChatMessage>>,
    /// Last time a turn started or finished (#665 idle clear); `None` until
    /// the first turn.
    pub(crate) last_activity: RwLock<Option<SystemTime>>,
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
            if let Some(victim) = eviction_victim(&slots.by_id) {
                slots.by_id.remove(&victim);
                info!(
                    conversation = victim.prefix(),
                    "AI conversation evicted (the longest idle of {MAX_CONVERSATIONS})"
                );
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

    /// Forget the conversation of `id` (the Clear button). A turn still
    /// running finishes into the forgotten conversation; the next message
    /// starts a fresh one.
    pub(crate) async fn remove(&self, id: &ConversationId) {
        if self.slots.lock().await.by_id.remove(id).is_some() {
            info!(conversation = id.prefix(), "AI conversation cleared");
        }
    }

    #[cfg(test)]
    pub(crate) async fn len(&self) -> usize {
        self.slots.lock().await.by_id.len()
    }
}

/// The id to evict: the slot touched the longest ago among those no turn is
/// using (only the map holds them); with every slot in use, the oldest one.
fn eviction_victim(slots: &HashMap<ConversationId, Slot>) -> Option<ConversationId> {
    let idle = slots
        .iter()
        .filter(|(_, slot)| Arc::strong_count(&slot.conversation) == 1)
        .min_by_key(|(_, slot)| slot.touched);
    idle.or_else(|| slots.iter().min_by_key(|(_, slot)| slot.touched))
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
    async fn remove_forgets_only_that_conversation() {
        let all = AiConversations::default();
        let _ = all.get_or_create(&id(1)).await;
        let _ = all.get_or_create(&id(2)).await;
        all.remove(&id(1)).await;
        assert!(all.get(&id(1)).await.is_none());
        assert!(all.get(&id(2)).await.is_some());
    }
}
