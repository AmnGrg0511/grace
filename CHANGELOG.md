# Changelog

## v0.4.2

**Fixed**
- Copilot requests now send the User-Agent and the IDE-auth headers
  (Editor-Version, Editor-Plugin-Version, Copilot-Integration-Id) that
  GitHub's API requires. Previously the session-token exchange was
  rejected with 403 (a missing User-Agent looks like an auth failure)
  and /models 400'd with "missing Editor-Version header for IDE auth".
- The token-exchange error no longer over-asserts the cause ("may be
  stale or revoked" instead of "is likely"); the raw response body was
  always printed.
- User-facing copy (help text, errors, hints, pickers, status lines)
  uses a plain, direct voice: fewer em-dashes, cleaner separators.
  Skill lists now read `name: description`. Model-facing prompt text
  and protocol markers are unchanged.

## v0.4.1

**Fixed**
- Foreground `bash` no longer turns chatty successful commands into false
  timeouts: stdout and stderr now drain on dedicated reader threads while the
  parent polls the process. A regression test writes 200 KB to each pipe and
  verifies clean exit plus bounded output. Process-group kills and Ctrl-C
  behavior are unchanged; post-exit draining keeps a bounded safety deadline.

## v0.4.0

**Added**
- `/model` and `/provider` now switch the live transport mid-chat instead of
  refusing: you can move between any OpenAI-compatible endpoints — including
  in and out of GitHub Copilot — without restarting the session. The status
  line, `/info`, and delegated sub-agents all follow the swap on the next
  turn, carrying the request timeout and reasoning hint across.
- The agent now knows its environment: the system prompt carries today's date
  and an Environment block (working directory, OS/arch, user and home, git
  branch, model, context window, reasoning effort). It's rebuilt after
  `/model`, `/provider`, and `/effort` so what the model claims to run under
  stays truthful after a mid-chat swap. The date uses std-only civil-date
  math; the context window is the cached/static value, never a network probe.

**Fixed**
- The "thinking" indicator's timer resets when the model starts generating
  again after a batch of tool calls, instead of running on from the original
  turn start.
- Onboarding wizard: the base URL is now echoed as you type (so you can verify
  it before pressing Enter) while the API key stays masked with one `*` per
  character — previously both were a blank line.
- Copilot `/models` now tolerates response-shape drift (id-only entries,
  context window nested under `capabilities` or flat, `{"data":[...]}` or a
  bare array) and reports an authenticated fetch failure as a visible error
  instead of silently falling back to the stale static model list.
- A Copilot OAuth token minted via `/model`, `/provider`, or an abandoned
  wizard is persisted to `~/.grace/.env` at mint time, so a restart no longer
  re-runs the browser device flow for a token the session already obtained.

## v0.3.9

**Added**
- `GRACE_LOG=1` makes the transports print each request (model + every
  message) and a response summary (finish reason, tool_calls, content size,
  usage) to stderr — a looping or empty turn can finally be inspected at the
  wire level. Off by default, zero overhead when unset.
- A `compression` block in `~/.grace/config.toml` tunes context compression
  (`enabled`, `trigger_fraction`, `target_fraction`, `min_recent_messages`).
  The built-in default now compresses deeper (trigger 0.75 → target 0.10) so a
  pass buys a lot of headroom and keeps the provider's prompt-cache prefix
  warm.
- Retries are visible and Ctrl-C-able: a transient-failure retry announces
  itself, and the backoff sleep is interrupted by Ctrl-C instead of burning
  the full wait before giving up.
- `/jump` re-sends a picked prompt instead of a bare rewind: the picker lists
  only the user's prompts with each one's own words; picking one drops it and
  everything after it from both the on-disk session and the in-memory context,
  then preloads the prompt into the editor to re-send verbatim or tweak.

**Fixed**
- A hard error mid-turn no longer erases progress: each message is persisted
  the instant it is created, so completed iterations (assistant messages,
  tool results) and the user's prompt stay in context and on disk, and the
  next turn continues from real progress instead of losing ten tool
  iterations to one transient drop. One-shot mode keeps the user row on
  failure too.
- Resumed sessions now see tool calls and their results, not just user and
  assistant text — a turn that ended without a final answer (an interrupt, a
  dropped stream) no longer makes the model re-issue work it already did.
- A turn the model ends with no text prints a dim "no output — the model
  returned nothing; try rephrasing" hint instead of a blank answer block, in
  both interactive and one-shot modes.
- Session auto-retitling now requires meaningful content, so a greeting no
  longer becomes the session title.
- One hint voice for every picker: the command palette, `/skin`, `/session`,
  `/jump`, `/provider`, an ambiguous `/model <query>`, and the onboarding
  wizard all render their secondary line as a padded golden chip, and the
  live row keeps its full hint with a `· current` marker appended instead of
  the hint being replaced by a bare "current".
- `/provider` rows are keyed by endpoint host rather than `(name, url)`, so a
  persisted lowercase name and its preset collapse into a single row labeled
  with the preset's canonical name — `openrouter` no longer shows up twice.
- `/dump` now renders every message faithfully (assistant `tool_calls` and
  their result linkage), so a dump is a complete picture of what the model
  saw.

## v0.3.8

**Added**
- The `ask` tool: the model can question the user mid-task and wait for
  the answer — fixed choices (with optional free text) or free text. The
  answer comes back as the tool result; a decline (Esc / Ctrl-C / Ctrl-D /
  empty) comes back as a literal decline marker — a *result*, not an
  error — so the model proceeds with its best judgment and says what it
  assumed. With no terminal (one-shot mode) the call fails with a readable
  error instead.
- A mid-turn user-interaction channel: any tool can reach the human while
  a turn is in flight. It is installed per displayed chat turn (the
  spinner pauses, the answer lands as a dim outcome line) and sub-agent
  turns inherit it.
- Plugin tools can ask the user mid-run through a file mailbox: every
  invocation gets `GRACE_PROMPT_DIR`; write `request.json` (`question`,
  optional `choices` / `allow_custom`) and wait for `response.json`
  (`answer` / `declined` / `unavailable` / `error`).
- One picker pattern for every "pick one of these" moment: the command
  palette, `/skin`, `/session`, `/jump`, `/provider`, and an ambiguous
  `/model <query>` all share the same picker with consistent
  "pick a <noun>" titles, and the current provider endpoint is shown as a
  disabled `current` row.

**Fixed**
- Streaming turns retry transient failures (429/5xx, a mid-body connection
  drop, EOF before `[DONE]`) up to 3 times — but only while no content has
  reached the screen, since re-issuing the request would duplicate output
  and the append-only stream path forbids that. When the stream really is
  dead, the error says the response was cut off mid-stream, with elapsed
  time and attempt count.
- A malformed-response retry no longer re-prints an answer that had
  already been streamed to the screen.

## v0.3.7

**Fixed**
- Chat (streaming) mode now sends `temperature`, `tool_choice`, and
  `reasoning_effort` to the model — the streaming request body dropped all
  three, so `/effort` (and the pinned temperature) never took effect in the
  interactive REPL.
- `/provider` now actually validates against the endpoint: model listing ran
  unauthenticated (it looked up an environment variable *named after the key
  value*), so validation was silently skipped; and the model re-picked after
  validation now persists instead of reverting on the next launch.
- Ctrl-C now interrupts a running sub-agent (it previously kept burning its
  iteration budget), and sub-agent start/finish now show in the UI.
- The `/model` picker and the onboarding wizard now enumerate Copilot models
  through its real transport — the picker offered only the static preset
  list before, and the wizard sent the raw OAuth token where a short-lived
  session token is required.

## v0.3.6

**Added**
- A command palette replaces `/help`, `/commands`, and `/quit`: an
  unambiguous slash prefix dispatches instantly, and an ambiguous one opens
  the palette to pick from. `/skin`, `/session`, and `/model` all route
  through the shared picker, which now wraps instead of truncating and shows
  a live color snapshot of each skin.
- `/model` picks provider, model, and reasoning level in staged, accented
  pickers; every transport now sends the choice as a `reasoning_effort`
  hint. `/effort` sets the reasoning level on its own and the idle status
  line shows the bare level (e.g. `high`); `/provider` switches the endpoint
  while keeping the model choice separate.
- `/info` — per-turn token usage and session posture; `/rename` — set the
  session title (prefilled with the current one) as shown by `/session`;
  `/dump` — copy the full context to the clipboard (OSC 52) or a file;
  `/compact` — compress context on demand, without the automatic trigger
  gate.
- Onboarding is fully picker-based, with API keys typed blind.
- Skins gain `accent`, `hint`, `success`, and `error` roles plus
  configurable `welcome`/`goodbye` persona lines and the layered amber
  palettes. Confirmations and errors read as highlighted chips — a skin-tinted
  background, a leading glyph, and side padding — and the chip glyphs are
  themselves skin-configurable (`hint_icon` / `success_icon` / `error_icon`).
- `list_skills` now shows each skill's one-line `description:` alongside its
  name, so the model can tell what a skill is for before loading it.
- The transport/resume summary prints below the ASCII banner, and the bundled
  skills and README are rewritten for the current module layout.

**Fixed**
- Ctrl-C during a running tool now kills the command (it previously only took
  effect on the next input).
- `list_skills` was returning bare names; it now includes the frontmatter
  description (falling back to the name).
- FTS5 `session_search` tokens are quoted so bare identifiers and punctuation
  no longer error; list items opening with inline code keep the word on the
  bullet row.

## v0.3.5

**Added**
- `/readonly [on|off]` — a shared read-only posture that hides write,
  edit, bash, and delegate from the model's tool list and refuses them
  if attempted (covering delegated sub-agents); the idle status line
  shows an `[RO]` badge while active.
- `/jump` — context rewind within the current session: pick a message
  from a transcript picker and everything after it is dropped from the
  session store (FTS kept in sync) and the live transcript.
- A dim thinking spinner (`⠙ thinking 0:07`, braille frames at 100 ms)
  renders while the model is silent between turns, on the TTY only;
  piped output is byte-identical to before.

**Fixed**
- Ctrl-C during the silence before the first streamed token aborted
  nothing — the turn ran to completion and only the next input was
  affected. The stream read is now interruptible, so Ctrl-C ends the
  turn in well under a second and the prompt recovers cleanly.
- The idle status line could wrap onto the prompt row when model name
  plus context bar exceeded the terminal width; it is now capped to one
  row.

## v0.3.4

**Fixed**
- The public repo leaked maintainer- and project-specific identifiers:
  the seeded `grace-agent` default skill (and its embedded copy in the
  binary) carried the maintainer's build path, and doc comments, tests,
  and CLI examples named the internal product. The skill now documents a
  plain `cargo build --release` + `cp` install, and the tests, comments,
  and example use a neutral stand-in.

## v0.3.3

**Fixed**
- The answer appeared **all at once at the end** of generation in chat
  mode and one-shot `--stream` instead of progressively.  The streaming
  transport read the entire HTTP body before parsing it, so every
  fragment fired in one burst after the model finished.  The SSE body is
  now read incrementally from the socket and each fragment reaches the
  renderer as it is produced; first visible token arrives within one
  round trip of generation start.
- A mid-stream network failure now surfaces as an io error naming the
  read failure (previously a transport error from the buffered read);
  it still aborts the turn with a message, never silently.

**Tests**
- `parse_sse_stream` is now guarded against its two load-bearing
  properties: chunk-boundary agnosticism (byte-at-a-time delivery parses
  identically to a one-shot buffer) and terminating at `data: [DONE]`
  even when the connection stays open (keep-alive) afterward.

## v0.3.2

**Fixed**
- Wide tables rendered at their natural width (hundreds of columns), so
  every row soft-wrapped and the box was unreadable.  Tables now fit the
  terminal: columns shrink proportionally to the render width (floors of
  1–2 columns so two-cell glyphs like ✅/CJK always fit) and cell text
  word-wraps ANSI-aware, hard-breaking unbroken tokens.  Tables that
  already fit render byte-identically to before.
- The width source was previously none at all: a `COLUMNS`-only fallback
  would not see a width in shells that don't export it (the common case
  here), silently keeping the old overflow behavior.

