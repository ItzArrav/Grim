import {
  CLI_SNIPPET,
  HTTP_ENDPOINTS,
  INSTALL_TARGETS,
  MCP_CONFIG_JSON,
  MCP_TOOLS,
  PIPELINE_ASCII,
} from '../data/content.ts';
import { DESIGN_BUDGETS } from '../data/benchmarks.ts';
import { copyToClipboard, createGrimMarkSvg, el } from './dom.ts';

function buildCodeBlock(title: string, code: string): HTMLElement {
  const wrap = el('div', 'code-block-wrap');
  const head = el('div', 'code-header');
  head.append(el('span', undefined, title));
  const copyBtn = el('button', 'copy-btn', 'Copy');
  copyBtn.type = 'button';
  copyBtn.setAttribute('aria-label', `Copy ${title}`);
  copyBtn.addEventListener('click', () => void copyToClipboard(code, `Copied ${title}`));
  head.appendChild(copyBtn);

  const pre = el('pre', 'code-pre');
  pre.appendChild(el('code', undefined, code));
  wrap.append(head, pre);
  return wrap;
}

export function buildDashboardShowcase(): HTMLElement {
  const section = el('section', 'section');
  section.id = 'dashboard';
  const container = el('div', 'container');

  const headerRow = el('div', 'section-header-row');
  const header = el('div', 'section-header reveal');
  header.append(
    el('span', 'eyebrow', 'Native Desktop Dashboard'),
    el('h2', 'section-title', 'Created on demand. Dropped on close.'),
    el(
      'p',
      'section-lead',
      'Pure egui/eframe with bundled Inter and Noto Sans Devanagari fonts. Zero embedded browser, zero background GPU tax.',
    ),
  );

  const switcher = el('div', 'cinema-platform');
  switcher.setAttribute('role', 'group');
  switcher.setAttribute('aria-label', 'Switch dashboard screenshot state');
  const readyBtn = el('button', 'cinema-seg-btn active', 'Ready state');
  readyBtn.type = 'button';
  const listenBtn = el('button', 'cinema-seg-btn', 'Listening live');
  listenBtn.type = 'button';
  switcher.append(readyBtn, listenBtn);
  headerRow.append(header, switcher);

  const grid = el('div', 'showcase-grid');
  const frame = el('figure', 'dashboard-frame');
  frame.dataset.zoom = 'spotlight';
  frame.style.margin = '0';

  const chrome = el('div', 'dashboard-chrome');
  const chromeLeft = el('span', 'dashboard-chrome-left');
  const barLabel = el('span', undefined, 'Grim v0.2.0 — Dictation (Ready)');
  chromeLeft.append(createGrimMarkSvg('chrome-mark'), barLabel);
  chrome.append(chromeLeft, el('span', 'dashboard-chrome-right', 'eframe · OpenGL'));

  const img = document.createElement('img');
  img.className = 'dashboard-img';
  img.src = './screenshots/dashboard-ready.jpg';
  img.alt = 'Grim native egui desktop dashboard in Ready state showing the Copilot key hint, language chips, stats, and recent dictations.';
  img.width = 1915;
  img.height = 1089;
  img.decoding = 'async';
  img.loading = 'eager';

  frame.append(chrome, img);

  let swapTimer: number | null = null;
  const swap = (listening: boolean, animate = true) => {
    readyBtn.classList.toggle('active', !listening);
    readyBtn.setAttribute('aria-pressed', String(!listening));
    listenBtn.classList.toggle('active', listening);
    listenBtn.setAttribute('aria-pressed', String(listening));

    const applyImage = () => {
      if (listening) {
        img.src = './screenshots/dashboard-listening.jpg';
        img.width = 1794;
        img.height = 951;
        img.alt = 'Grim native egui desktop dashboard actively listening with live waveform animation, timer, and Stop dictation button.';
        barLabel.textContent = 'Grim v0.2.0 — Dictation (Listening Live)';
      } else {
        img.src = './screenshots/dashboard-ready.jpg';
        img.width = 1915;
        img.height = 1089;
        img.alt = 'Grim native egui desktop dashboard in Ready state showing the Copilot key hint, language chips, stats, and recent dictations.';
        barLabel.textContent = 'Grim v0.2.0 — Dictation (Ready)';
      }
      img.classList.remove('is-swapping');
    };

    if (swapTimer !== null) {
      window.clearTimeout(swapTimer);
      swapTimer = null;
    }

    if (!animate) {
      applyImage();
      return;
    }

    img.classList.add('is-swapping');
    swapTimer = window.setTimeout(() => {
      swapTimer = null;
      applyImage();
    }, 90);
  };
  readyBtn.addEventListener('click', () => swap(false));
  listenBtn.addEventListener('click', () => swap(true));
  swap(false, false);

  const specStack = el('div', 'stack spec-stack');
  specStack.dataset.zoom = 'section';
  const specs = el('ul', 'spec-list');
  const rows: readonly [string, string][] = [
    [`${DESIGN_BUDGETS.idleTrayRssMb} MB idle tray`, 'Dashboard window does not exist until you open it from the tray or press Ctrl+Alt+V.'],
    [`${DESIGN_BUDGETS.dashboardOpenRssMb} MB working set open`, 'Full Dictation, History, Models (one-click download), and Settings views inside native OpenGL.'],
    [`${DESIGN_BUDGETS.postCloseRssMb} MB after close`, 'Context and fonts are dropped cleanly; Windows retains mapped GL driver pages until restart.'],
    ['Single portable grim.exe', 'Vendored vendor/whisper-rs-sys fixes MinGW static libstdc++ linking so zero DLLs ship alongside it.'],
  ];
  for (const [title, desc] of rows) {
    const li = el('li');
    li.append(el('strong', 'tnum', title), el('span', undefined, desc));
    specs.appendChild(li);
  }
  specStack.appendChild(specs);

  grid.append(frame, specStack);
  container.append(headerRow, grid);
  section.appendChild(container);
  return section;
}

