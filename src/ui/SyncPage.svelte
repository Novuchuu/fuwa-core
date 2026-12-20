<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { requireLocalNetwork } from '../localNetwork';
  import {
    onDesktopApp,
    onPhone,
    syncForget,
    syncRevoke,
    syncOffer,
    syncOfferCancel,
    syncPair,
    syncPairAt,
    syncRememberDirect,
    syncTailnetAddress,
    syncSetTailnetAddress,
    syncAway,
    syncAwaySet,
    pickAwayFolder,
    syncAwayKeyExport,
    syncAwayKeyImport,
    syncAwaySnapshots,
    syncAwayForeignLocked,
    openCamera,
    type PairOffer
  } from '../native';
  import type { Sync } from '../sync.svelte';
  import { newerVersion, phoneUpdate, sameAppPeer } from '../versions';

  /*
   * Settings → Sync, the same in every Fuwa app. Paired devices with Sync now (phone) or when they last synced
   * (PC). Any device can show a pairing code (QR + 6 digits); a phone scans it with its camera or types the digits.
   * Styled by the app's CSS variables (--card, --bg, --ink, --soft, --rule, --danger).
   */
  let { s, appName, what = '' }: { s: Sync; appName: string; what?: string } = $props();
  const sync = $derived(s.sync);
  const pc = onDesktopApp();
  const phoneUp = $derived(pc ? phoneUpdate(sync.peers, sync.me) : null);
  const olderPc = $derived(!pc ? sync.peers.find((p) => sameAppPeer(p, sync.me) && p.kind === 'pc' && p.version && newerVersion(sync.me.version, p.version)) : undefined);
  const olderPhone = $derived(pc ? sync.peers.find((p) => sameAppPeer(p, sync.me) && p.kind !== 'pc' && p.version && newerVersion(sync.me.version, p.version)) : undefined);
  let msg = $state('');
  let forgetting = $state('');

  let nowMs = $state(Date.now());
  onMount(() => {
    s.refreshPeers();
    s.loadBackground();
    syncAway().then((a) => {
      awayOn = a.on;
      if (a.path) awayPath = a.path;
    });
    void refreshAwayForeign();
    const t = setInterval(() => (nowMs = Date.now()), 1000);
    return () => clearInterval(t);
  });

  const mb = (n: number) => (n / 1048576).toFixed(n < 10 * 1048576 ? 1 : 0);
  const ahead = $derived(pc ? [] : sync.peers.filter((p) => s.versionState(p) === 'update-me' || s.versionState(p) === 'newer'));
  const CLOCK_OFF = 300;
  function clockGap(sec: number): string {
    const m = Math.round(Math.abs(sec) / 60);
    return m < 120 ? `${m} minutes` : m < 2880 ? `${Math.round(m / 60)} hours` : `${Math.round(m / 1440)} days`;
  }
  function ago(ms: number): string {
    if (!ms) return 'Not synced yet';
    const min = Math.floor((nowMs - ms) / 60_000);
    if (min < 1) return 'Synced just now';
    if (min < 60) return `Synced ${min} min ago`;
    const h = Math.floor(min / 60);
    if (h < 24) return `Synced ${h} h ago`;
    return 'Synced ' + new Date(ms).toLocaleDateString([], { month: 'short', day: 'numeric' });
  }
  function status(p: (typeof sync.peers)[number]): string {
    if (sync.busy === p.id) return 'Syncing…';
    const v = s.versionState(p);
    if (v === 'update-me') return 'Newer version · sync paused';
    if (v === 'update-them') return `Has ${p.version} · waiting for it to update`;
    const extra = s.peerStatus?.(p);
    if (extra) return extra;
    return ago(p.last);
  }

  async function now(id: string) {
    msg = '';
    try {
      await requireLocalNetwork();
      if ((await s.syncWith(id, true)) === 'done') msg = 'Synced.';
    } catch (e) {
      msg = (e as Error).message;
    }
  }
  let tailnetPicked = $state('');
  const tailnetId = $derived(sync.peers.find((p) => p.id === tailnetPicked)?.id ?? sync.peers[0]?.id ?? '');
  let tailnetAvailable = $state(false);
  let tailnetLoaded = $state('');
  let tailnetInput = $state('');
  let tailnetSaved = $state<string | null>(null);
  let tailnetMsg = $state('');
  let tailnetBusy = $state(false);

  $effect(() => {
    const id = tailnetId;
    let active = true;
    tailnetLoaded = '';
    tailnetMsg = '';
    if (id) void syncTailnetAddress(id).then((setting) => {
      if (!active) return;
      tailnetAvailable = setting !== null;
      tailnetSaved = setting?.address ?? null;
      tailnetInput = tailnetSaved ?? '';
      tailnetLoaded = id;
    });
    return () => { active = false; };
  });

  async function saveTailnet(address: string | null) {
    const id = tailnetId;
    if (!id || id !== tailnetLoaded) return;
    tailnetBusy = true;
    tailnetMsg = '';
    try {
      await syncSetTailnetAddress(id, address);
      if (id !== tailnetId) return;
      tailnetSaved = address;
      tailnetInput = address ?? '';
      tailnetMsg = address ? 'Saved on this device.' : 'Tailscale sync turned off for this device.';
    } catch (e) {
      tailnetMsg = (e as Error).message;
    } finally {
      tailnetBusy = false;
    }
  }
  async function forget(id: string) {
    forgetting = '';
    await syncForget(id).catch(() => {});
    await s.refreshPeers();
  }
  async function lost(id: string) {
    forgetting = '';
    const result = await syncRevoke(id);
    msg = result === 'ok' ? 'Removed. Your other devices drop it at their next sync.' : 'This app has not added removing a lost device yet.';
    await s.refreshPeers();
  }

  let offer = $state<PairOffer | null>(null);
  let until = $state(0);
  let offerMsg = $state('');
  const left = $derived(Math.max(0, Math.ceil((until - nowMs) / 1000)));
  const known = new Set<string>();
  async function startPairing() {
    offerMsg = '';
    sync.peers.forEach((p) => known.add(p.id));
    try {
      offer = await syncOffer();
      until = Date.now() + offer.seconds * 1000;
    } catch (e) {
      offerMsg = (e as Error).message;
    }
  }
  function stopPairing() {
    offer = null;
    syncOfferCancel();
  }
  const justPaired = $derived(offer ? sync.peers.find((p) => !known.has(p.id)) : undefined);
  $effect(() => {
    if (justPaired) offer = null;
  });
  onDestroy(() => offer && syncOfferCancel());

  function scan() {
    msg = '';
    if (!openCamera()) msg = "Couldn't open the camera. Scan the code with your camera app.";
  }

  let code = $state('');
  let pairing = $state(false);
  let pairError = $state('');
  let direct = $state('');
  let awayPath = $state('');
  let awayOn = $state(false);
  let awayNote = $state('');
  let awaySnaps = $state(0);
  let awayPass = $state('');
  let awayCode = $state('');
  let awayKeyText = $state('');
  let awayKeyQr = $state('');
  let awayKeyMsg = $state('');
  let awayForeign = $state(0);

  async function refreshAwayForeign() {
    if (!awayOn) {
      awayForeign = 0;
      return;
    }
    awayForeign = await syncAwayForeignLocked();
  }

  async function applyAwayPath(path: string): Promise<void> {
    awayNote = '';
    const trimmed = path.trim();
    if (!trimmed) {
      awayNote = 'Choose a folder first, such as your Google Drive Fuwa folder.';
      return;
    }
    const result = await syncAwaySet(trimmed);
    if (result === 'missing') {
      awayNote = 'This app has not added the away folder yet.';
      return;
    }
    awayPath = trimmed;
    awayOn = true;
    awayNote =
      'Saved. Use the same Fuwa folder in every Fuwa app; each app keeps its data in its own subfolder.';
    await s.publishAwayNow();
    await refreshAwayForeign();
  }

  async function useDirect() {
    msg = '';
    const host = direct.trim();
    if (!host) return;
    if (code.length === 6) return pairCode();
    pairError = '';
    const result = await syncRememberDirect(host);
    msg = result === 'ok' ? 'Saved. The next sync will try this address.' : 'This app has not added hotspot or USB addresses yet.';
  }
  async function chooseAwayFolder() {
    try {
      const picked = await pickAwayFolder();
      if (!picked) {
        awayNote = 'No folder chosen.';
        return;
      }
      awayPath = picked;
      await applyAwayPath(picked);
    } catch (e) {
      awayNote = (e as Error).message;
    }
  }

  async function commitAwayPath() {
    try {
      await applyAwayPath(awayPath);
    } catch (e) {
      awayNote = (e as Error).message;
    }
  }

  async function setAway(on: boolean) {
    if (on && !awayPath.trim()) {
      awayOn = false;
      awayNote = 'Choose a folder first, such as your Google Drive Fuwa folder.';
      return;
    }
    try {
      const result = await syncAwaySet(on ? awayPath.trim() : null);
      if (result === 'missing') {
        awayOn = false;
        awayNote = 'This app has not added away-from-home sync yet.';
        return;
      }
      awayOn = on;
      awayNote = on
        ? 'Fuwa locks your data, then saves only the locked files under this app\'s subfolder. Paired devices share the key, or export it below.'
        : '';
      if (on) {
        await s.publishAwayNow();
        if (awaySnaps > 0) await syncAwaySnapshots(awaySnaps);
        await refreshAwayForeign();
      } else awayForeign = 0;
    } catch (e) {
      awayOn = false;
      awayNote = (e as Error).message;
    }
  }

  async function exportAwayKey() {
    awayKeyMsg = '';
    awayKeyText = '';
    awayKeyQr = '';
    const out = await syncAwayKeyExport(awayPass);
    if (!out?.text) {
      awayKeyMsg = 'Could not export. Turn the folder on and try a longer passphrase.';
      return;
    }
    awayKeyText = out.text;
    awayKeyQr = out.qr;
    awayKeyMsg = 'Scan or copy this code on the other device, then import with the same passphrase.';
    await s.publishAwayNow();
  }

  async function importAwayKey() {
    awayKeyMsg = '';
    const ok = await syncAwayKeyImport(awayPass, awayCode.trim());
    awayKeyMsg = ok === 'ok' ? 'Key installed on this device.' : 'Wrong passphrase or code.';
    if (ok === 'ok') {
      await s.publishAwayNow();
      await refreshAwayForeign();
    }
  }

  async function setAwaySnaps(n: number) {
    awaySnaps = n;
    if (awayOn) await syncAwaySnapshots(n);
  }
  async function pairCode() {
    if (pairing) return;
    msg = '';
    pairError = '';
    pairing = true;
    try {
      const host = direct.trim();
      const p = host ? await syncPairAt(host, code) : await syncPair({ code });
      direct = '';
      code = '';
      await s.refreshPeers();
      await now(p.id);
    } catch (e) {
      pairError = (e as Error).message;
    } finally {
      pairing = false;
    }
  }
  const okSvg = (svg: string) => /^(<\?xml[^>]*>\s*)?<svg[\s>]/.test(svg) && !/<script|\son\w+=|href/i.test(svg);
