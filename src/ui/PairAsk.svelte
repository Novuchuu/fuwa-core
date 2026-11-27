<script lang="ts">
  import { syncReadLink, syncPair } from '../native';
  import type { Sync } from '../sync.svelte';

  /*
   * The pairing questions, over whichever screen is open. Put one at the top of the app.
   * - A device showing its code: "Pair with <phone>?" when the other device has the right code.
   * - A phone the camera opened with a pairing link: "Pair with <device>?", then waiting, then paired.
   */
  let { s, link = $bindable('') }: { s: Sync; link?: string } = $props();
  const sync = $derived(s.sync);

  let otherName = $state('');
  let step = $state<'ask' | 'wait' | 'done' | 'fail'>('ask');
  let msg = $state('');

  $effect(() => {
    if (!link) return;
    step = 'ask';
    msg = '';
    syncReadLink(link).then((r) => {
      if (r) otherName = r.name;
      else link = '';
    });
  });

  async function pair() {
    step = 'wait';
    try {
      const p = await syncPair({ link });
      otherName = p.name;
      step = 'done';
      await s.refreshPeers();
      s.syncWith(p.id).catch(() => {});
    } catch (e) {
      msg = (e as Error).message;
      step = 'fail';
    }
  }
  const close = () => (link = '');
</script>

{#if sync.ask}
  <div class="back" role="presentation">
    <div class="box" role="alertdialog" aria-modal="true" aria-labelledby="pairQ">
      <b id="pairQ">Pair with {sync.ask.name}?</b>
      <p>It will sync with this device on the same Wi-Fi.</p>
      <button class="btn dark" type="button" onclick={() => s.answerPair(true)}>Pair</button>
      <button class="btn" type="button" onclick={() => s.answerPair(false)}>Not now</button>
    </div>
  </div>
{:else if link && otherName}
  <div class="back" role="presentation">
    <div class="box" role="alertdialog" aria-modal="true" aria-labelledby="pairL">
      {#if step === 'ask'}
        <b id="pairL">Pair with {otherName}?</b>
        <p>Both on the same Wi-Fi.</p>
        <button class="btn dark" type="button" onclick={pair}>Pair</button>
        <button class="btn" type="button" onclick={close}>Not now</button>
      {:else if step === 'wait'}
        <b id="pairL">Say yes on {otherName}</b>
        <p>Waiting for it…</p>
      {:else if step === 'done'}
        <b id="pairL">Paired with {otherName}</b>
        <p>They'll keep each other up to date.</p>
        <button class="btn dark" type="button" onclick={close}>Done</button>
      {:else}
        <b id="pairL">Didn't pair</b>
        <p>{msg}</p>
        <button class="btn" type="button" onclick={close}>Close</button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .back { position: fixed; inset: 0; z-index: 70; display: grid; place-items: center; padding: 24px; background: rgba(59, 55, 68, 0.35); }
  .box { width: min(340px, 100%); display: flex; flex-direction: column; gap: 10px; padding: 20px; border-radius: 22px; background: var(--card-solid, var(--card, #fbf8f4)); box-shadow: 0 10px 30px rgba(59, 55, 68, 0.2); }
  b { font-size: 18px; font-weight: 800; }
  p { margin: 0 0 4px; font-size: 14px; color: var(--soft, #6e6878); }
  .btn { height: 48px; border-radius: 14px; border: 0; background: var(--bg, #f4f0eb); color: var(--ink, #3b3744); font: inherit; font-size: 15px; font-weight: 700; cursor: pointer; }
  .btn.dark { background: var(--ink, #3b3744); color: var(--card-solid, var(--card, #fbf8f4)); }
</style>
