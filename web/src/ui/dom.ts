export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) {
    node.className = className;
  }
  if (text !== undefined) {
    node.textContent = text;
  }
  return node;
}

function assertSafeHttpUrl(href: string): string {
  const parsed = new URL(href);
  if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') {
    throw new Error(`Disallowed link protocol: ${parsed.protocol}`);
  }
  return parsed.toString();
}

export function externalLink(label: string, href: string, className?: string): HTMLAnchorElement {
  const link = el('a', className, label);
  link.href = assertSafeHttpUrl(href);
  link.target = '_blank';
  link.rel = 'noopener noreferrer';
  return link;
}

const SVG_NS = 'http://www.w3.org/2000/svg';

/** Exact brand mark geometry from grim/src/icon.rs (5 rounded capsule bars on #16150F). */
export function createGrimMarkSvg(className = 'brand-mark'): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 64 64');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('class', className);

  const bg = document.createElementNS(SVG_NS, 'rect');
  bg.setAttribute('x', '2');
  bg.setAttribute('y', '2');
  bg.setAttribute('width', '60');
  bg.setAttribute('height', '60');
  bg.setAttribute('rx', '16');
  bg.setAttribute('fill', '#16150F');
  svg.appendChild(bg);

  const bars: readonly [number, number, number][] = [
    [11, 25.6, 12.8],
    [20.6, 17.3, 29.4],
    [30.2, 10.2, 43.6],
    [39.8, 17.3, 29.4],
    [49.4, 25.6, 12.8],
  ];

  for (const [x, y, h] of bars) {
    const rect = document.createElementNS(SVG_NS, 'rect');
    rect.setAttribute('x', String(x));
    rect.setAttribute('y', String(y));
    rect.setAttribute('width', '6.4');
    rect.setAttribute('height', String(h));
    rect.setAttribute('rx', '3.2');
    rect.setAttribute('fill', '#FFFFFF');
    svg.appendChild(rect);
  }
  return svg;
}

let toastTimer: number | null = null;

function showToast(message: string): void {
  let toast = document.getElementById('grim-toast');
  if (!toast) {
    toast = el('div', 'toast');
    toast.id = 'grim-toast';
    toast.setAttribute('role', 'status');
    toast.setAttribute('aria-live', 'polite');
    document.body.appendChild(toast);
  }
  toast.textContent = message;
  toast.classList.add('visible');
  if (toastTimer !== null) {
    window.clearTimeout(toastTimer);
  }
  toastTimer = window.setTimeout(() => {
    toast?.classList.remove('visible');
  }, 2200);
}

export async function copyToClipboard(text: string, label = 'Copied to clipboard'): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    showToast(label);
  } catch {
    showToast('Copy unavailable — select text manually');
  }
}
