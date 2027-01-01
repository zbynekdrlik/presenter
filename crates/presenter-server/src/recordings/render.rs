//! From what arrived to the lines of a recording: only what changed, ids and
//! times replaced by names, every output by itself.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

/// Every value of a message by its path.
pub(super) type Values = BTreeMap<String, String>;

/// Names for the ids the server made up, so a recording is the same every time.
#[derive(Default)]
pub(super) struct Names {
    known: HashMap<String, String>,
    unnamed: usize,
}

impl Names {
    /// Returns what the id was called until now.
    pub(super) fn add(&mut self, id: &str, name: impl Into<String>) -> Option<String> {
        self.known.insert(id.to_string(), name.into())
    }

    fn of(&mut self, id: &str) -> String {
        if let Some(name) = self.known.get(id) {
            return format!("<{name}>");
        }
        self.unnamed += 1;
        let name = format!("id {}", self.unnamed);
        self.known.insert(id.to_string(), name.clone());
        format!("<{name}>")
    }

    /// `text` with every id in it replaced.
    pub(super) fn replace_in(&mut self, text: &str) -> String {
        const ID: usize = 36;
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = (0..rest.len().saturating_sub(ID - 1)).find(|&at| {
            rest.get(at..at + ID)
                .is_some_and(|part| uuid::Uuid::try_parse(part).is_ok())
        }) {
            out.push_str(&rest[..at]);
            out.push_str(&self.of(&rest[at..at + ID]));
            rest = &rest[at + ID..];
        }
        out.push_str(rest);
        out
    }
}

/// Values that depend on the clock of the test, not on the command.
fn is_running(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    ["remaining", "elapsed"]
        .iter()
        .any(|part| key.contains(part))
        || [
            "now",
            "changedat",
            "otherchangedat",
            "tappedafter",
            "targetlocal",
            "servertimems",
        ]
        .contains(&key.as_str())
}

/// `clip := "2h 14m"` → `clip := "<running>"`: whether a clock is there, not
/// what it shows.
pub(super) fn a_clock(text: &str) -> String {
    match text.split_once('"') {
        Some((before, clock)) if clock.contains(|c: char| c.is_ascii_digit()) => {
            format!("{before}\"<running>\"")
        }
        _ => text.to_string(),
    }
}

/// The moment of the test. A time the test chose itself is in 2099 and stays.
fn is_time(text: &str) -> bool {
    text.len() >= 20
        && !text.starts_with("2099")
        && chrono::DateTime::parse_from_rfc3339(text).is_ok()
}

/// An answer as it goes into a file: ids by their names, no clock of the test.
pub(super) fn an_answer(answer: &Value, names: &mut Names) -> Value {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    match answer {
        Value::Object(fields) => {
            let field = |(key, value): (&String, &Value)| {
                let known = match value {
                    Value::Null => None,
                    _ if is_running(key) => Some("<running>"),
                    _ if key == "defaultServiceDate" => Some("<the next Sunday>"),
                    _ => None,
                };
                let value = match known {
                    Some(known) => Value::from(known),
                    // A day of a plan or of a text stays itself also when it comes:
                    // on 1.1.2027 the reading plan said "<today>" here.
                    None if key == "date" => value.clone(),
                    None => an_answer(value, names),
                };
                (names.replace_in(key), value)
            };
            Value::Object(fields.iter().map(field).collect())
        }
        Value::Array(items) => items.iter().map(|item| an_answer(item, names)).collect(),
        Value::String(text) if is_time(text) => Value::from("<time>"),
        Value::String(text) if *text == today => Value::from("<today>"),
        Value::String(text) if text == env!("CARGO_PKG_VERSION") => Value::from("<version>"),
        Value::String(text) => Value::from(names.replace_in(text)),
        other => other.clone(),
    }
}

pub(super) fn values_of(message: &Value, names: &mut Names) -> Values {
    let mut out = Values::new();
    walk("", message, names, &mut out);
    out
}

fn walk(path: &str, value: &Value, names: &mut Names, out: &mut Values) {
    let below = |key: &str| {
        if path.is_empty() {
            key.to_string()
        } else {
            format!("{path}.{key}")
        }
    };
    let key = path.rsplit('.').next().unwrap_or(path);
    match value {
        Value::Null => {}
        Value::Object(fields) => {
            for (key, value) in fields {
                walk(&below(key), value, names, out);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                match (item["name"].as_str(), item.get("value")) {
                    (Some(name), Some(value)) => walk(name, value, names, out),
                    _ => walk(&format!("{path}[{index}]"), item, names, out),
                }
            }
        }
        _ if is_running(key) => {
            out.insert(path.to_string(), "<running>".to_string());
        }
        Value::String(text) if is_time(text) => {
            out.insert(path.to_string(), "<time>".to_string());
        }
        Value::String(text) => {
            let text = names.replace_in(text);
            out.insert(path.to_string(), format!("{text:?}"));
        }
        other => {
            out.insert(path.to_string(), other.to_string());
        }
    }
}

/// What one command did, collected while it arrives.
#[derive(Default)]
pub(super) struct Step {
    /// Screen → path → the values it went through.
    changes: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    /// Who was told → what, in its order. Two of them have no common order.
    events: BTreeMap<&'static str, Vec<String>>,
    wall: BTreeMap<String, Vec<String>>,
}

const GONE: &str = "(empty)";

