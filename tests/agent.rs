mod support;

use std::path::Path;
use std::time::Duration;

use axum::http::Method;
use serde_json::{Value, json};
use stream_agents::{Agent, Harness, InboundCall, InboundMessage, Session, Skill, folder, types};
use support::{Server, config, connection, connections, refusal, session};

fn agent(server: &Server, name: &str) -> Agent {
    Agent::new(name)
        .client(server.client())
        .stream(server.stream())
}

/// Runs `open` while playing the router's side of the socket it opens.
async fn opened<F>(server: &Server, open: F) -> (Session, support::Accepted)
where
    F: Future<Output = stream_agents::Result<Session>> + Send + 'static,
{
    let opening = tokio::spawn(open);
    let socket = server.accept().await;
    (opening.await.unwrap().unwrap(), socket)
}

fn no_call_is_created(server: &Server) {
    assert!(
        server
            .seen()
            .iter()
            .all(|seen| !seen.path.starts_with("/api/v2")),
        "a Stream call was created"
    );
}

fn write(root: &Path, name: &str, content: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

#[tokio::test]
async fn a_memory_filter_naming_no_user_leaves_memory_off() {
    let cases: [(Vec<(&str, &str)>, serde_json::Value); 3] = [
        (
            vec![("plan", "pro")],
            json!({"enabled": false, "filter": {"plan": "pro"}}),
        ),
        (vec![("user_id", "")], json!({"enabled": false})),
        (
            vec![("user_id", ""), ("plan", "pro")],
            json!({"enabled": false, "filter": {"plan": "pro"}}),
        ),
    ];
    for (filter, expected) in cases {
        let server = Server::start().await;
        server.route(Method::POST, "/v1/agents/sessions", 201, session("s1"));
        let jean = agent(&server, "rust_sdk_test_agent").memory_filter(filter.clone());

        let (_session, _socket) = opened(&server, async move { jean.join().await }).await;

        let sent = server.request(Method::POST, "/v1/agents/sessions").body;
        assert_eq!(sent["memory"], expected, "filter {filter:?}");
    }
}

#[tokio::test]
async fn joining_starts_voice_on_the_sessions_own_call_and_carries_the_agents_configuration() {
    let server = Server::start().await;
    server.route(Method::POST, "/v1/agents/sessions", 201, session("s1"));
    let jean = agent(&server, "rust_sdk_test_agent")
        .cost_tracking([("env", "production")])
        .memory_filter([("user_id", "123"), ("team", "blue")]);

    let (session, _socket) = opened(&server, async move { jean.join().await }).await;

    let sent = server.request(Method::POST, "/v1/agents/sessions").body;
    assert_eq!(
        sent,
        json!({
            "agent": "rust_sdk_test_agent",
            "agent_id": "rust_sdk_test_agent",
            "user_id": "rust_sdk_test_agent",
            "user_name": "rust_sdk_test_agent",
            "start_voice": true,
            "tags": {"env": "production"},
            "memory": {"enabled": true, "user_id": "123", "filter": {"team": "blue"}},
        })
    );
    assert!(session.voice_started());
    assert_eq!(
        session.call(),
        stream_agents::Call {
            id: "s1".into(),
            kind: "agent".into()
        }
    );
    no_call_is_created(&server);
}

fn subagent_and_sandbox() -> Harness {
    let mut harness = Harness::standard();
    harness
        .subagents
        .insert("default".into(), "openai/gpt-5.6".into());
    harness.vm = Some(stream_agents::daytona());
    harness
}

#[tokio::test]
async fn an_agent_spelled_out_in_code_sends_its_pipeline_but_never_its_instructions_or_harness() {
    let server = Server::start().await;
    server.route(Method::POST, "/v1/agents/sessions", 201, session("s1"));
    let mut harness = subagent_and_sandbox();
    harness.skills.push(Skill {
        deadline: Duration::from_secs(30),
        ..Skill::new("think", "Work it out", "Reason.")
    });
    let jean = Agent::named("Jean Luc")
        .client(server.client())
        .instructions("You are Jean.")
        .llm("llm-fast")
        .harness(harness);

    let (_session, _socket) = opened(&server, async move { jean.chat().await }).await;

    let sent = server.request(Method::POST, "/v1/agents/sessions").body;
    assert_eq!(sent["user_id"], "jean-luc");
    assert_eq!(sent["llm"], "llm-fast");
    for left_out in [
        "instructions",
        "start_voice",
        "subagent",
        "sandbox",
        "skills",
        "tasks",
        "agent",
    ] {
        assert!(sent.get(left_out).is_none(), "{left_out} was sent");
    }
}

#[tokio::test]
async fn a_session_is_opened_under_the_team_it_is_given_and_none_otherwise() {
    let server = Server::start().await;
    server.route(Method::POST, "/v1/agents/sessions", 201, session("s1"));
    let jean = agent(&server, "jean").team("finance");
    let docs = server.client().agent("docs");

    let (_with_agent, _socket) = opened(&server, async move { jean.chat().await }).await;
    let (_with_request, _socket) = opened(&server, async move {
        docs.sessions
            .create(
                types::CreateSessionRequest {
                    team: Some("finance".into()),
                    ..Default::default()
                },
                stream_agents::Tools::new(),
            )
            .await
    })
    .await;
    let plain = server.client().agent("docs");
    let (_without, _socket) = opened(&server, async move {
        plain
            .sessions
            .create(Default::default(), stream_agents::Tools::new())
            .await
    })
    .await;

    let teams: Vec<Option<Value>> = server
        .requests(Method::POST, "/v1/agents/sessions")
        .into_iter()
        .map(|seen| seen.body.get("team").cloned())
        .collect();
    assert_eq!(
        teams,
        vec![Some(json!("finance")), Some(json!("finance")), None]
    );
}

#[tokio::test]
async fn creating_a_session_keeps_the_callers_metadata() {
    let server = Server::start().await;
    server.route(
        Method::POST,
        "/v1/agents/sessions",
        201,
        session("order-42"),
    );
    let docs = server.client().agent("docs");
    let request = types::CreateSessionRequest {
        id: Some("order-42".into()),
        title: Some("Order status".into()),
        custom: [("ticket".into(), json!({"id": 42}))].into_iter().collect(),
        incognito: Some(false),
        ..Default::default()
    };
    let (_session, _socket) = opened(&server, async move {
        docs.sessions
            .create(request, stream_agents::Tools::new())
            .await
    })
    .await;

    assert_eq!(
        server.request(Method::POST, "/v1/agents/sessions").body,
        json!({"agent": "docs", "id": "order-42", "title": "Order status",
               "custom": {"ticket": {"id": 42}}, "incognito": false})
    );
}

#[tokio::test]
async fn a_conversation_is_resumed_by_the_id_of_its_session() {
    let server = Server::start().await;
    server.route(Method::GET, "/v1/agents/sessions/s1", 200, session("s1"));
    let jean = agent(&server, "jean");

    let (session, socket) = opened(&server, async move { jean.resume("s1").await }).await;

    assert_eq!(session.id(), "s1");
    assert_eq!(socket.path, "/v1/agents/sessions/s1/events");
    assert!(
        server
            .seen()
            .iter()
            .all(|seen| seen.path != "/v1/agents/sessions"),
        "a new session was opened"
    );
}

#[tokio::test]
async fn agent_yaml_names_the_harness_and_the_code_its_subagent_and_sandbox() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "agent.yaml",
        "name: jean\nharness: default\nsandbox: daytona\ngreeting:\n  text: Hello.\n  mode: variation\n",
    );
    let agent = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client())
        .harness(subagent_and_sandbox());

    agent.sync().await.unwrap();

    let body = server.request(Method::POST, "/v1/agents/sync").body;
    assert_eq!(body["harness"], "default");
    assert_eq!(body["subagent"], "openai/gpt-5.6");
    assert_eq!(body["sandbox"], "daytona");
    assert_eq!(
        body["greeting"],
        json!({"text": "Hello.", "mode": "variation"})
    );
    assert_ne!(body["hash"], agent.folder().unwrap().hash().as_str());
}

