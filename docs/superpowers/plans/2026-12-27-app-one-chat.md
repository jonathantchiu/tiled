# One Working Chat Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Mac app in the Applications folder with one working local chat: live replies, approvals, undo, model choice and the Signal theme.

**Architecture:** A Rust process owns everything that matters for safety: the engine, the model, the approval rules and undo. The interface is a web page inside the app window. It can show things and answer questions, but it cannot reach the engine or the disk directly.

**Tech Stack:** Tauri 2.13, Rust 1.99, TypeScript 7.1, Vite 8.4, OpenCode 2.6.7 as a bundled program, LM Studio's `lms`.

**Spec:** [2026-12-27-local-ai-app-design.md](../specs/2026-12-27-local-ai-app-design.md). Evidence: [engine test report](../../../engine-test/results/REPORT.md).

## Scope

This is the first of four app plans. Not here: the sessions sidebar and saved history, split view and genie, the files and terminal panes, the skills menu, the settings page, preparing a session while the first message is typed, and the large-file warning. The window opens on a small start page instead.

## Downloads (ask before installing)

| What | From | Size |
|---|---|---|
| Rust packages, up to 400 | crates.io | 70 MB packed |
| Vite, TypeScript, Tauri tools | npm | about 25 MB, plus small helpers |
| Hanken Grotesk and Sometype Mono fonts | npm (Fontsource, open license) | 1 MB |

OpenCode is already here. Build files will take a few GB in `app/src-tauri/target/` and can be deleted at any time.

## Global Constraints

- The app is called **Tiled** until the user picks a name. The name appears only in `tauri.conf.json` and `src/name.ts`. Identifier: `local.tiled.app`.
- App data: `~/Library/Application Support/local.tiled.app/`. Theme: `~/.config/tiled/theme.json`.
- Never read, change or migrate `~/.config/opencode` or `~/.local/share/opencode`.
- Servers listen on `127.0.0.1` only. The engine's password stays in Rust and never reaches the interface.
- Every engine start sets `OPENCODE_CONFIG_PROJECT_DISABLE=1` and `OPENCODE_DISABLE_FREE_MODELS=1`.
- Every request the rules do not answer goes to the person. A failure or timeout is never a yes.
- Context is 65536. One model is loaded at a time. Unload after 10 idle minutes and at quit.
- Default model is `muse-glimmer-1.5-30b-uncensored`. The other is `qwen4-35b-a3b-uncensored-heretic-v3`.
- The interface loads nothing from the internet.
- Theme values: bg `#162331`, pane `#142333`, text `#dce7f0`, hot `#4bf90b`, ok `#7fcfb6`, link `#8dbcf5`, gap 9, corner 22.
- Commit messages and files carry no tool or assistant attribution.

## Review Focus

1. **The app is opened from Finder, not a terminal,** so `node`, `git` and similar are missing from its path: approved commands must still find them. (Task 3)
2. **The app crashed last time** and left an engine running: the next start ends it and works normally. (Task 3)
3. **The person edits a file while the model is working,** then presses undo: the list shows that file before anything is changed back. (Task 4)
4. **Model output contains HTML or a script:** it is shown as text and never runs. (Task 6)
5. **The model is missing, or memory is low:** the chat says what is wrong and what to do, and the typed message is kept. (Tasks 3 and 6)

## Files

| File in `app/` | Responsibility |
|---|---|
| `src-tauri/src/theme.rs` | Read, check and watch `theme.json` |
| `src-tauri/src/policy.rs` | Which requests are safe to answer automatically |
| `src-tauri/src/ask.rs` | Turn a request into something readable |
| `src-tauri/src/engine.rs` | Start and stop OpenCode |
| `src-tauri/src/models.rs` | Load and unload models, measure memory |
| `src-tauri/src/undo.rs` | Copy, compare and restore a folder |
| `src-tauri/src/api.rs` | Talk to OpenCode |
| `src-tauri/src/chat.rs` | Run one chat: events, approvals, undo points |
| `src-tauri/src/lib.rs` | Connect the parts to the window |
| `src-tauri/engine.json` | OpenCode settings and rules |
| `src-tauri/shell.sh` | The shell OpenCode uses for commands |
| `src/bridge.ts`, `src/fake.ts` | The interface's only link to Rust, and a stand-in for browser previews |
| `src/state.ts` | Chat state from events, no page access |
| `src/view.ts`, `src/style.css`, `src/main.ts` | The page |

