// The window's pure view rules (#171, DESIGN v2.37): how events change
// what is shown, and the labels it is shown with. No DOM here, so
// `node --test` checks it (ui-tests/). The macOS app's labels are the
// reference (AppStatus.label, ViewLogic). Since DESIGN v2.59 the window
// draws no transcript: the Last reply card, the activity feed and the
// prompt box.

export const STATUS_LABELS = {
  noController: 'No Controller',
  idle: 'Ready',
  listening: 'Listening…',
  thinking: 'Claude is working…',
  speaking: 'Speaking',
};

export const IDLE_VOICE = { mode: null, transcribing: false };

export function emptyState() {
  return { live: '', lastReply: '', status: null, permission: null, voice: IDLE_VOICE, dictated: null, activity: [] };
}

/** The activity feed's entries as an event or the snapshot carries them;
 * anything else is an empty feed. */
function activityList(entries) {
  return Array.isArray(entries) ? entries : [];
}

export function fromSnapshot(snapshot) {
  return {
    live: typeof snapshot?.live === 'string' ? snapshot.live : '',
    lastReply: typeof snapshot?.lastReply === 'string' ? snapshot.lastReply : '',
    status: snapshot?.status ?? null,
    permission: snapshot?.permission ?? null,
    voice: snapshot?.voice ?? IDLE_VOICE,
    dictated: null,
    activity: activityList(snapshot?.activity),
  };
}

/** The state after one `ui-event`; an event of an unknown type changes
 * nothing. The runtime still sends `entry` and `transcript` (the transcript
 * is kept and saved), but the window draws neither (DESIGN v2.59). */
export function reduce(state, event) {
  switch (event?.type) {
    case 'live':
      return { ...state, live: event.text ?? '' };
    case 'lastReply':
      // What Replay Last Reply speaks: the Last reply card's text.
      return { ...state, lastReply: typeof event.text === 'string' ? event.text : '' };
    case 'status':
      return { ...state, status: event.status };
    case 'permission':
      return { ...state, permission: event.pending ?? null };
    case 'voice':
      return { ...state, voice: event.voice ?? IDLE_VOICE };
    case 'dictated':
      // The words wait here until the window merges them into the prompt box.
      return { ...state, dictated: event.text ?? '' };
    case 'activity':
      // The whole feed, newest first (DESIGN v2.57).
      return { ...state, activity: activityList(event.entries) };
    default:
      return state;
  }
}

/** What the empty activity panel says. */
export const ACTIVITY_EMPTY = 'Press a button to see what it does.';

const ACTIVITY_KINDS = ['press', 'status', 'failure'];

/** The activity panel's rows (DESIGN v2.57): each line with its class
 * (`activity-press`, `activity-status` dimmer, `activity-failure` amber),
 * or the empty text when there is none. */
export function activityRows(activity) {
  const rows = activityList(activity)
    .filter((entry) => typeof entry?.line === 'string')
    .map((entry) => ({
      line: entry.line,
      className: `activity-${ACTIVITY_KINDS.includes(entry.kind) ? entry.kind : 'press'}`,
    }));
  return { rows, empty: rows.length === 0 ? ACTIVITY_EMPTY : null };
}

export function statusLabel(status) {
  return STATUS_LABELS[status?.status] ?? STATUS_LABELS.noController;
}

