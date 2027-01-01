//! The calls against a server that answers like the provider.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use presenter_kit::capture::Capture;
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::{
    Ai, AiError, Answer, CallRecord, Cited, Completion, Limits, Paid, Provider, Question,
    SpendBook, WebSearch,
};

const LIMITS: Limits = Limits {
    max_tokens: 4321,
    timeout: Duration::from_secs(5),
};

const NO_BUDGET: &str = "Workspace daily budget of $1.00 exceeded";

#[derive(Default)]
struct Book {
    paid: Mutex<Vec<Paid>>,
    full: bool,
}

#[async_trait]
impl SpendBook for Book {
    async fn keep(&self, paid: Paid) -> anyhow::Result<()> {
        anyhow::ensure!(!self.full, "no space");
        self.paid.lock().unwrap().push(paid);
        Ok(())
    }
}

struct Served {
    server: MockServer,
    book: Arc<Book>,
    ai: Ai,
}

impl Served {
    async fn new() -> Self {
        Self::keeping(Book::default()).await
    }

    async fn keeping(book: Book) -> Self {
        let server = MockServer::start().await;
        let book = Arc::new(book);
        let address = format!("http://openrouter.ai:{}", server.address().port());
        let provider = Provider::new(address, Some("sk-or-test".into()), "test/model".into());
        let ai = Ai::new(provider, Arc::new(CallRecord::kept_in(book.clone())));
        Self { server, book, ai }
    }

    async fn answers(&self, verb: &str, at: &str, status: u16, body: Value) {
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .up_to_n_times(1)
            .mount(&self.server)
            .await;
    }

    async fn replies(&self, status: u16, body: Value) {
        self.answers("POST", "/chat/completions", status, body)
            .await;
    }

    async fn serves(&self, model: &str) {
        let models = json!({ "data": [{ "id": "other/model" }, { "id": model, "name": "M" }] });
        self.answers("GET", "/models", 200, models).await;
    }

    async fn chat(&self) -> Result<crate::Reply, AiError> {
        self.ai.complete(Completion::of(&said(), LIMITS)).await
    }

    async fn asked(&self, web: Option<WebSearch>) -> Result<Answer, AiError> {
        self.asked_and_read(web, Ok::<_, String>).await
    }

    async fn asked_and_read<T, E: std::fmt::Display>(
        &self,
        web: Option<WebSearch>,
        read: impl FnOnce(Answer) -> Result<T, E>,
    ) -> Result<T, AiError> {
        let messages = said();
        let question = Question {
            messages: &messages,
            shape: shape(),
            web,
            limits: LIMITS,
        };
        self.ai.ask(question, read).await
    }

    async fn requests(&self) -> Vec<Request> {
        self.server.received_requests().await.unwrap()
    }

    async fn sent(&self) -> Value {
        let requests = self.requests().await;
        serde_json::from_slice(&requests.last().unwrap().body).unwrap()
    }

    fn paid(&self) -> Vec<Paid> {
        self.book.paid.lock().unwrap().clone()
    }

    /// The status with our model served: only the last call can spoil it.
    async fn error(&self) -> Option<String> {
        self.serves("test/model").await;
        let status = self.ai.status().await;
        assert_eq!(status.connected, status.error.is_none());
        assert!(status.model_valid);
        status.error
    }
}

fn said() -> [Value; 1] {
    [json!({ "role": "user", "content": "hi" })]
}

fn shape() -> Value {
    json!({ "type": "json_schema", "json_schema": { "name": "bible_person", "schema": {} } })
}

fn reply(text: &str) -> Value {
    json!({
        "choices": [{
            "message": { "role": "assistant", "content": text },
            "finish_reason": "stop"
        }]
    })
}

fn refusal(message: &str) -> Value {
    json!({ "error": { "message": message } })
}

fn header(request: &Request, name: &str) -> String {
    let value = request.headers.get(name).unwrap();
    value.to_str().unwrap().to_string()
}