#[tokio::test]
async fn sync_sends_a_greeting_as_text_with_mode_variation() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "agent.yaml", "name: jean\ngreeting: Hello.\n");
    let agent = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client());

    agent.sync().await.unwrap();

    let body = server.request(Method::POST, "/v1/agents/sync").body;
    assert_eq!(
        body["greeting"],
        json!({"text": "Hello.", "mode": "variation"})
    );
}

#[tokio::test]
async fn a_config_naming_a_harness_this_sdk_does_not_list_still_reads() {
    // Harness and Sandbox list one value each today; a second one is still a value the spec
    // does not list yet.
    let server = Server::start().await;
    let mut stored = config("cfg-1", "docs");
    stored["harness"] = json!("deep");
    stored["sandbox"] = json!("firecracker");
    server.route(Method::GET, "/v1/agents/configs", 200, json!([stored]));

    let config = server
        .client()
        .agent("docs")
        .config()
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        config.harness,
        Some(types::Harness::Unlisted("deep".into()))
    );
    assert_eq!(
        config.sandbox,
        Some(types::Sandbox::Unlisted("firecracker".into()))
    );
}

#[tokio::test]
async fn an_agents_config_is_patched_with_only_what_was_set() {
    let server = Server::start().await;
    server.route(
        Method::GET,
        "/v1/agents/configs",
        200,
        json!([config("cfg-1", "docs")]),
    );
    server.route(
        Method::PATCH,
        "/v1/agents/configs/cfg-1",
        200,
        config("cfg-1", "docs"),
    );
    let docs = server.client().agent("docs");

    let patched = docs
        .update_config(&types::AgentConfigPatch {
            guardrail: Some("Be kind.".into()),
            visible_tools: Some(vec!["athena_*".into()]),
            ..Default::default()
        })
        .await
        .unwrap();
    let missing = server.client().agent("nobody");

    assert_eq!(patched.id, "cfg-1");
    assert_eq!(
        server
            .request(Method::PATCH, "/v1/agents/configs/cfg-1")
            .body,
        json!({"guardrail": "Be kind.", "visible_tools": ["athena_*"]})
    );
    assert!(matches!(
        missing.update_config(&Default::default()).await,
        Err(stream_agents::Error::Configuration(_))
    ));
}

#[tokio::test]
async fn a_review_guide_is_patched_and_read_back() {
    let server = Server::start().await;
    let guide = "Score how fast the refund was settled.";
    let mut reviewed = config("cfg-1", "docs");
    reviewed["review"] = json!({"instructions": guide});
    server.route(
        Method::GET,
        "/v1/agents/configs",
        200,
        json!([config("cfg-1", "docs")]),
    );
    server.route(Method::PATCH, "/v1/agents/configs/cfg-1", 200, reviewed);

    let patched = server
        .client()
        .agent("docs")
        .update_config(&types::AgentConfigPatch {
            review: Some(types::AgentReview {
                instructions: Some(guide.into()),
            }),
            ..Default::default()
        })
        .await
        .unwrap();

    assert_eq!(
        server
            .request(Method::PATCH, "/v1/agents/configs/cfg-1")
            .body,
        json!({"review": {"instructions": guide}})
    );
    assert_eq!(
        server.request(Method::GET, "/v1/agents/configs").query,
        "name=docs"
    );
    assert_eq!(
        patched
            .review
            .and_then(|review| review.instructions)
            .as_deref(),
        Some(guide)
    );
}

