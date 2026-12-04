package com.luis3132.weighing_scale

import java.io.ByteArrayOutputStream

/**
 * An open connection to a scale. The Rust engine reads and writes raw bytes; the link only
 * moves them. Every link fills an [Inbox] from its own thread (or from Bluetooth callbacks),
 * so [read] works the same with USB, Bluetooth classic and Bluetooth LE.
 */
interface Link {
    fun write(data: ByteArray)

    /** Waits up to [timeoutMs] for bytes and returns at most [max]; empty if none came. */
    fun read(max: Int, timeoutMs: Long): ByteArray

    fun close()
}

/** Bytes received and not read yet. Thread-safe. */
class Inbox {
    private val lock = Object()
    private val buffer = ByteArrayOutputStream()
    private var pending = ByteArray(0)
    @Volatile private var failure: Exception? = null

    fun push(data: ByteArray, len: Int = data.size) {
        if (len <= 0) return
        synchronized(lock) {
            buffer.write(data, 0, len)
            // Nobody reads a scale that is never asked: don't grow without limit.
            if (buffer.size() > MAX_BUFFERED) {
                val all = buffer.toByteArray()
                buffer.reset()
                buffer.write(all, all.size - MAX_BUFFERED / 2, MAX_BUFFERED / 2)
            }
            lock.notifyAll()
        }
    }

    /** The connection is gone: the next [take] fails with [error]. */
    fun fail(error: Exception) {
        synchronized(lock) {
            failure = error
            lock.notifyAll()
        }
    }

    fun take(max: Int, timeoutMs: Long): ByteArray {
        val deadline = System.currentTimeMillis() + timeoutMs
        synchronized(lock) {
            while (pending.isEmpty() && buffer.size() == 0) {
                failure?.let { throw it }
                val left = deadline - System.currentTimeMillis()
                if (left <= 0) return ByteArray(0)
                lock.wait(left)
            }
            if (pending.isEmpty()) {
                pending = buffer.toByteArray()
                buffer.reset()
            }
            val n = minOf(max, pending.size)
            val out = pending.copyOfRange(0, n)
            pending = pending.copyOfRange(n, pending.size)
            return out
        }
    }

    companion object {
        private const val MAX_BUFFERED = 64 * 1024
    }
}
