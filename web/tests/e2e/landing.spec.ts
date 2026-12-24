import { expect, test } from '@playwright/test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';

const ARTIFACTS_DIR = join(process.cwd(), 'artifacts');

test.beforeAll(() => {
  mkdirSync(ARTIFACTS_DIR, { recursive: true });
});

test('loads cleanly with zero console/page/network errors, hero canvas, and redesigned benchmark bars', async ({ page }) => {
  const consoleErrors: string[] = [];
  const pageErrors: string[] = [];
  const failedRequests: string[] = [];

  page.on('console', (msg) => {
    if (msg.type() === 'error') {
      const text = msg.text();
      if (!text.includes('fonts.googleapis.com') && !text.includes('fonts.gstatic.com')) {
        consoleErrors.push(text);
      }
    }
  });
  page.on('pageerror', (err) => pageErrors.push(err.message));
  page.on('response', (res) => {
    if (res.status() >= 400 && res.url().startsWith('http://127.0.0.1:4173')) {
      failedRequests.push(`${res.status()} ${res.url()}`);
    }
  });

  await page.setViewportSize({ width: 1440, height: 900 });
  const response = await page.goto('/', { waitUntil: 'domcontentloaded' });
  expect(response?.status()).toBe(200);
  await page.waitForTimeout(1800);

  await expect(page.locator('h1')).toHaveCount(1);
  await expect(page.locator('h1')).toContainText('We’ve typed for 150 years.');
  await expect(page.locator('h1')).toContainText('It’s time to speak.');
  await expect(page.locator('#hero-typing-race')).toBeVisible();
  await expect(page.locator('#hero-typing-race .raw-removed').first()).toBeVisible();
  expect(await page.locator('#manifesto .manifesto-word').count()).toBeGreaterThan(25);
  await expect(page.locator('#why-grim .why-cell')).toHaveCount(3);
  await expect(page.locator('header')).toBeVisible();
  await expect(page.locator('main')).toBeVisible();
  await expect(page.locator('footer')).toBeVisible();

  const images = page.locator('img');
  const imgCount = await images.count();
  expect(imgCount).toBeGreaterThanOrEqual(1);
  for (let i = 0; i < imgCount; i += 1) {
    const alt = await images.nth(i).getAttribute('alt');
    expect((alt ?? '').trim().length).toBeGreaterThan(5);
  }

  const heroCanvas = page.locator('.chamber-canvas');
  await expect(heroCanvas).toBeVisible();
  const heroBox = await heroCanvas.boundingBox();
  expect((heroBox?.width ?? 0)).toBeGreaterThan(200);
  expect((heroBox?.height ?? 0)).toBeGreaterThan(180);

  await expect(page.locator('.bench-bars .bench-bar-row')).toHaveCount(6);
  await page.screenshot({ path: join(ARTIFACTS_DIR, 'desktop-1440.png') });

  await page.getByRole('button', { name: 'Vulkan Burst', exact: true }).click();
  await page.waitForTimeout(700);
  await expect(page.locator('.cinema-pill')).toContainText('Vulkan');
  await page.screenshot({ path: join(ARTIFACTS_DIR, 'hero-vulkan.png') });

  await page.evaluate(() => {
    document.querySelector('#manifesto')?.scrollIntoView({ behavior: 'instant', block: 'center' });
  });
  await page.waitForTimeout(550);
  const illuminatedOp = await page.locator('#manifesto .manifesto-word').first().evaluate((el) => {
    return Number.parseFloat(getComputedStyle(el).opacity);
  });
  expect(illuminatedOp).toBeGreaterThan(0.7);
  await page.screenshot({ path: join(ARTIFACTS_DIR, 'manifesto-scroll.png') });

  await page.evaluate(() => {
    document.querySelector('.proof-section')?.scrollIntoView({ behavior: 'instant', block: 'start' });
  });
  await page.waitForTimeout(900);
  await page.screenshot({ path: join(ARTIFACTS_DIR, 'proof-features.png') });

  await page.evaluate(() => {
    document.querySelector('#dashboard')?.scrollIntoView({ behavior: 'instant', block: 'start' });
  });
  await page.waitForTimeout(900);
  const dashImg = page.locator('#dashboard img');
  const readyDims = await dashImg.evaluate((el) => {
    const img = el as HTMLImageElement;
    return { w: img.naturalWidth, h: img.naturalHeight };
  });
  expect(readyDims.w).toBeGreaterThan(1700);
  expect(readyDims.h).toBeLessThan(1100);
  await page.screenshot({ path: join(ARTIFACTS_DIR, 'dashboard-showcase.png') });

  const dashScale = await page.locator('#dashboard [data-zoom="spotlight"]').evaluate((el) => {
    const t = getComputedStyle(el).transform;
    if (!t || t === 'none') {
      return 1;
    }
    const m = /^matrix\(([^)]+)\)$/.exec(t);
    if (!m?.[1]) {
      return 1;
    }
    const [a = 1, b = 0] = m[1].split(',').map((v) => Number.parseFloat(v.trim()));
    return Math.hypot(a, b);
  });
  expect(Number.isFinite(dashScale)).toBe(true);
  expect(dashScale).toBeGreaterThanOrEqual(0.91);
  expect(dashScale).toBeLessThanOrEqual(1.02);

  await page.evaluate(() => {
    document.querySelector('#benchmarks')?.scrollIntoView({ behavior: 'instant', block: 'start' });
  });
  await page.waitForTimeout(900);
  const benchScale = await page.locator('#benchmarks [data-zoom="spotlight"]').evaluate((el) => {
    const t = getComputedStyle(el).transform;
    if (!t || t === 'none') {
      return 1;
    }
    const m = /^matrix\(([^)]+)\)$/.exec(t);
    if (!m?.[1]) {
      return 1;
    }
    const [a = 1, b = 0] = m[1].split(',').map((v) => Number.parseFloat(v.trim()));
    return Math.hypot(a, b);
  });
  expect(Number.isFinite(benchScale)).toBe(true);
  expect(benchScale).toBeGreaterThanOrEqual(0.91);
  expect(benchScale).toBeLessThanOrEqual(1.02);
  await page.screenshot({ path: join(ARTIFACTS_DIR, 'benchmarks-redesign.png') });

  await page.evaluate(() => {
    document.querySelector('#faq')?.scrollIntoView({ behavior: 'instant', block: 'start' });
  });
  await page.waitForTimeout(900);
  await page.screenshot({ path: join(ARTIFACTS_DIR, 'voice-dev-faq.png') });

  expect(consoleErrors).toEqual([]);
  expect(pageErrors).toEqual([]);
  expect(failedRequests).toEqual([]);
});

