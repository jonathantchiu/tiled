# Tiled version one: decisions and known gaps

Decisions made while building, in order. Each says why, and what it costs if it was wrong.

## Decisions

- **Setup:** branch app-one-chat starts from engine-test, not main — the app reuses engine-test code and docs that are not merged yet — cost if wrong: both branches merge together
- **Task 1:** the icon was made now, not in Task 7 — the build needs one to compile — cost if wrong: none
- **Task 1:** theme path uses the product name in lower case read from tauri.conf.json — keeps the name in two files only — cost if wrong: renaming the app also moves the theme file
- **Task 1:** a development-only content policy also allows the local Vite server — live reload needs it; the built app keeps the strict policy — cost if wrong: none in the built app
- **Task 2:** describe() also takes the tool call's input — the request lists commands without && and |, so the box shows the exact command from the tool call — cost if wrong: none, falls back to the list
- **Task 2:** 'allow edits' never covers .env files or .git — writing a git hook would run code later without asking — cost if wrong: an extra question
- **Task 2:** appends (>>) give no overwrite warning; rm and mv also warn for folders, wildcards and paths outside — cost if wrong: hint is slightly narrower or wider
- **Task 3:** OpenCode is bundled as a side program in src-tauri/binaries, not in resources — the Mac build signs side programs correctly — cost if wrong: none
- **Task 3:** the shell wrapper is written to <data>/shell/zsh instead of shipping shell.sh — OpenCode picks its shell options from the file name — cost if wrong: commands see the engine's private folders and password
- **Task 3:** models live in a Models struct with the home folder passed in, and load takes a "load anyway" flag — makes a missing LM Studio testable — cost if wrong: none
- **Task 3:** starting refuses when another copy of the app is still running — otherwise it would end that copy's engine — cost if wrong: a clear message instead of a second window
- **Task 4:** undo also keeps a list of the folder's files when it is taken, and .git is copied like everything else — undoing a turn that made commits must also undo them — cost if wrong: .git changes appear as one line in the list
- **Task 4:** files an undo moved away are never pruned — they may be the only copy — cost if wrong: they build up in the data folder
- **Task 5:** Chat::start takes an Api (address and password) instead of the Engine — lets tests use a stand-in engine — cost if wrong: none
- **Task 5:** whether undo is possible is checked when a change is first requested, and the copy is made on approval; if the copy fails then, the change stays unanswered and the person must allow it again — nothing they thought was undoable runs without a copy — cost if wrong: one extra click
- **Task 5:** a turn with no file changes deletes its copy; after an undo, the model is told in the next message — otherwise it would assume its edits still exist — cost if wrong: a one-line note to the model
- **Task 5:** three failed connection attempts to the model stop the turn with the error — it would otherwise wait silently — cost if wrong: person sends again
- **Task 5:** sending while a reply is running is refused, not queued — not in the design for version one — cost if wrong: person waits
- **Task 5:** event variants use named fields so they can be sent to the page as JSON — cost if wrong: none
- **Task 6:** page logic is split into pure files (state.ts, format.ts) tested in Node, and the page itself is checked in a real browser — a page simulator would be another download — cost if wrong: none
- **Task 6:** y and n are ignored for 0.6 s after a request appears — someone typing "you…" at that moment would otherwise allow it — cost if wrong: a very fast answer needs a second press
- **Task 6:** when the engine stops, the next new session starts a new engine; continuing the old chat waits for the saved-sessions stage — version one has no saved chats — cost if wrong: person starts a new chat
- **Task 6:** tables are shown as plain aligned text — only basic formatting was planned — cost if wrong: tables look plain
- **Task 5:** "just chat" limit is 1,000 tokens for Qwen4 (measured 601) and 2,000 for Muse (measured 1,517) — the engine sends Muse longer built-in instructions and Muse's own template adds 153; Qwen4 is the default there — cost if wrong: about 4 s more once per Muse chat without a folder
- **Task 5:** the model cannot be changed during a reply — the next step would load a second model beside the first — cost if wrong: person waits for the reply or stops it
- **Task 6:** quitting from the Dock or by logging out does not ask first, but still stops everything — the window library cannot delay that kind of quit; Cmd+Q, the menu and the close button do ask — cost if wrong: a running reply is stopped without a question
- **Task 6:** before every message and every answer that lets the model go on, the model is loaded again if needed — LM Studio unloads it after 10 idle minutes and would bring it back with the wrong context size — cost if wrong: about half a second per message
- **Task 6:** the page keeps running while its window is covered or the screen is locked — WebKit otherwise freezes it and a long reply looks stuck on return — cost if wrong: slightly more battery use
- **Task 7:** the app is signed for this Mac without the hardened runtime — the engine program needs to make code while running, which that mode blocks without Apple entitlements — cost if wrong: none on this Mac; would matter only for sharing the app
- **Task 7:** the final review starts while the 10 jobs still run — the code is complete and only a results file is missing — cost if wrong: a fix after the jobs needs a rerun
- **Task 7:** Wi-Fi off was tested by blocking every connection except this Mac for the app's code and engine, not by turning Wi-Fi off — turning it off would end this session — cost if wrong: an offline problem in LM Studio itself would be missed
- **Final:** the engine's extra tools (code runner, sessions, worktrees, sub-tasks) are all off; only 8 tools stay — they let the model leave the folder — cost if wrong: some tasks need more steps
- **Final:** a chat stays busy while a command runs in the background, and stop, denying or leaving ends that command — otherwise files change after undo was offered — cost if wrong: a server the model starts blocks that chat until you press stop, which also ends the server
- **Final:** a chat found in another folder is stopped for good — its requests cannot be judged — cost if wrong: start a new session
- **Final:** pressing y on a long request scrolls through it first; the allow button works at any time — cost if wrong: extra key presses
- **Final:** history lost after a new session, no engine restart, Dock quit without a question, no sandbox for approved commands, files moved out by undo kept forever — all stand, as in the design or earlier rulings — cost if wrong: as stated there
- **Final:** a patch tool or cd tool is not judged — both are off, and the exact tool list is now tested — cost if wrong: an engine update could add them, and the test would fail first
- **Final:** repeating a step that succeeds is not stopped — the design covers failing steps only — cost if wrong: press stop
- **Final:** the app keeps the Mac from sleeping by itself while a model works, but not while a request waits for an answer — sleep cuts off the reply — cost if wrong: more battery use during long tasks

## Known gaps, not fixed

- A single command that runs longer than 10 minutes can still outlast the loaded model.
- Quitting while a model loads can leave the model loaded for up to 10 minutes, and does not ask first.
- If the connection drops while shortening, the chat can stay "shortening" until stop is pressed.
- Undo does not bring back deleted empty folders or a name changed only in upper/lower case.
- If undo stops partway, "bring the changes back" covers only the rest.
- A slow Terminal startup (over 3 s) means approved commands may not find some programs until the app restarts.
- The engine makes an unused title request for each new chat, which slows the first reply a little.
- The test a_missing_model_is_named needs LM Studio but is not marked so.
