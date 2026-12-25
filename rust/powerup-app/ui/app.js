// The window (#171, DESIGN v2.37; the Device first layout since v2.72,
// ADR 0019): renders the state from view.js and sends commands over Tauri
// IPC. The status header and the session strip, the banners, the Last
// reply card, the activity feed and the prompt bar are drawn here; the
// button editor and the settings drawers by settings.js. Text is only
// ever set as textContent, so a reply can never become markup. No socket,
// no fetch: the CSP allows IPC only.
import {
  emptyState, fromSnapshot, reduce, statusLabel, headerChips, statusLine,
  canSend, permissionBanner, isSendKey, micEnabled, micHelp, voiceBanner,
  mergeDictation, shortcutFor, inlineMarkdown, activityRows, lastReplyCard, replyCardInput, replyLink,
} from './view.js';
import {
  initSettings, openSettings, settingsOpen, refreshSettings, showDownload, showInputLevel, showTestMode, showStatus, stopTestMode,
  cancelRecording, recorderBlurred, recorderKeyDown, recorderKeyUp, shortcutRecorded, shortcutRefused,
} from './settings.js';
import { $, ownDialog, ownDialogOpen, whenOwnDialogCloses } from './dom.js';

const tauri = window.__TAURI__;
let state = emptyState();
// How long after the window's blur test mode is checked again: a select's
// popup or one of PowerUp's own dialogs may take focus for a moment
// (DESIGN v2.72 H.4).
const BLUR_RECHECK_MS = 150;

function send(command) {
  return tauri.core.invoke('command', { command }).catch((error) => console.error(error));
}

function intent(name, text) {
  return send(text === undefined ? { type: 'intent', name } : { type: 'intent', name, text });
}

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

const RUN_TAGS = { strong: 'strong', em: 'em', code: 'code', strike: 's', link: 'span' };

/** Opens a reply's web link in the default browser (DESIGN v2.64 C):
 * the runtime checks it again and the system opens it. Never on the click
 * that ends a drag to select text. */
function openLink(url, event) {
  if (event.type === 'click' && window.getSelection()?.isCollapsed === false) return;
  event.preventDefault();
  send({ type: 'openLink', url });
}

/** A reply's inline Markdown, each run as textContent. A link is never an
 * `<a href>`, which would load the page in place of the app: a web address
 * is a focusable span that asks the app to open it (DESIGN v2.64 C), and
 * any other link shows its text with the address as its tooltip. */
function markdown(text) {
  return inlineMarkdown(text).map((run) => {
    if (run.type === 'text') return document.createTextNode(run.text);
    const node = element(RUN_TAGS[run.type] ?? 'span', run.type === 'link' ? 'link' : '', run.text);
    if (run.type !== 'link') return node;
    node.title = run.href;
    const url = replyLink(run.href);
    if (url !== null) {
      node.classList.add('opens');
      node.title = url;
      node.setAttribute('role', 'link');
      node.tabIndex = 0;
      node.addEventListener('click', (event) => openLink(url, event));
      node.addEventListener('keydown', (event) => {
        if (event.key === 'Enter' && !event.isComposing) openLink(url, event);
      });
    }
    return node;
  });
}

/** The Last reply card (DESIGN v2.59 B): what Replay would speak, or the
 * live text while a turn streams, and its Replay/Stop button. Hidden while
 * the project bar stands in for it (built-in mode with no folder). */
let drawnReply = null;

function renderReply() {
  const card = lastReplyCard(replyCardInput(state));
  const builtInWithoutFolder = !state.status?.projectDir && state.status?.controlMode !== 'remote';
  $('reply').hidden = builtInWithoutFolder;
  $('reply').classList.toggle('replying', card.replying);
  $('reply-title').textContent = card.title;
  const body = $('reply-body');
  body.hidden = card.body === null;
  // Redrawn only when the text changes, so a long reply keeps its scroll.
  if (card.body !== drawnReply) {
    drawnReply = card.body;
    body.replaceChildren(...(card.body === null ? [] : markdown(card.body)));
    if (card.replying) body.scrollTop = body.scrollHeight;
  }
  $('reply-empty').hidden = card.empty === null;
  $('reply-empty').textContent = card.empty ?? '';
  $('reply-caption').hidden = card.caption === null;
  $('reply-caption').textContent = card.caption ?? '';
  const action = $('reply-action');
  action.textContent = card.replay.label;
  action.title = card.replay.help;
  action.disabled = !card.replay.enabled;
  action.dataset.intent = card.replay.intent;
}

