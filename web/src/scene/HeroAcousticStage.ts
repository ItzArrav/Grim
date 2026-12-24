import * as THREE from 'three';
import {
  clamp,
  computeBarAmplitude,
  interpolateAura,
  selectQualityTier,
  stepSpring,
  type SceneMode,
  type SpringState,
} from '../core/sceneMath.ts';
import {
  ARC_PORTAL_FRAGMENT,
  ARC_PORTAL_VERTEX,
  EQ_BAR_FRAGMENT,
  EQ_BAR_VERTEX,
} from './acousticShaders.ts';
import {
  createManagedRenderer,
  createVisibilityLoop,
  disposeObject3D,
  type VisibilityLoopHandle,
} from './webglUtils.ts';

const BAR_COUNT = 144;
const ARC_START_ANGLE = Math.PI * 0.96;
const ARC_END_ANGLE = Math.PI * 0.04;

const MODE_PRIMARY: Readonly<Record<SceneMode, readonly [number, number, number]>> = Object.freeze({
  idle: [0.15, 0.39, 0.92],
  listening: [0.55, 0.42, 0.96],
  transcribing: [0.20, 0.83, 0.60],
  meeting: [0.58, 0.77, 0.99],
  delivered: [0.20, 0.83, 0.60],
});

const MODE_SECONDARY: Readonly<Record<SceneMode, readonly [number, number, number]>> = Object.freeze({
  idle: [0.38, 0.65, 0.98],
  listening: [0.76, 0.56, 0.97],
  transcribing: [0.38, 0.88, 0.74],
  meeting: [0.93, 0.45, 0.49],
  delivered: [0.46, 0.92, 0.72],
});

function modeToUniform(mode: SceneMode): number {
  switch (mode) {
    case 'listening':
      return 1;
    case 'transcribing':
      return 2;
    case 'meeting':
      return 3;
    case 'delivered':
      return 4;
    case 'idle':
      return 0;
  }
}

export class HeroAcousticStage {
  private readonly container: HTMLElement;
  private readonly fallbackEl: HTMLElement | null;
  private readonly renderer: THREE.WebGLRenderer | null;
  private readonly scene = new THREE.Scene();
  private readonly camera: THREE.OrthographicCamera;
  private readonly arcMesh: THREE.Mesh | null = null;
  private readonly arcMaterial: THREE.ShaderMaterial | null = null;
  private readonly eqMesh: THREE.InstancedMesh | null = null;
  private readonly eqAngles = new Float32Array(BAR_COUNT);
  private readonly uArcCenter = new THREE.Vector2(0, -0.58);
  private readonly uPointer = new THREE.Vector2(0, 0);
  private readonly uPrimary = new THREE.Vector3(...MODE_PRIMARY.idle);
  private readonly uSecondary = new THREE.Vector3(...MODE_SECONDARY.idle);
  private readonly dummy = new THREE.Object3D();
  private readonly tmpColor = new THREE.Color();
  private readonly colorPrimary = new THREE.Color(0x60a5fa);
  private readonly colorSecondary = new THREE.Color(0xed737d);
  private readonly colorWhite = new THREE.Color(0xf2f4ff);
  private readonly resizeObserver: ResizeObserver | null = null;
  private loop: VisibilityLoopHandle | null = null;
  private readonly animate: boolean;
  private disposed = false;

  private aspect = 16 / 9;
  private arcRadius = 1.24;
  private mode: SceneMode = 'idle';
  private pressed = false;
  private currentPrimary: readonly [number, number, number] = MODE_PRIMARY.idle;
  private currentSecondary: readonly [number, number, number] = MODE_SECONDARY.idle;
  private level = 0.28;
  private targetLevel = 0.28;
  private pressSpring: SpringState = { value: 0, velocity: 0 };
  private pointerX = 0;
  private pointerY = 0;
  private smoothPX = 0;
  private smoothPY = 0;
  private containerRect = { left: 0, top: 0, width: 1440, height: 900 };
  private audioCtx: AudioContext | null = null;
  private micSource: MediaStreamAudioSourceNode | null = null;
  private analyser: AnalyserNode | null = null;
  private micStream: MediaStream | null = null;
  private micPending = false;
  private freqBins: Uint8Array<ArrayBuffer> | null = null;
  private readonly onPointerEnterBound: () => void;
  private readonly onPointerMoveBound: (event: PointerEvent) => void;
  private readonly onPointerLeaveBound: () => void;
  private readonly onContextLostBound: (event: Event) => void;

