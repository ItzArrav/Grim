import { describe, expect, it } from 'vitest';
import { simulatePostProcess } from '../../src/core/voiceSimulator.ts';

const ALL_ON = {
  removeFillers: true,
  voiceCommands: true,
  contextAware: true,
} as const;

describe('Grim deterministic voice post-processor simulator', () => {
  it('strips bracketed/parenthesized annotations and drops silence hallucinations', () => {
    expect(simulatePostProcess('[music] Thank you.', ALL_ON).text).toBe('');
    expect(simulatePostProcess('um thank you.', ALL_ON).text).toBe('');
    expect(simulatePostProcess('(cough) *sigh*', ALL_ON).text).toBe('');
    expect(simulatePostProcess('   ...  ', ALL_ON).text).toBe('');
    expect(simulatePostProcess('[blank_audio] hello Grim.', { ...ALL_ON, contextAware: false }).text).toBe('hello Grim.');
  });

  it('removes English and Hindi filler hesitations without mangling words', () => {
    const res = simulatePostProcess('Um, uh, we should, hmm, ship this today.', { ...ALL_ON, contextAware: false });
    expect(res.text).toBe('we should, ship this today.');
    expect(res.stages.some((s) => s.label === 'Fillers removed' && s.changed)).toBe(true);

    const kept = simulatePostProcess('Um, ship this today.', { ...ALL_ON, removeFillers: false });
    expect(kept.text).toContain('Um');

    const hi = simulatePostProcess('हम, आज office जाना है।', ALL_ON);
    expect(hi.text).toBe('आज office जाना है।');
  });

  it('normalizes spoken URLs and collapses repetition loops', () => {
    const url = simulatePostProcess('open github dot com slash itzarrav slash grim', ALL_ON);
    expect(url.text).toBe('open github.com/itzarrav/grim');

    const httpsUrl = simulatePostProcess('visit https colon slash slash example dot org', ALL_ON);
    expect(httpsUrl.text).toBe('visit https://example.org');

    const proseAfterUrl = simulatePostProcess('check docs.rs/tokio please', ALL_ON);
    expect(proseAfterUrl.text).toBe('check docs.rs/tokio please');

    const loop = simulatePostProcess('the the the build passed passed passed', ALL_ON);
    expect(loop.text).toBe('the build passed');
  });

  it('applies inline self-corrections like wait no and scratch that', () => {
    const corrected = simulatePostProcess('meet at three wait no four', ALL_ON);
    expect(corrected.text).toBe('meet at four');

    const scratched = simulatePostProcess('send to bob scratch that send to alice', ALL_ON);
    expect(scratched.text).toBe('send to alice');

    expect(simulatePostProcess('wrong line scratch that', ALL_ON).text).toBe('');
  });

  it('formats spoken lists when voiceCommands is enabled', () => {
    const list = simulatePostProcess(
      'first benchmark cpu second benchmark vulkan third run tests',
      ALL_ON,
    );
    expect(list.text).toBe('1. benchmark cpu\n2. benchmark vulkan\n3. run tests');

    const disabled = simulatePostProcess(
      'first benchmark cpu second benchmark vulkan',
      { ...ALL_ON, voiceCommands: false },
    );
    expect(disabled.text).not.toContain('\n');
  });

  it('extracts deterministic command actions', () => {
    expect(simulatePostProcess('meeting is on', ALL_ON).action).toEqual({
      kind: 'StartMeeting',
      label: 'Start dual-stream meeting',
    });
    expect(simulatePostProcess('stop meeting', ALL_ON).action).toEqual({
      kind: 'StopMeeting',
      label: 'Stop meeting & save Markdown',
    });
    expect(simulatePostProcess('lgtm ship it send it', ALL_ON).action).toEqual({
      kind: 'SendNow',
      label: 'Deliver + Enter',
    });
    expect(simulatePostProcess('pushing fix now send after 30 seconds', ALL_ON)).toMatchObject({
      text: 'pushing fix now',
      action: { kind: 'SendAfter', seconds: 30, label: 'Delayed send · 30s' },
    });
    expect(simulatePostProcess('pushing fix now send after 1 second', ALL_ON)).toMatchObject({
      text: 'pushing fix now',
      action: { kind: 'SendAfter', seconds: 1, label: 'Delayed send · 1s' },
    });
    expect(simulatePostProcess('undo that', ALL_ON).action).toEqual({
      kind: 'UndoLast',
      label: 'Ctrl+Z undo last',
    });
  });

  it('strips trailing period in context-aware short chat mode while preserving ellipsis', () => {
    const chat = simulatePostProcess('hello grim.', ALL_ON);
    expect(chat.text).toBe('hello grim');

    const ellipsis = simulatePostProcess('hello grim...', ALL_ON);
    expect(ellipsis.text).toBe('hello grim...');

    const raw = simulatePostProcess('hello grim.', { ...ALL_ON, contextAware: false });
    expect(raw.text).toBe('hello grim.');
  });

  it('normalizes Grim product name variants after greeting or filler', () => {
    expect(simulatePostProcess('hi, um, Graham.', ALL_ON).text).toBe('hi, Grim');
    expect(simulatePostProcess('grimm is fast.', ALL_ON).text).toBe('Grim is fast');
  });
});
