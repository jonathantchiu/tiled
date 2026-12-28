# Tiled sessions: decisions and known gaps

Decisions made while building, in order. Each says why, and what it costs if it was wrong. The decisions approved before building are in the [plan](2026-12-28-app-sessions.md).

## Decisions

- **Setup:** the work happens in a separate checkout instead of switching branches in the shared folder — other work may use that folder — cost if wrong: none
- **Task 1:** undo records and reopening chats went into one commit — undo no longer checks its list by itself, so a commit in between would have been unsafe — cost if wrong: none
- **Task 2:** the app's note on a saved chat is stored under "app", not under the app's name — the name is provisional and may appear in two files only — cost if wrong: none
- **Task 2:** after "bring the changes back", the model is told that in its own words — version one said "I undid", which would mislead it — cost if wrong: none
- **Task 4:** the menus, the start page and the model names are files of their own — the start page and the chats both use them — cost if wrong: none
- **Task 4 and 5:** the sidebar and the chats were built together — chats cannot be reached without a sidebar — cost if wrong: one larger commit to review
- **Final:** all 12 review findings were fixed, also the 7 minor ones — each could lose text or files, or left a button dead — cost if wrong: a slightly larger set of fixes
- **Final:** a send and a model change in the same chat wait for each other, but no test covers that — it needs the app window — cost if wrong: two models could load at once in a rare moment
- **Final:** the undo list says "maybe changed again since" — after a crash nobody knows when the reply ended — cost if wrong: none
- **Final:** a reply that was cut off after changing files replaces the undo of the reply before it — each chat offers one undo — cost if wrong: the older undo is gone after a crash
- **Final:** the behaviors listed under known gaps stand — they are rare or by design — cost if wrong: as stated there
- **Final:** the real window was driven by a script inside its page — macOS did not allow screen recording for this work — cost if wrong: a visual fault that only the real window shows would be missed
- **Final:** after the review fixes, the live tests ran again with Qwen4 only, and the 10 sample jobs ran with Muse — both passed all live tests before the fixes, and the jobs use the changed code with Muse — cost if wrong: a fault that only Muse shows in one of the approval tests

## Known gaps, not fixed

- When a chat that is not on screen fails, its dot only disappears. The reason is shown when you open it.
- A chat that was stopped for repeating a failing step says only "Stopped" after it is reopened.
- Choosing a new folder for a chat drops its old undo, because the copy belongs to the old place.
- Undo waits until other chats in the same folder are finished.
- Chats cannot be renamed or deleted yet. The design does not mention it.
- The gaps of [version one](2026-12-27-app-one-chat-decisions.md) still stand, except the unused title request, which is gone, and lost history.