---

### Task 1: A themed window

**Files:** Create `app/package.json`, `app/index.html`, `app/vite.config.ts`, `app/tsconfig.json`, `app/src/{main.ts,name.ts,theme.ts,style.css}`, `app/src-tauri/{Cargo.toml,tauri.conf.json,build.rs,capabilities/default.json,src/main.rs,src/lib.rs,src/theme.rs}`. Test: in `theme.rs`, and `app/test/theme.test.ts`.

**Interfaces:**
- Produces, Rust: `struct Theme { name, bg, pane, text, hot, ok, link: String, gap: u8, corner: u8 }`, `theme::load(path: &Path) -> Result<Theme, String>` (creates the file with the Signal values if missing), `theme::watch(path: PathBuf, on_change: impl Fn(Result<Theme, String>) + Send + 'static)`
- Produces, TypeScript: `applyTheme(t: Theme, style: CSSStyleDeclaration): void`, `ink(hex: string): '#14191b' | '#ffffff'`
- Event to the page: `theme`

- [ ] **Step 1: After the user agrees to the downloads, create the project** with `npm install` and a window titled from the name. Window: 1280×820, smallest 720×480, hidden title text, window buttons over the top bar. Content policy: `default-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; connect-src ipc: http://ipc.localhost`.
- [ ] **Step 2: Write failing Rust tests**
  - `missing file is created with Signal`: loading a missing path returns `hot == "#4bf90b"`, `gap == 9`, `corner == 22`, and the file now exists.
  - `bad values are refused`: `"hot": "red; }"`, `"gap": 400` and broken JSON each return `Err`, and the file is unchanged.
  - `a change is noticed`: after `watch`, saving a new `hot` calls back within 2 seconds, including when an editor saves by replacing the file.
- [ ] **Step 3: Write failing TypeScript tests:** `ink('#4bf90b')` is `#14191b`, `ink('#142333')` is `#ffffff`, and `applyTheme` sets `--hot`, `--gap: 9px` and `--rad: 22px`.
- [ ] **Step 4: Implement.** Colors must match `^#[0-9a-fA-F]{6}$`. Gap is 4 to 28 and corner is 0 to 22, as in the mockup. On a bad file, keep the last good theme and send the error. Port the board, tile and top bar styles from `docs/superpowers/specs/local-ai-app-mockup.html`, and bundle the fonts.
- [ ] **Step 5: Verify.** Run `cargo test` and `npm test`: all pass. Run `npm run tauri dev`, change `hot` in `theme.json`: the window changes without a restart.
- [ ] **Step 6: Commit** `feat: open a themed window`

---

### Task 2: Approval rules

**Files:** Create `src/policy.rs`, `src/ask.rs`, both in `app/src-tauri/`. Tests: in each file.

**Interfaces:**
- Produces:
  - `struct Permission { id, session_id, action: String, resources: Vec<String>, metadata: serde_json::Value, message: Option<String> }`
  - `policy::auto_allow(dir: &Path, p: &Permission) -> bool`
  - `policy::changes_files(p: &Permission) -> bool`, true for everything except `read`, `grep`, `glob`, `skill`, `webfetch` and `websearch`
  - `struct Ask { id: String, kind: Kind, title: String, detail: Vec<String>, patch: Option<String>, files: Vec<String>, can_allow_edits: bool, warning: Option<String> }`, with `enum Kind { Edit, Command, Outside, Secret, Web, Other }`
  - `ask::describe(dir: &Path, p: &Permission) -> Ask`

