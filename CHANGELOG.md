# Changelog

The release workflow takes a version's notes from here (the section headed with its number).

## Unreleased

### Faster

- Starting and reading are faster on large accounts: b33p indexes the stored messages by chat
  (once, on the first start), so unread counts, the newest message of each chat and history
  pages no longer read through every chat's messages.
- Typing, reactions, receipts and downloads redraw only what they change, not every message
  of the open chat; long selections, catching up with a chat open and loading older pages no
  longer slow down with the size of the chat.
- Searching a chat, gathering its media and loading sticker packs no longer hold up
  everything else, and a new search stops the one before it.
- Sending a message with a large attachment no longer holds up everything else: messages,
  edits, reactions and deletions still go out in order, one after another, while read receipts,
  typing and older pages carry on.
- A new message, someone typing or a reaction redraws its chat's row in the list, not the whole
  list; a page of older messages goes in above in one go.
- Pictures take less memory (stickers and link previews are decoded at the size they show),
  and downloaded pictures beyond about 160 MB are let go of, oldest first, and downloaded
  again if they show again. The window no longer redraws all the time while offline.
- Pictures, voice messages and files are downloaded once: b33p keeps them on disk, encrypted
  under the database's key, and shows them from there after a restart, in the picture viewer,
  and when saving or opening them; what b33p sends is never downloaded again. Pictures show
  from a copy at the size of the chat, which takes a fraction of the time the original does.
  At most about 2 GB of originals are kept, those used longest ago going first; a message's
  attachments go with it (deleted, or disappearing), and all of them with the account.
- Photos go out as Signal's apps send them: at most 1600 pixels and about 1 MB, rather than as
  the camera took them (a phone photo was 5 to 10 MB). Everyone in the chat, and your phone,
  downloads them that much faster. Settings → High-quality pictures sends up to 4096 pixels and
  3 MB, as Signal's own setting does. Pictures without transparency go as JPEG.
- Pictures b33p sends carry a blurred stand-in (a blurhash), as Signal's apps' do, which
  receivers show at the picture's size until it has downloaded.
