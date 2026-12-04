<script>
  import { onMount } from 'svelte'
  import {
    listPorts, listDrivers, identify, connect, disconnect, status,
    tare, zero, onReading, onStatus, isUsable
  } from 'tauri-plugin-weighing-scale'

  let ports = $state([])
  let drivers = $state([])
  let port = $state('')
  let driverId = $state('')
  let connected = $state(null)
  let reading = $state(null)
  let log = $state([])
  let busy = $state(false)
  let custom = $state('')

  const driver = $derived(drivers.find((d) => d.id === (connected?.driverId ?? driverId)))

  function note(text) {
    log = [`${new Date().toLocaleTimeString()}  ${text}`, ...log].slice(0, 40)
  }

  async function refresh() {
    ports = await listPorts()
    if (!port && ports.length) port = ports[0].name
  }

  // Ports the system doesn't list, like the simulator's pseudo-terminal.
  function useCustom() {
    const p = custom.trim()
    if (!p) return
    if (!ports.some((x) => x.name === p)) ports = [...ports, { name: p, kind: 'unknown' }]
    port = p
    custom = ''
  }

  async function run(label, fn) {
    busy = true
    try {
      await fn()
    } catch (e) {
      note(`${label}: ${e}`)
    } finally {
      busy = false
    }
  }

  const find = () => run('identify', async () => {
    note('Looking for scales on the USB ports…')
    const found = await identify(port ? { ports: [port] } : {})
    if (!found.length) return note('No scale recognised.')
    for (const f of found) note(`${f.port}: ${f.driverName} (${f.driverId} v${f.driverVersion})`)
    port = found[0].port
    driverId = found[0].driverId
  })

  const start = () => run('connect', async () => {
    connected = await connect(port, driverId)
    note(`Connecting ${port} with ${driverId}`)
  })

  const stop = () => run('disconnect', async () => {
    await disconnect(connected.port)
    note(`Disconnected ${connected.port}`)
    connected = null
    reading = null
  })

  onMount(() => {
    const unlisten = []
    ;(async () => {
      drivers = await listDrivers()
      if (drivers.length) driverId = drivers[0].id
      await refresh()
      const current = await status()
      if (current.length) {
        connected = current[0]
        reading = current[0].lastReading
      }
      unlisten.push(await onReading((e) => { if (e.port === connected?.port) reading = e.reading }))
      unlisten.push(await onStatus((s) => {
        if (s.port !== connected?.port) return
        connected = s
        note(`${s.port}: ${s.state}${s.error ? ' — ' + s.error : ''}`)
      }))
    })()
    return () => unlisten.forEach((u) => u())
  })

  function shown(r) {
    if (!r?.weight) return '—'
    return `${r.weight.value.toFixed(r.weight.decimals)} ${r.weight.unit}`
  }
</script>

<main>
  <header>
    <h1>Weighing scale</h1>
    <p>Example for <code>tauri-plugin-weighing-scale</code>. Try it with a real scale or with the simulator.</p>
  </header>

  <section class="setup">
    <label>
      Port
      <select bind:value={port} disabled={!!connected}>
        {#each ports as p (p.name)}
          <option value={p.name}>{p.name}{p.vid ? ` (${p.vid}:${p.pid})` : ''}{p.product ? ` — ${p.product}` : ''}</option>
        {/each}
      </select>
    </label>
    <button onclick={refresh} disabled={busy || !!connected}>Refresh</button>
    <label>
      Other port
      <input
        bind:value={custom}
        placeholder="/tmp/weighing-scale-simulator"
        disabled={!!connected}
        onkeydown={(e) => e.key === 'Enter' && useCustom()}
      />
    </label>
    <button onclick={useCustom} disabled={!custom.trim() || !!connected}>Use</button>
    <label>
      Driver
      <select bind:value={driverId} disabled={!!connected}>
        {#each drivers as d (d.id)}
          <option value={d.id}>{d.name}</option>
        {/each}
      </select>
    </label>
    <button onclick={find} disabled={busy || !!connected}>Recognise</button>
    {#if connected}
      <button onclick={stop} disabled={busy}>Disconnect</button>
    {:else}
      <button class="primary" onclick={start} disabled={busy || !port || !driverId}>Connect</button>
    {/if}
  </section>

  <section class="display" class:usable={isUsable(reading)}>
    <div class="weight">{shown(reading)}</div>
    <div class="flags">
      <span class:on={reading?.stable}>stable</span>
      <span class:on={reading && !reading.stable}>in motion</span>
      <span class:on={reading?.net}>net</span>
      <span class:on={reading?.zero}>zero</span>
      <span class:on={reading?.negative}>negative</span>
      <span class:on={reading?.overload}>overload</span>
    </div>
    <div class="meta">
      {connected ? `${connected.port} · ${connected.state}` : 'not connected'}
      {#if reading}· <code>{reading.raw}</code>{/if}
    </div>
    <div class="actions">
      <button onclick={() => run('tare', () => tare(connected.port))} disabled={!connected || !driver?.commands?.tare?.length}>Tare</button>
      <button onclick={() => run('zero', () => zero(connected.port))} disabled={!connected || !driver?.commands?.zero?.length}>Zero</button>
    </div>
  </section>

  {#if driver}
    <section class="driver">
      <strong>{driver.name}</strong> · v{driver.version}
      {#if driver.description}<p>{driver.description}</p>{/if}
      <p>
        {driver.connection.baud_rate} baud, {driver.connection.data_bits}{driver.connection.parity[0].toUpperCase()}{driver.connection.stop_bits},
        {driver.reading.mode === 'poll' ? 'asks for each reading' : 'the scale sends on its own'}
      </p>
    </section>
  {/if}

  <section class="log">
    {#each log as line}<div>{line}</div>{/each}
  </section>
</main>

<style>
  main {
    max-width: 760px;
    margin: 0 auto;
    padding: 28px 24px;
    display: grid;
    gap: 20px;
  }
  h1 {
    margin: 0;
    font-size: 1.4rem;
  }
  header p {
    margin: 4px 0 0;
    opacity: 0.7;
  }
  .setup {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: end;
  }
  label {
    display: grid;
    gap: 4px;
    font-size: 0.85rem;
  }
  .display {
    border: 1px solid #c9c9c4;
    border-radius: 10px;
    padding: 22px;
    display: grid;
    gap: 12px;
  }
  .display.usable {
    border-color: #2f7d4f;
  }
  .weight {
    font-family: ui-monospace, 'SF Mono', Menlo, monospace;
    font-size: 3.4rem;
    line-height: 1;
    font-variant-numeric: tabular-nums;
  }
  .flags {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .flags span {
    font-size: 0.8rem;
    padding: 2px 8px;
    border-radius: 99px;
    border: 1px solid currentColor;
    opacity: 0.3;
  }
  .flags span.on {
    opacity: 1;
  }
  .meta {
    font-size: 0.85rem;
    opacity: 0.7;
  }
  .actions {
    display: flex;
    gap: 8px;
  }
  .driver p {
    margin: 4px 0 0;
    font-size: 0.9rem;
    opacity: 0.8;
  }
  .log {
    font-family: ui-monospace, Menlo, monospace;
    font-size: 0.8rem;
    opacity: 0.75;
    max-height: 180px;
    overflow: auto;
  }
</style>
