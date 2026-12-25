use super::*;
use crate::connections::Connection;
use std::cell::Cell;

const BASE: &str = "https://gateway.example.com/proxy/vendor";
const KEY: &str = "q05+A&b=%";
const ENCODED: &str = "q05%2BA%26b%3D%25";
const ANSWER: &str = r#"{"data":[{"text":"target"},{"text":"wrong"}],"text":"wrong"}"#;

fn mapping() -> FieldMapping {
    FieldMapping {
        model_field: "model_name".into(),
        prompt_field: "input_text".into(),
        reply_pointer: "/data/0/text".into(),
        ..Default::default()
    }
}

fn header(name: &str, prefix: &str) -> MappedAuth {
    MappedAuth::Header { name: name.into(), prefix: prefix.into() }
}

fn query() -> FieldMapping {
    FieldMapping { auth: MappedAuth::Query { name: "api_key".into() }, ..mapping() }
}

fn connection() -> Connection {
    Connection {
        name: "offline".into(),
        base_url: BASE.into(),
        model: "planner".into(),
        key_ref: "env:Q05_TEST_KEY".into(),
        ..Default::default()
    }
}

fn run_with<T: MappingTransport>(
    client: &ProviderClient<T>,
    map: &FieldMapping,
    key: &str,
) -> Result<String, MappingError> {
    let mut prompt = Prompt::simple("move");
    prompt.system = Some("rules".into());
    client.complete_mapped(&connection().config(), &Secret::new(key), &prompt, map)
}

fn run<T: MappingTransport>(client: &ProviderClient<T>, map: &FieldMapping) -> Result<String, MappingError> {
    run_with(client, map, KEY)
}

fn replay(status: u16, body: &str) -> ReplayTransport {
    ReplayTransport::new(vec![RecordedResponse { status, body: body.into(), retry_after: None }])
}

fn safe(text: &str) {
    assert!(!text.contains(KEY));
    assert!(!text.to_ascii_lowercase().contains(&ENCODED.to_ascii_lowercase()));
}

// Check the actual request before replay masks the credential.
struct Checked {
    replay: ReplayTransport,
    header: Option<(&'static str, String)>,
}

impl MappingTransport for Checked {}
impl Transport for Checked {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut found = 0;
        for (name, value) in &req.headers {
            if let Some((expected, secret)) = &self.header {
                if name.eq_ignore_ascii_case(expected) {
                    assert!(value == secret);
                    found += 1;
                    continue;
                }
            }
            assert!(!name.eq_ignore_ascii_case("authorization"));
            safe(value);
        }
        if self.header.is_some() {
            assert_eq!(found, 1);
            assert_eq!(req.url, BASE);
        } else {
            assert!(req.url == format!("{BASE}?api_key={ENCODED}"));
        }
        safe(&req.body);
        assert!(req.bytes.is_empty());
        let body: Value = serde_json::from_str(&req.body).unwrap();
        assert_eq!(body, json!({"model_name":"planner", "input_text":"rules\n\nmove"}));
        self.replay.send(req)
    }
}

#[test]
fn mapped_headers_replace_bearer_and_replay_masks_even_non_key_names() {
    for (auth, expected, wire) in [
        (header("X-Api-Key", ""), "X-Api-Key", KEY.to_string()),
        (header("X-Api-Key", " Token "), "X-Api-Key", format!("Token {KEY}")),
        (header("X-Api-Key", "   "), "X-Api-Key", KEY.to_string()),
        (header("X-Credential", ""), "X-Credential", KEY.to_string()),
        (header("Authorization", ""), "Authorization", KEY.to_string()),
        (mapping().auth, "Authorization", format!("Bearer {KEY}")),
    ] {
        let map = FieldMapping { auth, ..mapping() };
        let client = ProviderClient::new(Checked {
            replay: replay(200, ANSWER),
            header: Some((expected, wire)),
        });
        assert_eq!(run(&client, &map).unwrap(), "target");
        let sent = client.transport().replay.sent();
        assert_eq!(sent.len(), 1);
        safe(&format!("{sent:?}"));
        assert!(sent[0].headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case(expected) && value == "***"
        }));
    }
}

#[test]
fn query_auth_is_encoded_once_and_masked_without_losing_the_proxy_path() {
    let client = ProviderClient::new(Checked { replay: replay(200, ANSWER), header: None });
    assert_eq!(run(&client, &query()).unwrap(), "target");
    let sent = client.transport().replay.sent();
    assert_eq!(sent.len(), 1);
    safe(&format!("{sent:?}"));
    assert_eq!(sent[0].url, format!("{BASE}?***"));
}

