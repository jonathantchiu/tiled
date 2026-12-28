# Sessions Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A sidebar with folders and their sessions, and chats that can be reopened and continued after a new session, a quit or an engine restart.

**Architecture:** The engine already saves every session on disk, so it stays the one place where chats live. Rust lists them, turns saved messages into a short history for the page, and keeps one task per opened chat, so several can work at once. The page keeps one pane per opened chat and shows one at a time.

**Tech Stack:** As in version one. No new packages and no downloads.

**Spec:** [2026-12-27-local-ai-app-design.md](../specs/2026-12-27-local-ai-app-design.md), sections Sidebar, New-session page and When things go wrong. Look: [mockup](../specs/local-ai-app-mockup.html).

## What you will see

```
┌──────────────────┐ ┌───────────────────────────────────────┐
│ + new session    │ │ fix login bug             ~/code/site │
│                  │ │                                       │
│ ▾ site         + │ │ you                                   │
│ ┃ fix login bug ◌│ │ Login keeps kicking me out …          │
│   add dark mode  │ │ muse                                  │
│ ▾ Downloads    + │ │ The session ends after 60 seconds …   │
│   sort by type ● │ │                                       │
│ ▸ just chat    + │ │ > ask                                 │
└──────────────────┘ └───────────────────────────────────────┘
   ● waits for your answer    ◌ working
```

## Decisions to approve

**1. A running reply keeps going when you switch.** The design says closing a chat never stops its work, and the sidebar dots exist for this. A chat you are not looking at still asks before every change. Its dot turns solid and it waits. `y` and `n` only answer the chat on screen.
- Up to three chats work at once, the number the engine test covered. Starting a fourth shows a message.
- Only one model fits in memory. If another chat is working with the other model, sending offers "use muse here" instead of cutting that chat off.
- Quitting asks first, as now. It then stops replies before the engine, so half-written text is kept.

**2. A reopened chat offers undo for its last reply that changed files,** if the copy is still there. The app keeps the copies of the last 10 changed replies across all chats. Older replies show no undo.
- Undo now touches only the files that reply changed. Before, it would also have changed back your own later edits elsewhere in the folder. After days, that would be dangerous.
- If one of those files was changed again since, the list says so before you confirm.
- Undo waits while another chat works in the same folder. If two chats change files in one folder at the same time, the request box warns that undo may cover both.

**3. "Allow edits in this chat" ends when the app closes** or the engine restarts, as in the design. A reopened chat asks again.

**4. A request that was open when the app quit is never run.** The reopened chat shows that the reply was stopped or cut off, and the model is told so too.

**5. A missing folder does not lose the chat.** It stays readable, and a button lets you choose the folder's new place. Nothing can be sent until then.

**6. Only chats made from this version on are listed.** Version one left nine chats from its own testing in the app's data. They stay hidden and are not deleted.

**7. Reopening shows the history at once, but the model must read it again.** A long chat (32,000 tokens) can take Muse about 3 minutes before the first word. The chat shows "reading" with the time, as now.

**Not included:** renaming and deleting sessions, because the design does not mention them. Split view, genie, skills menu and settings come later.

## What was checked first

Tried with the bundled OpenCode 2.6.7 in a separate folder with a scripted model:

| Question | Result |
|---|---|
| Are title, folder, model and tool limits kept after a restart? | Yes, also after a forced kill |
| Does the model get the earlier messages again? | Yes, with tool calls and results |
| A request was open during a forced kill. Does it run later? | No. The request is gone and the model is told it was interrupted |
| Is half-written text kept? | After a stop, yes. After a forced kill, no |
| Can a chat move to a new folder when the old one is gone? | Yes |
| Does setting the title avoid the engine's extra title request? | Yes. This closes a known gap of version one |

## Global Constraints

- All constraints of the [first plan](2026-12-27-app-one-chat.md) still hold: this Mac only; never touch `~/.config/opencode` or `~/.local/share/opencode`; servers on `127.0.0.1`; the engine password stays in Rust; the page loads nothing from the internet; a failure or timeout is never a yes.
- App data stays in `~/Library/Application Support/local.tiled.app`. Undo records go to `records/<session>.json` there.
- Every request in every chat is judged against that chat's own folder. The app's record of the folder must match the engine's.
- Session ids from the page are accepted only as `ses_` plus letters and digits.
- Tests never use the real app data. Long tests run under `caffeinate -is`.
- Commit messages and files carry no tool or assistant attribution.
- Work happens on branch `app-sessions`. It is not merged without the user's yes.

## Review Focus

