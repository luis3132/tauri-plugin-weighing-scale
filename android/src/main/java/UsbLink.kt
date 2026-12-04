package com.luis3132.weighing_scale

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbManager
import android.os.Build
import androidx.core.content.ContextCompat
import com.hoho.android.usbserial.driver.UsbSerialDriver
import com.hoho.android.usbserial.driver.UsbSerialPort
import com.hoho.android.usbserial.driver.UsbSerialProber
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * USB scales and USB-serial adapters (CH340, CP210x, FTDI, PL2303, CDC-ACM), through
 * usb-serial-for-android.
 *
 * Port names are `usb:<VID>:<PID>` (hex), plus `#<n>` when several identical devices are
 * plugged in and `/<i>` for the i-th port of a multi-port adapter. They don't depend on the USB
 * bus address, so the same scale keeps its name when it is unplugged and plugged back in.
 */
class UsbPorts(private val context: Context) {

    private val manager: UsbManager
        get() = context.getSystemService(Context.USB_SERVICE) as UsbManager

    private data class Entry(val name: String, val driver: UsbSerialDriver, val portIndex: Int)

    private fun entries(): List<Entry> {
        val drivers = UsbSerialProber.getDefaultProber().findAllDrivers(manager)
            .sortedBy { it.device.deviceName }
        val seen = HashMap<String, Int>()
        val out = ArrayList<Entry>()
        for (driver in drivers) {
            val d = driver.device
            val base = "usb:%04X:%04X".format(d.vendorId, d.productId)
            val n = (seen[base] ?: 0) + 1
            seen[base] = n
            val name = if (n == 1) base else "$base#$n"
            driver.ports.forEachIndexed { i, _ ->
                out.add(Entry(if (driver.ports.size == 1) name else "$name/$i", driver, i))
            }
        }
        return out
    }

    fun list(): List<PortEntry> = entries().map { e ->
        val d = e.driver.device
        PortEntry(
            name = e.name,
            kind = "usb",
            vid = "%04X".format(d.vendorId),
            pid = "%04X".format(d.productId),
            // Reading the serial number needs the USB permission on Android 10+.
            serialNumber = if (manager.hasPermission(d)) runCatching { d.serialNumber }.getOrNull() else null,
            manufacturer = d.manufacturerName,
            product = d.productName,
        )
    }

    fun open(name: String, settings: SerialSettings): Link {
        val entry = entries().firstOrNull { it.name == name }
            ?: throw IllegalStateException("$name is not plugged in")
        val device = entry.driver.device
        if (!manager.hasPermission(device)) requestPermission(device)
        if (!manager.hasPermission(device)) {
            throw SecurityException("USB permission for $name was not granted")
        }
        val connection = manager.openDevice(device)
            ?: throw IllegalStateException("can't open $name")
        val port = entry.driver.ports[entry.portIndex]
        try {
            port.open(connection)
            port.setParameters(settings.baudRate, settings.dataBits, settings.stopBits(), settings.parity())
            runCatching {
                port.setFlowControl(
                    when (settings.flowControl) {
                        "hardware" -> UsbSerialPort.FlowControl.RTS_CTS
                        "software" -> UsbSerialPort.FlowControl.XON_XOFF
                        else -> UsbSerialPort.FlowControl.NONE
                    }
                )
            }
            // Many scales and adapters only talk once DTR/RTS are up, as on desktop.
            runCatching { port.dtr = true }
            runCatching { port.rts = true }
        } catch (e: Exception) {
            runCatching { port.close() }
            throw e
        }
        return UsbLink(port)
    }

    private fun requestPermission(device: UsbDevice) {
        val latch = CountDownLatch(1)
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(ctx: Context, intent: Intent) {
                if (intent.action == ACTION_USB_PERMISSION) latch.countDown()
            }
        }
        ContextCompat.registerReceiver(
            context, receiver, IntentFilter(ACTION_USB_PERMISSION), ContextCompat.RECEIVER_NOT_EXPORTED
        )
        try {
            val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
            } else {
                PendingIntent.FLAG_UPDATE_CURRENT
            }
            val intent = Intent(ACTION_USB_PERMISSION).setPackage(context.packageName)
            manager.requestPermission(device, PendingIntent.getBroadcast(context, 0, intent, flags))
            latch.await(PERMISSION_TIMEOUT_SECONDS, TimeUnit.SECONDS)
        } finally {
            runCatching { context.unregisterReceiver(receiver) }
        }
    }

    companion object {
        private const val ACTION_USB_PERMISSION = "com.luis3132.weighing_scale.USB_PERMISSION"
        private const val PERMISSION_TIMEOUT_SECONDS = 60L
    }
}

private class UsbLink(private val port: UsbSerialPort) : Link {
    private val inbox = Inbox()
    @Volatile private var open = true

    private val reader = Thread {
        // A buffer of at least one USB packet: some adapters fail reads smaller than that.
        val buf = ByteArray(maxOf(64, port.readEndpoint?.maxPacketSize ?: 64))
        while (open) {
            try {
                val n = port.read(buf, READ_TIMEOUT_MS)
                inbox.push(buf, n)
            } catch (e: Exception) {
                if (open) inbox.fail(e)
                break
            }
        }
    }.apply {
        isDaemon = true
        name = "weighing-scale-usb"
        start()
    }

    override fun write(data: ByteArray) {
        port.write(data, WRITE_TIMEOUT_MS)
    }

    override fun read(max: Int, timeoutMs: Long): ByteArray = inbox.take(max, timeoutMs)

    override fun close() {
        open = false
        runCatching { port.close() }
        runCatching { reader.join(1000) }
    }

    companion object {
        private const val READ_TIMEOUT_MS = 200
        private const val WRITE_TIMEOUT_MS = 2000
    }
}
