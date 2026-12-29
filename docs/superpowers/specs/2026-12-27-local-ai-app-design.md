# Local AI app: design

Date: 2026-12-27
Status: approved 2026-12-27. Updated the same day with results from the [engine test](../../../engine-test/results/REPORT.md). All steps of the build order are built. Where the app differs, see [decisions and known gaps](../plans/2026-12-29-app-complete-decisions.md).
Mockup: [local-ai-app-mockup.html](local-ai-app-mockup.html)

Items marked **(proposed)** were not discussed. They are suggestions to accept or change.

## What this is

A Mac app for chatting with AI models that run on this Mac. The models can work with files and run commands, with approval. The interface is fully custom.

It is also the first piece of a larger goal: giving the whole Mac one matching look while normal apps keep running. The app comes first because it is useful alone and it settles the theme.

## Goals

- The app looks and behaves like the mockup.
- Chats run on local models, with no usage fees. Chat content stays on the Mac unless a web request is approved.
- A model can read files, edit files and run commands in a chosen folder.
- Nothing is changed or run without approval.
- Colors, gaps and corners live in one file, which the later Mac shell can reuse.
- Existing skills work in the app.

## Not in the first version

- The Mac shell: workspaces, menu bar, window control.
- Cloud models.
- Image input, connectors, a built-in browser, scheduled tasks.
- Helper agents that the model starts by itself.
- Sharing the app with other people. It is built for this Mac only.

## What would make it a failure

- It changes or deletes a file without asking.
- It looks like a generic chat app.
- It makes the Mac too slow to use while a model is loaded.
- It sends chats or files to an outside service without asking.

## Approaches considered

| Approach | For | Against |
|---|---|---|
| **1. Own interface on an existing agent engine (chosen)** | Full control of the look. File, terminal and approval logic already exist. | Depends on OpenCode, so its updates may need small fixes. |
| 2. Reskin an existing app | Fastest to a working result. | The mockup's layout and motion would fight someone else's code. |
| 3. Build everything | Full control. | Most of the time goes into the engine, not the interface. |

Approach 1 was chosen because the interface is the reason for the project.

## How the parts fit

```
Mac app window (Tauri)
  └─ interface: chats, sidebar, files, terminal, theme
       └─ OpenCode, in the background: sessions, tools, approvals, skills
            └─ LM Studio server at 127.0.0.1:1234: runs Muse or Qwen4
```

- **Tauri** provides the Mac window and starts and stops the other parts. It uses the Mac's own web engine, so the app stays small.
- **The interface** is written in TypeScript and starts from the mockup's code. Fonts are bundled so the app works offline.
- **OpenCode** runs one background server for all folders. The app picks the folder for each session. The app ships with one pinned OpenCode version and does not update it automatically.
- **LM Studio** loads the models through the `lms` command that is already installed.

Both background servers accept connections from this Mac only. The OpenCode server also requires a password, which the app creates at each start.

## Interface

The mockup is the reference for layout, spacing and motion. This section covers what the mockup cannot show.

### Sidebar
- Folders contain their sessions. Folders fold and unfold.
- One click opens a session in the active chat. A double-click adds it on the right.
- A solid dot means the session is waiting for an answer. A softer dot means it is working.
- `+ new session` opens the new-session page. `+` beside a folder does the same with that folder selected.
- Sessions survive a restart.

### New-session page
- Pick a recent folder, type a path, or use the Mac's folder picker.
- **(proposed)** A "just chat" choice needs no folder. It gives the model no file or terminal tools, so replies start sooner.
- A new session is named after the first few words of its first message.

### Chats
- Up to three side by side. A fourth shows a message instead of replacing one.
- Drag a header to rearrange. Double-click a header to minimize the chat into its session. `×` closes the chat. Neither one deletes the session or stops its work.
- **(proposed)** While a reply is running, a stop button replaces the prompt marker.
- Commands and their output appear in the chat. Long output is folded.
- File edits appear as a before-and-after view inside the approval box.
- The model's thinking is folded behind one line, such as "thought for 12s".

### Under each chat
- **Model:** Muse or Qwen4, plus a thinking level. Changing the model affects every open chat because only one fits in memory. If another chat is working, the app asks first.
- **Context:** how full the chat's memory is, with a "shorten chat" button that summarizes older messages.

### Files and terminal
- Both follow the active chat's folder. Dragging the gap folds or unfolds them.
- **Files** is a folder tree. One click previews a file. A double-click opens it in its normal app.
- **Terminal** is a real terminal for the person using the app. The model cannot type in it.

### Top bar
- The left side holds the Mac window buttons. The right side shows measured speed, memory use and time.