async function chooseProject() {
  const picked = await ownDialog(() => tauri.dialog?.open({ directory: true, multiple: false, title: 'Choose the project folder' }));
  if (typeof picked === 'string' && picked) send({ type: 'adoptProject', path: picked });
}

/** The session strip (DESIGN v2.72 A.2): the header chips other than the
 * mode and the controller, in their pinned order and with their ids. The
 * project chip opens the folder picker in one click; with no project it
 * reads "Choose Project Folder…", amber. Rebuilt only when what it shows
 * changes, never for each streamed delta, so a press on the chip, its
 * focus and its tooltip hold; a rebuild puts the focus back on it. */
let drawnStrip = null;

function renderStrip(lead, trail) {
  const strip = $('session-strip');
  if (!state.status) {
    drawnStrip = null;
    strip.hidden = true;
    strip.replaceChildren();
    return;
  }
  const shown = [...lead, ...trail].filter((one) => one.id !== 'mode' && one.id !== 'controller');
  const key = JSON.stringify([shown.map((one) => [one.id, one.label, one.help, one.tint]), Boolean(state.status.projectDir)]);
  if (key === drawnStrip) return;
  drawnStrip = key;
  const chip = ({ id, label, help, tint }) => {
    const node = id === 'project' ? element('button', `chip chip-${id}`) : element('span', `chip chip-${id}`);
    node.dataset.tint = tint;
    node.title = help;
    const dot = element('span', 'chip-dot');
    dot.setAttribute('aria-hidden', 'true');
    node.append(dot, element('span', 'chip-label', label));
    if (id === 'project') {
      node.type = 'button';
      node.dataset.key = 'project-chip';
      node.title = `${help} — click to choose another folder`;
      node.addEventListener('click', chooseProject);
    }
    return node;
  };
  const chips = shown.map(chip);
  if (!state.status.projectDir) {
    const choose = element('button', 'chip chip-project chip-choose', 'Choose Project Folder…');
    choose.type = 'button';
    choose.dataset.key = 'project-chip';
    choose.title = 'Choose the project folder Claude Code works in';
    choose.addEventListener('click', chooseProject);
    chips.unshift(choose);
  }
  const hadFocus = strip.contains(document.activeElement) && document.activeElement?.dataset?.key === 'project-chip';
  strip.replaceChildren(...chips);
  strip.hidden = chips.length === 0;
  if (hadFocus) chips.find((node) => node.dataset.key === 'project-chip')?.focus({ preventScroll: true });
}

/** The status header (DESIGN v2.72 A.1): the dot, the status word and
 * "<controller>[ · <battery>] → <target>", whose tooltips are the
 * controller chip's and the mode chip's. */
