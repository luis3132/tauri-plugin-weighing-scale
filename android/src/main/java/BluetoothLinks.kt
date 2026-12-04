package com.luis3132.weighing_scale

import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.BluetoothSocket
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.os.Build
import android.os.ParcelUuid
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Bluetooth scales.
 *
 * - `bt:<MAC>`: Bluetooth classic, serial port profile (HC-05 style modules). The scale must be
 *   paired in the system settings first.
 * - `ble:<MAC>`: Bluetooth LE serial modules (HM-10, Nordic UART, Microchip, FFF0). Paired ones
 *   are listed, and the ones advertising a serial service nearby.
 *
 * The permission checks are done by the plugin before calling here.
 */
@SuppressLint("MissingPermission")
class BluetoothPorts(private val context: Context) {

    private val adapter: BluetoothAdapter?
        get() = (context.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager)?.adapter

    /** Paired devices, and BLE serial modules found by a short scan when [scan] is true. */
    fun list(scan: Boolean): List<PortEntry> {
        val a = adapter ?: return emptyList()
        if (!a.isEnabled) return emptyList()
        val out = LinkedHashMap<String, PortEntry>()
        for (d in runCatching { a.bondedDevices }.getOrNull().orEmpty()) {
            val ble = d.type == BluetoothDevice.DEVICE_TYPE_LE
            val name = (if (ble) "ble:" else "bt:") + d.address
            out[name] = PortEntry(name = name, kind = "bluetooth", product = d.name)
        }
        if (scan) {
            for ((address, label) in scanSerialModules(a)) {
                val name = "ble:$address"
                if (!out.containsKey(name)) {
                    out[name] = PortEntry(name = name, kind = "bluetooth", product = label)
                }
            }
        }
        return out.values.toList()
    }

    private fun scanSerialModules(a: BluetoothAdapter): Map<String, String?> {
        val scanner = a.bluetoothLeScanner ?: return emptyMap()
        val found = ConcurrentHashMap<String, String>()
        val callback = object : ScanCallback() {
            override fun onScanResult(callbackType: Int, result: ScanResult) {
                found[result.device.address] = result.scanRecord?.deviceName ?: result.device.name ?: ""
            }
        }
        val filters = BleUart.SERVICES.map { ScanFilter.Builder().setServiceUuid(ParcelUuid(it.service)).build() }
        val settings = ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build()
        runCatching { scanner.startScan(filters, settings, callback) }.onFailure { return emptyMap() }
        Thread.sleep(SCAN_MS)
        runCatching { scanner.stopScan(callback) }
        return found.mapValues { it.value.ifEmpty { null } }
    }

    fun open(name: String): Link {
        val a = adapter ?: throw IllegalStateException("this device has no Bluetooth")
        if (!a.isEnabled) throw IllegalStateException("Bluetooth is turned off")
        val address = name.substringAfter(':')
        val device = a.getRemoteDevice(address)
        // Discovery slows down or breaks new connections.
        runCatching { a.cancelDiscovery() }
        return if (name.startsWith("ble:")) BleLink.connect(context, device) else SppLink.connect(device)
    }

    companion object {
        private const val SCAN_MS = 2500L
    }
}

@SuppressLint("MissingPermission")
private class SppLink(private val socket: BluetoothSocket) : Link {
    private val inbox = Inbox()
    @Volatile private var open = true

    private val reader = Thread {
        val buf = ByteArray(256)
        val input = socket.inputStream
        while (open) {
            try {
                val n = input.read(buf)
                if (n < 0) throw java.io.IOException("the scale closed the connection")
                inbox.push(buf, n)
            } catch (e: Exception) {
                if (open) inbox.fail(e)
                break
            }
        }
    }.apply {
        isDaemon = true
        name = "weighing-scale-bt"
        start()
    }

    override fun write(data: ByteArray) {
        socket.outputStream.write(data)
        socket.outputStream.flush()
    }

    override fun read(max: Int, timeoutMs: Long): ByteArray = inbox.take(max, timeoutMs)

