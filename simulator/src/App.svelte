<script>
  import { onMount } from 'svelte'
  import { invoke } from '@tauri-apps/api/core'
  import { listen } from '@tauri-apps/api/event'
  import { World, LAYOUT } from './physics.js'
  import { draw, label } from './render.js'

  let canvas
  let drivers = $state([])
  let driverId = $state('')
  let snapshot = $state(null)
  let link = $state(null)
  let comPorts = $state([])
  let comPort = $state('')
  let amount = $state(250)
  let unit = $state('g')
  let traffic = $state([])
  let showHex = $state(false)
  let paused = $state(false)
  let message = $state('')
  let copied = $state('')

  const driver = $derived(drivers.find((d) => d.id === driverId))
  const world = new World(15)
  const dark = window.matchMedia('(prefers-color-scheme: dark)')

  const presets = [
    [100, 'g'],
    [250, 'g'],
    [500, 'g'],
    [1, 'kg'],
    [2.5, 'kg'],
    [5, 'kg']
  ]

  function say(text) {
    message = text
    setTimeout(() => {
      if (message === text) message = ''
    }, 4000)
  }

  function addObject(value = amount, u = unit) {
    const kg = u === 'g' ? value / 1000 : value
    if (!(kg > 0)) return say('The weight must be above zero')
    world.add(kg)
  }

  async function selectDriver(id) {
    snapshot = await invoke('select_driver', { id })
    driverId = id
    world.setCapacity(driver?.simulation?.capacity_kg ?? 15)
  }

  async function loadDriverFile(e) {
    const file = e.currentTarget.files?.[0]
    e.currentTarget.value = ''
    if (!file) return
    try {
      snapshot = await invoke('load_driver', { json: await file.text() })
      drivers = await invoke('drivers')
      driverId = snapshot.driverId
      world.setCapacity(driver?.simulation?.capacity_kg ?? 15)
      say(`Loaded ${snapshot.driverId}`)
    } catch (err) {
      say(String(err))
    }
  }

  async function press(cmd) {
    try {
      snapshot = await invoke(cmd)
    } catch (err) {
      say(String(err))
    }
  }

  async function openCom() {
    try {
      link = await invoke('open_com', { name: comPort })
    } catch (err) {
      say(String(err))
    }
  }

  async function copy(text) {
    await navigator.clipboard.writeText(text)
    copied = text
    setTimeout(() => (copied = ''), 1500)
  }

  function addTraffic(t) {
    if (paused) return
    const last = traffic[0]
    if (last && last.dir === t.dir && last.hex === t.hex) {
      last.count += 1
      last.at = Date.now()
      traffic = traffic
      return
    }
    traffic = [{ ...t, count: 1, at: Date.now() }, ...traffic].slice(0, 300)
  }

  onMount(() => {
    const ctx = canvas.getContext('2d')
    const dpr = window.devicePixelRatio || 1
    canvas.width = LAYOUT.width * dpr
    canvas.height = LAYOUT.height * dpr
    ctx.scale(dpr, dpr)

    const point = (e) => {
      const r = canvas.getBoundingClientRect()
      return [((e.clientX - r.left) / r.width) * LAYOUT.width, ((e.clientY - r.top) / r.height) * LAYOUT.height]
    }
    let held = null
    canvas.addEventListener('pointerdown', (e) => {
      const [x, y] = point(e)
      held = world.hit(x, y)
      if (held) {
        world.grab(held, x, y)
        canvas.setPointerCapture(e.pointerId)
      }
    })
    canvas.addEventListener('pointermove', (e) => {
      const [x, y] = point(e)
      if (held) world.drag(held, x, y)
      canvas.style.cursor = held ? 'grabbing' : world.hit(x, y) ? 'grab' : 'default'
    })
    const drop = () => {
      if (held) world.release(held)
      held = null
    }
    canvas.addEventListener('pointerup', drop)
    canvas.addEventListener('pointercancel', drop)
    canvas.addEventListener('dblclick', (e) => {
      const o = world.hit(...point(e))
      if (o) world.remove(o)
    })

    // The physics runs here; the load cell is reported to the scale when it changes.
    let last = performance.now()
    let sent = { kg: NaN, stable: null, at: 0 }
    let inFlight = false
    let frame
    const tick = (now) => {
      const dt = Math.min(0.05, (now - last) / 1000)
      last = now
      const sub = 4
      for (let i = 0; i < sub; i++) world.step(dt / sub)
      const step = snapshot?.stepKg ?? 0.001
      const kg = world.measured()
      const stable = world.stable(step)
      if (!inFlight && (Math.abs(kg - sent.kg) >= step / 4 || stable !== sent.stable || now - sent.at > 500)) {
        inFlight = true
        sent = { kg, stable, at: now }
        invoke('set_load', { grossKg: kg, stable })
          .then((s) => (snapshot = s))
          .finally(() => (inFlight = false))
      }
      draw(ctx, world, { snapshot, driver, dark: dark.matches })
      frame = requestAnimationFrame(tick)
    }
    frame = requestAnimationFrame(tick)

    const unlisten = []
    ;(async () => {
      drivers = await invoke('drivers')
      snapshot = await invoke('current')
      driverId = snapshot.driverId
      world.setCapacity(driver?.simulation?.capacity_kg ?? 15)
      link = await invoke('link_info')
      if (link.kind === 'com') {
        comPorts = await invoke('com_ports')
        comPort = comPorts[0] ?? ''
      }
      unlisten.push(await listen('sim://traffic', (e) => addTraffic(e.payload)))
      unlisten.push(await listen('sim://state', (e) => (snapshot = e.payload)))
      unlisten.push(await listen('sim://error', (e) => say(`Port: ${e.payload}`)))
    })()

    return () => {
      cancelAnimationFrame(frame)
      unlisten.forEach((u) => u())
    }
  })
