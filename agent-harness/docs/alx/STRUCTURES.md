# Structures

A structure is the skeleton of the agent: which pieces fill the sockets, swapped or removed, in
Rust. (An agent is a structure plus skills and other content; agents are not defined yet.)

    alxa                           the `default` structure
    alxa --structure no-session    another one; an unknown name lists the names

The structure applies to every session the process creates: the first one, `/new`, `/fork`,
`/clone`, `/resume`, `/import`, ACP sessions and the child sessions extensions create.

| Name | What it is |
|------|------------|
| `default` | pi-rust's behaviour in every socket |
| `no-session` | `default` without persistence: no session file is written, changed, renamed or deleted; saved sessions can still be read (one in an old file format is converted in memory only). `--fork`, and `--session` of another project, are refused. ACP clients cannot delete sessions or load them in a later process; open ones are never closed for being idle, and `session/load` of one replays it without taking new MCP servers. A `SessionManager` an extension opens writes nothing either (`create` is in memory, `open` only reads, `continueRecent` and `forkFrom` are refused); files an extension writes by other means are not covered |

## ACP-provider models

A model of an ACP agent runs that agent's own tools on the machine. When a structure changes
`permissions`, `checks`, `tool_hooks`, `toolbox` or `environment` from the default, such a model is
refused with an error: it cannot be chosen, and no request is sent to it.

## Add a structure

1. Create `crates/alx-structures/src/<name>.rs`. Mention only what differs from the default:

        use pi_coding_agent::agent_session::Pieces;

        pub fn pieces() -> Pieces {
            Pieces { persistence: None, ..Pieces::default() }
        }

2. In `crates/alx-structures/src/lib.rs` add `mod <name>;` and `("<name>", Structure(<name>::pieces))`
   to `STRUCTURES`.
3. In `crates/alx-structures/tests/structures.rs` add the name to the list test and a test that
   observes what the structure changes, also after `/new` and `/resume`.

`pieces` is called once for every session, so a piece built in it is not shared between sessions;
only the checkpointer goes on to a clone or fork of its session.
A piece of your own implements the socket's trait; it can live in the structure's file.

## Pieces

| Field | What it is | `None` or empty |
|-------|------------|-----------------|
| `agent_loop` | runs the turns | cannot be removed |
| `toolbox` | built-in tools | no built-in tools |
| `tool_hooks` | the extension `tool_call`/`tool_result` handlers | they do not run |
| `checks` | verification around tools and turns | none (the default) |
| `prompt` | the system prompt | none sent |
| `memory` | what of the conversation the model gets | the current run only |
| `persistence` | session files | sessions in memory |
| `permissions` | may deny a tool call | all allowed (the default) |
| `environment` | where tools and `!` run | nothing runs |
| `model_range` | which models may be used | all (the default) |
| `usage` | cost and run limits | no limits |
| `checkpointer` | `/undo` | nothing recorded |

The traits and what each socket does not cover are in `PATCHES.md`, rows 24 to 31.

## Extensions, to be designed later

Things added on top of a structure are not structure pieces. Compaction is one (a future advisor
would be another). There is no extension system yet. Compaction is on by default, and its socket
(`Pieces::compactor`) is in the code; structure files leave it alone.

A structure that forbids something still loads extensions. They are trusted code: the restriction holds for the model, not for an extension, which can use the keys and the machine itself.

## Checks

The structures are their own crate, so editing one rebuilds only `alx-structures` and links.

| When | Command |
|------|---------|
| while coding | `cargo build -p alx-structures` and `cargo nextest run -p alx-structures` |
| before committing | the tests of the crates you changed, `cargo nextest run -p <crate> --profile fast` |
| on push | everything, in CI |
