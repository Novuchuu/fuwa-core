<script lang="ts">
  import type { Snippet } from 'svelte';
  import { onMount } from 'svelte';
  import { onPhone, onDesktopApp, updateInfo, updateStart, type UpdateInfo } from '../native';
  import { newestElsewhere, olderElsewhere, phoneUpdate, type Sync } from '../sync.svelte';

  /*
   * The small "has a newer version" card under the top bar, the same in every Fuwa app (it started in Fuwa Focus).
   * One card at a time, the most useful first:
   *   1. A paired phone is ahead of this PC: Update (the installer comes over Wi-Fi when the phone saved it)
   *      or Download release (GitHub Releases, only if you ask). Later.
   *   2. A paired device has a newer version: Update (phone: straight from a paired PC; PC: rebuild from its
   *      project folder) and Later. Later waits for an even newer version, or, when the two can't sync until
   *      this device updates, until the app next opens.
   *   3. This PC's project folder has newer code than the installed app: Update and Later.
   *   4. A paired device has an older version: OK (it comes back for a different device or version).
   * `seen` is what this device already answered ("Later" and "OK"); save it with the device's own data, never
   * the synced data, and hand back the new value in `onseen`. `save` runs before the PC updater closes the app.
   */
  let {
    s,
    seen,
    onseen,
    save,
    icon
  }: {
    s: Sync;
    seen: { later: string; ok: string };
    onseen: (seen: { later: string; ok: string }) => void;
    save: () => Promise<unknown>;
    icon?: Snippet;
  } = $props();

  const sync = $derived(s.sync);
  const offer = $derived(newestElsewhere(sync.peers, sync.me));
  const older = $derived(olderElsewhere(sync.peers, sync.me));
  /* A paired phone that is actually ahead of this PC (not only a version someone heard about). */
  const phoneUp = $derived(onDesktopApp() ? phoneUpdate(sync.peers, sync.me) : null);
  /* The PC with the project folder (null everywhere else). Checked on open and whenever the app comes back. */
  let pc = $state<UpdateInfo | null>(null);
  let laterNow = $state(false);
  let msg = $state('');

  onMount(() => {
    if (!onDesktopApp()) return;
    const check = () => updateInfo().then((u) => (pc = u));
    check();
    const back = () => document.visibilityState === 'visible' && check();
    document.addEventListener('visibilitychange', back);
    return () => document.removeEventListener('visibilitychange', back);
  });

  const pcKey = $derived(pc?.newer ? `pc|${pc.changed}` : '');
  const show = $derived.by((): 'phone' | 'newer' | 'pc' | 'older' | '' => {
    if (phoneUp && !laterNow && (phoneUp.format > sync.me.format || seen.later !== phoneUp.version)) return 'phone';
    if (offer && !laterNow && (offer.must || seen.later !== offer.version)) return 'newer';
    if (pcKey && !laterNow && seen.later !== pcKey) return 'pc';
    if (older && seen.ok !== `${older.name}|${older.version}`) return 'older';
    return '';
  });
  /* Copying an installer, from a paired device or from GitHub Releases. */
  const upd = $derived.by(() => {
    const u = sync.update;
    if (!u) return null;
    if (phoneUp && u.id === phoneUp.id) return u;
    if (u.id === 'release') return u;
    if (offer?.from && u.id === offer.from.id) return u;
    return null;
  });
  const phoneReady = $derived(show === 'phone' && !!phoneUp?.setup);
  const canDownload = $derived(show === 'phone' && !!phoneUp && !phoneUp.setup);
  const canUpdate = $derived(show === 'pc' || phoneReady || (show === 'newer' && (onPhone() ? !!offer?.from : !!pc)));

  function later() {
    if (show === 'pc') onseen({ ...seen, later: pcKey });
    else if (show === 'phone' && phoneUp) {
      if (phoneUp.format > sync.me.format) laterNow = true;
      else onseen({ ...seen, later: phoneUp.version });
    } else if (offer?.must) laterNow = true;
    else if (offer) onseen({ ...seen, later: offer.version });
  }
  function ok() {
    if (older) onseen({ ...seen, ok: `${older.name}|${older.version}` });
  }
  async function update() {
    msg = '';
    if (phoneReady && phoneUp) {
      s.updateFromPhone(phoneUp.id);
      return;
    }
    if (onPhone()) {
      if (offer?.from) s.updateFromPc(offer.from.id);
      return;
    }
    /* The PC updater rebuilds from the project folder and closes the app first, so everything is saved now. */
    await save();
    if (!(await updateStart())) msg = "The updater couldn't start. Run \"Update desktop app\" in the project folder.";
  }
  function download() {
    if (phoneUp) s.downloadRelease(phoneUp.version);
  }