- [ ] **Step 1: Port every case in `engine-test/test/policy.test.ts`** as failing Rust tests, keeping their names and values. Add `a folder that no longer exists allows nothing`.
- [ ] **Step 2: Write failing tests for `describe`**
  - An edit with `metadata.files[0].patch` gives `Edit`, the patch, and `can_allow_edits == true`.
  - An edit through a shortcut that leads outside gives `Outside`, the real path in `detail`, and `can_allow_edits == false`.
  - `["ls", "rm notes.txt"]` gives `Command`, with both lines in `detail`, in order.
  - A command that names a file already in the folder and contains `>`, `rm`, `mv`, `cp`, `truncate` or `tee` gets the warning `This can overwrite or delete: sample.txt`. Checked with `printf 'a\n' > sample.txt`, the command that lost data in the engine test.
  - A `read` of `.ENV` gives `Secret`.
  - An unknown action gives `Other` and shows the raw request.
- [ ] **Step 3: Implement.** The warning is a hint based on the text. It never changes whether the person is asked.
- [ ] **Step 4: Verify.** `cargo test policy ask`: all pass.
- [ ] **Step 5: Commit** `feat: add approval rules`

---

### Task 3: Engine and models

**Files:** Create `engine.json`, `shell.sh`, `src/engine.rs`, `src/models.rs` in `app/src-tauri/`, and `app/scripts/fetch-engine.sh`. Tests: `app/src-tauri/tests/engine.rs`.

**Interfaces:**
- Produces:
  - `struct Paths { data: PathBuf, engine: PathBuf, shell: PathBuf, home: PathBuf }`
  - `Engine::start(paths: &Paths) -> Result<Engine, String>` with `url: String`, `password: String`, `stop(self)`
  - `enum Level { Low, High }`
  - `struct Memory { free_percent: u8, swap_used_mb: u64 }`, `models::memory() -> Memory`
  - `models::list() -> Result<Vec<String>, ModelError>`, `models::load(id: &str) -> Result<(), ModelError>`, `models::release()`
  - `enum ModelError { NoLmStudio, NotDownloaded(String), LowMemory(Memory), Failed(String) }`

- [ ] **Step 1: `fetch-engine.sh`** copies the program from `engine-test/node_modules/@opencode/cli-darwin-arm64/bin/opencode` to `app/src-tauri/resources/`, or gets that exact package version from npm if it is missing. It checks that `--version` prints 2.6.7, running with a temporary home. The resource is not committed.
- [ ] **Step 2: `engine.json`** starts from `engine-test/config/opencode.json` with both models. Add a rule that denies the `skill` action for `*`, because listing every skill would slow each new chat until the skills menu exists.
- [ ] **Step 3: Write failing tests**
  - `needs its password`, `stop leaves nothing running`, `existing data is untouched`: as in `engine-test/test/engine.test.ts`.
  - `keeps its own folders but the real home`: `opencode debug paths` prints only paths under `data`, except the line for the home folder.
  - `commands see the normal environment`: `shell.sh -c 'echo $HOME; echo "[$XDG_CONFIG_HOME]"; command -v node'` prints the real home, `[]`, and a path to `node`, when started with the bare environment Finder gives an app.
  - `an engine left from a crash is ended`: start, forget the handle without stopping, start again. The first process is gone.
  - `an unrelated process is never ended`: with a saved process number that now belongs to another program, that program survives.
  - `a missing model is named`: `load("nope")` gives `NotDownloaded("nope")`.
- [ ] **Step 4: Implement.** Use a free port and a new random password each time. Set the `XDG_*_HOME` variables under `data` and keep the real `HOME`. `shell.sh` clears those variables and then runs `/bin/zsh "$@"`. Read the path once from a login shell, with a 3-second limit. Save the process number and start time to recognize a leftover engine. Stop the LM Studio server at quit only if the app started it. Give `LowMemory` when `free_percent` is below 35 before loading, with a "load anyway" choice in the interface.
- [ ] **Step 5: Verify.** `cargo test --test engine`: all pass. If the folders test fails with the real home, stop and report. Do not share folders.
- [ ] **Step 6: Commit** `feat: run the engine and models`

---

### Task 4: Undo

**Files:** Create `app/src-tauri/src/undo.rs`. Tests: in the file.