## Theme

One file, `theme.json`, holds every value. The app reloads it when it changes.

```json
{
  "name": "Signal",
  "bg": "#162331",
  "pane": "#142333",
  "text": "#dce7f0",
  "hot": "#4bf90b",
  "ok": "#7fcfb6",
  "link": "#8dbcf5",
  "gap": 9,
  "corner": 22
}
```

All other shades are calculated from these. **(proposed)** The mockup's color pickers, sliders and other palettes move to a settings page that writes this file.

## Models

| | Muse 1.5 | Qwen4 |
|---|---|---|
| Role | Main model, and the default for folders | Fast chat and simple jobs |
| Status | Passed the engine test, 10 of 10 jobs | Passed, 9 of 10. Its one failure overwrote and deleted an existing file |
| Speed on this Mac | 12.8 tok/s writing, about 15 s before the first word in a new session | 44.7 tok/s writing, about 2 s before the first word |

- **One model is loaded at a time.** It loads with the first message and unloads after 10 idle minutes. Quitting the app also unloads it. If a chat is still working, the app asks before quitting.
- **Context is 64K, not the 32K shown in the mockup.** OpenCode keeps at least 16K free for summarizing, which would take half of a 32K chat. Muse passed a 45,000-token chat at this size.
- **Reading new text is slow:** 32,000 tokens took almost 3 minutes and 45,000 took 6½. The chat shows "reading" with the elapsed time. The app prepares a new session while the first message is being typed, and warns before adding a very large file.
- **Thinking level (proposed):** sessions with a folder start on high, and "just chat" sessions start on low. It can be changed at any time.
- **Memory check:** with Muse loaded, free memory fell to 22% and swap reached 14 to 16 GB. The app checks memory before loading and warns when it is low.

## Approvals and safety

OpenCode allows edits and commands by default. The app replaces that with these rules:

| Action | Rule |
|---|---|
| Read, list or search files whose real location is inside the session's folder | Allowed |
| Read `.env` files, or run a search that could show one | Ask |
| Edit, create or move files | Ask |
| Run any command | Ask every time |
| Touch anything outside the session's folder | Ask |
| Open a web page or search the web | Ask, showing the full address or search |
| Start helper agents | Blocked |
| Anything not listed | Ask |

- OpenCode follows shortcuts out of the folder and searches hidden files. The app therefore sets reads and searches to "ask" and checks the real location itself before answering, as in `engine-test/src/policy.ts`.
- **A project's own OpenCode settings are ignored.** Without this, a downloaded project could switch approvals off or run its own code. The app sets `OPENCODE_CONFIG_PROJECT_DISABLE=1`, and a test with a hostile project must keep passing.
- Denying a request ends the model's turn. Denying with a short reason lets it continue another way.
- The approval box shows the exact command or change. `y` allows and `n` denies, but only when that chat is active and its message box is empty.
- **(proposed)** Edits also offer "allow edits in this chat". It ends when the app closes and never covers commands or files outside the folder.
- Choosing the whole home folder shows a warning, because everything in it would then count as inside the session's folder.
- Requests wait until answered. They never time out into a yes.
- OpenCode's hosted free models are turned off, and only the local LM Studio models are configured.

### Undo

- Before the first approved change in a turn, the app copies the session's folder. On Mac disks this is nearly instant and takes almost no space.
- After the turn, the chat lists what changed and offers undo. Undo first shows which files will change back.
- Undo restores changed and deleted files. New files move to an "undone" folder instead of being deleted. Undo can itself be undone.
- It covers only the session's folder. If the folder is too large or its disk does not support instant copies, the approval box says that undo is not available.

**Known limit:** approvals are the protection, and undo is the backup. There is no sandbox. An approved command runs with the user's full access and can reach files outside the folder. These models have had refusals removed, so they are less likely to stop at a harmful instruction hidden in a file or web page. Read commands before allowing them.

## Skills

- OpenCode already reads the existing skills folders in the home directory. A scan found 52 skills. 50 are usable, and two need a description added.
- Listing them all costs about 6,500 tokens in every chat. A small set stays on. The rest are hidden from the model by a rule and started from the `/` menu, without changing the skill files.
- A tag in the chat shows which skill is active.
- Skills that rely on tools this app lacks will not fully work.

## When things go wrong