test('supports hero interactive controls and typing-vs-Grim race', async ({ page }) => {
  const pageErrors: string[] = [];
  page.on('pageerror', (err) => pageErrors.push(err.message));

  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/', { waitUntil: 'domcontentloaded' });

  await expect(page.locator('#hero-typing-race')).toContainText('3.4× faster');
  await page.getByRole('button', { name: 'Hindi + EN', exact: true }).click();
  await expect(page.locator('#hero-typing-race')).toContainText('4.1× faster');
  await page.locator('#hero-race-replay').click();
  await expect(page.locator('#hero-typing-race')).toBeVisible();

  await expect(page.getByRole('button', { name: /macOS/i })).toHaveCount(0);
  await page.getByRole('button', { name: 'Linux', exact: true }).click();
  await expect(page.locator('#top .hero-cta-row a.btn-alabaster')).toContainText('Linux');
  await page.getByRole('button', { name: 'Windows', exact: true }).click();
  await expect(page.locator('#top .hero-cta-row a.btn-alabaster')).toContainText('Windows');

  const holdBtn = page.locator('#hero-hold-btn');
  await holdBtn.dispatchEvent('pointerdown', { pointerId: 1 });
  await expect(page.locator('.cinema-pill')).toContainText('Listening');
  await holdBtn.dispatchEvent('pointerup', { pointerId: 1 });
  await expect(page.locator('.cinema-pill')).toContainText('Vulkan');

  await page.getByRole('button', { name: 'Meeting Dual-Stream' }).click();
  await expect(page.locator('.floating-pill')).toContainText('Remote');

  expect(pageErrors).toEqual([]);
});

