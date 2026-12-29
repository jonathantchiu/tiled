# Split view, files, terminal, skills and settings: decisions and known gaps

The last two steps of the [design](../specs/2026-12-27-local-ai-app-design.md) were built together, without a plan of their own. Renaming, deleting and early loading of the model were added.

## Decisions

- **Skills:** the app adds a skill's instructions to one message itself, instead of using the engine's skill tool. The model needs no list of skills, which would cost about 6,500 tokens in every chat. No skill is always on. Cost if wrong: a skill must be picked again for a later message when the model has forgotten it.
- **Skills without a description:** the first normal paragraph is shown instead, so such skills work unchanged.
- **Skills in "just chat":** the message says that there are no tools. Without that, Qwen4 wrote tool calls as text.
- **Models:** each chat keeps its own model. A chat with another model waits while one works. This was decided with sessions and differs from the design.
- **Terminal:** built on the system's own calls. A terminal belongs to a folder, not to a chat. "Just chat" uses the home folder.
- **Files that run:** programs, scripts, installers and links are shown in Finder and not opened, because a model may have written them.
- **Early loading:** the model loads when typing begins, but never while another chat works, and never against the memory warning.
- **Deleting:** needs a second click and cannot be undone. Files that undo moved away stay.

## Known gaps

- A double-click opens nothing when there is no room for another chat. The app says why.
- Chats on screen are not restored after a restart.
- Terminals end with the app, and their text is not kept.
- The files pane cannot rename, move or delete files.
- The gaps of [sessions](2026-12-28-app-sessions-decisions.md) still stand, except renaming and deleting.

## How it was checked

- Quick tests: 54 for the page and 152 for the app.
- A script drove the real window with Qwen4: a skill, an edit with approval, the marks and preview of files, the terminal with `vi` and 200,000 lines of output, two chats, minimizing, dragging, two palettes, renaming and deleting.
- The live approval tests were not run again. The approval rules did not change.