**Interfaces:**
- Produces:
  - `struct Point { id: String, dir: PathBuf, copy: PathBuf }`
  - `enum Unavailable { TooManyFiles, DiskNotSupported, Failed(String) }`
  - `undo::take(dir: &Path, store: &Path) -> Result<Point, Unavailable>`
  - `struct Change { path: String, kind: ChangeKind }`, `enum ChangeKind { Changed, Deleted, Added }`
  - `undo::changes(p: &Point) -> Result<Vec<Change>, String>`
  - `undo::restore(p: &Point, expected: &[Change], store: &Path) -> Result<Point, String>`, which returns the point that undoes the undo
  - `undo::prune(store: &Path, keep: usize)`

- [ ] **Step 1: Write failing tests**
  - `restores a changed and a deleted file`: contents, permissions and modified times are back.
  - `keeps new files`: an added file leaves the folder and is found, unchanged, under `store/undone/`.
  - `the engine test accident`: `sample.txt` with 42 lines is overwritten and then deleted. After restore it has 42 lines.
  - `undo can be undone`: restoring the returned point brings the later state back.
  - `refuses if the list is out of date`: a file changed after `changes` was read makes `restore` return `Err`, with nothing changed.
  - `shortcuts are not followed`: a link to an outside file is kept as a link, and the outside file is never touched.
  - `names with spaces and accents` work in both directions.
  - `large folders are refused`: above 100,000 files gives `TooManyFiles` within 3 seconds.
  - `prune keeps the newest`: with 12 points and `keep = 10`, the two oldest are gone.
- [ ] **Step 2: Implement.** Count files first, then copy with macOS `clonefile` on each file. If the first clone is not supported, return `DiskNotSupported` and do not fall back to a slow copy. Compare by size and modified time, then by content. Restore writes a temporary file beside the target and renames it.
- [ ] **Step 3: Verify.** `cargo test undo`: all pass. Record how long `take` needs for `engine-test/` with its `node_modules`.
- [ ] **Step 4: Commit** `feat: add undo`

---

### Task 5: Run a chat

**Files:** Create `src/api.rs`, `src/chat.rs` in `app/src-tauri/`. Tests: `tests/chat.rs` (stand-in engine) and `tests/live.rs` (real model, run only when asked).

**Interfaces:**
- Consumes: everything from Tasks 2 to 4
- Produces:
  - `struct Start { dir: Option<PathBuf>, model: String, level: Level }`. No `dir` means "just chat".
  - `Chat::start(engine: &Engine, s: Start, store: PathBuf, out: Sender<ChatEvent>) -> Result<Chat, String>`
  - Methods: `send(text)`, `answer(id, Answer)`, `stop()`, `set_model(model, level)`, `shorten()`, `undo_list()`, `undo(expected)`
  - `enum Answer { Allow, AllowEdits, Deny(Option<String>) }`
  - `enum ChatEvent { Reading, Thinking(String), Text { message: String, delta: String }, ToolStarted { id, name, input }, ToolDone { id, ok, output }, Ask(Ask), Answered { id, allowed }, UndoReady { changes: Vec<Change> }, UndoUnavailable(String), Context { used, limit }, Speed(f32), Shortened, Ended { outcome: Outcome, error: Option<String> } }`
  - `enum Outcome { Done, Stopped, Denied, Failed }`

- [ ] **Step 1: Write a stand-in engine** for tests: a small local server that replays the event and permission shapes recorded in the design's technical notes, and records every reply it receives.
- [ ] **Step 2: Write failing tests against it**
  - `safe reads are answered without asking`; `an outside read is asked`.
  - `the copy is made before the first approved change`: when the reply arrives at the engine, the undo point already exists.
  - `denied changes make no copy`.
  - `allow edits covers edits only`: after `AllowEdits`, a second edit in the folder is answered. A command, and an edit that leads outside, are still asked.
  - `deny with a reason sends it`: the reply is `{ "decision": "reject", "message": "…" }`. Without a reason, `Ended` has the outcome `Denied`.
  - `a request missed by the live connection is found` within 2 seconds, and shown once.
  - `a dropped connection is restored` and the text is neither lost nor doubled.
  - `an engine that stops` gives `Ended` with `Failed`, and pending requests are not answered.
  - `the same failing step three times` stops the turn and says so.