function renderStatus() {
  const status = state.status;
  const pad = status?.controller ?? {};
  const { lead, trail } = headerChips(status);
  const mode = lead.find((one) => one.id === 'mode');
  const target = mode?.label ?? '';
  const view = statusLine({
    status: status?.status ?? 'noController',
    controllerName: pad.name ?? null,
    isConnected: Boolean(pad.connected),
    isDualSense: Boolean(pad.isDualSense),
    pinnedAwayNote: pad.pinnedAwayNote ?? null,
    battery: pad.connected ? { level: pad.battery ?? null, charging: Boolean(pad.charging), wired: Boolean(pad.wired) } : null,
    target,
    permissionPending: Boolean(state.permission),
  });
  $('status-dot').dataset.dot = view.dot;
  $('status-word').textContent = statusLabel(status);
  // Redrawn only when it changes, so its tooltips don't flicker.
  const lineKey = JSON.stringify([view.line, target, view.help, mode?.help ?? '']);
  if (lineKey !== drawnLine) {
    drawnLine = lineKey;
    const cut = Math.max(0, view.line.length - target.length);
    const device = element('span', 'status-device', view.line.slice(0, cut));
    device.title = view.help;
    const where = element('span', 'status-target', view.line.slice(cut));
    where.title = mode?.help ?? '';
    $('status-line').replaceChildren(device, where);
  }
  renderStrip(lead, trail);
  $('project-bar').hidden = Boolean(status?.projectDir);
  renderSend();
  // The editor and the Feedback drawer follow the status, not each event.
  if (status !== shownStatus) {
    shownStatus = status;
    showStatus(status);
  }
}

let shownStatus;
let drawnLine = null;

function renderSend() {
  $('send').disabled = !canSend($('prompt').value, state.status);
}

function renderPermission() {
  const banner = $('permission');
  const pending = state.permission;
  banner.hidden = !pending;
  if (!pending) return;
  const shown = permissionBanner(pending);
  banner.classList.toggle('destructive', Boolean(pending.isDestructive));
  banner.classList.toggle('armed', Boolean(pending.armed));
  $('permission-icon').textContent = pending.isDestructive ? '⛔' : '✋';
  $('permission-text').textContent = shown.text;
  $('permission-legend').textContent = shown.legend;
  $('permission-allow').textContent = shown.allow;
}

function renderVoice() {
  const mic = $('mic');
  const active = Boolean(state.voice?.mode);
  mic.disabled = !micEnabled(state.status, state.voice);
  mic.classList.toggle('active', active);
  mic.classList.toggle('busy', Boolean(state.voice?.transcribing));
  mic.title = micHelp(state.voice, state.status);
  mic.setAttribute('aria-label', active ? 'Stop recording' : 'Start dictation');
  const text = voiceBanner(state.voice, state.status);
  $('voice-banner').hidden = text === null;
  $('voice-banner-text').textContent = text ?? '';
  if (state.dictated !== null) {
    const prompt = $('prompt');
    prompt.value = mergeDictation(prompt.value, state.dictated);
    state = { ...state, dictated: null };
    prompt.focus();
    prompt.setSelectionRange(prompt.value.length, prompt.value.length);
  }
}

/** The activity panel (DESIGN v2.57): the feed's lines, newest first. */
function renderActivity() {
  const { rows, empty } = activityRows(state.activity);
  const list = $('activity-entries');
  list.replaceChildren(...rows.map(({ line, className }) => {
    const item = element('li', className, line);
    item.title = line;
    return item;
  }));
  $('activity-empty').hidden = empty === null;
  $('activity-empty').textContent = empty ?? '';
  $('activity-count').textContent = rows.length ? String(rows.length) : '';
}

function render() {
  renderReply();
  renderStatus();
  renderPermission();
  renderVoice();
  renderActivity();
}

let noticeTimer = null;

/** A brief notice, drawn as a toast (a cancelled recording). */
function showNotice(text) {
  const notice = $('notice');
  notice.textContent = text;
  notice.hidden = text === '';
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => { notice.hidden = true; }, 2500);
}

function submitPrompt() {
  const prompt = $('prompt');
  if (!canSend(prompt.value, state.status)) return;
  intent('sendPrompt', prompt.value.trim());
  prompt.value = '';
  renderSend();
}

