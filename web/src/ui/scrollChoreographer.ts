import Lenis from 'lenis';
import {
  computeDocumentProgress,
  computeManifestoProgress,
  computeWordRevealOpacity,
  computeZoomTransform,
  type ZoomPreset,
} from '../core/scrollMotion.ts';

const VALID_PRESETS = new Set<ZoomPreset>(['section', 'spotlight', 'heroCopy', 'heroStage']);

function parsePreset(raw: string | undefined): ZoomPreset | null {
  if (!raw) {
    return null;
  }
  return VALID_PRESETS.has(raw as ZoomPreset) ? (raw as ZoomPreset) : null;
}

function getUntransformedDocumentTop(element: HTMLElement): number {
  let top = 0;
  let cur: HTMLElement | null = element;
  while (cur) {
    top += cur.offsetTop + (cur !== element ? cur.clientTop : 0);
    const parent: Element | null = cur.offsetParent;
    cur = parent instanceof HTMLElement ? parent : null;
  }
  return top;
}

interface ZoomRecord {
  readonly node: HTMLElement;
  readonly preset: ZoomPreset;
  docTop: number;
  docHeight: number;
  lastScale: number;
  lastY: number;
  lastOpacity: number;
}

interface WordRecord {
  readonly el: HTMLElement;
  lastOp: number;
}

interface ManifestoState {
  readonly section: HTMLElement;
  docTop: number;
  docHeight: number;
  readonly words: WordRecord[];
}

export interface ScrollChoreographyHandle {
  readonly dispose: () => void;
}

/**
 * Coordinates Lenis smooth scrolling and one-shot reveal staggers.
 * Uses GPU compositor CSS Scroll-Driven Animations when supported, falling
 * back to cached offsetParent JS transforms on older browsers.
 */
