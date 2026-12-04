// Simple physics for the simulated scale. Test tool, not production code.
//
// Objects fall with gravity and land on the floor, the tray, the plate or other objects.
// The plate is a damped spring: the load pushes it down, an object landing on it gives it a
// kick, and it oscillates before settling. The load cell reads how far the plate is pushed,
// so the weight moves while the plate moves, like a real scale.

export const LAYOUT = {
  width: 780,
  height: 520,
  floor: 500,
  shelf: { x0: 560, x1: 760, top: 470 },
  plate: { x0: 105, x1: 455, top: 312, thickness: 12 },
  base: { x0: 85, x1: 475, y0: 352, y1: 470 },
  column: { x0: 250, x1: 310, y0: 324, y1: 352 }
}

const G = 2600 // px/s²
const MAX_DEFLECT = 14 // px of plate travel at full capacity
const OMEGA = 2 * Math.PI * 3 // plate natural frequency, rad/s
const ZETA = 0.38 // damping ratio: a few visible bounces, settled in about a second
const PLATE_MASS = 0.8 // kg, for the kick of an object landing
const KICK = 0.06 // how much of the landing speed goes into the plate

let nextId = 1

export function sideFor(kg) {
  return Math.max(26, Math.min(112, 28 + 30 * Math.cbrt(kg)))
}

export class World {
  constructor(capacityKg) {
    this.capacity = capacityKg
    this.objects = []
    this.plate = { x: 0, v: 0 }
    this.history = []
    this.time = 0
  }

  setCapacity(kg) {
    this.capacity = kg
  }

  /** Drops a new object onto the tray. */
  add(kg) {
    const s = sideFor(kg)
    const { x0, x1 } = LAYOUT.shelf
    const onShelf = this.objects.filter((o) => !o.held && o.x + o.w > x0 && o.x < x1).length
    const slots = Math.max(1, Math.floor((x1 - x0) / 70))
    const x = Math.min(x1 - s - 4, x0 + 6 + (onShelf % slots) * ((x1 - x0 - s) / slots))
    const o = { id: nextId++, kg, w: s, h: s, x, y: 20, vy: 0, support: null, held: false, hue: (nextId * 47) % 360 }
    this.objects.push(o)
    return o
  }

  remove(o) {
    this.objects = this.objects.filter((x) => x !== o)
    for (const other of this.objects) if (other.support === o) other.support = null
  }

  hit(px, py) {
    for (let i = this.objects.length - 1; i >= 0; i--) {
      const o = this.objects[i]
      if (px >= o.x && px <= o.x + o.w && py >= o.y && py <= o.y + o.h) return o
    }
    return null
  }

  grab(o, px, py) {
    o.held = true
    o.dx = px - o.x
    o.dy = py - o.y
    o.support = null
    o.vy = 0
    o.trail = [{ t: this.time, y: py }]
    // Bring it to the front.
    this.objects = this.objects.filter((x) => x !== o).concat(o)
  }

  drag(o, px, py) {
    o.x = Math.max(0, Math.min(LAYOUT.width - o.w, px - o.dx))
    o.y = Math.max(0, Math.min(LAYOUT.floor - o.h, py - o.dy))
    o.trail.push({ t: this.time, y: py })
    o.trail = o.trail.filter((p) => this.time - p.t < 0.08)
  }

  release(o) {
    o.held = false
    const t = o.trail ?? []
    // Throwing it down gives it speed; throwing it up doesn't (it just falls).
    o.vy = t.length > 1 ? Math.max(0, Math.min(1800, (t[t.length - 1].y - t[0].y) / Math.max(0.016, t[t.length - 1].t - t[0].t))) : 0
  }

  onPlate(o, seen = new Set()) {
    if (!o.support || seen.has(o)) return false
    if (o.support === 'plate') return true
    if (typeof o.support === 'object') {
      seen.add(o)
      return this.onPlate(o.support, seen)
    }
    return false
  }

  load() {
    return this.objects.reduce((sum, o) => (!o.held && this.onPlate(o) ? sum + o.kg : sum), 0)
  }

  plateTop() {
    return LAYOUT.plate.top + this.plate.x
  }

