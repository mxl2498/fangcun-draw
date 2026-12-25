use super::*;
use ProviderProtocol::{ChatCompletions, Responses};

const PLAN: &str = r#"{"schema":1,"plan":"p17","session":"d2","page":"pg1","revision":42,"selection":["t1"],"scope":"selection","steps":[{"op":"move","ids":["t1"],"dx_mm":1,"dy_mm":0}]}"#;
const KEY: &str = "offline-test-only";

fn config(protocol: ProviderProtocol, tools: bool) -> ProviderConfig {
    let mut cfg = ProviderConfig {
        name: "offline".into(),
        base_url: "https://api.example.com/v1".into(),
        protocol,
        model: "gpt-test".into(),
        key_ref: "env:FANGCUN_TEST_KEY".into(),
        timeout_secs: DEFAULT_TIMEOUT_SECS,
        max_concurrency: 1,
        cost_limit: None,
        capabilities: Capabilities::default(),
    };
    cfg.capabilities.tools = tools;
    cfg
}

fn ok(body: Value) -> RecordedResponse {
    RecordedResponse { status: 200, body: body.to_string(), retry_after: None }
}

fn text(protocol: ProviderProtocol, content: &str) -> RecordedResponse {
    ok(match protocol {
        ChatCompletions => json!({"choices":[{"message":{"role":"assistant","content":content}}]}),
        Responses => json!({"output":[{"type":"message","role":"assistant",
            "content":[{"type":"output_text","text":content}]}]}),
    })
}

fn call(protocol: ProviderProtocol) -> Value {
    match protocol {
        ChatCompletions => json!({"choices":[{"message":{"role":"assistant","tool_calls":[{
            "id":"call_A","type":"function","function":{"name":"submit_plan","arguments":PLAN}
        }]}}]}),
        Responses => json!({"id":"resp_B","output":[{"type":"function_call","id":"fc_C",
            "call_id":"call_A","name":"submit_plan","arguments":PLAN}]}),
    }
}

#[test]
fn validation_returns_to_the_call_not_the_item_or_response() {
    for protocol in [ChatCompletions, Responses] {
        let client = ProviderClient::new(ReplayTransport::new(vec![
            ok(call(protocol)), text(protocol, "done"),
        ]));
        let reply = client.request_plan(&config(protocol, true), &Secret::new(KEY), &Prompt::simple("move"));
        assert!(matches!(reply, Ok(PlanReply::Plan(p)) if p.plan == "p17" && p.revision == 42));
        let sent = client.transport().sent();
        assert_eq!(sent.len(), 2);
        let first: Value = serde_json::from_str(&sent[0].body).unwrap();
        assert_eq!(first["tools"].as_array().unwrap().len(), 1);
        let second: Value = serde_json::from_str(&sent[1].body).unwrap();
        let output = match protocol {
            ChatCompletions => {
                assert_eq!(first["tools"][0]["function"]["name"], "submit_plan");
                let messages = second["messages"].as_array().unwrap();
                let assistant = &messages[messages.len() - 2];
                assert_eq!(assistant["role"], "assistant");
                assert_eq!(assistant["tool_calls"][0]["id"], "call_A");
                let result = messages.last().unwrap();
                assert_eq!(result["role"], "tool");
                assert_eq!(result["tool_call_id"], "call_A");
                &result["content"]
            }
            Responses => {
                assert_eq!(first["tools"][0]["name"], "submit_plan");
                let input = second["input"].as_array().unwrap();
                assert_eq!(input[input.len() - 2]["type"], "function_call");
                assert_eq!(input[input.len() - 2]["call_id"], "call_A");
                let result = input.last().unwrap();
                assert_eq!(result["type"], "function_call_output");
                assert_eq!(result["call_id"], "call_A");
                &result["output"]
            }
        };
        let receipt: Value = serde_json::from_str(output.as_str().unwrap()).unwrap();
        assert_eq!(receipt, json!({"validated":true}));
    }
}

fn rejected(protocol: ProviderProtocol, tools: bool, frame: RecordedResponse) {
    let client = ProviderClient::new(ReplayTransport::new(vec![frame, text(protocol, "done")]));
    let cfg = config(protocol, tools);
    let result = client.request_plan(&cfg, &Secret::new(KEY), &Prompt::simple("move"));
    assert!(matches!(result, Err(ProviderError::BadResponse)));
    assert_eq!(client.transport().sent().len(), 1);
    assert_eq!(client.transport().remaining(), 1);
}

#[test]
fn missing_wrong_or_ambiguous_call_ids_never_get_a_receipt() {
    for protocol in [ChatCompletions, Responses] {
        let (path, key) = match protocol {
            ChatCompletions => ("/choices/0/message/tool_calls", "id"),
            Responses => ("/output", "call_id"),
        };
        let mut frame = call(protocol);
        let item = &mut frame.pointer_mut(path).unwrap()[0];
        item.as_object_mut().unwrap().remove(key);
        if protocol == ChatCompletions {
            item["call_id"] = json!("call_A");
        }
        rejected(protocol, true, ok(frame));
        for id in [json!(""), json!("  "), json!(42), Value::Null] {
            let mut frame = call(protocol);
            frame.pointer_mut(path).unwrap()[0][key] = id;
            rejected(protocol, true, ok(frame));
        }
        // A plan turn supports exactly one call, independent of order.
        for ids in [["A", "A"], ["A", "B"], ["B", "A"]] {
            let mut frame = call(protocol);
            let calls = frame.pointer_mut(path).unwrap().as_array_mut().unwrap();
            calls.push(calls[0].clone());
            if protocol == Responses {
                calls[1]["id"] = json!("fc_D");
            }
            calls[0][key] = json!(ids[0]);
            calls[1][key] = json!(ids[1]);
            rejected(protocol, true, ok(frame));
        }
    }
}