#[tokio::test]
async fn a_chat_turn_sends_only_what_it_was_given() {
    let served = Served::new().await;
    served.replies(200, reply("hi")).await;
    let answered = served.chat().await.unwrap();
    assert_eq!(answered.choices[0].message.content.as_deref(), Some("hi"));
    assert_eq!(answered.choices[0].finish_reason.as_deref(), Some("stop"));
    assert_eq!(
        served.sent().await,
        json!({
            "model": "test/model",
            "messages": said(),
            "max_tokens": 4321,
            "user": "chat",
            "session_id": "chat",
        })
    );
    let request = &served.requests().await[0];
    assert_eq!(header(request, "authorization"), "Bearer sk-or-test");
    assert_eq!(header(request, "x-title"), "Presenter");
    assert!(request.headers.contains_key("http-referer"));
}

#[tokio::test]
async fn tools_and_the_shape_go_out_as_they_are() {
    let served = Served::new().await;
    served.replies(200, reply("{}")).await;
    let tools = [json!({ "type": "function", "function": { "name": "find" } })];
    let kwargs = json!({ "enable_thinking": false });
    let messages = said();
    let completion = Completion {
        tools: Some(&tools),
        response_format: Some(shape()),
        chat_template_kwargs: Some(kwargs.clone()),
        ..Completion::of(&messages, LIMITS)
    };
    served.ai.complete(completion).await.unwrap();
    assert_eq!(
        served.sent().await,
        json!({
            "model": "test/model",
            "messages": said(),
            "tools": tools,
            "tool_choice": "auto",
            "max_tokens": 4321,
            "response_format": shape(),
            "chat_template_kwargs": kwargs,
            "user": "bible_person",
            "session_id": "bible_person",
        })
    );
}

/// What leaves for a provider at `address`, without asking it.
fn leaves(address: &str, model: &str, can_wait: bool) -> Value {
    let provider = Provider::new(address.into(), Some("sk-or-test".into()), model.into());
    let messages = said();
    let completion = Completion {
        can_wait,
        ..Completion::of(&messages, LIMITS)
    };
    serde_json::to_value(Ai::new(provider, Arc::default()).request(&completion)).unwrap()
}

// #1213: the cheap line of the same model costs half. Somebody waits for a chat.
#[test]
fn what_can_wait_asks_for_the_cheapest_line_of_the_owners_model() {
    let openrouter = Provider::DEFAULT_ADDRESS;
    for (address, model, can_wait, asked) in [
        (openrouter, "google/gemini", true, "google/gemini:floor"),
        (openrouter, "google/gemini", false, "google/gemini"),
        // The owner chose a line himself.
        (openrouter, "google/gemini:free", true, "google/gemini:free"),
        ("http://127.0.0.1:8080/v1", "gemma", true, "gemma"),
        ("https://notopenrouter.ai/v1", "gemma", true, "gemma"),
    ] {
        assert_eq!(leaves(address, model, can_wait)["model"], asked, "{model}");
    }
}

// Mistral refuses a request with a field it does not know.
#[test]
fn only_openrouter_hears_what_a_call_is_for() {
    let user = |address| leaves(address, "m", true).get("user").cloned();
    assert_eq!(user(Provider::DEFAULT_ADDRESS), Some(json!("chat")));
    assert_eq!(user("https://api.mistral.ai/v1"), None);
}

#[test]
fn the_turns_of_a_chat_stay_where_their_beginning_is_remembered() {
    let openrouter = Provider::DEFAULT_ADDRESS;
    assert_eq!(leaves(openrouter, "m", false)["session_id"], "chat");
    for (address, can_wait) in [(openrouter, true), ("http://127.0.0.1:8080/v1", false)] {
        assert_eq!(leaves(address, "m", can_wait).get("session_id"), None);
    }
}

// #1213: the check of each deploy was a chat of 4 800 tokens.
#[tokio::test]
async fn the_check_asks_a_few_tokens_and_tells_the_status() {
    let served = Served::new().await;
    served.serves("test/model").await;
    served.replies(200, reply("OK")).await;
    let status = served.ai.check().await;
    assert!(status.connected, "{status:?}");
    let requests = served.requests().await;
    let asked: Value = serde_json::from_slice(&requests[0].body).unwrap();
    let question = [json!({ "role": "user", "content": "OK?" })];
    assert_eq!(
        asked,
        json!({
            "model": "test/model:floor",
            "messages": question,
            "max_tokens": 16,
            "user": "deploy_check",
        })
    );
    assert_eq!(served.paid()[0].purpose, "deploy_check");

    served.serves("test/model").await;
    served.replies(402, refusal("Insufficient credits")).await;
    let status = served.ai.check().await;
    assert!(status.last_call_failed && status.model_valid);
    assert!(status.error.unwrap().contains("Insufficient credits"));
}

