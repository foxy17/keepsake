/** The guest link for an event. A password goes in the fragment, so it never reaches the server or its logs. */
export function guestLink(tunnelUrl: string, slug: string, password?: string): string {
  const base = `${tunnelUrl.replace(/\/+$/, '')}/e/${slug}/`;
  return password ? `${base}#pw=${encodeURIComponent(password)}` : base;
}

/** A ready-to-send message the owner can paste into WhatsApp, SMS or email. */
export function inviteMessage(eventName: string, link: string, password?: string): string {
  const tail = "you'll see every photo you're in.";
  return password
    ? `Photos from ${eventName} are ready. Open ${link} and enter the password ${password}. Take a selfie, and ${tail}`
    : `Photos from ${eventName} are ready. Open ${link}, take a selfie, and ${tail}`;
}
