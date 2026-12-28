# Tiled

A Mac app for chatting with AI models that run on this Mac. A model can read files, edit files and run commands in a folder you choose. It asks before it changes or runs anything.

It needs LM Studio with these two models downloaded:

- `muse-glimmer-1.5-30b-uncensored`
- `qwen4-35b-a3b-uncensored-heretic-v3`

## Using it

- Pick a folder, or "just chat", and write a message. The first message waits for the model to load.
- When the model wants to change a file or run a command, a box shows exactly what. Press `y` to allow or `n` to deny. The keys work only while the message box is empty.
- **Read a command before you allow it.** A command runs with your full access and can reach files outside the folder. Undo covers only the chosen folder.
- After a reply that changed files, `undo` shows what will change back before it does anything.
- A command that takes longer than 2 minutes goes on in the background. The chat stays busy until it ends. Stopping, denying another request or leaving the chat ends the command too.
- The Mac does not fall asleep by itself while the model works. It can while a request waits for your answer, or when you close the lid.
- Chats are not saved. They end when you start a new session or quit.

## Changing the look

Edit `~/.config/tiled/theme.json`. The app updates when you save. If the file has a mistake, the app keeps the last working look and shows the problem.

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
| Undo copies of the last 10 changed turns, and files that undo moved away (`undo/undone`) | `~/Library/Application Support/local.tiled.app/undo` |
| Engine data and log | `~/Library/Application Support/local.tiled.app` |

Undo copies hold complete copies of your folder, including private files in it.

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
