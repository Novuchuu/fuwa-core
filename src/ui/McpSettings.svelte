<script lang="ts">
  import { onMount } from 'svelte';
  import { claudeConfig, claudeStdioConfig, cursorConfig, type McpStatus } from '../mcp';
  import { copyText, mcpDisable, mcpLog, mcpSet, mcpStatus, onDesktopApp, onPhone, type McpLogEntry } from '../native';

  /*
   * Settings → Experimental. The local MCP server is off until the switch is on, and each app's tools
   * stay off until they're checked. The address in the copied config is 127.0.0.1.
   */
  let st = $state<McpStatus | null>(null);
  let missing = $state(false);
  let log = $state<McpLogEntry[]>([]);
  let copied = $state('');

  async function refresh() {
    st = await mcpStatus();
    missing = onDesktopApp() && !st;
    log = st?.enabled ? await mcpLog() : [];
  }
  onMount(() => {
    if (!onPhone()) refresh();
  });

  const port = $derived(st?.port ?? 0);
  const token = $derived(st?.token ?? '');
  const toolsFor = (app: string) => st?.catalog.filter((t) => t.app === app) ?? [];
  const picked = (app: string, name: string) => !!st?.apps.find((a) => a.id === app)?.tools.includes(name);

  async function master(on: boolean) {
    const next = await mcpSet({ enabled: on });
    if (next) st = next;
    log = next?.enabled ? await mcpLog() : [];
  }
  async function tool(app: string, name: string, on: boolean) {
    const have = new Set(st?.apps.find((a) => a.id === app)?.tools ?? []);
    if (on) have.add(name);
    else have.delete(name);
    const tools = [...have];
    const next = await mcpSet({ apps: { [app]: { enabled: tools.length > 0, tools } } });
    if (next) st = next;
  }
  async function off() {
    st = await mcpDisable();
    log = [];
  }
  async function copy(label: string, text: string | null) {
    if (!text) return;
    await copyText(text);
    copied = label;
  }
  const when = (ms: number) => new Date(ms).toLocaleString([], { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
</script>

<section class="fmcp">
  <h3>EXPERIMENTAL</h3>
  {#if onPhone()}
    <p class="sub">The local MCP server is for the desktop app. It isn't on the phone.</p>
  {:else if missing}
    <div class="card padded">
      <b>Local MCP server</b>
      <p class="sub">Experimental, and off unless you turn it on. This build doesn't have the MCP commands yet.</p>
    </div>
  {:else}
    <label class="card toggle">
      <span><b>Local MCP server</b><small>Experimental. Off unless you turn this on. Listens on this computer only, at 127.0.0.1. Your data goes to the AI app you connect, and nowhere else.</small></span>
      <input type="checkbox" checked={!!st?.enabled} onchange={(e) => master(e.currentTarget.checked)} />
    </label>
    {#if st && st.enabled}
      <p class="sub">{st.running ? `Listening on 127.0.0.1:${st.port}` : 'Turned on. It listens while a Fuwa app is open.'}</p>
      {#each st.apps as app (app.id)}
        <div class="card padded">
          <b>{app.name}</b>
          {#each toolsFor(app.id) as t (t.name)}
            <label class="tool"><input type="checkbox" checked={picked(app.id, t.name)} onchange={(e) => tool(app.id, t.name, e.currentTarget.checked)} />{t.label}</label>
          {/each}
        </div>
      {/each}
      <div class="card padded">
        <b>Connect an AI app</b>
        <p class="sub">Copy one of these into that app's MCP settings. The token is for this computer only.</p>
        <div class="row">
          <button class="btn" type="button" onclick={() => copy('Cursor', cursorConfig(port, token))}>Copy Cursor config</button>
          <button class="btn" type="button" onclick={() => copy('Claude', claudeConfig(port, token))}>Copy Claude config</button>
          <button class="btn" type="button" onclick={() => copy('Claude app', claudeStdioConfig())}>Copy Claude stdio config</button>
        </div>
        {#if copied}<p class="sub">Copied the {copied} config.</p>{/if}
      </div>
      <div class="card padded">
        <b>Recent calls</b>
        {#if log.length}
          <ul class="log">
            {#each log.slice().reverse().slice(0, 40) as row, i (`${row.at}-${i}`)}
              <li>{when(row.at)} · {row.tool} · {row.ok ? 'read' : 'refused'}{row.note ? ` · ${row.note}` : ''}</li>
            {/each}
          </ul>
        {:else}
          <p class="sub">No tool calls yet.</p>
        {/if}
        <button class="btn" type="button" onclick={off}>Turn off</button>
      </div>
    {/if}
  {/if}
</section>

<style>
  .fmcp { display: flex; flex-direction: column; gap: 8px; }
  h3 { margin: 18px 4px 0; font-size: 11px; font-weight: 800; letter-spacing: 1px; color: var(--soft, #6e6878); }
  .card { background: var(--card-solid, var(--card, #fbf8f4)); border-radius: 16px; }
  .padded { padding: 14px; display: flex; flex-direction: column; gap: 8px; }
  .sub { margin: 0; font-size: 13px; color: var(--soft, #6e6878); }
  .toggle { display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 12px 14px; cursor: pointer; }
  .toggle span { display: flex; flex-direction: column; gap: 4px; }
  .toggle small { font-size: 12px; color: var(--soft, #6e6878); }
  .toggle input, .tool input { width: 22px; height: 22px; accent-color: var(--ink, #3b3744); }
  .tool { display: flex; align-items: center; gap: 8px; font-size: 14px; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .btn { height: 40px; padding: 0 14px; border-radius: 14px; border: 0; background: var(--bg, #f4f0eb); color: var(--ink, #3b3744); font: inherit; font-size: 13px; font-weight: 700; cursor: pointer; }
  .log { margin: 0; padding-left: 1.1em; font-size: 13px; color: var(--soft, #6e6878); }
</style>
