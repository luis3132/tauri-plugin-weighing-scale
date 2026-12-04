# Simulator

A weighing scale on a virtual serial port, to try the plugin, your app and the drivers without
buying a scale. **A test tool, not production code.**

- A drawn scale with a plate and its display, and boxes you give a weight to. Drag a box onto the
  plate: it falls, the plate bounces and settles. While it moves, the scale reports **in motion**
  and the weight goes up and down; once still, **stable**. Stack boxes, take them off,
  double-click one to remove it.
- The display follows the driver: capacity, divisions (e = 2/5 g…), tare, zero, overload, negative.
- **Pick a driver and the scale speaks it**: it answers when asked (`W`, `P`, `ENQ`/`DC2`…) or
  sends on its own, with its checksums. A tare sent by the host (Systel's `T`) tares the scale.
- **Try a driver file**: load a `.json` you are writing and see it work before contributing it.
- **Traffic**: every byte in and out, as text (`[STX]00012[CR]`) or hex.

## Run it

```bash
cd simulator
bun i
bun tauri dev
```

Then open the port from your app:

- **Linux / macOS**: the simulator opens a pseudo-terminal and shows its path. It also links it at
  `/tmp/weighing-scale-simulator` (macOS: `$TMPDIR/weighing-scale-simulator`), which stays the
  same between runs. The system doesn't list pseudo-terminals among the serial ports, so pass the
  path yourself: `identify({ ports: ['/tmp/weighing-scale-simulator'] })`, or type it in the
  example app's «Other port». Baud rate and parity are accepted and ignored.
- **Windows**: install [com0com](https://com0com.sourceforge.net/) to get a pair of virtual COM
  ports connected to each other (for example `COM10` ↔ `COM11`). Open one end in the simulator
  and the other from your app.

## How it works

The window runs the physics and reports the load cell (the gross load and whether it is steady)
to the Rust side. The Rust side turns it into what the scale shows (`ScaleState::measure`: divisions,
tare, zero, overload) and answers the port with the engine's `Simulator`, using the driver's
`simulation` section, the same one the CI uses.