#[tokio::test]
async fn an_inbound_call_is_answered_by_opening_the_session_it_names_with_voice() {
    let server = Server::start().await;
    server.route(Method::POST, "/v1/agents/sessions", 201, session("s1"));
    let call = InboundCall {
        call_id: "s1".into(),
        call_type: "agent".into(),
        session_id: "s1".into(),
        called_number: "+15550100".into(),
        ..Default::default()
    };
    let support = agent(&server, "support");

    let (_session, _socket) = opened(&server, async move { support.answer(&call).await }).await;

    let sent = server.request(Method::POST, "/v1/agents/sessions").body;
    assert_eq!(
        (sent["id"].clone(), sent["start_voice"].clone()),
        (json!("s1"), json!(true))
    );
    assert_eq!(sent["phone"], json!({"number": "+15550100"}));
    assert!(sent.get("call_id").is_none());
    no_call_is_created(&server);
}

#[tokio::test]
async fn an_inbound_call_naming_no_session_is_refused() {
    let server = Server::start().await;

    let refused = agent(&server, "support")
        .answer(&InboundCall {
            call_id: "sip-1".into(),
            ..Default::default()
        })
        .await
        .unwrap_err();

    assert!(matches!(refused, stream_agents::Error::Configuration(_)));
    assert!(server.seen().is_empty());
}

#[tokio::test]
async fn waiting_for_a_call_attaches_the_number_and_answers_the_caller_handed_over() {
    let server = Server::start().await;
    server.route(
        Method::POST,
        "/v1/phone/numbers/%2B15550100/attach",
        200,
        json!({"route_id": "r1", "sip_uri": "sip:agent@example.com", "trunk_id": "t1"}),
    );
    server.route(Method::POST, "/v1/agents/sessions", 201, session("s7"));
    let support = agent(&server, "support");

    let waiting = tokio::spawn(async move { support.wait_for_call("+15550100").await });
    let mut worker = server.accept().await;
    assert_eq!(worker.path, "/v1/dispatch");
    assert_eq!(worker.query, "capacity=1&active=0&handles=call");
    worker
        .send(
            json!({"type": "call", "work_id": "work-1", "call_id": "s7", "call_type": "agent",
                     "session_id": "s7", "called_number": "+15550100"}),
        )
        .await;
    assert_eq!(
        worker.expect("done").await,
        json!({"type": "done", "work_id": "work-1"})
    );
    let mut conversation = server.accept().await;
    conversation
        .send(json!({"type": "heard", "text": "hello?"}))
        .await;
    let session = waiting.await.unwrap().unwrap();

    assert_eq!(session.id(), "s7");
    assert_eq!(
        server
            .request(Method::POST, "/v1/phone/numbers/%2B15550100/attach")
            .body,
        json!({})
    );
    let sent = server.request(Method::POST, "/v1/agents/sessions").body;
    assert_eq!(
        (sent["id"].clone(), sent["start_voice"].clone()),
        (json!("s7"), json!(true))
    );
    assert_eq!(sent["phone"], json!({"number": "+15550100"}));
}

#[tokio::test]
async fn a_message_is_replied_to_in_writing_as_the_agent_it_was_written_to() {
    let server = Server::start().await;
    server.route(Method::POST, "/v1/agents/sessions", 201, session("s1"));
    let message = InboundMessage {
        channel_id: "c1".into(),
        channel_type: "messaging".into(),
        agent_id: "support-bot".into(),
        ..Default::default()
    };
    let support = agent(&server, "support");

    let (_session, _socket) = opened(&server, async move { support.reply(&message).await }).await;

    let sent = server.request(Method::POST, "/v1/agents/sessions").body;
    assert!(sent.get("conversation_id").is_none());
    assert!(sent.get("incognito").is_none());
    assert!(sent.get("start_voice").is_none());
    assert_eq!(sent["agent_id"], "support-bot");
}

#[tokio::test]
async fn an_outbound_call_is_placed_then_its_session_joined_as_navigating() {
    let server = Server::start().await;
    server.route(
        Method::POST,
        "/v1/phone/calls",
        201,
        json!({"status": "ringing", "vendor_call_id": "vendor-9", "session_id": "s1"}),
    );
    server.route(Method::POST, "/v1/agents/sessions", 201, session("s1"));
    let seller = agent(&server, "seller").cost_tracking([("campaign", "spring")]);

    let (_session, _socket) = opened(&server, async move {
        seller.outbound_call("+15550100", "+15550199").await
    })
    .await;

    assert_eq!(
        server.request(Method::POST, "/v1/phone/calls").body,
        json!({"from": "+15550100", "to": "+15550199", "tags": {"campaign": "spring"}})
    );
    let sent = server.request(Method::POST, "/v1/agents/sessions").body;
    assert_eq!(sent["id"], "s1");
    assert_eq!(sent["start_voice"], true);
    assert_eq!(sent["navigating"], true);
    assert_eq!(
        sent["phone"],
        json!({"number": "+15550100", "vendor_call_id": "vendor-9"})
    );
    no_call_is_created(&server);
}

#[tokio::test]
async fn an_outbound_call_needs_both_numbers() {
    let server = Server::start().await;

    let refused = agent(&server, "seller")
        .outbound_call("", "+15550199")
        .await
        .unwrap_err();

    assert!(matches!(refused, stream_agents::Error::Configuration(_)));
    assert!(server.seen().is_empty());
}

#[tokio::test]
async fn a_monitoring_link_names_the_sessions_call() {
    let server = Server::start().await;
    let jean = agent(&server, "jean");
    server.route(Method::POST, "/v1/agents/sessions", 201, session("s1"));
    let client = server.client();
    let (session, _socket) = opened(&server, async move {
        Session::open(
            &client,
            Default::default(),
            Default::default(),
            Default::default(),
        )
        .await
    })
    .await;

    let link = jean.monitor_url(&session).unwrap();

    assert!(
        link.starts_with("https://example.com/demo/join/s1?"),
        "{link}"
    );
    assert!(link.contains("user_name=Monitor"), "{link}");
}

