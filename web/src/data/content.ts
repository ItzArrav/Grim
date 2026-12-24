export const GRIM_LINKS = Object.freeze({
  repo: 'https://github.com/ItzArrav/Grim',
  windowsExe: 'https://github.com/itzArrav/Grim',
  linuxDocs: 'https://github.com/ItzArrav/Grim#linux-linux-mint-xfce-ubuntu-fedora',
  evaluationDoc: 'https://github.com/ItzArrav/Grim/blob/main/docs/EVALUATION.md',
  ciWorkflow: 'https://github.com/ItzArrav/Grim/actions',
});

export interface ManifestoToken {
  readonly text: string;
  readonly accent?: boolean;
}

export const MANIFESTO_TOKENS: readonly ManifestoToken[] = Object.freeze([
  { text: 'Your' }, { text: 'keyboard' }, { text: 'was' }, { text: 'built' }, { text: 'for' },
  { text: '48', accent: true }, { text: 'words', accent: true }, { text: 'a' }, { text: 'minute' },
  { text: '—' }, { text: 'great' }, { text: 'for' }, { text: 'variable' }, { text: 'names,' },
  { text: 'a' }, { text: 'bottleneck' }, { text: 'for' }, { text: 'full' }, { text: 'thoughts.' },
  { text: 'Grim' }, { text: 'turns' }, { text: 'your' }, { text: 'Copilot' }, { text: 'key' },
  { text: 'into' }, { text: 'a' }, { text: '150', accent: true }, { text: 'WPM', accent: true },
  { text: 'local' }, { text: 'voice' }, { text: 'engine' }, { text: 'for' }, { text: 'prompts,' },
  { text: 'replies,' }, { text: 'Hindi,' }, { text: 'and' }, { text: 'meeting' }, { text: 'notes.' },
  { text: 'Zero', accent: true }, { text: 'cloud', accent: true }, { text: 'lag.', accent: true },
  { text: 'Zero' }, { text: 'Electron' }, { text: 'bloat.' },
  { text: '11.8', accent: true }, { text: 'MB', accent: true }, { text: 'in' }, { text: 'your' }, { text: 'tray.' },
]);

export interface WhyGrimPoint {
  readonly kicker: string;
  readonly title: string;
  readonly body: string;
  readonly tags: readonly string[];
}

export const WHY_GRIM_POINTS: readonly WhyGrimPoint[] = Object.freeze([
  {
    kicker: 'Speed of thought',
    title: 'Prompts, replies & docs in a third of the time',
    body: 'Typing a 50-word prompt to an AI coding agent, Slack thread, or PR comment takes ~60 seconds plus backspacing. Hold Copilot and speak it in ~18 seconds; Grim strips "um", "uh", and "wait no" corrections automatically.',
    tags: ['~150 vs ~48 WPM', 'Zero backspacing', 'Types at cursor'],
  },
  {
    kicker: 'Zero layout switching',
    title: 'English, Hindi & Hinglish without breaking flow',
    body: 'Typing Devanagari हिन्दी on a QWERTY keyboard or toggling layouts mid-sentence slows everyone down. Speak naturally in English, Hindi, or mixed Hinglish and clean text lands wherever you are typing.',
    tags: ['Auto · EN · हिन्दी', 'Hinglish mode', '90+ languages'],
  },
  {
    kicker: 'Zero trade-offs',
    title: 'Why you won’t turn it off after a week',
    body: 'Most people go back to typing because cloud dictation apps lag, upload private code and calls, cost $15/mo, or burn 500 MB of Electron RAM. Grim stays silent at 11.8 MB RAM, runs 100% offline on your GPU, and is MIT open source.',
    tags: ['11.8 MB idle', '100% offline', 'MIT · $0'],
  },
]);

export interface FeatureCard {
  readonly title: string;
  readonly body: string;
  readonly tags: readonly string[];
}

