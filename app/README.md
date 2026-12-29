# Tiled

A Mac app for chatting with AI models that run on this Mac. A model can read files, edit files and run commands in a folder you choose. It asks before it changes or runs anything, unless you turn that off for a chat.

It needs LM Studio with these two models downloaded:

- `muse-glimmer-1.5-30b-uncensored`
- `qwen4-35b-a3b-uncensored-heretic-v3`

## Using it

- Pick a folder, "whole Mac" or "just chat", and write a message. The first message waits for the model to load.
- "Just chat" only talks: no files, no commands. To change that later, click `no access to files` below the message box.
- "Whole Mac" works in your home folder. It reads there without asking, except in hidden folders and Library. Undo does not work there.
- When the model wants to change a file or run a command, a box shows exactly what. Press `y` to allow or `n` to deny. The keys work only while the message box is empty.
- **Read a command before you allow it.** A command runs with your full access and can reach files outside the folder. Undo covers only the chosen folder.
- After a reply that changed files, `undo` shows what will change back before it does anything. It covers the last reply that changed something, also after a restart. Only the files of that reply change back.
- A command that takes longer than 2 minutes goes on in the background. The chat stays busy until it ends. Stopping, denying another request or quitting ends the command too.
- Type `/` to use one of your skills. Keep typing to filter, then press Return. The skill's instructions go along with that one message.
- Press the up arrow in the message box to get your earlier messages of this chat back, newest first. The down arrow goes the other way and ends at what you had typed.
- The Mac does not fall asleep by itself while the model works. It can while a request waits for your answer, or when you close the lid.

## What a chat may do

The second button below the message box sets this for each chat. It also works during a reply.

| Choice | What happens |
|---|---|
| ask first | Reads in its folder. Asks before it changes or runs anything. |
| allow edits | Also changes files in its folder. Still asks for commands. Not offered for "whole Mac", because undo does not work there. |
| allow safe actions | Also does what loses nothing, anywhere on this Mac. See the list below. Asks for everything else. |
| bypass permissions | Changes, deletes and runs anything on this Mac without asking, also outside its folder. A request that already waits is allowed too. |

**With bypass, a mistake of the model happens at once.** Undo covers only the chat's folder. Every chat asks first again after the app was closed.

### Safe actions

| Without asking | Asks first |
|---|---|
| Reads, lists and searches files and folders | Deletes, empties or overwrites a file, or moves it to the Trash |
| Makes, copies, moves and renames files, never over an existing one | Opens passwords, keys, `.env` files, hidden folders or Library |
| Edits files while undo works | Edits files in a chat for the whole Mac, because undo does not work there |
| Runs `git status`, `log`, `diff`, `add` and `commit` | Runs `git push` and all other git commands |
| Searches the web and opens web pages | Runs scripts, tests, builds, installs, uploads and `sudo` |

- Only commands that Tiled knows run without asking. A command with a variable, a loop or an unknown option asks, even when it is harmless.
- **Undo covers only the chat's folder.** This mode can also move files and change parts of files outside it. Those changes do not come back with undo.
- **The model can read your files and open web pages.** A web page with hidden instructions could make it put text from a file into a web address. Use ask first for work with private documents.
- Private files are recognized by name and place. A password in a file with an ordinary name is not recognized.
- Tiled checks a command just before it runs. If another program changes the same files at that moment, the check can be out of date.
- `git log` and `git show` can print a private file that was committed once and removed later.

## Approving from a notification

When a chat needs an answer while you are in another app, a notification shows the request with `Approve` and `Deny`. Click the notification to open the chat.

- macOS asks once whether Tiled may send notifications, when a chat first works in a folder. Allow it there, or later in System Settings.
- Notifications disappear after a few seconds and stay in Notification Center. To keep them on screen, choose the persistent style in System Settings. `settings` in the app has a button for it.
- A long command cannot be approved there, because part of it would be hidden. Click the notification to read all of it.

