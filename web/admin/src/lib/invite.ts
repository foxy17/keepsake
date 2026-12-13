import type { TunnelStatus } from '@photofinder/shared';

export function guestOrigin(t?: TunnelStatus): string | null {
  return t?.permanent_url || (t?.state === 'running' ? t.url : null);
}

/** The guest link for an event. A password goes in the fragment, so it never reaches the server or its logs. */
export function guestLink(tunnelUrl: string, slug: string, password?: string): string {
  const base = `${tunnelUrl.replace(/\/+$/, '')}/e/${slug}/`;
  return password ? `${base}#pw=${encodeURIComponent(password)}` : base;
}

/** A ready-to-send message the owner can paste into WhatsApp, SMS or email. */
export function inviteMessage(eventName: string, link: string, password?: string): string {
  const open = password ? `Open ${link} and enter the password ${password} to see them.` : `Open ${link} to see them.`;
  return `The photos from ${eventName} are ready. ${open} A quick selfie picks out the ones you're in.`;
}