/** "my-project" for "C:\code\my-project" or "/home/me/my-project". */
export function folderName(path) {
  if (!path) return '';
  const parts = String(path).split(/[\\/]+/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : String(path);
}

/** C's `%.<digits>f`, as the macOS app's String(format:) writes it:
 * the exact binary value rounded, an exact tie to even. (`toFixed` takes
 * the larger of a tie, so 0.03125 would read 0.0313 where printf writes
 * 0.0312.) */
export function printfFixed(value, digits) {
  const rounded = value.toFixed(digits);
  const exact = Math.abs(value).toFixed(100);
  const dot = exact.indexOf('.');
  if (!/^50*$/.test(exact.slice(dot + 1 + digits))) return rounded;
  const kept = digits === 0 ? exact.slice(0, dot) : exact.slice(0, dot + 1 + digits);
  if (Number(kept.slice(-1)) % 2 !== 0) return rounded;
  return (value < 0 || Object.is(value, -0) ? '-' : '') + kept;
}

/** "$0.0123" below a dollar, "$1.00" from a dollar up (ViewLogic.costString). */
export function costString(usd) {
  return `$${printfFixed(usd, usd >= 1 ? 2 : 4)}`;
}

/** "999 tok" below a thousand, "1.2k tok" from a thousand up. */
export function tokenString(tokens) {
  return tokens >= 1000 ? `${printfFixed(tokens / 1000, 1)}k tok` : `${tokens} tok`;
}

/** The cost chip (issue #12, HK-122): dollars when the harness reports
 * them, tokens when only usage is known, null (hidden) when nothing is —
 * never a misleading $0.00. Played from Tests/Fixtures/view/cost-chip.json. */
export function costChip({ reportsCostUSD, totalCostUSD, totalTokens }) {
  if (reportsCostUSD) {
    return { label: costString(totalCostUSD ?? 0), help: 'Total cost of this session so far (CLI estimate)' };
  }
  if (!(totalTokens > 0)) return null;
  return { label: tokenString(totalTokens), help: "Tokens this session — this harness doesn't report dollar cost" };
}

const ACP_AGENT_NAMES = {
  opencode: 'opencode',
  claudeBridge: 'Claude Code (ACP bridge)',
  codexBridge: 'Codex (ACP bridge)',
  custom: 'Custom command',
};

/** The first chip: the control mode, an ACP agent's name, or the remote
 * target (ViewLogic.modeChip). Its tooltip is its label. */
export function modeChip({ controlMode, harnessKind, acpAgent, remoteTargetKind, cmuxWorkspaceRef, appName }) {
  if (controlMode !== 'remote') {
    const label = harnessKind === 'acp' ? `Built-in · ${ACP_AGENT_NAMES[acpAgent] ?? acpAgent}` : 'Built-in';
    return { label, help: label, tint: 'success' };
  }
  let label;
  if (remoteTargetKind === 'cmux') {
    const ref = cmuxWorkspaceRef ?? '';
    const workspace = ref === '' ? '?' : ref.slice(ref.lastIndexOf(':') + 1);
    label = `Remote · cmux ws ${workspace}`;
  } else if (remoteTargetKind === 'app') {
    label = appName ? `Remote · ${appName}` : 'Remote · app';
  } else {
    label = 'Remote · frontmost';
  }
  return { label, help: label, tint: 'violet' };
}

/** The read-back focus chip (macOS `FocusChip`, DESIGN v2.58): shown in
 * remote mode while a focus is set, naming the focused session's folder.
 * `null` otherwise. */
export function focusChip(status) {
  const label = status?.remoteFocus;
  if (status?.controlMode !== 'remote' || typeof label !== 'string' || label === '') return null;
  return {
    id: 'focus',
    label,
    help: `Read-back focus: only ${label} is spoken — Cycle Session Focus to change`,
    tint: 'amber',
  };
}

/** The effort chip: max is shown as ultra. */
export function effortChip({ effort }) {
  const label = effort === 'max' ? 'ultra' : effort;
  return { label, help: `Thinking effort: ${label}`, tint: 'amber' };
}

/** The permission-mode chip: a dash in remote mode, where the mode can't
 * be read back; bypassPermissions is red. */
export function permissionChip({ controlMode, permissionMode }) {
  if (controlMode === 'remote') {
    return { label: '—', tint: 'tertiary', help: "Permission mode isn't visible in Remote Control mode" };
  }
  if (permissionMode === 'bypassPermissions') {
    return { label: permissionMode, tint: 'danger', help: 'Permissions: bypassPermissions — Claude auto-approves everything' };
  }
  return { label: permissionMode, tint: 'violet', help: `Permissions: ${permissionMode}` };
}

/** The controller chip's name and tooltip (HK-047). */
export function controllerChip({ controllerName, isConnected, isDualSense, pinnedAwayNote }) {
  const name = controllerName ? controllerName : isConnected ? 'Controller' : 'No controller';
  if (!isConnected) {
    return { name, help: pinnedAwayNote ?? 'No controller connected — see the pairing steps in the sidebar' };
  }
  return { name, help: isDualSense ? `${name} (DualSense)` : name };
}

/** The header chips, in order: project, mode, focus (remote, when set), controller, then (after the
 * status pill) model, effort, permission mode and cost (when reported). */
export function headerChips(status) {
  if (!status) return { lead: [], trail: [] };
  const lead = [];
  if (status.projectDir) {
    lead.push({ id: 'project', label: folderName(status.projectDir), help: status.projectDir, tint: 'secondary' });
  }
  lead.push({
    id: 'mode',
    ...modeChip({
      controlMode: status.controlMode,
      harnessKind: status.harnessKind,
      acpAgent: status.acpAgent,
      remoteTargetKind: status.remoteTargetKind,
      cmuxWorkspaceRef: status.remoteWorkspace ?? null,
      appName: status.remoteApp ?? null,
    }),
  });
  const focus = focusChip(status);
  if (focus) lead.push(focus);
  const pad = status.controller ?? {};
  const controller = controllerChip({
    controllerName: pad.name ?? null,
    isConnected: Boolean(pad.connected),
    isDualSense: Boolean(pad.isDualSense),
    pinnedAwayNote: pad.pinnedAwayNote ?? null,
  });
  lead.push({ id: 'controller', label: controller.name, help: controller.help, tint: pad.connected ? 'success' : 'tertiary' });
  const model = status.model || 'default';
  const trail = [
    { id: 'model', label: model, help: `Model: ${model}`, tint: 'secondary' },
    { id: 'effort', ...effortChip({ effort: status.effort }) },
    { id: 'permission', ...permissionChip({ controlMode: status.controlMode, permissionMode: status.permissionMode }) },
  ];
  const cost = costChip({
    reportsCostUSD: Boolean(status.reportsCostUsd),
    totalCostUSD: status.costUsd ?? 0,
    totalTokens: status.totalTokens ?? 0,
  });
  if (cost) trail.push({ id: 'cost', ...cost, tint: 'secondary' });
  return { lead, trail };
}

/** The permission banner's line, button and legend (ViewLogic's banner
 * rules, HK-099). Played from Tests/Fixtures/view/permission-banner.json. */
export function permissionBanner({ name, detail, isDestructive, armed }) {
  const what = detail ? `${name} — ${detail}` : name;
  let text = `The agent wants to: ${what}`;
  if (isDestructive) text = armed ? `DESTRUCTIVE: ${what} — press ✕ again to confirm` : `DESTRUCTIVE: ${what}`;
  return {
    text,
    allow: armed ? 'Confirm' : 'Allow',
    legend: armed ? '✕ confirm  ·  ○ deny' : '✕ allow  ·  ○ deny',
  };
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

/** Whether the prompt can be sent: something to send, and somewhere for
 * it to go (a project folder, or remote mode: macOS `canCompose`). */
export function canSend(text, status) {
  return typeof text === 'string' && text.trim() !== '' && canAcceptInput(status);
}

/** Enter sends unless Shift is held or an input method is composing. */
export function isSendKey(event) {
  return event.key === 'Enter' && !event.shiftKey && !event.ctrlKey && !event.isComposing && event.keyCode !== 229;
}

export const LAST_REPLY_TITLE = 'Last reply';
export const REPLYING_TITLE = 'Replying…';

const blank = (text) => typeof text !== 'string' || text.trim() === '';

/** The Last reply card (DESIGN v2.59 B; macOS `ViewLogic.lastReplyCard`,
 * played from Tests/Fixtures/view/last-reply-card.json). `reply` is what
 * Replay Last Reply speaks, `live` the streamed text, `working` and
 * `speaking` the status pill's thinking and speaking. It shows exactly
 * what Replay would speak, or the live text while a turn streams. */
export function lastReplyCard({ controlMode, reply, live, working, speaking, ttsEnabled }) {
  const remote = controlMode === 'remote';
  const finished = blank(reply) ? null : reply;
  const streaming = Boolean(working) && !blank(live);
  const body = streaming ? live : finished;
  let empty = null;
  if (body === null) {
    if (remote) empty = "When Claude Code finishes in your terminal, its reply shows here. This needs PowerUp's hooks.";
    else if (working) empty = "Claude is working — the reply shows here when it's done.";
    else empty = "Claude's replies show here, and are read aloud.";
  }
  let caption = null;
  if (!ttsEnabled) caption = 'Spoken replies are off. Replay still reads it aloud.';
  else if (remote && body !== null) caption = 'From the Claude Code session in your terminal.';
  let replay;
  if (speaking) replay = { label: 'Stop', intent: 'stopSpeaking', enabled: true, help: 'Stop reading aloud' };
  else if (streaming) replay = { label: 'Replay', intent: 'replayLastReply', enabled: false, help: 'Replay works once this reply is done' };
  else if (finished !== null) replay = { label: 'Replay', intent: 'replayLastReply', enabled: true, help: 'Read the last reply aloud again' };
  else replay = { label: 'Replay', intent: 'replayLastReply', enabled: false, help: 'Nothing to replay yet' };
  return { title: streaming ? REPLYING_TITLE : LAST_REPLY_TITLE, body, replying: streaming, empty, caption, replay };
}

/** The card's input from the window's state: the status pill drives
 * working and speaking, as on macOS. Speech counts as on until the status
 * says otherwise. */
export function replyCardInput(state) {
  const status = state?.status;
  return {
    controlMode: status?.controlMode ?? 'builtin',
    reply: state?.lastReply ?? '',
    live: state?.live ?? '',
    working: status?.status === 'thinking',
    speaking: status?.status === 'speaking',
    ttsEnabled: status?.ttsEnabled !== false,
  };
}

const INLINE = new RegExp(
  [
    '\\\\([\\\\`*_{}\\[\\]()#+\\-.!~])', // 1: an escaped character
    '(`+)([^`]|[^`][\\s\\S]*?[^`])\\2(?!`)', // 2, 3: code
    '\\*\\*(?=\\S)([\\s\\S]*?\\S)\\*\\*', // 4: strong
    '__(?=\\S)([\\s\\S]*?\\S)__(?![\\p{L}\\p{N}])', // 5: strong
    '~~(?=\\S)([\\s\\S]*?\\S)~~', // 6: strikethrough
    '\\*(?=[^\\s*])([\\s\\S]*?[^\\s*])\\*', // 7: emphasis
    '(?<![\\p{L}\\p{N}_])_(?=[^\\s_])([\\s\\S]*?[^\\s_])_(?![\\p{L}\\p{N}_])', // 8: emphasis
    '\\[([^\\]\\n]+)\\]\\(([^()\\s]+)\\)', // 9, 10: a link
  ].join('|'),
  'gu',
);

/** A reply's inline Markdown as runs to draw, whitespace kept (the macOS
 * app's `inlineOnlyPreservingWhitespace`): text, strong, em, code, strike
 * and link. Never markup: the window sets each run as textContent. One
 * level only; a run's own Markdown is shown as typed. The Last reply card
 * draws its body with it (DESIGN v2.59 B.6). */
export function inlineMarkdown(source) {
  const text = String(source ?? '');
  const runs = [];
  const push = (type, value, extra) => {
    if (value === '') return;
    const last = runs[runs.length - 1];
    if (type === 'text' && last?.type === 'text') last.text += value;
    else runs.push({ type, text: value, ...extra });
  };
  let at = 0;
  for (const match of text.matchAll(INLINE)) {
    push('text', text.slice(at, match.index));
    const [, escaped, , code, strong1, strong2, strike, em1, em2, label, href] = match;
    if (escaped !== undefined) push('text', escaped);
    else if (code !== undefined) push('code', code);
    else if (strong1 !== undefined || strong2 !== undefined) push('strong', strong1 ?? strong2);
    else if (strike !== undefined) push('strike', strike);
    else if (em1 !== undefined || em2 !== undefined) push('em', em1 ?? em2);
    else push('link', label, { href });
    at = match.index + match[0].length;
  }
  push('text', text.slice(at));
  return runs;
}

// MARK: Settings (#174, DESIGN v2.40)

/** The Controller picker's rows: Automatic, each connected controller (the
 * one in the slot marked in use), and a pinned one that is away, so the
 * picker never snaps back to Automatic on its own (macOS ControllerPicker,
 * HK-048). `value` '' is Automatic. */
export function controllerRows(controllers) {
  const rows = [{ value: '', label: 'Automatic' }];
  for (const pad of controllers ?? []) {
    let label = pad.name;
    if (!pad.connected) label = `${pad.name} — not connected`;
    else if (pad.active) label = `${pad.name} — in use`;
    rows.push({ value: pad.id, label });
  }
  return rows;
}

/** The line under the Controller picker: which controller responds, and
 * why none does (macOS `ControllerPicker.note`, HK-049). */
export function controllerNote(controllers, pinnedId) {
  const keyboard = 'The keyboard and the mic button still work.';
  const connected = (controllers ?? []).filter((pad) => pad.connected);
  if (pinnedId) {
    const pinned = connected.find((pad) => pad.id === pinnedId);
    if (pinned) return `Only ${pinned.name} responds. Other controllers are ignored.`;
    const away = (controllers ?? []).find((pad) => pad.id === pinnedId);
    const name = away?.name ?? pinnedId;
    return `${name} is not connected, so no controller responds until it returns. Choose Automatic to use another controller. ${keyboard}`;
  }
  const active = connected.find((pad) => pad.active);
  if (!active) return `No controller is connected. ${keyboard}`;
  return `Automatic uses the most recently connected controller: ${active.name}. Other controllers are ignored.`;
}

/** A microphone or speaker picker: System Default, the devices, and a
 * chosen one that is unplugged (macOS's "(Disconnected device)"). */
export function audioRows(devices, chosen) {
  const rows = [{ value: '', label: 'System Default' }];
  for (const device of devices ?? []) rows.push({ value: device.uid, label: device.name });
  if (chosen && !(devices ?? []).some((device) => device.uid === chosen)) {
    rows.push({ value: chosen, label: '(Disconnected device)' });
  }
  return rows;
}

/** The Voice picker: Automatic picks one for each reply's language. */
export function voiceRows(voices, chosen) {
  const rows = [{ value: '', label: 'Automatic (a voice for the reply’s language)' }];
  const sorted = [...(voices ?? [])].sort((a, b) => a.name.localeCompare(b.name));
  for (const voice of sorted) rows.push({ value: voice.id, label: `${voice.name} — ${voice.language}` });
  if (chosen && !sorted.some((voice) => voice.id === chosen)) {
    rows.push({ value: chosen, label: `${chosen} — not installed` });
  }
  return rows;
}

export const MODEL_ROWS = [
  { value: 'default', label: 'Default' },
  { value: 'sonnet', label: 'Sonnet' },
  { value: 'opus', label: 'Opus' },
  { value: 'haiku', label: 'Haiku' },
  { value: 'fable', label: 'Fable' },
];

export const EFFORT_ROWS = [
  { value: 'default', label: 'Default' },
  { value: 'low', label: 'Low' },
  { value: 'medium', label: 'Medium' },
  { value: 'high', label: 'High' },
  { value: 'xhigh', label: 'Extra High' },
  { value: 'max', label: 'Ultra (dynamic workflows)' },
];

export const PERMISSION_ROWS = [
  { value: 'acceptEdits', label: 'Accept Edits (Recommended)', help: 'Automatically accepts file edits; still asks before other risky actions.' },
  { value: 'default', label: 'Default', help: 'Asks for your approval before edits and other risky actions.' },
  { value: 'plan', label: 'Plan', help: "Claude plans out changes but won't apply anything until you approve." },
  { value: 'bypassPermissions', label: 'Bypass Permissions', help: 'Auto-approves everything, including risky actions. Use with caution.' },
];

/** The languages whisper.cpp hears, by the locale the config stores. */
export const LOCALE_ROWS = [
  ['en-US', 'English (US)'], ['en-GB', 'English (UK)'], ['zh-CN', 'Chinese, Simplified'],
  ['zh-TW', 'Chinese, Traditional'], ['ja-JP', 'Japanese'], ['ko-KR', 'Korean'], ['fr-FR', 'French'],
  ['de-DE', 'German'], ['es-ES', 'Spanish'], ['it-IT', 'Italian'], ['pt-BR', 'Portuguese (Brazil)'],
  ['ru-RU', 'Russian'], ['nl-NL', 'Dutch'], ['pl-PL', 'Polish'], ['tr-TR', 'Turkish'], ['uk-UA', 'Ukrainian'],
].map(([value, name]) => ({ value, label: `${name} — ${value}` }));

/** A choice list with the stored value kept even when it isn't one of the
 * choices (a hand-edited config is never silently changed). */
export function withCurrent(rows, value, describe = (v) => `${v} — custom`) {
  if (value === null || value === undefined || rows.some((row) => row.value === value)) return rows;
  return [{ value, label: describe(value) }, ...rows];
}

/** "488 MB" for a model's size. */
export function megabytes(bytes) {
  return `${Math.round((bytes ?? 0) / 1_000_000)} MB`;
}

/** A model row's state: installed, downloading (with percent) or not. */
export function modelState(model, download) {
  if (download?.id === model.id) {
    const percent = download.total > 0 ? Math.floor((download.done * 100) / download.total) : 0;
    return { kind: 'downloading', label: `Downloading… ${percent}%`, percent };
  }
  if (model.installed) return { kind: 'installed', label: `Installed — ${megabytes(model.bytes)}` };
  return { kind: 'missing', label: `${megabytes(model.bytes)} download`, canDownload: !download };
}

/** The value a field sends: '' is "none" for an optional id. */
export function settingValue(key, raw) {
  const optional = ['controllerDeviceId', 'audioInputUid', 'audioOutputUid', 'ttsVoiceId', 'claudePath', 'remoteAppBundleId', 'remoteCmuxWorkspace'];
  if (optional.includes(key)) return raw === '' || raw === null ? null : raw;
  // Stored as given (macOS); the runtime listens on the default outside 1024–65535.
  if (key === 'listenerPort') return Math.round(Number(raw) || 0);
  if (key === 'modelCycle') return String(raw).split(',').map((part) => part.trim()).filter(Boolean);
  if (key === 'ttsRate') return Number(raw);
  if (key === 'maxSpokenChars') return Math.max(0, Math.round(Number(raw) || 0));
  return raw;
}

/** The speaking rate as words: Slower, Normal, Faster around 0.5. */
export function rateLabel(rate) {
  if (rate < 0.45) return 'Slower';
  if (rate > 0.55) return 'Faster';
  return 'Normal';
}

// MARK: Buttons (#175)

/** The action menu, grouped as the macOS mapping editor groups it. */
export const ACTION_GROUPS = [
  ['Conversation', [['approve', 'Approve (Yes)'], ['reject', 'Reject (No)'], ['sendPrompt', 'Send Prompt…'], ['sendDraft', 'Send Prompt Box']]],
  ['Voice', [['pushToTalk', 'Push to Talk'], ['pushToTalkDraft', 'Dictate to Prompt Box'], ['stopSpeaking', 'Stop Speaking'], ['replayLastReply', 'Replay Last Reply'], ['toggleTTS', 'Toggle Speech']]],
  ['Session', [['interrupt', 'Interrupt'], ['newSession', 'New Session'], ['cycleModel', 'Cycle Model'], ['cycleEffort', 'Cycle Effort'], ['cyclePermissionMode', 'Cycle Permission Mode'], ['cycleProject', 'Cycle Project'], ['cycleFocus', 'Cycle Session Focus'], ['toggleControlMode', 'Toggle Built-in / Remote']]],
  ['App', [['showWindow', 'Show Window'], ['none', 'None']]],
];

export const PROFILE_TABS = { dualsense: 'DualSense', xbox: 'Xbox', 'generic-gamepad': 'Other gamepad', keyboard: 'Keys', 'media-keys': 'Media Keys' };

/** The editor's tab: the one picked, else the slot's controller's profile,
 * else the DualSense (macOS `MappingView.profile`). */
export function shownProfile(profiles, picked) {
  const list = profiles ?? [];
  return list.find((p) => p.id === picked) ?? list.find((p) => p.inUse) ?? list.find((p) => p.id === 'dualsense') ?? list[0] ?? null;
}

/** Each control's row: its name and what it does now (None when unbound). */
export function mappingRows(profile) {
  if (!profile) return [];
  return profile.controls.map((control) => {
    const action = profile.mapping?.[control.id] ?? { kind: 'none' };
    return { id: control.id, name: control.displayName, kind: action.kind, text: action.text ?? '' };
  });
}

/** The action a menu choice makes. Choosing Send Prompt keeps the text it
 * had, or starts from "Continue" when it had none (macOS
 * `ActionKind.makeAction(preserving:)`, DESIGN v2.54 E). */
export function actionFor(kind, previous) {
  if (kind === 'sendPrompt') return { kind, text: previous?.kind === 'sendPrompt' ? previous.text ?? '' : 'Continue' };
  return { kind };
}

/** The picture's controls the editor shows: the ones whose id is one of
 * the profile's controls, in drawing order (DESIGN v2.54). Empty when the
 * profile has no picture. */
export function pictureControls(profile) {
  if (!profile?.picture) return [];
  const shown = new Set((profile.controls ?? []).map((control) => control.id));
  return profile.picture.controls.filter((control) => shown.has(control.controlId));
}

/** The Buttons editor's mode and selected control (macOS
 * `ViewLogic.mappingEditor`, pinned by view/mapping-editor.json): the
 * picture when Show as list is off, a picture exists and it draws every
 * shown control; else the list. The pick is kept while it is shown, else
 * the first control is selected. */
export function mappingEditor({ pictureControlIds, controlIds, picked, listChosen }) {
  const controls = controlIds ?? [];
  const drawn = pictureControlIds ? new Set(pictureControlIds) : null;
  const covered = drawn !== null && controls.length > 0 && controls.every((id) => drawn.has(id));
  return {
    mode: !listChosen && covered ? 'picture' : 'list',
    selected: controls.includes(picked) ? picked : controls[0] ?? null,
  };
}

/** What Start from… offers: "Continue" and the DualSense d-pad's default
 * prompts (macOS `ViewLogic.promptStarters`). */
export const PROMPT_STARTERS = [
  'Continue',
  'Run the tests and report the results',
  'Explain what you just did, briefly',
  'Undo the last change you made',
  'Commit the current changes with a good message',
];

/** The Send Prompt editor's warning and Send now button (macOS
 * `ViewLogic.promptEditor`, pinned by view/prompt-editor.json). Send now
 * sends for real, as a press would, so it needs a prompt and somewhere for
 * input to go. */
export function promptEditor({ text, canAcceptInput: accepts }) {
  const empty = !(text ?? '').trim();
  let sendHelp = 'Sends this prompt now, as pressing the button would.';
  if (empty) sendHelp = 'Write a prompt to send it.';
  else if (!accepts) sendHelp = 'Choose a project folder to send it.';
  return {
    warning: empty ? 'This button sends nothing until it has a prompt.' : null,
    canSend: !empty && Boolean(accepts),
    sendHelp,
  };
}

/** What a control does, in the action menu's words; a prompt shows its
 * text (macOS `ActionKind.summary`). */
export function actionName(action) {
  for (const [, rows] of ACTION_GROUPS) {
    const found = rows.find(([kind]) => kind === action?.kind);
    if (found) return action.kind === 'sendPrompt' && action.text ? `Send Prompt: ${action.text}` : found[1];
  }
  return 'None';
}

// MARK: Buttons test mode (DESIGN v2.55)

/** The banner over the editor while test mode is on. */
export const TEST_MODE_BANNER = 'Test mode — presses show here and nothing is sent.';

/** Send now's help while test mode is on (it is off then: it would send). */
export const TEST_MODE_SEND_HELP = 'Turn off Test buttons to send it: test mode sends nothing.';

/** What one reported press would have done, in one line (macOS
 * `ViewLogic.testPressLine`, pinned by view/test-press.json). `actionName`
 * is null for a control with no job. */
export function testPressLine({ phase, effect, mode, actionName: name }) {
  switch (effect) {
    case 'beginCapture':
      return mode === 'draft' ? 'Would start dictating into the prompt box' : 'Would start recording — sent when you let go';
    case 'endCapture':
      return 'Would stop recording';
    case 'cancelCapture':
      return 'Would cancel both recordings — nothing sent';
    case 'deliver':
      return `Would run ${name ?? 'its action'}`;
    default:
      if (phase === 'ended') return 'Released';
      return name == null ? 'Has no job yet' : 'Ignored — a recording is already running';
  }
}

/** The test line's input for one reported press (`UiPress`). */
export function testPressInput(press) {
  return {
    phase: press.phase,
    effect: press.effect,
    mode: press.mode ?? null,
    actionName: press.action?.kind === 'none' ? null : actionName(press.action),
  };
}

const KEY_PROFILES = new Set(['keyboard', 'media-keys']);

/** Whether test mode has a control down (macOS `ViewLogic.isTestHeld`).
 * `down` holds hold ids: a key profile's control is `<profile>/<control>`;
 * a pad's is its raw id, which counts only on the slot's profile. */
export function isTestHeld(profileId, controlId, activeProfileId, down) {
  const ids = down ?? [];
  if (KEY_PROFILES.has(profileId)) return ids.includes(`${profileId}/${controlId}`);
  return profileId === activeProfileId && ids.includes(controlId);
}

const BLUETOOTH = {
  windows: 'Open Settings → Bluetooth & devices → Add device → Bluetooth on your PC.',
  linux: 'Open your desktop’s Bluetooth settings (or run bluetoothctl and scan).',
  macos: 'Open System Settings → Bluetooth on your Mac.',
};

/** The pairing steps and footnote for one kind of pad on this system
 * (macOS `pairingHint`, DESIGN v2.20); an unknown id reads as the generic
 * one. */
export function pairingHint(profileId, platform) {
  const bluetooth = BLUETOOTH[platform] ?? BLUETOOTH.windows;
  const system = platform === 'linux' ? 'Linux' : platform === 'macos' ? 'macOS' : 'Windows';
  if (profileId === 'dualsense') {
    return {
      title: 'How to pair a DualSense',
      steps: [
        'On the controller, hold the PS button and the Create button (left of the touchpad) until the light bar flashes.',
        bluetooth,
        'Connect to “Wireless Controller” (or “DualSense Wireless Controller”).',
      ],
      note: 'A USB-C cable works too — plug it in and it connects instantly.',
    };
  }
  if (profileId === 'xbox') {
    return {
      title: 'How to pair an Xbox controller',
      steps: [
        'Turn the controller on with the Xbox button, then hold the small pair button on its top edge until the Xbox button flashes quickly.',
        bluetooth,
        'Connect to “Xbox Wireless Controller”.',
      ],
      note: `A USB cable or an Xbox Wireless Adapter works too. The Xbox button may open a ${system} overlay, so PowerUp leaves it unmapped.`,
    };
  }
  return {
    title: 'How to pair another gamepad',
    steps: [
      'Put the controller in Bluetooth pairing mode — its manual says how (often a held pair or home button until a light flashes).',
      bluetooth,
      'Connect to the controller’s name.',
    ],
    note: `PowerUp works with any controller ${system} recognizes as a game controller. Its buttons show as numbered buttons, since PowerUp cannot know how they are labelled.`,
  };
}

// MARK: Settings → Devices checks (DESIGN v2.53)

/** The input level meter's bar, 0 to 1, for an RMS level (macOS
 * `ViewLogic.inputMeterFraction`, pinned by view/input-meter.json):
 * -60 dB and below is empty, 0 dB is full, linear in between, rounded to
 * hundredths. Anything that isn't a level above zero is empty. */
export function meterFraction(rms) {
  if (typeof rms !== 'number' || !(rms > 0)) return 0;
  const fraction = Math.min(1, Math.max(0, (20 * Math.log10(rms) + 60) / 60));
  return Math.round(fraction * 100) / 100;
}

/** The Pair a new controller row's one line (macOS `ViewLogic.pairingLine`). */
export function pairingLine() {
  return 'Put the controller in pairing mode (DualSense: hold PS and Create until the light bar flashes), then connect it in Bluetooth settings.';
}

/** The meter's caption (macOS DevicesSettingsTab). */
export const METER_CAPTION = 'Speak to check the Input microphone. PowerUp only measures how loud it is; nothing is recorded or kept.';

// MARK: Linux sessions (#180)

/** Settings → Remote's Linux block: the probe's message, the one-click
 * switch to cmux where typing is unsupported (or cmux is installed), and
 * the uinput consent where it may be offered. `null` off Linux. */
export function linuxRemote(linux, remoteTargetKind) {
  if (!linux) return null;
  const unsupported = linux.typing === 'unsupported';
  return {
    message: linux.message,
    unsupported,
    offerCmux: (unsupported || linux.preferCmux) && remoteTargetKind !== 'cmux',
    cmuxChosen: remoteTargetKind === 'cmux',
    showUinput: Boolean(linux.offerUinput),
    uinputOn: Boolean(linux.uinputConsented),
  };
}

// MARK: Settings → Remote (#257, DESIGN v2.56)

const REMOTE_KIND_LABELS = {
  cmux: 'cmux workspace',
  app: 'A window or program',
  frontmost: 'Whatever is in front',
};

/** The target kind picker: each kind with whether it works here and its
 * note (the runtime's `remote.targets`). A kind that doesn't work here is
 * marked and can't be picked, except the one chosen now, so the picker
 * never snaps away from the stored value. */
export function remoteTargetRows(settings) {
  const chosen = settings?.values?.remoteTargetKind;
  const known = settings?.remote?.targets ?? Object.keys(REMOTE_KIND_LABELS).map((kind) => ({ kind, available: true, note: '' }));
  const rows = known.map(({ kind, available, note }) => ({
    value: kind,
    label: available ? (REMOTE_KIND_LABELS[kind] ?? kind) : `${REMOTE_KIND_LABELS[kind] ?? kind} — unavailable here`,
    disabled: !available && kind !== chosen,
    available: Boolean(available),
    note: note ?? '',
  }));
  if (chosen && !rows.some((row) => row.value === chosen)) {
    rows.push({ value: chosen, label: `${chosen} — not known here (cmux is used)`, disabled: false, available: false, note: '' });
  }
  return rows;
}

/** A cmux workspace as pickers show it: "11 · Build the app"
 * (macOS `CmuxWorkspace.displayName`). */
export function workspaceName(reference, title) {
  const short = reference.startsWith('workspace:') ? reference.slice('workspace:'.length) : reference;
  return title ? `${short} · ${title}` : short;
}

/** The workspace picker: Automatic first, then what cmux listed; a pinned
 * workspace cmux doesn't list now stays, marked, so it isn't lost. */
export function remoteWorkspaceRows(settings) {
  const pinned = settings?.values?.remoteCmuxWorkspace ?? null;
  const listed = settings?.remote?.cmux?.workspaces ?? [];
  const rows = [{ value: '', label: 'Automatic (the selected workspace)' }];
  for (const workspace of listed) {
    rows.push({ value: workspace.reference, label: workspaceName(workspace.reference, workspace.title) });
  }
  if (pinned && !listed.some((workspace) => workspace.reference === pinned)) {
    rows.push({ value: pinned, label: `${workspaceName(pinned, '')} — not open now` });
  }
  return rows;
}

// MARK: Settings → Remote → Read-back (#266, DESIGN v2.58)

const HOOK_STATES = {
  notInstalled: { text: 'Hooks not installed', problem: true },
  installed: { text: 'Hooks installed', problem: false },
  outOfDate: { text: 'Hooks installed (out of date — reinstall)', problem: true },
  unknown: { text: 'Hooks: PowerUp couldn’t check them', problem: true },
};

/** The hooks' state as Settings words it (macOS `hookStatusLabel`). */
export function hookStatusLabel(hooks) {
  return (HOOK_STATES[hooks] ?? HOOK_STATES.unknown).text;
}

export const READ_BACK_UNSUPPORTED = 'Read-back runs on Windows and Linux.';

/** Settings → Remote → Read-back's rows (the runtime's `remote.readBack`):
 * the listener line with its dot, the port, the hooks' line, whether
 * Remove is offered, the error and notice, and the path note. Only ever
 * text: the window draws it with textContent. */
export function readBackRows(settings) {
  const view = settings?.remote?.readBack;
  if (!view?.supported) return { supported: false, note: READ_BACK_UNSUPPORTED };
  const listening = Boolean(view.listening);
  const hooks = HOOK_STATES[view.hooks] ? view.hooks : 'unknown';
  const path = view.settingsPath || 'Claude Code’s settings file';
  return {
    supported: true,
    listening,
    listener: listening
      ? `Listener running on 127.0.0.1:${view.port}`
      : (view.problem || 'Listener stopped'),
    listenerProblem: !listening,
    port: view.port,
    hooks: hookStatusLabel(hooks),
    hooksProblem: HOOK_STATES[hooks].problem,
    canRemove: hooks !== 'notInstalled',
    command: view.hookCommand ?? null,
    error: view.error ?? null,
    notice: view.error ? null : (view.notice ?? null),
    note: `Installing adds PowerUp to ${path} (a backup is made first). Start a new Claude Code session afterwards.`,
    // The token a script says hello with (DESIGN v2.63 E); null with none.
    token: typeof view.token === 'string' && view.token ? view.token : null,
    tokenNote: 'Scripts and devices that connect over the PowerUp protocol say hello with this token. Keep it private: it lets a local program send prompts and approve permissions.',
  };
}

// MARK: Settings → Devices → Registered Devices (DESIGN v2.63 E)

export const REGISTERED_DEVICES_NOTE = 'A script or plugin can present itself as a controller over the PowerUp protocol. It does nothing until you pick it in the Controller menu above, and it can’t start the microphone until you allow it here.';
export const NO_REGISTERED_DEVICE = 'No device is registered right now.';

/** The Registered Devices rows (macOS `RegisteredDevicesSection`): the
 * runtime's list (connected ones first, then trusted ones that aren't),
 * each with its detail line, and Remove for a trusted one that isn't
 * connected, which takes its trust back. */
export function registeredDeviceRows(settings) {
  return (settings?.registeredDevices ?? []).map((device) => ({
    profileId: device.profileId,
    name: device.name,
    detail: device.connected ? device.profileId : `${device.profileId} — not connected`,
    trusted: Boolean(device.trusted),
    canRemove: !device.connected && Boolean(device.trusted),
  }));
}

/** Whether Settings → Devices shows Pair a Controller: while no paired
 * controller is connected. A registered device isn't one (DESIGN v2.63). */
export function showsPairController(controllers) {
  return !(controllers ?? []).some((pad) => pad.connected && !pad.registered);
}

/** Settings → Devices' F13–F24 switch on Linux: unavailable without X11
 * or the Global Shortcuts portal, and a word on the portal's dialog. */
export function linuxKeys(linux) {
  if (!linux) return { disabled: false, note: '' };
  if (linux.keys === 'unavailable') {
    return { disabled: true, note: 'This desktop doesn’t let apps hear the F13–F24 keys from the background, so they can’t be used here.' };
  }
  if (linux.keys === 'portal') {
    return { disabled: false, note: 'When you turn this on, your desktop asks you to confirm the keys.' };
  }
  return { disabled: false, note: '' };
}

/** Settings → Devices' Media Keys switch on Linux (DESIGN v2.62 C):
 * unavailable on Wayland (portal or not) and with no display, where only
 * X11's grabs can take one mapped key at a time. */
export function linuxMediaKeys(linux) {
  if (!linux || linux.mediaKeys !== 'unavailable') return { disabled: false, note: '' };
  return { disabled: true, note: 'This desktop doesn’t let apps take the media keys, so they can’t be used here. They work on X11 and on Windows.' };
}

/** The keys PowerUp wanted and another app or the desktop holds
 * (`keysTaken`, hold owner ids such as `media-keys/play-pause`), named
 * from the profile's controls, for one profile; '' when none. */
export function takenKeysNote(ids, profiles, profileId) {
  const prefix = `${profileId}/`;
  const controls = (profiles ?? []).find((profile) => profile.id === profileId)?.controls ?? [];
  const names = (ids ?? [])
    .filter((id) => id.startsWith(prefix))
    .map((id) => id.slice(prefix.length))
    .map((id) => controls.find((control) => control.id === id)?.displayName ?? id);
  if (!names.length) return '';
  const list = names.length === 1 ? names[0] : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
  return `Your desktop or another app keeps ${list}, so PowerUp can’t take ${names.length === 1 ? 'it' : 'them'}. Free ${names.length === 1 ? 'it' : 'them'} in your desktop’s keyboard shortcut settings, then turn this off and on.`;
}

/** The Buttons tab's word beside the profile tabs: in use, off, or (the
 * keyboard profile on a desktop that can't deliver the keys, #191; the
 * media keys on Wayland, DESIGN v2.62 C) unavailable, with the reason. */
export function profileStatus(profile, linux) {
  if (!profile) return '';
  if (profile.id === 'keyboard' && linuxKeys(linux).disabled) {
    return 'Unavailable — this desktop doesn’t let apps hear the F13–F24 keys from the background';
  }
  if (profile.id === 'media-keys' && linuxMediaKeys(linux).disabled) {
    return 'Unavailable — this desktop doesn’t let apps take the media keys';
  }
  if (profile.inUse) return 'In use';
  if (profile.off) return 'Off — turn on in Settings → Devices';
  return '';
}

// MARK: Settings → Plugins (#198)

/** The inventory in groups, "Profiles" then "Harnesses", leaving out an
 * empty group (DESIGN v2.29). */
export function pluginGroups(plugins) {
  const groups = [['Profiles', 'profile'], ['Harnesses', 'harness']]
    .map(([title, kind]) => [title, (plugins ?? []).filter((plugin) => plugin.kind === kind)]);
  return groups.filter(([, rows]) => rows.length > 0);
}

/** Why a plugin's switch is disabled, or '' when it can be switched. */
export function pluginProblem(plugin) {
  if (plugin.state === 'unavailable') return `Unavailable here: ${plugin.problem ?? ''}`.trim();
  if (plugin.state === 'failed') return `Didn’t load: ${plugin.problem ?? ''}`.trim();
  return '';
}

/** The Profiles group's header (DESIGN v2.60 E, macOS SettingsView): the
 * profiles folder's path, whether Show Folder is offered here, and why it
 * last failed. With no folder (no path) there is no header. */
export function profilesFolderView(settings) {
  const path = typeof settings?.profilesFolder === 'string' && settings.profilesFolder ? settings.profilesFolder : null;
  return {
    path,
    canShow: path !== null && settings?.canShowProfilesFolder === true,
    problem: typeof settings?.profilesFolderProblem === 'string' && settings.profilesFolderProblem ? settings.profilesFolderProblem : null,
  };
}

/** The gamepad built-ins, the only profiles with pairing steps. */
export const GAMEPAD_PROFILE_IDS = ['dualsense', 'xbox', 'generic-gamepad'];

/** Whether Settings → Buttons shows how to pair this profile's pad: only
 * for the gamepad built-ins, never for the keys profiles or a profiles-
 * folder file (DESIGN v2.60 D). */
export function showsPairing(profileId) {
  return GAMEPAD_PROFILE_IDS.includes(profileId);
}

/** The Buttons tab's line about the gamepad in the slot (DESIGN v2.61 F):
 * "Uses: <profile> — <why>", or '' when no gamepad is in the slot. The
 * runtime sets `reason` only on the profile a gamepad uses. A built-in
 * goes by its tab name, as in the menu and on macOS. */
export function padProfileLine(profiles) {
  const used = (profiles ?? []).find((profile) => profile.inUse && typeof profile.reason === 'string' && profile.reason);
  return used ? `Uses: ${PROFILE_TABS[used.id] ?? used.displayName} — ${used.reason}` : '';
}

/** The Profile for this controller menu (DESIGN v2.61 F): Automatic
 * (value ''), then the gamepad built-ins and the profile files that fit a
 * gamepad. A pick that is no longer offered (its file is gone or off)
 * stays listed, so the menu never seems to change it on its own. */
export function padProfileRows(padProfile) {
  if (!padProfile) return [];
  const rows = [{ value: '', label: 'Automatic' }];
  for (const choice of padProfile.choices ?? []) {
    rows.push({ value: choice.id, label: PROFILE_TABS[choice.id] ?? choice.displayName });
  }
  return withCurrent(rows, padProfile.picked ?? null, (id) => `${id} — not available, so Automatic`);
}

/** The Buttons tabs: a profile that is off is hidden, except the one in
 * use or picked (DESIGN v2.28 D). */
export function shownProfiles(profiles, plugins, pickedId) {
  const off = new Set((plugins ?? [])
    .filter((plugin) => plugin.kind === 'profile' && plugin.state === 'off')
    .map((plugin) => plugin.id));
  return (profiles ?? []).filter((profile) => !off.has(profile.id) || profile.inUse || profile.id === pickedId);
}