#[tokio::test]
async fn a_call_of_a_tool_is_read() {
    let served = Served::new().await;
    let body = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "reasoning_content": "hm",
                "tool_calls": [{
                    "id": "c1",
                    "type": "function",
                    "function": { "name": "find", "arguments": "{\"q\":1}" }
                }]
            },
            "finish_reason": "tool_calls"
        }]
    });
    served.replies(200, body).await;
    let mut answered = served.chat().await.unwrap();
    let message = answered.choices.remove(0).message;
    assert_eq!(message.reasoning_content.as_deref(), Some("hm"));
    let calls = message.tool_calls.unwrap();
    assert_eq!((calls[0].id.as_str(), calls.len()), ("c1", 1));
    assert_eq!(calls[0].function.name, "find");
    assert_eq!(calls[0].function.arguments, "{\"q\":1}");
}

#[tokio::test]
async fn a_count_the_provider_does_not_say_is_not_a_zero() {
    let served = Served::new().await;
    served.replies(200, reply("a")).await;
    assert!(served.chat().await.unwrap().usage.is_none());
    let mut part = reply("b");
    part["usage"] = json!({ "prompt_tokens": 10 });
    served.replies(200, part).await;
    let usage = served.chat().await.unwrap().usage.unwrap();
    assert_eq!(usage.prompt_tokens, Some(10));
    assert_eq!((usage.completion_tokens, usage.total_tokens), (None, None));
}

// #1136: "what did the credit go on" is answered from this one line.
#[tokio::test]
async fn every_answered_call_is_kept_and_logged_with_its_purpose_and_price() {
    let capture = Capture::install();
    let served = Served::new().await;
    let mut body = reply("ok");
    body["usage"] = json!({
        "prompt_tokens": 11, "completion_tokens": 7, "cost": 0.0342,
        "prompt_tokens_details": { "cached_tokens": 5 }
    });
    body["service_tier"] = json!("flex");
    for _ in 0..3 {
        served.replies(200, body.clone()).await;
    }
    served.chat().await.unwrap();
    served.asked(None).await.unwrap();
    let check = served.ai.clone().only_for("deploy_check");
    let messages = said();
    check
        .complete(Completion::of(&messages, LIMITS))
        .await
        .unwrap();

    let purposes = ["chat", "bible_person", "deploy_check"];
    let paid = purposes.map(|purpose| Paid {
        purpose: purpose.to_string(),
        model: "test/model".to_string(),
        prompt_tokens: Some(11),
        completion_tokens: Some(7),
        cost_usd: Some(0.0342),
    });
    assert_eq!(served.paid(), paid);
    let lines = capture.events("presenter::ai::spend");
    let logged: Vec<_> = lines.iter().filter_map(|l| l.field("purpose")).collect();
    assert_eq!(logged, purposes);
    assert_eq!(lines[0].field("cost_usd"), Some("0.0342"));
    assert_eq!(lines[0].field("cached_tokens"), Some("5"));
    assert_eq!(lines[0].field("tier"), Some("\"flex\""));
    assert!(lines[0].field("ms").is_some());
}

#[tokio::test]
async fn an_answer_is_given_though_its_price_was_not_written_down() {
    let capture = Capture::install();
    let served = Served::keeping(Book {
        full: true,
        ..Book::default()
    })
    .await;
    served.replies(200, reply("ok")).await;
    assert!(served.chat().await.is_ok());
    assert_eq!(capture.events_with_message("AI call not stored").len(), 1);
}