**Added**
- The render width now comes from the live TTY size (`terminal_size` —
  std has no size API on stable), with `$COLUMNS` as the fallback for
  piped output (e.g. `grace | less -R`).  Resizes are picked up between
  turns; the stream path pins the width per stream so a mid-stream resize
  can't re-wrap an already-committed table.
- Chat startup wordmark (skin rebrands it via the answer/tool-dim tiers)
  with a clean-screen open; the tool-call line is dimmed so it recedes
  behind the streamed answer.

## v0.3.1

**Fixed**
- Streaming output was **silently truncated** when a list contained
  nested items with styled text (e.g. `**bold**` in a nested bullet):
  inline style escapes were emitted at the tag-open position, and in
  tight lists that position can sit on the *parent* item's line — so
  rendering the extended prefix changed bytes already emitted, and the
  duplication guard dropped the rest of the answer.  Inline styles are
  now emitted together with the styled text, keeping every render a
  true byte-prefix of the next.
- Strong/emphasis/link inside table cells wrote escapes into the wrong
  buffer; cells now render their styling correctly.

**Tests**
- `stream_sim_driver` is now self-contained (committed real capture
  fixture, OS-temp outputs) and asserts the full answer reaches the
  terminal at 20/40/120 columns from a real 37 KB thinking-model turn —
  the regression above is caught in CI, not just locally.