export function initScrollChoreography(): ScrollChoreographyHandle {
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const zoomNodes = Array.from(document.querySelectorAll<HTMLElement>('[data-zoom]'));
  const revealNodes = Array.from(document.querySelectorAll<HTMLElement>('.reveal, .stagger-group'));
  const progressBar = document.querySelector<HTMLElement>('.scroll-progress');
  const manifestoSection = document.querySelector<HTMLElement>('[data-manifesto]');
  const manifestoWords = manifestoSection
    ? Array.from(manifestoSection.querySelectorAll<HTMLElement>('.manifesto-word'))
    : [];

  if (reducedMotion) {
    for (const node of zoomNodes) {
      node.style.setProperty('--z-scale', '1');
      node.style.setProperty('--z-y', '0px');
      node.style.setProperty('--z-opacity', '1');
    }
    for (const word of manifestoWords) {
      word.style.setProperty('--word-opacity', '1');
    }
    for (const node of revealNodes) {
      node.classList.add('in-view');
    }
    return { dispose: () => undefined };
  }

  const lenis = new Lenis({
    lerp: 0.12,
    smoothWheel: true,
    wheelMultiplier: 1.05,
    touchMultiplier: 1.15,
    autoResize: true,
  });

  const revealObserver =
    typeof IntersectionObserver !== 'undefined'
      ? new IntersectionObserver(
          (entries) => {
            for (const entry of entries) {
              if (entry.isIntersecting) {
                entry.target.classList.add('in-view');
                revealObserver?.unobserve(entry.target);
              }
            }
          },
          { threshold: 0.06, rootMargin: '0px 0px -20px 0px' },
        )
      : null;

  if (revealObserver) {
    for (const node of revealNodes) {
      revealObserver.observe(node);
    }
  } else {
    for (const node of revealNodes) {
      node.classList.add('in-view');
    }
  }

  const onAnchorClick = (event: MouseEvent) => {
    const target = event.target;
    if (!(target instanceof Element)) {
      return;
    }
    const link = target.closest<HTMLAnchorElement>('a[href^="#"]');
    if (!link || link.classList.contains('skip-link')) {
      return;
    }
    const href = link.getAttribute('href');
    if (!href || href.length < 2) {
      return;
    }
    const dest = document.getElementById(href.slice(1));
    if (!dest) {
      return;
    }
    event.preventDefault();
    lenis.scrollTo(dest, { offset: -72, duration: 1.05 });
    history.pushState(null, '', href);
  };
  document.addEventListener('click', onAnchorClick);

  const hasNativeScrollTimelines =
    typeof CSS !== 'undefined' &&
    typeof CSS.supports === 'function' &&
    CSS.supports('animation-timeline: view()') &&
    CSS.supports('animation-timeline: scroll()');

  let rafId = 0;
  let disposed = false;

  if (hasNativeScrollTimelines) {
    const tick = (time: number) => {
      if (disposed) {
        return;
      }
      lenis.raf(time);
      rafId = window.requestAnimationFrame(tick);
    };
    rafId = window.requestAnimationFrame(tick);

    return {
      dispose: () => {
        disposed = true;
        window.cancelAnimationFrame(rafId);
        document.removeEventListener('click', onAnchorClick);
        revealObserver?.disconnect();
        lenis.destroy();
      },
    };
  }

  // Fallback for browsers without CSS Scroll-Driven Animations
  const zoomRecords: ZoomRecord[] = [];
  for (const node of zoomNodes) {
    const preset = parsePreset(node.dataset.zoom);
    if (!preset) {
      continue;
    }
    zoomRecords.push({
      node,
      preset,
      docTop: 0,
      docHeight: 0,
      lastScale: -1,
      lastY: Number.NaN,
      lastOpacity: -1,
    });
  }

  const manifestoState: ManifestoState | null =
    manifestoSection && manifestoWords.length > 0
      ? {
          section: manifestoSection,
          docTop: 0,
          docHeight: 0,
          words: manifestoWords.map((el) => ({ el, lastOp: -1 })),
        }
      : null;

  let viewportHeight = window.innerHeight;
  let docScrollHeight = document.documentElement.scrollHeight;
  let lastDocProgress = -1;
  let dirty = true;
  let lastY = Number.NaN;
  let measureRafId = 0;

  const measureLayout = () => {
    if (disposed) {
      return;
    }
    viewportHeight = window.innerHeight;
    docScrollHeight = document.documentElement.scrollHeight;
    for (const record of zoomRecords) {
      record.docTop = getUntransformedDocumentTop(record.node);
      record.docHeight = record.node.offsetHeight;
    }
    if (manifestoState) {
      manifestoState.docTop = getUntransformedDocumentTop(manifestoState.section);
      manifestoState.docHeight = manifestoState.section.offsetHeight;
    }
    dirty = true;
  };

  const scheduleMeasure = () => {
    if (disposed || measureRafId !== 0) {
      return;
    }
    measureRafId = window.requestAnimationFrame(() => {
      measureRafId = 0;
      measureLayout();
    });
  };

  const paintTransforms = (scrollY: number) => {
    const docProgress = computeDocumentProgress(scrollY, docScrollHeight, viewportHeight);
    if (Math.abs(docProgress - lastDocProgress) > 0.0004) {
      lastDocProgress = docProgress;
      progressBar?.style.setProperty('--scroll-progress', docProgress.toFixed(4));
    }

    for (const record of zoomRecords) {
      const transform = computeZoomTransform(
        record.docTop - scrollY,
        record.docHeight,
        viewportHeight,
        record.preset,
        false,
      );
      if (Math.abs(transform.scale - record.lastScale) > 0.0004) {
        record.lastScale = transform.scale;
        record.node.style.setProperty('--z-scale', transform.scale.toFixed(4));
      }
      if (!Number.isFinite(record.lastY) || Math.abs(transform.translateY - record.lastY) > 0.04) {
        record.lastY = transform.translateY;
        record.node.style.setProperty('--z-y', `${transform.translateY.toFixed(2)}px`);
      }
      if (Math.abs(transform.opacity - record.lastOpacity) > 0.002) {
        record.lastOpacity = transform.opacity;
        record.node.style.setProperty('--z-opacity', transform.opacity.toFixed(3));
      }
    }

    if (manifestoState) {
      const progress = computeManifestoProgress(
        manifestoState.docTop - scrollY,
        manifestoState.docHeight,
        viewportHeight,
      );
      const total = manifestoState.words.length;
      for (let i = 0; i < total; i += 1) {
        const word = manifestoState.words[i];
        if (!word) {
          continue;
        }
        const op = computeWordRevealOpacity(progress, i, total, false);
        if (Math.abs(op - word.lastOp) > 0.002) {
          word.lastOp = op;
          word.el.style.setProperty('--word-opacity', op.toFixed(3));
        }
      }
    }
  };

  const bodyResizeObserver =
    typeof ResizeObserver !== 'undefined'
      ? new ResizeObserver(() => scheduleMeasure())
      : null;
  bodyResizeObserver?.observe(document.body);

  const unsubscribeLenis = lenis.on('scroll', () => {
    dirty = true;
  });

  const onNativeScroll = () => {
    dirty = true;
  };

  window.addEventListener('scroll', onNativeScroll, { passive: true });
  window.addEventListener('resize', scheduleMeasure, { passive: true });

  if (document.fonts?.ready) {
    void document.fonts.ready.then(() => scheduleMeasure());
  }

  const tick = (time: number) => {
    if (disposed) {
      return;
    }
    lenis.raf(time);
    const currentY = lenis.isScrolling === 'smooth' ? lenis.animatedScroll : window.scrollY;
    if (dirty || !Number.isFinite(lastY) || Math.abs(currentY - lastY) > 0.01) {
      lastY = currentY;
      dirty = false;
      paintTransforms(currentY);
    }
    rafId = window.requestAnimationFrame(tick);
  };

  measureLayout();
  paintTransforms(window.scrollY);
  rafId = window.requestAnimationFrame(tick);

  return {
    dispose: () => {
      disposed = true;
      window.cancelAnimationFrame(rafId);
      if (measureRafId !== 0) {
        window.cancelAnimationFrame(measureRafId);
        measureRafId = 0;
      }
      unsubscribeLenis();
      window.removeEventListener('scroll', onNativeScroll);
      window.removeEventListener('resize', scheduleMeasure);
      document.removeEventListener('click', onAnchorClick);
      bodyResizeObserver?.disconnect();
      revealObserver?.disconnect();
      lenis.destroy();
    },
  };
}