fn diagnostic(status: u16, body: &str, expected: &str, valid_json: bool) -> String {
    let client = ProviderClient::new(replay(status, body));
    let err = run(&client, &query()).unwrap_err();
    let sent = client.transport().sent();
    assert_eq!(sent.len(), 1);
    safe(&format!("{sent:?} {err:?} {err}"));
    let MappingError::Response { status: actual, issue, bytes, json, summary } = err else {
        panic!("expected a response diagnostic");
    };
    assert_eq!((actual, issue, bytes, json), (status, expected, body.len(), valid_json));
    safe(&summary);
    assert!(summary.chars().count() <= 160);
    assert!(!summary.chars().any(char::is_control));
    summary
}

fn diagnostic_with_key(
    key: &str,
    status: u16,
    body: &str,
    expected: &str,
    valid_json: bool,
) -> String {
    let client = ProviderClient::new(replay(status, body));
    let err = run_with(&client, &query(), key).unwrap_err();
    let sent = client.transport().sent();
    assert_eq!(sent.len(), 1);
    let rendered = format!("{sent:?} {err:?} {err}");
    assert!(!rendered.contains(key), "{rendered}");
    let MappingError::Response { status: actual, issue, bytes, json, summary } = err else {
        panic!("expected a response diagnostic");
    };
    assert_eq!((actual, issue, bytes, json), (status, expected, body.len(), valid_json));
    assert!(!summary.contains(key), "{summary}");
    assert!(summary.chars().count() <= 160);
    assert!(!summary.chars().any(char::is_control));
    summary
}