1. **Two chats work in the same folder** and one is undone: refused while the other works. (Task 3)
2. **The app is killed while it deletes an old undo copy:** the half-deleted copy is never offered, because undo would then move the person's files away. (Task 1)
3. **The person switches to a chat with an open request while typing:** `y` does nothing for 0.6 s after the switch and never reaches a chat that is not on screen. (Task 5)
4. **The folder was replaced by a shortcut to somewhere else** while the app was closed: the chat opens as "folder missing" and reads nothing. (Task 2)
5. **A chat has more than 200 messages,** the most the engine returns at once: history is complete and in order. (Task 2)

## Files

| File in `app/` | Change |
|---|---|
| `src-tauri/src/record.rs` | New. What the last changed reply changed, saved per session |
| `src-tauri/src/history.rs` | New. Saved messages into what the page shows |
| `src-tauri/src/chats.rs` | New. The opened chats: who works, with which model, in which folder |
| `src-tauri/src/undo.rs` | Copies are removed in one step; restore only chosen files |
| `src-tauri/src/api.rs` | List, read and move sessions; title and folder at creation |
| `src-tauri/src/chat.rs` | Open a saved chat; use the record; check the folder before sending |
| `src-tauri/src/app.rs`, `lib.rs` | Commands take a session id |
| `src/sessions.ts` | New. Pure: grouping, order, dots |
| `src/sidebar.ts` | New. Draws the sidebar |
| `src/chat.ts` | New. The chat pane, moved out of `view.ts`, with its own state |
| `src/view.ts`, `state.ts`, `entries.ts`, `bridge.ts`, `types.ts`, `fake.ts`, `style.css` | Changed for many chats |

---

### Task 1: Undo that survives a restart

**Files:** Create `src-tauri/src/record.rs`. Modify `undo.rs`, `lib.rs`. Tests inline, as in `undo.rs`.

**Interfaces, produces:**
- `undo::Change` gains `later: bool` (serde default false): changed again after the reply ended.
- `undo::restore(p: &Point, expected: &[Change], store: &Path)` restores exactly the files in `expected`. The check that the list is current moves to `Record`.
- `Record { turn: String, point: Point, changes: Vec<Change>, ended: u64 /* ns */, undone: bool, tell: Option<Vec<Change>> }`. `turn` is the id of the user message. `tell` is what the model has not been told yet.
- `Record::load(data: &Path, session: &str) -> Option<Record>`: `None` for an invalid id, an unreadable file or a missing copy.
- `save(&self, data, session) -> io::Result<()>` writes a temporary file, then renames it.
- `list(&self) -> Result<Vec<Change>, String>`: today's changes, limited to paths in `changes`, with `later` set when the kind differs or the file's status-change time is after `ended`.
- `restore(&self, expected: &[Change], store) -> Result<Record, String>`: fails if `list()? != expected`. Returns the record that undoes it.