#[tokio::test]
async fn a_conversation_held_in_writing_has_no_call_to_monitor() {
    let server = Server::start().await;
    let jean = agent(&server, "jean");
    let mut written = session("s1");
    written["call_id"] = json!("");
    server.route(Method::POST, "/v1/agents/sessions", 201, written);
    let client = server.client();
    let (session, _socket) = opened(&server, async move {
        Session::open(
            &client,
            Default::default(),
            Default::default(),
            Default::default(),
        )
        .await
    })
    .await;

    assert!(!session.voice_started());
    assert!(matches!(
        jean.monitor_url(&session),
        Err(stream_agents::Error::Configuration(_))
    ));
}

fn jean(root: &Path) {
    write(
        root,
        "agent.yaml",
        "name: jean\nllm: openai/gpt-5.6\nsts: \"\"\ntags:\n  team: support\n",
    );
    write(root, "instructions.md", "You are Jean.\n");
    write(
        root,
        "skills/think.md",
        "---\ndescription: Work it out\ndeadline: 30s\n---\nReason it through.\n",
    );
    write(root, "knowledge/pricing.md", "# Pricing\n\nA penny.\n");
    write(
        root,
        "knowledge/urls.yaml",
        "- url: https://example.com/plans\n  title: Plans\n",
    );
}

fn synced(server: &Server) {
    server.route(
        Method::POST,
        "/v1/agents/sync",
        200,
        json!({"config": config("cfg-1", "jean"), "unchanged": false}),
    );
    server.route(
        Method::GET,
        "/v1/agents/configs",
        200,
        json!([config("cfg-1", "jean")]),
    );
}

#[tokio::test]
async fn a_directory_is_synced_once_and_then_only_read_back() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    jean(root.path());
    let agent = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client());

    let stored = agent.sync().await.unwrap();
    let again = agent.sync().await.unwrap();

    assert_eq!((stored.id.as_str(), again.id.as_str()), ("cfg-1", "cfg-1"));
    let body = server.request(Method::POST, "/v1/agents/sync").body;
    let hash = agent.folder().unwrap().hash();
    assert_eq!(
        body,
        json!({
            "name": "jean",
            "hash": hash,
            "instructions": "You are Jean.",
            "skills": [{"name": "think", "description": "Work it out", "instructions": "Reason it through.",
                        "capture_video": false, "deadline_ms": 30000, "config_id": ""}],
            "knowledge": [{"source": "pricing.md", "text": "# Pricing\n\nA penny.\n"}],
            "knowledge_urls": [{"url": "https://example.com/plans", "title": "Plans"}],
            "llm": "openai/gpt-5.6",
            "sts": "",
            "tags": {"team": "support"},
        })
    );
    assert_eq!(folder::read_stamp(root.path()), hash);
    let stamp: Value =
        serde_json::from_str(&std::fs::read_to_string(root.path().join(".agent_sync")).unwrap())
            .unwrap();
    assert!(stamp["synced_at"].as_str().unwrap().ends_with("+00:00"));
    assert_eq!(
        server.request(Method::GET, "/v1/agents/configs").query,
        "name=jean"
    );
}

#[tokio::test]
async fn an_agent_named_after_a_directory_syncs_that_directory() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    jean(root.path());
    let path = root.path().to_str().unwrap();
    let agent = Agent::new(path).client(server.client());

    agent.sync().await.unwrap();

    let body = server.request(Method::POST, "/v1/agents/sync").body;
    assert_eq!(
        (body["name"].as_str(), body["instructions"].as_str()),
        (Some(path), Some("You are Jean."))
    );
}

#[tokio::test]
async fn what_a_directory_leaves_to_dispatch_is_synced_as_written() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "agent.yaml",
        "name: jean\ndispatch:\n  text: enabled\n",
    );
    let agent = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client());

    agent.sync().await.unwrap();

    let body = server.request(Method::POST, "/v1/agents/sync").body;
    assert_eq!(body["dispatch"], json!({"text": "enabled"}));
    assert!(body.get("simulations").is_none());
    assert!(body.get("speed").is_none());
}

/// agent.yaml's floor_control goes as written, {} and a model the router does not know included,
/// and a file that names none sends none, so the stored choice stays.
#[tokio::test]
async fn the_floor_control_a_directory_declares_is_synced_as_written() {
    for (declared, want) in [
        (
            "floor_control:\n  model: stream/chorus-asr\n  max_wait_ms: 800\n",
            Some(json!({"model": "stream/chorus-asr", "max_wait_ms": 800})),
        ),
        (
            "floor_control: {model: stream/chorus-asr}\n",
            Some(json!({"model": "stream/chorus-asr"})),
        ),
        ("floor_control: {}\n", Some(json!({}))),
        (
            "floor_control:\n  model: other\n",
            Some(json!({"model": "other"})),
        ),
        ("floor_control:\n", None),
        ("llm: openai/gpt-5.6\n", None),
    ] {
        let server = Server::start().await;
        synced(&server);
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            "agent.yaml",
            &format!("name: jean\n{declared}"),
        );
        let agent = Agent::from_folder(root.path())
            .unwrap()
            .client(server.client());

        agent.sync().await.unwrap();

        let body = server.request(Method::POST, "/v1/agents/sync").body;
        assert_eq!(body.get("floor_control"), want.as_ref(), "{declared:?}");
    }
}

#[tokio::test]
async fn how_the_sandbox_is_built_and_what_it_may_reach_is_synced_as_written() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "agent.yaml",
        "name: jean\nsandbox: daytona\nsandbox_options:\n  setup: [pip install bpy==5.2.2]\n  timeout: 5m\n  memory_gb: 4\n  network: true\n  allowed_domains: [api.example.com]\n  network_allow_list: [10.0.0.0/8]\n",
    );
    let agent = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client());

    agent.sync().await.unwrap();

    let body = server.request(Method::POST, "/v1/agents/sync").body;
    assert_eq!(
        body["sandbox_options"],
        json!({
            "setup": ["pip install bpy==5.2.2"],
            "timeout_ms": 300000,
            "memory_gb": 4,
            "network": true,
            "allowed_domains": ["api.example.com"],
            "network_allow_list": ["10.0.0.0/8"],
        })
    );
}

