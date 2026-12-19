# alxa

The agent program of ALX. One process runs one agent; [`alx`](../agent/) starts it.

`alxa` is based on [pi-rust](https://github.com/yannelli/pi-rust), a Rust port of the [pi](https://github.com/earendil-works/pi) coding agent harness. `UPSTREAM` records the commit it comes from. ALX changes it: the pieces of the agent can be replaced, and agent structures are written in code.

## Use

```sh
alxa                          # interactive session in the current directory
alxa -p "Summarize src/"      # run once and print the answer
alxa --mode rpc               # JSON-RPC over stdio (also: json, acp)
alxa -c                       # continue the latest session here
alxa --structure no-session   # start with another structure
alxa --help                   # every option
```

Configuration lives in `~/.alx/agent` (`ALXA_CODING_AGENT_DIR` moves it) and in a project's `.alx/`. Every `ALXA_*` variable also has the `PI_*` spelling that pi extensions read; `ALXA_*` wins.
Install and update ALX with [the root README](../README.md); `alx update` installs new versions.

## Structures and pieces

A structure chooses the pieces of an agent: loop, context, memory, session, tools, hooks, checks, rewind, permissions, environment, model range and usage. Anything it does not choose stays as the default. Each one is a file in [`crates/alx-structures`](crates/alx-structures/). See [Structures](docs/alx/STRUCTURES.md).

## Documentation

| Page | Contents |
| --- | --- |
| [Structures](docs/alx/STRUCTURES.md) | Add a structure and check it |
| [Testing](docs/alx/TESTING.md) | Test tiers |
| [Patches](docs/alx/PATCHES.md) | What ALX changes over pi-rust |
| [Commands](crates/pi-coding-agent/docs/commands.md), [CLI](crates/pi-coding-agent/docs/cli.md), [Providers](crates/pi-coding-agent/docs/providers.md) | Inherited from pi-rust; they may still name `pi` |

## Crates

`alx-structures` builds the `alxa` program. `pi-coding-agent` has the tools, sessions, extensions, terminal UI and modes. `pi-agent` has the agent loop. `pi-ai` talks to the model providers. The other `pi-*` crates keep their pi-rust names.

## Development

```sh
cargo build -p alx-structures --bin alxa
cargo nextest run --workspace --profile fast
```

## License

MIT. `alxa` is based on [pi-rust](https://github.com/yannelli/pi-rust), a Rust port of [pi](https://github.com/earendil-works/pi) by Mario Zechner. See [LICENSE](LICENSE).

These parts come from other projects. Each release archive includes their license notices.

| Part | Source | License file |
| --- | --- | --- |
| ACP mode | [pi-acp](https://github.com/svkozak/pi-acp) by Sergii Kozak | [`LICENSE-pi-acp`](crates/pi-coding-agent/src/acp/LICENSE-pi-acp) |
| ACP wire types | [Agent Client Protocol schema](https://github.com/agentclientprotocol/agent-client-protocol) 0.13.7 | [`LICENSE-agent-client-protocol-schema`](crates/pi-coding-agent/src/acp/schema/LICENSE-agent-client-protocol-schema) |
| Terminal mode and size handling | [crossterm](https://github.com/crossterm-rs/crossterm) 0.29.0 | [`LICENSE-crossterm`](crates/pi-tui/src/process_terminal/LICENSE-crossterm) |
| Some JavaScript modules of the extension runtime | [Node.js](https://github.com/nodejs/node) | [`LICENSE-node`](crates/pi-js/src/js/LICENSE-node) |
| JSON syntax diagnostics in the extension runtime | [V8](https://github.com/nodejs/node/tree/v22.12.0/deps/v8) | [`LICENSE-v8`](crates/pi-js/src/js/LICENSE-v8) |
| MCP OAuth code, ported from upstream pi | [MCP TypeScript SDK](https://github.com/modelcontextprotocol/typescript-sdk) | [`LICENSE-mcp-typescript-sdk`](crates/pi-mcp/src/oauth/LICENSE-mcp-typescript-sdk) |
| Warning colors of `loadProjectContextFiles` in the extension SDK | [chalk](https://github.com/chalk/chalk) 6.0.0 by Sindre Sorhus | [`LICENSE-chalk`](crates/pi-coding-agent/src/extensions/js/LICENSE-chalk) |
| Settings JSON error messages | [V8](https://github.com/v8/v8), BSD 3-Clause | [`LICENSE-v8-settings`](crates/pi-coding-agent/src/settings/LICENSE-v8) |
| Edit diffs and the word highlights of the diff view | [jsdiff](https://github.com/kpdecker/jsdiff) 8.0.4 by Kevin Decker, BSD 3-Clause | [`LICENSE-jsdiff`](crates/pi-durable/src/diff/LICENSE-jsdiff) |
| File locks and exit cleanup for `ProjectTrustStore` | [proper-lockfile](https://github.com/moxystudio/node-proper-lockfile) 4.1.2 and [signal-exit](https://github.com/tapjs/signal-exit) 3.0.7 | [`LICENSE-proper-lockfile`](crates/pi-coding-agent/src/extensions/js/LICENSE-proper-lockfile), [`LICENSE-signal-exit`](crates/pi-coding-agent/src/extensions/js/LICENSE-signal-exit) |

The release archives also include `THIRD-PARTY-LICENSES.md` with the licenses of the third-party Rust crates in the binaries. The Release workflow writes it with [cargo-about](https://github.com/EmbarkStudios/cargo-about) from `about.toml` and `about.hbs`.
