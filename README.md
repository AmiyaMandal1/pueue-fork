# taskbay

> **Hard fork of [pueue](https://github.com/Nukesor/pueue)** adding a REST API, a modern web dashboard, and structured logging on top of the original CLI task queue daemon.
>
> Upstream pueue is **feature-complete** by design. This fork extends scope toward networked/visual control — explicitly out-of-scope upstream.

## What's added

- **`pueue-rest`** — axum-based HTTP API exposing add / list / start / kill / restart / remove / log over JSON.
- **Web dashboard** — single-file vanilla JS UI served alongside the API. Filter, auto-refresh, status pills, modal log viewer, dark mode.
- **Structured logging** — `tracing` spans + events with `RUST_LOG` filter, `tower_http` request trace layer.
- **Integration tests** — spawn real `pueued` against an isolated tempdir, exercise full HTTP surface.

## What's unchanged

`pueue`, `pueue_lib`, and `pueued` ship as upstream. Existing CLI workflow, config format, on-disk state are unaffected.

## Quick start

```sh
# build everything
cargo build --release

# run daemon (same as upstream pueue)
./target/release/pueued &

# run REST + UI sidecar
PUEUE_REST_ADDR=127.0.0.1:6680 ./target/release/pueue-rest

# open dashboard
open http://127.0.0.1:6680/
```

Environment:
- `PUEUE_REST_CONFIG` — path to `pueue.yml` (defaults to upstream lookup)
- `PUEUE_REST_ADDR` — bind address (default `127.0.0.1:6680`)
- `PUEUE_REST_STATIC` — override static-assets dir
- `RUST_LOG=pueue_rest=debug,tower_http=info` — verbosity

## REST surface

| Method | Path                         | Body / Query                                                   |
| ------ | ---------------------------- | -------------------------------------------------------------- |
| GET    | `/tasks`                     | full state JSON                                                |
| POST   | `/tasks`                     | `{ command, path?, group?, label?, priority?, stashed?, start_immediately? }` |
| DELETE | `/tasks/:id`                 | —                                                              |
| POST   | `/tasks/:id/start`           | —                                                              |
| POST   | `/tasks/:id/kill`            | —                                                              |
| POST   | `/tasks/:id/restart`         | —                                                              |
| GET    | `/tasks/:id/log?lines=200`   | decompressed stdout+stderr                                     |

## Tests

```sh
cargo test -p pueue-rest -- --test-threads=1
```

7 integration tests covering add/list/remove/start/kill/restart/log + bad-request handling.

## Roadmap (rough)

- Auth (bearer token middleware)
- SSE stream of state changes (drop polling)
- `pueue-mcp` companion crate exposing the REST surface as MCP tools
- Optional message-queue ingress (Redis Streams) — opt-in feature flag

## License

MIT OR Apache-2.0, inherited from upstream pueue. See `LICENSE.MIT` and `LICENSE.APACHE`.

Original pueue: Copyright © Arne Beer.
This fork: amiyamandal.
