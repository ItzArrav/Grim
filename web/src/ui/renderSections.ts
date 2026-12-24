import { DESIGN_BUDGETS } from '../data/benchmarks.ts';
import {
  COMPARE_ROWS,
  FAQ_ITEMS,
  FEATURE_CARDS,
  GRIM_LINKS,
  MANIFESTO_TOKENS,
  WHY_GRIM_POINTS,
} from '../data/content.ts';
import { createGrimMarkSvg, el, externalLink } from './dom.ts';

const SVG_NS = 'http://www.w3.org/2000/svg';

function createPlusIcon(): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.8');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('class', 'faq-mark');

  const path = document.createElementNS(SVG_NS, 'path');
  path.setAttribute('d', 'M12 5.5v13M5.5 12h13');
  svg.appendChild(path);
  return svg;
}

export function buildNavbar(): HTMLElement {
  const header = el('header', 'site-header');
  const inner = el('div', 'container nav-inner');

  const brand = el('a', 'brand-link');
  brand.href = '#top';
  brand.append(
    createGrimMarkSvg('brand-mark'),
    el('span', 'brand-wordmark', 'Grim'),
    el('span', 'brand-ver', 'v0.2.0'),
  );

  const nav = el('nav', 'nav-links');
  nav.setAttribute('aria-label', 'Primary navigation');
  const links: readonly [string, string][] = [
    ['Why Grim', '#why-grim'],
    ['Features', '#features'],
    ['Voice Lab', '#voice-lab'],
    ['Benchmarks', '#benchmarks'],
    ['Developers', '#developers'],
    ['Compare', '#compare'],
    ['FAQ', '#faq'],
  ];
  for (const [label, href] of links) {
    const a = el('a', undefined, label);
    a.href = href;
    nav.appendChild(a);
  }

  const actions = el('div', 'nav-actions');
  actions.append(
    externalLink('GitHub', GRIM_LINKS.repo, 'nav-github'),
    externalLink('Download', GRIM_LINKS.windowsExe, 'btn btn-alabaster btn-sm'),
  );

  const menuBtn = el('button', 'mobile-menu-btn', 'Menu');
  menuBtn.type = 'button';
  menuBtn.setAttribute('aria-expanded', 'false');
  menuBtn.setAttribute('aria-controls', 'mobile-nav-drawer');
  menuBtn.setAttribute('aria-label', 'Toggle navigation menu');

  const drawer = el('nav', 'mobile-drawer');
  drawer.id = 'mobile-nav-drawer';
  drawer.setAttribute('aria-label', 'Mobile navigation');

  const closeDrawer = (restoreFocus = false) => {
    if (!drawer.classList.contains('open')) {
      return;
    }
    drawer.classList.remove('open');
    menuBtn.setAttribute('aria-expanded', 'false');
    if (restoreFocus) {
      menuBtn.focus();
    }
  };

  for (const [label, href] of links) {
    const a = el('a', undefined, label);
    a.href = href;
    a.addEventListener('click', () => closeDrawer(false));
    drawer.appendChild(a);
  }
  drawer.append(
    externalLink('GitHub Repository', GRIM_LINKS.repo, 'btn btn-glass btn-sm'),
    externalLink('Download Windows (.exe)', GRIM_LINKS.windowsExe, 'btn btn-alabaster btn-sm'),
  );

  menuBtn.addEventListener('click', () => {
    const open = drawer.classList.toggle('open');
    menuBtn.setAttribute('aria-expanded', String(open));
  });

  header.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      closeDrawer(true);
    }
  });

  const desktopMq = window.matchMedia('(min-width: 900px)');
  desktopMq.addEventListener('change', (event) => {
    if (event.matches) {
      closeDrawer(false);
    }
  });

  const progress = el('div', 'scroll-progress');
  progress.setAttribute('aria-hidden', 'true');

  inner.append(brand, nav, actions, menuBtn);
  header.append(inner, drawer, progress);
  return header;
}