## v0.3.0

**Added**
- Append-only streaming: long answers now stream past the terminal
  viewport with no duplication and no cursor re-rendering. Each
  completed markdown block (paragraphs, headings, lists, code fences,
  tables) is rendered exactly once and emitted exactly once.
- Tables commit atomically (like code fences), so a table box is never
  exposed half-sized mid-stream.
- VT replay driver test (`stream_sim_driver`) replays the bytes grace
  actually emits through a terminal screen model.

**Fixed**
- Streaming replies from thinking models (gateways that stream
  reasoning tokens first, then content beginning with blank lines)
  rendered **nothing at all** — the renderer's unconditional trailing
  newline broke the byte-prefix invariant the duplication guard
  enforces, so every delta after the first was silently dropped.
  Empty/whitespace-only input now renders to nothing.
- Syntax highlighting data reloaded on every streamed line; now cached
  for the process lifetime.

## v0.2.1

**Fixed**
- `--chat` default session id collided across unrelated terminals (all
  landed in the same session); now derived from the controlling tty so
  concurrent terminals never share a session. Live-verified against a real
  endpoint with two concurrently running named sessions.
- GitHub Copilot: removed as a special-cased transport and CLI flag
  entirely. Picking "GitHub Copilot" in onboarding now runs the OAuth
  device flow as the picker's key-entry step and wires the result up as an
  ordinary `Http` transport (base_url + bearer token) — identical code path
  to every other provider from that point on. No `--copilot` flag exists
  anywhere in the CLI surface.
