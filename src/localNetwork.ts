declare global {
  interface Window {
    FuwaLocalNetwork?: { granted(): boolean; request(): void };
  }
}

let pending: Promise<void> | undefined;

/** Only Android 17+ exposes this bridge. Quiet sync must never open a permission dialog. */
export async function requireLocalNetwork(): Promise<void> {
  const bridge = typeof window !== 'undefined' && window.FuwaLocalNetwork;
  if (!bridge || bridge.granted()) return;
  if (!pending) {
    pending = new Promise<void>((resolve, reject) => {
      const finish = () => {
        clearTimeout(timer);
        window.removeEventListener('fuwa-local-network-result', finish);
        if (bridge.granted()) resolve();
        else reject(new Error('Allow local network access in Android Settings → Apps → Permissions, then try again.'));
      };
      const timer = setTimeout(finish, 120_000);
      window.addEventListener('fuwa-local-network-result', finish);
      try {
        bridge.request();
      } catch {
        finish();
      }
    }).finally(() => { pending = undefined; });
  }
  return pending;
}
