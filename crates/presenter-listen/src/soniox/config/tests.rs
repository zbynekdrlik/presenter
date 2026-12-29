use super::*;
use presenter_kit::ApiKey;
use serde_json::Value;

fn env(vars: &[(&str, &str)]) -> SonioxEnv {
    SonioxEnv::read(&Env::of(vars), &Given::default())
}

/// The settings on a box with a key.
fn with_key() -> SonioxEnv {
    let given = Given {
        soniox: Some(Account {
            key: ApiKey("test-key-not-real".to_string()),
            holder: "presenter snv".to_string(),
        }),
        ..Given::default()
    };
    SonioxEnv::read(&Env::of(&[]), &given)
}

#[test]
fn env_defaults_and_overrides() {
    let defaults = env(&[]);
    assert_eq!(defaults.url, "wss://stt-rt.soniox.com/transcribe-websocket");
    assert_eq!(defaults.model, "stt-rt-v6");
    assert_eq!(defaults.key(), None);
    assert_eq!(defaults.endpoint_delay_ms, None);

    let set = env(&[
        (URL_VAR, "ws://127.0.0.1:9/mock"),
        (MODEL_VAR, "stt-rt-v7"),
        (ENDPOINT_DELAY_VAR, "1500"),
    ]);
    assert_eq!(set.url, "ws://127.0.0.1:9/mock");
    assert_eq!(with_key().key(), Some("test-key-not-real"));
    assert_eq!(set.model, "stt-rt-v7");
    assert_eq!(set.endpoint_delay_ms, Some(1_500));
}

#[test]
fn empty_values_count_as_unset_and_a_bad_delay_is_ignored() {
    let blank = env(&[(URL_VAR, ""), (MODEL_VAR, ""), (ENDPOINT_DELAY_VAR, "fast")]);
    assert_eq!(blank.url, "wss://stt-rt.soniox.com/transcribe-websocket");
    assert_eq!(blank.model, "stt-rt-v6");
    assert_eq!(blank.endpoint_delay_ms, None);
    assert_eq!(env(&[(ENDPOINT_DELAY_VAR, "-5")]).endpoint_delay_ms, None);
    // 0 is a number: it turns detection on (config_message clamps it to 500).
    assert_eq!(env(&[(ENDPOINT_DELAY_VAR, "0")]).endpoint_delay_ms, Some(0));
}

#[test]
fn debug_never_prints_the_key() {
    let printed = format!("{:?}", with_key());
    assert!(!printed.contains("test-key-not-real"), "{printed}");
    assert!(printed.contains("key: \"<set>\""), "{printed}");
    let unset = format!("{:?}", env(&[]));
    assert!(unset.contains("key: \"<unset>\""), "{unset}");
    assert!(unset.contains("stt-rt-v6"), "{unset}");
}

#[test]
fn a_connection_says_whose_it_is_and_what_for() {
    let nothing = || ContextTerms {
        general: Vec::new(),
        terms: Vec::new(),
    };
    for (purpose, name) in [
        ("listening", "presenter snv listening"),
        ("check", "presenter snv check"),
    ] {
        let message = with_key().start_message(purpose, nothing());
        let message: Value = serde_json::from_str(&message).unwrap();
        assert_eq!(message["client_reference_id"], name);
    }
}

#[test]
fn the_translation_is_on_unless_switched_off() {
    assert!(env(&[]).translate, "unset = on");
    assert!(
        env(&[(TRANSLATION_VAR, "  ")]).translate,
        "blank = unset = on"
    );
    for off in ["off", "OFF", "0", "false", "No"] {
        assert!(!env(&[(TRANSLATION_VAR, off)]).translate, "{off}");
    }
    for on in ["on", "1", "true", "YES"] {
        assert!(env(&[(TRANSLATION_VAR, on)]).translate, "{on}");
    }
    assert!(env(&[(TRANSLATION_VAR, "maybe")]).translate, "unknown = on");
    let message = env(&[]).start_message(
        "listening",
        ContextTerms {
            general: Vec::new(),
            terms: Vec::new(),
        },
    );
    assert!(
        message.contains(r#""translation":{"type":"one_way","target_language":"sk"}"#),
        "{message}"
    );
    let off = env(&[(TRANSLATION_VAR, "off")]).start_message(
        "listening",
        ContextTerms {
            general: Vec::new(),
            terms: Vec::new(),
        },
    );
    assert!(!off.contains("translation"), "{off}");
}