#[tokio::test]
async fn a_refusal_says_why_and_is_in_the_log() {
    for (status, message, why) in [
        (400, "prompt is too long: 512000 tokens > 200000", "long"),
        (400, "Maximum context length exceeded", "long"),
        (402, "Insufficient credits", "money"),
        (403, NO_BUDGET, "money"),
        (403, "Key limit exceeded", "money"),
        (403, "Model not allowed", "failed"),
        (401, "invalid api key", "failed"),
        (500, "budget service down", "failed"),
    ] {
        let capture = Capture::install();
        let served = Served::new().await;
        served.replies(status, refusal(message)).await;
        let err = served.chat().await.unwrap_err();
        let told = match &err {
            AiError::TooLong => "long",
            AiError::OutOfCredit(_) => "money",
            AiError::Failed(_) | AiError::Unusable(_) => "failed",
        };
        assert_eq!(told, why, "{status} {message}");
        assert_eq!(err.to_string().contains(message), why != "long", "{err}");
        let lines = capture.events("presenter::ai");
        assert_eq!(lines.len(), 1);
        let line = lines[0].field("message").unwrap();
        assert!(line.contains(message), "{line}");
        assert_eq!(lines[0].field("purpose"), Some("\"chat\""));
        assert!(served.paid().is_empty());
    }
}

#[tokio::test]
async fn a_server_that_is_not_there_is_logged_and_told_with_its_cause() {
    let capture = Capture::install();
    let provider = Provider::new("http://127.0.0.1:1".into(), None, "m".into());
    let ai = Ai::new(provider, Arc::default());
    let err = ai.complete(Completion::of(&said(), LIMITS)).await;
    let AiError::Failed(err) = err.unwrap_err() else {
        panic!("not a refusal");
    };
    assert_eq!(err.to_string(), "AI neodpovedá");
    assert!(format!("{err:#}").contains("127.0.0.1:1"), "{err:#}");
    let lines = capture.events("presenter::ai");
    let line = lines[0].field("message").unwrap();
    assert!(line.contains("127.0.0.1:1"), "{line}");
}

#[tokio::test]
async fn a_provider_that_repeats_our_key_does_not_give_it_away() {
    let capture = Capture::install();
    let served = Served::new().await;
    let words = format!("invalid key sk-or-v1-FAKEnotARealKey {}", "x".repeat(3000));
    served.replies(401, refusal(&words)).await;
    let err = served.chat().await.unwrap_err().to_string();
    let lines = capture.events("presenter::ai");
    let line = lines[0].field("message").unwrap().to_string();
    let status = served.error().await.unwrap();
    for told in [err, line, status] {
        assert!(told.contains("invalid key <redacted>"), "{told}");
        assert!(told.len() < 2200, "{}", told.len());
    }
}

#[tokio::test]
async fn nothing_leaves_for_a_remote_provider_without_a_key() {
    let ai = Ai::new(Provider::default(), Arc::default());
    let err = ai.complete(Completion::of(&said(), LIMITS)).await;
    let err = err.unwrap_err().to_string();
    assert!(err.contains("chýba API kľúč"), "{err}");
    let status = ai.status().await;
    assert_eq!(status.error, Some(err));
    assert_eq!(ai.key_month_usd().await, None);
}

// #764: with an empty account the provider still lists its models.
#[tokio::test]
async fn a_chat_that_failed_is_told_until_one_is_answered() {
    let served = Served::new().await;
    assert_eq!(served.error().await, None);
    for (status, message) in [(403, NO_BUDGET), (500, "overloaded")] {
        served.replies(status, refusal(message)).await;
        served.chat().await.unwrap_err();
        let told = served.error().await.unwrap();
        assert!(told.starts_with("posledné AI volanie zlyhalo: AI odpovedala chybou"));
        assert!(told.contains(message), "{told}");
        served.replies(200, reply("ok")).await;
        served.chat().await.unwrap();
        assert_eq!(served.error().await, None);
    }
}

#[tokio::test]
async fn a_failed_question_is_told_only_when_the_account_is_empty() {
    let served = Served::new().await;
    served.replies(500, refusal("overloaded")).await;
    served.asked(None).await.unwrap_err();
    assert_eq!(served.error().await, None);
    served.replies(402, refusal("Insufficient credits")).await;
    served.asked(None).await.unwrap_err();
    assert!(served.error().await.unwrap().contains("Insufficient"));
    served.replies(200, reply("{}")).await;
    served.asked(None).await.unwrap();
    assert_eq!(served.error().await, None);
}