- [ ] **Step 1: Failing tests:** `a_saved_record_can_undo_after_a_restart`, `files_changed_only_later_are_left_alone` (reply edits `a.txt`, person edits `b.txt`; after undo `a.txt` is old and `b.txt` keeps the person's text), `a_file_changed_again_is_marked`, `an_undo_of_a_saved_undo_brings_it_back`, `a_missing_copy_gives_no_record`, `a_bad_session_id_gives_no_record` (`../x`, `ses_/x`, empty).
- [ ] **Step 2: Failing test** `a_half_deleted_copy_is_never_offered`: `discard` and `prune` first rename the copy to `<id>.gone`, then delete it. `prune` also removes leftover `.gone` folders. The test makes the delete fail halfway with a folder that has no write permission, and checks that `load` returns `None`.
- [ ] **Step 3:** Run `cargo test record undo`. Expected: the new tests fail.
- [ ] **Step 4:** Implement. Run again. Expected: all pass, including the old undo tests.
- [ ] **Step 5:** Commit `feat: keep the last undo of a chat across restarts`.

### Task 2: Reopen a saved chat

**Files:** Create `src-tauri/src/history.rs`. Modify `api.rs`, `chat.rs`, `tests/common/mod.rs`. Test in `tests/chat.rs`, `tests/real.rs`, and inline in `history.rs`.

**Interfaces, consumes:** `Record` from Task 1. **Produces:**
- `Start` gains `title: String`. `Api::create` sends the title and `metadata: {"tiled": {"folder": <path or null>}}`. "Just chat" sends its deny rule in the same call.
- `api::Info { id, title, model, level, directory: String, folder: Option<Option<PathBuf>>, used: Option<u64> }`. `folder` is `None` for sessions this version did not make. `used` is the time of the last message.
- `Api::info(id)`, `Api::sessions() -> Vec<Info>` (follows the cursor), `Api::history(id) -> Vec<Value>` (oldest first, follows the cursor), `Api::relocate(id, dir)` (moves the session, then writes the metadata).
- `history::Past`, tagged like `ChatEvent`: `You{text}`, `Thinking{text, seconds}`, `Text{message, text}`, `Tool{id, name, input, ok, output}`, `Undo{changes, undone}`, `Shortened`, `Stopped`, `Denied`, `Failed{error}`, `CutOff`.
- `history::past(messages: &[Value], record: Option<&Record>) -> Vec<Past>` and `history::context(messages) -> Option<u64>`.
- `Chat::open(api, session: &str, store, out) -> Result<(Chat, Opened), String>` with `Opened { dir, model, level, title, past, used, blocked: Option<Blocked> }` and `Blocked::{Missing, Moved}`.
- `Chat::relocate(dir: &Path)`, `Chat::is_gone() -> bool`.

Rules for `past`: a turn starts at a `user` message and ends at `idle`. A turn without `idle` becomes `CutOff`. `idle` with `interrupted` is `Denied` when the last tool error is "The user declined this tool call", else `Stopped`. The note about undone files is removed from `You`. `Undo` goes after the last message of its turn. Other message types are skipped.

- [ ] **Step 1: Failing tests in `history.rs`,** with messages recorded from the real engine: a full turn, stopped, denied, denied with a reason, failed, cut off in the middle, shortened, and the undo at its place.
- [ ] **Step 2: Failing tests in `tests/chat.rs`:** `a_reopened_chat_asks_again_after_allow_edits`; `a_reopened_just_chat_still_has_no_tools` (the deny rule is sent again on open); `a_folder_that_became_a_shortcut_is_missing` (blocked, `send` fails, no request is allowed); `a_chat_in_another_folder_than_recorded_is_blocked`; `long_history_is_complete` (450 messages, in order); `the_model_hears_about_an_undo_after_a_restart`.
- [ ] **Step 3: Failing tests in `tests/real.rs`,** with the real engine and scripted model: `a_chat_goes_on_after_the_engine_restarts` (the second request to the model contains the first question and answer); `a_request_open_during_a_kill_never_runs` (kill -9 while a write waits, reopen, send: the file does not exist); `a_reopened_chat_still_asks_and_checks_its_folder` (reading `../other/a.txt` asks, reading `a.txt` does not); `a_missing_folder_can_be_chosen_again`.
- [ ] **Step 4:** Implement. `send` also refuses when the folder is not its own real location any more. Quitting or leaving a chat waits for the engine to confirm the stop.
- [ ] **Step 5:** Run `cargo test`. Expected: all pass. Commit `feat: reopen saved chats`.

### Task 3: Several chats at once

**Files:** Create `src-tauri/src/chats.rs`. Modify `app.rs`, `lib.rs`, `chat.rs`, `models.rs`. Tests inline in `chats.rs` and `app.rs`, and in `tests/chat.rs`, `tests/real.rs`.

**Interfaces, produces:**
- `Chats::claim(session, model) -> Result<(), ModelError>`: marks a chat as working. Fails with `ModelError::OtherModel { session, model }` if another working chat uses another model, and with `Failed("Three chats are already working. Wait for one, or stop it.")` for a fourth. A chat that waits for an answer counts as working.
- `Chats::follow(session, event)`, `Chats::working() -> usize`, `Chats::stop_all()` (stops every reply and waits up to 5 s for them to end).
- `chat::Folders`, shared by all chats: which running turns have changed files, and where. Two folders overlap when one is the other or contains it. While another running turn has changed files in an overlapping folder, a request that can change files is never answered by "allow edits", and its `warning` says: "Another chat is changing files in this folder. Undo may cover both."
- Commands: `sessions() -> Vec<Session{id, title, dir, used}>` (newest first; only sessions with a folder record and at least one message), `start -> {session, dir}`, `open(session) -> Opened`, `relocate(session, dir)`. `send`, `answer`, `stop`, `set_model`, `shorten`, `undo_list` and `undo` take `session` first. `leave` is gone.
- The `chat` event carries `[session, event]`.
- A chat whose engine stopped is opened again, on a new engine, by the next command for it.
- `hello`, which a freshly loaded page calls first, stops and forgets all opened chats, so none works unseen.

- [ ] **Step 1: Failing tests in `chats.rs`:** `another_model_is_refused_while_a_chat_works`, `a_chat_that_waits_for_an_answer_keeps_its_model`, `a_fourth_chat_is_refused`, `the_mac_stays_awake_while_any_chat_works`.
- [ ] **Step 2: Failing tests in `tests/chat.rs`:** `undo_waits_for_another_chat_in_the_same_folder`, `two_chats_changing_one_folder_are_warned_about` (also with "allow edits" on), `folders_side_by_side_do_not_warn` (`/a/site` and `/a/site2`).
- [ ] **Step 3: Failing test in `tests/real.rs`:** `two_chats_work_at_once_without_mixing`: two folders, one request each; an answer in one leaves the other waiting.
- [ ] **Step 4:** Implement, then remove `Slot` and `leave`. Run `cargo test`. Expected: all pass.
- [ ] **Step 5:** Commit `feat: let several chats work at once`.

### Task 4: One pane per chat

**Files:** Create `src/chat.ts`, `src/sessions.ts`. Modify `view.ts`, `state.ts`, `entries.ts`, `bridge.ts`, `types.ts`, `fake.ts`. Test `test/state.test.ts`, `test/sessions.test.ts`.

**Interfaces, consumes:** the commands from Task 3. **Produces:**
- `fromPast(past: Past[], dir: string | null): Entry[]` in `state.ts`.
- `chatPane(id, title, dir, model, level, frame): Pane` in `chat.ts`, with `Pane { element, state, dispatch(event), shown(), key(event), tick() }`. Each pane has its own state, message draft, scroll position and model.
- `folders(sessions: Session[]): { dir, name, sessions }[]` in `sessions.ts`: newest use first; two folders with the same name show their parent too (`code/site`); no folder is "just chat".
- `dot(state: ChatState): 'ask' | 'busy' | null`.

- [ ] **Step 1: Failing tests:** `fromPast` for every kind of `Past`, with labels shortened to the folder; `folders` for order, equal names and "just chat"; `dot` for an open request, a running reply and an idle chat.
- [ ] **Step 2:** Implement, and move the chat pane out of `view.ts` without changing how it looks.
- [ ] **Step 3:** Extend `fake.ts`: six sessions in four folders as in the mockup, one working, one waiting, one with a missing folder.
- [ ] **Step 4:** Run `npm test`. Expected: all pass. Commit `refactor: give every chat its own pane`.

### Task 5: The sidebar

**Files:** Create `src/sidebar.ts`. Modify `view.ts`, `chat.ts`, `style.css`.

Look and sizes come from the mockup's `.nav`, `.fold`, `.row.sub` and `.st` rules. Width 270, dragged between 190 and 460. Width and folded folders are remembered.

- One click opens a session. Its pane comes back with its draft and scroll position. The first opening shows "opening" until the history is there. Clicking twice opens it once.
- `+ new session` and Cmd+N open the start page. `+` beside a folder does the same with that folder chosen. The start page keeps its draft, and lists the number of sessions per folder.
- A folded folder shows the strongest dot of its sessions.
- `+ new session` leaves the chat header. The question "stop it and start new" goes away, because nothing is stopped.
- A blocked chat shows "The folder ~/x was moved or deleted. You can still read this chat." with the button `choose its new folder`.
- For `otherModel`, the box says "'fix login bug' is working with muse. Only one model fits in memory." with `use muse here` and `try again`.
- In the undo list, a file with `later` reads "changed again since. Those later changes go too."

- [ ] **Step 1:** Implement against the stand-in.
- [ ] **Step 2: Check in a browser with `npm run dev`,** at 1280 and 720 wide: every point above; a request arriving in a chat that is not shown; `y` straight after switching does nothing; keyboard only; a title of 200 characters.
- [ ] **Step 3:** Run `npm test` and `npm run build`. Commit `feat: sidebar with folders and sessions`.

### Task 6: Check for real, install, write it down

- [ ] **Step 1:** Run `npm test` and `cargo test`, then the live tests with Qwen4 and Muse. Add a live test `the_model_remembers_after_a_restart`: tell it a code word, restart the engine, reopen, ask for the word.
- [ ] **Step 2:** Review the whole branch with a fresh reviewer. Fix what is real.
- [ ] **Step 3: Check the built app window** with a real model and a separate data folder, so no test chats reach your sidebar: chat in two folders; switch while a reply runs; answer a waiting request from the sidebar; quit in the middle of a reply; start again, reopen, ask what was said before; undo a change from before the quit; kill the engine and go on.
- [ ] **Step 4:** Repeat the 10 sample jobs with Muse, because the chat code changed. Expected: at least 8 pass.
- [ ] **Step 5:** Update `app/README.md` (saved chats, where they are, undo) and the design's status. List decisions and known gaps in `2026-12-28-app-sessions-decisions.md`.
- [ ] **Step 6:** Build, quit the running app if it is open and idle, replace `/Applications/Tiled.app`, start it once and check that it opens. Commit. Ask before merging.
