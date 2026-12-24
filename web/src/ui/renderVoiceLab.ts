import { simulatePostProcess } from '../core/voiceSimulator.ts';
import { VOICE_LAB_PRESETS } from '../data/content.ts';
import { el } from './dom.ts';

export function buildVoiceLabSection(): HTMLElement {
  const section = el('section', 'section');
  section.id = 'voice-lab';
  const container = el('div', 'container');

  const header = el('div', 'section-header reveal');
  header.append(
    el('span', 'eyebrow', 'Interactive Post-Processing Lab'),
    el('h2', 'section-title', 'Raw Whisper out. Clean command in.'),
    el(
      'p',
      'section-lead',
      'Try Grim’s deterministic Rust post-processor (src/postprocess.rs) right in your browser — no LLM, no cloud call. Test fillers, Hindi hesitations, inline edits, spoken URLs, lists, and voice commands.',
    ),
  );

  const stack = el('div', 'stack lab-stack');
  stack.dataset.zoom = 'spotlight';

  const presetRow = el('div', 'lab-presets');
  presetRow.setAttribute('role', 'group');
  presetRow.setAttribute('aria-label', 'Sample transcript presets');

  const grid = el('div', 'lab-grid');

  // Input pane
  const inputPane = el('div', 'lab-pane');
  const label = el('label', 'lab-label', 'Spoken transcript input');
  label.htmlFor = 'voice-lab-input';

  const textarea = el('textarea', 'lab-textarea');
  textarea.id = 'voice-lab-input';
  textarea.maxLength = 4000;
  textarea.value = VOICE_LAB_PRESETS[0]?.raw ?? '';
  textarea.setAttribute('data-lenis-prevent', '');

  const togglesWrap = el('div', 'toggle-list');
  const makeToggle = (id: string, text: string, checked: boolean) => {
    const lbl = el('label', 'toggle-item');
    const cb = document.createElement('input');
    cb.type = 'checkbox';
    cb.id = id;
    cb.checked = checked;
    lbl.append(cb, el('span', undefined, text));
    return { lbl, cb };
  };

  const tFillers = makeToggle('toggle-fillers', 'remove_fillers', true);
  const tCommands = makeToggle('toggle-commands', 'voice_commands', true);
  const tContext = makeToggle('toggle-context', 'context_aware', true);
  togglesWrap.append(tFillers.lbl, tCommands.lbl, tContext.lbl);
  inputPane.append(label, textarea, togglesWrap);

  // Output pane
  const outputPane = el('div', 'lab-pane lab-pane-out');
  const outLabel = el('div', 'lab-label', 'Delivered output');
  const liveWrap = el('div');
  liveWrap.setAttribute('aria-live', 'polite');

  const outBox = el('div', 'lab-output-box');
  outBox.id = 'voice-lab-output';

  const actionRow = el('div', 'lab-action-row');
  const actionLabel = el('span', 'lab-action-key', 'CommandAction');
  const actionBadge = el('span', 'action-chip');
  actionBadge.id = 'voice-lab-action';
  actionRow.append(actionLabel, actionBadge);

  const stageChips = el('div', 'stage-chips');
  liveWrap.append(outBox, actionRow, stageChips);
  outputPane.append(outLabel, liveWrap);

  const presetBtns: HTMLButtonElement[] = [];
  let debounceTimer: number | null = null;

  const updateOutput = () => {
    const result = simulatePostProcess(textarea.value, {
      removeFillers: tFillers.cb.checked,
      voiceCommands: tCommands.cb.checked,
      contextAware: tContext.cb.checked,
    });
    outBox.textContent = result.text || '(No text pasted — action or silence filter triggered)';
    actionBadge.textContent = result.action.label;
    actionBadge.className = 'action-chip';
    if (result.action.kind === 'StartMeeting' || result.action.kind === 'StopMeeting') {
      actionBadge.classList.add('rose');
    } else if (result.action.kind === 'SendNow' || result.action.kind === 'SendAfter') {
      actionBadge.classList.add('emerald');
    } else if (result.action.kind === 'UndoLast') {
      actionBadge.classList.add('orange');
    }

    stageChips.replaceChildren();
    for (const stage of result.stages) {
      stageChips.appendChild(
        el('span', stage.changed ? 'stage-chip active' : 'stage-chip', stage.label),
      );
    }
  };

  VOICE_LAB_PRESETS.forEach((preset, idx) => {
    const btn = el('button', 'preset-chip', preset.label);
    btn.type = 'button';
    btn.setAttribute('aria-pressed', String(idx === 0));
    if (idx === 0) {
      btn.classList.add('active');
    }
    btn.addEventListener('click', () => {
      textarea.value = preset.raw;
      for (const other of presetBtns) {
        const active = other === btn;
        other.classList.toggle('active', active);
        other.setAttribute('aria-pressed', String(active));
      }
      if (debounceTimer !== null) {
        window.clearTimeout(debounceTimer);
        debounceTimer = null;
      }
      updateOutput();
    });
    presetBtns.push(btn);
    presetRow.appendChild(btn);
  });

  textarea.addEventListener('input', () => {
    for (const other of presetBtns) {
      other.classList.remove('active');
      other.setAttribute('aria-pressed', 'false');
    }
    if (debounceTimer !== null) {
      window.clearTimeout(debounceTimer);
    }
    debounceTimer = window.setTimeout(() => {
      debounceTimer = null;
      updateOutput();
    }, 120);
  });
  tFillers.cb.addEventListener('change', updateOutput);
  tCommands.cb.addEventListener('change', updateOutput);
  tContext.cb.addEventListener('change', updateOutput);
  updateOutput();

  grid.append(inputPane, outputPane);
  stack.append(presetRow, grid);
  container.append(header, stack);
  section.appendChild(container);
  return section;
}