    override fun close() {
        open = false
        runCatching { socket.close() }
        runCatching { reader.join(1000) }
    }

    companion object {
        private val SPP_UUID: UUID = UUID.fromString("00001101-0000-1000-8000-00805F9B34FB")

        fun connect(device: BluetoothDevice): Link {
            val socket = try {
                device.createRfcommSocketToServiceRecord(SPP_UUID).also { it.connect() }
            } catch (first: Exception) {
                // Some cheap modules only accept the insecure socket.
                try {
                    device.createInsecureRfcommSocketToServiceRecord(SPP_UUID).also { it.connect() }
                } catch (_: Exception) {
                    throw first
                }
            }
            return SppLink(socket)
        }
    }
}

/** The serial-over-BLE services cheap modules use: where to write, where the scale's bytes come. */
object BleUart {
    class Service(val service: UUID, val rx: UUID?, val tx: UUID?)

    private fun u(s: String) = UUID.fromString(s)
    private fun short(x: String) = u("0000$x-0000-1000-8000-00805F9B34FB")

    val SERVICES = listOf(
        // Nordic UART: write to RX, the module notifies on TX.
        Service(u("6E400001-B5A3-F393-E0A9-E50E24DCCA9E"), u("6E400002-B5A3-F393-E0A9-E50E24DCCA9E"), u("6E400003-B5A3-F393-E0A9-E50E24DCCA9E")),
        // HM-10 / CC254x: one characteristic for both.
        Service(short("FFE0"), short("FFE1"), short("FFE1")),
        // Microchip / ISSC transparent UART.
        Service(u("49535343-FE7D-4AE5-8FA9-9FAFD205E455"), u("49535343-8841-43F4-A8D4-ECBE34729BB3"), u("49535343-1E4D-4BD9-BA61-23C647249616")),
        // Common on cheap modules: FFF1 notifies, FFF2 is written.
        Service(short("FFF0"), short("FFF2"), short("FFF1")),
    )

    val CCCD: UUID = short("2902")
}

@SuppressLint("MissingPermission")
private class BleLink(context: Context, device: BluetoothDevice) : Link {
    private val inbox = Inbox()
    private var gatt: BluetoothGatt? = null
    private var writeChar: BluetoothGattCharacteristic? = null
    private val ready = CountDownLatch(1)
    @Volatile private var setupError: Exception? = null
    @Volatile private var writeDone = CountDownLatch(0)
    @Volatile private var mtuPayload = 20
    @Volatile private var open = true

    private val callback = object : BluetoothGattCallback() {
        override fun onConnectionStateChange(g: BluetoothGatt, status: Int, newState: Int) {
            if (newState == BluetoothProfile.STATE_CONNECTED) {
                if (!g.requestMtu(185)) g.discoverServices()
            } else if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                val e = java.io.IOException("the scale disconnected")
                if (ready.count > 0) fail(e) else if (open) inbox.fail(e)
            }
        }

        override fun onMtuChanged(g: BluetoothGatt, mtu: Int, status: Int) {
            if (status == BluetoothGatt.GATT_SUCCESS) mtuPayload = mtu - 3
            g.discoverServices()
        }

        override fun onServicesDiscovered(g: BluetoothGatt, status: Int) {
            for (s in BleUart.SERVICES) {
                val service = g.getService(s.service) ?: continue
                val chars = service.characteristics
                val notify = chars.firstOrNull { it.uuid == s.tx && it.canNotify() } ?: chars.firstOrNull { it.canNotify() }
                val write = chars.firstOrNull { it.uuid == s.rx && it.canWrite() } ?: chars.firstOrNull { it.canWrite() }
                if (notify == null || write == null) continue
                writeChar = write
                g.setCharacteristicNotification(notify, true)
                val cccd = notify.getDescriptor(BleUart.CCCD)
                if (cccd == null) {
                    ready.countDown()
                    return
                }
                val value = if (notify.properties and BluetoothGattCharacteristic.PROPERTY_NOTIFY != 0) {
                    BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                } else {
                    BluetoothGattDescriptor.ENABLE_INDICATION_VALUE
                }
                if (Build.VERSION.SDK_INT >= 33) {
                    g.writeDescriptor(cccd, value)
                } else {
                    @Suppress("DEPRECATION")
                    cccd.value = value
                    @Suppress("DEPRECATION")
                    g.writeDescriptor(cccd)
                }
                return
            }
            fail(IllegalStateException("this Bluetooth LE device has no serial service a scale would use"))
        }