  constructor(canvas: HTMLCanvasElement, container: HTMLElement, fallbackEl: HTMLElement | null) {
    this.container = container;
    this.fallbackEl = fallbackEl;

    const quality = selectQualityTier({
      reducedMotion: window.matchMedia('(prefers-reduced-motion: reduce)').matches,
      hardwareConcurrency: navigator.hardwareConcurrency || 4,
      devicePixelRatio: window.devicePixelRatio || 1,
    });
    this.animate = quality.animate;

    this.scene.background = new THREE.Color(0x070708);
    this.camera = new THREE.OrthographicCamera(-16 / 9, 16 / 9, 1, -1, 0.1, 10);
    this.camera.position.set(0, 0, 2);
    this.camera.lookAt(0, 0, 0);

    this.onContextLostBound = (event: Event) => {
      event.preventDefault();
      if (this.fallbackEl) {
        this.fallbackEl.hidden = false;
      }
    };

    this.renderer = createManagedRenderer(canvas, { dpr: Math.min(quality.dpr, 1.5), antialias: false, alpha: false });
    if (!this.renderer) {
      if (fallbackEl) {
        fallbackEl.hidden = false;
      }
      this.onPointerEnterBound = () => undefined;
      this.onPointerMoveBound = () => undefined;
      this.onPointerLeaveBound = () => undefined;
      return;
    }

    canvas.addEventListener('webglcontextlost', this.onContextLostBound);
    if (fallbackEl) {
      fallbackEl.hidden = true;
    }

    // Draw call 1: Analytical glowing arc portal + architectural drafting grid
    const quadGeo = new THREE.PlaneGeometry(2, 2);
    this.arcMaterial = new THREE.ShaderMaterial({
      vertexShader: ARC_PORTAL_VERTEX,
      fragmentShader: ARC_PORTAL_FRAGMENT,
      depthWrite: false,
      uniforms: {
        uArcCenter: { value: this.uArcCenter },
        uArcRadius: { value: this.arcRadius },
        uAspect: { value: this.aspect },
        uTime: { value: 0 },
        uLevel: { value: this.level },
        uMode: { value: 0 },
        uSweep: { value: 0.5 },
        uPointer: { value: this.uPointer },
        uPrimary: { value: this.uPrimary },
        uSecondary: { value: this.uSecondary },
      },
    });
    this.arcMesh = new THREE.Mesh(quadGeo, this.arcMaterial);
    this.arcMesh.position.z = -0.2;
    this.scene.add(this.arcMesh);

    // Draw call 2: 144-bar live circular radial soundwave hugging the exact outer arc rim
    for (let i = 0; i < BAR_COUNT; i += 1) {
      const t = i / (BAR_COUNT - 1);
      this.eqAngles[i] = ARC_START_ANGLE + (ARC_END_ANGLE - ARC_START_ANGLE) * t;
    }
    const barGeo = new THREE.PlaneGeometry(0.014, 1.0);
    barGeo.translate(0, 0.5, 0);
    const barMat = new THREE.ShaderMaterial({
      vertexShader: EQ_BAR_VERTEX,
      fragmentShader: EQ_BAR_FRAGMENT,
      transparent: true,
      depthWrite: false,
      depthTest: false,
      blending: THREE.AdditiveBlending,
    });
    this.eqMesh = new THREE.InstancedMesh(barGeo, barMat, BAR_COUNT);
    this.eqMesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
    this.eqMesh.frustumCulled = false;
    for (let i = 0; i < BAR_COUNT; i += 1) {
      this.eqMesh.setColorAt(i, this.colorPrimary);
    }
    if (this.eqMesh.instanceColor) {
      this.eqMesh.instanceColor.needsUpdate = true;
    }
    this.scene.add(this.eqMesh);

    this.onPointerEnterBound = () => {
      const rect = this.container.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        this.containerRect = {
          left: rect.left,
          top: rect.top,
          width: rect.width,
          height: rect.height,
        };
      }
    };
    this.onPointerMoveBound = (event: PointerEvent) => {
      const rect = this.containerRect;
      if (rect.width <= 0 || rect.height <= 0) {
        return;
      }
      this.pointerX = clamp(((event.clientX - rect.left) / rect.width) * 2 - 1, -1, 1);
      this.pointerY = clamp(((event.clientY - rect.top) / rect.height) * 2 - 1, -1, 1);
    };
    this.onPointerLeaveBound = () => {
      this.pointerX = 0;
      this.pointerY = 0;
    };
    this.container.addEventListener('pointerenter', this.onPointerEnterBound, { passive: true });
    this.container.addEventListener('pointermove', this.onPointerMoveBound, { passive: true });
    this.container.addEventListener('pointerleave', this.onPointerLeaveBound, { passive: true });

