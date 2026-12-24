import { detectPlatform, getPlatformDownload, type PlatformId } from '../core/platformDetect.ts';
import type { SceneMode } from '../core/sceneMath.ts';
import {
  TYPING_SCENARIOS,
  computeTypingRaceFrame,
  computeTypingSpeedup,
  type TypingScenario,
} from '../core/typingRace.ts';
import { GRIM_LINKS } from '../data/content.ts';
import { HeroAcousticStage } from '../scene/HeroAcousticStage.ts';
import { copyToClipboard, el, externalLink } from './dom.ts';

const PILL_PREVIEW_TEXT: Readonly<Record<SceneMode, string>> = {
  idle: 'Hold Copilot (or Space) to dictate locally',
  listening: 'Listening… "hold a key, speak English or हिन्दी"',
  transcribing: 'Vulkan GPU burst · 0.190× RTF (7.14× vs CPU)',
  meeting: 'You: Ship release   ·   Remote: Verified green',
  delivered: 'Delivered cleanly to focused window · 0% idle CPU',
};

const STATUS_LABELS: Readonly<Record<SceneMode, string>> = {
  idle: 'Ready · 11.8 MB idle',
  listening: 'Listening · WH_KEYBOARD_LL',
  transcribing: 'Transcribing · ggml-vulkan',
  meeting: 'Meeting · Dual-Stream',
  delivered: 'Delivered · History updated',
};

const SVG_NS = 'http://www.w3.org/2000/svg';

function createAppIconSvg(appId: TypingScenario['appId']): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', 'hero-app-icon');

  const path = document.createElementNS(SVG_NS, 'path');
  if (appId === 'vscode') {
    path.setAttribute('fill', 'none');
    path.setAttribute('stroke', 'currentColor');
    path.setAttribute('stroke-width', '1.6');
    path.setAttribute('stroke-linecap', 'round');
    path.setAttribute('stroke-linejoin', 'round');
    path.setAttribute('d', 'M5.5 4.5 2 8l3.5 3.5M10.5 4.5 14 8l-3.5 3.5M9 3l-2 10');
  } else if (appId === 'slack') {
    path.setAttribute('fill', 'none');
    path.setAttribute('stroke', 'currentColor');
    path.setAttribute('stroke-width', '1.6');
    path.setAttribute('stroke-linecap', 'round');
    path.setAttribute('d', 'M6 2.5v11M10 2.5v11M2.5 6h11M2.5 10h11');
  } else {
    path.setAttribute('fill', 'none');
    path.setAttribute('stroke', 'currentColor');
    path.setAttribute('stroke-width', '1.5');
    path.setAttribute('stroke-linecap', 'round');
    path.setAttribute('stroke-linejoin', 'round');
    path.setAttribute('d', 'M2 4.2h12v7.6H2zM2.4 4.6 8 9l5.6-4.4');
  }
  svg.appendChild(path);
  return svg;
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName;
  return (
    tag === 'INPUT' ||
    tag === 'TEXTAREA' ||
    tag === 'SELECT' ||
    tag === 'BUTTON' ||
    tag === 'A' ||
    target.isContentEditable
  );
}

export interface HeroHandle {
  readonly element: HTMLElement;
  readonly dispose: () => void;
}