</script>

<div class="fsync">
  {#if offer}
    <div class="card pair">
      {#if pc}<p class="sub">Both on the same Wi-Fi.</p>{/if}
      {#if okSvg(offer.svg)}<div class="qr" role="img" aria-label="Pairing QR code">{@html offer.svg}</div>{/if}
      <ol class="steps">
        <li>Open the other phone's camera</li>
        <li>Point it at the code</li>
        <li>Tap <b>Open in {appName}</b></li>
      </ol>
      <p class="sub">Or type this in {appName} there:</p>
      <p class="digits" aria-label="Code {offer.code.split('').join(' ')}">{#each offer.code.split('') as d, i (i)}<span>{d}</span>{/each}</p>
      {#if left > 0}
        {#if offer.host}<p class="sub">Local address <b>{offer.host}</b></p>{/if}
        <p class="sub">Works once, for {Math.floor(left / 60)}:{String(left % 60).padStart(2, '0')}.</p>
      {:else}
        <p class="sub">This code ran out. <button class="lnk" type="button" onclick={startPairing}>Make a new one</button></p>
      {/if}
      <button class="btn" type="button" onclick={stopPairing}>Cancel</button>
    </div>
  {:else}
    {#if phoneUp}
      {@const u = sync.update?.id === phoneUp.id || sync.update?.id === 'release' ? sync.update : null}
      <div class="card ahead">
        <b>{phoneUp.setup ? 'Update available from your phone' : `${phoneUp.name} has a newer version ${phoneUp.version}`}</b>
        <p class="sub">{phoneUp.setup ? `It comes from ${phoneUp.name} over Wi-Fi. Nothing is downloaded from the internet.` : 'Download the official release from GitHub, check its signature, then open the installer.'}</p>
        {#if u?.step === 'copying'}
          <p class="sub">{u.msg || 'Getting it…'}{u.total ? ` · ${mb(u.got)} of ${mb(u.total)} MB` : ''}</p>
        {:else if phoneUp.setup}
          <button class="btn dark" type="button" disabled={!!sync.busy} onclick={() => s.updateFromPhone(phoneUp.id)}>Update</button>
        {:else}
          <button class="btn dark" type="button" disabled={!!sync.busy} onclick={() => s.downloadRelease(phoneUp.version)}>Download release</button>
        {/if}
        {#if u?.step === 'error' && u.msg}<p class="sub msg" aria-live="polite">{u.msg}</p>{/if}
      </div>
    {/if}
    {#if olderPhone}
      {@const u = sync.update?.id === 'cache' ? sync.update : null}
      <div class="card ahead">
        <b>{olderPhone.name} has an older version</b>
        <p class="sub">Download this version's Android app from GitHub Releases, so {olderPhone.name} can update over Wi-Fi. The file is checked before it is kept.</p>
        <button class="btn dark" type="button" disabled={u?.step === 'copying'} onclick={() => s.saveInstallerForPc()}>{u?.step === 'copying' ? 'Downloading…' : 'Download the phone app'}</button>
        {#if u?.msg}<p class="sub msg" aria-live="polite">{u.msg}</p>{/if}
      </div>
    {/if}
    {#each ahead as p (p.id)}
      {@const must = s.versionState(p) === 'update-me'}
      {@const u = sync.update?.id === p.id ? sync.update : null}
      <div class="card ahead">
        <b>{must ? 'Update to keep syncing' : `${appName} ${p.version} is on ${p.name}`}</b>
        <p class="sub">{p.name} has {p.version}, this phone has {sync.me.version}.</p>
        {#if u?.step === 'copying'}
          <p class="sub">Getting it from {p.name}{u.total ? ` · ${mb(u.got)} of ${mb(u.total)} MB` : '…'}</p>
          <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={u.total ? Math.round((u.got / u.total) * 100) : 0}><i style="width:{u.total ? (u.got / u.total) * 100 : 0}%"></i></div>
        {:else if p.apk}
          <button class="btn dark" type="button" disabled={!!sync.busy} onclick={() => s.updateFromPc(p.id)}>Update from the PC</button>
          {#if u?.msg}<p class="sub msg" aria-live="polite">{u.msg}</p>{/if}
        {:else}
          <p class="sub">Update it the same way you installed this app.</p>
        {/if}
      </div>
    {/each}

    <h3>PAIRED DEVICES</h3>
    <p class="sub note">Paired devices sync quietly whenever they can see each other. No notification is shown.</p>
    <div class="card list">
      {#each sync.peers as p (p.id)}
        <div class="peer">
          <span class="ic" aria-hidden="true">{p.kind === 'phone' || (pc && p.kind !== 'pc') ? '📱' : '🖥'}</span>
          <span class="what"><b>{p.name}</b><small>{status(p)}</small></span>
          {#if !pc}<button class="btn sm" type="button" disabled={!!sync.busy || s.versionState(p) === 'update-me' || s.versionState(p) === 'update-them'} onclick={() => now(p.id)}>Sync now</button>{/if}
          {#if forgetting === p.id}
            <button class="lnk danger" type="button" onclick={() => forget(p.id)}>Unpair</button>
            <button class="lnk danger" type="button" onclick={() => lost(p.id)}>Lost</button>
            <button class="lnk" type="button" onclick={() => (forgetting = '')}>Keep</button>
          {:else}
            <button class="x" type="button" aria-label="Unpair {p.name}" onclick={() => (forgetting = p.id)}>✕</button>
          {/if}
        </div>
      {:else}
        <p class="sub pad">Nothing paired yet.</p>
      {/each}
    </div>
    {#each sync.peers.filter((p) => Math.abs(p.skew ?? 0) >= CLOCK_OFF) as p (p.id)}
      <p class="sub note" role="status">⏰ The clocks here and on {p.name} are {clockGap(p.skew ?? 0)} apart, so things could land on the wrong day. Set both to automatic time.</p>
    {/each}
    {#if sync.peers.some((p) => s.versionState(p) === 'update-them')}<p class="sub note">Sync is paused until the other device updates.</p>{/if}
    {#if sync.undo}
      <div class="card ahead undo">
        <b>Undo the sync with {sync.undo.from}</b>
        <p class="sub">{sync.undo.text}. This is kept on this device for a few minutes, separate from the daily backups.</p>
        <button class="btn dark" type="button" onclick={() => s.undoSync()}>Undo</button>
      </div>
    {/if}
    {#if sync.check}
      <p class="sub note" role="status">The last sync with {sync.check.from} did not match. It was tried again. The note stays on this device.</p>
    {/if}
    {#if msg}<p class="sub msg" aria-live="polite">{msg}</p>{/if}

    {#if tailnetAvailable && tailnetId}
      <details class="card padded tailnet">
        <summary>Tailscale sync (optional)</summary>
        <p class="sub">Pair on Wi-Fi first. On both devices, connect Tailscale and save the other device’s IPv4 address here. The other device must be awake and available. Wi-Fi is still tried first; only Sync now tries Tailscale.</p>
        <label class="sub">Paired device
          <select class="addr" value={tailnetId} onchange={(e) => (tailnetPicked = e.currentTarget.value)} disabled={tailnetBusy}>
            {#each sync.peers as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
          </select>
        </label>
        <form onsubmit={(e) => { e.preventDefault(); void saveTailnet(tailnetInput.trim()); }}>
          <label class="sub">Other device’s Tailscale IPv4
            <input class="addr" type="text" inputmode="decimal" autocomplete="off" spellcheck="false"
              placeholder="100.80.20.4" bind:value={tailnetInput} disabled={tailnetLoaded !== tailnetId || tailnetBusy} />
          </label>
          <div class="row">
            <button class="btn sm dark" type="submit" disabled={!tailnetInput.trim() || tailnetLoaded !== tailnetId || tailnetBusy}>Save address</button>
            {#if tailnetSaved && tailnetLoaded === tailnetId}
              <button class="btn sm" type="button" disabled={tailnetBusy} onclick={() => saveTailnet(null)}>Turn off</button>
              {#if pc}
                <button class="btn sm" type="button" disabled={!!sync.busy || tailnetBusy} onclick={() => now(tailnetId)}>Sync now</button>
              {/if}
            {/if}
          </div>
        </form>
        {#if tailnetMsg}<p class="sub" role="status">{tailnetMsg}</p>{/if}
      </details>
    {/if}

    <h3>ON THIS DEVICE</h3>
    <div class="card list">
      {#each [...sync.history].slice(-8).reverse() as n (`${n.at}-${n.kind}-${n.detail}`)}
        <div class="peer">
          <span class="what"><b>{n.kind === 'fail' ? 'Did not sync' : n.kind === 'ok' ? 'Synced' : 'Checked'}</b><small>{n.detail}</small></span>
        </div>
      {:else}
        <p class="sub pad">No syncs yet. Notes stay on this device.</p>
      {/each}
    </div>

    <label class="card toggle"><span><b>Sync in the background</b><small>On when you have paired devices. No notification, and only with devices you already paired.</small></span><input type="checkbox" checked={sync.background} onchange={(e) => s.setBackground(e.currentTarget.checked)} /></label>
    {#if sync.backgroundNote}<p class="sub note">{sync.backgroundNote}</p>{/if}

    <div class="card padded">
      <label class="toggle bare"
        ><span
          ><b>Away folder (optional)</b><small
            >Optional, off by default. Fuwa locks your data with your sync key, then saves only the locked files in a
            folder you choose. Pick your Fuwa folder once — the same folder works in Focus, Plan, Note and Cards, each
            in its own subfolder. If that is a Google Drive folder, Drive copies those locked files to your other
            devices. Fuwa itself never goes online.</small
          ></span
        ><input type="checkbox" checked={awayOn} onchange={(e) => setAway(e.currentTarget.checked)} /></label
      >
      {#if !onPhone()}
        <div class="row">
          <input
            class="addr"
            type="text"
            autocomplete="off"
            placeholder="Path to your Fuwa folder"
            aria-label="Fuwa folder path"
            bind:value={awayPath}
          />
          <button class="btn sm" type="button" onclick={commitAwayPath}>Use path</button>
        </div>
      {:else}
        <p class="sub addr-show" aria-live="polite">{awayPath ? awayPath : 'No folder picked yet.'}</p>
      {/if}
      <button class="btn sm" type="button" onclick={chooseAwayFolder}>{onPhone() ? 'Pick folder' : 'Choose folder…'}</button>
      {#if awayForeign > 0}
        <p class="sub note" role="status">
          Another device uses a different key: import its key code below.
        </p>
      {/if}
      <label class="toggle bare snap"
        ><span><b>Extra encrypted copies in that folder</b><small>Off by default. Keep the last few sealed backups (up to 5).</small></span
        ><input
          type="checkbox"
          checked={awaySnaps > 0}
          onchange={(e) => setAwaySnaps(e.currentTarget.checked ? 5 : 0)}
        /></label
      >
      <details class="away-key">
        <summary>Away key for a device that is not paired yet</summary>
        <p class="sub">Export on a device that already has the folder on, import on the new one. The raw key never touches the folder.</p>
        <input class="addr" type="password" autocomplete="off" placeholder="Passphrase" aria-label="Away key passphrase" bind:value={awayPass} />
        <button class="btn sm" type="button" onclick={exportAwayKey}>Export code</button>
        <button class="btn sm" type="button" onclick={importAwayKey}>Import code</button>
        <textarea class="addr" rows="3" placeholder="Paste export code here" aria-label="Away key export code" bind:value={awayCode}></textarea>
        {#if awayKeyText}<textarea class="addr" rows="2" readonly aria-label="Exported away key">{awayKeyText}</textarea>{/if}
        {#if awayKeyQr && okSvg(awayKeyQr)}<div class="qr" role="img" aria-label="Away key QR code">{@html awayKeyQr}</div>{/if}
        {#if awayKeyMsg}<p class="sub">{awayKeyMsg}</p>{/if}
      </details>
      {#if awayNote}<p class="sub">{awayNote}</p>{/if}
    </div>

    {#if !pc}
      <label class="card toggle"><span><b>Sync on this Wi-Fi</b><small>When you open the app, and every few minutes</small></span><input type="checkbox" checked={sync.auto} onchange={(e) => s.setAuto(e.currentTarget.checked)} /></label>
      {#if olderPc}
        {@const u = sync.update?.id === 'cache' ? sync.update : null}
        <div class="card ahead">
          <b>Save the PC installer</b>
          <p class="sub">Downloads the official Windows installer for this version from GitHub Releases onto this phone, so {olderPc.name} can update over Wi-Fi.</p>
          <button class="btn dark" type="button" disabled={u?.step === 'copying'} onclick={() => s.saveInstallerForPc()}>{u?.step === 'copying' ? 'Downloading…' : 'Download the installer'}</button>
          {#if u?.msg}<p class="sub msg" aria-live="polite">{u.msg}</p>{/if}
        </div>
      {/if}
    {/if}

    <h3>PAIR A NEW DEVICE</h3>
    <p class="sub note">Pair a new phone once. It receives this app's data and the devices you already trust. Other Fuwa apps on this computer use that same pairing.</p>
    <div class="card padded">
      <div class="row">
        <button class="btn dark" type="button" onclick={startPairing}>Show a code</button>
        {#if !pc}<button class="btn" type="button" onclick={scan}>Scan a code</button>{/if}
      </div>
      {#if offerMsg}<p class="sub msg">{offerMsg}</p>{/if}
      {#if !pc}
        <form class="row" onsubmit={(e) => { e.preventDefault(); if (code.length === 6) pairCode(); }}>
          <input class="code" type="text" inputmode="numeric" autocomplete="one-time-code" maxlength="6" placeholder="000000" aria-label="6-digit code" bind:value={code} oninput={() => (code = code.replace(/\D/g, '').slice(0, 6))} />
          <button class="btn" type="submit" disabled={code.length !== 6 || pairing}>{pairing ? 'Check the other device…' : 'Pair'}</button>
        </form>
      {/if}
    </div>
    {#if pairError}<p class="sub msg" role="alert">{pairError}</p>{/if}
    <h3>DIRECT ADDRESS</h3>
    {#if !pc}
      <p class="sub note">If Wi-Fi discovery fails, keep the six digits above and enter the local address shown with the code.</p>
    {/if}
    <p class="sub note">For a paired device on Wi-Fi, a hotspot or USB, enter its local address without a code to save it for the next sync.</p>
    <form class="card padded" onsubmit={(e) => { e.preventDefault(); useDirect(); }}>
      <input class="addr" type="text" inputmode="decimal" autocomplete="off" placeholder="192.168.43.1" aria-label="Local address" bind:value={direct} />
      <button class="btn dark" type="submit" disabled={!direct.trim() || pairing || (code.length > 0 && code.length < 6)}>{code.length === 6 ? 'Pair at this address' : 'Save address'}</button>
    </form>
    {#if what}<p class="sub note">{what}</p>{/if}
  {/if}
</div>

<style>
  .fsync { display: flex; flex-direction: column; gap: 8px; }
  h3 { margin: 10px 4px 0; font-size: 11px; font-weight: 800; letter-spacing: 1px; color: var(--soft, #6e6878); }
  .card { background: var(--card-solid, var(--card, #fbf8f4)); border-radius: 16px; }
  .padded, .ahead { padding: 14px; display: flex; flex-direction: column; gap: 10px; }
  .list { overflow: hidden; }
  .peer { display: flex; align-items: center; gap: 10px; min-height: 56px; padding: 0 12px 0 14px; border-top: 1px solid var(--rule, #ede8ef); }
  .peer:first-child { border-top: 0; }
  .ic { font-size: 18px; }
  .what { flex: 1; display: flex; flex-direction: column; min-width: 0; }
  .what b { font-size: 15px; }
  .what small, .toggle small { font-size: 12px; color: var(--soft, #6e6878); }
  .sub { margin: 0; font-size: 13px; color: var(--soft, #6e6878); }
  .pad { padding: 16px 14px; }
  .note { padding: 0 4px; }
  .msg { padding: 0 4px; color: var(--ink, #3b3744); }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .btn { height: 44px; padding: 0 16px; border-radius: 14px; border: 0; background: var(--bg, #f4f0eb); color: var(--ink, #3b3744); font: inherit; font-size: 14px; font-weight: 700; cursor: pointer; }
  .btn.sm { height: 36px; padding: 0 12px; font-size: 13px; }
  .btn.dark { background: var(--ink, #3b3744); color: var(--card-solid, var(--card, #fbf8f4)); }
  .btn:disabled { opacity: 0.5; cursor: default; }
  .lnk { border: 0; background: none; font: inherit; font-size: 13px; font-weight: 800; color: var(--ink, #3b3744); cursor: pointer; padding: 6px; }
  .lnk.danger { color: var(--danger, #c0392b); }
  .x { width: 32px; height: 32px; border-radius: 50%; border: 0; background: var(--bg, #f4f0eb); font-size: 12px; color: var(--soft, #6e6878); cursor: pointer; }
  .toggle { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 12px 14px; cursor: pointer; }
  .toggle span { display: flex; flex-direction: column; }
  .toggle input { width: 22px; height: 22px; accent-color: var(--ink, #3b3744); }
  .code { flex: 1; min-width: 0; height: 44px; border: 0; border-radius: 14px; background: var(--bg, #f4f0eb); padding: 0 14px; font: inherit; font-size: 18px; letter-spacing: 4px; color: var(--ink, #3b3744); }
  .addr { width: 100%; box-sizing: border-box; height: 44px; border: 0; border-radius: 14px; background: var(--bg, #f4f0eb); padding: 0 14px; font: inherit; font-size: 15px; color: var(--ink, #3b3744); }
  .tailnet summary { cursor: pointer; font-weight: 750; }
  .tailnet label, .tailnet form { display: grid; gap: 5px; }
  .toggle.bare { padding: 0; }
  .pair { padding: 16px; display: grid; justify-items: center; gap: 10px; text-align: center; }
  .qr { width: 220px; max-width: 70vw; background: #fff; border-radius: 14px; padding: 10px; }
  .qr :global(svg) { width: 100%; height: auto; display: block; }
  .steps { text-align: left; margin: 0; padding-left: 1.3em; line-height: 1.7; font-size: 14px; }
  .digits { display: flex; gap: 6px; margin: 0; }
  .digits span { width: 34px; height: 44px; display: grid; place-items: center; border-radius: 10px; background: var(--bg, #f4f0eb); font-size: 1.4rem; font-weight: 800; font-variant-numeric: tabular-nums; }
  .bar { height: 6px; border-radius: 3px; background: var(--rule, #ede8ef); overflow: hidden; }
  .bar i { display: block; height: 100%; background: var(--ink, #3b3744); }
</style>