- [ ] **Step 3: Implement.** Route shapes are in the design's technical notes and `engine-test/src/api.ts`. "Just chat" uses an empty private folder and a rule that denies every action.
- [ ] **Step 4: Write live tests**, marked `#[ignore]`, with both models:
  - the 14 approval cases from `engine-test/test/approvals.test.ts`, including both hostile-project cases
  - `just chat has no tools`: first-message input is under 1,000 tokens
  - `a folder chat stays small`: first-message input is under 6,000 tokens
  - `stop ends a reply midway`
- [ ] **Step 5: Verify.** `cargo test`: all pass. `cargo test --test live -- --ignored --test-threads=1`: all pass on both models.
- [ ] **Step 6: Commit** `feat: run a chat with approvals and undo`

---

### Task 6: The chat page

**Files:** Create `app/src/{bridge.ts,fake.ts,state.ts,view.ts}`. Modify `main.ts`, `style.css`, `src-tauri/src/lib.rs`. Tests: `app/test/state.test.ts`, `app/test/view.test.ts`.

**Interfaces:**
- Consumes: `ChatEvent`, `Answer`, `Start`, `ModelError` from Rust
- Produces: `interface Bridge { start, send, answer, stop, setModel, shorten, undoList, undo, pickFolder, onEvent }`, and `reduce(state: ChatState, event: ChatEvent): ChatState`

- [ ] **Step 1: Write failing tests**
  - `reduce` joins text by message, folds thinking into one entry with its duration, and keeps commands with their output.
  - `y allows only when the message box is empty and the chat is active`; `n` the same.
  - `model output is text`: a reply containing `<img src=x onerror=alert(1)>` creates no `img` element.
  - `a failed start keeps the typed message`.
  - `an ask disappears once answered` and cannot be answered twice.
- [ ] **Step 2: Build the start page.** Folder picker, "just chat", model, thinking level and a message box, using the mockup's new-session page. A folder starts on Muse and high. "Just chat" starts on Qwen4 and low. Choosing the home folder shows the warning from the design.
- [ ] **Step 3: Build the chat** from the mockup's pane:
  - `reading · 12s` until the first word, then `thinking · 4s`, folded
  - commands with folded output
  - the approval box: exact command or colored before-and-after, warning, `y allow`, `n deny`, "deny and say why", and "allow edits in this chat" for edits
  - after a turn with changes: the list and `undo`, which shows what will change back before doing it
  - a stop button while working, and `+ new session` in the header, which asks first if a reply is running
  - below: model and thinking menu, and the context meter with "shorten chat"
  - top bar: measured speed, memory and time
- [ ] **Step 4: Basic formatting** for bold, lists, inline code and code blocks, built as page elements and never as HTML text. Links open in the default browser only when clicked.
- [ ] **Step 5: Connect it in `lib.rs`.** Quitting while a chat is working asks first.
- [ ] **Step 6: Verify in a browser** with `fake.ts`: every state above, at 1280×820 and 720×480, with no console errors. Compare with the mockup side by side.
- [ ] **Step 7: Commit** `feat: add the chat page`

---

### Task 7: Install and prove it

**Files:** Create `app/src-tauri/icons/`, `app/src-tauri/examples/job.rs`, `app/README.md`. Modify `engine-test/src/run.ts`.

- [ ] **Step 1: Icon.** Three tiled panes in the Signal colors, one outlined in green.
- [ ] **Step 2: Build** with `npm run tauri build`, signed for this Mac only. Expected: `Tiled.app`, about 250 MB, mostly OpenCode.
- [ ] **Step 3: Run the 10 jobs through the app's own code.** `job.rs` runs one prompt in one folder through `Chat` and prints the result. `run.ts --app` uses it with the existing jobs and checks. Pass: at least 8 of 10 with Muse.
- [ ] **Step 4: Put it in Applications.** If a `Tiled.app` that this project did not make is already there, stop and ask.
- [ ] **Step 5: Try the installed app by hand,** opened from Finder, in a folder of sample files:
  - a chat, an approved edit, a denied command, a denial with a reason
  - an overwrite, then undo
  - stop midway, switch models, shorten the chat
  - Wi-Fi off: everything still works
  - quit: no engine, no model and no server left running
- [ ] **Step 6: `README.md`:** where the theme and data live, how to rebuild, how to remove the app completely.
- [ ] **Step 7: Commit** `feat: package the app`
