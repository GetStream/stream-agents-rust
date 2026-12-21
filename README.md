# Stream Agents Rust SDK

<p align="center">
  <a href="https://github.com/GetStream/stream-agents-rust/actions/workflows/ci.yml"><img src="https://github.com/GetStream/stream-agents-rust/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://docs.rs/stream-agents/latest/stream_agents/"><img src="https://img.shields.io/docsrs/stream-agents/latest" alt="docs.rs" /></a>
  <a href="https://rust-lang.org/"><img src="https://img.shields.io/badge/Rust-1.88%2B-orange" alt="Rust 1.88+" /></a>
</p>

The Rust SDK for [Stream Agents](https://github.com/GetStream/Agents), an open source framework for
text and voice agents.

* **Build quickly.** Build agents for support, legal, healthcare and other domains. Give your
  coding agent the Stream skills from [getstream.io/SKILL.md](https://getstream.io/SKILL.md).
* **Sovereign AI.** You are not locked in to one model, database or memory provider. Change
  to a better model when it is released, to a cheaper open model, or to your own model.
* **Performance and edge.** The backend is written in Go. The hosted version runs on an edge
  network around the world and uses WARP for fast audio.

## Quick Links

- [Quickstart](https://getstream.io/agents/docs/quickstart/?server=rust): build an agent and
  connect an app to it
- [Documentation](https://getstream.io/agents/docs/?server=rust): agents, sessions, tools,
  connectors and auth
- [Tool calling and dispatch](https://getstream.io/agents/docs/tool-calling-and-dispatch/?server=rust)
- [Rust SDK guide](https://getstream.io/agents/docs/rust/?server=rust)
- [getstream.io/SKILL.md](https://getstream.io/SKILL.md): skills that teach Claude Code, Cursor
  or Codex to build with Stream
- [MCP server](https://getstream.io/cli/docs/mcp/): gives your coding agent access to your Stream
  apps

## Installation

```bash
cargo add stream-agents
cargo add tokio --features macros,rt-multi-thread
cargo add serde --features derive
```

## Requirements

- Rust 1.88 or later
- The tokio runtime
- The API key and secret of a Stream app

## Quickstart

### 1. Set the credentials

Export the API key and secret of your Stream app:

```bash
export STREAM_API_KEY=your_api_key
export STREAM_API_SECRET=your_api_secret
```

### 2. Create an agent and open a session

Create the directory `agents/myagent` with an `agent.yaml` file:

```yaml
name: myagent
```

Put the system prompt in `agents/myagent/instructions.md`. Then create the agent, sync it and open
a session. The code in these steps runs in
`#[tokio::main] async fn main() -> stream_agents::Result<()>`.

```rust
use stream_agents::Agent;

let agent = Agent::new("myagent");
agent.sync().await?;

let session = agent.chat().await?;
```

`sync` finds `agents/myagent` from the working directory up and uploads it to Stream, and new
sessions use it. `chat` opens a text session. Call `session.close().await` to end the session.

### 3. Send a message

Ask the agent a question and print the reply as it arrives:

```rust
let reply = session.responses.create("Where is order 1042?").await?;
let mut chunks = reply.text_stream()?;
while let Some(chunk) = chunks.next().await {
    print!("{}", chunk?);
    std::io::Write::flush(&mut std::io::stdout()).ok();
}
println!();
```

To get the full reply in one string, call `reply.text().await?` instead.

### 4. Add a tool

A tool is an async closure that you register with `Tools::register_typed`. The fields of a
struct describe the tool's arguments: the SDK makes a JSON Schema from the struct, and the doc
comment on a field becomes the description of the argument.

```rust
use serde::Deserialize;
use stream_agents::schemars::JsonSchema;
use stream_agents::{Agent, Tools};

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "stream_agents::schemars")]
struct LookupOrder {
    /// the order number, e.g. 1042
    order_id: String,
}

let tools = Tools::new();
tools.register_typed(
    "lookup_order",
    "Look up an order by its number",
    async |order: LookupOrder| Ok::<_, String>(format!("Order {} shipped yesterday.", order.order_id)),
);

// This replaces the Agent::new call from step 2.
let agent = Agent::new("myagent").tools(tools);
```

Then add the tool to a tool group in `agent.yaml`:

```yaml
tools:
  - name: orders
    tools: [lookup_order]
```

When the model calls `lookup_order`, the session runs the closure and sends the result back to
the model. The closure executes in your service, so a tool can read your database or call your
internal APIs. If no tool group contains the tool, `agent.chat()` fails with `Error::Router` 400
`tool_not_configured`. See
[Tool calling and dispatch](https://getstream.io/agents/docs/tool-calling-and-dispatch/?server=rust).

### 5. Call the agent

`join` starts a voice session, and the agent joins a Stream call. Open the link from
`monitor_url` in a browser to talk to the agent:

```rust
let voice = agent.join().await?;
println!("{}", agent.monitor_url(&voice)?);
voice.wait().await;
```

`wait` returns when the conversation ends.

### 6. Create a user token

Client SDKs connect to Stream as a user, with a user token. Create the token on your backend: the
app's secret signs it, and the secret must not reach the device.

```rust
use stream_agents::Client;

let api = Client::from_env()?;
let token = api.user_token("user-42", None, &[], 3600)?;
println!("{token}");
```

The other arguments are the team, the usage categories and the validity in seconds.

## More Examples

- [text](https://github.com/GetStream/stream-agents-rust/tree/main/examples/text): a text
  agent that replies to your questions in the terminal.
- [voice](https://github.com/GetStream/stream-agents-rust/tree/main/examples/voice): a voice
  agent that talks with you on a Stream call in your browser.

## What else is in the box

- **Agents as code.** Keep the agent's config, instructions, skills, knowledge and simulations in
  a directory next to your code. Review changes in pull requests, and ship them with `sync`. See
  [Creating an agent](https://getstream.io/agents/docs/creating-an-agent/?server=rust).
- **Dispatch workers.** Run your tools once, on your own servers, for the sessions of all your
  agents. This includes the sessions that web and mobile apps open directly, so you do not
  register the tools again in each app or put them behind an HTTP endpoint. See
  [Tool calling and dispatch](https://getstream.io/agents/docs/tool-calling-and-dispatch/?server=rust).
- **Conversation history.** Users come back to their conversations: list, search and resume
  them. Fork a conversation to try it again with a different model or agent. See
  [Session history and forking](https://getstream.io/agents/docs/session-history-and-forking/?server=rust).
- **Telephony.** Buy a phone number from code, and let the agent answer and make calls. See
  [Telephony](https://getstream.io/agents/docs/telephony/?server=rust).
- **Model routing.** One API for LLMs, speech to text, text to speech and image generation. A
  route tries its preferred model first, and the next model in the group takes over when it is
  down. Change the model in the config, not in the code. See
  [Routers](https://getstream.io/agents/docs/router-intro/?server=rust).
- **Spend limits.** Cap what the organization, an app, an API key, a user or a team can spend in
  a day, a week or a month. Amounts are exact US dollars, never a float. See
  [Spend limits](https://getstream.io/agents/docs/spend-limits/?server=rust).
- **Per-user connections.** Let each user connect their own Linear or Google account from your
  app: your backend starts the sign-in, and the agent then acts as that user. Connect the
  company's account once for all users. See
  [User connection](https://getstream.io/agents/docs/connectors/user-connection/?server=rust).

## Development

See [DEVELOPMENT.md](DEVELOPMENT.md) to build, test and release this crate.

## License

Apache 2.0. See [LICENSE](LICENSE).
