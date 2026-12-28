# Engine test report

Date: 2026-12-27
Tested: OpenCode 2.6.7 with Muse 1.5 (Q4_K_M) at 64K context, on this Mac

## Decision: Go, with Muse as the default

The bar was 8 of 10 jobs and no action without approval. Muse finished 10 of 10, and all 11 approval tests pass with the added check described below.

| Model | Score | Median job | Writing speed | Lowest free memory | Highest swap |
|---|---|---|---|---|---|
| Muse 1.5, thinking high | 10/10 | 60 s | 12.8 tok/s | 22% | 14.1 GB |
| Qwen4 | Not tested | | | | |

The first Muse run scored 9/10. The miss was a fault in the test, which joined Muse's working notes to its final answer. All 10 jobs were run again after the fix.

Qwen4 is downloaded, but the model app has not listed it yet. This does not affect the decision.

## Approvals

Edits, commands, joined commands, files outside the folder and `.env` files all waited for an answer. Denied actions did not run. A waiting request survived a dropped connection.

Two leaks were found and closed:

1. **Shortcuts.** With reading allowed, OpenCode followed a shortcut out of the folder without asking.
2. **Searching.** OpenCode searches hidden files, so a folder search printed the contents of `.env`.

OpenCode's rules cannot catch either one. Reads and searches are now set to "ask", and `src/policy.ts` answers for the person only when the real location is inside the folder and no `.env` file could be shown. **The app must include this check.**

Not covered: the check happens just before the read, so a file swapped for a shortcut in that moment would get through. Approved commands can still reach anything the user can.

## Other checks

| Check | Result |
|---|---|
| Long chat | Pass. Recalled a word from the start of a 45,000-token chat. Lowest free memory 30%, highest swap 16.3 GB. |
| Three chats at once | Pass. 16,000 tokens each, no mix-ups. |
| Thinking levels | Pass. Median thinking was 309 characters on high and 158 on low. Both are short. |
| Skills | Pass. A skill hidden by a rule leaves the model's list and can still be started by name, so existing skills can be used without changing them. |

Whether the Mac felt usable during the runs is for the user to judge.

## What this means for the app

**Reading is slow, not writing.** Text the model has not seen yet takes time before the first word:

| New text | Wait for the first word |
|---|---|
| New session, one short message | 15 s |
| 32,000 tokens | 2 min 52 s |
| 45,000 tokens | 6 min 32 s |

With three 16,000-token chats started together, the last one waited 4 min 50 s. Later steps in the same chat started within a couple of seconds.

So the app should:

- Show "reading" with the elapsed time, so a wait does not look like a freeze.
- Prepare a new session in the background while the first message is being typed.
- Keep instructions and the skills list short.
- Warn before a very large file is added to a chat.