## Sessions

- The sidebar lists saved chats by folder, the one used last first. One click opens a chat with its history. The model remembers it, but must read it again first. That can take minutes in a long chat.
- Double-click a chat in the sidebar to add it beside the others. Up to three fit. Shift+Return does the same.
- Drag a chat by its top to move it. Double-click its top to minimize it into the sidebar. `×` or Cmd+W closes it. It goes on working either way.
- Drag the gaps to change sizes. Double-click a gap to reset it.
- The `…` beside a chat, or a right click, renames or deletes it. Deleting is final. The files in its folder stay.
- `+ new session` or Cmd+N starts another chat. The `+` beside a folder does the same in that folder.
- A chat goes on working while you look at another one. A green dot that stands still means that it waits for your answer. A blinking dot means that it works.
- Up to three chats can work at once. They must use the same model, because only one fits in memory.
- Quitting stops running replies. A request that was still open then is never run.
- If a folder was moved or deleted, its chats can still be read. To go on, choose the new folder.
- Undo in a folder waits until other chats in that folder are finished.

## Files and terminal

- The right side shows the folder of the active chat, with a terminal below it. It folds away while two or more chats are open. Click `files` or `terminal` to bring it back.
- One click previews a file. A double-click opens it in its normal app. Files that could run something are only shown in Finder.
- `changed` and `new` mark the files of the last reply that changed something.
- The terminal is yours. The model cannot see it or type in it. What you run there has no approval box and no undo. Each folder has its own, and quitting ends what runs in it.

## Skills

Skills are read from `~/.claude/skills` and `~/.agents/skills`. The app never changes them. The size beside each one shows how much of the chat it fills. Skills that need tools this app lacks do not fully work. In "just chat" a skill cannot open files or run its scripts.

## Changing the look

Open `settings` at the bottom of the sidebar, or press Cmd+comma. You can also edit `~/.config/tiled/theme.json`. The app updates when you save. If the file has a mistake, the app keeps the last working look and shows the problem.

```json
{
  "name": "Signal",
  "bg": "#162331", "pane": "#142333", "text": "#dce7f0",
  "hot": "#4bf90b", "ok": "#7fcfb6", "link": "#8dbcf5",
  "gap": 9, "corner": 22
}
```

## Where things are

| What | Where |
|---|---|
| Theme | `~/.config/tiled/theme.json` |
| Saved chats (`engine/data`), engine settings and log | `~/Library/Application Support/local.tiled.app` |
| Undo copies of the last 10 changed replies in all chats, and files that undo moved away (`undo/undone`) | `~/Library/Application Support/local.tiled.app/undo` |
| What the last changed reply of each chat changed | `~/Library/Application Support/local.tiled.app/records` |

Chats and undo copies stay on this Mac. Deleting a chat deletes its undo copy too. Undo copies hold complete copies of your folder, including private files in it.

## Building

Needs Node 24, Rust and the Xcode command line tools.

```bash
npm install
```

```bash
scripts/fetch-engine.sh
```

```bash
npm run tauri build
```

The app is then at `src-tauri/target/release/bundle/macos/Tiled.app`. Copy it to Applications. `src-tauri/target` grows to several GB and can be deleted at any time.

- `npm run dev` shows the page in a browser with a stand-in for the models.
- `npm test`, and `cargo test` in `src-tauri`, run the quick tests.
- `MODEL=<name> cargo test --test live -- --ignored --test-threads=1` checks approvals with a real model.
- `node src/run.ts --app --model <name>` in `../engine-test` runs the 10 sample jobs. Build the runner first with `cargo build --example job`.

## Removing it

Quit the app, then delete `Tiled.app` from Applications, `~/.config/tiled`, and these in `~/Library`: `Application Support/local.tiled.app`, `Caches/local.tiled.app`, `WebKit/local.tiled.app` and `Saved Application State/local.tiled.app.savedState`. The last three may not all exist. LM Studio and its models stay.
