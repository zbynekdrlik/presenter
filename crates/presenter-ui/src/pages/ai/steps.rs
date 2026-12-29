//! The answer of the assistant as it comes: pieces of a stream, cut into steps.

use presenter_api::assistant::Step;

/// Cuts what comes from the server into its [`Step`]s.
#[derive(Default)]
pub struct Steps {
    /// Bytes, not text: a piece may end in the middle of a letter.
    waiting: Vec<u8>,
}

impl Steps {
    pub fn take(&mut self, piece: &[u8]) -> Vec<Step> {
        const END: &[u8] = b"\n\n";
        self.waiting.extend_from_slice(piece);
        let mut steps = Vec::new();
        while let Some(end) = self.waiting.windows(END.len()).position(|two| two == END) {
            let event: Vec<u8> = self.waiting.drain(..end + END.len()).collect();
            steps.extend(step_of(&String::from_utf8_lossy(&event)));
        }
        steps
    }
}

/// The names of the events say the same as the steps and are not read; an event
/// without data (a keep-alive) is no step.
fn step_of(event: &str) -> Option<Step> {
    let data = event.lines().filter_map(|line| line.strip_prefix("data: "));
    serde_json::from_str(&data.collect::<String>()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_cut_in_the_middle_of_a_letter_is_read_whole() {
        let sent = "event: progress\ndata: {\"type\":\"toolStart\",\"tool\":\"find_song\"}\n\n\
                    :\n\nevent: done\ndata: {\"type\":\"response\",\"response\":\"Žalm je hotový.\",\"actions\":[]}\n\n";
        let (before, after) = sent.as_bytes().split_at(sent.find('Ž').unwrap() + 1);
        let mut steps = Steps::default();
        let tool = "find_song".to_string();
        assert_eq!(steps.take(before), [Step::ToolStart { tool }]);
        let response = "Žalm je hotový.".to_string();
        let actions = Vec::new();
        assert_eq!(steps.take(after), [Step::Response { response, actions }]);
        assert!(steps.waiting.is_empty());
    }
}
