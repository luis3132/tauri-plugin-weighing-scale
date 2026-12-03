# Example

A small app that uses `tauri-plugin-weighing-scale`: pick a port and a driver (or let it recognise
the scale), connect, and watch the weight live with its flags. Tare and zero when the driver has them.

```bash
cd ../.. && bun i && bun run build   # the plugin JS API
cd examples/tauri-app
bun i
bun tauri dev
```