    this.resizeObserver = new ResizeObserver(() => this.handleResize());
    this.resizeObserver.observe(this.container);
    this.handleResize();

    this.loop = createVisibilityLoop(
      this.container,
      (elapsed, dt) => this.renderFrame(elapsed, dt),
      this.animate,
    );
  }

  public setMode(mode: SceneMode): void {
    this.mode = mode;
    if (mode === 'listening') {
      this.targetLevel = 0.86;
    } else if (mode === 'transcribing') {
      this.targetLevel = 0.72;
    } else if (mode === 'meeting') {
      this.targetLevel = 0.76;
    } else if (mode === 'delivered') {
      this.targetLevel = 0.56;
    } else {
      this.targetLevel = 0.28;
    }
    if (!this.animate) {
      this.level = this.targetLevel;
      this.currentPrimary = MODE_PRIMARY[mode];
      this.currentSecondary = MODE_SECONDARY[mode];
      this.pressSpring = { value: this.pressed || mode === 'listening' ? 1 : 0, velocity: 0 };
    }
    this.loop?.triggerOnce();
  }

  public setPressed(pressed: boolean): void {
    this.pressed = pressed;
    if (!this.animate) {
      this.pressSpring = { value: pressed || this.mode === 'listening' ? 1 : 0, velocity: 0 };
    }
    this.loop?.triggerOnce();
  }

  public async toggleMicrophone(enable: boolean): Promise<{ ok: boolean; message: string }> {
    if (!enable) {
      this.stopMicrophone();
      return { ok: true, message: 'Live microphone off — using simulated acoustic signal.' };
    }
    if (this.micPending || this.disposed) {
      return { ok: false, message: 'Microphone request already in progress.' };
    }
    if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
      return { ok: false, message: 'Microphone API unavailable in this browser context.' };
    }

    this.stopMicrophone();
    this.micPending = true;
    let stream: MediaStream | null = null;
    let ctx: AudioContext | null = null;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      if (this.disposed) {
        for (const track of stream.getTracks()) {
          track.stop();
        }
        return { ok: false, message: 'Visualizer disposed before microphone started.' };
      }
      ctx = new AudioContext();
      if (ctx.state === 'suspended') {
        await ctx.resume();
      }
      const source = ctx.createMediaStreamSource(stream);
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 64;
      analyser.smoothingTimeConstant = 0.78;
      source.connect(analyser);
      this.micStream = stream;
      this.audioCtx = ctx;
      this.micSource = source;
      this.analyser = analyser;
      this.freqBins = new Uint8Array(new ArrayBuffer(analyser.frequencyBinCount));
      this.setMode('listening');
      return { ok: true, message: 'Live microphone active — audio stays strictly in your browser.' };
    } catch {
      if (stream) {
        for (const track of stream.getTracks()) {
          track.stop();
        }
      }
      if (ctx) {
        await ctx.close().catch(() => undefined);
      }
      return { ok: false, message: 'Microphone access denied — continuing with simulated waveform.' };
    } finally {
      this.micPending = false;
    }
  }

  public stopMicrophone(): void {
    if (this.micSource) {
      this.micSource.disconnect();
      this.micSource = null;
    }
    if (this.micStream) {
      for (const track of this.micStream.getTracks()) {
        track.stop();
      }
      this.micStream = null;
    }
    if (this.audioCtx) {
      void this.audioCtx.close().catch(() => undefined);
      this.audioCtx = null;
    }
    this.analyser = null;
    this.freqBins = null;
  }

  public dispose(): void {
    this.disposed = true;
    this.stopMicrophone();
    this.loop?.stop();
    this.resizeObserver?.disconnect();
    this.container.removeEventListener('pointerenter', this.onPointerEnterBound);
    this.container.removeEventListener('pointermove', this.onPointerMoveBound);
    this.container.removeEventListener('pointerleave', this.onPointerLeaveBound);
    if (this.renderer) {
      this.renderer.domElement.removeEventListener('webglcontextlost', this.onContextLostBound);
      disposeObject3D(this.scene);
      this.renderer.dispose();
    }
  }

  private sampleMicData(): { level: number; bins: Uint8Array<ArrayBuffer> } | null {
    if (!this.analyser || !this.freqBins) {
      return null;
    }
    this.analyser.getByteFrequencyData(this.freqBins);
    let sum = 0;
    for (let i = 0; i < this.freqBins.length; i += 1) {
      sum += this.freqBins[i] ?? 0;
    }
    return {
      level: clamp(sum / (this.freqBins.length * 140), 0.14, 1.0),
      bins: this.freqBins,
    };
  }

  private updateEqualizer(elapsed: number, sweep: number, micBins: Uint8Array<ArrayBuffer> | null): void {
    const mesh = this.eqMesh;
    if (!mesh) {
      return;
    }

    const cx = this.uArcCenter.x;
    const cy = this.uArcCenter.y;
    const baseR = this.arcRadius + 0.095;
    const energy = 1 + this.pressSpring.value * 0.45;
    const barScaleW = clamp(this.arcRadius * 0.85, 0.65, 1.15);

    this.colorPrimary.setRGB(this.currentPrimary[0], this.currentPrimary[1], this.currentPrimary[2]);
    this.colorSecondary.setRGB(this.currentSecondary[0], this.currentSecondary[1], this.currentSecondary[2]);

    for (let i = 0; i < BAR_COUNT; i += 1) {
      const ang = this.eqAngles[i] ?? 0;
      const t = i / (BAR_COUNT - 1);
      const edgeEnv = Math.sin(t * Math.PI);

      let amp = computeBarAmplitude(i, BAR_COUNT, elapsed, this.level, this.mode);
      if (micBins && this.mode === 'listening') {
        const distFromCenter = Math.abs(t - 0.5) * 2;
        const binIdx = Math.min(micBins.length - 1, Math.floor(distFromCenter * micBins.length));
        const binVal = (micBins[binIdx] ?? 0) / 255;
        amp = clamp(amp * 0.4 + binVal * 0.85, 0.1, 1.0);
      }

      let sweepBoost = 0;
      if (this.mode === 'transcribing') {
        sweepBoost = Math.exp(-Math.pow((t - sweep) * 6.5, 2));
        amp = clamp(amp * 0.55 + sweepBoost * 0.72, 0.1, 1.0);
      }

      const len = (0.025 + amp * 0.175 * energy) * (0.28 + 0.72 * edgeEnv);
      const cosA = Math.cos(ang);
      const sinA = Math.sin(ang);
      const rStart = baseR - len * 0.18;

      this.dummy.position.set(cx + cosA * rStart, cy + sinA * rStart, 0);
      this.dummy.rotation.set(0, 0, ang - Math.PI * 0.5);
      this.dummy.scale.set(barScaleW, len, 1);
      this.dummy.updateMatrix();
      mesh.setMatrixAt(i, this.dummy.matrix);

      if (this.mode === 'meeting') {
        const split = t < 0.5 ? this.colorPrimary : this.colorSecondary;
        this.tmpColor.copy(split).lerp(this.colorWhite, amp * 0.35);
      } else {
        this.tmpColor
          .copy(this.colorSecondary)
          .lerp(this.colorWhite, clamp(amp * 0.42 + sweepBoost * 0.55, 0, 1));
      }
      mesh.setColorAt(i, this.tmpColor);
    }

    mesh.instanceMatrix.needsUpdate = true;
    if (mesh.instanceColor) {
      mesh.instanceColor.needsUpdate = true;
    }
  }

  private renderFrame(elapsed: number, dt: number): void {
    if (!this.renderer || !this.arcMaterial) {
      return;
    }

    const mic = this.sampleMicData();
    const desired = mic ? mic.level : this.pressed ? 0.96 : this.targetLevel;
    this.level = this.animate ? this.level + (desired - this.level) * clamp(dt * 7.5, 0, 1) : desired;

    this.currentPrimary = this.animate
      ? interpolateAura(this.currentPrimary, MODE_PRIMARY[this.mode], clamp(dt * 5.0, 0, 1))
      : MODE_PRIMARY[this.mode];
    this.currentSecondary = this.animate
      ? interpolateAura(this.currentSecondary, MODE_SECONDARY[this.mode], clamp(dt * 5.0, 0, 1))
      : MODE_SECONDARY[this.mode];

    const springTarget = this.pressed || this.mode === 'listening' ? 1 : 0;
    this.pressSpring = this.animate
      ? stepSpring(this.pressSpring, springTarget, dt, 195, 19)
      : { value: springTarget, velocity: 0 };

    this.smoothPX += (this.pointerX - this.smoothPX) * clamp(dt * 3.8, 0, 1);
    this.smoothPY += (this.pointerY - this.smoothPY) * clamp(dt * 3.8, 0, 1);
    this.uPointer.set(this.smoothPX, this.smoothPY);

    const sweepSpeed = this.mode === 'transcribing' ? 0.65 : 0.36;
    const sweep = (elapsed * sweepSpeed) % 1.0;

    const u = this.arcMaterial.uniforms;
    if (u.uTime && u.uLevel && u.uMode && u.uSweep && u.uArcRadius && u.uAspect) {
      u.uTime.value = elapsed;
      u.uLevel.value = this.level;
      u.uMode.value = modeToUniform(this.mode);
      u.uSweep.value = sweep;
      u.uArcRadius.value = this.arcRadius;
      u.uAspect.value = this.aspect;
      this.uPrimary.set(this.currentPrimary[0], this.currentPrimary[1], this.currentPrimary[2]);
      this.uSecondary.set(this.currentSecondary[0], this.currentSecondary[1], this.currentSecondary[2]);
    }

    this.updateEqualizer(elapsed, sweep, mic?.bins ?? null);
    this.renderer.render(this.scene, this.camera);
  }

  private handleResize(): void {
    if (!this.renderer || !this.arcMesh) {
      return;
    }
    const rect = this.container.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) {
      this.containerRect = {
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
      };
    }
    const width = Math.max(240, this.container.clientWidth);
    const height = Math.max(260, this.container.clientHeight);
    this.aspect = width / height;

    this.camera.left = -this.aspect;
    this.camera.right = this.aspect;
    this.camera.top = 1;
    this.camera.bottom = -1;
    this.camera.updateProjectionMatrix();

    this.arcMesh.scale.set(this.aspect, 1, 1);
    const isWide = width >= 960;
    this.arcRadius = isWide ? 1.24 : Math.max(0.68, this.aspect * 1.08);
    this.uArcCenter.set(0, isWide ? -0.36 : 0.14);

    this.renderer.setSize(width, height, false);
    this.loop?.triggerOnce();
  }
}