| Problem | What the app does |
|---|---|
| LM Studio is missing or will not start | Says so in the chat, with a retry button |
| Model fails to load | Shows the reason and offers the other model |
| Memory is low | Warns before loading and suggests closing apps |
| OpenCode stops | Restarts it once, then shows an error. Sessions are kept |
| Live connection drops | Reconnects and reloads the chat, since missed updates are not resent |
| Chat gets full | Summarizes older messages and leaves a note in the chat |
| Model repeats the same failing step three times | Stops and asks what to do |
| Session's folder was moved or deleted | Keeps the chat readable and asks for the new folder |

## Build order

**Step 1 is a go or no-go test.** It is a throwaway test in a folder of sample files. The rest waits for its result.

1. **Test the engine.** Install OpenCode after confirming its source and size. Check that:
   - Muse completes at least 8 of 10 small file and terminal tasks **(proposed bar)**.
   - Every edit and command waits for approval, and a denied one does not run.
   - Muse runs at 64K without making the Mac unusable.
   - Three chats can share one loaded model, each with enough context.
   - The thinking level actually changes how long Muse thinks.
   - Skills can be limited to a small set and started by name.
   - Qwen4 loads, then runs the same 10 tasks for comparison.
2. **One working chat:** window, theme file, streaming replies, stop button, approvals.
3. **Sessions:** sidebar, new-session page, saved history.
4. **Split view:** three chats, rearranging, genie, resizing.
5. **Files, terminal, skills menu, settings.**

**If step 1 fails:** when Muse cannot use the tools reliably, try Qwen4, then the standard `qwen/qwen3.8-27b` that is already installed. If none pass, stop and rethink before building the interface. If 64K uses too much memory, try 48K.

## Testing

- **Automatic:** the approval rules, including denied requests, files outside the folder and `.env` files. Also session saving, reconnecting and theme loading.
- **In the running app:** every interaction in the mockup, in the Mac's web engine, with one, two and three chats.
- **With real models:** the 10 tasks from step 1, repeated after any change to the model, OpenCode version or instructions.

## Done means

- The 10 tasks run from start to finish inside the app, with at least 8 passing.
- No test finds an edit or command that ran without approval.
- Changing a color in `theme.json` changes the whole app without a rebuild.
- The app works with Wi-Fi off.
- Quitting leaves no model loaded and no background server that the app started.

## Still open

Neither blocks step 1.

- Which skills should always be on. About five is a good number.
- The app's name.

## Technical notes for the builder

Checked against the OpenCode V2 documentation on 2026-12-27. V1 uses different setting names, so do not mix examples.

- **Folder per request:** the `location[directory]` query parameter, or `location` in the body when creating a session.
- **Main routes:** `POST /api/session`, `POST /api/session/{id}/prompt`, `POST /api/session/{id}/interrupt`, `POST /api/session/{id}/model`, `POST /api/session/{id}/compact`, `GET /api/event`.
- **Approvals:** pending requests are at `GET /api/session/{id}/permission`. Replies go to `POST /api/session/{id}/permission/{requestID}/reply` with `once`, `always` or `reject`. Rejecting one request also rejects the session's other pending requests.
- **"Allow edits in this chat":** the app answers `once` for matching requests itself. It does not send `always`, because how long that lasts was not confirmed.
- **Permission rules:** the last matching rule wins. Start with `*` set to `ask`, then add the exceptions. A read request lists its paths in `resources`. A search lists its path in `metadata.path` or `metadata.root`.
- **Provider:** `lmstudio`, base URL `http://127.0.0.1:1234/v1`. Set the context `limit` for each model. Thinking levels are `variants`.
- **Hosted models:** set `OPENCODE_DISABLE_FREE_MODELS=1`.
- **Events** are marked experimental, and missed events are not replayed. Reload the session's messages after each reconnect.
- **Terminal pane:** run it from Tauri with xterm.js. OpenCode's own terminal routes are experimental.
- **Package:** `@opencode/cli` 2.6.7. The package `opencode-ai` is V1.
- **Startup:** `opencode serve --hostname 127.0.0.1 --port <port>`, with the password in `OPENCODE_PASSWORD`. Requests use Basic auth with the user name `opencode`.
- **Field names:** a permission reply is `{ "decision": "once" }`. The thinking level is `variant` in `POST /api/session/{id}/model`.
- **Separate data:** this Mac already has OpenCode settings and sessions from an older version. The app keeps its own settings and data folders and never touches those.
- **Separate folders:** set `HOME` and the four `XDG_*_HOME` variables. Confirmed with `opencode debug paths`.
- **Hidden skills:** a `deny` rule for the `skill` action hides one. `POST /api/experimental/session/{id}/skill` still starts it.
- **Final reply:** a turn can contain several messages. Only the last one is the answer.
- **Genie:** panes are cloned during the animation, so page queries must be limited to `#chats .chat`.
