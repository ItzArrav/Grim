import { describe, expect, it } from 'vitest';
import { detectPlatform, getPlatformDownload } from '../../src/core/platformDetect.ts';

describe('Grim platform detection & download resolver', () => {
  it('detects Linux and defaults other user agents to Windows', () => {
    expect(detectPlatform('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')).toBe('windows');
    expect(detectPlatform('Mozilla/5.0 (X11; Linux x86_64)')).toBe('linux');
    expect(detectPlatform('Mozilla/5.0 (Linux; Android 14; Pixel 8)')).toBe('windows');
    expect(detectPlatform('Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)')).toBe('windows');
    expect(detectPlatform('')).toBe('windows');
  });

  it('returns verified Grim binary URL for Windows and install script for Linux', () => {
    const win = getPlatformDownload('windows');
    expect(win.url).toBe('https://github.com/itzArrav/Grim');
    expect(win.primaryLabel).toContain('Windows');
    expect(win.command).toContain('grim.exe');

    const linux = getPlatformDownload('linux');
    expect(linux.url).toBe('https://github.com/ItzArrav/Grim#linux-linux-mint-xfce-ubuntu-fedora');
    expect(linux.primaryLabel).toContain('Linux');
    expect(linux.command).toContain('./scripts/install-linux.sh');
  });
});
