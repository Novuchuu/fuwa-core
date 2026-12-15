<script lang="ts">
  import { hubCommandsEnabled, hubSetCommandsEnabled, onDesktopApp } from '../native';

  let on = $state(true);
  let note = $state('');
  let missing = $state(false);

  async function load(): Promise<void> {
    if (!onDesktopApp()) {
      missing = true;
      return;
    }
    try {
      on = await hubCommandsEnabled();
      missing = false;
    } catch {
      missing = true;
      return;
    }
    note = on ? 'Fuwa Hub can add and edit items through a local inbox folder. Nothing leaves this device.' : 'Hub commands are ignored until you turn this back on.';
  }

  async function toggle(): Promise<void> {
    const next = !on;
    const r = await hubSetCommandsEnabled(next);
    if (r === 'missing') {
      missing = true;
      return;
    }
    on = next;
    note = on ? 'Fuwa Hub can add and edit items through a local inbox folder. Nothing leaves this device.' : 'Hub commands are ignored until you turn this back on.';
  }

  $effect(() => {
    void load();
  });
</script>

<section class="fhub">
  <h3>Hub commands</h3>
  {#if missing}
    <p class="sub">This build does not have Hub inbox commands yet.</p>
  {:else}
    <label class="row">
      <span>Allow Fuwa Hub to change data</span>
      <input type="checkbox" checked={on} onchange={toggle} />
    </label>
    <p class="sub">{note}</p>
  {/if}
</section>

<style>
  .fhub { display: flex; flex-direction: column; gap: 8px; }
  .sub { margin: 0; font-size: 13px; opacity: 0.85; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-weight: 600; }
</style>