- A photo shows in a chat about three times sooner the first time (scaled to the bubble with
  `fast_image_resize` rather than `image`'s resize: 30 ms rather than 295 ms for 12 MP).
- Pictures, stickers, voice messages and long texts download as they come (up to 25 MB each),
  as in Signal's apps, so a chat shows them at once when opened. Not in message requests;
  files, videos and audio still wait to be asked for.

### New

- In groups, the pictures of the members who read up to a message of yours show under it (up
  to three, the rest counted), as in Signal's apps.
- **Info** in a message's menu shows whom a message of yours reached, and when each read it.
- Pictures and videos sent together show as a grid; a click opens the one clicked.
- Animated stickers play (not with reduced motion, nor while the window isn't focused).
- The tray icon shows how many messages are unread, and so does the taskbar button on Windows.
- On Windows, b33p installs itself when started from the zip, with a Start menu entry and an
  Installed apps entry that removes it again.
- On Windows, **Check for updates** in Settings (off unless you turn it on) offers a newer,
  signed release from GitHub with **Update and restart**.
- **Start** on the start-up screen while catching up: the chats show at once, and the rest
  comes in as they do.
- A chat with many unread messages opens at the first of them; a ↓ button goes back to the
  newest message, with how many came since.
- Tooltips on icon buttons, and the time of a message inside a run when pointed at.
- A **⋯** button beside each message opens its menu; **+** in the reaction bar reacts with any
  emoji.
- A full emoji picker, with search and the ones used lately; emoji go where the caret is.
- Seeking in audio and voice messages.
- ↑, ↓ and Enter in the chat list's search.
- Leaving a group, blocking or deleting a message request and deleting for everyone ask
  first, in the same dialog as unlinking.
- Failures say whether trying again may help: the error offers **Try again** when it may;
  messages Signal refused and attachments gone from the server aren't offered again.
- A long message (past 800 characters) shows its first ten lines and **Read more**, as in
  Signal's apps, instead of a screenful of one message to scroll past.
- A click on a quote shows the message it quotes, loading older messages if need be; a quoted
  message that isn't on this device says so instead.
- Pinned messages, as in Signal's apps: **Pin** in a message's menu, for 24 hours, 7 days,
  30 days or until unpinned; a bar above the chat shows them, newest first, and a click shows
  the message. Up to three per chat; in a group, if you may change its details.
- Photos open in b33p's own viewer, over the window: the wheel zooms (stopping at 100% on the
  way), dragging moves a zoomed photo, a double click switches between fitting and 100%, ← and
  → go through the chat's photos, and **Save** and **Open with…** are at hand.
- Stories to **My Story**, as in Signal's apps: **+ New** offers "My Story · N people" first,
  then your own story lists, then groups. It goes to your Signal connections, less those your
  phone's My Story settings leave out, in one request; your phone files it under My Story. Your
  own stories without a group, posted here or on the phone, show under "My Story". With stories
  turned off on the phone, b33p shows none either.
- Notifications per chat, in its details beside muting: only for mentions of you and replies
  to your messages, without the message text, or without a sound. Kept on this computer; the
  phone doesn't have these.

### Looks

- Times from the last hour say how long ago they were ("now", "5 min"), in chats and in the
  chat list.
- One look throughout: the same colours, text sizes, corners, spacing, shadows and motion
  everywhere, from one place (`ui/theme.slint`), following the desktop's colours as before.
- An accent colour of one's own (Settings → Appearance): the desktop's, or one of nine (blue,
  teal, green, yellow, orange, red, pink, purple, slate) for one's messages, selections,
  badges, links, buttons, switches and spinners.
- Icons instead of text symbols (play, pause, timer, verified, files), panels with a back
  arrow, banners with an icon, a b33p mark on the start-up screens.
- Chat previews of a photo, video, voice message, file or sticker, and changes of the
  disappearing-message timer, have an icon instead of an emoji (notifications keep theirs).
- The chat list's title row is as tall as the chat's header beside it.
- Stories as rings above the chat list, and a viewer over the whole window: a bar per story
  going on by itself, a click to go back or on, holding or Space to pause; past someone's last
  story it goes on to the next with unseen stories.

### Changed

- When your phone has link previews on, a link you send goes with a preview of its page even
  with b33p's own switch off: presage, which sends for b33p, now follows the account's setting
  as your phone keeps it. b33p's switch still decides the previews it builds itself.

### Removed

- The activity strip beside a chat and the activity calendar above it, with their two switches
  in Settings.

### Fixed

- The reaction bar over a message stays while the pointer moves onto it, and is drawn over the
  message above it rather than under its buttons.
- b33p no longer stops taking messages when many arrive at once while it reads the storage
  service (a large group's members all answering, say): it took none after the first few
  until restarted.
- Windows: Ctrl shortcuts (copy, paste, select all, b33p's own) work while a Korean input
  method is on; before, it swallowed them.
- Windows: b33p's window is kept out of screenshots, screen sharing and Recall, as it was meant
  to be all along: the request was made before the window existed, so it never took effect.
  **Settings → Privacy → Screen security** turns it off, as in Signal Desktop.
- The names offered for an @mention follow a name typed through an input method (Hangul,
  kana, pinyin) while it is composed, not a syllable behind.
- Long messages reach phones: past 2000 characters the text goes out as Signal's apps send
  it, the first part inline and the whole as a text attachment. A phone dropped a message
  with more inline as invalid, and its sync of your own long message too.
- No typing indicator is sent to Note to Self, where there is no one to see it.
- A message added to a run no longer leaves the one before it showing a time and ticks.
- Link-preview pictures show as soon as they have downloaded.
- The sender pictures in a group's messages appear when they arrive.
- Actions on a message can no longer hit a neighbouring one when messages come in meanwhile.
- Changing a chat's settings no longer goes back on another change made at the same moment.
- Esc also closes the join dialog and the dialogs that ask first.
- Two messages you send within the same millisecond no longer take each other's place.
- Attachments the CDN no longer has (it keeps them some 45 days, so most older ones) say
  they are no longer available on Signal's servers, instead of an HTTP 404 error, and are
  not asked for again. A busy or failing CDN (503, 429) no longer leaves an attachment
  failed for good: it is tried again when it shows again.
- Two messages at the same millisecond in one chat are both kept: one that arrived at the moment
  someone else's did, or went out at the moment one came, is no longer lost when b33p restarts.
  Of two sent from one person's two devices at the same moment, the first stays, and is still
  the one shown after a restart.
- A message deleted for yourself on another device goes from the open chat at once.
- Reactions, replies, deletes and further edits to an edited message work; they were dropped,
  and replies quoted the text before the edit.
- b33p no longer crashes drawing emoji on Debian 12 with Noto Color Emoji installed.
- A chat with someone new is titled with their name as soon as it is known, not with a code.
- A message that couldn't be sent for want of a connection says so in words, and the banner
  goes once Retry sends it.
- Receipts for edited messages work as in Signal's apps: an edit of yours shows its own ticks,
  delivered and read, and an edit someone else makes is read, and they're told so, like a new
  message.

## 0.2.0

The first release for others to try. Downloads for Linux (AppImage, .deb, tarball), macOS
(.dmg) and Windows (.zip), each for x86_64 and arm64; see the README for what each needs.

### When something goes wrong

- A failure at the start has a screen of its own that says what happened and what helps:
  **Try again**, **Start over** (deletes the messages stored here and links anew, after asking),
  or, when the system keyring is locked on the first start, **Use a password instead**. A
  keyring that isn't unlocked yet at login is tried again by itself.
- "Forgot your password?" on the unlock screen, and **Unlink this device** in Settings.
- Only a wrong password reads as one: data saved by a newer b33p, or one this build can't read,
  says so, and nothing suggests deleting it.
- Linking again after the phone removed this device keeps the messages here, also when the
  history transfer fails or is cut off.
- A second b33p can't open the same data (it would break decryption for both).
- Error messages say what to do; the banner shows them whole.
- The chat list says when Signal is out of reach, and while it catches up.

### New

- The device links as "b33p on <computer name>", and the name can be changed on the link
  screen and in Settings (it is used the next time this device is linked).
- Settings → About: the version, the source code, the log folder and where to report a problem.
  `b33p --version`, `--help`.
- A log file (`logs/b33p.log` in b33p's local data folder), with every line scrubbed of
  messages, names, numbers and IDs, so it can go with a bug report.
- Select text in messages, and pick several messages to copy, forward or delete together.
- Send a failed message again from its bubble.
- Groups: set and remove the picture; invite links (show, copy, turn on or off, reset, approve
  requests); join a group from a link.
- One start-up screen until the messages that came meanwhile are in.

### Safer

- Photos are sent without their EXIF and XMP data.
- What senders send is treated as untrusted: only what Signal's own apps accept is taken, sync
  messages only from our own devices, and everything from blocked people is dropped, in groups
  too. Only a message's author can delete or edit it, and deleting for everyone erases its
  content.
- Link previews only over https, to the internet.
- Names, numbers and IDs stay out of the log.

### Platforms

- Linux builds run on Debian 12, Ubuntu 23.04, Fedora 38 and newer (they needed Ubuntu 24.04's
  libraries before). The AppImage follows the GTK theme on GNOME and Xfce.
- Windows: the program has its icon and version; notifications show the icon;
  `b33p.exe --unregister` removes its registry entries before deleting it. The zip explains
  SmartScreen.
- macOS: the shortcuts are labelled with ⌘, ⌥ and ⇧, and the notification settings, which
  don't work there yet, are gone.

### Known limits

- macOS has no notifications yet, and its builds aren't notarized (see the README).
- Renaming a device that is already linked waits for the next link.
- Calls and payments are out of scope.
- See [PLAN.md](PLAN.md) for what is still missing.

## 0.1.0

The first build: linking with the message history, reading and sending, groups, attachments,
stories, notifications and the tray.
