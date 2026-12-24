export const ARC_PORTAL_VERTEX = /* glsl */ `
  varying vec2 vWorldPos;

  void main() {
    vec4 worldPos = modelMatrix * vec4(position, 1.0);
    vWorldPos = worldPos.xy;
    gl_Position = projectionMatrix * viewMatrix * worldPos;
  }
`;

export const ARC_PORTAL_FRAGMENT = /* glsl */ `
  uniform vec2 uArcCenter;
  uniform float uArcRadius;
  uniform float uAspect;
  uniform float uTime;
  uniform float uLevel;
  uniform float uMode;
  uniform float uSweep;
  uniform vec2 uPointer;
  uniform vec3 uPrimary;
  uniform vec3 uSecondary;
  varying vec2 vWorldPos;

  void main() {
    vec2 wp = vWorldPos;

    // 1. Deep obsidian backdrop fading seamlessly into #070708 at bottom edge
    float bottomMix = smoothstep(-0.25, -1.0, wp.y);
    vec3 col = mix(vec3(0.019, 0.022, 0.036), vec3(0.027, 0.027, 0.031), bottomMix);

    // 2. Crisp anti-aliased architectural drafting grid + intersection crosses
    vec2 gridUv = wp / 0.28;
    vec2 gf = abs(fract(gridUv - 0.5) - 0.5) / max(fwidth(gridUv), 0.002);
    float gridLine = 1.0 - min(min(gf.x, gf.y), 1.0);
    vec2 crossDist = abs(fract(gridUv - 0.5) - 0.5) * 0.28;
    float crossH = smoothstep(0.006, 0.001, crossDist.y) * smoothstep(0.022, 0.012, crossDist.x);
    float crossV = smoothstep(0.006, 0.001, crossDist.x) * smoothstep(0.022, 0.012, crossDist.y);
    float edgeFade = (1.0 - smoothstep(uAspect * 0.48, uAspect * 1.04, abs(wp.x)))
                   * (1.0 - smoothstep(0.45, 1.02, abs(wp.y)));
    col += vec3(0.76, 0.80, 0.90) * (gridLine * 0.032 + max(crossH, crossV) * 0.085) * edgeFade;

    // 3. Soft twin studio volumetric light beams descending behind the arc crest
    float beamShift = uPointer.x * 0.08;
    float beamY = smoothstep(-0.25, 1.05, wp.y);
    float bSpread = 0.26 + (1.0 - wp.y) * 0.22;
    float beamL = exp(-pow((wp.x + bSpread - beamShift) * 3.8, 2.0));
    float beamR = exp(-pow((wp.x - bSpread - beamShift) * 3.8, 2.0));
    float beams = (beamL + beamR) * beamY * 0.095;

    // 4. Monumental glowing architectural ring arc portal
    vec2 p = wp - uArcCenter;
    float dist = length(p);
    vec2 dir = dist > 0.0001 ? p / dist : vec2(0.0, 1.0);
    float crest = smoothstep(-0.35, 0.92, dir.y);
    float angNorm = 1.0 - clamp((atan(dir.y, dir.x)) / 3.14159265, 0.0, 1.0);

    // Meeting split tint (left ice, right rose)
    float isMeeting = step(2.5, uMode) * step(uMode, 3.5);
    float sideSplit = smoothstep(-0.18, 0.18, p.x);
    vec3 arcTint = mix(uPrimary, mix(uPrimary, uSecondary, sideSplit), isMeeting);
    vec3 haloTint = mix(uSecondary, arcTint, isMeeting);

    // Transcribing Vulkan GPU sweep traveling cleanly over the crest
    float isVulkan = step(1.5, uMode) * step(uMode, 2.5);
    float sweepPulse = exp(-pow((angNorm - uSweep) * 6.0, 2.0)) * isVulkan;

    // Wide atmospheric glow hugging the outer rim
    float outerDist = dist - (uArcRadius + 0.04);
    float outerGlow = exp(-outerDist * outerDist * 7.2) * (0.38 + crest * 0.62);
    float wideWash = exp(-pow((dist - uArcRadius) * 2.2, 2.0)) * (0.20 + crest * 0.36);

    // Sculpted glowing metallic ring band
    float bandInner = smoothstep(uArcRadius - 0.16, uArcRadius - 0.04, dist);
    float bandOuter = 1.0 - smoothstep(uArcRadius + 0.015, uArcRadius + 0.075, dist);
    float bandGrad = smoothstep(uArcRadius - 0.15, uArcRadius + 0.045, dist);
    float band = bandInner * bandOuter;

    // Razor-sharp alabaster rim specular highlight
    float rimWidth = max(fwidth(dist) * 1.4, 0.008);
    float rim = (1.0 - smoothstep(0.002, rimWidth * 1.8, abs(dist - (uArcRadius + 0.032)))) * (0.45 + 0.55 * crest);

    // Recessed secondary inner obsidian bevel
    float innerRim = (1.0 - smoothstep(0.002, rimWidth * 1.4, abs(dist - (uArcRadius - 0.25)))) * (0.2 + 0.45 * crest);
    float innerShadow = smoothstep(uArcRadius - 0.10, uArcRadius - 0.28, dist);

    // Subtle animated sheen across the top arc
    float shimmer = 0.90 + 0.10 * sin(atan(dir.y, dir.x) * 3.0 - uTime * 1.15);

    col += arcTint * beams * (0.9 + uLevel * 0.55);
    col += haloTint * (outerGlow * (0.38 + uLevel * 0.28) + wideWash * (0.18 + uLevel * 0.12)) * shimmer;
    col += arcTint * band * (0.26 + bandGrad * 0.68) * (0.48 + 0.52 * crest) * (0.86 + uLevel * 0.32);
    col += vec3(0.95, 0.97, 1.0) * rim * (0.62 + uLevel * 0.38 + sweepPulse * 0.65);
    col += arcTint * sweepPulse * (band * 0.85 + outerGlow * 0.72);
    col += vec3(0.75, 0.82, 0.96) * innerRim * 0.18;

    // Keep deep inner chamber crisp and dark for headline + Before->After legibility
    col = mix(col, col * 0.42 + vec3(0.012, 0.013, 0.018), innerShadow * 0.62);

    // Fade bottom edge cleanly into page ground #070708
    float floorFade = smoothstep(-0.62, -1.0, wp.y);
    col = mix(col, vec3(0.027, 0.027, 0.031), floorFade * 0.92);

    gl_FragColor = vec4(col, 1.0);
  }
`;

export const EQ_BAR_VERTEX = /* glsl */ `
  varying vec2 vUv;
  varying vec3 vColor;

  void main() {
    vUv = uv;
    #ifdef USE_INSTANCING_COLOR
      vColor = instanceColor;
    #else
      vColor = vec3(1.0);
    #endif
    vec4 worldPos = modelMatrix * instanceMatrix * vec4(position, 1.0);
    gl_Position = projectionMatrix * viewMatrix * worldPos;
  }
`;

export const EQ_BAR_FRAGMENT = /* glsl */ `
  varying vec2 vUv;
  varying vec3 vColor;

  void main() {
    float edgeX = smoothstep(0.0, 0.22, vUv.x) * smoothstep(1.0, 0.78, vUv.x);
    float edgeY = smoothstep(0.0, 0.08, vUv.y) * smoothstep(1.0, 0.86, vUv.y);
    float alpha = edgeX * edgeY * 0.68;
    gl_FragColor = vec4(vColor, alpha);
  }
`;
