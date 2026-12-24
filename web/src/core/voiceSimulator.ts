export interface VoiceSimOptions {
  readonly removeFillers: boolean;
  readonly voiceCommands: boolean;
  readonly contextAware: boolean;
}

export interface CommandAction {
  readonly kind: 'None' | 'SendNow' | 'SendAfter' | 'UndoLast' | 'StartMeeting' | 'StopMeeting';
  readonly label: string;
  readonly seconds?: number;
}

export interface TransformStage {
  readonly label: string;
  readonly changed: boolean;
}

export interface VoiceSimResult {
  readonly text: string;
  readonly action: CommandAction;
  readonly stages: readonly TransformStage[];
}

const HALLUCINATIONS = new Set([
  'thank you.',
  'thank you',
  'thanks for watching!',
  'thanks for watching.',
  'thanks for watching',
  'please subscribe',
  'bye.',
  'bye',
  'you',
  '.',
  '...',
  'okay.',
  'okay',
]);

const FILLER_PATTERN =
  /(^|\s)(?:um+|uhm|uh+|er|erm|hm+|mm+|ah+|aah+|उम|उह|हम्म|अह|हम)[.,!?;:]*(?=\s|$)/giu;

function stripAnnotations(input: string): string {
  return input
    .replace(/\[[^\]]*\]/g, ' ')
    .replace(/\([^)]*\)/g, ' ')
    .replace(/\*[^*]*\*/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

function removeFillers(input: string): string {
  return input
    .replace(FILLER_PATTERN, '$1')
    .replace(/\s+,/g, ',')
    .replace(/^,\s*/, '')
    .replace(/\s+/g, ' ')
    .trim();
}

function normalizeGrimName(input: string): string {
  return input.replace(/\b(?:graham|grimm|grym)\b/gi, 'Grim');
}

function collapseWordLoops(input: string): string {
  return input.replace(/\b(\w+)(?:\s+\1\b){2,}/gi, '$1');
}

function normalizeSpokenUrls(input: string): string {
  return input
    .replace(/\b(https?)\s+colon\s+slash\s+slash\s+/gi, '$1://')
    .replace(/\s+dot\s+(com|org|dev|io|net|ai|app)\b/gi, '.$1')
    .replace(/\s+slash\s+/gi, '/');
}

function applyInlineCorrections(input: string): string {
  const scratchIdx = input.toLowerCase().lastIndexOf('scratch that');
  if (scratchIdx !== -1) {
    const after = input.slice(scratchIdx + 'scratch that'.length).trim();
    if (after.length > 0) {
      return after;
    }
    return '';
  }
  return input.replace(/\b(\S+)\s+(?:wait no|actually no|or rather|no wait)\s+(\S+)/gi, '$2');
}

function formatSpokenLists(input: string): string {
  const match = input.match(/\bfirst\s+(.+?)\s+second\s+(.+?)(?:\s+third\s+(.+))?$/i);
  if (!match) {
    return input;
  }
  const items = [match[1], match[2], match[3]].filter((part): part is string => Boolean(part?.trim()));
  if (items.length < 2) {
    return input;
  }
  return items.map((item, idx) => `${idx + 1}. ${item.trim()}`).join('\n');
}

function extractCommand(input: string): { text: string; action: CommandAction } {
  const lower = input.toLowerCase().trim();
  if (lower === 'meeting is on' || lower === 'start meeting' || lower === 'record meeting') {
    return { text: '', action: { kind: 'StartMeeting', label: 'Start dual-stream meeting' } };
  }
  if (lower === 'stop meeting' || lower === 'end meeting') {
    return { text: '', action: { kind: 'StopMeeting', label: 'Stop meeting & save Markdown' } };
  }
  if (lower === 'undo that' || lower === 'delete that') {
    return { text: '', action: { kind: 'UndoLast', label: 'Ctrl+Z undo last' } };
  }
  const delayed = input.match(/^(.*?)\s*\bsend after (\d+)\s*seconds?\.?$/i);
  if (delayed) {
    const seconds = Number(delayed[2] ?? '0');
    return {
      text: (delayed[1] ?? '').trim(),
      action: { kind: 'SendAfter', seconds, label: `Delayed send · ${seconds}s` },
    };
  }
  const sendNow = input.match(/^(.*?)\s*\b(?:send it|press enter|enter|send)\.?$/i);
  if (sendNow) {
    return {
      text: (sendNow[1] ?? '').trim(),
      action: { kind: 'SendNow', label: 'Deliver + Enter' },
    };
  }
  return { text: input, action: { kind: 'None', label: 'Paste at cursor' } };
}

function applyShortChatContext(input: string): string {
  const words = input.trim().split(/\s+/).filter(Boolean);
  if (
    words.length > 0 &&
    words.length <= 6 &&
    !input.includes('\n') &&
    input.endsWith('.') &&
    !input.endsWith('...')
  ) {
    return input.slice(0, -1);
  }
  return input;
}

function isSilenceOrHallucination(text: string): boolean {
  return !text || !/[\p{L}\p{N}]/u.test(text) || HALLUCINATIONS.has(text.toLowerCase());
}

export function simulatePostProcess(raw: string, options: VoiceSimOptions): VoiceSimResult {
  const stages: TransformStage[] = [];
  let current = stripAnnotations(raw);
  stages.push({ label: 'Annotations stripped', changed: current !== raw.trim() });

  if (isSilenceOrHallucination(current)) {
    return {
      text: '',
      action: { kind: 'None', label: 'Dropped silence / hallucination' },
      stages: [...stages, { label: 'Hallucination filter', changed: true }],
    };
  }

  if (options.removeFillers) {
    const next = removeFillers(current);
    stages.push({ label: 'Fillers removed', changed: next !== current });
    current = next;
    if (isSilenceOrHallucination(current)) {
      return {
        text: '',
        action: { kind: 'None', label: 'Dropped silence / hallucination' },
        stages: [...stages, { label: 'Hallucination filter', changed: true }],
      };
    }
  }

  const named = normalizeGrimName(current);
  stages.push({ label: 'Name normalized', changed: named !== current });
  current = named;

  const deduped = collapseWordLoops(current);
  stages.push({ label: 'Loops collapsed', changed: deduped !== current });
  current = deduped;

  const linked = normalizeSpokenUrls(current);
  stages.push({ label: 'Spoken URLs', changed: linked !== current });
  current = linked;

  let action: CommandAction = { kind: 'None', label: 'Paste at cursor' };
  if (options.voiceCommands) {
    const edited = applyInlineCorrections(current);
    stages.push({ label: 'Inline edits', changed: edited !== current });
    current = edited;

    const listed = formatSpokenLists(current);
    stages.push({ label: 'Spoken list', changed: listed !== current });
    current = listed;

    const extracted = extractCommand(current);
    stages.push({ label: 'Voice command', changed: extracted.action.kind !== 'None' });
    current = extracted.text;
    action = extracted.action;
  }

  if (options.contextAware && current.length > 0) {
    const contextual = applyShortChatContext(current);
    stages.push({ label: 'Context punctuation', changed: contextual !== current });
    current = contextual;
  }

  return { text: current.trim(), action, stages };
}
