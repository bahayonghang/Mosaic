# Logging Guidelines

> Structured host logging conventions and privacy safeguards for Mosaic.

---

## Crate & Initialization

- Workspace uses `log = "0.4"` and `env_logger = "0.11"` (declared in root `Cargo.toml`, initialized in `crates/mosaic-app/src/main.rs`).
- `main()` configures `env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init()`, allowing developers to override verbosity at runtime via `RUST_LOG` (for example `RUST_LOG=mosaic_app=debug,mosaic_core=debug`).
- `crates/mosaic-core` and `crates/mosaic-nsh` remain pure return-value crates without direct logger dependencies; they communicate diagnostics through typed errors (`Display`) and structured codes such as `MaterialOverrideReason::code()`.

## Log Level Conventions (`crates/mosaic-app`)

| Level | Intended Events |
|-------|-----------------|
| `info` | Non-sensitive startup diagnostics. Keep local font choices and inventories out of logs; show resolution in Settings → About. |
| `warn` | Recoverable host/OS issues with automatic fallback: `settings.json` persistence failures, DWM attribute sync or backdrop verification fallback, or failure to launch the system browser for external URLs. |
| `error` | Embedded NSH surface runtime errors reported via `AppView::on_error(...)` or unrecoverable host-bridge faults. |
| `debug` / `trace` | Opt-in diagnostic tracing behind `RUST_LOG` during local investigation; never emit per-frame or per-mousemove logs at `info`. |

## Privacy & Redaction Rules

- **Never log user-identifying paths or redacted content**: Do not log raw OS usernames, full personal directory structures in automated QA summaries, or pixel/text contents extracted from user images or PDFs.
- **No noisy `println!` in production Rust crates**: Production code under `crates/*/src/` uses `log::*` macros (only CLI tooling scripts under `scripts/` and benchmark tests run with `--nocapture` print to stdout/stderr).