test('supports below-the-fold voice lab, dashboard, benchmarks, dev hub, and FAQ journeys', async ({ page }) => {
  const pageErrors: string[] = [];
  page.on('pageerror', (err) => pageErrors.push(err.message));

  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/', { waitUntil: 'domcontentloaded' });

  await page.evaluate(() => {
    document.querySelector('#voice-lab')?.scrollIntoView({ behavior: 'instant', block: 'start' });
  });

  await page.getByRole('button', { name: 'Meeting Voice Trigger' }).click();
  await expect(page.locator('#voice-lab-action')).toContainText('Start dual-stream meeting');

  await page.getByRole('button', { name: 'Spoken List' }).click();
  await expect(page.locator('#voice-lab-output')).toContainText('1. benchmark cpu');
  await expect(page.locator('#voice-lab-output')).toContainText('3. run tests');

  await page.locator('#voice-lab-input').fill('Um, ship the release send after 30 seconds');
  await expect(page.locator('#voice-lab-output')).toContainText('ship the release');
  await expect(page.locator('#voice-lab-action')).toContainText('30s');

  const dashImg = page.locator('#dashboard img');
  await expect(dashImg).toHaveAttribute('src', /dashboard-ready\.jpg/);
  await page.getByRole('button', { name: 'Listening live' }).click();
  await expect(dashImg).toHaveAttribute('src', /dashboard-listening\.jpg/);
  await page.waitForTimeout(200);
  const listenDims = await dashImg.evaluate((el) => {
    const img = el as HTMLImageElement;
    return { w: img.naturalWidth, h: img.naturalHeight };
  });
  expect(listenDims.w).toBeGreaterThan(1700);
  expect(listenDims.h).toBeLessThan(1100);

  await page.locator('#bench-race-btn').click();
  await expect(page.locator('#bench-race-btn')).toContainText(/Racing|Race again/);

  await page.getByRole('button', { name: 'Peak RSS (MB)' }).click();
  await page.locator('tr[data-bench-id="turbo-cpu-b5"]').click();
  await expect(page.locator('#bench-selected-readout')).toContainText('large-v3-turbo (CPU, beam=5)');
  await expect(page.locator('#bench-selected-readout')).toContainText('1,037.8 MB');

  await page.locator('.bench-bar-row[data-bench-id="base-q5_1-gpu-b5"]').click();
  await expect(page.locator('#bench-selected-readout')).toContainText('base-q5_1 (GPU, beam=5)');
  await expect(page.locator('tr[data-bench-id="base-q5_1-gpu-b5"]')).toHaveClass(/selected/);

  const archTab = page.getByRole('tab', { name: /Pipeline Architecture/i });
  await archTab.focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('#panel-mcp')).toBeVisible();
  await expect(page.locator('#panel-mcp')).toContainText('search_transcripts');

  await page.getByRole('tab', { name: /HTTP API/i }).click();
  await expect(page.locator('#panel-api')).toBeVisible();
  await expect(page.locator('#panel-api')).toContainText('/toggle');

  await page.getByRole('tab', { name: /Install & Build/i }).click();
  await expect(page.locator('#panel-install')).toBeVisible();
  await page.getByRole('button', { name: /Ubuntu \/ Fedora/i }).click();
  await expect(page.locator('#panel-install')).toContainText('ydotool');

  const firstFaq = page.locator('#faq details').first();
  await expect(firstFaq).not.toHaveAttribute('open', '');
  await firstFaq.locator('summary').click();
  await expect(firstFaq).toHaveAttribute('open', '');

  expect(pageErrors).toEqual([]);
});

test('remains overflow-free across 1440px, 768px, and 375px viewports with keyboard access', async ({ page }) => {
  const pageErrors: string[] = [];
  page.on('pageerror', (err) => pageErrors.push(err.message));

  for (const [width, height, shot] of [
    [1440, 900, null],
    [768, 1024, 'tablet-768.png'],
    [375, 812, 'mobile-375.png'],
  ] as const) {
    await page.setViewportSize({ width, height });
    await page.goto('/', { waitUntil: 'domcontentloaded' });
    await page.waitForTimeout(450);

    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - window.innerWidth,
    );
    expect(overflow, `Horizontal overflow at ${width}px`).toBeLessThanOrEqual(1);

    if (shot) {
      await page.screenshot({ path: join(ARTIFACTS_DIR, shot) });
    }
  }

  await page.setViewportSize({ width: 375, height: 812 });
  await page.goto('/', { waitUntil: 'domcontentloaded' });
  await page.keyboard.press('Tab');
  await expect(page.locator('.skip-link')).toBeFocused();

  const menuBtn = page.getByRole('button', { name: /Toggle navigation menu/i });
  await menuBtn.click();
  await expect(page.locator('#mobile-nav-drawer')).toHaveClass(/open/);
  await page.keyboard.press('Escape');
  await expect(page.locator('#mobile-nav-drawer')).not.toHaveClass(/open/);
  await expect(menuBtn).toBeFocused();

  expect(pageErrors).toEqual([]);
});