export function buildProofStrip(): HTMLElement {
  const section = el('section', 'proof-section');
  section.setAttribute('aria-label', 'Design budgets and measured highlights');
  const container = el('div', 'container');

  const stack = el('div', 'stack');
  stack.dataset.zoom = 'section';

  const list = el('ul', 'facts-grid stagger-group');
  const items: readonly [string, string, string][] = [
    ['3× faster', 'Than typing directly', '~150 WPM spoken vs ~48 WPM keyboard average'],
    [`${DESIGN_BUDGETS.idleTrayRssMb} MB`, 'Idle tray memory', 'Pure Rust + whisper.cpp, zero Electron bloat'],
    [`${DESIGN_BUDGETS.vulkanSpeedupBeam1}×`, 'Vulkan GPU speedup', 'fast_local beam=1 vs 17,413 ms CPU baseline'],
    [`${DESIGN_BUDGETS.idleCpuLabel} CPU`, 'Silent in the background', 'Event-driven OS hook, zero polling, 100% offline'],
  ];

  items.forEach(([value, label, detail], idx) => {
    const item = el('li', 'stagger-item');
    item.style.setProperty('--stagger-i', String(idx));
    item.append(
      el('strong', 'fact-value tnum', value),
      el('span', 'fact-label', label),
      el('span', 'fact-detail', detail),
    );
    list.appendChild(item);
  });

  stack.appendChild(list);
  container.appendChild(stack);
  section.appendChild(container);
  return section;
}

export function buildManifestoSection(): HTMLElement {
  const section = el('section', 'section manifesto-section');
  section.id = 'manifesto';
  section.dataset.manifesto = '';
  const container = el('div', 'container');

  const p = el('p', 'manifesto-text');
  const total = MANIFESTO_TOKENS.length;
  MANIFESTO_TOKENS.forEach((token, idx) => {
    const cls = token.accent ? 'manifesto-word manifesto-word-accent' : 'manifesto-word';
    const wordEl = el('span', cls, token.text);
    const startPct = 10 + (idx / total) * 38;
    const endPct = startPct + 14;
    wordEl.style.setProperty('--word-start', `${startPct.toFixed(1)}%`);
    wordEl.style.setProperty('--word-end', `${endPct.toFixed(1)}%`);
    p.appendChild(wordEl);
    if (idx < total - 1) {
      p.appendChild(document.createTextNode(' '));
    }
  });

  container.appendChild(p);
  section.appendChild(container);
  return section;
}

export function buildWhyGrimSection(): HTMLElement {
  const section = el('section', 'section');
  section.id = 'why-grim';
  const container = el('div', 'container');

  const header = el('div', 'section-header reveal');
  header.append(
    el('span', 'eyebrow', 'Why Voice Over Typing'),
    el('h2', 'section-title', 'Your keyboard is a 48 WPM bottleneck for sentences.'),
    el(
      'p',
      'section-lead',
      'Keep your keyboard for code identifiers and shortcuts. For prompts, messages, docs, and Hindi/Hinglish prose, holding one key beats typing every time.',
    ),
  );

  const stack = el('div', 'stack');
  stack.dataset.zoom = 'section';

  const grid = el('div', 'why-grid stagger-group');
  WHY_GRIM_POINTS.forEach((point, idx) => {
    const cell = el('article', 'why-cell stagger-item');
    cell.style.setProperty('--stagger-i', String(idx));

    const tags = el('ul', 'feature-tags');
    for (const tag of point.tags) {
      tags.appendChild(el('li', undefined, tag));
    }

    cell.append(
      el('span', 'why-kicker', point.kicker),
      el('h3', undefined, point.title),
      el('p', undefined, point.body),
      tags,
    );
    grid.appendChild(cell);
  });

  stack.appendChild(grid);
  container.append(header, stack);
  section.appendChild(container);
  return section;
}

export function buildFeaturesSection(): HTMLElement {
  const section = el('section', 'section');
  section.id = 'features';
  const container = el('div', 'container');

  const header = el('div', 'section-header reveal');
  header.append(
    el('span', 'eyebrow', 'Architecture & Features'),
    el('h2', 'section-title', 'Built for real OS hooks, local ML, and bilingual flow.'),
    el(
      'p',
      'section-lead',
      'No bloated web wrapper sitting in your taskbar. Every subsystem runs in focused Rust threads connected by bounded channels.',
    ),
  );

  const stack = el('div', 'stack');
  stack.dataset.zoom = 'section';

  const grid = el('div', 'features-grid features-unfan stagger-group');
  FEATURE_CARDS.forEach((card, idx) => {
    const cell = el('article', 'feature-cell stagger-item');
    cell.style.setProperty('--stagger-i', String(idx));

    const tags = el('ul', 'feature-tags');
    for (const tag of card.tags) {
      tags.appendChild(el('li', undefined, tag));
    }

    cell.append(
      el('h3', undefined, card.title),
      el('p', undefined, card.body),
      tags,
    );
    grid.appendChild(cell);
  });

  stack.appendChild(grid);
  container.append(header, stack);
  section.appendChild(container);
  return section;
}

