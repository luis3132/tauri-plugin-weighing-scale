# Tauri Plugin weighing-scale

Read weighing scales from a Tauri app: the POS scales of shops, delis and markets, and the
generic weighing indicators. The plugin recognises the scale, reads it continuously and tells your
app when the weight changes, with its state (stable, in motion, net, zero, negative, overload).

Scales don't share one protocol, so the plugin doesn't hard-code any: each protocol is a **driver
written as data** (`drivers/<id>.json`). Adding a scale means adding a JSON file, not a new version
of your app: an app can load new drivers at runtime (for example from a signed catalog it
downloads).

| Platform | Supported |
| -------- | --------- |
| Linux    | ✅ Serial ports, USB-serial adapters, USB scales seen as a serial port |
| macOS    | ✅ Same |
| Windows  | ✅ Same |
| Android  | ⏳ Planned: USB-serial (CH340, FTDI, PL2303, CP210x, CDC-ACM) and Bluetooth SPP |
| iOS      | ⏳ Planned: Bluetooth LE. iOS doesn't let apps open USB-serial adapters (only MFi accessories) |

## Table of Contents

- [How it Works](#how-it-works)
- [Built-in Drivers](#built-in-drivers)
- [Installation](#installation)
- [Functions](#functions)
  - [List Ports](#list-ports)
  - [List and Load Drivers](#list-and-load-drivers)
  - [Recognise a Scale](#recognise-a-scale)
  - [Connect and Read](#connect-and-read)
  - [Tare and Zero](#tare-and-zero)
  - [Error Handling](#error-handling)
- [Writing a Driver](#writing-a-driver)
  - [Fields](#fields)
  - [Responses and Flags](#responses-and-flags)
  - [Samples](#samples)
  - [Simulation Templates](#simulation-templates)
  - [Contributing a Driver](#contributing-a-driver)
- [Simulator](#simulator)
- [Rust API](#rust-api)
- [Platform Notes](#platform-notes)
- [Repository Layout](#repository-layout)
- [License](#license)

## How it Works

```
Frontend (JavaScript/TypeScript)
    ↓ commands                ↑ events: weighing-scale://reading, weighing-scale://status
Plugin (Rust)
    ├── Drivers: built-in (drivers/*.json) + loaded at runtime
    ├── Engine (crates/engine): framing, parsing, checksums, commands, identification
    ├── One reader thread per connected scale: reads, emits on change, reconnects on its own
    └── Transport
          ├── Desktop: serial ports (serialport crate)
          └── Android / iOS: the native side passes bytes (Kotlin / Swift)
                ↓
          Scale (RS-232, USB, Bluetooth)
```

**The engine knows no scale.** A driver tells it the serial settings, how to ask for a reading
(or that the scale sends them on its own), how to cut the answer out of the incoming bytes, a
regular expression with named groups to read it, what each letter or status bit means, the
checksum, the tare and zero commands, and how to recognise the scale. The same engine runs on
every platform; only the transport changes.

**Recognising a scale.** There is no universal scale id, and most scales use a generic
USB-serial chip (CH340, FTDI, PL2303) that identifies the chip, not the scale. So `identify`
tries the drivers on each port, in parallel across ports: drivers whose USB hint matches go
first; a driver recognises its scale by asking it something (Toledo's `Ehello`, Systel's `I1`)
and/or by getting a valid reading (with its checksum, when the protocol has one). The first that
recognises it wins.

## Built-in Drivers

| Driver | Protocol | Scales | Verified with a real scale |
| ------ | -------- | ------ | -------------------------- |
| `toledo-8217` | Ask with `W`; weight or a status byte. 9600 7E1 | Mettler Toledo and scales emulating it | Not yet |
| `systel-passer-w` | Ask with `W`; grams or a status byte. 9600 8N1 | Systel Passer, Checkout (protocol 1) | Not yet |
| `systel-continuous-xor` | Sends `01000eT` on its own: grams, stable flag, XOR | Systel Passer, Checkout (protocol 7) | Not yet |
| `systel-enq-dc2` | `ENQ` → `ACK` → `DC2`; grams and a BCC | Systel Passer, Checkout | Not yet |
| `generic-continuous-st-gs` | Sends `ST,GS,  0.119,kg` lines on its own | Low-cost weighing indicators (DWP-102E, TD-WI 1…) | Not yet |
| `torrey-p` | Ask with `P`; one line with the weight | Torrey L-EQ, L-PCR, SR50/SR100 | Not yet — layout varies by firmware |

Every driver cites its source and carries sample frames that the CI checks. A driver marked
verified says who tested it, with which model and when.

## Installation

### Rust

```bash
cargo add tauri-plugin-weighing-scale
```

### Bun / NPM / PNPM

```bash
bun add tauri-plugin-weighing-scale
```

### lib.rs

```rust
.plugin(tauri_plugin_weighing_scale::init())
```

### Permission

In `src-tauri/capabilities/default.json`:

```json
{
  "permissions": [
    "core:default",
    "weighing-scale:default"
  ]
}
```

`weighing-scale:default` allows every command. To narrow it, list them one by one:
`weighing-scale:allow-list-ports`, `allow-list-drivers`, `allow-load-drivers`, `allow-identify`,
`allow-connect`, `allow-disconnect`, `allow-status`, `allow-tare`, `allow-zero`.

### Alternative Installation

```bash
git clone https://github.com/luis3132/tauri-plugin-weighing-scale
cd tauri-plugin-weighing-scale
cargo build --release && bun i && bun run build
```

```toml
[dependencies]
tauri-plugin-weighing-scale = { path = "../../tauri-plugin-weighing-scale" }
```

```json
"dependencies": {
  "tauri-plugin-weighing-scale": "file:../tauri-plugin-weighing-scale"
}
```

## Functions

```ts
import {
  listPorts, listDrivers, loadDrivers, identify,
  connect, disconnect, status, tare, zero,
  onReading, onStatus, isUsable
} from 'tauri-plugin-weighing-scale'
```

### List Ports

```ts
const ports = await listPorts()
// [{ name: "/dev/ttyUSB0", kind: "usb", vid: "1A86", pid: "7523", product: "USB Serial" }, …]
```

`kind` is `usb`, `bluetooth`, `pci`, `network` or `unknown`. On macOS only the `/dev/cu.*`
side of each port is listed.

### List and Load Drivers

```ts
const drivers = await listDrivers()          // built-in + loaded
const results = await loadDrivers([json1, json2])
// [{ id: "my-scale", version: 1 }, { id: "bad", version: 1, error: "driver `bad`: …" }]
```

A loaded driver replaces the one with the same id. Each driver is checked when it loads; one
that fails is reported and left out. A driver made for a newer engine is refused (`engine`
field) instead of being read wrong.

> **Loading drivers from the internet:** check where they come from first. The plugin checks
> that a driver is well formed, not who wrote it. Verify a signature (or use your own server)
> before calling `loadDrivers` with downloaded drivers.

### Recognise a Scale

```ts
const found = await identify()                      // every driver, every USB port
const found = await identify({ ports: ['COM1'] })   // a built-in RS-232 port
const found = await identify({ drivers: ['systel-passer-w', 'toledo-8217'] })
// [{ port: "/dev/ttyUSB0", driverId: "systel-passer-w", driverName: "…", driverVersion: 1, reading: {…} }]
```

By default only USB ports are tried: sending bytes to every built-in serial port of a
computer is slow and may bother other devices. Ports already connected are skipped. Save what
was found (port + driver id + version) instead of recognising the scale every time.

### Connect and Read

```ts
await connect('/dev/ttyUSB0', 'systel-passer-w')

const unlisten = await onReading(({ port, reading }) => {
  if (isUsable(reading)) {
    console.log(reading.weight.kg)     // 1.234
  }
})

await onStatus((s) => console.log(s.port, s.state, s.error))
// state: "connecting" | "connected" | "silent" (no answer) | "disconnected" (retries on its own)

const [current] = await status()       // last reading of each connected scale
await disconnect('/dev/ttyUSB0')
```

A `Reading`:

```ts
{
  weight: { value: 1.234, unit: "kg", kg: 1.234, decimals: 3 } | null, // null in status-only answers
  stable: true, overload: false, negative: false, zero: false, net: false,
  response: "weight",           // the driver response that matched
  raw: "[STX]01234[CR]"         // the frame, for people
}
```

`onReading` fires only when the reading changes. `isUsable(reading)` is true for a weight a
sale can use: stable, not overloaded, above zero.

### Tare and Zero

```ts
await tare('/dev/ttyUSB0')
await zero('/dev/ttyUSB0')
```

Only if the driver has those commands (`driver.commands.tare` / `.zero`); otherwise they fail.

### Error Handling

Commands reject with a message: `can't open /dev/ttyUSB0: Permission denied`,
`no driver with id …`, `/dev/ttyUSB0 is not connected`, `… is already connected`.
While connected, problems arrive as `onStatus` changes rather than errors.

## Writing a Driver

A driver is one JSON file, `drivers/<id>.json`, checked against
[`drivers/driver.schema.json`](drivers/driver.schema.json) (editors autocomplete it through the
`$schema` line). A complete example:

```json
{
  "$schema": "./driver.schema.json",
  "id": "systel-passer-w",
  "version": 1,
  "engine": 1,
  "name": "Systel — W (protocol 1)",
  "sources": ["Systel technical note rev. 4: https://…"],
  "connection": { "baud_rate": 9600, "data_bits": 8, "parity": "none", "stop_bits": 1 },
  "unit": "kg",
  "reading": { "mode": "poll", "steps": [{ "send": "W" }], "interval_ms": 200, "timeout_ms": 1000 },
  "framing": { "start": "\u0002", "end": ["\r"] },
  "responses": [
    { "name": "weight", "pattern": "^\\x02(?<weight>\\d{5})\\r$",
      "weight": { "group": "weight", "decimals": 3 }, "flags": { "stable": true } },
    { "name": "status", "pattern": "^\\x02\\?(?<status>(?s:.))\\r$",
      "flags": { "stable": { "group": "status", "bit": 7, "inverted": true },
                 "overload": { "group": "status", "bit": 6 } } }
  ],
  "commands": { "tare": [{ "send": "T" }] },
  "identify": { "steps": [{ "send": "I1" }, { "expect": "\\x02\\d{5}(\\|\\d{5}){5}\\x03" }] },
  "samples": [ { "frame": "\u000200012\r", "expect": { "weight_kg": 0.012, "stable": true } } ],
  "simulation": { "capacity_kg": 15, "divisions": [{ "step_kg": 0.005 }],
    "replies": [{ "on": "W", "reading": true }],
    "responses": [ { "when": { "stable": true }, "template": "\u0002{g:05}\r" },
                   { "template": "\u0002?{bits:0x02,motion=7,overload=6}\r" } ] }
}
```

**Bytes are written as characters U+0000–U+00FF**: `"\u0002"` is STX, `"\r"` is CR.

### Fields

| Field | Meaning |
| ----- | ------- |
| `id` | Lowercase letters, digits and dashes. Also the file name. Never changes. |
| `version` | Raise it on every change. Apps keep the version they tested and can ask before switching. |
| `engine` | Engine version the driver needs (now `1`). |
| `models` | Scales known to speak it; `verified: { by, date }` once someone tested it with the scale. |
| `sources` | Where the protocol comes from. Cite; don't copy manuals. |
| `usb` | `[{ "vid": "1A86", "pid": "7523" }]`: try this driver first on those ports. Only a hint. |
| `connection` | `baud_rate`, `data_bits` (5–8), `parity` (`none`/`even`/`odd`), `stop_bits` (1–2), `flow_control`. |
| `unit` | Unit of the weight when the answer doesn't say it (`kg`, `g`, `lb`, `oz`). |
| `reading` | `{ "mode": "poll", "steps": […], "interval_ms", "timeout_ms" }` or `{ "mode": "continuous", "timeout_ms" }`. |
| `steps` | Each step has one of `send` (bytes), `expect` (regex the answer must match, with `timeout_ms`) or `wait_ms`. A handshake: `[{"send":"\u0005"},{"expect":"\\x06"},{"send":"\u0012"}]`. |
| `framing` | How an answer is cut: `start` (optional) and `end` (list), or a fixed `length`. Fixed-length frames without `start` resynchronise on their own. |
| `responses` | See below. The first whose pattern matches the whole frame is used. |
| `commands` | `tare` and `zero`, as steps. |
| `identify` | `steps` to run, then (unless `"reading": false`) a valid reading must come. Without it, a valid reading is enough. |

### Responses and Flags

`pattern` is a regular expression over bytes (Unicode off) with named groups:

- `weight`: `{ "group", "decimals", "sign_group", "unit_group" }`. `decimals` are implied when
  the number has no point (`00012` with 3 → 0.012). Commas work as decimal points. Without
  `weight`, it's a status-only response.
- `flags`: `stable`, `overload`, `negative`, `zero`, `net`. Each is `true`/`false`, or read
  from a group: `{ "group": "s", "in": ["ST"] }` (its text is one of those),
  `{ "group": "status", "bit": 0, "inverted": true }` (a bit of its first byte), or
  `{ "group": "net" }` (the group matched something). A missing flag is `false`; a negative
  weight is always `negative`.
- `checksum`: `{ "type": "xor", "over": "payload", "value": "bcc" }`: the XOR of the bytes of
  group `over` must equal the byte in group `value`.

### Samples

Real frames (from the manual or a capture) and what they must give:

```json
{ "frame": "01000eT", "expect": { "weight_kg": 1.0, "stable": true } },
{ "frame": "01000eX", "expect": { "error": "checksum" } }
```

`expect` may check `weight_kg`, `no_weight`, `stable`, `overload`, `negative`, `zero`, `net`,
`response`, or `error` (`unrecognized`, `checksum`, `badWeight`).

### Simulation Templates

`simulation` says how a simulated scale answers with this driver. The tests, the CI and the
simulator app use it: the CI writes frames for several scale states and checks the driver reads
back the same weight and flags. **A driver that doesn't read its own frames doesn't get in.**

- `capacity_kg` and `divisions` (`[{ "up_to_kg": 6, "step_kg": 0.002 }, { "step_kg": 0.005 }]`).
- `replies`: `{ "on": "W", "send": "…", "reading": true }`, used when the received bytes end with `on`.
- `responses`: `{ "when": { "stable": true, "overload": false }, "template": "…" }`; the first
  that fits is used, none means silence. `"readable": false` marks answers the driver doesn't
  read (a lone NAK).
- `interval_ms`: for continuous scales.

| Placeholder | Writes |
| ----------- | ------ |
| `{kg:06.3}`, `{g:05}`, `{lb:7.2}`, `{oz:5.1}` | The weight in that unit, without sign. `0` pads with zeros (otherwise spaces), then the width, then the decimals. A leading `s` (`{g:s05}`) writes `-` inside the width. |
| `{stable?S:U}` | `S` if the flag is true, else `U`. Flags: `stable`, `motion`, `overload`, `negative`, `zero`, `net`. |
| `{xor:1}` | XOR of the bytes written so far, from position 1. |
| `{bits:0x02,motion=7,overload=6}` | One byte: the base plus each bit whose flag is true. |
| `{{`, `}}` | A literal brace. |

### Contributing a Driver

1. Add `drivers/<id>.json` with its `sources`, `samples` and `simulation`.
2. Run `cargo test -p weighing-scale-engine --all-features`.
3. Open a pull request. Say which scale you tested it with, if any: verified drivers are worth
   more than many unverified ones.

If the engine changed, regenerate the schema with
`UPDATE_SCHEMA=1 cargo test -p weighing-scale-engine --features schema --test schema`.

## Simulator

[`simulator/`](simulator) is a scale on a virtual serial port: a drawn scale with a plate, boxes
you drag onto it with simple physics (it bounces, reports *in motion*, then *stable*), tare, zero,
overload, and every byte in and out. Pick a driver and it speaks it, or load a driver file you
are writing. On Linux and macOS it opens a pseudo-terminal (`/tmp/weighing-scale-simulator`);
on Windows it uses a com0com pair. See its [README](simulator/README.md).

## Rust API

```rust
use tauri_plugin_weighing_scale::WeighingScaleExt;

let scale = app.weighing_scale();
let found = scale.identify(None, None)?;
scale.connect(found[0].port.clone(), found[0].driver_id.clone())?;
```

The engine is its own crate, [`weighing-scale-engine`](crates/engine), re-exported as
`tauri_plugin_weighing_scale::engine`. It has no Tauri dependency: it reads drivers, cuts and
reads frames, talks through any `Port` (a trait with `write_all` and a `read` with a timeout),
and includes a simulated scale (`Simulator`, `SimulatedPort`) for tests.

## Platform Notes

- **Linux**: the user must be allowed to open serial ports. On Debian/Ubuntu:
  `sudo usermod -aG dialout $USER`; on Fedora and Arch, group `dialout` or `uucp`. Log out and
  in. Building needs the `libudev` headers (`libudev-dev` / `systemd-devel`).
- **Windows**: USB-serial adapters need their driver (CH340, FTDI, Prolific). Ports are `COM3`…
- **macOS**: use `/dev/cu.*` (the plugin lists only those). CH340 adapters may need a driver on
  older macOS versions.
- **Android / iOS**: the transport is not implemented yet; `listPorts` returns nothing.

## Repository Layout

```
crates/engine/   the engine, without Tauri (its own crate)
src/             the plugin: transports, reader threads, commands, events
guest-js/        the JavaScript / TypeScript API
android/, ios/   the native transports
drivers/         one JSON per driver, and driver.schema.json
examples/        a small app that uses the plugin
simulator/       a simulated scale on a virtual serial port (test tool)
tests/           the plugin against a simulated scale on a pseudo-terminal (Linux, macOS)
```

## License

MIT