#[tokio::test]
async fn an_answer_nobody_can_read_is_paid_logged_and_forgets_nothing() {
    let capture = Capture::install();
    let served = Served::new().await;
    served.replies(402, refusal("Insufficient credits")).await;
    served.asked(None).await.unwrap_err();
    let number = |answer: Answer| answer.text.parse::<u32>();
    served.replies(200, reply("seven")).await;
    let err = served.asked_and_read(None, number).await.unwrap_err();
    assert!(matches!(&err, AiError::Unusable(why) if why.contains("invalid digit")));
    assert_eq!(served.paid().len(), 1);
    let lines = capture.events("presenter::ai");
    assert_eq!(lines[1].field("message"), Some(err.to_string().as_str()));
    assert_eq!(lines[1].field("purpose"), Some("\"bible_person\""));
    assert!(served.error().await.is_some());
    served.replies(200, reply("7")).await;
    assert_eq!(served.asked_and_read(None, number).await.unwrap(), 7);
    assert_eq!(served.error().await, None);
}

#[tokio::test]
async fn a_question_may_search_the_web_and_brings_what_it_cites() {
    let served = Served::new().await;
    let cited = json!({ "url": " https://a.org/x ", "title": " A " });
    let body = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "{\"a\":1}",
                "annotations": [
                    { "type": "url_citation", "url_citation": cited },
                    { "type": "file", "file": {} }
                ]
            },
            "finish_reason": "stop"
        }]
    });
    served.replies(200, body).await;
    let web = WebSearch {
        results: 4,
        uses: 2,
    };
    let answer = served.asked(Some(web)).await.unwrap();
    assert_eq!(answer.text, "{\"a\":1}");
    let source = Cited {
        title: "A".into(),
        url: "https://a.org/x".into(),
    };
    assert_eq!(answer.cited, [source]);
    assert_eq!(
        served.sent().await,
        json!({
            "model": "test/model:floor",
            "messages": said(),
            "tools": [{
                "type": "openrouter:web_search",
                "parameters": { "engine": "exa", "max_results": 4, "max_uses": 2 }
            }],
            "tool_choice": "auto",
            "max_tokens": 4321,
            "response_format": shape(),
            "user": "bible_person",
        })
    );
}

#[tokio::test]
async fn a_reply_with_nothing_in_it_is_an_empty_answer() {
    let served = Served::new().await;
    let silent = json!({ "role": "assistant", "content": null, "annotations": null });
    for body in [
        json!({ "choices": [] }),
        json!({ "choices": [{ "message": silent, "finish_reason": "length" }] }),
    ] {
        served.replies(200, body).await;
        let answer = served.asked(None).await.unwrap();
        assert_eq!(answer, Answer::default());
    }
}

#[tokio::test]
async fn the_status_reads_the_providers_list() {
    let served = Served::new().await;
    served.serves("another/model").await;
    let status = served.ai.status().await;
    assert!(!status.connected && !status.model_valid);
    assert_eq!(
        status.error.unwrap(),
        "poskytovateľ AI nemá model „test/model“ z nastavení"
    );
    let request = &served.requests().await[0];
    assert_eq!(header(request, "authorization"), "Bearer sk-or-test");

    served.answers("GET", "/models", 401, json!({})).await;
    let health = served.ai.health().await;
    assert_eq!(health.model, "test/model");
    let error = "AI odpovedala chybou 401 Unauthorized";
    assert_eq!(health.error.as_deref(), Some(error));

    served
        .answers("GET", "/models", 200, json!({ "x": 1 }))
        .await;
    let status = served.ai.status().await;
    assert!(!status.connected && status.model_valid);
    let error = status.error.unwrap();
    assert!(error.starts_with("odpoveď AI sa nedá prečítať"), "{error}");
}

#[tokio::test]
async fn the_keys_sum_is_the_providers_own() {
    let served = Served::new().await;
    let key = json!({ "data": { "usage_monthly": 6.21, "limit": null } });
    served.answers("GET", "/key", 200, key).await;
    assert_eq!(served.ai.key_month_usd().await, Some(6.21));
    served.answers("GET", "/key", 404, json!({})).await;
    assert_eq!(served.ai.key_month_usd().await, None, "not OpenRouter");
}
