// The window's pure view rules (#171, DESIGN v2.37): how events change
// what is shown, and the labels it is shown with. No DOM here, so
// `node --test` checks it (ui-tests/). The macOS app's labels are the
// reference (AppStatus.label, the transcript views).

export const BUBBLE_KINDS = ['user', 'assistant', 'tool', 'system', 'error'];

export const STATUS_LABELS = {
  noController: 'No Controller',
  idle: 'Ready',
  listening: 'Listening…',
  thinking: 'Claude is working…',
  speaking: 'Speaking',
};

/** The bubbles the window keeps (the macOS app's limit). */
export const MAX_ENTRIES = 800;

export const IDLE_VOICE = { mode: null, transcribing: false };

export function emptyState() {
  return { entries: [], live: '', status: null, permission: null, voice: IDLE_VOICE, dictated: null };
}

export function fromSnapshot(snapshot) {
  return {
    entries: Array.isArray(snapshot?.entries) ? snapshot.entries.slice(-MAX_ENTRIES) : [],
    live: typeof snapshot?.live === 'string' ? snapshot.live : '',
    status: snapshot?.status ?? null,
    permission: snapshot?.permission ?? null,
    voice: snapshot?.voice ?? IDLE_VOICE,
    dictated: null,
  };
}

/** The state after one `ui-event`; an event of an unknown type changes nothing. */
export function reduce(state, event) {
  switch (event?.type) {
    case 'entry':
      return { ...state, entries: [...state.entries, event.entry].slice(-MAX_ENTRIES) };
    case 'transcript':
      return { ...state, entries: (event.entries ?? []).slice(-MAX_ENTRIES) };
    case 'live':
      return { ...state, live: event.text ?? '' };
    case 'status':
      return { ...state, status: event.status };
    case 'permission':
      return { ...state, permission: event.pending ?? null };
    case 'voice':
      return { ...state, voice: event.voice ?? IDLE_VOICE };
    case 'dictated':
      // The words wait here until the window merges them into the prompt box.
      return { ...state, dictated: event.text ?? '' };
    default:
      return state;
  }
}

export function statusLabel(status) {
  return STATUS_LABELS[status?.status] ?? STATUS_LABELS.noController;
}

/** The kind a bubble is drawn as; an unknown kind is a system note. */
export function bubbleKind(kind) {
  return BUBBLE_KINDS.includes(kind) ? kind : 'system';
}

/** "my-project" for "C:\code\my-project" or "/home/me/my-project". */
export function folderName(path) {
  if (!path) return '';
  const parts = String(path).split(/[\\/]+/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : String(path);
}

export function formatCost(usd) {
  if (typeof usd !== 'number' || !Number.isFinite(usd)) return '';
  return usd < 0.01 ? '<$0.01' : `$${usd.toFixed(2)}`;
}

/** The header chips, in order: project, model, cost (only when reported). */
export function headerChips(status) {
  if (!status) return [];
  const chips = [];
  if (status.projectDir) {
    chips.push({ id: 'project', label: folderName(status.projectDir), title: status.projectDir });
  }
  chips.push({ id: 'model', label: status.model || 'default', title: 'Model' });
  if (typeof status.costUsd === 'number') {
    chips.push({ id: 'cost', label: formatCost(status.costUsd), title: 'Session cost so far' });
  }
  return chips;
}

/** Somewhere for input to go: a project folder, or remote mode (macOS `canAcceptInput`). */
export function canAcceptInput(status) {
  return Boolean(status?.projectDir) || status?.controlMode === 'remote';
}

/** The mic button: it always stops a running capture; it starts one only
 * when input has somewhere to go and the last one is no longer being
 * transcribed. */
export function micEnabled(status, voice) {
  if (voice?.mode) return true;
  return canAcceptInput(status) && !voice?.transcribing;
}

/** The mic button's tooltip (macOS `MicButton.helpText`, with Ctrl for ⌘). */
export function micHelp(voice, status) {
  const remote = status?.controlMode === 'remote';
  if (voice?.mode === 'draft') {
    return remote
      ? 'Listening… your words will be typed into the remote session. Click again to stop.'
      : 'Listening… your words go to the prompt box. Click again to stop.';
  }
  if (voice?.mode === 'send') return 'Listening… click again to stop.';
  if (voice?.transcribing) return 'Turning what you said into text…';
  const target = remote ? 'the remote session' : 'the prompt box';
  return `Click to dictate into ${target} (Ctrl+D) — no controller needed`;
}

/** The push-to-talk banner above the prompt box, or null when hidden. */
export function voiceBanner(voice, status) {
  if (voice?.mode === 'draft') {
    return status?.controlMode === 'remote'
      ? 'Listening… stop to type the text into the remote session (nothing is sent).'
      : 'Listening… stop to drop the text in the prompt box.';
  }
  if (voice?.mode === 'send') return 'Listening… speak now, stop to send.';
  if (voice?.transcribing) return 'Turning what you said into text…';
  return null;
}

/** The prompt box after dictation: the words go after what is already
 * typed, with one space between (macOS `beginDraftCapture`). */
export function mergeDictation(draft, heard) {
  const words = (heard ?? '').trim();
  if (!words) return draft ?? '';
  if (!draft) return words;
  return /[ \n]$/.test(draft) ? draft + words : `${draft} ${words}`;
}

/** The empty transcript's hint (macOS `emptyTranscriptPrompt`, no pad mapped). */
export function emptyTranscriptPrompt() {
  return 'Click the mic (or press Ctrl+D) to dictate, or type a message below — no controller needed.';
}

/** The in-window shortcuts: macOS's chords with Ctrl for ⌘ (AppState
 * `keyboardCommand`). Alt or the Windows/Super key make a chord not ours,
 * so text-editing combinations pass through. */
export function shortcutFor(event) {
  if (!event?.ctrlKey || event.altKey || event.metaKey) return null;
  const key = (event.key ?? '').toLowerCase();
  if (key === 'd') return event.shiftKey ? 'talkToggle' : 'dictateToggle';
  if (event.shiftKey) return null;
  if (key === 'n') return 'newSession';
  if (key === ',') return 'openSettings';
  if (key === 'enter') return 'sendDraft';
  return null;
}

/** Whether the prompt can be sent: something to send, and a folder to work in. */
export function canSend(text, status) {
  return typeof text === 'string' && text.trim() !== '' && Boolean(status?.projectDir);
}

/** The banner's main button: Allow, or Confirm once a destructive request is armed. */
export function permissionAllowLabel(permission) {
  return permission?.armed ? 'Confirm' : 'Allow';
}

/** Enter sends unless Shift is held or an input method is composing. */
export function isSendKey(event) {
  return event.key === 'Enter' && !event.shiftKey && !event.ctrlKey && !event.isComposing && event.keyCode !== 229;
}
