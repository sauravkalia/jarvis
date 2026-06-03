# Jarvis — v2 Plan: "Iron Man Jarvis as a Personal Project"

> **Handoff from prior session (2026-05-16).** Read this first.
> Maintainer is **Saurav Bhaskara** — solo, India-based, full-stack TS + Rust + voice-AI background.
> Project status: **active personal project**, NOT a commercial product.

---

## TL;DR — Where this is going

A voice-activated personal AI agent that lives on Saurav's macOS dev machine. Saurav says **"Hey Jarvis"** → Jarvis listens → Jarvis does the work via browser, computer, or native APIs → confirms with Saurav before any irreversible action → reports back via voice.

**Example interactions the maintainer literally wants to use daily:**
- "Hey Jarvis, did I get any urgent emails today?" → Jarvis checks Gmail, summarises top 3 urgent threads.
- "Hey Jarvis, what are my Jira tickets?" → Jarvis pulls Jira, reads top 5 assigned tickets.
- "Hey Jarvis, start working on the OAuth bug fix." → Jarvis spawns a Claude Code subprocess in the right repo, creates a branch, opens the relevant file.
- "Hey Jarvis, check flight prices to Bangalore for next month." → Jarvis opens browser, runs a flight search, reports prices.
- "Hey Jarvis, draft an email to my manager saying I'll be out Friday." → Jarvis drafts the email, **shows it to Saurav before sending**, sends only on confirmation.