function wire() {
  $('send').addEventListener('click', submitPrompt);
  $('prompt').addEventListener('keydown', (event) => {
    if (isSendKey(event)) {
      event.preventDefault();
      submitPrompt();
    }
  });
  $('prompt').addEventListener('input', renderSend);
  $('mic').addEventListener('click', () => send({ type: 'toggleVoice', mode: 'draft' }));
  // While a shortcut is being recorded the window takes every key first
  // (DESIGN v2.74 E.6): capture phase on the window, so the chords below,
  // the drawer's Escape and typing never see it.
  window.addEventListener('keydown', (event) => recorderKeyDown(event), true);
  window.addEventListener('keyup', (event) => recorderKeyUp(event), true);
  document.addEventListener('keydown', (event) => {
    if (event.isComposing) return;
    const shortcut = shortcutFor(event);
    if (!shortcut) return;
    event.preventDefault();
    if (shortcut === 'dictateToggle') send({ type: 'toggleVoice', mode: 'draft' });
    else if (shortcut === 'talkToggle') send({ type: 'toggleVoice', mode: 'send' });
    // The prompt bar is inert behind an open drawer: Ctrl+Enter and
    // Ctrl+N wait for it to close.
    else if ((shortcut === 'newSession' || shortcut === 'sendDraft') && settingsOpen()) return;
    else if (shortcut === 'newSession') intent('newSession');
    else if (shortcut === 'sendDraft') submitPrompt();
    else if (shortcut === 'openSettings') openSettings(null);
  });
  // The same intents as the pad's Replay and Stop Speaking.
  $('reply-action').addEventListener('click', () => {
    const name = $('reply-action').dataset.intent;
    if (name === 'replayLastReply' || name === 'stopSpeaking') intent(name);
  });
  $('interrupt').addEventListener('click', () => intent('interrupt'));
  $('new-session').addEventListener('click', () => intent('newSession'));
  $('permission-allow').addEventListener('click', () => send({ type: 'answerPermission', allow: true }));
  $('permission-deny').addEventListener('click', () => send({ type: 'answerPermission', allow: false }));
  const useFolder = () => {
    const path = $('project-path').value.trim();
    if (path) send({ type: 'adoptProject', path });
  };
  $('project-use').addEventListener('click', useFolder);
  $('project-choose').addEventListener('click', chooseProject);
  $('project-path').addEventListener('keydown', (event) => {
    if (isSendKey(event)) useFolder();
  });
}

/** Test mode ends when the window loses focus (DESIGN v2.72 H.4): on the
 * window's blur, checked again a moment later so a select's popup doesn't
 * end it. One of PowerUp's own folder pickers doesn't either: while it is
 * open the blur is ignored, and the window is checked once it closes. */
async function watchFocus() {
  const recheck = () => setTimeout(() => {
    if (!ownDialogOpen() && !document.hasFocus()) {
      stopTestMode();
      recorderBlurred();
    }
  }, BLUR_RECHECK_MS);
  whenOwnDialogCloses(recheck);
  try {
    await tauri.event.listen('tauri://blur', () => {
      if (!ownDialogOpen()) recheck();
    });
  } catch (error) {
    console.error(error);
  }
}

async function start() {
  wire();
  initSettings(tauri, send);
  watchFocus();
  await tauri.event.listen('ui-event', ({ payload }) => {
    if (payload?.type === 'settingsChanged') {
      refreshSettings();
      return;
    }
    if (payload?.type === 'download') {
      showDownload(payload.download ?? null);
      return;
    }
    if (payload?.type === 'inputLevel') {
      showInputLevel(payload);
      return;
    }
    if (payload?.type === 'testMode') {
      showTestMode(payload.test ?? null);
      return;
    }
    if (payload?.type === 'shortcutRecorded') {
      shortcutRecorded(payload);
      return;
    }
    if (payload?.type === 'shortcutRefused') {
      shortcutRefused(payload);
      return;
    }
    if (payload?.type === 'notice') {
      showNotice(payload.text ?? '');
      return;
    }
    if (payload?.type === 'sendDraft') {
      // The pad's Send Draft: what the prompt box holds, or the error cue.
      if (canSend($('prompt').value, state.status)) submitPrompt();
      else send({ type: 'nothingToSend' });
      return;
    }
    state = reduce(state, payload);
    render();
  });
  state = fromSnapshot(await tauri.core.invoke('snapshot'));
  render();
  $('prompt').focus();
}

start().catch((error) => console.error(error));
