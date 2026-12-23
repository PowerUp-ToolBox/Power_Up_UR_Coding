// The window (#171, DESIGN v2.37): renders the state from view.js and
// sends commands over Tauri IPC. Text is only ever set as textContent, so
// a reply can never become markup. No socket, no fetch: the CSP allows
// IPC only.
import {
  emptyState, fromSnapshot, reduce, statusLabel, bubbleKind, headerChips,
  canSend, permissionAllowLabel, isSendKey, micEnabled, micHelp, voiceBanner,
  mergeDictation, emptyTranscriptPrompt, shortcutFor,
} from './view.js';

const tauri = window.__TAURI__;
const $ = (id) => document.getElementById(id);
let state = emptyState();

function send(command) {
  return tauri.core.invoke('command', { command }).catch((error) => console.error(error));
}

function intent(name, text) {
  return send(text === undefined ? { type: 'intent', name } : { type: 'intent', name, text });
}

function bubble(entry) {
  const item = document.createElement('li');
  const kind = bubbleKind(entry.kind);
  item.className = `bubble ${kind}`;
  item.dataset.id = entry.id;
  item.textContent = entry.text;
  if (entry.date) item.title = new Date(entry.date * 1000).toLocaleString();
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
  live.textContent = state.live;
}

function renderStatus() {
  const pill = $('status-pill');
  pill.textContent = statusLabel(state.status);
  pill.dataset.status = state.status?.status ?? 'noController';
  const chips = $('chips');
  chips.replaceChildren(...headerChips(state.status).map((chip) => {
    const element = document.createElement('span');
    element.className = `chip chip-${chip.id}`;
    element.textContent = chip.label;
    element.title = chip.title;
    return element;
  }));
  $('project-bar').hidden = Boolean(state.status?.projectDir);
  $('send').disabled = !canSend($('prompt').value, state.status);
}

function renderPermission() {
  const banner = $('permission');
  const pending = state.permission;
  banner.hidden = !pending;
  if (!pending) return;
  banner.classList.toggle('destructive', Boolean(pending.isDestructive));
  $('permission-title').textContent = `Claude wants to use ${pending.name}`;
  $('permission-detail').textContent = pending.detail;
  $('permission-allow').textContent = permissionAllowLabel(pending);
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

function render() {
  const transcript = $('transcript');
  const atBottom = transcript.scrollHeight - transcript.scrollTop - transcript.clientHeight < 40;
  renderEntries();
  renderLive();
  renderStatus();
  renderPermission();
  renderVoice();
  if (atBottom) transcript.scrollTop = transcript.scrollHeight;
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
    // openSettings: the Settings window comes with #174.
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
  $('project-path').addEventListener('keydown', (event) => {
    if (isSendKey(event)) useFolder();
  });
}

async function start() {
  $('empty-prompt').textContent = emptyTranscriptPrompt();
  wire();
  await tauri.event.listen('ui-event', ({ payload }) => {
    state = reduce(state, payload);
    render();
  });
  state = fromSnapshot(await tauri.core.invoke('snapshot'));
  render();
  $('prompt').focus();
}

start().catch((error) => console.error(error));