export function buildDevHubSection(): HTMLElement {
  const section = el('section', 'section');
  section.id = 'developers';
  const container = el('div', 'container');

  const header = el('div', 'section-header reveal');
  header.append(
    el('span', 'eyebrow', 'Systems Architecture & Tooling'),
    el('h2', 'section-title', 'Scriptable, inspectable, MCP-ready.'),
    el(
      'p',
      'section-lead',
      'Connect coding agents over stdio JSON-RPC (grim mcp), automate the tray daemon on 127.0.0.1:7865, or build from source on Windows and Linux.',
    ),
  );

  const consoleBox = el('div', 'stack dev-stack');
  consoleBox.dataset.zoom = 'spotlight';
  const tabsBar = el('div', 'dev-tabs');
  tabsBar.setAttribute('role', 'tablist');
  tabsBar.setAttribute('aria-label', 'Developer documentation tabs');

  // Panel 1: Architecture
  const panelArch = el('div', 'dev-panel');
  panelArch.id = 'panel-arch';
  panelArch.setAttribute('role', 'tabpanel');
  panelArch.setAttribute('aria-labelledby', 'tab-arch');
  const archBlock = buildCodeBlock('Multi-thread Rust pipeline (crossbeam_channel)', PIPELINE_ASCII);
  const archPre = archBlock.querySelector('pre');
  if (archPre) {
    archPre.setAttribute('aria-hidden', 'true');
  }
  panelArch.append(
    el(
      'p',
      'sr-only',
      'Architecture flow: hotkey-hook and tray threads send events to the main orchestrator thread, which records 16 kHz mono audio and sends chunks via crossbeam_channel to the below-normal priority asr-worker thread (WhisperContext CPU or Vulkan GPU). Results flow through postprocess, parse_command, and apply_context to inject::deliver or meeting notes.',
    ),
    archBlock,
    el(
      'p',
      'dev-note',
      'Why vendor/whisper-rs-sys exists: upstream passes MSVC-only /utf-8 flags on Windows and unprefixed ggml.a names. The vendored patch fixes static GNU/MinGW linking cleanly while remaining a no-op on MSVC and Linux.',
    ),
  );

  // Panel 2: MCP
  const panelMcp = el('div', 'dev-panel');
  panelMcp.id = 'panel-mcp';
  panelMcp.setAttribute('role', 'tabpanel');
  panelMcp.setAttribute('aria-labelledby', 'tab-mcp');
  const mcpCols = el('div', 'dev-two-col');
  const mcpList = el('ul', 'dev-list');
  for (const tool of MCP_TOOLS) {
    const li = el('li');
    li.append(el('code', undefined, tool.name), el('p', undefined, tool.desc));
    mcpList.appendChild(li);
  }
  mcpCols.append(buildCodeBlock('MCP client config (stdio JSON-RPC)', MCP_CONFIG_JSON), mcpList);
  panelMcp.appendChild(mcpCols);

  // Panel 3: HTTP API & CLI
  const panelApi = el('div', 'dev-panel');
  panelApi.id = 'panel-api';
  panelApi.setAttribute('role', 'tabpanel');
  panelApi.setAttribute('aria-labelledby', 'tab-api');
  const apiCols = el('div', 'dev-two-col');
  const apiList = el('ul', 'dev-list');
  for (const ep of HTTP_ENDPOINTS) {
    const li = el('li');
    li.append(el('code', undefined, `${ep.method} ${ep.path}`), el('p', undefined, ep.desc));
    apiList.appendChild(li);
  }
  apiCols.append(apiList, buildCodeBlock('CLI control & media transcription', CLI_SNIPPET));
  panelApi.appendChild(apiCols);

  // Panel 4: Install
  const panelInstall = el('div', 'dev-panel');
  panelInstall.id = 'panel-install';
  panelInstall.setAttribute('role', 'tabpanel');
  panelInstall.setAttribute('aria-labelledby', 'tab-install');
  const osTabs = el('div', 'install-os-tabs');
  osTabs.setAttribute('role', 'group');
  osTabs.setAttribute('aria-label', 'Select install target');
  const installSlot = el('div');
  const osBtns: HTMLButtonElement[] = [];

  const renderInstall = (id: string) => {
    const target = INSTALL_TARGETS.find((t) => t.id === id) ?? INSTALL_TARGETS[0];
    if (!target) {
      return;
    }
    installSlot.replaceChildren(buildCodeBlock(target.filename, target.code));
    for (const btn of osBtns) {
      const active = btn.dataset.os === target.id;
      btn.classList.toggle('active', active);
      btn.setAttribute('aria-pressed', String(active));
    }
  };
  for (const target of INSTALL_TARGETS) {
    const btn = el('button', 'mode-pill', target.label);
    btn.type = 'button';
    btn.dataset.os = target.id;
    btn.addEventListener('click', () => renderInstall(target.id));
    osBtns.push(btn);
    osTabs.appendChild(btn);
  }
  renderInstall('windows');
  panelInstall.append(osTabs, installSlot);

  const panels: readonly [string, string, HTMLElement][] = [
    ['arch', 'Pipeline Architecture', panelArch],
    ['mcp', 'MCP Server (grim mcp)', panelMcp],
    ['api', 'HTTP API & CLI', panelApi],
    ['install', 'Install & Build', panelInstall],
  ];

  const tabBtns: HTMLButtonElement[] = [];
  const selectTab = (activeId: string, focusActive = false) => {
    for (const [id, , panel] of panels) {
      panel.hidden = id !== activeId;
    }
    for (const btn of tabBtns) {
      const isMatch = btn.dataset.tab === activeId;
      btn.classList.toggle('active', isMatch);
      btn.setAttribute('aria-selected', String(isMatch));
      btn.tabIndex = isMatch ? 0 : -1;
      if (isMatch && focusActive) {
        btn.focus();
      }
    }
  };

  for (const [id, label, panel] of panels) {
    const btn = el('button', 'dev-tab', label);
    btn.type = 'button';
    btn.id = `tab-${id}`;
    btn.setAttribute('role', 'tab');
    btn.dataset.tab = id;
    btn.setAttribute('aria-controls', panel.id);
    btn.addEventListener('click', () => selectTab(id));
    btn.addEventListener('keydown', (event) => {
      const idx = tabBtns.indexOf(btn);
      if (idx === -1) {
        return;
      }
      let nextIdx: number | null = null;
      if (event.key === 'ArrowRight') {
        nextIdx = (idx + 1) % tabBtns.length;
      } else if (event.key === 'ArrowLeft') {
        nextIdx = (idx - 1 + tabBtns.length) % tabBtns.length;
      } else if (event.key === 'Home') {
        nextIdx = 0;
      } else if (event.key === 'End') {
        nextIdx = tabBtns.length - 1;
      }
      if (nextIdx !== null) {
        event.preventDefault();
        const targetId = tabBtns[nextIdx]?.dataset.tab;
        if (targetId) {
          selectTab(targetId, true);
        }
      }
    });
    tabBtns.push(btn);
    tabsBar.appendChild(btn);
    consoleBox.appendChild(panel);
  }
  consoleBox.prepend(tabsBar);
  selectTab('arch');

  container.append(header, consoleBox);
  section.appendChild(container);
  return section;
}
