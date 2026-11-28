import type { Section } from './types.ts';
import { overviewSection } from './sec-overview.ts';
import { imagesSection, viewsSection } from './sec-images.ts';
import { actorsSection, animationsSection } from './sec-actors.ts';
import { scenesSection } from './sec-scenes.ts';
import { soundsSection } from './sec-sounds.ts';
import { musicSection } from './sec-music.ts';
import { scriptsSection } from './sec-scripts.ts';
import { textsSection } from './sec-texts.ts';
import { worldSection } from './sec-world.ts';
import { filesSection } from './sec-files.ts';
import { paletteSection } from './sec-palette.ts';

export const sections: Section[] = [
  overviewSection, imagesSection, viewsSection, actorsSection, animationsSection, scenesSection, soundsSection, musicSection, scriptsSection, textsSection, worldSection, paletteSection, filesSection,
];