#[tokio::test]
async fn a_directorys_simulations_and_page_schedules_are_synced_as_declared() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "agent.yaml", "name: jean\n");
    write(
        root.path(),
        "knowledge/urls.yaml",
        "- url: https://example.com/plans\n  refresh_hours: 24\n",
    );
    write(
        root.path(),
        "simulations/lunch.yaml",
        "- name: lunch\n  scenario: Order a club.\n  assertion: One club.\n  variations: 3\n",
    );
    let agent = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client());

    agent.sync().await.unwrap();

    let body = server.request(Method::POST, "/v1/agents/sync").body;
    assert_eq!(
        body["knowledge_urls"],
        json!([{"url": "https://example.com/plans", "refresh_hours": 24}])
    );
    assert_eq!(
        body["simulations"],
        json!([{"name": "lunch", "scenario": "Order a club.", "assertion": "One club.", "variations": 3}])
    );
}

#[tokio::test]
async fn a_skill_kept_as_a_folder_is_synced_with_its_files() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "agent.yaml", "name: jean\nsandbox: daytona\n");
    write(
        root.path(),
        "skills/pdf/SKILL.md",
        "---\ndescription: Fill PDF forms\n---\nFill the form.\n",
    );
    write(root.path(), "skills/pdf/reference/forms.md", "# Forms\n");
    write(
        root.path(),
        "skills/pdf/scripts/fill.py",
        "print('filled')\n",
    );
    let agent = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client());

    agent.sync().await.unwrap();

    assert_eq!(
        server.request(Method::POST, "/v1/agents/sync").body["skills"],
        json!([{"name": "pdf", "description": "Fill PDF forms", "instructions": "Fill the form.",
                "capture_video": false, "config_id": "",
                "files": {"reference/forms.md": "# Forms\n", "scripts/fill.py": "print('filled')\n"}}])
    );
}

#[tokio::test]
async fn an_empty_simulations_directory_is_synced_as_none_declared() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "agent.yaml", "name: jean\n");
    std::fs::create_dir(root.path().join("simulations")).unwrap();
    let agent = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client());

    agent.sync().await.unwrap();

    assert_eq!(
        server.request(Method::POST, "/v1/agents/sync").body["simulations"],
        json!([])
    );
}

#[tokio::test]
async fn cost_tracking_is_part_of_what_a_directory_is_synced_under() {
    let server = Server::start().await;
    synced(&server);
    let root = tempfile::tempdir().unwrap();
    jean(root.path());
    let agent = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client())
        .cost_tracking([("env", "production")]);

    agent.sync().await.unwrap();

    let body = server.request(Method::POST, "/v1/agents/sync").body;
    assert_ne!(body["hash"], agent.folder().unwrap().hash().as_str());
    assert_eq!(
        body["tags"],
        json!({"team": "support", "env": "production"})
    );
}

#[tokio::test]
async fn an_agent_read_from_a_directory_opens_its_sessions_on_the_stored_config_without_syncing() {
    let server = Server::start().await;
    synced(&server);
    server.route(Method::POST, "/v1/agents/sessions", 201, session("s1"));
    let root = tempfile::tempdir().unwrap();
    jean(root.path());
    let jean = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client())
        .stream(server.stream());

    let (_session, _socket) = opened(&server, async move { jean.join().await }).await;

    let order: Vec<_> = server
        .seen()
        .into_iter()
        .map(|seen| seen.path)
        .filter(|path| path.starts_with("/v1"))
        .collect();
    assert_eq!(order, ["/v1/agents/sessions"]);
    let sent = server.request(Method::POST, "/v1/agents/sessions").body;
    assert_eq!(sent["agent"], "jean");
    assert!(sent.get("instructions").is_none());
}

#[tokio::test]
async fn a_session_for_an_agent_never_synced_says_to_sync_it() {
    let server = Server::start().await;
    server.route(
        Method::POST,
        "/v1/agents/sessions",
        404,
        refusal("not_found", "not_found", "there is no agent called support"),
    );

    let refused = agent(&server, "support").chat().await.unwrap_err();

    assert_eq!(
        refused.to_string(),
        "createSession: 404: there is no agent called support; store it with agent.sync() first"
    );
}

#[tokio::test]
async fn an_agent_spelled_out_in_code_is_stored_by_name() {
    let server = Server::start().await;
    server.route(Method::GET, "/v1/agents/skills", 200, json!([{"id": "sk-1", "config_id": "", "name": "think", "description": "d",
        "instructions": "i", "created_at": "2026-09-24T10:00:00Z", "updated_at": "2026-09-24T10:00:00Z"}]));
    server.route(Method::PUT, "/v1/agents/skills/sk-1", 200, json!({"id": "sk-1", "config_id": "", "name": "think", "description": "d",
        "instructions": "i", "created_at": "2026-09-24T10:00:00Z", "updated_at": "2026-09-24T10:00:00Z"}));
    server.route(Method::GET, "/v1/agents/configs", 200, json!([]));
    server.route(
        Method::POST,
        "/v1/agents/configs",
        201,
        config("cfg-2", "Ada"),
    );
    let mut harness = subagent_and_sandbox();
    harness.name = Some(types::Harness::Default);
    harness
        .skills
        .push(Skill::new("think", "Work it out", "Reason."));
    let ada = Agent::named("Ada")
        .client(server.client())
        .instructions("You are Ada.")
        .harness(harness);

    let stored = ada.sync().await.unwrap();

    assert_eq!(stored.id, "cfg-2");
    assert_eq!(
        server.request(Method::PUT, "/v1/agents/skills/sk-1").body["instructions"],
        "Reason."
    );
    assert_eq!(
        server.request(Method::POST, "/v1/agents/configs").body,
        json!({"name": "Ada", "instructions": "You are Ada.", "skills": ["think"], "harness": "default",
               "subagent": "openai/gpt-5.6", "sandbox": "daytona"})
    );
}

