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

// Styles go inside the page, so the first paint waits for one download instead of four.
const inlineStyles = {
  name: 'inline-styles',
  transformIndexHtml: {
    order: 'post',
    handler: (html, { bundle }) =>
      bundle &&
      html.replace(/<link rel="stylesheet"[^>]* href="\.\/([^"]+)"[^>]*>/g, (_, path) => {
        const css = bundle[path]?.source ?? readFileSync(new URL(`./public/${path}`, import.meta.url), 'utf8');
        return `<style>${css}</style>`;
      }),
  },
};

export default defineConfig({ base: './', plugins: [icons, inlineStyles] });