impl Step {
    /// `screen` showed `before` and now shows `after`.
    pub(super) fn screen_changed(&mut self, screen: &str, before: &Values, after: &Values) {
        let paths = before.keys().chain(after.keys());
        for path in paths {
            let new = after.get(path).map_or(GONE, String::as_str);
            if before.get(path).map_or(GONE, String::as_str) == new {
                continue;
            }
            let went = self
                .changes
                .entry(screen.to_string())
                .or_default()
                .entry(path.clone())
                .or_default();
            if went.last().map(String::as_str) != Some(new) {
                went.push(new.to_string());
            }
        }
    }

    /// `screen` showed `before` at the start of the command and shows `after`
    /// now. What it went through is not written.
    pub(super) fn screen_ends(&mut self, screen: &str, before: &Values, after: &Values) {
        self.changes.remove(screen);
        self.screen_changed(screen, before, after);
    }

    pub(super) fn event(&mut self, told: &'static str, what: &str) {
        let events = self.events.entry(told).or_default();
        if events.last().map(String::as_str) != Some(what) {
            events.push(what.to_string());
        }
    }

    pub(super) fn wall(&mut self, lane: String, what: String) {
        self.wall.entry(lane).or_default().push(what);
    }

    pub(super) fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (screen, paths) in &self.changes {
            out.push(screen.clone());
            for (path, went) in paths {
                out.push(format!("    {path} = {}", went.join(", then ")));
            }
        }
        for (told, events) in &self.events {
            out.extend(events.iter().map(|event| format!("{told}: {event}")));
        }
        for (lane, writes) in &self.wall {
            out.push(format!("wall {lane}"));
            for line in fold_fades(writes) {
                out.push(format!("    {line}"));
            }
        }
        out
    }
}

/// A fade is as many writes as the clock allowed, and two clips fade at the
/// same time; the recording keeps the end of each.
fn fold_fades(writes: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut ends: BTreeMap<&str, &String> = BTreeMap::new();
    for line in writes {
        if let Some((clip, _)) = line
            .strip_prefix("opacity of ")
            .and_then(|rest| rest.split_once(": "))
        {
            ends.insert(clip, line);
            continue;
        }
        out.extend(std::mem::take(&mut ends).into_values().cloned());
        out.push(line.clone());
    }
    out.extend(ends.into_values().cloned());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn of_a_screen_that_may_skip_values_only_the_end_is_a_line() {
        let values = |text: &str| Values::from([("text".to_string(), text.to_string())]);
        let (one, two) = (values("one"), values("two"));
        let mut step = Step::default();
        step.screen_ends("buttons", &one, &two);
        assert_eq!(step.lines(), ["buttons", "    text = two"]);
        step.screen_ends("buttons", &one, &one);
        assert!(step.lines().is_empty());
    }

    #[test]
    fn only_a_changed_value_is_a_line_and_a_flash_stays_visible() {
        let mut names = Names::default();
        let mut of = |text: &str| values_of(&json!({ "text": text, "same": 1 }), &mut names);
        let (one, two, three) = (of("one"), of("two"), of("three"));
        let mut step = Step::default();
        step.screen_changed("tv", &one, &two);
        step.screen_changed("tv", &two, &three);
        step.screen_changed("tv", &three, &three);
        assert_eq!(step.lines(), ["tv", "    text = \"two\", then \"three\""]);
    }

    #[test]
    fn ids_times_and_running_clocks_are_replaced() {
        let id = uuid::Uuid::new_v4().to_string();
        let mut names = Names::default();
        names.add(&id, "song Alpha");
        let message = json!({
            "song": id,
            "at": "2026-12-26T20:00:00Z",
            "target": "2099-12-31T10:00:00Z",
            "secondsRemaining": 12,
            "link": format!("/songs/{id}/show"),
            "nothing": null,
        });
        let expected = [
            ("at", "<time>"),
            ("link", "\"/songs/<song Alpha>/show\""),
            ("secondsRemaining", "<running>"),
            ("song", "\"<song Alpha>\""),
            ("target", "\"2099-12-31T10:00:00Z\""),
        ];
        let expected: Values = expected
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        assert_eq!(values_of(&message, &mut names), expected);
    }

    #[test]
    fn a_day_of_a_plan_stays_itself_when_it_comes() {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let answer = json!({ "days": [{ "date": today }], "serviceDate": today });
        assert_eq!(
            an_answer(&answer, &mut Names::default()),
            json!({ "days": [{ "date": today }], "serviceDate": "<today>" })
        );
    }

    #[test]
    fn a_clock_is_told_from_an_empty_clip() {
        assert_eq!(a_clock("clip := \"2h 14m\""), "clip := \"<running>\"");
        assert_eq!(a_clock("clip := \"\""), "clip := \"\"");
    }

    #[test]
    fn two_clips_that_fade_together_keep_their_ends_in_one_order() {
        let writes = [
            "opacity of b: 0.9",
            "opacity of a: 0.4",
            "opacity of b: 0.0",
            "opacity of a: 0.0",
            "start a",
            "opacity of a: 1.0",
        ];
        let writes: Vec<String> = writes.iter().map(ToString::to_string).collect();
        assert_eq!(
            fold_fades(&writes),
            [
                "opacity of a: 0.0",
                "opacity of b: 0.0",
                "start a",
                "opacity of a: 1.0"
            ]
        );
    }
}