export function buildCompareSection(): HTMLElement {
  const section = el('section', 'section');
  section.id = 'compare';
  const container = el('div', 'container');

  const header = el('div', 'section-header reveal');
  header.append(
    el('span', 'eyebrow', 'Comparison'),
    el('h2', 'section-title', 'How Grim compares honestly.'),
    el(
      'p',
      'section-lead',
      'Cloud tools win on zero-setup mobile sync; Grim wins on ultra-light native footprint, local privacy, Copilot-key ergonomics, and developer hooks.',
    ),
  );

  const stack = el('div', 'stack table-stack');
  stack.dataset.zoom = 'section';

  const scroll = el('div', 'table-scroll');
  const table = el('table', 'data-table');
  table.appendChild(el('caption', 'sr-only', 'Feature comparison of Grim versus Wispr Flow, Hex, and Python whisper CLI'));

  const thead = el('thead');
  const headRow = el('tr');
  for (const title of ['Dimension', 'Grim', 'Wispr Flow', 'Hex', 'Python whisper CLI']) {
    const th = el('th', undefined, title);
    th.scope = 'col';
    headRow.appendChild(th);
  }
  thead.appendChild(headRow);

  const tbody = el('tbody');
  for (const row of COMPARE_ROWS) {
    const tr = el('tr');
    const dim = el('th', undefined, row.dimension);
    dim.scope = 'row';
    tr.append(
      dim,
      el('td', 'compare-cell-grim', row.grim),
      el('td', undefined, row.wispr),
      el('td', undefined, row.hex),
      el('td', undefined, row.pythonCli),
    );
    tbody.appendChild(tr);
  }

  table.append(thead, tbody);
  scroll.appendChild(table);
  stack.appendChild(scroll);
  container.append(header, stack);
  section.appendChild(container);
  return section;
}

export function buildFaqSection(): HTMLElement {
  const section = el('section', 'section');
  section.id = 'faq';
  const container = el('div', 'container');

  const header = el('div', 'section-header reveal');
  header.append(
    el('span', 'eyebrow', 'FAQ'),
    el('h2', 'section-title', 'Short, direct answers.'),
  );

  const stack = el('div', 'stack faq-stack');
  stack.dataset.zoom = 'section';
  stack.appendChild(el('h3', 'faq-title', 'Questions'));

  for (const item of FAQ_ITEMS) {
    const details = el('details');
    const summary = el('summary');
    summary.append(el('span', undefined, item.question), createPlusIcon());
    details.append(summary, el('p', undefined, item.answer));
    stack.appendChild(details);
  }

  container.append(header, stack);
  section.appendChild(container);
  return section;
}

export function buildCtaAndFooter(): DocumentFragment {
  const frag = document.createDocumentFragment();

  const ctaSection = el('section', 'section');
  const ctaWrap = el('div', 'container');
  const ctaStack = el('div', 'stack cta-stack');
  ctaStack.dataset.zoom = 'section';

  const left = el('div');
  left.append(
    el('span', 'eyebrow', 'Open Source · MIT License'),
    el('h2', undefined, 'Hold a key. Talk. Keep your RAM.'),
    el(
      'p',
      undefined,
      'Download Grim from GitHub or run scripts/install-linux.sh on Mint XFCE, Ubuntu, or Fedora. Everything runs locally by default.',
    ),
  );

  const right = el('div', 'hero-cta-row');
  right.append(
    externalLink('Download Windows (.exe)', GRIM_LINKS.windowsExe, 'btn btn-alabaster'),
    externalLink('Read Evaluation Report', GRIM_LINKS.evaluationDoc, 'btn btn-glass'),
  );
  ctaStack.append(left, right);
  ctaWrap.appendChild(ctaStack);
  ctaSection.appendChild(ctaWrap);

  const footer = el('footer', 'site-footer');
  const footerInner = el('div', 'container footer-inner');

  const leftFoot = el('div', 'footer-brand');
  leftFoot.append(
    createGrimMarkSvg('brand-mark'),
    el('span', undefined, 'Grim v0.2.0 · MIT License · Local-first Rust & whisper.cpp'),
  );

  const links = el('div', 'footer-links');
  links.append(
    externalLink('GitHub', GRIM_LINKS.repo),
    externalLink('CI Actions', GRIM_LINKS.ciWorkflow),
    externalLink('Evaluation', GRIM_LINKS.evaluationDoc),
    externalLink('Linux Setup', GRIM_LINKS.linuxDocs),
  );

  footerInner.append(leftFoot, links);
  footer.appendChild(footerInner);

  frag.append(ctaSection, footer);
  return frag;
}
