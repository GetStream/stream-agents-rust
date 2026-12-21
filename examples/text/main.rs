//! A text agent that replies to your questions in the terminal.
//!
//! Type a question. Then press Enter. Jean replies in text, and uses `get_weather` when you
//! ask about the weather. Press Ctrl-D to quit.
//!
//! ```bash
//! export STREAM_API_KEY=... STREAM_API_SECRET=...
//! cd examples/text
//! cargo run --example text
//! ```
//!
//! Run the example from this directory. When the example runs `agent.sync()`, the SDK reads
//! the agent from `agents/jean`. To use a self-hosted router, set `STREAM_ACCELERATION_URL`
//! and `STREAM_ACCELERATION_CUSTOMER_ID`.

use std::io::Write;

use serde::Deserialize;
use stream_agents::schemars::JsonSchema;
use stream_agents::{Agent, Session, Tools};

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "stream_agents::schemars")]
struct GetWeather {
    /// The city and state, for example Boulder, CO.
    location: String,
}

/// Returns each line that you type, until you press Ctrl-D. Blank lines are skipped.
fn read_questions() -> impl Iterator<Item = String> {
    std::io::stdin()
        .lines()
        .map_while(Result::ok)
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
}

/// Sends the question to the agent and prints each part of the reply when the part arrives.
async fn ask(session: &Session, question: &str) -> stream_agents::Result<()> {
    let reply = session.responses.create(question).await?;
    let mut events = reply.events()?;
    // A reply can have more than one step, for example text before a tool runs and text
    // after it. Each step ends with a `responded` event. Print a newline after each step.
    // If a step has no `response_delta` events, the `responded` event contains the full
    // text of the step.
    let mut step_has_parts = false;
    while let Some(event) = events.next().await {
        let event = match event {
            Ok(event) => event,
            Err(error) => {
                if step_has_parts {
                    println!();
                }
                return Err(error);
            }
        };
        match event.kind.as_str() {
            "response_delta" if !event.text.is_empty() => {
                print!("{}", event.text);
                std::io::stdout().flush().ok();
                step_has_parts = true;
            }
            "responded" => {
                if !step_has_parts {
                    print!("{}", event.text);
                }
                if step_has_parts || !event.text.is_empty() {
                    println!();
                }
                step_has_parts = false;
            }
            _ => {}
        }
    }
    // A reply can end without a `responded` event, for example when Stream stops the reply.
    // Print a newline, so that the next reply starts on a new line.
    if step_has_parts {
        println!();
    }
    Ok(())
}

#[tokio::main]
async fn main() -> stream_agents::Result<()> {
    // Register get_weather so that the LLM can use it. The tool runs in this process.
    // Stream accepts only a tool that is in a tool group. In agent.yaml, the tool group
    // `weather` contains get_weather.
    let tools = Tools::new();
    tools.register_typed(
        "get_weather",
        "Get the current weather for a location",
        async |weather: GetWeather| {
            Ok::<_, String>(format!(
                "It is 20 degrees and sunny in {}.",
                weather.location
            ))
        },
    );

    // Jean runs on Stream. `llm` selects the LLM for this conversation. Stream adds the
    // label customer_id=123 to the cost of each request. Jean recalls only the memories
    // of the user 123.
    let agent = Agent::new("jean")
        .instructions("You are Jean, a friendly assistant. Keep answers to a sentence or two.")
        .llm("llm-fast")
        .cost_tracking([("customer_id", "123")])
        .memory_filter([("user_id", "123")])
        .tools(tools);

    // Upload agents/jean to Stream. Jean then uses the tool group and the subagent from
    // agents/jean in this conversation. If the files are the same as they were at the last
    // sync, the SDK sends no data to Stream.
    agent.sync().await?;

    // Start a text conversation. Jean does not join a call. `within` ends the conversation
    // when the closure returns.
    agent
        .chat()
        .await?
        .within(async |session| {
            println!("Ask Jean something. Press Ctrl-D to quit.");
            for question in read_questions() {
                if let Err(error) = ask(session, &question).await {
                    eprintln!("error: {error}");
                }
            }
            Ok(())
        })
        .await
}
