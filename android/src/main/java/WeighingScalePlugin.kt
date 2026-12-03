package com.luis3132.weighing_scale

import android.app.Activity
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * The Android transport: lists the devices a scale could be on and passes bytes to the Rust
 * engine, which reads them with the drivers. Rust calls: listPorts, open, write, read, close.
 *
 * Planned: USB-serial adapters and USB scales (usb-serial-for-android: CH340, FTDI, PL2303,
 * CP210x, CDC-ACM) and Bluetooth SPP scales. Until then it lists nothing and refuses to open.
 */
@TauriPlugin
class WeighingScalePlugin(private val activity: Activity) : Plugin(activity) {

    @Command
    fun listPorts(invoke: Invoke) {
        val ret = JSObject()
        ret.put("ports", JSArray())
        invoke.resolve(ret)
    }

    @Command
    fun open(invoke: Invoke) {
        invoke.reject(NOT_YET)
    }

    @Command
    fun write(invoke: Invoke) {
        invoke.reject(NOT_YET)
    }

    @Command
    fun read(invoke: Invoke) {
        invoke.reject(NOT_YET)
    }

    @Command
    fun close(invoke: Invoke) {
        invoke.resolve()
    }

    companion object {
        private const val NOT_YET = "Scales on Android are not supported yet (USB-serial and Bluetooth SPP are planned)"
    }
}