#[test]
fn response_diagnostics_distinguish_missing_wrong_empty_and_malformed() {
    diagnostic(200, r#"{"data":[],"text":"wrong"}"#, "reply_pointer.missing", true);
    diagnostic(200, r#"{"data":[{"text":7}]}"#, "reply_pointer.type", true);
    diagnostic(200, r#"{"data":[{"text":""}]}"#, "reply_pointer.empty", true);
    diagnostic(200, r#"{"data":[{"text":"  "}]}"#, "reply_pointer.empty", true);
    diagnostic(200, "{", "body.invalid_json", false);
}

#[test]
fn root_and_escaped_pointers_resolve_and_reject_non_string_roots() {
    let root = FieldMapping { reply_pointer: String::new(), ..query() };
    let client = ProviderClient::new(replay(200, r#""target""#));
    assert_eq!(run(&client, &root).unwrap(), "target");
    let client = ProviderClient::new(replay(200, ANSWER));
    assert!(matches!(
        run(&client, &root),
        Err(MappingError::Response { status: 200, issue: "reply_pointer.type", .. })
    ));
    let escaped = FieldMapping { reply_pointer: "/a~1b/~0".into(), ..query() };
    let client = ProviderClient::new(replay(200, r#"{"a/b":{"~":"target"}}"#));
    assert_eq!(run(&client, &escaped).unwrap(), "target");
}

#[test]
fn success_statuses_accept_only_two_hundreds() {
    for status in [201, 299] {
        let client = ProviderClient::new(replay(status, ANSWER));
        assert_eq!(run(&client, &query()).unwrap(), "target");
    }
    let summary = diagnostic(204, "", "body.invalid_json", false);
    assert!(summary.is_empty());
    diagnostic(300, ANSWER, "http", true);
}

#[test]
fn invalid_mappings_identify_the_field_before_sending() {
    let check = |map: FieldMapping, field: &str| {
        let client = ProviderClient::new(replay(200, ANSWER));
        assert!(matches!(run(&client, &map), Err(MappingError::Field(f)) if f == field));
        assert!(client.transport().sent().is_empty());
    };
    for name in ["X-Bad\r\nName", "hOsT", "Content-Length", "Transfer-Encoding", "Connection",
        "Upgrade", "TE", "Trailer", "Proxy-Authorization", "Proxy-Connection", "Accept", "Content-Type"] {
        check(FieldMapping { auth: header(name, ""), ..mapping() }, "auth_header");
    }
    check(FieldMapping { auth: header("X-Auth", "a\nb"), ..mapping() }, "auth_prefix");
    for name in [String::new(), "a&b".into(), "x".repeat(65)] {
        check(FieldMapping { auth: MappedAuth::Query { name }, ..mapping() }, "auth_query");
    }
    check(FieldMapping { reply_pointer: "data/0/text".into(), ..mapping() }, "reply_pointer");
    for bad in ["/data/~2", "/data/~", "/data/text~", "/data/~x", "/data/0/text~"] {
        check(FieldMapping { reply_pointer: bad.into(), ..mapping() }, "reply_pointer");
    }
    check(FieldMapping { prompt_field: "model_name".into(), ..mapping() }, "prompt_field");
    check(FieldMapping { model_field: String::new(), ..mapping() }, "model_field");
    let client = ProviderClient::new(replay(200, ANSWER));
    assert!(matches!(
        run_with(&client, &query(), ""),
        Err(MappingError::Provider(ProviderError::Config(ConfigError::EmptySecret)))
    ));
    assert!(client.transport().sent().is_empty());
}

#[test]
fn secret_echo_variants_are_masked_before_truncation() {
    let escapes = [
        "q05%2bA%26b%3d%25".to_string(),
        "q05%2Ba%26B%3d%25".to_string(),
        r#"q05\u002bA\u0026b\u003d\u0025"#.to_string(),
        r#"q05\u002BA&b=%"#.to_string(),
    ];
    for echo in &escapes {
        for body in [
            format!("denied {echo} tail"),
            format!("{} {echo} tail", "a".repeat(150)),
            format!("{} {echo} tail", "a".repeat(155)),
        ] {
            let summary = diagnostic(401, &body, "http", false);
            assert!(summary.contains("***"), "{summary}");
            assert!(!summary.contains("q05"), "{summary}");
            assert!(!summary.contains("\\u"), "{summary}");
        }
    }
    let boundary = format!("{} {ENCODED} tail", "a".repeat(152));
    let summary = diagnostic(403, &boundary, "http", false);
    assert_eq!(summary.chars().count(), 160);
    assert!(!summary.contains("q05") && !summary.contains('%'), "{summary}");
}

#[test]
fn success_field_echoing_the_secret_is_refused_without_retry() {
    for echo in [
        r#"{"data":[{"text":"q05+A&b=%"}]}"#,
        r#"{"data":[{"text":"q05%2Ba%26b%3d%25"}]}"#,
        r#"{"data":[{"text":"q05%2bA%26B%3d%25"}]}"#,
        r#"{"data":[{"text":"q05\u002bA\u0026b\u003d\u0025"}]}"#,
        r#"{"data":[{"text":"q05\\u002bA&b=%"}]}"#,
    ] {
        let client = ProviderClient::new(replay(200, echo));
        let err = run(&client, &query()).unwrap_err();
        assert_eq!(client.transport().sent().len(), 1);
        safe(&format!("{err:?} {err}"));
        assert!(matches!(
            &err,
            MappingError::Response { status: 200, issue: "reply_pointer.secret", .. }
        ), "{echo}: {err}");
        let MappingError::Response { summary, .. } = &err else { unreachable!() };
        safe(summary);
        assert!(!summary.contains("q05") && !summary.contains("\\u"), "{summary}");
    }
}

#[test]
fn surrogate_alternate_and_nested_encodings_are_masked() {
    const EMOJI_KEY: &str = "q05+😀 !~A&b=%";
    let echoes = [
        EMOJI_KEY.to_string(),
        r#"q05+\ud83d\ude00 !~A&b=%"#.to_string(),
        r#"q05+\uD83D\uDE00 !~A%26b%3D%25"#.to_string(),
        "q05%2B%F0%9F%98%80%20%21~A%26b%3D%25".to_string(),
        "q05%2b%f0%9f%98%80%20!~A%26b%3d%25".to_string(),
        "q05%2B%F0%9F%98%80+%21%7EA%26b%3D%25".to_string(),
        "q05%2B%F0%9F%98%80+!~A%26b%3D%25".to_string(),
        "q05%2b%f0%9f%98%80+!~A%26b%3d%25".to_string(),
        "q05+%F0%9F%98%80%20!~A%26b%3D%25".to_string(),
        r#"q05+\\ud83d\\ude00 !~A&b=%"#.to_string(),
        "q05%2B%5Cud83d%5Cude00%20%21~A%26b%3D%25".to_string(),
    ];
    for echo in &echoes {
        for body in [
            format!("denied {echo} tail"),
            format!("{} {echo} tail", "a".repeat(150)),
        ] {
            let summary = diagnostic_with_key(EMOJI_KEY, 401, &body, "http", false);
            assert!(!summary.contains("q05"), "{body}: {summary}");
            assert!(!summary.contains('😀'), "{body}: {summary}");
            assert!(!summary.contains("\\u"), "{body}: {summary}");
            assert!(!summary.contains('%'), "{body}: {summary}");
            assert!(summary.is_empty() || summary.contains("***"), "{body}: {summary}");
        }
    }
    let lone = diagnostic_with_key(EMOJI_KEY, 401, r#"denied q05+\ud83d tail"#, "http", false);
    assert!(lone.contains("denied") && lone.contains("tail"), "{lone}");
}

#[test]
fn success_echoes_with_surrogates_and_alternate_encodings_are_refused() {
    const EMOJI_KEY: &str = "q05+😀 !~A&b=%";
    let responses = [
        format!(r#"{{"data":[{{"text":"{}"}}]}}"#, EMOJI_KEY),
        r#"{"data":[{"text":"q05+\ud83d\ude00 !~A&b=%"}]}"#.to_string(),
        r#"{"data":[{"text":"q05+\\ud83d\\ude00 !~A&b=%"}]}"#.to_string(),
        r#"{"data":[{"text":"q05%2b%f0%9f%98%80%20%21~A%26b%3d%25"}]}"#.to_string(),
        r#"{"data":[{"text":"q05%2B%5Cud83d%5Cude00%20%21~A%26b%3D%25"}]}"#.to_string(),
        r#"{"data":[{"text":"q05%2B%F0%9F%98%80+%21%7EA%26b%3D%25"}]}"#.to_string(),
        r#"{"data":[{"text":"q05%2B%F0%9F%98%80+!~A%26b%3D%25"}]}"#.to_string(),
    ];
    for response in &responses {
        let client = ProviderClient::new(replay(200, response));
        let err = run_with(&client, &query(), EMOJI_KEY).unwrap_err();
        assert_eq!(client.transport().sent().len(), 1);
        let rendered = format!("{err:?} {err}");
        assert!(!rendered.contains("q05"), "{response}: {rendered}");
        assert!(!rendered.contains('😀'), "{response}: {rendered}");
        assert!(!rendered.contains("\\u"), "{response}: {rendered}");
        assert!(!rendered.contains('%'), "{response}: {rendered}");
        assert!(matches!(
            &err,
            MappingError::Response { status: 200, issue: "reply_pointer.secret", .. }
        ), "{response}: {err}");
    }
}

#[test]
fn http_diagnostics_are_bounded_redacted_and_not_retried() {
    let body = format!("denied\n{KEY}\r\t{ENCODED}\0{}", "错".repeat(180));
    for status in [401, 403, 429, 500] {
        let summary = diagnostic(status, &body, "http", false);
        assert!(summary.contains("denied"));
        assert_eq!(summary.matches("***").count(), 2);
    }
    diagnostic(403, r#"{"message":"拒绝"}"#, "http", true);
}

#[test]
fn failures_never_echo_transport_urls_or_trigger_retries() {
    struct Failing(Cell<usize>, TransportError);
    impl MappingTransport for Failing {}
    impl Transport for Failing {
        fn send(&self, _: &HttpRequest) -> Result<HttpResponse, TransportError> {
            self.0.set(self.0.get() + 1);
            Err(self.1.clone())
        }
    }
    let failed = TransportError::Failed(format!("{BASE}?api_key={ENCODED} {KEY}"));
    for failure in [TransportError::TimedOut, failed] {
        let timeout = failure == TransportError::TimedOut;
        let client = ProviderClient::new(Failing(Cell::new(0), failure));
        let err = run(&client, &query()).unwrap_err();
        let diagnostic = format!("{err:?} {err}");
        safe(&diagnostic);
        assert!(!diagnostic.contains(BASE));
        if timeout {
            assert!(matches!(err, MappingError::Provider(ProviderError::Timeout)));
        } else {
            assert!(matches!(err, MappingError::Provider(ProviderError::Transport(_))));
        }
        assert_eq!(client.transport().0.get(), 1);
    }
}

#[test]
fn settings_keep_mapping_without_credentials_and_load_legacy_connections() {
    let legacy: Connection = serde_json::from_str(r#"{"model":"planner"}"#).unwrap();
    assert!(legacy.mapping.is_none());
    assert!(serde_json::to_value(&legacy).unwrap().get("mapping").is_none());
    for map in [query(), FieldMapping { auth: header("X-Credential", "Token"), ..mapping() }] {
        let mut conn = connection();
        conn.mapping = Some(map);
        let saved = serde_json::to_string(&conn).unwrap();
        safe(&saved);
        let restored: Connection = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.mapping, conn.mapping);
    }
}

#[test]
fn mapped_auth_does_not_relax_base_url_validation() {
    for suffix in ["?api_key=bad", "#bad"] {
        let mut conn = connection();
        conn.base_url = format!("{BASE}{suffix}");
        assert!(matches!(conn.validate(), Err(ConfigError::BadBaseUrl)));
        let client = ProviderClient::new(replay(200, ANSWER));
        let result = client.complete_mapped(
            &conn.config(), &Secret::new(KEY), &Prompt::simple("move"), &query(),
        );
        assert!(matches!(result, Err(MappingError::Provider(ProviderError::Config(_)))));
        assert!(client.transport().sent().is_empty());
    }
}
