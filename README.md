# ALX Agent

The programs that run on each PC of the ALX system, released together with one version:

- `alx`: keeps the connection to the Central, runs as a service and updates ALX by itself (Rust, [agent/](agent/)).
- `alxa`: the coding agent that does the work, based on pi-rust (Rust, [agent-harness/](agent-harness/)). `alx agent run` starts it.

```sh
curl -fsSL https://raw.githubusercontent.com/alx-reborn/agent/main/install.sh | sh
alx login https://your-central     # asks for the node token
alx service install                # runs `alx run` in the background, also after a reboot
```

`alx update` installs the newest release. The service checks for one at start and every hour, installs it and restarts into it.
Linux x86_64 (the service needs systemd). Nothing else has to be installed.

Layout: `agent/` the `alx` crate, `agent-harness/` the `alxa` workspace, `scripts/` version check and packaging, `install.sh` the installer and updater.
One version: `agent/Cargo.toml`, `agent-harness/Cargo.toml` and the release tag `alx-vX.Y.Z` are equal (`scripts/check-version.sh`). Build the release archive with `scripts/package.sh X.Y.Z`.

`alxa` is based on a harness: its code comes from [pi-rust](https://github.com/yannelli/pi-rust) (MIT, see [agent-harness/LICENSE](agent-harness/LICENSE)); `agent-harness/UPSTREAM` records the commit it is based on and `agent-harness/docs/alx/PATCHES.md` lists our changes.
