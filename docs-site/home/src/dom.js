export const $ = (selector, root = document) => root.querySelector(selector);
export const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
export const asset = (path) => `${import.meta.env.BASE_URL}img/${path}`;
