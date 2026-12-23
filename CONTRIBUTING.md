# Contributing

```powershell
cargo run -p bookmark-app                    # run it
cargo test --workspace                       # test it
cargo clippy --workspace --all-targets       # no warnings
cargo fmt --all
```

CI runs the same checks on every pull request.

Read [the architecture](docs/ARCHITECTURE.md) first; it says where each kind of change goes. A few rules keep the code easy to change:

- `bookmark-core` depends on no technology. New needs become a port.
- Nothing slow runs on the interface's thread: files and models go to the Tokio runtime, pages to the press.
- Every visible text is in `locales/`, in every language.
- Rules are tested in their crate. Tests use real files in temporary folders and a mock server, never the network.

## Working on the application

In debug builds only:

| Variable | Use |
| --- | --- |
| `BOOKMARK_DATA_DIR` | Keeps books, settings and logs in another folder (also in release builds) |
| `BOOKMARK_OPENROUTER_URL` | Talks to another server, for example a fake one |
| `BOOKMARK_UPDATE_URL` | Reads another update manifest |

Debug builds keep their API key apart from the installed application's.
