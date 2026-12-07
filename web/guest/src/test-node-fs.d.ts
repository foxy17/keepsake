// For tests only: the one Node API `lib/fonts.test.ts` uses (it runs in Node). The web workspace
// has no @types/node, and app code must not import Node modules.
declare module 'node:fs' {
  interface FileBytes {
    readonly length: number;
    toString(encoding: 'utf8'): string;
  }
  export function readFileSync(path: URL): FileBytes;
}
