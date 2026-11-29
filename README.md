# Grace

A minimal agent CLI in Rust. No framework, no async runtime, one binary, `#![forbid(unsafe_code)]`.

```bash
curl -fsSL https://raw.githubusercontent.com/AmnGrg0511/grace/master/scripts/install.sh | bash
```

The script installs a statically linked musl binary. No Rust, Docker, or config required. Prebuilt binaries are on the [releases page](https://github.com/AmnGrg0511/grace/releases).

## Quick start

1. Run `grace`. The first start walks through provider setup: OpenRouter, OpenAI, Copilot, Ollama, or any OpenAI-compatible endpoint. Choices are saved to `~/.grace/`.
2. Type a request. Built-in tools cover `bash`, `read`, `write`, `edit`, and `patch`, plus `delegate`, `session_search`, and loadable skills.

```
> Read the codebase and add a health check endpoint
> Refactor the auth module to use JWT
> Find and fix the memory leak in the worker pool
```

One-shot mode:

```bash
grace --prompt "Add a health check to main.rs"
```

## The loop

```
Your prompt
   │
   ├─► compress context if it exceeds the model's trigger
   ├─► transport.complete(messages, tools)
   ├─► if tool_calls: execute each, append results ──┐
   │                                                 │
   └────────────────────── loop ◄────────────────────┘
           until FinishReason::Stop or the budget is spent
```

- Bounded iterations, default 256 and configurable. The budget is the only guaranteed termination condition.
- Ctrl-C interrupts mid-turn. Completed tool calls are kept, and a running `bash` command is killed instead of waiting out its timeout.
- Chat mode streams output as it arrives. Tool calls still work mid-stream.
- A typical task runs 3 to 8 tool calls in 10 to 30 seconds.

## Sub-agent delegation

Some subtasks are large, noisy, and self-contained: searching a codebase, summarizing twenty files, a long build-and-fix loop. Running them inline floods the main conversation with output nobody needs afterwards.

The `delegate` tool runs them as a sub-agent: a fresh ReAct loop, in-process.

```
> Audit every module for missing error handling, then fix main.rs

  ⇢ delegating (budget 25): audit every module for missing error handling
      · sub-agent done after 11 iterations
  ● edit(src/main.rs)
```

- Its own iteration budget, default 25 and max 200. A runaway subtask fails its own budget; the parent keeps every round it had left and can react.
- A clean history. The sub-agent cannot see the parent conversation. State what it needs in `task` and `context`.
- A narrowable tool set. `tools: ["read"]` for a sub-agent that has no business holding `bash`.
- Bounded nesting. Past depth 3 the `delegate` tool is not registered, so recursion terminates structurally.
- Honest truncation. Budget exhaustion returns the partial answer marked incomplete, not an error.

## Context compression

Compression fires automatically at 75% of the model's context window.

- The window comes from the transport, not a hardcoded constant. An 8k model is budgeted as 8k.
- Tokens are estimated with a segment-aware BPE approximation that accounts for message framing, tool-call JSON, digit runs, and CJK. Under-counting is what lets a safe estimate overflow.
- The system prompt always survives. It carries identity and durable facts.
- Tool-call pairs are never split. An orphaned `tool` message is rejected outright by providers, turning a size problem into an immediate 400.
- The elision is visible. A marker tells the model history was cut, and the CLI tells you.

## Memory, skills, recall

**Persistent memory.** Say "I prefer 2-space tabs and early returns" and it is stored in SQLite, then injected into every future prompt automatically.

**Skills.** Drop a `SKILL.md` into `~/.grace/skills/<name>/` and use it by name in chat. Skills carry a `description:` frontmatter line, are discovered by name and description, and load on demand. Concatenating every skill into every system prompt would spend a dozen skills' worth of tokens per turn, nearly all irrelevant.

Three default skills ship on first run:

- `grace-agent`, grace's own architecture
- `memory-update`, when to persist facts
- `skill-author`, creates new skills from workflows

**Pre-flight recall.** Before each turn, grace searches durable facts, skill descriptions, and past sessions (FTS5) for keyword overlap and injects what matches. Deterministic, free, no embedding call.

## Architecture

Dependencies point strictly downward. A cycle is a design bug.

```
  ui ─────────────────┐
  config ─────────────┤
  core (agent engine) ┤──►  transport ──►  message
  tools ──────────────┤          │
  memory/session/     │          ▼
  skill/recall  ──────┴───────► util
```

```
src/
├── main.rs             arg parsing + dispatch lives in ui/cli.rs
├── core/               the agent engine
│   ├── agent.rs          the ReAct loop
│   ├── delegation.rs     bounded sub-agents
│   ├── context.rs        token-aware compression
│   └── lifecycle.rs      AgentEvent + IterationBudget
├── transport/          LLM providers
│   ├── trait.rs          ProviderTransport, ModelResponse, ToolSpec, FinishReason
│   ├── wire.rs           shared OpenAI request/response shaping
│   ├── http.rs           any OpenAI-compatible endpoint
│   ├── copilot.rs        GitHub Copilot (OAuth device flow + token refresh)
│   └── stream.rs         SSE accumulation
├── tools/              the tool system
│   ├── trait.rs, registry.rs
│   ├── builtins/         terminal, file, patch
│   ├── delegate.rs       sub-agent delegation
│   ├── session.rs        FTS search over past chats
│   └── plugin.rs         executable tools, no rebuild
├── memory/             store.rs (SQLite) + prompt.rs (injection)
├── session/            store.rs, lock.rs (cross-terminal), title.rs
├── skill/              store.rs, load.rs, defaults.rs
├── recall/             pre-flight context injection
├── config/             args.rs, settings.rs, soul.rs, env.rs
├── ui/                 chat REPL, cli, markdown, skins, wizard
└── util/               error.rs, tokens.rs, diff.rs
```

`core` depends only on `message`, `transport`, `tools`, and `util`. It knows nothing about the CLI, sessions, or persistence. That is what makes the same loop usable from a REPL, a one-shot run, and a delegated sub-agent.

## Extending grace

| Add a... | Rebuild? | How |
|----------|----------|-----|
| Skill | No | `~/.grace/skills/<name>/SKILL.md` with a `description:` frontmatter line |
| Skin | No | `~/.grace/skins/<name>.toml` with 7 RGB fields |
| Tool | No | `~/.grace/tools/<name>/manifest.json` + an executable, see the `grace-agent` skill |
| Built-in tool | Yes | Implement `Tool` in `src/tools/builtins/`, add it to `register_builtins()` |
| Provider | Yes | Implement `ProviderTransport` in `src/transport/` |

Tools are registered in exactly one place, `Config::build_registry_full()`, so every entry point gets the same capability set. Registering from `main.rs` is how a tool ends up missing everywhere except one code path.

## Security

```bash
# File access: only within allowed dirs (resolves `..` before checking)
GRACE_ALLOW_DIR="/home/user/projects" grace

# Commands: allow-list only
GRACE_TERMINAL_ALLOW="ls,cat,rg,cargo" grace

# Or deny specific patterns
GRACE_TERMINAL_DENY="rm -rf,shutdown" grace

# Kill hung commands (default 30s; 0 disables)
GRACE_TERMINAL_TIMEOUT=60 grace
```

Defaults are permissive for local use. Allow-lists are a first step, not a sandbox. Use a container or VM for untrusted models.

## Development

```bash
cargo test                                  # no network required
cargo clippy --all-targets -- -D warnings
cargo build --release
```

Every module carries its own unit tests. `tests/` holds the cross-module integration suites (`agent_tests`, `tool_tests`, `session_tests`, `integration`). `tests/live_endpoint.rs` exercises a real provider and is ignored unless `GRACE_LIVE_BASE_URL`, `GRACE_LIVE_API_KEY`, and `GRACE_LIVE_MODEL` are set.

See [CONTRIBUTING.md](CONTRIBUTING.md) for build, test, and release instructions.

## Non-goals

- Multi-provider fallback. Compose behind `ProviderTransport` if needed.
- An async runtime. A single-user CLI does not need one; blocking I/O keeps the control flow readable.
- A TUI. CLI first. A TUI would be a layer on top of `AgentEvent`.
- Real sandboxing. Allow-lists only. Use a container or VM for untrusted models.
- Summarizing compression. Compression is structural: drop the middle, mark the gap. An LLM summarization pass costs a round-trip and can silently rewrite history.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. Written by Aman Garg.

---

Grace is an agent, not a framework. If you want to understand it, read `src/core/agent.rs`. The whole loop fits in your head.
