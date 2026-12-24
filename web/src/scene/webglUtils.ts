import * as THREE from 'three';

export interface RendererOptions {
  readonly alpha?: boolean;
  readonly antialias?: boolean;
  readonly dpr?: number;
}

export function createManagedRenderer(
  canvas: HTMLCanvasElement,
  options: RendererOptions = {},
): THREE.WebGLRenderer | null {
  try {
    const renderer = new THREE.WebGLRenderer({
      canvas,
      alpha: options.alpha ?? false,
      antialias: options.antialias ?? false,
      depth: false,
      stencil: false,
      powerPreference: 'default',
    });
    const maxDpr = Math.min(options.dpr ?? (window.devicePixelRatio || 1), 2);
    renderer.setPixelRatio(Math.max(1, maxDpr));
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.06;
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    return renderer;
  } catch {
    return null;
  }
}

export function disposeObject3D(root: THREE.Object3D): void {
  const geometries = new Set<THREE.BufferGeometry>();
  const materials = new Set<THREE.Material>();

  root.traverse((obj) => {
    if (obj instanceof THREE.InstancedMesh) {
      obj.dispose();
    }
    if (obj instanceof THREE.Mesh || obj instanceof THREE.Line || obj instanceof THREE.Points) {
      geometries.add(obj.geometry);
      const material = obj.material;
      if (Array.isArray(material)) {
        for (const item of material) {
          materials.add(item);
        }
      } else if (material) {
        materials.add(material);
      }
    }
  });

  for (const geo of geometries) {
    geo.dispose();
  }
  for (const mat of materials) {
    mat.dispose();
  }
}

export interface VisibilityLoopHandle {
  readonly stop: () => void;
  readonly triggerOnce: () => void;
}

export function createVisibilityLoop(
  element: Element,
  onFrame: (elapsedSec: number, dtSec: number) => void,
  animate: boolean,
): VisibilityLoopHandle {
  let rafId = 0;
  let running = false;
  let disposed = false;
  let isIntersecting = true;
  let lastTime = performance.now();
  const startTime = lastTime;

  const renderOnce = () => {
    if (disposed) {
      return;
    }
    const now = performance.now();
    const elapsed = (now - startTime) * 0.001;
    const dt = Math.min(0.05, Math.max(0.001, (now - lastTime) * 0.001));
    lastTime = now;
    onFrame(elapsed, dt);
  };

  const tick = () => {
    if (disposed || !running) {
      return;
    }
    renderOnce();
    rafId = window.requestAnimationFrame(tick);
  };

  const sync = () => {
    const shouldRun = animate && !disposed && isIntersecting && !document.hidden;
    if (shouldRun && !running) {
      running = true;
      lastTime = performance.now();
      rafId = window.requestAnimationFrame(tick);
    } else if (!shouldRun && running) {
      running = false;
      window.cancelAnimationFrame(rafId);
    }
  };

  const observer = new IntersectionObserver(
    (entries) => {
      const entry = entries[0];
      if (entry) {
        isIntersecting = entry.isIntersecting;
        sync();
      }
    },
    { threshold: 0.05 },
  );
  observer.observe(element);

  const onVisibilityChange = () => sync();
  document.addEventListener('visibilitychange', onVisibilityChange);

  renderOnce();
  sync();

  return {
    triggerOnce: renderOnce,
    stop: () => {
      disposed = true;
      running = false;
      window.cancelAnimationFrame(rafId);
      observer.disconnect();
      document.removeEventListener('visibilitychange', onVisibilityChange);
    },
  };
}