This is intentionally **scope-narrowed**. NOT "do anything on my computer" (that's a death-march). Pick the 5-10 intents Saurav actually uses daily, ship them reliably, and grow from there.

**Honest framing:** Apple Intelligence, Anthropic Computer Use, OpenAI Operator, Google Astra will all ship better versions of "general Jarvis" within 12 months. This project is NOT trying to compete with that. It's a personal tool + portfolio piece + agent-engineering classroom. The maintainer has internalised this — don't talk him out of it.

---

## What's already built (~1950 LOC, Rust + Tauri)

| Module | LOC | What it does |
|---|---|---|
| `src-tauri/src/main.rs` | 448 | App entry, tray setup, event loop |
| `src-tauri/src/audio.rs` | 248 | Microphone capture |
| `src-tauri/src/gemini.rs` | 241 | Gemini API client (intent parsing) |
| `src-tauri/src/config.rs` | 191 | TOML config loader |
| `src-tauri/src/wake_word.rs` | 163 | "Hey Jarvis" wake-word detection |
| `src-tauri/src/vad.rs` | 154 | Voice activity detection |
| `src-tauri/src/system_actions.rs` | 134 | macOS system actions (open apps, etc.) |
| `src-tauri/src/agent.rs` | 123 | Claude Code subprocess spawner |
| `src-tauri/src/stt.rs` | 110 | Whisper STT |
| `src-tauri/src/tts.rs` | 58 | macOS `say` TTS |
| `src-tauri/src/state.rs` | 26 | Shared app state |
| `src-tauri/src/tray.rs` | 34 | System tray |

**Status:** the voice pipeline works end-to-end (wake → VAD → STT → Gemini intent → response → TTS). The "general agent" is a Claude Code subprocess that handles open-ended dev tasks. What's missing is **everything that does real work in the world** — browser, email, calendar, Jira, computer-use.

---

## v2 Scope — the 5-10 intents to ship

Pick these specifically. Reliable narrow > open-ended.

| # | Intent | Trigger phrase examples | Tool stack |
|---|---|---|---|
| 1 | **Email summary** | "Any urgent emails today?", "What's in my inbox?" | Gmail API (native, not browser) |
| 2 | **Email draft** | "Draft an email to X saying Y" | Gemini draft → confirm → Gmail send |
| 3 | **Calendar today** | "What's on my calendar today/tomorrow?", "When's my next meeting?" | Google Calendar API |
| 4 | **GitHub PR review** | "Any PRs to review?", "Show open PRs on repo X" | GitHub API via `gh` CLI |
| 5 | **GitHub branch+fix** | "Start working on the OAuth bug fix in sphere-web" | Claude Code subprocess (existing) |
| 6 | **Jira tickets** | "What's assigned to me on Jira?" | Atlassian API |
| 7 | **Flight check** | "Check flight prices Mumbai → Bangalore next month" | Browser via Stagehand/Browserbase OR Skyscanner API |
| 8 | **Web search** | "What's the weather?", "Quick — what's the GDP of India?" | Perplexity API (cheaper than browser) |
| 9 | **System: open repo/app** | "Open ClauseLens in Cursor", "Switch to Slack" | Native macOS (existing `system_actions.rs`) |
| 10 | **Status report** | "What did I get done today?" | Reads git log + calendar + Linear + AgentVault; summarises |
| 11 | **Memory recall** | "What did we decide about auth last month?", "Remind me what Manish said about OOO" | AgentVault MCP (`vault_search`, `vault_decisions`) + Jarvis SQLite |

**Do NOT build:** generic "do anything" computer-use. That's a death-march and OS-makers will ship it better. Each intent above is a specific tool with a clear contract.

---

## Architecture additions

### Principle: COMPOSE, don't rebuild

The maintainer is solo. Every line of code written is a line of code maintained. Use existing primitives wherever they exist.

| Layer | Pick | Why not the alternatives |
|---|---|---|
| **Voice (replace existing)** | OpenAI Realtime API OR ElevenLabs Conversational AI | Lower latency than Whisper-STT + Gemini + `say` (current pipeline is ~3s round-trip; Realtime gets to ~700ms) |
| **LLM router / intent parser** | Keep Gemini for now; add Claude 4.7 as fallback | Existing code, no need to rip |
| **Browser automation** | Stagehand (Playwright + LLM steering) OR Browserbase | Hand-rolling browser flows is the death-march |
| **Computer use (last resort)** | Anthropic Computer Use API (Claude 4.7) | Only for things native APIs can't do |
| **Email** | Gmail API (native HTTP) | Way more reliable than browser scraping Gmail |
| **Calendar** | Google Calendar API | Same reason |
| **GitHub** | `gh` CLI as subprocess (already pattern-matched in `agent.rs`) | Trivial integration |
| **Jira** | Atlassian REST API | Native |
| **Web search** | Perplexity API or Brave Search API | Faster + cheaper than browser-search |
| **Memory** | SQLite locally; trace each invocation `(timestamp, intent, args, result)` | No cloud, privacy by default |

### New modules to add

```
src-tauri/src/
  intents/
    mod.rs              # intent registry + dispatcher
    email.rs            # Gmail API client
    calendar.rs         # Google Calendar API client
    github.rs           # gh CLI wrapper
    jira.rs             # Atlassian REST API
    web_search.rs       # Perplexity / Brave
    browser.rs          # Stagehand bridge (for flight, etc.)
    computer_use.rs     # Anthropic Computer Use bridge (fallback)
    memory_recall.rs    # intent #11 — query AgentVault + Jarvis SQLite for recall
  confirm.rs            # human-in-the-loop confirmation UI
  memory.rs             # SQLite (memory.db): knowledge, candidates, traces, tombstones, conversations
  agentvault.rs         # MCP client wrapper for AgentVault (read-only)
```

### The CONFIRM-BEFORE-ACTION pattern (non-negotiable)

Saurav explicitly called this out as a UX requirement. Any intent that **mutates the world** (send email, create PR, book flight, post on Slack, etc.) MUST:

1. Compose the action (draft email, generate PR title, etc.)
2. **Speak the draft back to Saurav via TTS:** *"Here's the email I drafted to Manish — subject is 'OOO Friday', body is …. Should I send?"*
3. Wait for explicit verbal confirmation ("yes / send / cancel / change …")
4. Only then execute.

Build this as a single `confirm.rs` module — every mutating intent flows through it. This is the killer UX difference from "AI agent that does whatever and you discover after."

### Memory & Learning Architecture (locked 2026-05-25)

Jarvis has a **persona spine** that stays fixed and a **learned surface** that evolves.

**What Jarvis learns** (4a):
- ✅ Identity facts (name, manager, repo paths)
- ✅ Aliases / vocabulary ("Manish" → email; "the OAuth bug" → sphere-web)
- ✅ Preferences ("terse PR summaries", "BCC manager on OOO")
- ✅ Corrections (silent capture; **weekly Sunday batch review**)
- ⏸️ Routines / habits — deferred to v3
- ❌ Tone / humor mirroring — sycophancy trap; spine stays fixed
- ❌ Sensitive content bodies — privacy bright line

**Capture mechanisms** (4b, all on except #4):
1. Explicit `remember` command
2. Side-effect of intent execution (auto-resolve "Manish" → email when first used)
3. Silent correction capture → batched for Sunday review (cue = invisible)
4. Pattern inference → deferred to v3

**Storage** (4c):
- SQLite at `~/Library/Application Support/jarvis/memory.db`
- SQLCipher encryption; key in macOS Keychain (Touch-ID gated on app launch)
- FTS5 keyword retrieval (semantic embeddings deferred to v3)
- 5 tables: `knowledge`, `candidates`, `traces`, `tombstones`, `conversations` (voice-only)

**External read source — AgentVault MCP** (4c-v):
AgentVault already indexes Claude Code / Cursor / Codex / OpenCode sessions across all projects (107 sessions / 2764 chunks as of 2026-05-25). Jarvis **reads** it via MCP (`vault_search`, `vault_decisions`, `vault_project_context`) — never duplicates into its own DB. Powers intents #4, #5, #10, #11.

**Context injection per intent dispatch** (4d, ~1100 tokens, ~$0.001/call on Gemini):
- Identity + top-5 prefs (always-on, ~300 tok)
- Intent-scoped aliases (~200 tok)
- Explicit recall on "remember when…"
- AgentVault context for dev intents #4/#5/#10/#11 (~500 tok)
- **TTL: 90 days** on learned facts; touch-on-use resets

**Retention windows** (4e-ii):
| Data | Retention |
|---|---|
| `knowledge` | Forever (until `forget that` or TTL) |
| `candidates` | 30 days (auto-drop if not promoted) |
| `traces` | 90 days rolling |
| `conversations` (voice) | **7 days rolling** |
| `tombstones` | Forever |

**Forgetting UX** (4e-iii): verbal `"forget that"` / `"forget X"` / `"factory reset"`, always confirms before tombstoning.

**Export** (4e-iv): on-demand JSON to `~/Desktop` via verbal command or tray. No auto-export.

**Bright lines — never** (4e-v):
1. ❌ Never persist email/message bodies (only subjects + metadata)
2. ❌ Never send memory off-machine except as LLM context to configured cloud LLM
3. ❌ Never store OAuth tokens / secrets in `memory.db` — Keychain only
4. ❌ Never opportunistically scrape (clipboard, screenshots) without explicit permission
5. ❌ Never learn from drafts that weren't sent

---

## Weekend-cadence roadmap

**Weekend 1 — Foundation refactor**
- Add `intents/mod.rs` with a typed intent registry: `enum Intent { EmailSummary, CalendarToday, ... }`
- Refactor existing Gemini intent-parsing to populate this enum
- Add `memory.rs` (SQLite) so every invocation is logged
- Wire one happy-path intent end-to-end: **#9 (Open repo/app)** — already half-built in `system_actions.rs`

**Weekend 2 — Email + Calendar**
- Gmail API OAuth flow (one-time browser auth, refresh token in keychain)
- Implement intents #1 (summary) and #3 (calendar today)
- These are read-only — no confirm-before-action needed yet
- Demo on X: "Hey Jarvis, what's in my inbox?" → spoken summary

**Weekend 3 — Confirm-before-action + Email draft**
- Build `confirm.rs` — verbal confirmation loop
- Implement intent #2 (email draft with confirm-then-send)
- This is the highest-trust feature; nail it

**Weekend 4 — GitHub + Jira**
- Implement intents #4 (PR review), #5 (branch+fix, wire to existing `agent.rs`), #6 (Jira tickets)
- These all touch dev work — Saurav uses them daily

**Weekend 5 — Browser intents**
- Stagehand integration
- Implement intent #7 (flight check) — the demo-worthy one
- Web search via Perplexity (intent #8)

**Weekend 6 — Voice latency rewrite**
- Migrate STT + LLM + TTS pipeline to OpenAI Realtime API OR ElevenLabs Conversational AI
- Target: sub-1s round-trip from end-of-utterance to start-of-response
- This is what makes Jarvis feel like Jarvis, not a slow chatbot

**Weekend 7+ — Polish + X demos**
- Record a demo video for each intent
- Post Jarvis demos on X — this is the career-asset moment
- File any "didn't work as expected" intents back into the registry for fixes

---

## What NOT to do

- ❌ Don't build "general computer use" first. That's the death-march. Specific intents > general agent.
- ❌ Don't reinvent voice. Use Realtime API / ElevenLabs.
- ❌ Don't reinvent browser automation. Use Stagehand / Browserbase.
- ❌ Don't add a UI shell. The Tauri tray is enough. This is a voice-first project.
- ❌ Don't try to monetise. This is a personal project. Building it for money kills the fun and the OS-makers will eat any product anyway.
- ❌ Don't add more than 10 intents in v2. Reliability per intent > intent count.
- ❌ Don't auto-execute mutating actions without confirm. Saurav explicitly wants confirm-before-action.

---

## Honest risks

| Risk | Mitigation |
|---|---|
| **Voice latency feels slow** | Migrate to Realtime API in weekend 6 (or earlier if other intents block on this) |
| **Apple Intelligence ships first** | Doesn't matter — this is a personal project. The build is the value. |
| **Computer use is unreliable (60-80% success)** | Prefer native APIs over browser/computer use wherever possible |
| **Maintainer loses interest** | Ship one new intent per weekend. Each weekend's demo on X is the dopamine hit. |
| **Scope creep into 30+ intents** | Hard cap at 10 for v2. New intents go in a backlog. |

---

## Existing decisions baked in (don't re-litigate)

- **Rust + Tauri** is the host. Maintainer is comfortable with both. Don't suggest rewriting in TS/Electron.
- **macOS only** for now. Linux/Windows ports are post-v2.
- **Cloud LLMs** (Gemini, Claude) are fine. Don't suggest local LLMs unless latency demands it.
- **Personal-use-only** auth (Gmail/Calendar/Jira are Saurav's own accounts). No multi-tenant infrastructure.

---

## Session Lifecycle (Q5 — locked 2026-06-03)

The mechanics of when a conversation starts, stays hot, and closes. Constrains the SVG character's state machine.

| # | Decision | Lock |
|---|---|---|
| **5a** | What opens a session | Wake word "Hey Jarvis" → audio capture → Gemini turn loop. *(Note: `gemini.rs` is an HTTP `generateContent` client, not a Live WebSocket — the "Live" framing was aspirational.)* |
| **5b** | Mic after Jarvis replies | **Sticky with VAD.** Session stays hot for follow-ups until `general.silence_timeout_secs` of silence (default ~7s). **Already implemented** in `run_session`'s VAD loop. |
| **5c** | What ends a session | Silence timeout (5b) **+** verbal close ("thanks / that's all / never mind") **+** click the character. Idle → after 30s the character yawns, then sleeps (frontend behavior). |
| **5d** | Barge-in | **On.** Speaking can be interrupted — VAD during TTS should duck/stop playback and reopen the mic. *(Not yet implemented — TTS currently plays to completion; this is the next backend task.)* |
| **5e** | How state is broadcast | **Sprite state machine.** Backend emits UI states on the `jarvis-status` event: `idle / sleeping / listening / processing / working / speaking / notification / error`. Transcript pushed on `jarvis-speech` → speech bubble. |
| **5f** | Long-running intents (agent subprocess) | **Detach + notify.** Session shows a `working-*` sprite while the Claude Code subprocess runs; fires `notification` + voice on completion rather than blocking. *(Partial: `working` sprite cycle wired; full async detach/notify is a follow-up.)* |

**Implementation status (2026-06-03):** full-width transparent click-through overlay strip + cursor-passthrough toggle, expanded 8-state sprite machine (all 14 SVGs now wired), speech bubble, and idle→yawn→sleep are built and type-check clean. **Remaining:** barge-in (5d) and true async detach/notify for 5f.

---

## First task for the new Claude Code session

Skim this plan, then `git status` + `git log -10` to confirm the current branch state. Ask Saurav:

1. Which intent does he want to ship first? (default suggestion: weekend 1 — the foundation refactor + intent #9 system actions)
2. Any of the 10 listed intents he wants to swap out or add?
3. Should we start with the voice-latency rewrite (weekend 6) first, since slow voice kills the demo on every other intent?

Then propose a concrete 1-weekend scope and start implementing.

---

## References

- Saurav's earlier Jarvis brainstorming + decisions: `/Users/Saurav/.claude/projects/-Users-Saurav-Documents-brainstorming/memory/` (AgentVault memory)
- The brainstorming arc that led here: `/Users/Saurav/Documents/brainstorming/` (don't read into it — just context)
- Existing Jarvis code is in `src-tauri/src/` (see table above)
- Other parked Saurav projects: ClauseLens (Indian-law contract AI, hackathon shipping May 19), eval-lang (parked language project)
