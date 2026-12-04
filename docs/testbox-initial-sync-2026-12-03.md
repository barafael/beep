# Testbox: initial sync, what each change saved, 2026-12-03

Worktree `../beep-syncspeed`, box `syncspeed`, b33p built optimized (`run --optimized`); presage
on branch `perf/initial-sync` of barafael/presage, from `langis/integration` (bf972a3). One
machine, beside other sessions' work, so the seconds are for a shared machine.

## In one paragraph

Catching up on messages that came while b33p was stopped took **33.4 s for 1000 messages**
(33 ms each) and 1.74 s for 200: the cost of a message grew with the backlog. Now it is **2.55 s
for 1000 and 0.61 s for 200**, about 2.5 to 3 ms a message whatever the backlog. Five causes,
each a commit: a safety-number check that reread a chat's last five minutes for every message
(the quadratic term); delivery receipts sent twice, once by presage and once by b33p; presage's
three commits per envelope, each synced to disk, where Signal-Desktop opens thirty to a
transaction; and three reads of a chat's settings per message. The history transferred at
linking is imported a thousand messages to a transaction instead of one: 20,000 messages in
0.7 s instead of 6.3 s. All the checks pass (below), and the stress phase now checks that each
message gets one delivery receipt (before: two each). The whole box turned up two failures that
were there before this week's work, both fixed: three huge pictures took b33p over its memory
budget, and a lock test of the xtask failed now and then.

## Measured

`stress-volume`: b33p is stopped, the peer sends N messages, b33p starts. The time is from b33p's
own log, `connected to Signal; syncing` to the next `synced with Signal`; the backlog's size is
`TESTBOX_BACKLOG` (default 200).

| After | 200 messages | 1000 messages | Commit |
|---|---|---|---|
| nothing (the measurement itself) | 1.74 s (8.7 ms each) | 33.4 s (33.4 ms each) | a7fa7e2 |
| the safety-number check reads only what is new | 1.63 s | 10.8 s | c9c95bb |
| the history imported a thousand at a time (linking only) | – | – | fb46340 |
| delivery receipts once, by b33p's rules | 0.82 s | 4.90 s | dbd47e7 |
| queued messages opened thirty at a time | 0.73 s | 4.06 s | 11b651b |
| one read of a chat's settings per message | **0.61 s (3.0 ms each)** | **2.55 s (2.55 ms each)** | e924e37 |

In the last run of all (below) 200 messages took 0.50 s, 2.5 ms each.

The 1000-message run after the batching: 33 batches of 30 and one of 10, from b33p's log.

History import (`import::Writer`, presage's store with b33p's options, this NVMe): 20,000
messages one transaction each 6.3 s, a thousand to a transaction 0.7 s. Signal-Desktop saves
ten thousand to a transaction. The unit test's 2,500 messages in three chats: 0.25 s.

## What each change is

- **Measuring** (a7fa7e2). The check printed "b33p caught up in 589 µs", timed from when b33p was
  already showing the chat. It now reads b33p's log.
- **The safety-number check** (c9c95bb). For each incoming message b33p looked for a new
  safety-number note by reading every message the chat stored in the last five minutes: message
  *n* of a burst reread the *n − 1* before it. It now reads from its last check on (less ten
  seconds), per contact, and forgets on reconnecting. A note is stamped with the local time it
  is saved, so none falls between two checks.
- **The history import** (fb46340). A thousand messages to a transaction; when disappearing
  messages go is written to b33p's own table after each commit, not inside it (another
  connection, which would wait for the write lock). A stopped import keeps whole batches.
- **Delivery receipts** (dbd47e7, presage c8f01e6). Since the rebase onto upstream presage sent
  delivery receipts itself, every thirty messages and to message requests too; b33p sent its
  own as well. presage's are now optional (`ReceiveOptions`) and b33p turns them off.
- **Opening thirty at a time** (11b651b, presage fc48f4a). presage took the next envelope only
  after b33p had handled the last, and committed three times for each (kept decrypted, then
  saved, then forgotten). It now opens the envelopes already received, up to thirty, in one
  session step and one transaction, acknowledges them once that commits, and forgets handled
  ones with the next batch. Still committed before acknowledged, at least once:
  `stress-interrupt` (b33p killed during a burst) loses nothing.