        override fun onDescriptorWrite(g: BluetoothGatt, d: BluetoothGattDescriptor, status: Int) {
            ready.countDown()
        }

        override fun onCharacteristicWrite(g: BluetoothGatt, c: BluetoothGattCharacteristic, status: Int) {
            writeDone.countDown()
        }

        @Deprecated("Android 12 and older")
        override fun onCharacteristicChanged(g: BluetoothGatt, c: BluetoothGattCharacteristic) {
            @Suppress("DEPRECATION")
            c.value?.let { inbox.push(it) }
        }

        override fun onCharacteristicChanged(g: BluetoothGatt, c: BluetoothGattCharacteristic, value: ByteArray) {
            inbox.push(value)
        }
    }

    init {
        @Suppress("DEPRECATION")
        gatt = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            device.connectGatt(context, false, callback, BluetoothDevice.TRANSPORT_LE)
        } else {
            device.connectGatt(context, false, callback)
        }
    }

    private fun fail(e: Exception) {
        setupError = e
        ready.countDown()
    }

    private fun waitReady() {
        if (!ready.await(CONNECT_TIMEOUT_S, TimeUnit.SECONDS)) {
            close()
            throw IllegalStateException("the Bluetooth LE device didn't answer")
        }
        setupError?.let {
            close()
            throw it
        }
    }

    override fun write(data: ByteArray) {
        val g = gatt ?: throw IllegalStateException("closed")
        val c = writeChar ?: throw IllegalStateException("not connected")
        val withResponse = c.properties and BluetoothGattCharacteristic.PROPERTY_WRITE_NO_RESPONSE == 0
        val type = if (withResponse) {
            BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
        } else {
            BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
        }
        var offset = 0
        while (offset < data.size) {
            val chunk = data.copyOfRange(offset, minOf(data.size, offset + mtuPayload))
            writeDone = CountDownLatch(1)
            val ok = if (Build.VERSION.SDK_INT >= 33) {
                g.writeCharacteristic(c, chunk, type) == BluetoothGatt.GATT_SUCCESS
            } else {
                @Suppress("DEPRECATION")
                c.writeType = type
                @Suppress("DEPRECATION")
                c.value = chunk
                @Suppress("DEPRECATION")
                g.writeCharacteristic(c)
            }
            if (!ok) throw java.io.IOException("Bluetooth LE write failed")
            // Android calls back for both write types: wait, so writes don't overlap.
            writeDone.await(2, TimeUnit.SECONDS)
            offset += chunk.size
        }
    }

    override fun read(max: Int, timeoutMs: Long): ByteArray = inbox.take(max, timeoutMs)

    override fun close() {
        open = false
        gatt?.let {
            runCatching { it.disconnect() }
            runCatching { it.close() }
        }
        gatt = null
    }

    companion object {
        private const val CONNECT_TIMEOUT_S = 15L

        fun connect(context: Context, device: BluetoothDevice): Link =
            BleLink(context, device).also { it.waitReady() }
    }
}

private fun BluetoothGattCharacteristic.canNotify() =
    properties and (BluetoothGattCharacteristic.PROPERTY_NOTIFY or BluetoothGattCharacteristic.PROPERTY_INDICATE) != 0

private fun BluetoothGattCharacteristic.canWrite() =
    properties and (BluetoothGattCharacteristic.PROPERTY_WRITE or BluetoothGattCharacteristic.PROPERTY_WRITE_NO_RESPONSE) != 0