fn page(state: &str, passages: i64) -> Value {
    json!({"id": "page-1", "url": "https://example.com/plans", "namespace": "jean", "state": state, "passages": passages,
           "created_at": "2026-09-24T10:00:00Z", "updated_at": "2026-09-24T10:00:00Z"})
}

#[tokio::test]
async fn a_page_is_added_to_the_agents_knowledge_and_waited_for() {
    let server = Server::start().await;
    server.route(
        Method::POST,
        "/v1/agents/knowledge/urls",
        201,
        page("pending", 0),
    );
    server.route(
        Method::GET,
        "/v1/agents/knowledge/urls/page-1",
        200,
        page("pending", 0),
    );
    server.route(
        Method::GET,
        "/v1/agents/knowledge/urls/page-1",
        200,
        page("indexed", 12),
    );

    let knowledge = agent(&server, "jean").knowledge().unwrap();
    let read = knowledge
        .add_url("https://example.com/plans", "Plans", "", Some(24))
        .await
        .unwrap();

    assert_eq!(read.state, types::KnowledgeUrlState::Indexed);
    assert_eq!(read.passages, 12);
    assert_eq!(
        server
            .request(Method::POST, "/v1/agents/knowledge/urls")
            .body,
        json!({"namespace": "jean", "url": "https://example.com/plans", "title": "Plans", "refresh_hours": 24})
    );
    assert_eq!(
        server
            .requests(Method::GET, "/v1/agents/knowledge/urls/page-1")
            .len(),
        2
    );
}

#[test]
fn a_knowledge_base_belongs_to_a_stored_config() {
    assert!(Agent::named("adhoc").knowledge().is_err());
}

#[test]
fn a_name_becomes_something_a_call_can_be_joined_under() {
    assert_eq!(stream_agents::user_id_of("Jean Luc!"), "jean-luc");
    assert_eq!(stream_agents::user_id_of("¡!"), "vision-agent");
}

async fn synced_connectors(server: &Server, declaration: &str) -> stream_agents::Result<Value> {
    synced(server);
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "agent.yaml", declaration);
    Agent::from_folder(root.path())
        .unwrap()
        .client(server.client())
        .sync()
        .await?;
    Ok(server.request(Method::POST, "/v1/agents/sync").body)
}

fn binding(name: &str, connector: &str, patterns: Value, connection: Value) -> Value {
    json!({
        "name": name,
        "connector_id": connector,
        "tools": [],
        "tool_patterns": patterns,
        "connection": connection,
    })
}

#[tokio::test]
async fn a_connector_named_alone_is_a_session_binding_to_every_tool() {
    let server = Server::start().await;

    let body = synced_connectors(&server, "name: jean\nconnectors:\n  - github\n")
        .await
        .unwrap();

    assert_eq!(
        body["connectors"],
        json!([binding(
            "github",
            "github",
            json!(["*"]),
            json!({"type": "session"})
        )])
    );
    assert!(
        server
            .requests(Method::GET, "/v1/agents/connections")
            .is_empty()
    );
}

/// `connection: user` is a user connection, sent as an entry with no connection is. Only the
/// hash tells the two bodies apart: it is taken over agent.yaml as written.
#[tokio::test]
async fn connection_user_sends_the_binding_no_connection_sends() {
    let said_server = Server::start().await;
    let unset_server = Server::start().await;

    let mut said = synced_connectors(
        &said_server,
        "name: jean\nconnectors:\n  - name: github\n    connection: user\n    required: true\n",
    )
    .await
    .unwrap();
    let mut unset = synced_connectors(
        &unset_server,
        "name: jean\nconnectors:\n  - name: github\n    required: true\n",
    )
    .await
    .unwrap();

    let mut github = binding("github", "github", json!(["*"]), json!({"type": "session"}));
    github["required"] = json!(true);
    assert_eq!(said["connectors"], json!([github]));
    said.as_object_mut().unwrap().remove("hash");
    unset.as_object_mut().unwrap().remove("hash");
    assert_eq!(said, unset);
    assert!(
        said_server
            .requests(Method::GET, "/v1/agents/connections")
            .is_empty()
    );
}

#[tokio::test]
async fn a_connector_mapping_defaults_its_connector_to_its_name_and_sends_tools_as_written() {
    let server = Server::start().await;

    let body = synced_connectors(
        &server,
        "name: jean
connectors:
  - name: issues
    connector: linear
    tools: [search, create_*]
    required: true
  - name: slack
  - name: notes
    tools:
",
    )
    .await
    .unwrap();

    let session = json!({"type": "session"});
    let mut issues = binding(
        "issues",
        "linear",
        json!(["search", "create_*"]),
        session.clone(),
    );
    issues["required"] = json!(true);
    assert_eq!(
        body["connectors"],
        json!([
            issues,
            binding("slack", "slack", json!(["*"]), session.clone()),
            binding("notes", "notes", json!(["*"]), session),
        ])
    );
}

#[tokio::test]
async fn a_connection_named_by_id_is_fixed_and_wins_over_a_label_spelt_the_same() {
    let server = Server::start().await;
    server.route(
        Method::GET,
        "/v1/agents/connections",
        200,
        connections(
            vec![
                connection("conn_a", "github", Some("conn_b")),
                connection("conn_b", "github", None),
            ],
            None,
        ),
    );

    let body = synced_connectors(
        &server,
        "connectors:\n  - name: github\n    connection: conn_b\n",
    )
    .await
    .unwrap();

    assert_eq!(
        body["connectors"],
        json!([binding(
            "github",
            "github",
            json!(["*"]),
            json!({"type": "fixed", "connection_id": "conn_b"})
        )])
    );
    let listed = server.request(Method::GET, "/v1/agents/connections");
    assert_eq!(listed.query, "owner_type=app&connector_id=github");
}

