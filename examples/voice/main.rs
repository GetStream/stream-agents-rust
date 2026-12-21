//! A voice agent that talks with you on a Stream call in your browser.
//!
//! Jean joins a new call. The example prints a link to the call. Open the link. Then talk to
//! Jean. Ask about the weather to see Jean use `get_weather`. Press Ctrl-C to end the call.
//!
//! Stream runs speech-to-text, the LLM and text-to-speech. Only the tool runs in this
//! process. The example prints the conversation to stdout.
//!
//! ```bash
//! export STREAM_API_KEY=... STREAM_API_SECRET=...
//! cd examples/voice
//! cargo run --example voice
//! ```
//!
//! Run the example from this directory. When the example runs `agent.sync()`, the SDK reads
//! the agent from `agents/jean`. To use a self-hosted router, also set
//! `STREAM_ACCELERATION_URL` and `STREAM_ACCELERATION_CUSTOMER_ID`. In both cases, set
//! `STREAM_API_KEY` and `STREAM_API_SECRET`. The example uses them to create the link.

use serde::Deserialize;
use stream_agents::schemars::JsonSchema;
use stream_agents::{Agent, Tools, types};

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "stream_agents::schemars")]
struct GetWeather {
    /// The city and state, for example Boulder, CO.
    location: String,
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

    // Stream runs the speech-to-text model, the LLM and the text-to-speech model. When
    // Jean joins the call, Jean says the greeting.
    let agent = Agent::new("jean")
        .instructions(
            "You are Jean, a voice assistant. Be brief and warm, and answer in one or two sentences.",
        )
        .pipeline(types::CreateSessionRequest {
            stt: Some("deepgram/flux-general-en".into()),
            tts: Some("cartesia/sonic-preview".into()),
            llm: Some("gemini/gemini-3.8-flash".into()),
            greeting: Some(types::Greeting {
                text: "Hey, I'm Jean. What can I do for you?".into(),
                ..Default::default()
            }),
            ..Default::default()
        })
        .tools(tools);

    // Upload agents/jean to Stream. Jean then uses the tool group and the subagent from
    // agents/jean on this call. If the files are the same as they were at the last sync,
    // the SDK sends no data to Stream.
    agent.sync().await?;

    // Create a new call and make Jean join it. `within` ends the call when the closure
    // returns.
    println!("Jean joins a new Stream call.");
    agent
        .join()
        .await?
        .within(async |session| {
            // The link contains a user token. Do not write the link to logs.
            match agent.monitor_url(session) {
                Ok(link) => {
                    println!();
                    println!("  Open this link to talk to Jean:");
                    println!("  {link}");
                    println!();
                }
                Err(error) => eprintln!("error: {error}"),
            }

            // Print a line when a person joins the call or speaks. Print a line when Jean
            // replies or a tool runs. Print each error to stderr. Stop at the end of the call
            // or when you press Ctrl-C.
            tokio::select! {
                _ = async {
                    while let Some(event) = session.next_event().await {
                        match event.kind.as_str() {
                            "participant_joined" => {
                                // Print the name only. The user ID can identify a person.
                                let name = event.participant.unwrap_or_default().name;
                                if name.is_empty() {
                                    println!("A person is on the call");
                                } else {
                                    println!("{name} is on the call");
                                }
                            }
                            "heard" => println!("caller: {}", event.text),
                            "responded" if !event.text.is_empty() => {
                                println!("jean:   {}", event.text)
                            }
                            // `tool_started` has the name of the tool. `tool_ran` does not have
                            // the name of the tool.
                            "tool_started" => {
                                println!("        (runs {})", event.frame.text("tool"))
                            }
                            "error" => eprintln!("error: {}", event.error),
                            _ => {}
                        }
                    }
                    println!("The call ended.");
                } => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            Ok(())
        })
        .await
}
