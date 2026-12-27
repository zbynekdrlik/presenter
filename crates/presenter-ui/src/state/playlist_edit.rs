//! The changes of a playlist's entries, as [`super::catalog::Catalog::change_entries`]
//! makes them: on the entries as they are on the server, which may not be the
//! ones the operator saw. So a place is named by the entry that is there, not
//! by a number.

use presenter_api::library::playlists::Entry;
use presenter_core::PlaylistEntryId;

/// `dragged` was dropped on `target` and takes its place.
pub fn move_to(entries: &mut Vec<Entry>, dragged: PlaylistEntryId, target: PlaylistEntryId) {
    if let (Some(from), Some(to)) = (place_of(entries, dragged), place_of(entries, target)) {
        let moved = entries.remove(from);
        entries.insert(to, moved);
    }
}

/// `None`, or an entry that is gone = at the end.
pub fn insert_before(entries: &mut Vec<Entry>, next: Option<PlaylistEntryId>, entry: Entry) {
    let place = next.and_then(|next| place_of(entries, next));
    entries.insert(place.unwrap_or(entries.len()), entry);
}

pub fn remove(entries: &mut Vec<Entry>, gone: PlaylistEntryId) {
    entries.retain(|entry| entry.id() != Some(gone));
}

pub fn rename_separator(entries: &mut [Entry], separator: PlaylistEntryId, new_name: &str) {
    for entry in entries {
        match entry {
            Entry::Separator { entry_id, name } if *entry_id == Some(separator) => {
                *name = new_name.to_string();
            }
            _ => {}
        }
    }
}

fn place_of(entries: &[Entry], id: PlaylistEntryId) -> Option<usize> {
    entries.iter().position(|entry| entry.id() == Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::PresentationId;

    fn separator(name: &str) -> (PlaylistEntryId, Entry) {
        let id = PlaylistEntryId::new();
        let entry = Entry::Separator {
            entry_id: Some(id),
            name: name.to_string(),
        };
        (id, entry)
    }

    /// Three separators `a`, `b`, `c` and their ids.
    fn abc() -> ([PlaylistEntryId; 3], Vec<Entry>) {
        let [(a, first), (b, second), (c, third)] = ["a", "b", "c"].map(separator);
        ([a, b, c], vec![first, second, third])
    }

    fn names(entries: &[Entry]) -> String {
        let name = |entry: &Entry| match entry {
            Entry::Separator { name, .. } => name.clone(),
            Entry::Presentation { .. } => "song".to_string(),
        };
        entries.iter().map(name).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_dropped_entry_takes_the_place_of_the_one_under_it() {
        let ([a, b, c], mut entries) = abc();
        move_to(&mut entries, a, c);
        assert_eq!(names(&entries), "b c a");
        move_to(&mut entries, a, b);
        assert_eq!(names(&entries), "a b c");
    }

    #[test]
    fn a_drop_on_an_entry_that_is_gone_moves_nothing() {
        let ([a, ..], mut entries) = abc();
        move_to(&mut entries, a, PlaylistEntryId::new());
        assert_eq!(names(&entries), "a b c");
    }

    #[test]
    fn a_song_goes_before_the_entry_it_was_dropped_at_or_to_the_end() {
        let song = || Entry::song(PresentationId::new());
        let ([_, b, _], mut entries) = abc();
        insert_before(&mut entries, Some(b), song());
        assert_eq!(names(&entries), "a song b c");
        insert_before(&mut entries, None, song());
        assert_eq!(names(&entries), "a song b c song");

        let (_, mut entries) = abc();
        insert_before(&mut entries, Some(PlaylistEntryId::new()), song());
        assert_eq!(names(&entries), "a b c song");
    }

    #[test]
    fn only_the_entry_that_was_meant_is_removed_or_renamed() {
        let ([a, b, _], mut entries) = abc();
        rename_separator(&mut entries, b, "Kázeň");
        assert_eq!(names(&entries), "a Kázeň c");
        remove(&mut entries, a);
        assert_eq!(names(&entries), "Kázeň c");
    }
}
