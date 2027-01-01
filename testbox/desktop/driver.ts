// Signal-Desktop in the box, driven the way its mock-server tests drive it
// (ts/test-mock/playwright.node.ts, ts/test-mock/helpers.node.ts), answering JSON lines on
// DESKTOP_DRIVER_SOCKET: `{"id":1,"method":"...","params":{...}}` →
// `{"id":1,"result":...}` or `{"id":1,"error":"..."}` (testbox/tools `drivers::Desktop`).
// Run with Deno rather than Node, so that the image's build type-checks it against Playwright's
// types, lints and formats it; Playwright's Electron launcher runs on Deno's Node compatibility.
// Playwright and Electron at Desktop's versions (deno.json, checked against Desktop's
// package.json by testbox/desktop/Containerfile).

import process from 'node:process';
import electronBinary from 'electron';
import { _electron as electron, type Locator, type Page } from 'playwright-core';

/** What Desktop's CI mode puts on the renderer's global (ts/CI.preload.ts). */
interface SignalCI {
  waitForEvent(event: string, options: { timeout: number }): Promise<unknown>;
  getPendingEventCount(event: string): number;
  setMediaPermissions(): Promise<void>;
  openSignalRoute(url: string): Promise<void>;
}

declare global {
  var SignalCI: SignalCI;
}

const DESKTOP = '/opt/signal-desktop';

const socketPath = Deno.env.get('DESKTOP_DRIVER_SOCKET');
if (!socketPath) {
  throw new Error('DESKTOP_DRIVER_SOCKET is not set');
}

// `with-display` runs the driver on a display of its own, which Electron inherits.
if (!Deno.env.get('WAYLAND_DISPLAY')) {
  throw new Error('WAYLAND_DISPLAY is not set: run under with-display');
}

// The server half from the box's keys (testbox/tools `provision`); the run's half here.
const config = {
  ...JSON.parse(Deno.readTextFileSync('/keys/desktop-config.json')),
  // SignalCI's events (`SignalCI.waitForEvent`), as bootstrap.node.ts sets.
  ciMode: 'full',
  storagePath: '/home/desktop/data',
  // As bootstrap.node.ts sets it (`Date.now() + MONTH`): NODE_ENV=production is the packaged-app
  // environment (ts/environment.std.ts `PackagedApp = 'production'`), where 0 means expired, and a
  // date more than 31 days ahead counts as expired too (ts/util/buildExpiration.std.ts).
  buildExpiration: Date.now() + 30 * 24 * 60 * 60 * 1000,
};

/** How long a step may wait, as the checks' (xtask/src/checks/mod.rs `PATIENCE_MS`): also what
 * Playwright waits without a timeout of its own, rather than its 30 s, which Desktop overruns
 * under heavy disk writes (its composer took longer than that to show after a send). */
const PATIENCE_MS = 120_000;

/** The window, once `launch` has started Desktop. */
let window: Page | undefined;

function page(): Page {
  if (!window) {
    throw new Error('Desktop runs only after `launch`');
  }
  return window;
}

/** Not at the driver's start: the pod starts every container at once, and Desktop gives up
 * linking for good when the server isn't there yet ("[Provisioner] stopping, reason=Only socket
 * failed"). The xtask calls it once the server serves (xtask/src/checks/setup.rs `linking_desktop`). */
async function launch(): Promise<void> {
  const app = await electron.launch({
    // The package's default export is the binary's path (its index.js).
    executablePath: electronBinary as unknown as string,
    // Chromium's sandbox needs a setuid helper or user namespaces, which the container lacks.
    // Chromium's fake microphone (a tone), and no prompt for it: the container has no sound.
    args: [
      `${DESKTOP}/ci.js`,
      '--no-sandbox',
      '--use-fake-device-for-media-stream',
      '--use-fake-ui-for-media-stream',
      // Shared memory in /tmp: the pod's /dev/shm is 64 MB, which crashes renderers.
      '--disable-dev-shm-usage',
      '--ozone-platform=wayland',
    ],
    env: { ...Deno.env.toObject(), SIGNAL_CI_CONFIG: JSON.stringify(config) },
    locale: 'en',
    timeout: 120_000,
  });
  app.process().stdout?.pipe(process.stdout);
  app.process().stderr?.pipe(process.stderr);
  window = await app.firstWindow();
  window.setDefaultTimeout(PATIENCE_MS);
  // The first window may still be Desktop's loading page, which goes to the main page on its
  // own: SignalCI is there once that has happened (the wait ends with the navigation, and is
  // made again).
  const until = Date.now() + PATIENCE_MS;
  for (;;) {
    try {
      await window.waitForFunction(() => globalThis.SignalCI !== undefined, undefined, {
        timeout: Math.max(1, until - Date.now()),
      });
      break;
    } catch (error) {
      if (!String(error).includes('Execution context was destroyed') || Date.now() >= until) {
        throw error;
      }
    }
  }
  // The microphone, for voice messages: Desktop grants it only with `mediaPermissions` in its user
  // config (app/permissions.std.ts; Settings, "Allow access to the microphone"), which SignalCI
  // sets as Desktop's own tests do (ts/CI.preload.ts `setMediaPermissions`).
  await window.evaluate(() => globalThis.SignalCI.setMediaPermissions());
}

/** SignalCI's next `name` event, the oldest one it holds first (ts/CI.preload.ts `waitForEvent`).
 * Right after its start Desktop's window goes from its loading page to its main page, which
 * ends a script running in it ("Execution context was destroyed"): asked again then. */
async function signalCiEvent(name: string, timeoutMs: number): Promise<unknown> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    try {
      return await page().evaluate(
        ([event, timeout]) => globalThis.SignalCI.waitForEvent(event, { timeout }),
        [name, Math.max(1, deadline - Date.now())] as const,
      );
    } catch (error) {
      if (!String(error).includes('Execution context was destroyed') || Date.now() >= deadline) {
        throw error;
      }
      await new Promise((resolve) => setTimeout(resolve, 1_000));
    }
  }
}

