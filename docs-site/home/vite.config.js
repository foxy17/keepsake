import { defineConfig } from 'vite';
import { readFileSync } from 'node:fs';
import { getIconData, iconToSVG, iconToHTML } from '@iconify/utils';

const solar = JSON.parse(readFileSync(new URL('./node_modules/@iconify-json/solar/icons.json', import.meta.url)));

// <i data-solar="name"></i> becomes inline SVG at build time, so no icon request leaves the page.
const icons = {
  name: 'solar-icons',
  transformIndexHtml: {
    order: 'pre',
    handler: (html) =>
      html.replace(/<i data-solar="([\w-]+)"><\/i>/g, (_, name) => {
        const data = getIconData(solar, name);
        if (!data) throw new Error(`No Solar icon called ${name}`);
        const { attributes, body } = iconToSVG(data, { height: '1em' });
        return iconToHTML(body, { ...attributes, 'aria-hidden': 'true', class: 'icon' });
      }),
  },
};

export default defineConfig({ base: './', plugins: [icons], build: { chunkSizeWarningLimit: 700 } });
