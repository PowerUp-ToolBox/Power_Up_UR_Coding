// The window (#171, DESIGN v2.37): renders the state from view.js and
// sends commands over Tauri IPC. Text is only ever set as textContent, so
// a reply can never become markup. No socket, no fetch: the CSP allows
// IPC only.
import {
  emptyState, fromSnapshot, reduce, statusLabel, bubbleKind, headerChips,
  canSend, permissionBanner, isSendKey, micEnabled, micHelp, voiceBanner,
  mergeDictation, emptyTranscriptPrompt, shortcutFor, inlineMarkdown, toolParts, timeString,
  activityRows,
} from './view.js';
import { initSettings, openSettings, refreshSettings, showDownload, showInputLevel, showTestMode } from './settings.js';

const tauri = window.__TAURI__;
const $ = (id) => document.getElementById(id);
let state = emptyState();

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

/** A reply's inline Markdown, each run as textContent. A link shows its
 * text, with the address as its tooltip: following it would load the page
 * in place of the app. */
function markdown(text) {
  return inlineMarkdown(text).map((run) => {
    if (run.type === 'text') return document.createTextNode(run.text);
    const node = element(RUN_TAGS[run.type] ?? 'span', run.type === 'link' ? 'link' : '', run.text);
    if (run.type === 'link') node.title = run.href;
    return node;
  });
}

const NOTE_ICONS = { system: 'ⓘ', error: '⚠' };

/** One transcript entry, drawn as its kind (macOS `TranscriptBubble`). */
function bubble(entry) {
  const kind = bubbleKind(entry.kind);
  const item = element('li', `entry ${kind}`);
  item.dataset.id = entry.id;
  if (kind === 'tool') {
    const { name, detail } = toolParts(entry.text);
    const row = element('div', 'tool-row');
    row.append(element('span', 'tool-icon', '⚙'), element('span', 'tool-name', name));
    if (detail !== null) {
      const shown = element('span', 'tool-detail', detail);
      shown.title = detail;
      row.append(shown);
    }
    item.append(row);
    return item;
  }
  if (kind === 'system' || kind === 'error') {
    const note = element('div', 'note');
    note.append(element('span', 'note-icon', NOTE_ICONS[kind]), element('span', '', entry.text));
    item.append(note);
    return item;
  }
  const column = element('div', 'column');
  const body = element('div', 'bubble');
  if (kind === 'assistant') body.append(...markdown(entry.text));
  else body.textContent = entry.text;
  column.append(body);
  if (entry.date) {
    const time = element('time', 'time', timeString(entry.date));
    time.dateTime = new Date(entry.date * 1000).toISOString();
    column.append(time);
  }
  if (kind === 'assistant') item.append(element('span', 'avatar', '✦'));
  item.append(column);
  return item;
}

function renderEntries() {
  const list = $('entries');
  const shown = list.children.length;
  const fits = shown <= state.entries.length
    && [...list.children].every((child, index) => child.dataset.id === state.entries[index].id);
  if (!fits) list.replaceChildren();
  for (const entry of state.entries.slice(fits ? shown : 0)) list.append(bubble(entry));
  $('empty').hidden = state.entries.length > 0 || state.live !== '';
}

function renderLive() {
  const live = $('live');
  live.hidden = state.live === '';
  $('live-text').replaceChildren(...markdown(state.live));
}

function renderStatus() {
  const pill = $('status-pill');
  pill.textContent = statusLabel(state.status);
  pill.dataset.status = state.status?.status ?? 'noController';
  const { lead, trail } = headerChips(state.status);
  const chip = ({ id, label, help, tint }) => {
    const node = element('span', `chip chip-${id}`, label);
    node.dataset.tint = tint;
    node.title = help;
    return node;
  };
  $('chips-lead').replaceChildren(...lead.map(chip));
  $('chips-trail').replaceChildren(...trail.map(chip));
  $('project-bar').hidden = Boolean(state.status?.projectDir);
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
  const transcript = $('transcript');
  const atBottom = transcript.scrollHeight - transcript.scrollTop - transcript.clientHeight < 40;
  renderEntries();
  renderLive();
  renderStatus();
  renderPermission();
  renderVoice();
  renderActivity();
  if (atBottom) transcript.scrollTop = transcript.scrollHeight;
}

let noticeTimer = null;

/** A brief notice over the prompt box (a cancelled recording). */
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
  renderStatus();
}

function wire() {
  $('send').addEventListener('click', submitPrompt);
  $('prompt').addEventListener('keydown', (event) => {
    if (isSendKey(event)) {
      event.preventDefault();
      submitPrompt();
    }
  });
  $('prompt').addEventListener('input', renderStatus);
  $('mic').addEventListener('click', () => send({ type: 'toggleVoice', mode: 'draft' }));
  document.addEventListener('keydown', (event) => {
    if (event.isComposing) return;
    const shortcut = shortcutFor(event);
    if (!shortcut) return;
    event.preventDefault();
    if (shortcut === 'dictateToggle') send({ type: 'toggleVoice', mode: 'draft' });
    else if (shortcut === 'talkToggle') send({ type: 'toggleVoice', mode: 'send' });
    else if (shortcut === 'newSession') intent('newSession');
    else if (shortcut === 'sendDraft') submitPrompt();
    else if (shortcut === 'openSettings') openSettings();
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
  $('project-choose').addEventListener('click', async () => {
    const picked = await tauri.dialog?.open({ directory: true, multiple: false, title: 'Choose the project folder' });
    if (typeof picked === 'string' && picked) send({ type: 'adoptProject', path: picked });
  });
  $('project-path').addEventListener('keydown', (event) => {
    if (isSendKey(event)) useFolder();
  });
}

async function start() {
  $('empty-prompt').textContent = emptyTranscriptPrompt();
  wire();
  initSettings(tauri, send);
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