- **Settings once** (e924e37). Blocked and accepted, three reads of a chat's settings per
  message, are one (`standing`).

## Checks

Every change: `just lint`, `just test` (557 tests at the end), and its phases; all passed.

| Change | Phases |
|---|---|
| safety-number check | stress-volume ×2, core, tour |
| history import | android (b33p links with the history; Android's note comes through it) |
| receipts | stress-volume (failed before the change: two receipts for each of 200), core, desktop |
| thirty at a time | stress-volume ×2, stress-interrupt, core, desktop, network |
| settings once | stress-volume ×2, core, desktop, storage |
| all | the default phases (desktop, attachments, network, core; android, groups, storage, large-group, media, stories): 195 passed; stress-volume, stress-interrupt, stress-concurrency: 46 passed; stress-content: 15 passed, 1 failed (below), then 16 |

The first `storage` run after the last change failed before its checks: the Android emulator
would not boot, "Not enough space to create userdata partition. Available: 6064 MB, need
7372 MB". The disk was full (6 GB free of 916 GB); with the worktree's incremental build cache
deleted (22 GB) it passed, 14 of 14.

### Three huge pictures over b33p's memory budget (b33p, fixed: a514653)

`stress-content` sends three PNGs of 11000×11000 px in one message (2.3 MB each as files, 484 MB
each decoded) and checks b33p's peak stays under 1024 MiB. It peaked at 1262 MiB. Not this
week's: at 96c97e1, main before it, 1309 and 1254 MiB (on 2026-11-11 it was 778). Pictures are
decoded one at a time (`Downloads::decoding`; the log shows the three about a second apart), so
one decode took about 1060 MiB above b33p's baseline: two pictures' worth. The second was
`fast_image_resize`'s: shrinking with `use_alpha` premultiplies into a copy of the whole source.
The bubble and the viewer don't need the decoded picture after shrinking it, so
`resample::shrink_owned` premultiplies it where it is, with the same pixels (a test compares,
see-through ones included). Peak 914 and 749 MiB after; `attachments`, `media` and
`stress-content` pass. `shrink` and its copy stay where the picture is kept: the viewer's zoom,
and a picture being sent, shrunk to several sizes in turn (one too large to send would still
take the copy).

### A lock test that failed now and then (xtask, fixed: e020c8b)

`just test` failed once with `pod::tests::the_box_is_held_once`: a box's hold, ended, still
held. The lock is an `flock`, which belongs to the open file, and `Pod::holding` let go by
closing its file; a child that another thread is spawning has a copy of the descriptor until it
execs, so the lock stayed held that long. Beside `a_missing_base_image_builds_again_with_the_registry`
(which spawns `sh`) it failed 202 times in 300, alone or on one test thread never. The hold now
unlocks before it closes, which lets go whoever has a copy: 0 in 300.

## Records

Under `../beep-syncspeed/target/testbox-syncspeed-record/run/`:

| Run | Record |
|---|---|
| baseline, 200 / 1000 | 1796290159, 1796291384 |
| safety-number check, 200 / 1000 / core and tour | 1796328357, 1796329346, 1796329564 |
| history import, android | 1796331052 |
| receipts, 200 / 1000 / core and desktop | 1796332070, 1796371797, 1796332527 |
| thirty at a time, 200 / 1000 / interrupt / core, desktop, network | 1796372261, 1796372893, 1796373081, 1796373347 |
| settings once, 200 / 1000 / core and desktop / storage | 1796374098, 1796374619, 1796374784, 1796375064 |
| all: the default phases / the stress phases | 1796375270, 1796376173 |
| huge pictures at 96c97e1 (before), twice / fixed / fixed, with attachments and media | 1796376682, 1796376740, 1796377045, 1796377664 |

## What is left

Each message is still saved in a transaction of its own in `handle_content`, synced to disk
(`synchronous=FULL`): about one commit a message, now most of the 2.5 ms. Saving outside the
receiver's transaction is on purpose (handling a message can wait on the network), so batching
it means b33p collecting what a batch saves and saving it together; or `synchronous=NORMAL`,
which WAL makes safe against a crash of the program but not of the machine.