</script>

{#if show}
  <div class="banner" role="status">
    <span class="pic" aria-hidden="true">
      {#if icon}{@render icon()}{:else}
        <svg width="26" height="26" viewBox="0 0 24 24">
          <g fill="var(--mark, #6b5a9c)" opacity="0.85"><circle cx="12" cy="6" r="4" /><circle cx="17.7" cy="10.2" r="4" /><circle cx="15.5" cy="17" r="4" /><circle cx="8.5" cy="17" r="4" /><circle cx="6.3" cy="10.2" r="4" /></g>
          <circle cx="12" cy="12" r="2.8" fill="#f2d38a" />
        </svg>
      {/if}
    </span>
    <div class="body">
      {#if show === 'phone' && phoneUp}
        <b>{phoneReady ? 'Update available from your phone' : `${phoneUp.name} has a newer version ${phoneUp.version}`}</b>
        {#if phoneReady}<small>It comes from {phoneUp.name} over Wi-Fi. Nothing is downloaded from the internet.</small>
        {:else}<small>Download the official release from GitHub, check its signature, then open the installer.</small>{/if}
        {#if upd?.step === 'copying'}<small>{upd.msg || 'Getting it…'}{upd.total ? ` · ${Math.round((upd.got / upd.total) * 100)}%` : ''}</small>
        {:else if upd?.msg}<small>{upd.msg}</small>{/if}
      {:else if show === 'newer' && offer}
        <b>{offer.by} has a newer version {offer.version}</b>
        {#if upd?.step === 'copying'}<small>Getting it{upd.total ? ` · ${Math.round((upd.got / upd.total) * 100)}%` : '…'}</small>
        {:else if upd?.msg}<small>{upd.msg}</small>{/if}
      {:else if show === 'pc'}
        <b>A newer {s.appName} is ready to install</b>
      {:else if older}
        <b>{older.name} has an older version {older.version}</b>
      {/if}
      {#if msg}<small>{msg}</small>{/if}
      <div class="btns">
        {#if show === 'older'}
          <button type="button" class="btn" onclick={ok}>OK</button>
        {:else}
          {#if canUpdate}<button type="button" class="btn go" disabled={!!sync.busy || upd?.step === 'copying'} onclick={update}>Update</button>{/if}
          {#if canDownload}<button type="button" class="btn go" disabled={!!sync.busy || upd?.step === 'copying'} onclick={download}>Download release</button>{/if}
          <button type="button" class="btn" onclick={later}>Later</button>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .banner { display: flex; align-items: center; gap: 12px; padding: 12px 14px; border: 1px solid var(--accent, #4c7d67); border-radius: 16px; background: var(--card-solid, var(--card, #fbfbfd)); color: var(--ink, #2c2b36); }
  .pic { flex: none; width: 44px; height: 44px; display: grid; place-items: center; overflow: hidden; border-radius: 50%; background: var(--accent-soft, #dcebe3); }
  .pic :global(img) { width: 100%; height: 100%; object-fit: cover; }
  .body { flex: 1; min-width: 0; display: grid; gap: 8px; }
  b { font-size: 14px; font-weight: 700; overflow-wrap: anywhere; }
  small { margin-top: -4px; font-size: 0.82rem; color: var(--soft, var(--ink-soft, #5f5d6e)); }
  .btns { display: flex; flex-wrap: wrap; gap: 8px; }
  .btn { height: 36px; padding: 0 16px; border: 1px solid var(--rule, #d9d9e2); border-radius: 999px; background: var(--card-solid, var(--card, #fbfbfd)); color: var(--ink, #2c2b36); font: inherit; font-size: 13px; font-weight: 700; cursor: pointer; transition: background 0.15s; }
  .btn.go { border-color: var(--accent, #4c7d67); background: var(--accent, #4c7d67); color: var(--accent-ink, #fff); }
  .btn:disabled { opacity: 0.5; cursor: default; }
  @media (prefers-reduced-motion: reduce) { .btn { transition: none; } }
</style>
