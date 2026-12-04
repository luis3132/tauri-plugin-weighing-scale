import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

export type Unit = 'kg' | 'g' | 'lb' | 'oz'

export interface Weight {
  /** As the scale gave it, in `unit`. */
  value: number
  unit: Unit
  /** The same weight in kilograms. */
  kg: number
  /** Decimals the scale gave. */
  decimals: number
}

export interface Reading {
  /** Missing in status-only answers (for example "in motion" without a number). */
  weight: Weight | null
  stable: boolean
  overload: boolean
  negative: boolean
  zero: boolean
  net: boolean
  /** Name of the driver response that matched. */
  response: string
  /** The frame, shown for people: `[STX]00012[CR]`. */
  raw: string
}

export type PortKind = 'usb' | 'bluetooth' | 'pci' | 'network' | 'unknown'

export interface PortInfo {
  /** What to pass to `connect`: `/dev/ttyUSB0`, `COM3`… */
  name: string
  kind: PortKind
  /** USB vendor id, hex (`1A86`). */
  vid?: string
  pid?: string
  serialNumber?: string
  manufacturer?: string
  product?: string
}

export type ConnectionState = 'connecting' | 'connected' | 'silent' | 'disconnected'

export interface ScaleStatus {
  port: string
  driverId: string
  state: ConnectionState
  error?: string
  lastReading: Reading | null
}

export interface Found {
  port: string
  driverId: string
  driverName: string
  driverVersion: number
  /** The reading that proved it, when the driver needs one. */
  reading: Reading | null
}

export interface DriverLoad {
  id: string | null
  version: number | null
  /** Why it wasn't loaded. */
  error?: string
}

export interface CatalogUpdate {
  /** Release the catalog comes from. */
  version: string
  /** Each driver of the catalog: loaded, or why not (`error`). */
  drivers: DriverLoad[]
}

export interface ReadingEvent {
  port: string
  driverId: string
  reading: Reading
}

/** A driver as written in `drivers/<id>.json`. See `drivers/driver.schema.json` for every field. */
export interface Driver {
  id: string
  version: number
  engine: number
  name: string
  description?: string
  models: { brand: string; model: string; verified?: { by: string; date: string; notes?: string }; notes?: string }[]
  sources: string[]
  connection: {
    baud_rate: number
    data_bits: number
    parity: 'none' | 'even' | 'odd'
    stop_bits: number
    flow_control?: 'none' | 'software' | 'hardware'
  }
  reading: { mode: 'poll' | 'continuous'; [key: string]: unknown }
  commands: { tare?: unknown[]; zero?: unknown[] }
  [key: string]: unknown
}

export const EVENT_READING = 'weighing-scale://reading'
export const EVENT_STATUS = 'weighing-scale://status'

/** Serial ports (desktop) or USB / Bluetooth devices (mobile) where a scale could be. */
export async function listPorts(): Promise<PortInfo[]> {
  return await invoke('plugin:weighing-scale|list_ports')
}

/** The drivers the plugin knows: the built-in ones plus any loaded with `loadDrivers`. */
export async function listDrivers(): Promise<Driver[]> {
  return await invoke('plugin:weighing-scale|list_drivers')
}

/**
 * Adds drivers (from a catalog, or written by hand). A driver replaces the one with the same id.
 * Each is checked; the ones that fail come back with an `error` and are left out.
 */
export async function loadDrivers(drivers: unknown[]): Promise<DriverLoad[]> {
  return await invoke('plugin:weighing-scale|load_drivers', { drivers })
}

/**
 * Downloads the latest driver catalog, checks its signature and loads its drivers. The plugin
 * keeps it, so the next start has those drivers without internet. A driver doesn't replace a
 * newer one already installed. `url`: another catalog (its signature must be at `<url>.sig`,
 * signed with one of the plugin's keys).
 */
export async function updateDrivers(url?: string): Promise<CatalogUpdate> {
  return await invoke('plugin:weighing-scale|update_drivers', { url })
}

/**
 * Recognises the connected scales. By default it tries every driver on every USB port (and Bluetooth ones on Android and iOS);
 * pass `ports` to try others (for example a built-in RS-232 port) and `drivers` to narrow it.
 * Ports already connected are skipped.
 */
export async function identify(options: { ports?: string[]; drivers?: string[] } = {}): Promise<Found[]> {
  return await invoke('plugin:weighing-scale|identify', {
    ports: options.ports ?? null,
    drivers: options.drivers ?? null
  })
}

/** Starts reading a scale. Readings and status changes arrive through `onReading` and `onStatus`. */
export async function connect(port: string, driverId: string): Promise<ScaleStatus> {
  return await invoke('plugin:weighing-scale|connect', { port, driverId })
}

export async function disconnect(port: string): Promise<void> {
  await invoke('plugin:weighing-scale|disconnect', { port })
}

/** The connected scales and their last reading. */
export async function status(): Promise<ScaleStatus[]> {
  return await invoke('plugin:weighing-scale|status')
}

/** Tares the scale, if its driver has a tare command. */
export async function tare(port: string): Promise<void> {
  await invoke('plugin:weighing-scale|tare', { port })
}

/** Zeroes the scale, if its driver has a zero command. */
export async function zero(port: string): Promise<void> {
  await invoke('plugin:weighing-scale|zero', { port })
}

/** Called when a connected scale's reading changes. */
export async function onReading(handler: (event: ReadingEvent) => void): Promise<UnlistenFn> {
  return await listen<ReadingEvent>(EVENT_READING, (e) => handler(e.payload))
}

/** Called when a connected scale's state changes (connected, silent, disconnected…). */
export async function onStatus(handler: (status: ScaleStatus) => void): Promise<UnlistenFn> {
  return await listen<ScaleStatus>(EVENT_STATUS, (e) => handler(e.payload))
}

/** A weight a sale can use: stable, not overloaded, above zero. */
export function isUsable(reading: Reading | null | undefined): reading is Reading & { weight: Weight } {
  return !!reading && !!reading.weight && reading.stable && !reading.overload && !reading.negative && reading.weight.kg > 0
}
