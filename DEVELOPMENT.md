# Development

[AGENTS.md](AGENTS.md) has the commands for the tests, the linters and the generator, the spec
update, the release, and the design decisions of this crate. Read it before you change the crate.

## Live tests

To run `tests/live.rs` from Docker against a router on the host, create `.env` with
`STREAM_API_KEY` and `STREAM_API_SECRET` (the call test needs them), then run:

```bash
docker run --rm --add-host=host.docker.internal:host-gateway --env-file .env \
  -e STREAM_AGENTS_URL=http://host.docker.internal:8080 -e STREAM_AGENTS_CUSTOMER_ID=examples \
  -e STREAM_ACCELERATION_URL= \
  -v "$PWD":/repo -v va-rust-cargo:/usr/local/cargo/registry \
  -v va-rust-rustup:/usr/local/rustup -v va-rust-target:/repo/target \
  -w /repo rust:1 cargo test --test live
```
