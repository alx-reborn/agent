# Testing tiers

Needs `cargo install cargo-nextest --locked`. The pi-env tests (full tier only) need
`cargo build -p pi-env-daemon` and `PI_ENV_DAEMON=$PWD/target/debug/pi-env`.

| Tier | When | Command | Measured (16 cores, warm build) |
|------|------|---------|---------------------------------|
| fast | before a commit | `cargo nextest run --workspace --profile fast` | 46-48 s, 4149 tests |
| full | CI | `PI_ENV_DAEMON=$PWD/target/debug/pi-env cargo nextest run --workspace --profile ci` | 97 s, 7357 tests |

The fast tier skips what ALX does not use (JS/Node, evals, server/client, remote env, JS
extensions, npm packages, self-update, upstream parity, Radius) and pi-durable and pi-chord
(about 34 s alone). The skip list is in `.config/nextest.toml`; nothing is deleted.
Every test is killed after 30 s (120 s for known slow ones); the known flaky
`acp_client::register_tests` retry twice.
