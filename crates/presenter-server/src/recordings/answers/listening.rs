//! The microphones that are listened to, their transcription, the guests who
//! read it and the tips for the interpreter.

use serde_json::json;

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listening() {
    let mut on = Answers::start("listening").await;
    on.get("/listen/mics").await;
    let mic = |id: &str, stream: &str| {
        json!({ "id": id, "name": "Preacher", "streamName": stream, "senderIp": null,
            "channel": "left", "language": "sk", "role": "preacher" })
    };
    let mut elsewhere = mic("b", "Mic2");
    elsewhere["senderIp"] = json!("not an address");
    for mics in [
        json!([mic("a", "Mic1")]),
        json!([mic("a", "Mic1"), mic("a", "Mic2")]),
        json!([mic("a", "")]),
        json!([elsewhere]),
        json!([{ "id": "a" }]),
        json!([]),
    ] {
        on.put("/listen/mics", mics).await;
    }
    for on_or_off in [json!(true), json!(false), json!("wrong")] {
        on.put("/listen/recorder", json!({ "enabled": on_or_off }))
            .await;
    }
    for setting in [
        json!({ "enabled": false, "dailyCapMinutes": 60 }),
        json!({ "enabled": false, "guestMic": "nobody" }),
        json!({ "enabled": false, "dailyCapMinutes": 0 }),
        json!({}),
        json!({ "enabled": "wrong" }),
    ] {
        on.put("/listen/transcription", setting).await;
    }
    for mode in ["off", "auto", "wrong"] {
        on.put("/listen/session", json!({ "mode": mode })).await;
    }
    on.get("/listen/status").await;
    on.get("/listen/guest/languages").await;
    on.get("/listen/guest/qr").await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interpreter() {
    let mut on = Answers::start("interpreter").await;
    let tips = "/interpreter/tips";
    on.get(tips).await;
    let said = json!({ "senderName": "Eva", "sourceTerm": "milosť", "targetTerm": "grace" });
    let made = on.post(tips, said.clone()).await;
    let id = made["id"].as_i64().unwrap();
    on.post(tips, said).await;
    for tip in [
        json!({ "senderName": "Eva", "note": "Slower, please" }),
        json!({ "senderName": "Eva", "sourceTerm": "milosť" }),
        json!({ "senderName": " ", "note": "x" }),
        json!({ "senderName": "Eva" }),
        json!({}),
        json!([]),
    ] {
        on.post(tips, tip).await;
    }
    on.get(&format!("{tips}?scope=today")).await;
    on.get(&format!("{tips}?scope=wrong")).await;
    for change in ["dismiss", "dismiss", "restore", "restore"] {
        on.post(&format!("{tips}/{id}/{change}"), Value::Null).await;
    }
    on.post(&format!("{tips}/99999/dismiss"), Value::Null).await;
    on.post(&format!("{tips}/dismiss-all"), Value::Null).await;
    on.get(tips).await;
    on.get("/interpreter/places").await;
    on.finish();
}
