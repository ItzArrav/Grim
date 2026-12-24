import 'lenis/dist/lenis.css';
import './styles/tokens.css';
import './styles/base.css';
import './styles/sections.css';

import { el } from './ui/dom.ts';
import { buildBenchmarksSection } from './ui/renderBenchmarks.ts';
import { buildDashboardShowcase, buildDevHubSection } from './ui/renderDevHub.ts';
import { buildHeroSection } from './ui/renderHero.ts';
import {
  buildCompareSection,
  buildCtaAndFooter,
  buildFaqSection,
  buildFeaturesSection,
  buildManifestoSection,
  buildNavbar,
  buildProofStrip,
  buildWhyGrimSection,
} from './ui/renderSections.ts';
import { buildVoiceLabSection } from './ui/renderVoiceLab.ts';
import { initScrollChoreography } from './ui/scrollChoreographer.ts';

const root = document.getElementById('app');
if (!root) {
  throw new Error('Missing #app mount node');
}

const navbar = buildNavbar();
const main = el('main');
main.id = 'main-content';
main.tabIndex = -1;

const hero = buildHeroSection();
const proof = buildProofStrip();
const manifesto = buildManifestoSection();
const whyGrim = buildWhyGrimSection();
const features = buildFeaturesSection();
const voiceLab = buildVoiceLabSection();
const showcase = buildDashboardShowcase();
const benchmarks = buildBenchmarksSection();
const devHub = buildDevHubSection();
const compare = buildCompareSection();
const faq = buildFaqSection();

main.append(hero.element, proof, manifesto, whyGrim, features, voiceLab, showcase, benchmarks.element, devHub, compare, faq);
root.append(navbar, main, buildCtaAndFooter());

const scrollChoreo = initScrollChoreography();

window.addEventListener('pagehide', () => {
  scrollChoreo.dispose();
  hero.dispose();
  benchmarks.dispose();
});
