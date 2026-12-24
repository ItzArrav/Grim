import { clamp } from './sceneMath.ts';

export type GrimRacePhase = 'listening' | 'decoding' | 'done';

export interface RawSpeechSegment {
  readonly text: string;
  readonly removed?: boolean;
}

export interface TypingScenario {
  readonly id: 'prompt' | 'slack' | 'hinglish';
  readonly label: string;
  readonly appId: 'vscode' | 'slack' | 'gmail';
  readonly appName: string;
  readonly rawSegments: readonly RawSpeechSegment[];
  readonly cleanText: string;
  readonly typingDurationMs: number;
  readonly grimSpeakMs: number;
  readonly grimDecodeMs: number;
  readonly wpmNote: string;
}

/** Realistic everyday typing vs Grim voice-dictation scenarios (635 ms = measured base-q5_1 GPU decode). */
export const TYPING_SCENARIOS: readonly TypingScenario[] = Object.freeze([
  {
    id: 'prompt',
    label: 'AI Prompt',
    appId: 'vscode',
    appName: 'VS Code',
    rawSegments: [
      { text: 'Um, uh, ', removed: true },
      { text: 'refactor the ' },
      { text: 'auth middleware wait no ', removed: true },
      { text: 'token verifier to reject expired keys cleanly.' },
    ],
    cleanText: 'Refactor the token verifier to reject expired keys cleanly.',
    typingDurationMs: 12800,
    grimSpeakMs: 3100,
    grimDecodeMs: 635,
    wpmNote: '~150 WPM spoken vs ~48 WPM typed',
  },
  {
    id: 'slack',
    label: 'Slack Reply',
    appId: 'slack',
    appName: 'Slack',
    rawSegments: [
      { text: 'Uh, ', removed: true },
      { text: 'CI is green on Linux and Windows — shipping v0.2 tonight ' },
      { text: 'send it', removed: true },
    ],
    cleanText: 'CI is green on Linux and Windows — shipping v0.2 tonight.',
    typingDurationMs: 13400,
    grimSpeakMs: 3200,
    grimDecodeMs: 635,
    wpmNote: 'Zero backspacing · lands at cursor',
  },
  {
    id: 'hinglish',
    label: 'Hindi + EN',
    appId: 'gmail',
    appName: 'Gmail',
    rawSegments: [
      { text: 'हम, ', removed: true },
      { text: 'आज शाम तक build verify करके deploy कर देना' },
    ],
    cleanText: 'आज शाम तक build verify करके deploy कर देना',
    typingDurationMs: 16500,
    grimSpeakMs: 3400,
    grimDecodeMs: 635,
    wpmNote: 'No keyboard layout switching',
  },
]);

export interface TypingRaceFrame {
  readonly typingText: string;
  readonly typingProgress: number;
  readonly typingElapsedSec: number;
  readonly typingDone: boolean;
  readonly grimPhase: GrimRacePhase;
  readonly grimText: string;
  readonly grimProgress: number;
  readonly grimElapsedSec: number;
  readonly grimDone: boolean;
}

export function computeTypingSpeedup(scenario: TypingScenario): number {
  const grimTotal = scenario.grimSpeakMs + scenario.grimDecodeMs;
  if (scenario.typingDurationMs <= 0 || grimTotal <= 0) {
    return 0;
  }
  return scenario.typingDurationMs / grimTotal;
}

export function computeTypingRaceFrame(
  scenario: TypingScenario,
  elapsedMs: number,
  playbackSpeed = 2.6,
  reducedMotion = false,
): TypingRaceFrame {
  const grimTotal = Math.max(0, scenario.grimSpeakMs + scenario.grimDecodeMs);
  const typingTotal = Math.max(0, scenario.typingDurationMs);

  if (reducedMotion) {
    return {
      typingText: scenario.cleanText,
      typingProgress: 1,
      typingElapsedSec: typingTotal / 1000,
      typingDone: true,
      grimPhase: 'done',
      grimText: scenario.cleanText,
      grimProgress: 1,
      grimElapsedSec: grimTotal / 1000,
      grimDone: true,
    };
  }

  const simMs = Math.max(0, elapsedMs) * Math.max(0.1, playbackSpeed);
  const typingProgress = typingTotal > 0 ? clamp(simMs / typingTotal, 0, 1) : 1;
  const typingChars = Math.round(typingProgress * scenario.cleanText.length);
  const typingText = scenario.cleanText.slice(0, typingChars);
  const typingElapsedSec = Math.min(simMs, typingTotal) / 1000;
  const typingDone = typingProgress >= 1;

  const grimProgress = grimTotal > 0 ? clamp(simMs / grimTotal, 0, 1) : 1;
  const grimElapsedSec = Math.min(simMs, grimTotal) / 1000;

  let grimPhase: GrimRacePhase = 'done';
  let grimText = scenario.cleanText;
  let grimDone = true;

  if (simMs < scenario.grimSpeakMs) {
    grimPhase = 'listening';
    grimText = 'Listening… (hold Copilot / F23)';
    grimDone = false;
  } else if (simMs < grimTotal) {
    grimPhase = 'decoding';
    grimText = `Vulkan GPU · ${scenario.grimDecodeMs} ms decode…`;
    grimDone = false;
  }

  return {
    typingText,
    typingProgress,
    typingElapsedSec,
    typingDone,
    grimPhase,
    grimText,
    grimProgress,
    grimElapsedSec,
    grimDone,
  };
}
