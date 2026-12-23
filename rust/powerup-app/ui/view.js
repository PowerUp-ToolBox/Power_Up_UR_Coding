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

export function emptyState() {
  return { entries: [], live: '', status: null, permission: null };
}

export function fromSnapshot(snapshot) {
  return {
    entries: Array.isArray(snapshot?.entries) ? snapshot.entries.slice(-MAX_ENTRIES) : [],
    live: typeof snapshot?.live === 'string' ? snapshot.live : '',
    status: snapshot?.status ?? null,
    permission: snapshot?.permission ?? null,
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
  return event.key === 'Enter' && !event.shiftKey && !event.isComposing && event.keyCode !== 229;
}
