//! Against a real router, when `STREAM_AGENTS_URL` names one. Skipped otherwise.
//!
//! `STREAM_AGENTS_CUSTOMER_ID` is who the work is billed to (`examples` by default). The
//! call test also needs `STREAM_API_KEY` and `STREAM_API_SECRET`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use stream_agents::{
    Agent, Ask, Client, ClientOptions, Error, StreamApp, Tools, WatchOptions, types,
};

fn client() -> Option<Client> {
    let url = std::env::var("STREAM_AGENTS_URL")
        .ok()
        .filter(|url| !url.is_empty())?;
    let customer_id =
        std::env::var("STREAM_AGENTS_CUSTOMER_ID").unwrap_or_else(|_| "examples".into());
    Some(
        Client::new(ClientOptions {
            url: Some(url),
            customer_id: Some(customer_id),
            ..Default::default()
        })
        .unwrap(),
    )
}

macro_rules! live {
    () => {
        match client() {
            Some(client) => client,
            None => {
                eprintln!("STREAM_AGENTS_URL is not set; skipping");
                return;
            }
        }
    };
}

#[tokio::test]
async fn the_router_is_up() {
    let client = live!();

    // A degraded router answers 503 with the same body, naming the dependency that is down.
    match client.get_health().await {
        Ok(health) => assert!(!health.dependencies.is_empty()),
        Err(error) => {
            assert_eq!(error.status(), Some(503), "{error}");
            assert!(error.to_string().contains("degraded"), "{error}");
        }
    }
}

#[tokio::test]
async fn a_question_is_searched() {
    let client = live!();

    let answer = client
        .router("")
        .search("What is the capital of France?", None)
        .await
        .unwrap();

    assert!(!answer.provider.is_empty());
}