/** How many `name` events SignalCI holds that nobody has taken yet. */
function signalCiPending(name: string): Promise<number> {
  return page().evaluate((event) => globalThis.SignalCI.getPendingEventCount(event), name);
}

/** The newest `name` event: SignalCI hands out the oldest it holds first. */
async function newestSignalCiEvent(name: string, timeoutMs: number): Promise<unknown> {
  let event;
  do {
    event = await signalCiEvent(name, timeoutMs);
  } while ((await signalCiPending(name)) > 0);
  return event;
}

/** Takes the `name` events SignalCI holds, so that the next one waited for is new. */
async function drainSignalCi(name: string, timeoutMs: number): Promise<void> {
  while ((await signalCiPending(name)) > 0) {
    await signalCiEvent(name, timeoutMs);
  }
}

/** A tab of Desktop's left rail, by test id: a tab's name carries its badge (NavTabs.dom.tsx
 * `NavTabsItem--${id}`). */
function navTab(tab: 'Chats' | 'Stories' | 'Settings'): Promise<void> {
  return page().getByTestId(`NavTabsItem--${tab}`).click();
}

function leftPane(): Locator {
  return page().locator('#LeftPane');
}

function timeline(): Locator {
  return page().locator('.module-timeline__messages__container');
}

/** The open conversation's pinned bar (PinnedMessagesBar.dom.tsx), while something is pinned. */
function pinnedBar(): Locator {
  return page().getByRole('region', { name: /^Pinned messages?$/ });
}

/** The open conversation's messages with `text`. */
function message(text: string): Locator {
  return timeline().locator('.module-message').filter({ hasText: text });
}

/** A downloaded picture (helpers.node.ts `getLoadedImagesInside`, Image.dom.tsx `data-loaded`). */
const LOADED_IMAGE = 'img.module-image__image[data-loaded="true"]';

/** The open conversation's typing bubble (TypingBubble.dom.tsx). */
const TYPING_BUBBLE = (): Locator =>
  timeline().locator('.module-message__container-outer--typing-bubble');

function enabledComposition(): Locator {
  return page().locator(
    '.ConversationView__composition-area [data-testid=CompositionInput][data-enabled=true]',
  );
}

async function typeAndSend(text: string): Promise<void> {
  const composition = enabledComposition();
  await composition.waitFor();
  const composer = composition.locator('.ql-editor');
  await composer.fill(text);
  await composer.press('Enter');
}

/** The newest message with `text`, hovered: what shows its buttons ("React to Message",
 * "Reply to Message", "More actions"; TimelineMessage.dom.tsx). By its own text, not a quote of
 * it: a reply quoting it has the text too, and was taken for it (7 Nov: Desktop pinned its own
 * reply, deleted a moment before but not drawn as deleted yet, whose menu then went away). */
async function hovered(text: string): Promise<Locator> {
  const found = timeline()
    .locator('[data-testid]')
    .filter({ has: page().locator('.module-message__text', { hasText: text }) })
    .filter({ has: page().getByRole('button', { name: 'More actions' }) })
    .last();
  await found.hover();
  return found;
}

/** Chooses `item` in the "More actions" menu of the message with `text`. */
async function fromMessageMenu(text: string, item: string): Promise<void> {
  const found = await hovered(text);
  await found.getByRole('button', { name: 'More actions' }).click();
  await page().getByRole('menuitem', { name: item, exact: true }).click();
}

/** Resolves to null, the methods' answer, once `locator` shows; rejects after `timeoutMs`. */
/** `text` as Desktop renders it: the names it inserts are wrapped in Unicode isolation marks
 * (U+2068 FIRST STRONG ISOLATE, U+2069 POP DIRECTIONAL ISOLATE), which may stand between any two
 * of its characters. `whole` matches all of an element's text, not a part. */
function rendered(text: string, whole: boolean): RegExp {
  const marks = '[\u2068\u2069]*';
  const pattern = [...text].map((character) => RegExp.escape(character)).join(marks);
  return new RegExp(whole ? `^${marks}${pattern}${marks}$` : pattern);
}

/** Desktop's disappearing-timer presets by their seconds, as expirationTimer.std.ts formats
 * them (`DEFAULT_DURATIONS_IN_SECONDS`, humanize-duration in English; zero is "Off"). */
const TIMER_LABELS = new Map<number, string>([
  [0, 'Off'],
  [4 * 7 * 24 * 60 * 60, '4 weeks'],
  [7 * 24 * 60 * 60, '1 week'],
  [24 * 60 * 60, '1 day'],
  [8 * 60 * 60, '8 hours'],
  [60 * 60, '1 hour'],
  [5 * 60, '5 minutes'],
  [30, '30 seconds'],
]);

/** Opens, in the Stories tab, the story with `text` among those the group `from` names: its row
 * (StoryListItem), then the viewer, which shows the text in a TextAttachment. */
async function openStory(from: string, text: string): Promise<void> {
  await navTab('Stories');
  await page()
    .locator('.StoryListItem')
    .filter({ hasText: rendered(from, false) })
    .first()
    .click();
  await page()
    .locator('.StoryViewer__container')
    .getByText(rendered(text, false))
    .first()
    .waitFor();
}

/** Opens the story and its replies (StoryViewer.dom.tsx `StoryViewer__reply`, "Reply to Group"
 * for a group's): the modal with the reaction picker and the composer. A press that leaves the
 * modal hidden (the viewer opened on another story, or paused instead) has the story closed
 * and opened again, a few times. */