export function buildHeroSection(): HeroHandle {
  const section = el('section', 'cinema-hero');
  section.id = 'top';
  section.setAttribute('aria-label', 'Grim local GPU dictation hero showcase');

  // Full-bleed WebGL glowing arc + live radial soundwave
  const canvasWrap = el('div', 'cinema-canvas-wrap');
  canvasWrap.dataset.zoom = 'heroStage';
  const canvas = el('canvas', 'chamber-canvas');
  canvas.setAttribute('aria-hidden', 'true');

  const fallback = el('div', 'chamber-fallback');
  fallback.hidden = true;
  const fallbackWave = el('div', 'fallback-wave');
  fallbackWave.setAttribute('aria-hidden', 'true');
  for (const h of [18, 36, 56, 72, 56, 36, 18]) {
    const bar = el('span');
    bar.style.height = `${h}px`;
    fallbackWave.appendChild(bar);
  }
  fallback.append(
    fallbackWave,
    el('span', undefined, 'Interactive 3D acoustic stage paused (WebGL unavailable).'),
  );

  const scrim = el('div', 'cinema-scrim');
  scrim.setAttribute('aria-hidden', 'true');
  canvasWrap.append(canvas, fallback, scrim);

  // Centered monumental foreground copy
  const content = el('div', 'container cinema-content');
  const copy = el('div', 'cinema-copy');
  copy.dataset.zoom = 'heroCopy';

  const kicker = el('div', 'cinema-kicker');
  kicker.append(
    el('span', 'status-dot'),
    el('span', undefined, '3× faster than typing · 100% offline · 11.8 MB native Rust'),
  );

  const h1 = el('h1', 'cinema-title');
  h1.append('We’ve typed for 150 years.', el('br'));
  h1.append(el('span', 'cinema-title-accent', 'It’s time to speak.'));

  const sub = el(
    'p',
    'cinema-sub',
    'Speak 3× faster than you type. Hold Copilot, talk in English, Hindi, or Hinglish, and release — Grim strips fillers, fixes mid-sentence edits, and types straight into any app, 100% offline.',
  );

  let currentPlatform: PlatformId = detectPlatform(navigator.userAgent);
  const switcher = el('div', 'cinema-platform');
  switcher.setAttribute('role', 'group');
  switcher.setAttribute('aria-label', 'Select platform');

  const ctaRow = el('div', 'hero-cta-row');
  const primaryBtn = externalLink('', GRIM_LINKS.windowsExe, 'btn btn-alabaster');
  const copyCmdBtn = el('button', 'btn btn-glass', 'Copy quick check');
  copyCmdBtn.type = 'button';
  ctaRow.append(primaryBtn, copyCmdBtn);

  const metaNote = el('p', 'cinema-meta-note');

  const platformButtons: HTMLButtonElement[] = [];
  const updatePlatform = (platform: PlatformId) => {
    currentPlatform = platform;
    const info = getPlatformDownload(platform);
    primaryBtn.textContent = info.primaryLabel;
    primaryBtn.href = info.url;
    metaNote.textContent = info.secondaryNote;
    for (const btn of platformButtons) {
      const active = btn.dataset.platform === platform;
      btn.classList.toggle('active', active);
      btn.setAttribute('aria-pressed', String(active));
    }
  };

  for (const [id, label] of [
    ['windows', 'Windows'],
    ['linux', 'Linux'],
  ] as const) {
    const btn = el('button', 'cinema-seg-btn', label);
    btn.type = 'button';
    btn.dataset.platform = id;
    btn.addEventListener('click', () => updatePlatform(id));
    platformButtons.push(btn);
    switcher.appendChild(btn);
  }

  copyCmdBtn.addEventListener('click', () => {
    const info = getPlatformDownload(currentPlatform);
    void copyToClipboard(info.command, `Copied ${info.id} command`);
  });
  updatePlatform(currentPlatform);

  // Centered 2-column App-Target Live Before -> After Dictation Proof Card
  const raceBox = el('div', 'stack hero-proof');
  raceBox.id = 'hero-typing-race';

  const raceHead = el('div', 'hero-proof-head');
  const scenarioGroup = el('div', 'hero-race-tabs');
  scenarioGroup.setAttribute('role', 'group');
  scenarioGroup.setAttribute('aria-label', 'Compare typing vs Grim scenarios');

  const raceHeadRight = el('div', 'hero-race-controls');
  const speedupLabel = el('span', 'hero-race-speedup tnum');
  const replayBtn = el('button', 'hero-race-replay', 'Replay');
  replayBtn.type = 'button';
  replayBtn.id = 'hero-race-replay';
  raceHeadRight.append(speedupLabel, replayBtn);
  raceHead.append(scenarioGroup, raceHeadRight);

  const proofBody = el('div', 'hero-proof-body');

  // Left pane: raw filler-heavy speech + Grim live timer/track
  const beforePane = el('div', 'hero-proof-pane');
  const beforeLabel = el('div', 'hero-proof-label', 'Raw speech · Hold Copilot');
  const rawBox = el('div', 'hero-raw-text');
  const grimRow = el('div', 'hero-proof-meter');
  const grimMeta = el('div', 'hero-race-meta');
  const grimName = el('span', 'hero-race-label');
  grimName.append(el('span', 'status-dot'), el('span', undefined, 'Grim · F23'));
  const grimTimer = el('span', 'hero-race-timer tnum', '0.0s');
  grimMeta.append(grimName, grimTimer);
  const grimTrack = el('div', 'hero-race-track');
  const grimFill = el('div', 'hero-race-fill hero-race-fill-grim');
  grimTrack.appendChild(grimFill);
  grimRow.append(grimMeta, grimTrack);
  beforePane.append(beforeLabel, rawBox, grimRow);

  // Right pane: clean text delivered to target app + slower keyboard typing race
  const afterPane = el('div', 'hero-proof-pane hero-proof-pane-after');
  const afterLabel = el('div', 'hero-proof-label hero-proof-label-app');
  const afterAppText = el('span', undefined, 'Delivered in VS Code');
  afterLabel.append(afterAppText);
  const grimTextEl = el('div', 'hero-race-text hero-race-text-grim');

  const typeRow = el('div', 'hero-proof-meter');
  const typeMeta = el('div', 'hero-race-meta');
  const typeName = el('span', 'hero-race-label hero-race-label-muted', 'Keyboard · 48 WPM');
  const typeTimer = el('span', 'hero-race-timer tnum', '0.0s');
  typeMeta.append(typeName, typeTimer);
  const typeTextEl = el('div', 'hero-typing-preview');
  const typeValue = el('span');
  const typeCaret = el('span', 'hero-race-caret');
  typeCaret.setAttribute('aria-hidden', 'true');
  typeTextEl.append(typeValue, typeCaret);
  const typeTrack = el('div', 'hero-race-track');
  const typeFill = el('div', 'hero-race-fill hero-race-fill-typing');
  typeTrack.appendChild(typeFill);
  typeRow.append(typeMeta, typeTextEl, typeTrack);
  afterPane.append(afterLabel, grimTextEl, typeRow);

  proofBody.append(beforePane, afterPane);
  raceBox.append(raceHead, proofBody);

  copy.append(kicker, h1, sub, switcher, ctaRow, metaNote, raceBox);
  content.appendChild(copy);

  // Floating bottom interactive studio dock
  const dockWrap = el('div', 'container cinema-dock-wrap');
  const pill = el('div', 'floating-pill cinema-pill');
  pill.setAttribute('role', 'status');
  pill.setAttribute('aria-live', 'polite');
  const dots = el('span', 'pill-wave-dots');
  dots.setAttribute('aria-hidden', 'true');
  for (const h of [6, 13, 18, 13, 6]) {
    const i = document.createElement('i');
    i.style.height = `${h}px`;
    dots.appendChild(i);
  }
  const statusDot = el('span', 'status-dot');
  const statusChip = el('span', 'pill-status mono', STATUS_LABELS.idle);
  const pillText = el('span', 'pill-text', PILL_PREVIEW_TEXT.idle);
  pill.append(dots, pillText, statusDot, statusChip);

  const dock = el('div', 'cinema-dock');
  dock.setAttribute('role', 'region');
  dock.setAttribute('aria-label', 'Interactive 3D acoustic controls');

  const modeGroup = el('div', 'mode-pills');
  modeGroup.setAttribute('role', 'group');
  modeGroup.setAttribute('aria-label', 'Visualizer acoustic mode');

  const actionBtns = el('div', 'chamber-action-btns');
  const holdBtn = el('button', 'dictate-hold-btn', 'Hold to dictate');
  holdBtn.type = 'button';
  holdBtn.id = 'hero-hold-btn';

  const micBtn = el('button', 'mic-toggle-btn', 'Live Mic');
  micBtn.type = 'button';
  micBtn.setAttribute('aria-pressed', 'false');

  const micNotice = el('p', 'cinema-mic-notice');
  micNotice.hidden = true;
  micNotice.setAttribute('role', 'status');

  actionBtns.append(holdBtn, micBtn);
  dock.append(modeGroup, actionBtns);
  dockWrap.append(pill, dock, micNotice);

  section.append(canvasWrap, content, dockWrap);

  const stage = new HeroAcousticStage(canvas, section, fallback);
  let activeMode: SceneMode = 'idle';
  let micActive = false;
  let disposed = false;
  let deliverTimer: number | null = null;
  let spaceHeld = false;
  let raceRaf = 0;
  const fallbackScenario = TYPING_SCENARIOS[0];
  if (!fallbackScenario) {
    throw new Error('TYPING_SCENARIOS must not be empty');
  }
  let activeScenario: TypingScenario = fallbackScenario;
  const scenarioButtons: HTMLButtonElement[] = [];
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const playbackSpeed = 2.6;

  const renderRawSegments = (scenario: TypingScenario) => {
    rawBox.replaceChildren();
    rawBox.lang = scenario.id === 'hinglish' ? 'hi' : 'en';
    for (const seg of scenario.rawSegments) {
      if (seg.removed) {
        rawBox.appendChild(el('del', 'raw-removed', seg.text));
      } else {
        rawBox.appendChild(el('span', undefined, seg.text));
      }
    }
  };

  let lastGrimText = '';
  let lastGrimTimer = '';
  let lastGrimDone: boolean | null = null;
  let lastGrimDecoding: boolean | null = null;
  let lastGrimProgress = -1;
  let lastTypeText = '';
  let lastTypeTimer = '';
  let lastTypeDone: boolean | null = null;
  let lastTypeProgress = -1;

  const paintTypingRace = (elapsedMs: number) => {
    const frame = computeTypingRaceFrame(activeScenario, elapsedMs, playbackSpeed, reducedMotion);
    if (frame.grimText !== lastGrimText) {
      lastGrimText = frame.grimText;
      grimTextEl.textContent = frame.grimText;
    }
    if (frame.grimDone !== lastGrimDone) {
      lastGrimDone = frame.grimDone;
      grimTextEl.classList.toggle('is-done', frame.grimDone);
    }
    const isDecoding = frame.grimPhase === 'decoding';
    if (isDecoding !== lastGrimDecoding) {
      lastGrimDecoding = isDecoding;
      grimTextEl.classList.toggle('is-decoding', isDecoding);
    }
    const grimTimerText = frame.grimDone
      ? `DONE · ${frame.grimElapsedSec.toFixed(1)}s`
      : `${frame.grimElapsedSec.toFixed(1)}s`;
    if (grimTimerText !== lastGrimTimer) {
      lastGrimTimer = grimTimerText;
      grimTimer.textContent = grimTimerText;
    }
    if (Math.abs(frame.grimProgress - lastGrimProgress) > 0.001) {
      lastGrimProgress = frame.grimProgress;
      grimFill.style.transform = `scaleX(${frame.grimProgress.toFixed(4)})`;
    }

    const nextTypeText = frame.typingText || ' ';
    if (nextTypeText !== lastTypeText) {
      lastTypeText = nextTypeText;
      typeValue.textContent = nextTypeText;
    }
    if (frame.typingDone !== lastTypeDone) {
      lastTypeDone = frame.typingDone;
      typeCaret.hidden = frame.typingDone;
    }
    const typeTimerText = `${frame.typingElapsedSec.toFixed(1)}s`;
    if (typeTimerText !== lastTypeTimer) {
      lastTypeTimer = typeTimerText;
      typeTimer.textContent = typeTimerText;
    }
    if (Math.abs(frame.typingProgress - lastTypeProgress) > 0.001) {
      lastTypeProgress = frame.typingProgress;
      typeFill.style.transform = `scaleX(${frame.typingProgress.toFixed(4)})`;
    }
    return frame;
  };

  const startTypingRace = (scenario: TypingScenario) => {
    window.cancelAnimationFrame(raceRaf);
    activeScenario = scenario;
    lastGrimText = '';
    lastGrimTimer = '';
    lastGrimDone = null;
    lastGrimDecoding = null;
    lastGrimProgress = -1;
    lastTypeText = '';
    lastTypeTimer = '';
    lastTypeDone = null;
    lastTypeProgress = -1;
    const isHindi = scenario.id === 'hinglish';
    grimTextEl.lang = isHindi ? 'hi' : 'en';
    typeValue.lang = isHindi ? 'hi' : 'en';
    afterAppText.textContent = `Delivered in ${scenario.appName}`;
    renderRawSegments(scenario);
    speedupLabel.textContent = `${computeTypingSpeedup(scenario).toFixed(1)}× faster`;
    for (const btn of scenarioButtons) {
      const active = btn.dataset.scenario === scenario.id;
      btn.classList.toggle('active', active);
      btn.setAttribute('aria-pressed', String(active));
    }

    if (reducedMotion) {
      paintTypingRace(0);
      return;
    }

    const start = performance.now();
    const step = (now: number) => {
      if (disposed) {
        return;
      }
      const frame = paintTypingRace(now - start);
      if (!frame.typingDone || !frame.grimDone) {
        raceRaf = window.requestAnimationFrame(step);
      }
    };
    paintTypingRace(0);
    raceRaf = window.requestAnimationFrame(step);
  };

  for (const scenario of TYPING_SCENARIOS) {
    const btn = el('button', 'hero-race-tab');
    btn.type = 'button';
    btn.dataset.scenario = scenario.id;
    btn.append(createAppIconSvg(scenario.appId), el('span', undefined, scenario.label));
    btn.addEventListener('click', () => startTypingRace(scenario));
    scenarioButtons.push(btn);
    scenarioGroup.appendChild(btn);
  }
  replayBtn.addEventListener('click', () => startTypingRace(activeScenario));
  startTypingRace(activeScenario);

  const modeButtons: HTMLButtonElement[] = [];

  const clearDeliverTimer = () => {
    if (deliverTimer !== null) {
      window.clearTimeout(deliverTimer);
      deliverTimer = null;
    }
  };

  const setMode = (mode: SceneMode, cancelTimer = true) => {
    if (cancelTimer) {
      clearDeliverTimer();
    }
    activeMode = mode;
    stage.setMode(mode);
    statusChip.textContent = STATUS_LABELS[mode];
    pillText.textContent = PILL_PREVIEW_TEXT[mode];
    statusDot.className = 'status-dot';
    if (mode === 'listening') {
      statusDot.classList.add('recording');
    } else if (mode === 'transcribing') {
      statusDot.classList.add('transcribing');
    } else if (mode === 'meeting') {
      statusDot.classList.add('meeting');
    }
    for (const btn of modeButtons) {
      const isMatch = btn.dataset.mode === mode;
      btn.classList.toggle('active', isMatch);
      btn.setAttribute('aria-pressed', String(isMatch));
    }
  };

  for (const [id, label] of [
    ['idle', 'Idle'],
    ['listening', 'Dictation'],
    ['transcribing', 'Vulkan Burst'],
    ['meeting', 'Meeting Dual-Stream'],
  ] as const) {
    const btn = el('button', 'mode-pill', label);
    btn.type = 'button';
    btn.dataset.mode = id;
    btn.addEventListener('click', () => setMode(id));
    modeButtons.push(btn);
    modeGroup.appendChild(btn);
  }
  setMode('idle');

  const pressDown = () => {
    clearDeliverTimer();
    holdBtn.classList.add('active');
    holdBtn.textContent = 'Listening… release';
    stage.setPressed(true);
    setMode('listening');
  };
  const pressUp = () => {
    if (!holdBtn.classList.contains('active')) {
      return;
    }
    holdBtn.classList.remove('active');
    holdBtn.textContent = 'Hold to dictate';
    stage.setPressed(false);
    setMode('transcribing');
    deliverTimer = window.setTimeout(() => {
      deliverTimer = null;
      if (!disposed && activeMode === 'transcribing') {
        setMode('delivered', false);
      }
    }, 950);
  };

  holdBtn.addEventListener('pointerdown', (event) => {
    holdBtn.setPointerCapture(event.pointerId);
    pressDown();
  });
  holdBtn.addEventListener('pointerup', (event) => {
    if (holdBtn.hasPointerCapture(event.pointerId)) {
      holdBtn.releasePointerCapture(event.pointerId);
    }
    pressUp();
  });
  holdBtn.addEventListener('pointercancel', pressUp);
  holdBtn.addEventListener('blur', pressUp);
  holdBtn.addEventListener('keydown', (event) => {
    if ((event.key === ' ' || event.key === 'Enter') && !event.repeat) {
      event.preventDefault();
      pressDown();
    }
  });
  holdBtn.addEventListener('keyup', (event) => {
    if (event.key === ' ' || event.key === 'Enter') {
      event.preventDefault();
      pressUp();
    }
  });

  const onWindowKeyDown = (event: KeyboardEvent) => {
    if (event.key !== ' ' || event.repeat || spaceHeld || isEditableTarget(event.target)) {
      return;
    }
    if (window.scrollY > window.innerHeight * 0.65) {
      return;
    }
    event.preventDefault();
    spaceHeld = true;
    pressDown();
  };
  const onWindowKeyUp = (event: KeyboardEvent) => {
    if (event.key === ' ' && spaceHeld) {
      spaceHeld = false;
      pressUp();
    }
  };
  window.addEventListener('keydown', onWindowKeyDown);
  window.addEventListener('keyup', onWindowKeyUp);

  micBtn.addEventListener('click', async () => {
    const next = !micActive;
    micBtn.disabled = true;
    try {
      const result = await stage.toggleMicrophone(next);
      if (disposed) {
        return;
      }
      micActive = next && result.ok;
      micBtn.classList.toggle('active', micActive);
      micBtn.setAttribute('aria-pressed', String(micActive));
      micBtn.textContent = micActive ? 'Stop Mic' : 'Live Mic';
      micNotice.textContent = result.message;
      micNotice.hidden = false;
      setMode(micActive ? 'listening' : 'idle');
    } finally {
      if (!disposed) {
        micBtn.disabled = false;
      }
    }
  });

  return {
    element: section,
    dispose: () => {
      disposed = true;
      window.cancelAnimationFrame(raceRaf);
      clearDeliverTimer();
      window.removeEventListener('keydown', onWindowKeyDown);
      window.removeEventListener('keyup', onWindowKeyUp);
      stage.dispose();
    },
  };
}
