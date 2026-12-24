import { GRIM_LINKS } from '../data/content.ts';

export type PlatformId = 'windows' | 'linux';

export interface PlatformDownload {
  readonly id: PlatformId;
  readonly primaryLabel: string;
  readonly secondaryNote: string;
  readonly url: string;
  readonly command: string;
}

export function detectPlatform(userAgent: string): PlatformId {
  const ua = userAgent.toLowerCase();
  if (ua.includes('linux') && !ua.includes('android')) {
    return 'linux';
  }
  return 'windows';
}

export function getPlatformDownload(platform: PlatformId): PlatformDownload {
  switch (platform) {
    case 'linux':
      return {
        id: 'linux',
        primaryLabel: 'Install on Linux (X11 / Wayland)',
        secondaryNote: 'Runs scripts/install-linux.sh · Mint XFCE, Ubuntu, Fedora',
        url: GRIM_LINKS.linuxDocs,
        command: 'git clone https://github.com/ItzArrav/Grim.git && cd Grim && chmod +x scripts/install-linux.sh && ./scripts/install-linux.sh',
      };
    case 'windows':
      return {
        id: 'windows',
        primaryLabel: 'Download for Windows (.exe)',
        secondaryNote: 'Single native binary · Vulkan GPU enabled · No installer needed',
        url: GRIM_LINKS.windowsExe,
        command: '.\\grim.exe --file testdata\\jfk.wav',
      };
  }
}