  /** The top of whatever supports `o`, or null if that support is gone. */
  supportTop(o) {
    const s = o.support
    const overlaps = (x0, x1) => o.x + o.w > x0 + 2 && o.x < x1 - 2
    if (s === 'floor') return LAYOUT.floor
    if (s === 'shelf') return overlaps(LAYOUT.shelf.x0, LAYOUT.shelf.x1) ? LAYOUT.shelf.top : null
    if (s === 'plate') return overlaps(LAYOUT.plate.x0, LAYOUT.plate.x1) ? this.plateTop() : null
    if (s === 'base') return overlaps(LAYOUT.base.x0, LAYOUT.base.x1) && !overlaps(LAYOUT.plate.x0, LAYOUT.plate.x1) ? LAYOUT.base.y0 : null
    if (s && typeof s === 'object' && this.objects.includes(s) && !s.held && s.support && overlaps(s.x, s.x + s.w)) return s.y
    return null
  }

  surfacesUnder(o) {
    const out = [{ top: LAYOUT.floor, support: 'floor' }]
    const overlaps = (x0, x1) => o.x + o.w > x0 + 2 && o.x < x1 - 2
    if (overlaps(LAYOUT.shelf.x0, LAYOUT.shelf.x1)) out.push({ top: LAYOUT.shelf.top, support: 'shelf' })
    if (overlaps(LAYOUT.plate.x0, LAYOUT.plate.x1)) out.push({ top: this.plateTop(), support: 'plate' })
    // The body of the scale outside the plate stops objects too.
    if (overlaps(LAYOUT.base.x0, LAYOUT.base.x1) && !overlaps(LAYOUT.plate.x0, LAYOUT.plate.x1)) out.push({ top: LAYOUT.base.y0, support: 'base' })
    for (const other of this.objects) {
      if (other !== o && !other.held && other.support && overlaps(other.x, other.x + other.w)) out.push({ top: other.y, support: other })
    }
    return out
  }

  step(dt) {
    this.time += dt
    // The plate.
    const eq = (this.load() / this.capacity) * MAX_DEFLECT
    const a = OMEGA * OMEGA * (eq - this.plate.x) - 2 * ZETA * OMEGA * this.plate.v
    this.plate.v += a * dt
    this.plate.x += this.plate.v * dt

    // Objects, lowest first, so a stack settles from the bottom up.
    const order = this.objects.filter((o) => !o.held).sort((p, q) => q.y + q.h - (p.y + p.h))
    for (const o of order) {
      if (o.support) {
        const top = this.supportTop(o)
        if (top === null) {
          o.support = null
          o.vy = 0
        } else {
          o.y = top - o.h
          continue
        }
      }
      const before = o.y + o.h
      o.vy += G * dt
      o.y += o.vy * dt
      const after = o.y + o.h
      let best = null
      for (const s of this.surfacesUnder(o)) {
        if (s.top >= before - 1 && s.top <= after && (!best || s.top < best.top)) best = s
      }
      if (best) {
        o.y = best.top - o.h
        o.support = best.support
        if (this.onPlate(o)) {
          const load = this.load()
          this.plate.v += o.vy * KICK * (o.kg / (o.kg + PLATE_MASS + load)) * (MAX_DEFLECT / 14)
        }
        o.vy = 0
      }
    }

    const kg = this.measured()
    this.history.push({ t: this.time, kg })
    this.history = this.history.filter((h) => this.time - h.t < 0.45)
  }

  /** What the load cell reads now, in kg. */
  measured() {
    return (this.plate.x / MAX_DEFLECT) * this.capacity
  }

  /** Steady: over the last ~0.4 s the reading moved less than half a division. */
  stable(stepKg) {
    if (this.history.length < 2 || this.time - this.history[0].t < 0.3) return false
    let lo = Infinity
    let hi = -Infinity
    for (const h of this.history) {
      lo = Math.min(lo, h.kg)
      hi = Math.max(hi, h.kg)
    }
    const speedKg = Math.abs(this.plate.v / MAX_DEFLECT) * this.capacity // kg per second
    return hi - lo < stepKg * 0.5 && speedKg < stepKg * 2 && !this.objects.some((o) => !o.held && !o.support)
  }
}
