# ALX patches on top of pi-rust

Rust only. Paths are relative to `crates/pi-coding-agent/` unless noted. Keep every patch small.

| # | Area | Files | What |
|---|------|-------|------|
| 1 | Config dir | `src/resources/brand.rs`, `../pi-mcp/src/config/files.rs` | Default config directory is `.alx` |
| 2 | App name | `src/resources/brand.rs`, `../pi-mcp/src/runtime/signin.rs` | Default app name is `alxa` (help, hints). `PI_CODING_AGENT_DIR` and `PI_CODING_AGENT_SESSION_DIR` keep their names; they no longer follow the app name |
| 3 | Theme | `src/theme/builtin/dark.json`, `light.json`, `tests/fixtures/theme/builtin-themes.json` | ALX palette: ink `#1e1e1e`, grays, crimson accents (`#ff8787` dark, `#b42247` light), no blue |
| 4 | Mascot | `src/interactive/components/alx_eyes.rs` (new), `interactive/startup.rs` | Pi logo in the header replaced by the ALX eyes (open, half, wink, blink, small) |
| 5 | Eyes animation | `src/interactive/components/alx_eyes.rs`, `interactive/events.rs`, `interactive/mode.rs` | Eyes follow agent state: thinking, tool running, retry, done (wink), idle blinks, sleep after 90 s |
| 6 | Text | `src/interactive/startup.rs`, `interactive/components/themed_text.rs` | Onboarding line says ALX; logo click easter egg removed from the header |
| 7 | No /share, no /bug | deleted: `src/interactive/{share,bug}.rs`, `src/export/{share,pi_rust_share}.rs`, `src/diagnostics/{bug_report,bug_summary,bug_upload}.rs`, `src/interactive_components/share_service.rs`; edited: `interactive/{commands,autocomplete,events,mode,startup}.rs`, `diagnostics/{mod,crash_log}.rs` | Both commands, their upload code and the pi-rust.com account are gone. Crash notices no longer point to `/bug` |
| 8 | Login | `src/interactive/auth.rs`, `src/agent_session/login.rs` | `/login` lists model providers only; `/logout` has no pi-rust.com account entry; Radius is not offered |
| 9 | No Radius models | `../pi-ai/src/models.rs`, `src/catalog/update.rs` | Radius models are dropped from the bundled list; the Radius gateway catalog is not built |
| 10 | Release check off | `src/startup.rs` | No startup check against pi-rust releases, no update notice. `update --self` refuses to replace the binary |
| 11 | Bundled models only | `src/catalog/update.rs` | No catalog overlay from pi-rust.com and no account model lists; only the local llama.cpp router stays dynamic. No catalog request at startup |
| 12 | No telemetry | deleted `src/platform/telemetry.rs`; edited `src/startup.rs`, `src/agent_session/auth.rs`, `src/interactive_components/settings_selector/items.rs` | No install ping, `enableInstallTelemetry` and `PI_TELEMETRY` do nothing, no attribution headers, items removed from `/settings` |
| 13 | System prompt | `src/system_prompt.rs` | Preamble says ALX; docs section with the pi-rust URL removed |
| 14 | Help text | `src/app_setup.rs`, `src/cli_help.rs`, `src/cli_table.rs` | No docs URLs, no "(pi-rust extension)" notes, no Radius example |
| 15 | Binary name | `Cargo.toml` (`[[bin]]`), `src/update/release.rs`, `src/update/install.rs`, `src/acp/auth.rs`, `tests/**` (`CARGO_BIN_EXE_alxa`), `.github/workflows/{ci,release}.yml`, `scripts/homebrew-formula.sh`, `docs/install.md` | The binary is `alxa` |
| 16 | Tests follow `.alx`/`alxa` | `src/**/tests*`, `tests/**`, `tests/fixtures/{sdk_settings,extensions}` | Test expectations use `.alx`, `alxa`; the upstream golden is compared after mapping `cwd/.pi/` to `cwd/.alx/`; first-time-setup test pins the upstream `.pi`/`pi` as the only official distribution |
| 17 | pi-evals | `../pi-evals/tests/harness.rs` | The docs-stripping tests add their own docs section to the prompt, since ALX's prompt has none |
| 18 | No default marketplace | `src/packages/marketplace.rs`, `docs/marketplace.md` | No `yannelli/pi-rust-extensions` default; without `PI_MARKETPLACE_URL` the marketplace fails with "No marketplace is configured" before any request |
| 19 | Version | `Cargo.toml` (`[workspace.package]`) | `version` is the ALX version (the same as `agent/Cargo.toml` and the release tag `alx-vX.Y.Z`), not the upstream one. `alxa --version` prints it. Every upstream sync must keep this line; `alx-upstream-sync.yml` does it by replacing the upstream number with ours in `Cargo.toml` and `Cargo.lock` before it computes the diff, and `scripts/check-version.sh` fails if the three differ |
| 20 | Origin | `UPSTREAM` (new) | The upstream commit this tree is based on and its URL, read and updated by `alx-upstream-sync.yml` |

