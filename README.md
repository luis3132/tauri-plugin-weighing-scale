# Tauri Plugin weighing-scale

Read a weighing scale from a Tauri app: the scales of shops, delis and markets, and generic
weighing indicators. You plug the scale in, the plugin finds out which scale it is, and your app
gets the weight every time it changes, with its state: stable or in motion, net, zero, negative,
overload.

Scales don't share one protocol, so each protocol is a **driver**: a JSON file in
[`drivers/`](drivers). Six come built in, and the app can download new ones without being
updated (see [Updating the drivers](#updating-the-drivers)).

| Platform | Supported |
| -------- | --------- |
| Linux    | ?         |
| macOS    | ?         |
| Windows  | ?         |
| Android  | ?         |
| iOS      | ? (Bluetooth LE only) |

How the scale connects on each platform:

| Platform | How the scale connects |
| -------- | ---------------------- |
| Windows, macOS, Linux | RS-232 serial port, USB-serial adapter (CH340, FTDI, PL2303, CP210x), USB scale seen as a serial port, Bluetooth paired as a serial port |
| Android | USB (OTG cable): USB scales and USB-serial adapters. Bluetooth classic (paired, serial profile). Bluetooth LE serial modules |
| iOS | Bluetooth LE serial modules only: iOS doesn't let apps open USB-serial adapters or Bluetooth classic devices |

## Contents

- [Quick start](#quick-start)
- [Try it without a scale](#try-it-without-a-scale)
- [How your app uses it](#how-your-app-uses-it)
- [Updating the drivers](#updating-the-drivers)
- [Platform setup](#platform-setup)
- [API reference](#api-reference)
- [Built-in drivers](#built-in-drivers)
- [Writing a Driver](#writing-a-driver)
- [Rust API](#rust-api)
- [Releasing (maintainers)](#releasing-maintainers)
- [Repository layout](#repository-layout)

## Quick start

**1. Add the plugin** to your Tauri app:

```bash
cargo add tauri-plugin-weighing-scale --manifest-path src-tauri/Cargo.toml
bun add tauri-plugin-weighing-scale        # or npm / pnpm
```

**2. Register it** in `src-tauri/src/lib.rs`:

```rust
tauri::Builder::default()
    .plugin(tauri_plugin_weighing_scale::init())
```

**3. Allow it** in `src-tauri/capabilities/default.json`:

```json
{ "permissions": ["core:default", "weighing-scale:default"] }
```

**4. Read the scale** from your frontend:

```ts
import { identify, connect, onReading, isUsable } from 'tauri-plugin-weighing-scale'

// Which scale is plugged in, and where?
const [scale] = await identify()
if (!scale) throw new Error('No scale found')

// Start reading it. The plugin keeps reading in the background and reconnects on its own.
await connect(scale.port, scale.driverId)

// Every time the weight changes:
await onReading(({ reading }) => {
  console.log(reading.weight?.kg, reading.stable ? 'stable' : 'moving')
  if (isUsable(reading)) {
    // stable, above zero, not overloaded: good to put on a sale
  }
})
```

That's all. On Linux the user must be allowed to open serial ports, and on Android and iOS there
are permissions: see [Platform setup](#platform-setup).

## Try it without a scale

The repository has a **simulator**: a window with a drawn scale that behaves like a real one on a
virtual serial port. You drag boxes onto its plate; it answers your app in the protocol of the
driver you pick. It's a test tool, not production code.

1. **Start the simulator** from the repository:
   ```bash
   cd simulator && bun i && bun tauri dev
   ```
2. **Pick a driver** in the simulator ("Driver" box), for example *Systel — W*. The scale now
   speaks that protocol.
3. **Note its port** ("Port" box):
   - Linux and macOS: `/tmp/weighing-scale-simulator` (it's a pseudo-terminal; the path stays
     the same every time).
   - Windows: install [com0com](https://com0com.sourceforge.net/), which creates two COM ports
     wired to each other (say `COM10` ↔ `COM11`). Open `COM10` in the simulator; your app uses
     `COM11`.
4. **Point your app at that port.** The system doesn't list virtual ports, so pass it:
   ```ts
   const [scale] = await identify({ ports: ['/tmp/weighing-scale-simulator'] })
   ```
   Or use the [example app](examples/tauri-app): type the path in **Other port**, press
   **Use**, then **Recognise** and **Connect**.
5. **Drag a box onto the plate.** Your app sees the weight move, then settle as *stable*. Press
   **Tare** in your app and the simulator tares (with drivers that have a tare command). The
   simulator's **Traffic** box shows every byte both sides send.

To try a driver you are writing, use **Try a driver file…** in the simulator and load the same
file in your app with `loadDrivers`.

## How your app uses it

A point of sale doesn't need to search for the scale every time it opens. The usual flow:

```
First time (a "Scale" settings screen)          Every start
───────────────────────────────────────         ─────────────────────────────
identify()  → [{ port, driverId, … }]           connect(saved.port, saved.driverId)
user confirms the weight shown                  onReading(...) → show the weight
save { port, driverId, driverVersion }          tare(port) when the cashier asks
```

```ts
import {
  identify, connect, onReading, onStatus, tare, isUsable, type Reading
} from 'tauri-plugin-weighing-scale'

// Settings screen: find the scale and remember it.
async function findScale() {
  const found = await identify()          // USB ports (and Bluetooth on phones)
  if (found.length === 0) return null      // not plugged in, or no driver for it
  const { port, driverId, driverVersion, reading } = found[0]
  localStorage.setItem('scale', JSON.stringify({ port, driverId, driverVersion }))
  return reading                           // show it, so the user sees it's the right one
}

// App start: connect to the saved scale.
async function startScale(show: (r: Reading) => void) {
  const saved = JSON.parse(localStorage.getItem('scale') ?? 'null')
  if (!saved) return
  await connect(saved.port, saved.driverId)
  await onReading(({ reading }) => show(reading))
  await onStatus(({ state, error }) => {
    // "connecting" | "connected" | "silent" (plugged in, not answering)
    // | "disconnected" (unplugged: the plugin keeps retrying)
  })
}

// Selling by weight: take the weight only when it's usable.
function weightForSale(reading: Reading): number | null {
  return isUsable(reading) ? reading.weight!.kg : null
}
```

Things to know:

- **`identify()` only tries USB ports** by default (and Bluetooth ones on Android and iOS).
  Sending bytes to every serial port of a computer is slow and may bother other devices. For a
  scale on a built-in RS-232 port, pass it: `identify({ ports: ['COM1'] })`.
- **The plugin reconnects on its own.** If the scale is unplugged, `onStatus` says
  `disconnected`, and readings come back when it is plugged in again. You don't call
  `connect` again.
- **`onReading` fires only when something changes**, not on every answer from the scale.
- **The weight is always also in kg** (`reading.weight.kg`), whatever unit the scale uses.

## Updating the drivers

The built-in drivers are those of the plugin version your app was built with. To get drivers
published later (new scales, fixes) without updating your app:

```ts
import { updateDrivers } from 'tauri-plugin-weighing-scale'

const update = await updateDrivers()
// { version: "0.3.0", drivers: [{ id: "toledo-8217", version: 2 }, { id: "x", error: "…" }] }
```

It downloads `catalog.json` from the plugin's latest GitHub release, **checks its signature**
(only catalogs signed by the plugin's maintainers are accepted: the public keys are in
[`catalog-keys.txt`](catalog-keys.txt) and built into the plugin), loads the drivers and keeps the
file in the app's data folder, so the next start has them without internet. Call it once a day,
or from a "Check for new drivers" button. Without internet it rejects, and the drivers kept from
last time stay. A driver
never replaces a newer one already installed, and a driver made for a newer plugin is skipped.

## Platform setup

**Linux.** The user must be allowed to open serial ports: `sudo usermod -aG dialout $USER`
(Fedora and Arch: group `dialout` or `uucp`), then log out and in. To build, install the udev
headers: `libudev-dev` (Debian/Ubuntu) or `systemd-devel` (Fedora).

**Windows.** USB-serial adapters need their driver (CH340, FTDI, Prolific); the scale then
appears as `COM3`, `COM4`…

**macOS.** Nothing to set up. Ports are `/dev/cu.*`. Older macOS versions may need the CH340
driver.

**Android.** Nothing to add to your app: the plugin brings its permissions.
- **USB**: the scale or adapter goes in with an OTG cable. The first time the app opens it,
  Android asks the user to allow it.
- **Bluetooth classic**: pair the scale in Android's Bluetooth settings first; it is listed as
  `bt:<address>`.
- **Bluetooth LE**: listed as `ble:<address>` when it is near and on.
- The first `listPorts` or `identify` asks for the Bluetooth permission (Android 12+) or
  location (Android 11 and older, only to find Bluetooth LE devices). If the user refuses, USB
  still works.
- The plugin uses [usb-serial-for-android](https://github.com/mik3y/usb-serial-for-android),
  from JitPack; the plugin adds JitPack to your Gradle build by itself.

**iOS.** Only Bluetooth LE scales (serial modules such as HM-10 or Nordic UART), listed as
`ble:<id>`. Add to `src-tauri/Info.ios.plist` (or your Info.plist):

```xml
<key>NSBluetoothAlwaysUsageDescription</key>
<string>To read the weighing scale.</string>
```

## API reference

```ts
import {
  listPorts, listDrivers, loadDrivers, updateDrivers, identify,
  connect, disconnect, status, tare, zero,
  onReading, onStatus, isUsable
} from 'tauri-plugin-weighing-scale'
```

| Function | What it does |
| -------- | ------------ |
| `listPorts()` | The ports a scale could be on: `[{ name, kind, vid, pid, product, … }]`. `kind`: `usb`, `bluetooth`, `pci`, `network`, `unknown`. |
| `identify({ ports?, drivers? })` | Tries the drivers on the ports and returns the scales it recognises: `[{ port, driverId, driverName, driverVersion, reading }]`. Ports already connected are skipped. |
| `connect(port, driverId)` | Starts reading that scale in the background. |
| `onReading(cb)` | `cb({ port, reading })` each time a reading changes. Returns a function that stops listening. |
| `onStatus(cb)` | `cb({ port, driverId, state, error, lastReading })` when the connection changes. |
| `status()` | The connected scales, with their last reading. |
| `tare(port)`, `zero(port)` | Sends the driver's tare or zero command. Fails if the driver has none. |
| `disconnect(port)` | Stops reading it. |
| `listDrivers()` | The drivers the plugin knows. |
| `loadDrivers([json…])` | Adds drivers you have (written by hand, from your server). Replaces those with the same id. Returns, for each, its id and version or the `error` that kept it out. |
| `updateDrivers(url?)` | Downloads, checks and loads the signed catalog. See [Updating the drivers](#updating-the-drivers). |
| `isUsable(reading)` | True when the weight is stable, above zero and not overloaded. |

A reading:

```ts
{
  weight: { value: 1.234, unit: "kg", kg: 1.234, decimals: 3 } | null, // null: the scale only sent its state
  stable: true, overload: false, negative: false, zero: false, net: false,
  response: "weight",           // which of the driver's responses matched
  raw: "[STX]01234[CR]"         // what the scale sent, readable
}
```

Commands reject with a message (`can't open /dev/ttyUSB0: Permission denied`,
`no driver with id …`, `… is not connected`). Once connected, problems come as `onStatus`
changes, not errors.

The permission `weighing-scale:default` allows every command. To allow only some, list them:
`weighing-scale:allow-list-ports`, `allow-list-drivers`, `allow-load-drivers`,
`allow-update-drivers`, `allow-identify`, `allow-connect`, `allow-disconnect`, `allow-status`,
`allow-tare`, `allow-zero`.

## Built-in drivers

| Driver | Protocol | Scales | Verified with a real scale |
| ------ | -------- | ------ | -------------------------- |
| `toledo-8217` | Ask with `W`; weight or a status byte. 9600 7E1 | Mettler Toledo and scales emulating it | Not yet |
| `systel-passer-w` | Ask with `W`; grams or a status byte. 9600 8N1 | Systel Passer, Checkout (protocol 1) | Not yet |
| `systel-continuous-xor` | Sends `01000eT` on its own: grams, stable flag, XOR | Systel Passer, Checkout (protocol 7) | Not yet |
| `systel-enq-dc2` | `ENQ` → `ACK` → `DC2`; grams and a BCC | Systel Passer, Checkout | Not yet |
| `generic-continuous-st-gs` | Sends `ST,GS,  0.119,kg` lines on its own | Low-cost weighing indicators (DWP-102E, TD-WI 1…) | Not yet |
| `torrey-p` | Ask with `P`; one line with the weight | Torrey L-EQ, L-PCR, SR50/SR100 | Not yet — layout varies by firmware |

**How a scale is recognised.** There is no universal scale id, and most scales use a generic
USB-serial chip that identifies the chip, not the scale. So `identify` tries the drivers on each
port (ports in parallel): drivers whose USB hint matches go first; a driver recognises its scale
by asking it something (Toledo's `Ehello`, Systel's `I1`) and/or by getting a valid reading,
checksum included. The first that recognises it wins.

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
includes a simulated scale (`Simulator`, `SimulatedPort`) for tests, and builds, signs and
verifies the catalog (feature `catalog`).

```
Your frontend
    ↓ commands                ↑ events: weighing-scale://reading, weighing-scale://status
Plugin (Rust)
    ├── Drivers: built-in + downloaded catalog + loaded by the app
    ├── Engine: framing, parsing, checksums, commands, identification
    ├── One reader thread per connected scale: reads, emits on change, reconnects
    └── Transport: desktop serial ports (serialport) · Android (Kotlin) · iOS (Swift)
```

## Releasing (maintainers)

Releases are made by the [Release workflow](.github/workflows/release.yml), not by hand:

- **Actions → Release → Run workflow**, choosing `patch`, `minor` or `major`. It raises the
  version in every file, commits it to `main`, and releases it.
- Or raise the version in a pull request (`node scripts/version.mjs patch`) and merge it: the
  workflow sees there is no tag for it yet and releases it.

A release has the tag `vX.Y.Z`, notes generated from what changed since the last one, and two
files: `catalog.json` and `catalog.json.sig`, what `updateDrivers` downloads. The workflow also
publishes the crates on crates.io and the package on npm.

It needs these repository secrets (Settings → Secrets and variables → Actions):

| Secret | What | Without it |
| ------ | ---- | ---------- |
| `CATALOG_SIGNING_KEY` | The catalog's private key (the line in the key file) | The release fails |
| `CARGO_REGISTRY_TOKEN` | A crates.io token | Not published to crates.io |
| `NPM_TOKEN` | An npm token | Not published to npm |

A new key pair: `cargo run -p weighing-scale-engine --features catalog --example catalog -- keygen <file>`;
put the public key in `catalog-keys.txt`. To change keys without breaking installed apps, add the
new public key, release, and only later remove the old one.

## Repository layout

```
crates/engine/   the engine, without Tauri (its own crate); also builds and signs the catalog
src/             the plugin: transports, reader threads, commands, events, catalog download
guest-js/        the JavaScript / TypeScript API
android/, ios/   the native transports (Kotlin, Swift)
drivers/         one JSON per driver, and driver.schema.json
catalog-keys.txt public keys a downloaded catalog must be signed with
examples/        a small app that uses the plugin
simulator/       a simulated scale on a virtual serial port (test tool)
scripts/         version.mjs: the version in every file
tests/           the plugin against a simulated scale (pseudo-terminal) and a local catalog server
```

## License

MIT
