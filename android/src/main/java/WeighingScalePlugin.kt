package com.luis3132.weighing_scale

import android.Manifest
import android.app.Activity
import android.os.Build
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.hoho.android.usbserial.driver.UsbSerialPort
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/** A port as the Rust side reads it (`PortInfo`). */
data class PortEntry(
    val name: String,
    val kind: String,
    val vid: String? = null,
    val pid: String? = null,
    val serialNumber: String? = null,
    val manufacturer: String? = null,
    val product: String? = null,
) {
    fun toJson() = JSObject().apply {
        put("name", name)
        put("kind", kind)
        vid?.let { put("vid", it) }
        pid?.let { put("pid", it) }
        serialNumber?.let { put("serialNumber", it) }
        manufacturer?.let { put("manufacturer", it) }
        product?.let { put("product", it) }
    }
}

/** The driver's `connection`, as the Rust side sends it. Bluetooth ignores it. */
class SerialSettings(json: JSObject?) {
    val baudRate = json?.optInt("baud_rate", 9600) ?: 9600
    val dataBits = json?.optInt("data_bits", 8) ?: 8
    private val stop = json?.optInt("stop_bits", 1) ?: 1
    private val parityName = json?.optString("parity", "none") ?: "none"
    val flowControl = json?.optString("flow_control", "none") ?: "none"

    fun stopBits() = if (stop == 2) UsbSerialPort.STOPBITS_2 else UsbSerialPort.STOPBITS_1
    fun parity() = when (parityName) {
        "even" -> UsbSerialPort.PARITY_EVEN
        "odd" -> UsbSerialPort.PARITY_ODD
        else -> UsbSerialPort.PARITY_NONE
    }
}

/**
 * The Android transport. The Rust engine does the protocol: this only lists the devices a scale
 * could be on and moves bytes. Rust calls listPorts, open, write, read and close.
 */
@TauriPlugin(
    permissions = [
        // Android 12+: paired devices, connecting and scanning for Bluetooth LE scales.
        Permission(strings = [Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.BLUETOOTH_SCAN], alias = "bluetooth"),
        // Android 11 and older only ask for it to scan for Bluetooth LE devices.
        Permission(strings = [Manifest.permission.ACCESS_FINE_LOCATION], alias = "location"),
    ]
)
class WeighingScalePlugin(private val activity: Activity) : Plugin(activity) {

    private val usb by lazy { UsbPorts(activity.applicationContext) }
    private val bluetooth by lazy { BluetoothPorts(activity.applicationContext) }
    private val links = ConcurrentHashMap<String, Link>()
    // Opening and reading wait (on the scale, on the user's permission): never on the caller.
    private val work = Executors.newCachedThreadPool { r -> Thread(r, "weighing-scale").apply { isDaemon = true } }

    private val permissionAlias: String
        get() = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) "bluetooth" else "location"

    private fun bluetoothAllowed() = getPermissionState(permissionAlias) == PermissionState.GRANTED

    @Command
    fun listPorts(invoke: Invoke) {
        val state = getPermissionState(permissionAlias)
        if (state != PermissionState.GRANTED && state != PermissionState.DENIED) {
            // Asked once; if the user says no, USB keeps working.
            requestPermissionForAlias(permissionAlias, invoke, "listPortsAfterPermission")
            return
        }
        doListPorts(invoke)
    }

    @PermissionCallback
    fun listPortsAfterPermission(invoke: Invoke) = doListPorts(invoke)

    private fun doListPorts(invoke: Invoke) {
        work.execute {
            try {
                val ports = JSArray()
                usb.list().forEach { ports.put(it.toJson()) }
                // Before Android 12, paired devices need no runtime permission; scanning does.
                val listBluetooth = Build.VERSION.SDK_INT < Build.VERSION_CODES.S || bluetoothAllowed()
                if (listBluetooth) {
                    runCatching { bluetooth.list(scan = bluetoothAllowed()) }
                        .getOrNull()
                        ?.forEach { ports.put(it.toJson()) }
                }
                invoke.resolve(JSObject().apply { put("ports", ports) })
            } catch (e: Exception) {
                invoke.reject(e.message ?: e.toString())
            }
        }
    }

    @Command
    fun open(invoke: Invoke) {
        val args = invoke.getArgs()
        val port = args.getString("port")
        val settings = SerialSettings(args.getJSObject("connection"))
        if (!port.startsWith("usb:") && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && !bluetoothAllowed()) {
            invoke.reject("Bluetooth permission not granted")
            return
        }
        work.execute {
            try {
                val link = when {
                    port.startsWith("usb:") -> usb.open(port, settings)
                    port.startsWith("bt:") || port.startsWith("ble:") -> bluetooth.open(port)
                    else -> throw IllegalArgumentException("unknown port $port")
                }
                val handle = UUID.randomUUID().toString()
                links[handle] = link
                invoke.resolve(JSObject().apply { put("handle", handle) })
            } catch (e: Exception) {
                invoke.reject(e.message ?: e.toString())
            }
        }
    }

    @Command
    fun write(invoke: Invoke) {
        val args = invoke.getArgs()
        val link = links[args.getString("handle")]
        if (link == null) {
            invoke.reject("not open")
            return
        }
        val array = args.getJSONArray("data")
        val data = ByteArray(array.length()) { array.getInt(it).toByte() }
        work.execute {
            try {
                link.write(data)
                invoke.resolve()
            } catch (e: Exception) {
                invoke.reject(e.message ?: e.toString())
            }
        }
    }

    @Command
    fun read(invoke: Invoke) {
        val args = invoke.getArgs()
        val link = links[args.getString("handle")]
        if (link == null) {
            invoke.reject("not open")
            return
        }
        val max = args.optInt("max", 256)
        val timeout = args.optLong("timeoutMs", 100)
        work.execute {
            try {
                val bytes = link.read(max, timeout)
                val out = JSArray()
                bytes.forEach { out.put(it.toInt() and 0xFF) }
                invoke.resolve(JSObject().apply { put("data", out) })
            } catch (e: Exception) {
                invoke.reject(e.message ?: e.toString())
            }
        }
    }

    @Command
    fun close(invoke: Invoke) {
        val link = links.remove(invoke.getArgs().getString("handle"))
        work.execute {
            runCatching { link?.close() }
            invoke.resolve()
        }
    }
}
