// Draws the simulated scale. Test tool, not production code.
import { LAYOUT } from './physics.js'

function roundRect(ctx, x, y, w, h, r) {
  ctx.beginPath()
  ctx.moveTo(x + r, y)
  ctx.arcTo(x + w, y, x + w, y + h, r)
  ctx.arcTo(x + w, y + h, x, y + h, r)
  ctx.arcTo(x, y + h, x, y, r)
  ctx.arcTo(x, y, x + w, y, r)
  ctx.closePath()
}

export function label(kg) {
  if (kg < 1) return `${+(kg * 1000).toFixed(1)} g`
  return `${+kg.toFixed(3)} kg`
}

/**
 * @param {CanvasRenderingContext2D} ctx
 * @param {import('./physics.js').World} world
 * @param {{ snapshot: any, driver: any, dark: boolean }} view
 */
export function draw(ctx, world, view) {
  const { width, height, floor, shelf, plate, base, column } = LAYOUT
  const dark = view.dark
  ctx.clearRect(0, 0, width, height)

  // Floor and the tray table.
  ctx.fillStyle = dark ? '#26282d' : '#e7e5df'
  ctx.fillRect(0, floor, width, height - floor)
  ctx.fillStyle = dark ? '#5b4a3a' : '#b89a78'
  ctx.fillRect(shelf.x0, shelf.top, shelf.x1 - shelf.x0, 10)
  ctx.fillRect(shelf.x0 + 12, shelf.top + 10, 8, floor - shelf.top - 10)
  ctx.fillRect(shelf.x1 - 20, shelf.top + 10, 8, floor - shelf.top - 10)
  ctx.fillStyle = dark ? '#8b8d93' : '#7d7b75'
  ctx.font = '12px Inter, system-ui, sans-serif'
  ctx.textAlign = 'center'
  ctx.fillText('Drag the boxes onto the plate · double-click a box to remove it', width / 2 + 120, 20)

  // Body.
  const body = ctx.createLinearGradient(0, base.y0, 0, base.y1)
  body.addColorStop(0, dark ? '#3a3d44' : '#4a4d55')
  body.addColorStop(1, dark ? '#24262b' : '#2c2e33')
  ctx.fillStyle = body
  roundRect(ctx, base.x0, base.y0, base.x1 - base.x0, base.y1 - base.y0, 14)
  ctx.fill()
  ctx.fillStyle = '#1c1d21'
  ctx.fillRect(base.x0 + 20, base.y1, 26, floor - base.y1)
  ctx.fillRect(base.x1 - 46, base.y1, 26, floor - base.y1)

  // Column, moving with the plate.
  const top = world.plateTop()
  ctx.fillStyle = '#6d7078'
  ctx.fillRect(column.x0, top + plate.thickness, column.x1 - column.x0, base.y0 - top - plate.thickness)

  // Plate.
  const steel = ctx.createLinearGradient(0, top, 0, top + plate.thickness)
  steel.addColorStop(0, '#f2f3f5')
  steel.addColorStop(0.5, '#c5c8ce')
  steel.addColorStop(1, '#9a9ea6')
  ctx.fillStyle = steel
  roundRect(ctx, plate.x0, top, plate.x1 - plate.x0, plate.thickness, 4)
  ctx.fill()

  drawDisplay(ctx, view)

  // Objects.
  for (const o of world.objects) {
    ctx.save()
    if (o.held) {
      ctx.shadowColor = 'rgba(0,0,0,0.35)'
      ctx.shadowBlur = 18
      ctx.shadowOffsetY = 8
    }
    ctx.fillStyle = `hsl(${o.hue} 55% ${dark ? 48 : 62}%)`
    roundRect(ctx, o.x, o.y, o.w, o.h, 6)
    ctx.fill()
    ctx.restore()
    ctx.strokeStyle = `hsl(${o.hue} 45% ${dark ? 30 : 42}%)`
    ctx.lineWidth = 1.5
    roundRect(ctx, o.x + 0.75, o.y + 0.75, o.w - 1.5, o.h - 1.5, 6)
    ctx.stroke()
    ctx.fillStyle = dark ? '#0f1013' : '#16181d'
    ctx.font = `600 ${Math.max(10, Math.min(15, o.w / 5))}px Inter, system-ui, sans-serif`
    ctx.textAlign = 'center'
    ctx.textBaseline = 'middle'
    ctx.fillText(label(o.kg), o.x + o.w / 2, o.y + o.h / 2)
    ctx.textBaseline = 'alphabetic'
  }
}

function drawDisplay(ctx, { snapshot, driver }) {
  const { base } = LAYOUT
  const x = base.x0 + 52
  const y = base.y0 + 24
  const w = base.x1 - base.x0 - 104
  const h = 64
  ctx.fillStyle = '#0d150f'
  roundRect(ctx, x, y, w, h, 6)
  ctx.fill()

  const s = snapshot?.state
  let text = '------'
  if (s) {
    const d = snapshot.decimals
    text = s.overload ? '- OL -' : `${s.weightKg < 0 ? '-' : ''}${Math.abs(s.weightKg).toFixed(d)}`
  }
  ctx.fillStyle = '#8dffa6'
  ctx.font = '600 38px ui-monospace, "SF Mono", Menlo, monospace'
  ctx.textAlign = 'right'
  ctx.fillText(text, x + w - 46, y + 46)
  ctx.font = '600 14px ui-monospace, Menlo, monospace'
  ctx.fillText('kg', x + w - 14, y + 46)

  // Indicators.
  const marks = [
    ['STABLE', s?.stable],
    ['→0←', s?.zero],
    ['NET', s?.net]
  ]
  ctx.font = '600 10px Inter, system-ui, sans-serif'
  ctx.textAlign = 'left'
  marks.forEach(([name, on], i) => {
    ctx.fillStyle = on ? '#8dffa6' : 'rgba(141,255,166,0.14)'
    ctx.fillText(name, x + 12, y + 18 + i * 16)
  })

  // Capacity plate, as on a real scale.
  const sim = driver?.simulation
  if (sim) {
    const steps = sim.divisions.map((dv) => `${+(dv.step_kg * 1000).toFixed(3)}`).join('/')
    ctx.fillStyle = 'rgba(255,255,255,0.55)'
    ctx.font = '11px Inter, system-ui, sans-serif'
    ctx.textAlign = 'center'
    ctx.fillText(`Max ${sim.capacity_kg} kg   e = ${steps} g   ${driver.name}`, base.x0 + (base.x1 - base.x0) / 2, base.y1 - 14)
  }
}