export const FEATURE_CARDS: readonly FeatureCard[] = Object.freeze([
  {
    title: 'Copilot key & global hotkeys',
    body: 'Native Win32 WH_KEYBOARD_LL and Linux evdev hooks swallow F23 / Win+Shift+F23 without triggering Windows Copilot or Search. Includes Ctrl+Alt+V Paste Last.',
    tags: ['WH_KEYBOARD_LL', 'evdev', 'F23', 'Ctrl+Alt+V'],
  },
  {
    title: 'English, Hindi & Hinglish',
    body: 'Supports 90+ Whisper languages with Auto, English, and Devanagari हिन्दी modes, plus optional Latin-script Hinglish prompting and per-app writing styles.',
    tags: ['Auto', 'English', 'हिन्दी', 'Hinglish'],
  },
  {
    title: 'Dual-stream meeting diarization',
    body: 'Say "meeting is on" or auto-detect Zoom, Meet, Teams, Slack, and Discord. Separates Mic (You) and WASAPI/PipeWire loopback (Remote) at capture time.',
    tags: ['Mic + loopback', 'No call bot', 'Markdown notes'],
  },
  {
    title: 'Pause-aware chunks & live pill',
    body: 'Long dictations transcribe mid-pause (~8–14 s chunks) so text lands shortly after release. A click-through Win32 layered pill streams partial words at 0% idle CPU.',
    tags: ['8–14 s chunks', 'Win32 layered pill', '0% idle CPU'],
  },
  {
    title: 'Deterministic voice commands',
    body: 'Immediate or delayed sends ("send after 30 seconds"), inline self-corrections ("scratch that", "wait no"), spoken URLs, multi-line lists, and edit shortcuts.',
    tags: ['src/postprocess.rs', 'Self-corrections', 'Zero LLM'],
  },
  {
    title: 'Opt-in RNNoise & media CLI',
    body: 'Pure-Rust nnnoiseless noise suppression for noisy rooms plus symphonia multi-format decoding to transcribe WAV, MP3, M4A, MP4, OGG, FLAC, MKV, and WEBM.',
    tags: ['nnnoiseless', 'WAV · MP3 · M4A · MP4 · FLAC'],
  },
]);

export interface FaqItem {
  readonly question: string;
  readonly answer: string;
}

export const FAQ_ITEMS: readonly FaqItem[] = Object.freeze([
  {
    question: 'Is Grim free and open source?',
    answer: 'Yes. Grim is released under the MIT license with no account, subscription, or word limit. Prebuilt binaries and source live on GitHub.',
  },
  {
    question: 'Does dictation run completely offline?',
    answer: 'Yes. After downloading a quantized Whisper GGML model once, audio capture, Vulkan GPU or CPU decoding, and post-processing all run locally on your machine.',
  },
  {
    question: 'Why is idle memory only 11.8 MB?',
    answer: 'Grim is pure Rust with zero Electron or WebView runtime. The native egui/eframe dashboard window is only created when you open it and dropped on close.',
  },
  {
    question: 'Does a bot join my Zoom, Meet, or Teams calls?',
    answer: 'No. Grim records your microphone (You) and system loopback audio (Remote) separately at capture time and writes clean Markdown notes locally.',
  },
  {
    question: 'Can coding agents read my transcripts and history?',
    answer: 'Yes. Run grim mcp for a read-only stdio JSON-RPC MCP server exposing list_meetings, search_transcripts, get_transcript, and search_history, or query 127.0.0.1:7865.',
  },
  {
    question: 'How well does it handle Hindi and Hinglish?',
    answer: 'Grim bundles Noto Sans Devanagari in the native UI and supports Auto, English, Devanagari हिन्दी modes, and optional Latin-script Hinglish prompting across 90+ Whisper languages.',
  },
]);

export interface VoiceLabPreset {
  readonly id: string;
  readonly label: string;
  readonly raw: string;
}

export const VOICE_LAB_PRESETS: readonly VoiceLabPreset[] = Object.freeze([
  {
    id: 'fillers',
    label: 'Fillers + Correction',
    raw: 'Um, uh, meet at three wait no four, and open github dot com slash itzarrav slash grim',
  },
  {
    id: 'meeting',
    label: 'Meeting Voice Trigger',
    raw: '[music] meeting is on',
  },
  {
    id: 'list',
    label: 'Spoken List',
    raw: 'first benchmark cpu second benchmark vulkan third run tests',
  },
  {
    id: 'delayed',
    label: 'Delayed Send',
    raw: 'Uh, pushing the release fix now send after 30 seconds',
  },
  {
    id: 'hinglish',
    label: 'Hindi + English',
    raw: 'हम, आज build verify करना है send it',
  },
]);

export const PIPELINE_ASCII = `hotkey-hook thread (WH_KEYBOARD_LL / evdev)        tray thread (tray-icon / ksni)
        │ HotkeyEvent::{Pressed,Released}                   │ AppCommand::{OpenUi,Toggle,Meeting,Quit}
        ▼                                                   ▼
main thread (orchestrator): cpal mic (+ loopback) ◄── ui-manager thread (eframe dashboard,
        │ 16 kHz mono chunks via crossbeam_channel        created on demand, dropped on close)
        ▼
asr-worker thread (below-normal): WhisperContext (CPU / Vulkan GPU) or optional Cloud API
        │ Result<Transcript>
        ▼
postprocess::clean → parse_command → apply_context → inject::deliver / notes/*.md`;

export const MCP_CONFIG_JSON = `{
  "mcpServers": {
    "grim": {
      "command": "grim",
      "args": ["mcp"]
    }
  }
}`;

export interface McpToolItem {
  readonly name: string;
  readonly desc: string;
}

