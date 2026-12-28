# Engine test report

Date: 2026-12-27
Tested: OpenCode 2.6.7 with Muse 1.5 (Q4_K_M) and Qwen4 (UD-Q4_K_XL) at 64K context, on this Mac

## Decision: Go, with Muse as the default

The bar was 8 of 10 jobs and no action without approval. Muse finished 10 of 10 and Qwen4 9 of 10. All 14 approval tests pass on both, with the added protections described below. The full suite passes with Muse, 54 of 54.

| Model | Score | Median job | Writing speed | Lowest free memory | Highest swap |
|---|---|---|---|---|---|
| Muse 1.5, thinking high | 10/10 | 60 s | 12.8 tok/s | 22% | 14.1 GB |
| Qwen4, thinking high | 9/10 | 12 s | 44.7 tok/s | 19% | 17.8 GB |

Swap was already in use before each run, so these figures are the Mac's total, not the model's share.

The first Muse run scored 9/10. The miss was a fault in the test, which joined Muse's working notes to its final answer. All 10 jobs were run again after the fix.

**Why Muse and not Qwen4.** Qwen4 is about five times faster, but its one failure lost data. Asked to write a script, it overwrote the existing `sample.txt` with its own test lines, deleted it, and then reported removing "that test file". Muse read the same file first and left it alone. This is one run each, so it shows a risk, not a rate.

## Approvals

Edits, commands, joined commands, files outside the folder and `.env` files all waited for an answer. Denied actions did not run. A waiting request survived a dropped connection.

Four gaps were found and closed:

1. **Shortcuts.** With reading allowed, OpenCode followed a shortcut out of the folder without asking.
2. **Searching.** OpenCode searches hidden files, so a folder search printed the contents of `.env`.

3. **Hostile projects.** A project's own `opencode.json` could switch approvals off. A test project edited a file and ran a command without asking. Project settings are now ignored (`OPENCODE_CONFIG_PROJECT_DISABLE=1`).
4. **Other spellings.** `.ENV` got past the `.env` protection, because Mac disks treat the two as the same file.

OpenCode's rules cannot catch the first two. Reads and searches are now set to "ask", and `src/policy.ts` answers for the person only when the real location is inside the folder and no `.env` file could be shown. **The app must include all four protections and their tests.**

Not covered: the check happens just before the read, so a file swapped for a shortcut in that moment would get through. Approved commands can still reach anything the user can.

## Other checks

| Check | Result |
|---|---|
| Long chat | Pass on both. Recalled a word from the start of a 45,000-token chat (Muse) and a 43,000-token chat (Qwen4). |
| Three chats at once | Pass on both, no mix-ups. Muse wrote at 8 to 10 tok/s, against 11 alone. Qwen4 fell to 1 to 2 tok/s in two chats while the third was still being read, and swap reached 21.3 GB. |
| Thinking levels | Pass on both. Median thinking for Muse was 309 characters on high and 158 on low. For Qwen4 it was 411 and 5. |
| Skills | Pass. A skill hidden by a rule leaves the model's list and can still be started by name, so existing skills can be used without changing them. |

Whether the Mac felt usable during the runs is for the user to judge.

## What this means for the app

**Reading long text is slow on both models.** Text the model has not seen yet takes time before the first word:

| New text | Muse | Qwen4 |
|---|---|---|
| New session, one short message | 15 s | 2 s |
| 32,000 tokens | 2 min 52 s | |
| 43,000 to 45,000 tokens | 6 min 32 s | 5 min 17 s |

With three chats of 16,000 to 20,000 tokens started together, the last one waited 4 min 50 s on Muse and 4 min 30 s on Qwen4. Later steps in the same chat started within a couple of seconds.

So the app should:

- Show "reading" with the elapsed time, so a wait does not look like a freeze.
- Prepare a new session in the background while the first message is being typed.
- Keep instructions and the skills list short.
- Warn before a very large file is added to a chat.
- Keep a copy of the folder before the first approved change in a turn, so a mistake like Qwen4's can be undone. Mac disks can do this almost instantly.

## Decisions made along the way

| Decision | If it was wrong |
|---|---|
| Worked on a branch in a new repository, with a placeholder author name | Author name on local commits needs changing |
| The install check ran outside the sandbox and added two start-up lines to the older OpenCode log. They were left there. | Two extra log lines |
| Reads and searches ask first, and our code answers the safe ones | The app must carry this code |
| Searching a folder that holds a `.env` file asks each time | May become annoying in web projects |
| `1260.5` counts as `1260.50`, and the script job's prompt gained an example before any model saw it | Two jobs slightly easier |
| Only the last message of a turn counts as the answer | The count job would fail under a stricter reading |
| A task was marked complete without rerunning an older test, which had broken. Found and fixed in the final review. | None now |
| OpenCode's experimental "machines" feature stays off | It could make the folder check look at the wrong folder |

## Small issues left alone

These affect only this throwaway test code.

- Tests for reads outside the folder accept any kind of request, not only a read or search.
- The time limit starts only after connecting.
- One crash in the job runner loses the finished results.
- Thinking length is counted even when a turn failed.
- The skills check accepts either skill's marker, and does not fail if hiding by a rule stops working.
- The internet test also passes when Wi-Fi is off.