## Left as is (see the report)

`src/experimental/` (needs `PI_EXPERIMENTAL=1`), the changelog link repo (`platform/changelog.rs`, rewrites links only),
MCP OAuth client metadata on `pi.dev/oauth` (only when the user signs in to an OAuth MCP server), theme `$schema` URLs (never fetched),
unreachable constants and code (`catalog/{remote,personalized}.rs`, `platform/version_check.rs`, `update/{install,release}.rs`,
`interactive/background.rs` `RELEASES_URL`, `pi-ai` Radius and identity modules), `install.sh`/`install.ps1`/`test-install.*`
(upstream release channel), settings keys for the removed features (still accepted, ignored), the first-time-setup analytics question.
| 21 | Test tiers | `.config/nextest.toml`, `docs/alx/TESTING.md`, `Cargo.toml` (`[profile.dev] debug = 0`) | `fast` profile skips JS/Node, parity, packaging, remote-env, durable and chord tests by name (no test source edited); `ci` runs everything with per-test timeouts; retries only for known flaky tests |
| 22 | Removed test | `crates/pi-coding-agent/tests/agent_session/catalog.rs` | `background_refreshes_update_the_registry` removed with the remote model catalog it tested |
| 23 | Marketplace version gate | `crates/pi-coding-agent/src/packages/marketplace_index.rs`, `crates/pi-coding-agent/src/packages/marketplace_tests.rs` | The "needs pi X or later" check is removed: the minimum is in pi-rust's numbering and ALX has its own (0.0.x); no marketplace is configured by default anyway. The `minPiVersion` case is removed from `install_rejects_schema_protocol_version_and_tag_mismatches`; its other cases still run |
| 24 | Loop socket | `crates/pi-agent/src/loop_socket.rs` (new), `src/agent.rs`, `src/lib.rs`, `tests/loop_socket.rs` | `Agent` runs turns through the `AgentLoop` trait; `DefaultLoop` is the upstream loop. Every loop must pass the contract in `tests/loop_socket.rs`. `pi-embedded` still calls `run_agent_loop` directly |
| 25 | Compaction socket | `src/agent_session/compaction_socket.rs` (new), `agent_session/{compaction,routing,run,boundary,mod,sdk}.rs`, `tests/agent_session/compaction_socket.rs` (new), `tests/agent_session/mod.rs`, `tests/extensions/boundary.rs` | The session compacts through the `Compactor` trait; `DefaultCompactor` (on by default) is the upstream compaction, whose entry points are renamed `default_*`. `set_compactor(None)`: nothing is compacted, extension compaction drafts are dropped, a context overflow ends the run with an error. Branch summaries (`/tree`), `pi-durable` and `pi-embedded` do not use the socket. A sync must keep new upstream calls to compaction going through the socket |
| 26 | Checkpoint socket | `src/agent_session/checkpoint_socket.rs` (new), `agent_session/{file_checkpoints,mod,prompt,sdk}.rs`, `src/acp_client/host.rs`, `src/interactive/undo.rs`, `Cargo.toml` (test target), `tests/acp_checkpoint_socket.rs` (new), `tests/interactive/checkpoint_socket.rs` (new), `tests/interactive/mod.rs` | The session records and rewinds through the `Checkpointer` trait; `FileCheckpoints` (on by default) is the upstream file checkpoints. `set_checkpointer(None)`: nothing is recorded, no ACP workspace snapshot is taken and `/undo` says the session has no checkpoints. `/tree` and `/fork` do not use the socket; pi-ai still reads the prior state of files an ACP agent names and the session drops it. A sync must keep new upstream calls to the checkpoints going through the socket |
