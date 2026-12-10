# AGENTS.md

The Rust SDK for Stream's agents backend, crate `stream-agents`. The router and its API live in
[GetStream/Agents](https://github.com/GetStream/Agents).

Before you change the SDK, read the `sdk-rust` skill (`.claude/skills/sdk-rust/SKILL.md`):
dependencies, the generator, errors, sockets, sessions, dispatch and tests.

## Rust

Nothing is installed on the host. Every command runs in Docker, from the repository root:

```bash
alias cargo-docker='docker run --rm -v "$PWD":/repo \
  -v va-rust-cargo:/usr/local/cargo/registry -v va-rust-rustup:/usr/local/rustup \
  -v va-rust-target:/repo/target -w /repo rust:1 cargo'

cargo-docker test
cargo-docker clippy --workspace --all-targets -- -D warnings
cargo-docker fmt --all --check
cargo-docker run -q -p generate              # after a new api/openapi.yaml
cargo-docker run -q -p generate -- --check
```

## The spec

`api/openapi.yaml` is a copy of `acceleration/api/openapi.yaml` in GetStream/Agents. Never edit
it by hand, and never edit `src/types.rs` or `src/operations.rs`. Copy the router's file,
regenerate, and commit both.

## Testing

- Never mock. The tests run against a real in-process axum server (see the `sdk-rust` skill).
- Test behavior, not calling a path. Assert on outputs and state.
- Every new test catches a defect you can name. If a plausible broken implementation still
  passes, fix the test or drop it.
- A regression test fails before the fix; if you could not check that, say why.
- Never weaken or delete a meaningful test to get green.
- Wait for async state with a deadline, not a sleep.

## Code style

- Smallest possible diff. Prefer deleting code over adding it.
- Match the style and abstraction level of surrounding code.
- Fix root causes, not symptoms.
- Background work, queues, retries and caches need an owner, a bound and a shutdown.
- Never invent results or say a check passed that you did not run.