#[test]
fn json_and_tool_arguments_both_reject_broken_or_invalid_plans() {
    let invalid = PLAN.replace("\"move\"", "\"unknown_op\"");
    for protocol in [ChatCompletions, Responses] {
        let path = match protocol {
            ChatCompletions => "/choices/0/message/tool_calls/0/function/arguments",
            Responses => "/output/0/arguments",
        };
        for (tools, content) in [
            (false, "{"), (false, "[]"), (false, invalid.as_str()),
            (false, "advice"), (true, "advice"),
        ] {
            let client = ProviderClient::new(ReplayTransport::new(vec![text(protocol, content)]));
            let cfg = config(protocol, tools);
            let reply = client.request_plan(&cfg, &Secret::new(KEY), &Prompt::simple("move"));
            assert!(matches!(reply, Ok(PlanReply::Advice(s)) if s == content));
            assert_eq!(client.transport().sent().len(), 1);
        }
        for bad in ["{", "[]", invalid.as_str()] {
            let mut frame = call(protocol);
            *frame.pointer_mut(path).unwrap() = json!(bad);
            rejected(protocol, true, ok(frame));
        }
        rejected(protocol, false, ok(call(protocol)));
    }
}

// A timeout never reaches ReplayTransport, so count attempts before injecting it.
struct Checked {
    replay: ReplayTransport,
    attempts: std::cell::Cell<usize>,
    timeout_at: Option<usize>,
}

impl Transport for Checked {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let n = self.attempts.get() + 1;
        self.attempts.set(n);
        assert!(!request.url.contains(KEY) && !request.body.contains(KEY));
        assert!(request.bytes.is_empty());
        let mut auth = 0;
        for (name, value) in &request.headers {
            assert!(!name.contains(KEY));
            if name.eq_ignore_ascii_case("authorization") {
                auth += 1;
                assert!(value == &format!("Bearer {KEY}"));
            } else {
                assert!(!value.contains(KEY));
            }
        }
        assert_eq!(auth, 1);
        if self.timeout_at == Some(n) {
            return Err(TransportError::TimedOut);
        }
        self.replay.send(request)
    }
}

#[test]
fn key_is_only_in_the_auth_header_and_is_redacted_in_replay() {
    for protocol in [ChatCompletions, Responses] {
        for tools in [true, false] {
            let frames = if tools {
                vec![ok(call(protocol)), text(protocol, "done")]
            } else {
                vec![text(protocol, PLAN)]
            };
            let client = ProviderClient::new(Checked {
                replay: ReplayTransport::new(frames),
                attempts: Default::default(),
                timeout_at: None,
            });
            let cfg = config(protocol, tools);
            let reply = client.request_plan(&cfg, &Secret::new(KEY), &Prompt::simple("move"));
            assert!(matches!(reply, Ok(PlanReply::Plan(p)) if p.plan == "p17" && p.revision == 42));
            let sent = client.transport().replay.sent();
            assert_eq!(sent.len(), if tools { 2 } else { 1 });
            for req in sent {
                assert!(!format!("{req:?}").contains(KEY));
                assert!(req.headers.iter().any(|(name, value)| {
                    name.eq_ignore_ascii_case("authorization") && value == "***"
                }));
                if !tools {
                    let body: Value = serde_json::from_str(&req.body).unwrap();
                    assert!(body.get("tools").is_none() && body.get("tool_choice").is_none());
                }
            }
        }
    }
}

#[test]
fn neither_round_retries_or_downgrades_on_timeout_auth_or_rate_limit() {
    for protocol in [ChatCompletions, Responses] {
        for round in [1, 2] {
            for (status, expected) in [
                (None, ProviderError::Timeout),
                (Some(401), ProviderError::Unauthorized),
                (Some(404), ProviderError::NotFound),
                (Some(429), ProviderError::RateLimited { retry_after_secs: Some(3) }),
            ] {
                let mut frames = Vec::new();
                if round == 2 {
                    frames.push(ok(call(protocol)));
                }
                if let Some(status) = status {
                    frames.push(RecordedResponse {
                        status,
                        body: KEY.into(),
                        retry_after: Some("3".into()),
                    });
                }
                frames.push(text(protocol, PLAN));
                let client = ProviderClient::new(Checked {
                    replay: ReplayTransport::new(frames),
                    attempts: Default::default(),
                    timeout_at: status.is_none().then_some(round),
                });
                let cfg = config(protocol, true);
                let reply = client.request_plan(&cfg, &Secret::new(KEY), &Prompt::simple("move"));
                assert!(matches!(reply, Err(err) if err == expected));
                assert_eq!(client.transport().attempts.get(), round);
                assert_eq!(client.transport().replay.remaining(), 1);
            }
        }
    }
}

#[test]
fn responses_reasoning_with_a_valid_call_gets_no_receipt() {
    let mut frame = call(Responses);
    frame["output"].as_array_mut().unwrap().insert(
        0, json!({"type":"reasoning", "id":"rs_1", "summary":[]}),
    );
    rejected(Responses, true, ok(frame));
}

#[test]
fn responses_incomplete_items_cannot_supply_a_plan() {
    let mut tool = call(Responses);
    tool["output"][0]["status"] = json!("incomplete");
    rejected(Responses, true, ok(tool));

    let mut message: Value = serde_json::from_str(&text(Responses, PLAN).body).unwrap();
    message["output"][0]["status"] = json!("incomplete");
    rejected(Responses, false, ok(message));
}