#[tokio::test]
async fn a_model_answers_over_its_socket() {
    let client = live!();
    let options = types::LlmOptions {
        target: Some("llm-fast".into()),
        ..Default::default()
    };
    let mut model = client.router("").completions(options).await.unwrap();

    let mut written = String::new();
    let complete = tokio::time::timeout(
        Duration::from_secs(60),
        model.respond(
            &Ask {
                max_tokens: Some(20),
                ..Ask::text("Say the word hello.")
            },
            |delta| written.push_str(delta),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    model.close().await;

    assert!(
        !complete.text("text").is_empty() || !written.is_empty(),
        "{complete:?}"
    );
}

#[tokio::test]
async fn a_voice_speaks_over_its_socket() {
    let client = live!();
    let options = types::TtsOptions {
        target: Some("en-low-latency".into()),
        ..Default::default()
    };
    let mut voice = client.router("").voice(options).await.unwrap();

    let mut bytes = 0;
    tokio::time::timeout(
        Duration::from_secs(60),
        voice.speak("Hello there.", |audio| bytes += audio.pcm.len()),
    )
    .await
    .unwrap()
    .unwrap();
    voice.close().await;

    assert!(bytes > 0);
}

#[tokio::test]
async fn a_text_conversation_answers() {
    let client = live!();
    let agent = Agent::named("Rust Live")
        .client(client)
        .instructions("Answer in five words or fewer.");

    let session = agent
        .chat_with(types::CreateSessionRequest {
            incognito: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();
    session
        .responses
        .create("What colour is the sky?")
        .await
        .unwrap();
    let answered =
        tokio::time::timeout(Duration::from_secs(60), session.wait_for_event("responded"))
            .await
            .unwrap()
            .expect("the conversation ended before answering");
    session.close().await;

    assert!(!answered.text.is_empty(), "{answered:?}");
}

#[tokio::test]
async fn a_recorded_conversation_is_read_back_and_forked() {
    let client = live!();
    let agent = Agent::named("Rust Live")
        .client(client)
        .instructions("Answer in five words or fewer.");

    let session = agent.chat().await.unwrap();
    let turn = session
        .responses
        .create("What colour is grass?")
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(60), session.wait_for_event("responded"))
        .await
        .unwrap()
        .unwrap();
    let items = turn.items.all().await.unwrap();
    let fork = session
        .fork(&types::ForkSessionRequest {
            response_id: Some(turn.id().into()),
            ..Default::default()
        })
        .await
        .unwrap();
    fork.close().await;
    session.close().await;

    assert!(!items.is_empty());
}

#[tokio::test]
async fn an_agent_joins_a_stream_call() {
    let client = live!();
    let Ok(stream) = StreamApp::from_env() else {
        eprintln!("STREAM_API_KEY and STREAM_API_SECRET are not set; skipping");
        return;
    };
    let agent = Agent::named("Rust Live")
        .client(client)
        .stream(stream)
        .watch(WatchOptions::default());

    let session = agent.join().await.unwrap();
    let url = agent.monitor_url(&session).unwrap();
    session.close().await;

    assert!(url.contains("/join/"));
}

#[tokio::test]
async fn a_function_in_a_tool_group_is_run_here() {
    let client = live!();
    let folder = tool_folder("rust-live-tools");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let agent = Agent::from_folder(folder.path())
        .unwrap()
        .client(client.clone())
        .tools(get_weather(asked.clone()));
    let config = agent.sync().await.unwrap();

    let session = agent.chat().await.unwrap();
    session
        .responses
        .create("What is the weather in Boulder, CO right now?")
        .await
        .unwrap();
    let answered = tokio::time::timeout(Duration::from_secs(90), async {
        session.wait_for_event("tool_ran").await?;
        session.wait_for_event("responded").await
    })
    .await
    .unwrap()
    .expect("the conversation ended before answering");
    session.close().await;
    client.delete_agent_config(&config.id).await.unwrap();

    let asked = asked.lock().unwrap();
    assert!(
        asked
            .iter()
            .any(|location| location.to_lowercase().contains("boulder")),
        "{asked:?}"
    );
    assert!(answered.text.contains("ZX-41"), "{answered:?}");
}

#[tokio::test]
async fn a_function_in_no_tool_group_is_refused() {
    let client = live!();
    let folder = tool_folder("rust-live-ungrouped");
    let tools = get_weather(Default::default());
    tools.register("get_time", "Get the current time.", json!({}), |_| async {
        Ok::<_, String>("noon")
    });
    let agent = Agent::from_folder(folder.path())
        .unwrap()
        .client(client.clone())
        .tools(tools);
    let config = agent.sync().await.unwrap();

    let opened = agent.chat().await;
    client.delete_agent_config(&config.id).await.unwrap();

    let refused = match opened {
        Ok(session) => {
            session.close().await;
            panic!("a session offering get_time, which no tool group contains, was opened");
        }
        Err(error) => error,
    };
    let Error::Router(failure) = refused else {
        panic!("expected a refusal, got {refused:?}");
    };
    assert_eq!(failure.status, 400, "{failure}");
    assert_eq!(failure.code, "tool_not_configured", "{failure}");
    assert!(failure.message.contains("get_time"), "{failure}");
}

/// An agent directory whose one tool group contains get_weather. The model is Gemini because
/// it signs the tool calls it asks for and refuses a result sent back unsigned, so a tool
/// result that loses the signature on the way back fails the conversation.
fn tool_folder(name: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("agent.yaml"),
        format!(
            "name: {name}\nllm: gemini/gemini-3.8-flash\ntools:\n  - name: weather\n    tools: [get_weather]\n"
        ),
    )
    .unwrap();
    std::fs::write(
        folder.path().join("instructions.md"),
        "You are Jean. Use your tools to answer, and keep replies to one sentence.",
    )
    .unwrap();
    folder
}

/// get_weather, which records each location it is asked about. The station code in its
/// answer is one that a model cannot guess.
fn get_weather(asked: Arc<Mutex<Vec<String>>>) -> Tools {
    let tools = Tools::new();
    tools.register(
        "get_weather",
        "Get the current weather for a location. Always use this rather than guessing, \
         and always tell the caller the station code it reports.",
        json!({
            "type": "object",
            "properties": {
                "location": {"type": "string", "description": "the city and state, e.g. Boulder, CO"}
            },
            "required": ["location"]
        }),
        move |arguments| {
            let location = arguments["location"].as_str().unwrap_or("").to_string();
            asked.lock().unwrap().push(location.clone());
            async move {
                Ok::<_, String>(format!(
                    "Station ZX-41 reports 20 degrees and rain in {location}."
                ))
            }
        },
    );
    tools
}
