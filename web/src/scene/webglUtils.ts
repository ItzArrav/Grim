import * as THREE from 'three';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';
import { EffectComposer } from 'three/examples/jsm/postprocessing/EffectComposer.js';
import { OutputPass } from 'three/examples/jsm/postprocessing/OutputPass.js';
import { RenderPass } from 'three/examples/jsm/postprocessing/RenderPass.js';
import { UnrealBloomPass } from 'three/examples/jsm/postprocessing/UnrealBloomPass.js';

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
      antialias: options.antialias ?? true,
      powerPreference: 'high-performance',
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

export interface StudioEnvironmentHandle {
  readonly texture: THREE.Texture;
  readonly dispose: () => void;
}

export function createStudioEnvironment(renderer: THREE.WebGLRenderer): StudioEnvironmentHandle | null {
  try {
    const pmrem = new THREE.PMREMGenerator(renderer);
    const room = new RoomEnvironment();
    const envRT = pmrem.fromScene(room, 0.04);
    room.dispose();
    return {
      texture: envRT.texture,
      dispose: () => {
        envRT.dispose();
        pmrem.dispose();
      },
    };
  } catch {
    return null;
  }
}

export interface BloomComposerHandle {
  readonly composer: EffectComposer;
  readonly bloomPass: UnrealBloomPass;
  readonly render: () => void;
  readonly setSize: (width: number, height: number) => void;
  readonly dispose: () => void;
}

export function createBloomComposer(
  renderer: THREE.WebGLRenderer,
  scene: THREE.Scene,
  camera: THREE.Camera,
  strength = 0.62,
  radius = 0.48,
  threshold = 0.56,
): BloomComposerHandle | null {
  try {
    const size = new THREE.Vector2();
    renderer.getSize(size);
    const width = Math.max(1, Math.round(size.x));
    const height = Math.max(1, Math.round(size.y));

    const composer = new EffectComposer(renderer);
    const renderPass = new RenderPass(scene, camera);
    const bloomPass = new UnrealBloomPass(new THREE.Vector2(width, height), strength, radius, threshold);
    const outputPass = new OutputPass();

    composer.addPass(renderPass);
    composer.addPass(bloomPass);
    composer.addPass(outputPass);

    return {
      composer,
      bloomPass,
      render: () => composer.render(),
      setSize: (w: number, h: number) => {
        const sw = Math.max(1, Math.round(w));
        const sh = Math.max(1, Math.round(h));
        composer.setSize(sw, sh);
        bloomPass.resolution.set(sw, sh);
      },
      dispose: () => {
        bloomPass.dispose();
        composer.dispose();
      },
    };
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