#[tokio::test]
async fn a_connection_named_by_its_only_label_is_fixed_to_its_id() {
    let server = Server::start().await;
    server.route(
        Method::GET,
        "/v1/agents/connections",
        200,
        connections(
            vec![
                connection("conn_a", "linear", Some("personal")),
                connection("conn_b", "linear", Some("work")),
            ],
            None,
        ),
    );

    let body = synced_connectors(
        &server,
        "connectors:\n  - name: issues\n    connector: linear\n    connection: work\n",
    )
    .await
    .unwrap();

    assert_eq!(
        body["connectors"][0]["connection"],
        json!({"type": "fixed", "connection_id": "conn_b"})
    );
    let listed = server.request(Method::GET, "/v1/agents/connections");
    assert_eq!(listed.query, "owner_type=app&connector_id=linear");
}

#[tokio::test]
async fn every_page_of_connections_is_read_before_an_id_or_a_label_is_chosen() {
    let server = Server::start().await;
    let page = |cursor: Option<&str>| match cursor {
        None => connections(
            vec![connection("conn_a", "github", Some("conn_b"))],
            Some("c2"),
        ),
        Some(_) => connections(vec![connection("conn_b", "github", None)], None),
    };
    server.route(Method::GET, "/v1/agents/connections", 200, page(None));
    server.route(Method::GET, "/v1/agents/connections", 200, page(Some("c2")));

    let body = synced_connectors(
        &server,
        "connectors:\n  - name: github\n    connection: conn_b\n",
    )
    .await
    .unwrap();

    assert_eq!(
        body["connectors"][0]["connection"],
        json!({"type": "fixed", "connection_id": "conn_b"})
    );
    let listed = server.requests(Method::GET, "/v1/agents/connections");
    assert_eq!(listed.len(), 2);
    assert!(listed[1].query.contains("cursor=c2"), "{}", listed[1].query);
}

#[tokio::test]
async fn a_connection_no_one_or_two_labels_name_is_refused_before_anything_is_synced() {
    for (items, wording) in [
        (
            vec![connection("conn_a", "github", Some("personal"))],
            "connector \"github\": no app connection with id or label \"work\"",
        ),
        (
            vec![
                connection("conn_a", "github", Some("work")),
                connection("conn_b", "github", Some("work")),
            ],
            "connector \"github\": \"work\" matches 2 app connections",
        ),
    ] {
        let server = Server::start().await;
        server.route(
            Method::GET,
            "/v1/agents/connections",
            200,
            connections(items, None),
        );
        synced(&server);
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            "agent.yaml",
            "connectors:\n  - name: github\n    connection: work\n",
        );

        let error = Agent::from_folder(root.path())
            .unwrap()
            .client(server.client())
            .sync()
            .await
            .unwrap_err();

        assert_eq!(error.to_string(), wording);
        assert!(server.requests(Method::POST, "/v1/agents/sync").is_empty());
    }
}

#[tokio::test]
async fn leaving_connectors_out_sends_none_and_keeps_the_stored_bindings() {
    let server = Server::start().await;

    let body = synced_connectors(&server, "name: jean\nllm: openai/gpt-5.6\n")
        .await
        .unwrap();

    assert!(
        body.get("connectors").is_none(),
        "connectors went as {body}"
    );
    assert!(
        server
            .requests(Method::GET, "/v1/agents/connections")
            .is_empty()
    );
}

#[tokio::test]
async fn an_empty_connectors_list_is_sent_as_an_empty_list() {
    let server = Server::start().await;

    let body = synced_connectors(&server, "name: jean\nconnectors: []\n")
        .await
        .unwrap();

    assert_eq!(body["connectors"], json!([]));
}

#[tokio::test]
async fn tool_groups_in_agent_yaml_are_sent_on_sync() {
    let server = Server::start().await;

    let body = synced_connectors(
        &server,
        "name: jean\ntools:\n  - name: orders\n    tools: [lookup_order]\n  - name: billing\n    loading: summary\n    output_retention: 30d\n    tools: [refund, invoice]\n",
    )
    .await
    .unwrap();

    assert_eq!(
        body["tools"],
        json!([
            {"name": "orders", "tools": ["lookup_order"]},
            {"name": "billing", "loading": "summary", "output_retention": "30d", "tools": ["refund", "invoice"]},
        ])
    );
}