- Onboarding model selection now queries the provider's live `/models`
  endpoint (context windows included) instead of only showing the
  hardcoded preset list; falls back to presets if the live call fails.
  Live-verified against a real self-hosted endpoint (11 real models
  returned, not presets).

## v0.2.0

**Fixed**
- Live-endpoint bug: `ToolCall`'s wire-format `type` field was omitted on
  serialization for its only real value (`"function"`), which strict
  OpenAI-compatible servers (vLLM and others) reject with a 422 on any
  follow-up request after a tool call. Every `read_file`/`write_file`/
  `run_terminal` round-trip was broken against such backends. Found via a
  live end-to-end test against a real self-hosted deployment, not a mock.
- `print_status_line` was reloading and re-parsing `~/.grace/config.toml`
  from disk on every single chat turn. Now cached once per session,
  refreshed only on `/model`.
- GitHub Copilot device-flow auth: `expires_in` made optional in the token
  response, response text checked before JSON parsing, onboarding wizard
  skipped when `--copilot` is passed, token saved to `.env` correctly.

**Added**
- `docs/minimalism-audit.md` — module-by-module core/polish/bloat
  classification against the "core developers only, CLI based" philosophy.
- `LICENSE-MIT` + `LICENSE-APACHE` — dual-license files backing the
  `MIT OR Apache-2.0` declaration in `Cargo.toml` (previously undeclared).
- `CONTRIBUTING.md` — build/test/release instructions.
- `tests/live_endpoint.rs` — opt-in live e2e test tier (4 tests: read_file,
  write_file+read_file, run_terminal, session persistence across process
  restarts) against a real OpenAI-compatible endpoint via
  `GRACE_LIVE_BASE_URL`/`GRACE_LIVE_API_KEY`/`GRACE_LIVE_MODEL` env vars.
  `#[ignore]`d by default — the standard `cargo test` run stays hermetic
  and network-free.
- 2 regression unit tests in `message.rs` pinning the tool_call wire format
  (had zero tests before this release).

**Changed**
- `main.rs` split 1424 → 445 lines into `cli.rs` (127), `chat.rs` (685),
  `wizard.rs` (134) — pure code motion, no behavior change.
- `fetch_context_window` moved into `transport_http.rs` (transport layer,
  not CLI).
- `packaging/homebrew/grace.rb` — corrected to musl artifact names (was
  pointing at nonexistent `gnu`-suffixed v0.1.0 assets); sha256 sums
  verified against the real v0.1.9 release assets.
- `transport_copilot.rs` cleaned up: removed dead `CopilotModel` struct and
  unread `api_key` field, collapsed a duplicate if/else branch, removed
  redundant `reqwest::Client` instances.

41 → 47 tests total (43 unit + 4 opt-in live). `cargo clippy --all-targets
--release -- -D warnings` clean throughout.