test('scrolls smoothly with mouse wheel and updates scroll-driven vars cleanly', async ({ page }) => {
  const pageErrors: string[] = [];
  page.on('pageerror', (err) => pageErrors.push(err.message));

  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto('/', { waitUntil: 'domcontentloaded' });
  await page.waitForTimeout(400);

  const samples: number[] = [];
  for (let i = 0; i < 6; i += 1) {
    await page.mouse.wheel(0, 220);
    await page.waitForTimeout(160);
    samples.push(await page.evaluate(() => window.scrollY));
  }
  await page.waitForTimeout(450);
  samples.push(await page.evaluate(() => window.scrollY));

  expect(samples[samples.length - 1] ?? 0).toBeGreaterThan(200);
  for (let i = 1; i < samples.length; i += 1) {
    expect((samples[i] ?? 0) + 1).toBeGreaterThanOrEqual(samples[i - 1] ?? 0);
  }

  const metrics = await page.evaluate(() => {
    const readScaleX = (el: Element | null): number => {
      if (!el) {
        return Number.NaN;
      }
      const t = getComputedStyle(el).transform;
      if (!t || t === 'none') {
        return 1;
      }
      const m = /^matrix\(([^)]+)\)$/.exec(t);
      if (!m?.[1]) {
        return 1;
      }
      const [a = 1, b = 0] = m[1].split(',').map((v) => Number.parseFloat(v.trim()));
      return Math.hypot(a, b);
    };
    const bar = document.querySelector('.scroll-progress');
    const prog = readScaleX(bar);
    const zoomVals = Array.from(document.querySelectorAll('[data-zoom]')).map((node) => {
      const style = getComputedStyle(node);
      return {
        scale: readScaleX(node),
        opacity: Number.parseFloat(style.opacity),
      };
    });
    const wordOp = (() => {
      const first = document.querySelector('#manifesto .manifesto-word');
      return first ? Number.parseFloat(getComputedStyle(first).opacity) : Number.NaN;
    })();
    return { prog, zoomVals, wordOp };
  });

  expect(Number.isFinite(metrics.prog)).toBe(true);
  expect(metrics.prog).toBeGreaterThan(0);
  expect(Number.isFinite(metrics.wordOp)).toBe(true);
  expect(metrics.wordOp).toBeGreaterThanOrEqual(0.22);
  expect(metrics.wordOp).toBeLessThanOrEqual(1);
  for (const z of metrics.zoomVals) {
    expect(Number.isFinite(z.scale)).toBe(true);
    expect(Number.isFinite(z.opacity)).toBe(true);
    expect(z.scale).toBeGreaterThanOrEqual(0.9);
    expect(z.scale).toBeLessThanOrEqual(1.1);
    expect(z.opacity).toBeGreaterThanOrEqual(0.15);
    expect(z.opacity).toBeLessThanOrEqual(1);
  }

  expect(pageErrors).toEqual([]);
});

test('degrades gracefully without throwing errors when WebGL is unavailable', async ({ page }) => {
  const pageErrors: string[] = [];
  page.on('pageerror', (err) => pageErrors.push(err.message));

  await page.addInitScript(() => {
    const origGetContext = HTMLCanvasElement.prototype.getContext;
    const patchedGetContext = function (
      this: HTMLCanvasElement,
      type: string,
      ...args: unknown[]
    ): RenderingContext | null {
      if (type === 'webgl' || type === 'webgl2' || type === 'experimental-webgl') {
        return null;
      }
      return origGetContext.apply(this, [type, ...args] as Parameters<typeof origGetContext>);
    };
    Object.defineProperty(HTMLCanvasElement.prototype, 'getContext', {
      value: patchedGetContext,
      configurable: true,
    });
  });

  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto('/', { waitUntil: 'domcontentloaded' });
  await page.waitForTimeout(300);

  await expect(page.locator('.chamber-fallback')).toHaveCount(1);
  await expect(page.locator('.chamber-fallback').first()).toBeVisible();
  await expect(pageErrors).toEqual([]);
});