</script>

<main>
  <section class="stage">
    <canvas bind:this={canvas} style="aspect-ratio: {LAYOUT.width} / {LAYOUT.height}"></canvas>
    <div class="add">
      <span>New box</span>
      {#each presets as [v, u]}
        <button onclick={() => addObject(v, u)}>{v} {u}</button>
      {/each}
      <input type="number" min="0" step="any" bind:value={amount} aria-label="Weight" />
      <select bind:value={unit} aria-label="Unit">
        <option value="g">g</option>
        <option value="kg">kg</option>
      </select>
      <button class="primary" onclick={() => addObject()}>Add</button>
    </div>
  </section>

  <aside>
    <section>
      <h2>Driver</h2>
      <select value={driverId} onchange={(e) => selectDriver(e.currentTarget.value)}>
        {#each drivers as d (d.id)}
          <option value={d.id}>{d.name}</option>
        {/each}
      </select>
      {#if driver}
        <p class="muted">{driver.description ?? ''}</p>
        <p class="muted">
          <code>{driver.id}</code> v{driver.version} ·
          {driver.connection.baud_rate} {driver.connection.data_bits}{driver.connection.parity[0].toUpperCase()}{driver.connection.stop_bits} ·
          {driver.reading.mode === 'poll' ? 'answers when asked' : 'sends on its own'}
        </p>
      {/if}
      <label class="file">
        Try a driver file…
        <input type="file" accept=".json,application/json" onchange={loadDriverFile} />
      </label>
    </section>

    <section>
      <h2>Port</h2>
      {#if link?.kind === 'pty'}
        {#if link.error}
          <p class="error">{link.error}</p>
        {:else}
          <p class="muted">Open this path from your app, as any serial port:</p>
          {#each [link.alias, link.path].filter(Boolean) as p}
            <button class="path" onclick={() => copy(p)} title="Copy">{p}<span>{copied === p ? 'copied' : 'copy'}</span></button>
          {/each}
          <p class="muted small">A pseudo-terminal: baud rate and parity are accepted and ignored.</p>
        {/if}
      {:else if link?.kind === 'com'}
        {#if link.path}
          <p>Open {link.path}.</p>
        {:else}
          <p class="muted">Windows needs a virtual null-modem pair (com0com). Pick one end here; your app opens the other.</p>
          <div class="row">
            <select bind:value={comPort}>
              {#each comPorts as p}<option value={p}>{p}</option>{/each}
            </select>
            <button onclick={openCom} disabled={!comPort}>Open</button>
          </div>
        {/if}
      {/if}
    </section>

    <section>
      <h2>Scale</h2>
      <div class="row">
        <button onclick={() => press('tare')}>Tare</button>
        <button onclick={() => press('zero')}>Zero</button>
      </div>
      {#if snapshot}
        <p class="muted small">
          Load cell {label(Math.max(0, snapshot.grossKg))}{snapshot.grossKg < 0 ? ' (−)' : ''} ·
          tare {label(snapshot.tareKg)} · division {+(snapshot.stepKg * 1000).toFixed(3)} g
        </p>
      {/if}
    </section>

    <section class="traffic">
      <div class="row between">
        <h2>Traffic</h2>
        <div class="row">
          <button class="small" onclick={() => (showHex = !showHex)}>{showHex ? 'Text' : 'Hex'}</button>
          <button class="small" onclick={() => (paused = !paused)}>{paused ? 'Resume' : 'Pause'}</button>
          <button class="small" onclick={() => (traffic = [])}>Clear</button>
        </div>
      </div>
      <ol>
        {#each traffic as t}
          <li class={t.dir}>
            <span class="dir">{t.dir === 'in' ? '→ scale' : '← scale'}</span>
            <code>{showHex ? t.hex : t.text}</code>
            {#if t.count > 1}<span class="count">×{t.count}</span>{/if}
          </li>
        {:else}
          <li class="muted">Nothing yet. Connect your app to the port.</li>
        {/each}
      </ol>
    </section>

    {#if message}<p class="message">{message}</p>{/if}
    <p class="muted small">Test tool, not production code.</p>
  </aside>
</main>

<style>
  main {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 340px;
    gap: 20px;
    padding: 20px;
    height: 100vh;
    box-sizing: border-box;
  }
  .stage {
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    gap: 12px;
    min-height: 0;
  }
  canvas {
    width: 100%;
    max-height: 100%;
    align-self: center;
    justify-self: center;
    touch-action: none;
    border-radius: 12px;
    background: var(--stage);
  }
  .add {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  .add input {
    width: 90px;
  }
  aside {
    display: flex;
    flex-direction: column;
    gap: 18px;
    overflow: auto;
    min-height: 0;
  }
  h2 {
    font-size: 0.8rem;
    margin: 0 0 8px;
    opacity: 0.6;
    font-weight: 600;
  }
  section > select {
    width: 100%;
  }
  p {
    margin: 6px 0 0;
  }
  .muted {
    opacity: 0.7;
  }
  .small {
    font-size: 0.8rem;
  }
  .error,
  .message {
    color: #c2410c;
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .between {
    justify-content: space-between;
  }
  .path {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    margin-top: 6px;
    font-family: ui-monospace, Menlo, monospace;
    font-size: 0.85rem;
    text-align: left;
  }
  .path span {
    opacity: 0.5;
    font-family: Inter, system-ui, sans-serif;
  }
  .file {
    display: inline-block;
    margin-top: 10px;
    font-size: 0.85rem;
    text-decoration: underline;
    cursor: pointer;
  }
  .file input {
    display: none;
  }
  .traffic {
    flex: 1;
    min-height: 160px;
    display: flex;
    flex-direction: column;
  }
  .traffic ol {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow: auto;
    flex: 1;
    font-size: 0.8rem;
  }
  .traffic li {
    display: flex;
    gap: 8px;
    padding: 3px 0;
    border-bottom: 1px solid var(--line);
  }
  .traffic .dir {
    flex: none;
    width: 58px;
    opacity: 0.6;
  }
  .traffic li.in .dir {
    color: #2563eb;
    opacity: 1;
  }
  .traffic code {
    word-break: break-all;
  }
  .count {
    margin-left: auto;
    opacity: 0.5;
  }
  button.small {
    padding: 0.15em 0.6em;
    font-size: 0.8rem;
  }
</style>