export const MCP_TOOLS: readonly McpToolItem[] = Object.freeze([
  { name: 'list_meetings', desc: 'List saved meeting Markdown notes recorded by Grim, newest first.' },
  { name: 'search_transcripts', desc: 'Keyword search across Grim meeting transcripts and notes.' },
  { name: 'get_transcript', desc: 'Read a meeting file, optionally filtered to speaker You or Remote.' },
  { name: 'search_history', desc: 'Search local voice dictation history entries stored in history.jsonl.' },
]);

export interface HttpEndpointItem {
  readonly method: string;
  readonly path: string;
  readonly desc: string;
}

export const HTTP_ENDPOINTS: readonly HttpEndpointItem[] = Object.freeze([
  { method: 'GET', path: '/status', desc: 'Current phase, active model, live partial text, weekly word stats.' },
  { method: 'GET', path: '/history?limit=10', desc: 'Recent dictations (newest first, clamped 1..100).' },
  { method: 'GET', path: '/notes?q=...', desc: 'List, keyword search, or read meeting transcript Markdown.' },
  { method: 'POST', path: '/toggle', desc: 'Start or stop active dictation session.' },
  { method: 'POST', path: '/meeting', desc: 'Start or stop dual-stream meeting note recording.' },
  { method: 'POST', path: '/cancel', desc: 'Cancel active dictation without pasting.' },
]);

export const CLI_SNIPPET = `# Replay any WAV or media file without opening the GUI
grim --file testdata\\jfk.wav
grim transcribe recording.mp4

# Control the running tray daemon via 127.0.0.1:7865
grim status
grim toggle
grim meeting

# Hardware diagnostics
grim --list-devices
grim --test-mic
grim --sniff-keys`;

export interface InstallTarget {
  readonly id: 'windows' | 'mint' | 'ubuntu';
  readonly label: string;
  readonly filename: string;
  readonly code: string;
}

export const INSTALL_TARGETS: readonly InstallTarget[] = Object.freeze([
  {
    id: 'windows',
    label: 'Windows 11',
    filename: 'PowerShell — Single binary',
    code: `# Download dist/grim.exe from GitHub, then verify without a mic:
.\\grim.exe --file testdata\\jfk.wav
.\\grim.exe --list-devices

# Build from source with Vulkan GPU acceleration:
. .\\scripts\\dev-env.ps1
cargo test --locked
cargo build --release --features gpu --locked`,
  },
  {
    id: 'mint',
    label: 'Linux Mint XFCE (X11)',
    filename: 'bash — evdev + xdotool + PipeWire',
    code: `git clone https://github.com/ItzArrav/Grim.git
cd Grim
chmod +x scripts/install-linux.sh
./scripts/install-linux.sh
# Log out/in once after joining the input group`,
  },
  {
    id: 'ubuntu',
    label: 'Ubuntu / Fedora (Wayland)',
    filename: 'bash — evdev + ydotool + ksni tray',
    code: `git clone https://github.com/ItzArrav/Grim.git
cd Grim
chmod +x scripts/install-linux.sh
./scripts/install-linux.sh
systemctl --user enable --now ydotool`,
  },
]);

export interface CompareRow {
  readonly dimension: string;
  readonly grim: string;
  readonly wispr: string;
  readonly hex: string;
  readonly pythonCli: string;
}

export const COMPARE_ROWS: readonly CompareRow[] = Object.freeze([
  {
    dimension: 'Idle Footprint',
    grim: '11.8 MB native Rust',
    wispr: 'Electron / desktop suite',
    hex: 'Multi-app desktop runtime',
    pythonCli: 'Cold PyTorch load per run',
  },
  {
    dimension: 'Privacy & Engine',
    grim: 'Local-first (CPU / Vulkan GPU)',
    wispr: 'Cloud-heavy subscription',
    hex: 'Local + suite features',
    pythonCli: 'Local offline CLI',
  },
  {
    dimension: 'Copilot Key Hook',
    grim: 'Native WH_KEYBOARD_LL / evdev',
    wispr: 'Standard hotkey combos',
    hex: 'Standard hotkey combos',
    pythonCli: 'Manual invocation',
  },
  {
    dimension: 'Hindi / Hinglish',
    grim: 'Auto, EN, हिन्दी + Latin prompt',
    wispr: 'Multilingual cloud',
    hex: 'Whisper-based',
    pythonCli: 'Whisper-based',
  },
  {
    dimension: 'Meeting Diarization',
    grim: 'Zero-model Mic vs Loopback',
    wispr: 'Cloud processing',
    hex: 'Screen/audio recording',
    pythonCli: 'Requires extra pyannote model',
  },
  {
    dimension: 'Agent Hooks',
    grim: 'Built-in grim mcp + HTTP API',
    wispr: 'Closed app',
    hex: 'Closed app',
    pythonCli: 'Shell scripts only',
  },
]);