async function openStoryAndReplies(from: string, text: string): Promise<Locator> {
  // A modal closed before stays in the DOM, hidden: the visible one is the open one.
  const modal = page().locator('.StoryViewsNRepliesModal:visible').first();
  for (let attempt = 0; attempt < 3; attempt += 1) {
    await openStory(from, text);
    const reply = page().locator('.StoryViewer__reply');
    if (attempt === 0) {
      await reply.click();
    } else {
      await reply.dispatchEvent('click');
    }
    try {
      await modal.waitFor({ state: 'visible', timeout: 5_000 });
      return modal;
    } catch {
      await closeStory();
    }
  }
  await openStory(from, text);
  await page().locator('.StoryViewer__reply').click();
  await modal.waitFor({ state: 'visible' });
  return modal;
}

/** Closes what `openStory` and its modal left open, and goes back to the chats. */
async function closeStory(): Promise<void> {
  await page().keyboard.press('Escape');
  await page()
    .getByRole('button', { name: 'Close' })
    .first()
    .click({ timeout: 5_000 })
    .catch(() => {});
  await navTab('Chats');
}

/** Leaves a story half made, its editor and its send dialog, so that the next call finds the
 * chats: best effort, each step only if it is there. */
async function discardStory(): Promise<void> {
  const escape = () => page().keyboard.press('Escape');
  const discard = () =>
    page().getByRole('button', { name: 'Discard', exact: true }).first().click({ timeout: 5_000 });
  const steps = [escape, escape, discard, discard];
  for (const step of steps) {
    await step().catch(() => {});
  }
}

/** The open group's "Edit group" dialog, from its settings' header: its title, `old_title`. */
async function openEditGroup(old_title: string): Promise<Locator> {
  await openGroupSettings();
  await page()
    .locator('[data-testid=ConversationDetailsHeader]')
    .getByRole('button', { name: old_title })
    .click();
  return page().getByRole('dialog', { name: 'Edit group' });
}

/** The open group's settings: More Info, Group settings. */
async function openGroupSettings(): Promise<void> {
  await page()
    .locator('.Inbox__conversation-stack')
    .getByRole('button', { name: 'More Info' })
    .click();
  await page().getByRole('menuitem', { name: 'Group settings' }).click();
}

/** Chooses the avatar editor's first preset whose picture is drawn (its background set): one
 * clicked before is selected without a picture to save, and Save stays disabled
 * (AvatarEditor.dom.tsx `avatarBuffer`, BetterAvatar.dom.tsx `backgroundImage`). */
async function choosePreset(scope: Page | Locator): Promise<void> {
  await scope.locator('.AvatarEditor__avatars > [style*="url("]').first().click();
}

async function appears(locator: Locator, timeoutMs: number): Promise<null> {
  await locator.first().waitFor({ timeout: timeoutMs });
  return null;
}

/** Resolves to null once nothing matches `locator`; rejects after `timeoutMs`. */
async function gone(locator: Locator, timeoutMs: number): Promise<null> {
  await locator.first().waitFor({ state: 'detached', timeout: timeoutMs });
  return null;
}

/** helpers.node.ts `acceptConversation`, if the conversation is a message request. */
async function acceptIfRequest(): Promise<void> {
  // A request shows its bar, an accepted conversation an enabled composer: whichever comes.
  const actions = page().getByTestId('message-request-actions');
  await actions.or(enabledComposition()).first().waitFor();
  if (!(await actions.isVisible())) {
    return;
  }
  await actions.getByRole('button', { name: 'Accept' }).click();
  // Accepted, or asked to confirm first: whichever shows (the composer is enabled once accepted).
  const dialog = page().getByRole('alertdialog', { name: 'Accept request?' });
  await dialog.or(enabledComposition()).first().waitFor();
  if (await dialog.isVisible()) {
    await dialog.getByRole('button', { name: 'Accept' }).click();
  }
}

interface Text {
  text: string;
}
interface Timeout {
  timeout_ms: number;
}

/** Whether `app-loaded` was taken from SignalCI already (`inbox`). */
let appLoaded = false;