#[tokio::test]
async fn tool_definitions_are_sent_on_sync_with_their_schema_as_written() {
    let server = Server::start().await;

    let body = synced_connectors(
        &server,
        r#"name: jean
tools:
  - name: device
    loading: summary
    tools: [get_location, list_events]
    definitions:
      - name: get_location
        description: Where the person is, as a city.
        display_title: Checking your location
        parameters:
          type: object
          properties:
            purpose:
              type: string
              description: Why the location is needed.
            accuracy: {type: integer, minimum: 1}
          required: [purpose]
          additionalProperties: false
        approval:
          title: Share your location?
          message: Only your city is shared.
          reason_argument: purpose
          allow_title: Share
          decline_title: Not now
      - {name: list_events, description: The person's events for a day.}
"#,
    )
    .await
    .unwrap();

    assert_eq!(
        body["tools"],
        json!([{"name": "device", "loading": "summary", "tools": ["get_location", "list_events"], "definitions": [
            {"approval": {"allow_title": "Share", "decline_title": "Not now", "message": "Only your city is shared.", "reason_argument": "purpose", "title": "Share your location?"},
             "description": "Where the person is, as a city.", "display_title": "Checking your location", "name": "get_location",
             "parameters": {"additionalProperties": false, "properties": {"accuracy": {"minimum": 1, "type": "integer"}, "purpose": {"description": "Why the location is needed.", "type": "string"}}, "required": ["purpose"], "type": "object"}},
            {"description": "The person's events for a day.", "name": "list_events"},
        ]}])
    );
}

/// The serialization of the generated types leaves out an empty parameters object. It writes a
/// missing description and a missing approval title as empty text. The Go SDK does the same. The
/// router refuses an empty description and an empty approval title.
#[tokio::test]
async fn an_empty_parameters_object_and_an_empty_approval_are_sent_in_the_generated_form() {
    let server = Server::start().await;

    let body = synced_connectors(
        &server,
        "name: jean\ntools:\n  - name: device\n    tools: [get_location]\n    definitions:\n      - {name: get_location, description: Where the person is., parameters: {}}\n      - {name: list_events, approval: {}}\n",
    )
    .await
    .unwrap();

    assert_eq!(
        body["tools"][0]["definitions"],
        json!([
            {"name": "get_location", "description": "Where the person is."},
            {"name": "list_events", "description": "", "approval": {"title": ""}},
        ])
    );
}

#[tokio::test]
async fn leaving_tools_out_sends_no_tool_groups() {
    for declaration in ["name: jean\n", "name: jean\ntools:\n"] {
        let server = Server::start().await;

        let body = synced_connectors(&server, declaration).await.unwrap();

        assert!(
            body.get("tools").is_none(),
            "{declaration:?}: tools went as {body}"
        );
    }
}

#[tokio::test]
async fn an_empty_tools_list_is_sent_as_an_empty_list() {
    let server = Server::start().await;

    let body = synced_connectors(&server, "name: jean\ntools: []\n")
        .await
        .unwrap();

    assert_eq!(body["tools"], json!([]));
}

#[tokio::test]
async fn a_null_connectors_value_sends_none_and_keeps_the_stored_bindings() {
    let server = Server::start().await;

    let body = synced_connectors(&server, "name: jean\nconnectors:\n")
        .await
        .unwrap();

    assert!(
        body.get("connectors").is_none(),
        "connectors went as {body}"
    );
    assert!(
        server
            .requests(Method::GET, "/v1/agents/connections")
            .is_empty()
    );
}

#[tokio::test]
async fn a_repeated_next_cursor_stops_after_exactly_two_list_calls() {
    let server = Server::start().await;
    // Always replies with next_cursor "c1", even when the request already carries cursor "c1".
    server.route(
        Method::GET,
        "/v1/agents/connections",
        200,
        connections(vec![connection("conn_a", "github", None)], Some("c1")),
    );
    synced(&server);

    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "agent.yaml",
        "name: jean\nconnectors:\n  - name: github\n    connection: conn_a\n",
    );
    tokio::time::timeout(
        Duration::from_secs(5),
        Agent::from_folder(root.path())
            .unwrap()
            .client(server.client())
            .sync(),
    )
    .await
    .expect("sync timed out — repeated-cursor guard is missing")
    .unwrap();

    assert_eq!(
        server.requests(Method::GET, "/v1/agents/connections").len(),
        2,
        "the repeated-cursor guard should stop after the cursor is seen a second time"
    );
}

#[tokio::test]
async fn a_failing_connections_list_is_wrapped_with_the_connector_name() {
    let server = Server::start().await;
    server.route(
        Method::GET,
        "/v1/agents/connections",
        422,
        refusal("validation_failed", "validation_failed", "bad request"),
    );
    synced(&server);

    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "agent.yaml",
        "name: jean\nconnectors:\n  - name: github\n    connection: conn_a\n",
    );
    let error = Agent::from_folder(root.path())
        .unwrap()
        .client(server.client())
        .sync()
        .await
        .unwrap_err();

    assert!(
        error
            .to_string()
            .contains("connector \"github\": listing connections:"),
        "unexpected error: {error}"
    );
}

#[tokio::test]
async fn a_folder_naming_plugins_is_refused_and_one_naming_none_syncs() {
    for key in ["plugins", "plugin_events"] {
        let root = tempfile::tempdir().unwrap();
        write(
            root.path(),
            "agent.yaml",
            &format!("name: jean\n{key}: [sentry]\n"),
        );

        let error = Agent::from_folder(root.path()).err().unwrap().to_string();

        assert!(
            error.contains(&format!(
                "{key} is no longer read: plugins were replaced by connectors, so name the provider under connectors"
            )) && error.contains("agent.yaml"),
            "unexpected error: {error}"
        );
    }

    // An empty or null key was never sent: the file syncs without it, as it did.
    for declaration in ["plugins: []\n", "plugins:\n", "plugin_events: []\n"] {
        let server = Server::start().await;
        let body = synced_connectors(&server, &format!("name: jean\n{declaration}"))
            .await
            .unwrap();

        assert!(body.get("plugins").is_none(), "{declaration:?}: {body}");
        assert!(
            body.get("plugin_events").is_none(),
            "{declaration:?}: {body}"
        );
    }
}

#[tokio::test]
async fn agents_are_synced_as_written_an_empty_list_included_and_none_when_omitted() {
    let server = Server::start().await;
    let body = synced_connectors(
        &server,
        "name: jean\nmode: text\nagents:\n  - config: billing\n    tool: ask_billing\n    description: Answers questions about invoices.\n    timeout_ms: 60000\n    max_tool_rounds: 4\n  - config: returns\n    tool: ask_returns\n    timeout_ms: 0\n    max_tool_rounds: -1\n",
    )
    .await
    .unwrap();

    assert_eq!(
        body["agents"],
        json!([
            {
                "config": "billing",
                "tool": "ask_billing",
                "description": "Answers questions about invoices.",
                "timeout_ms": 60_000,
                "max_tool_rounds": 4
            },
            {
                "config": "returns",
                "tool": "ask_returns",
                "timeout_ms": 0,
                "max_tool_rounds": -1
            }
        ])
    );

    let server = Server::start().await;
    let emptied = synced_connectors(&server, "name: jean\nagents: []\n")
        .await
        .unwrap();
    assert_eq!(emptied["agents"], json!([]));

    for declaration in ["", "llm: llm-fast\n", "agents:\n", "agents: null\n"] {
        let server = Server::start().await;
        let silent = synced_connectors(&server, &format!("name: jean\n{declaration}"))
            .await
            .unwrap();
        assert!(silent.get("agents").is_none(), "{declaration:?}: {silent}");
    }
}