/** The calls, by `drivers::Desktop`'s method names, with their params. */
const methods = {
  launch: async () => {
    if (window) {
      throw new Error('Desktop runs already');
    }
    await launch();
    return null;
  },
  /** The `sgnl://linkdevice` URL the link screen shows now. Desktop renews it whenever its
   * provisioning socket is closed, and SignalCI keeps every one, handing out the oldest first
   * (ts/CI.preload.ts `completedEvents`); only the newest has a socket behind it. */
  provisioning_url: () => newestSignalCiEvent('provisioning-url', 120_000),
  /** Resolves once Desktop shows its inbox. `app-loaded` comes earlier: after linking Desktop
   * waits for the primary's contact sync and the storage service (ts/background.preload.ts,
   * "Wait for critical post-registration syncs before showing inbox"), which presage-cli doesn't
   * answer, until those waits give up. */
  inbox: async ({ timeout_ms }: Timeout) => {
    // Called again after a timeout (the xtask answers Desktop's sync requests between waits):
    // SignalCI hands an event out once, so one taken stays taken.
    if (!appLoaded) {
      await signalCiEvent('app-loaded', timeout_ms);
      appLoaded = true;
    }
    await leftPane().waitFor({ timeout: timeout_ms });
    return null;
  },
  /** Opens the conversation with `aci` from the left pane (helpers.node.ts
   * `clickOnConversationWithAci`), accepting it if it is a message request. Returns once Desktop
   * has opened it, as its own tests wait (test-mock/playwright.node.ts `waitForConversationOpen`):
   * the open takes a while after the click, 25 s under heavy disk writes, and until then there is
   * no composer for a send. One already open is clicked all the same, as the checks' way to make
   * Desktop read (ActiveWindowService.std.ts); Desktop opens nothing then, and says nothing. */
  open_conversation: async ({ aci }: { aci: string }) => {
    const item = leftPane().getByTestId(aci);
    await item.waitFor();
    const open = ((await item.getAttribute('class')) ?? '').includes(
      'module-conversation-list__item--contact-or-conversation--is-selected',
    );
    // `conversation:open` names no conversation, and SignalCI hands out the oldest it holds.
    while ((await signalCiPending('conversation:open')) > 0) {
      await signalCiEvent('conversation:open', 1_000);
    }
    await item.click();
    if (!open) {
      await signalCiEvent('conversation:open', PATIENCE_MS);
    }
    await acceptIfRequest();
    return null;
  },
  send: async ({ text }: Text) => {
    await typeAndSend(text);
    return null;
  },
  /** Types `text` into the composer and leaves it there, which has Desktop send typing
   * indicators (CompositionInput.dom.tsx `onDirtyChange`); `send` afterwards sends it. */
  type_text: async ({ text }: Text) => {
    const composition = enabledComposition();
    await composition.waitFor();
    const composer = composition.locator('.ql-editor');
    await composer.click();
    await composer.pressSequentially(text, { delay: 20 });
    return null;
  },
  /** Waits up to `timeout_ms` for a message with `text` in the open conversation. */
  wait_for_message: ({ text, timeout_ms }: Text & Timeout) => appears(message(text), timeout_ms),
  /** Waits for the message with `head` to show `tail` too, unfolded first if Desktop folded it
   * (MessageBodyReadMore.dom.tsx, "Read more"): a long text, whole. */
  wait_for_message_whole: async (
    { head, tail, timeout_ms }: Timeout & { head: string; tail: string },
  ) => {
    const found = message(head).first();
    await found.waitFor({ timeout: timeout_ms });
    await found
      .getByRole('button', { name: 'Read more' })
      .click({ timeout: 5_000 })
      .catch(() => {});
    return await appears(found.getByText(rendered(tail, false)), timeout_ms);
  },
  /** Waits until no message with `text` is left in the open conversation: one that disappeared. */
  wait_for_message_gone: ({ text, timeout_ms }: Text & Timeout) => gone(message(text), timeout_ms),
  /** Waits for the typing bubble in the open conversation (TypingBubble.dom.tsx
   * `module-message__container-outer--typing-bubble`), and until it is gone. */
  wait_for_typing: ({ timeout_ms }: Timeout) => appears(TYPING_BUBBLE(), timeout_ms),
  wait_for_no_typing: ({ timeout_ms }: Timeout) => gone(TYPING_BUBBLE(), timeout_ms),
  /** Waits for the message with `text` to show a link preview titled `title`
   * (LinkPreview in Message.dom.tsx, `module-message__link-preview__title`). */
  wait_for_link_preview: ({ text, title, timeout_ms }: Text & Timeout & { title: string }) =>
    appears(
      message(text)
        .locator('.module-message__link-preview__title')
        .filter({ hasText: rendered(title, false) }),
      timeout_ms,
    ),
  /** Sets the open conversation's disappearing-message timer from the header's menu
   * (ConversationHeader.dom.tsx: "More Info", the "Disappearing messages" submenu by its test id,
   * a radio item per preset, named as expirationTimer.std.ts formats it; 0 is "Off"). */
  set_timer: async ({ seconds }: { seconds: number }) => {
    const label = TIMER_LABELS.get(seconds);
    if (label === undefined) {
      throw new Error(`${seconds} s isn't one of Desktop's presets`);
    }
    await page()
      .locator('.Inbox__conversation-stack')
      .getByRole('button', { name: 'More Info' })
      .click();
    try {
      await page().getByTestId('ConversationHeader__ContextMenu__DisappearingTimer').click();
      // While the menu is open, Radix turns pointer events off below it, which Playwright's
      // check of what a click would hit takes for an obstruction: forced.
      const item = page().getByRole('menuitemradio', { name: rendered(label, true) }).first();
      await item.waitFor();
      // A click event straight to the item (Radix selects on it), as Desktop's own tests do
      // where a pointer click goes astray (stories_test.node.ts).
      await item.dispatchEvent('click');
      await item.waitFor({ state: 'detached' });
      // The header shows the timer it was set to, or no timer.
      const subtitle = page().locator(
        '.module-ConversationHeader__header__info__subtitle__expiration',
      );
      if (seconds === 0) {
        await subtitle.waitFor({ state: 'detached' });
      } else {
        await subtitle.filter({ hasText: rendered(label, false) }).waitFor();
      }
      return null;
    } catch (error) {
      await page().keyboard.press('Escape').catch(() => {});
      await page().keyboard.press('Escape').catch(() => {});
      throw error;
    }
  },
  /** Opens the story with `text` the group `from` names and reacts to it with the picker's
   * first emoji (StoryViewer.dom.tsx `StoryViewer__reply`, then StoryViewsNRepliesModal's
   * ReactionPicker); back to the chats after. */
  react_to_story: async ({ from, text }: Text & { from: string }) => {
    try {
      const modal = await openStoryAndReplies(from, text);
      await modal.locator('.module-ReactionPickerPicker__button--emoji').first().click();
      // The modal shows the reaction among the replies once sent.
      await modal.locator('.StoryViewsNRepliesModal__reaction').first().waitFor();
      return null;
    } finally {
      await closeStory();
    }
  },
  /** As `react_to_story`, writing `reply` under the story (the modal's CompositionInput). */
  reply_to_story: async ({ from, text, reply }: Text & { from: string; reply: string }) => {
    try {
      const modal = await openStoryAndReplies(from, text);
      const composer = modal.locator('.StoryViewsNRepliesModal__input .ql-editor');
      await composer.waitFor();
      await composer.fill(reply);
      await composer.press('Enter');
      await modal
        .locator('.StoryViewsNRepliesModal__reply')
        .filter({ hasText: rendered(reply, false) })
        .first()
        .waitFor();
      return null;
    } finally {
      await closeStory();
    }
  },
  /** Waits until a story of Desktop's own counts `views` views: the Stories tab's "My Stories"
   * (MyStoryButton.dom.tsx), its rows' details (MyStories.dom.tsx `MyStories__story__details`,
   * "{views, plural, one {# view} other {# views}}"); back to the chats after. */
  wait_for_story_views: async ({ views, timeout_ms }: Timeout & { views: number }) => {
    await navTab('Stories');
    try {
      await page()
        .locator('.StoryListItem__click-container')
        .filter({ hasText: rendered('My Stories', false) })
        .click();
      const wanted = views === 1 ? '1 view' : `${views} views`;
      const details = page().locator('.MyStories__story__details');
      try {
        return await appears(
          // The details' text runs the views and the time together ("1 view2m").
          details.filter({ hasText: new RegExp(`(^|\\D)${wanted}`) }),
          timeout_ms,
        );
      } catch (error) {
        // What the stories' details read instead.
        const read = await details.allInnerTexts().catch(() => []);
        throw new Error(
          `no story with ${wanted}; the details read ${JSON.stringify(read)}: ${error}`,
        );
      }
    } finally {
      await page().locator('.NavSidebar__BackButton').click().catch(() => {});
      await navTab('Chats');
    }
  },
  /** Sends `paths` with `text` as its caption, as helpers.node.ts `composerAttachFiles` and
   * `sendMessageWithAttachments` do. A staged file is pending while Desktop reads and scales it
   * (AttachmentList.dom.tsx: an Image without `data-loaded`, a spinner); a send meanwhile is
   * dropped without a word (composer.preload.ts `withPreSendChecks`, `includePending: false`),
   * and the file stays staged for the next send. So: nothing staged beforehand, every file
   * staged and processed, then the send, and the message in the timeline before returning. */
  send_files: async ({ paths, text }: Text & { paths: string[] }) => {
    const rail = page().locator('.module-attachments__rail');
    const close = page().locator('.module-attachments__close-button');
    if (await close.isVisible()) {
      await close.click();
      await rail.waitFor({ state: 'detached' });
    }
    const sent = await message(text).count();
    await page().getByRole('button', { name: 'Add attachment or poll' }).click();
    await page().getByRole('menuitem', { name: 'File' }).click();
    await page().getByTestId('attachfile-input').setInputFiles(paths);
    // A picture or video once processed, or any other file (StagedGenericAttachment.dom.tsx).
    const staged = rail.locator('.module-image[data-loaded], .module-staged-generic-attachment');
    await staged.nth(paths.length - 1).waitFor({ timeout: PATIENCE_MS });
    await rail.locator('.module-image:not([data-loaded])').first().waitFor({
      state: 'detached',
      timeout: PATIENCE_MS,
    });
    await typeAndSend(text);
    await message(text).nth(sent).waitFor({ timeout: PATIENCE_MS });
    return null;
  },
  /** Waits for the message with `text` to show a downloaded picture (helpers.node.ts
   * `getLoadedImagesInside`). */
  wait_for_image: ({ text, timeout_ms }: Text & Timeout) =>
    appears(message(text).locator(LOADED_IMAGE), timeout_ms),
  /** Waits until `count` messages with `text` each show a downloaded picture: a forwarded copy
   * beside its original. */
  wait_for_images: ({ text, count, timeout_ms }: Text & Timeout & { count: number }) =>
    appears(
      message(text).filter({ has: page().locator(LOADED_IMAGE) }).nth(count - 1),
      timeout_ms,
    ),
  /** Waits for a file attachment named `file_name` (Message.dom.tsx `simple-attachment`). */
  wait_for_file: ({ file_name, timeout_ms }: Timeout & { file_name: string }) =>
    appears(
      timeline()
        .locator('.module-message__simple-attachment__file-name')
        .filter({ hasText: file_name }),
      timeout_ms,
    ),
  /** Records a voice message of a second or more from the fake microphone and sends it
   * (AudioCapture.dom.tsx "Start recording voice message", RecordingComposer.dom.tsx "Send"). */
  send_voice_message: async () => {
    await page().getByRole('button', { name: 'Start recording voice message' }).click();
    // The timer counts the recording (CompositionRecording.dom.tsx); 0:00 would send nothing.
    await page()
      .locator('.CompositionRecording__timer')
      .filter({ hasText: /^0:0[1-9]$/ })
      .waitFor();
    await page().locator('.RecordingComposer').getByRole('button', { name: 'Send' }).click();
    return null;
  },
  /** Waits for an incoming audio or voice message (MessageAudio.dom.tsx
   * `module-message__audio-attachment--incoming`). */
  wait_for_incoming_audio: ({ timeout_ms }: Timeout) =>
    appears(timeline().locator('.module-message__audio-attachment--incoming'), timeout_ms),
  /** Waits for a sticker, its picture loaded (Message.dom.tsx `module-message__sticker-container`,
   * Image.dom.tsx `data-loaded`). */
  wait_for_sticker: ({ timeout_ms }: Timeout) =>
    appears(
      timeline().locator(`.module-message__sticker-container ${LOADED_IMAGE}`),
      timeout_ms,
    ),
  /** Waits for the message with `text` to show as delivered or read
   * (ts/components/conversation/MessageMetadata.dom.tsx status icons). */
  wait_for_delivered: ({ text, timeout_ms }: Text & Timeout) =>
    appears(
      message(text).locator(
        '.module-message__metadata__status-icon--delivered, .module-message__metadata__status-icon--read',
      ),
      timeout_ms,
    ),
  /** Waits for the open conversation's own message `text` to show `status` exactly
   * (`.module-message__metadata__status-icon--{status}`, MessageMetadata.dom.tsx): after an edit,
   * Desktop shows only what the receipts for the edit say (MessageReceipts.preload.ts
   * `updateMessageSendStateWithReceipt`). */
  wait_for_status: ({ text, status, timeout_ms }: Text & Timeout & { status: string }) =>
    appears(
      message(text).locator(`.module-message__metadata__status-icon--${status}`),
      timeout_ms,
    ),
  /** Waits for `text` in bold (`<strong>`, MessageTextRenderer.scss) in the open conversation. */
  wait_for_bold: ({ text, timeout_ms }: Text & Timeout) =>
    appears(
      timeline().locator('.module-message__text strong').filter({ hasText: text }),
      timeout_ms,
    ),
  /** Edits the message reading `old_text` to `text`, as edit_test.node.ts `sendEditedMessage`
   * does: the message's "More actions" menu, then "Edit", then the composer. */
  edit_message: async ({ old_text, text }: Text & { old_text: string }) => {
    await fromMessageMenu(old_text, 'Edit');
    // The composer is there at once, and takes the message's text a moment later: what was typed
    // before that goes, and Enter on the old text sends nothing, without a word.
    const composition = enabledComposition();
    const composer = composition.locator('.ql-editor');
    await composer.filter({ hasText: old_text }).waitFor();
    await composer.fill(text);
    await composer.press('Enter');
    await message(text).first().waitFor();
    return null;
  },
  /** Reacts to the message with `text` with the first of the picker's emoji (ReactionPicker.dom.tsx,
   * the account's preferred reactions; their buttons have no name). */
  react_to_message: async ({ text }: Text) => {
    const reacted = await hovered(text);
    await reacted.getByRole('button', { name: 'React to Message' }).click();
    await page().locator('.module-ReactionPickerPicker__button--emoji').first().click();
    return null;
  },
  /** Waits for a reaction on the message with `text` (Message.dom.tsx
   * `module-message__reactions__reaction`). */
  wait_for_reaction: ({ text, timeout_ms }: Text & Timeout) =>
    appears(message(text).locator('.module-message__reactions__reaction'), timeout_ms),
  /** Waits until the message with `text` shows no reaction: one taken back is gone. */
  wait_for_no_reaction: ({ text, timeout_ms }: Text & Timeout) =>
    gone(message(text).locator('.module-message__reactions__reaction'), timeout_ms),
  /** Sends `text` as a reply to the message with `quoted`, from its "Reply to Message" button. */
  reply_to_message: async ({ quoted, text }: Text & { quoted: string }) => {
    const replied = await hovered(quoted);
    await replied.getByRole('button', { name: 'Reply to Message' }).click();
    await typeAndSend(text);
    return null;
  },
  /** Waits for the message with `text` to quote one with `quoted` (Quote.dom.tsx
   * `module-quote__primary__text`). */
  wait_for_quote: ({ text, quoted, timeout_ms }: Text & Timeout & { quoted: string }) =>
    appears(
      message(text).locator('.module-quote__primary__text').filter({ hasText: quoted }),
      timeout_ms,
    ),
  /** Deletes the message with `text` for everyone: its "More actions" menu's "Delete", then
   * DeleteMessagesModal.dom.tsx's button. Not its context menu, as attachments_test.node.ts
   * does: on Wayland a right-click opens none. */
  delete_for_everyone: async ({ text }: Text) => {
    await fromMessageMenu(text, 'Delete');
    await page().getByRole('button', { name: 'Delete for everyone' }).click();
    return null;
  },
  /** Pins the message with `text` for `duration` ("24 hours", "7 days", "30 days", "Forever"):
   * its "More actions" menu's "Pin" (MessageContextMenu.dom.tsx), then PinMessageDialog.dom.tsx's
   * choice and its "Pin"; done once the pinned bar shows it, so a pin of another message isn't
   * taken for it. */
  pin_message: async ({ text, duration }: Text & { duration: string }) => {
    await fromMessageMenu(text, 'Pin');
    await page().getByRole('radio', { name: duration, exact: true }).click();
    await page().getByRole('button', { name: 'Pin', exact: true }).click();
    await pinnedBar().getByText(rendered(text, false)).waitFor();
    return null;
  },
  /** Unpins the message with `text`: its "More actions" menu's "Unpin"; done once the pinned bar
   * no longer shows it. */
  unpin_message: async ({ text }: Text) => {
    await fromMessageMenu(text, 'Unpin');
    await pinnedBar().getByText(rendered(text, false)).waitFor({ state: 'detached' });
    return null;
  },
  /** Waits for the pinned bar (PinnedMessagesBar.dom.tsx, a `section` named "Pinned message" or
   * "Pinned messages") to show `text`. */
  wait_for_pinned: ({ text, timeout_ms }: Text & Timeout) =>
    appears(pinnedBar().getByText(rendered(text, false)), timeout_ms),
  /** Waits until the pinned bar is gone: nothing pinned. */
  wait_for_no_pins: ({ timeout_ms }: Timeout) => gone(pinnedBar(), timeout_ms),
  /** Sets the account's profile picture to Desktop's first preset avatar (Settings, Edit photo,
   * AvatarEditor.dom.tsx `AvatarEditor__avatars`), which it uploads like a photo; then back to
   * the chats. Returns once the profile is on the server: the editor closes first, and Desktop
   * writes the profile and uploads the picture after, and only then gives our conversation the
   * picture (ts/services/writeProfile.preload.ts), which Settings' profile chip shows as its
   * background (Preferences.dom.tsx `Preferences__profile-chip__avatar`). */
  set_profile_avatar: async () => {
    await navTab('Settings');
    const chip = page().locator('.Preferences__profile-chip__avatar .module-Avatar__image').first();
    const picture = async () => {
      return (await chip.count()) > 0 ? await chip.getAttribute('style') : null;
    };
    const before = await picture();
    await page().getByText('Edit photo').click();
    await choosePreset(page());
    await page().getByRole('button', { name: 'Save', exact: true }).click();
    await page().getByText('Edit photo').waitFor();
    const deadline = Date.now() + PATIENCE_MS;
    for (;;) {
      const now = await picture();
      if (now?.includes('url(') && now !== before) break;
      if (Date.now() >= deadline) {
        throw new Error(`the profile chip kept ${JSON.stringify(now)} after saving the picture`);
      }
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
    await navTab('Chats');
    return null;
  },
  /** Opens the conversation the left pane lists as `title`, accepting it if it is a request: by a
   * row whose name is exactly that, not by its whole text, which has the last message in it. */
  open_titled: async ({ title }: { title: string }) => {
    const name = rendered(title, true);
    try {
      await leftPane().getByText(name).first().click();
    } catch (error) {
      // The rows the left pane lists, for the error.
      const listed = await leftPane().locator('[data-testid]').allInnerTexts();
      throw new Error(
        `no row named ${JSON.stringify(title)} in ${JSON.stringify(listed)}: ${error}`,
      );
    }
    await acceptIfRequest();
    return null;
  },
  /** Waits for `text` in the open conversation, a notice (`.SystemMessage`) included. */
  wait_for_text: ({ text, timeout_ms }: Text & Timeout) =>
    appears(timeline().getByText(rendered(text, false)), timeout_ms),
  /** Gives the open group the first of Desktop's preset pictures: "Edit group", its camera
   * (AvatarPreview `__upload`), the first preset ([choosePreset]), the editor's Save, back to
   * the group's fields, then theirs. */
  set_group_picture: async ({ old_title }: { old_title: string }) => {
    const dialog = await openEditGroup(old_title);
    await dialog.locator('.AvatarPreview__upload').click();
    await choosePreset(dialog);
    await dialog.getByRole('button', { name: 'Save' }).click();
    await dialog.locator('.AvatarEditor__avatars').waitFor({ state: 'hidden' });
    await dialog.getByRole('button', { name: 'Save' }).click();
    await dialog.waitFor({ state: 'hidden' });
    await page().keyboard.press('Escape');
    return null;
  },
  /** Sends `text` after a mention of `member`: "@" and the name typed into the composer, its
   * suggestion shown (CompositionInput's `module-composition-input__suggestions__row--mention`),
   * Enter taking the highlighted one, the first, and a space after it, as Desktop puts one there. */
  send_mention: async ({ member, text }: { member: string; text: string }) => {
    const composition = enabledComposition();
    await composition.waitFor();
    const composer = composition.locator('.ql-editor');
    await composer.pressSequentially(`@${member}`);
    await page()
      .locator('.module-composition-input__suggestions__row--mention')
      .filter({ hasText: rendered(member, false) })
      .waitFor();
    await composer.press('Enter');
    await composer.pressSequentially(text);
    await composer.press('Enter');
    return null;
  },
  /** Posts a text story with `text` to the group `group`, as Desktop's own test does
   * (ts/test-mock/messaging/stories_test.node.ts, "allows replies to groups"). A group that
   * never had a story isn't offered: it is added through "New", "New group story", where it is
   * chosen and confirmed (SendStoryModal.dom.tsx, Page.ChooseGroups). */
  post_story: async ({ group, text }: { group: string; text: string }) => {
    await navTab('Stories');
    try {
      await page()
        .locator('.Stories__pane__list')
        .getByRole('button', { name: 'Add a story' })
        .click();
      await page().getByRole('button', { name: 'Text story' }).click();
      // Its text is a textarea disabled until the text control is on (TextStoryCreator.dom.tsx,
      // `StoryCreator__control--text`).
      await page().getByRole('button', { name: 'Add story text' }).click();
      await page().locator('.TextAttachment__text__textarea').fill(text);
      await page().getByRole('button', { name: 'Next' }).click();
      const offered = page()
        .locator('.Checkbox__container')
        .filter({ hasText: rendered(group, false) });
      if (await offered.isVisible()) {
        // Its label, as Desktop's test clicks it: the box itself is drawn over.
        await offered.getByText(rendered(group, false)).click();
        // My Story the first time asks who may see it first (SendStoryModal.dom.tsx,
        // `hasFirstStoryPostExperience`, Page.SetMyStoriesPrivacy): as it is, saved. Saving
        // goes back to the list with My Story not chosen yet.
        // A modal page of its own (`SendStoryModal__my-stories-privacy`), not inside
        // `.SendStoryModal`.
        const save = page().getByRole('button', { name: 'Save', exact: true });
        const asked = await save
          .waitFor({ state: 'visible', timeout: 2_000 })
          .then(() => true, () => false);
        if (asked) {
          await save.click();
          await offered.getByText(rendered(group, false)).click();
        }
      } else {
        // Chosen there, it comes back ticked.
        await page().getByRole('button', { name: 'New', exact: true }).click();
        await page().getByText('New group story', { exact: true }).click();
        await page()
          .locator('.SendStoryModal .Checkbox__container')
          .filter({ hasText: rendered(group, false) })
          .getByText(rendered(group, false))
          .click();
        await page().getByRole('button', { name: 'OK', exact: true }).click();
      }
      await page().getByRole('button', { name: 'Send story' }).click();
      await page().locator('.SendStoryModal').waitFor({ state: 'detached' });
      return null;
    } catch (error) {
      await discardStory();
      throw error;
    } finally {
      await navTab('Chats');
    }
  },
  /** Waits for a story with `text` posted to the group `from`: its row in the Stories tab
   * (StoryListItem), opened. */
  story_shows: async (
    { from, text, timeout_ms }: { from: string; text: string; timeout_ms: number },
  ) => {
    await navTab('Stories');
    try {
      await page()
        .locator('.StoryListItem')
        .filter({ hasText: rendered(from, false) })
        .first()
        .click({ timeout: timeout_ms });
      return await appears(page().getByText(rendered(text, false)), timeout_ms);
    } finally {
      await page().keyboard.press('Escape');
      await navTab('Chats');
    }
  },
  /** Leaves the open group, from its settings (messages.json
   * `icu:ConversationDetailsActions--leave-group`, `--leave-group-modal-confirm`). */
  leave_group: async () => {
    await openGroupSettings();
    await page().getByRole('button', { name: 'Leave group' }).click();
    // An AxoConfirmDialog: an alert dialog, as Desktop's own tests find them (helpers.node.ts).
    const dialog = page().getByRole('alertdialog', { name: 'Do you really want to leave?' });
    await dialog.getByRole('button', { name: 'Leave', exact: true }).click();
    await dialog.waitFor({ state: 'hidden' });
    await page().keyboard.press('Escape');
    return null;
  },
  /** Opens `link` as a click on it does (SignalCI `openSignalRoute`), then asks to join or joins
   * in the dialog it opens (messages.json `icu:GroupV2--join--request-to-join-button`,
   * `icu:GroupV2--join--join-button`). */
  join_group: async ({ link }: { link: string }) => {
    await page().evaluate((url) => globalThis.SignalCI.openSignalRoute(url), link);
    await page()
      .getByRole('button', { name: /^(Request to Join|Join)$/ })
      .click();
    return null;
  },
  /** Edits the open group's name, description or both, as send_gv2_invite_test.node.ts renames
   * one: More Info, Group settings, the header's title, then "Edit group" (its fields by their
   * placeholders, EditConversationAttributesModal.dom.tsx). Back to the conversation after. */
  edit_group: async (
    { old_title, title, description }: {
      old_title: string;
      title: string | null;
      description: string | null;
    },
  ) => {
    const dialog = await openEditGroup(old_title);
    if (title !== null) {
      await dialog.getByRole('textbox', { name: 'Group name (required)' }).fill(title);
    }
    if (description !== null) {
      await dialog.getByRole('textbox', { name: 'Description' }).fill(description);
    }
    await dialog.getByRole('button', { name: 'Save' }).click();
    await dialog.waitFor({ state: 'hidden' });
    await page().keyboard.press('Escape');
    return null;
  },
  /** Turns read receipts on or off (Settings, Privacy, as settings_test.node.ts opens it), and
   * resolves once Desktop has written the account record to the storage service with it
   * (storageRecordOps.preload.ts `readReceipts`; storage.preload.ts `uploadManifest`); then back
   * to the chats. */
  set_read_receipts: async ({ on, timeout_ms }: Timeout & { on: boolean }) => {
    // Earlier uploads' events: SignalCI hands out the oldest first.
    await drainSignalCi('uploadManifest', timeout_ms);
    await navTab('Settings');
    await page().getByRole('button', { name: 'Privacy' }).click();
    const toggle = page()
      .getByRole('listitem', { name: 'Read receipts', exact: true })
      .getByRole('switch');
    if ((await toggle.getAttribute('aria-checked')) === String(on)) {
      throw new Error(`read receipts are ${on ? 'on' : 'off'} already`);
    }
    await toggle.click();
    await signalCiEvent('uploadManifest', timeout_ms);
    await navTab('Chats');
    return null;
  },
  /** Turns typing indicators on or off (Settings, Privacy), as `set_read_receipts`; as they
   * are, it does nothing. A linked Desktop starts with what its primary synced, if anything. */
  set_typing_indicators: async ({ on, timeout_ms }: Timeout & { on: boolean }) => {
    await navTab('Settings');
    await page().getByRole('button', { name: 'Privacy' }).click();
    const toggle = page()
      .getByRole('listitem', { name: 'Typing indicators', exact: true })
      .getByRole('switch');
    if ((await toggle.getAttribute('aria-checked')) !== String(on)) {
      await drainSignalCi('uploadManifest', timeout_ms);
      await toggle.click();
      await signalCiEvent('uploadManifest', timeout_ms);
    }
    await navTab('Chats');
    return null;
  },
} satisfies Record<string, (params: never) => Promise<unknown>>;

type Method = keyof typeof methods;

function isMethod(name: unknown): name is Method {
  return typeof name === 'string' && Object.hasOwn(methods, name);
}

/** Answers one request line; the reply line. */
async function answer(line: string): Promise<string> {
  let id: unknown = null;
  try {
    const request: { id?: unknown; method?: unknown; params?: unknown } = JSON.parse(line);
    id = request.id ?? null;
    const method = request.method;
    if (!isMethod(method)) {
      throw new Error(`no method ${method}`);
    }
    // The params are as `drivers::Desktop` serializes them for this method.
    const call = methods[method] as (params: unknown) => Promise<unknown>;
    const result = await call(request.params ?? {});
    return JSON.stringify({ id, result });
  } catch (error) {
    // A call that failed halfway may have left a menu or a dialog open, which would take every
    // click after it: closed, innermost first, as far as Escape closes them.
    if (window) {
      for (let i = 0; i < 3; i += 1) {
        await window.keyboard.press('Escape').catch(() => {});
      }
    }
    return JSON.stringify({ id, error: String(error) });
  }
}

/** One request at a time, in order, across connections: the window is one. */
let queue = Promise.resolve();

async function serve(connection: Deno.UnixConn): Promise<void> {
  const encoder = new TextEncoder();
  let buffered = '';
  for await (const chunk of connection.readable.pipeThrough(new TextDecoderStream())) {
    buffered += chunk;
    let newline;
    while ((newline = buffered.indexOf('\n')) >= 0) {
      const line = buffered.slice(0, newline);
      buffered = buffered.slice(newline + 1);
      const replied = queue.then(() => answer(line));
      // A reply that can't be written is that connection's loss, not the next request's.
      queue = replied
        .then(async (reply) => {
          await connection.write(encoder.encode(`${reply}\n`));
        })
        .catch((error) => console.error(`desktop driver: answering: ${error}`));
    }
  }
}

// As the container's first process, SIGTERM is ours to act on: the pod is stopping.
Deno.addSignalListener('SIGTERM', () => Deno.exit(0));

try {
  Deno.removeSync(socketPath);
} catch (error) {
  if (!(error instanceof Deno.errors.NotFound)) {
    throw error;
  }
}
const listener = Deno.listen({ transport: 'unix', path: socketPath });
// The owner's only, as b33p's harness socket is (b33p-slint/src/agent.rs): the socket's directory
// is on the host.
Deno.chmodSync(socketPath, 0o600);
console.log(`driver listening on ${socketPath}`);
for await (const connection of listener) {
  // A connection that fails ends; the driver serves the next.
  serve(connection).catch((error) => console.error(`desktop driver: ${error}`));
}
