package com.palmforge.mvp

import android.os.Handler
import android.os.Looper
import java.io.BufferedReader
import java.io.BufferedWriter
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class NetworkClient(private val listener: Listener) {
    interface Listener {
        fun onConnected()
        fun onDisconnected(reason: String)
    }

    private val mainHandler = Handler(Looper.getMainLooper())
    private val executor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "palmforge-net").apply { isDaemon = true }
    }
    private val queue = LinkedBlockingQueue<String>()

    @Volatile
    private var generation = 0

    @Volatile
    private var running = false

    @Volatile
    private var socket: Socket? = null

    fun connect(host: String, port: Int, deviceName: String) {
        resetCurrent()
        val myGeneration = ++generation
        running = true

        executor.execute {
            var currentSocket: Socket? = null
            try {
                currentSocket = Socket()
                currentSocket.tcpNoDelay = true
                currentSocket.connect(InetSocketAddress(host, port), 5000)

                val writer = BufferedWriter(
                    OutputStreamWriter(currentSocket.getOutputStream(), Charsets.UTF_8),
                    8192
                )
                val reader = BufferedReader(
                    InputStreamReader(currentSocket.getInputStream(), Charsets.UTF_8)
                )

                writer.write("HELLO $deviceName\n")
                writer.flush()

                currentSocket.soTimeout = 6000
                val response = reader.readLine()
                currentSocket.soTimeout = 0
                if (response != "OK") {
                    throw IllegalStateException(if (response == "NO") "主机拒绝连接" else "主机没有正确响应")
                }

                if (!running || generation != myGeneration) {
                    currentSocket.close()
                    return@execute
                }

                socket = currentSocket
                mainHandler.post {
                    if (generation == myGeneration) listener.onConnected()
                }

                while (running && generation == myGeneration) {
                    val line = queue.poll(100, TimeUnit.MILLISECONDS) ?: continue
                    writer.write(line)
                    writer.newLine()
                    writer.flush()
                }
            } catch (error: Exception) {
                if (generation == myGeneration && running) {
                    running = false
                    val reason = error.message?.takeIf { it.isNotBlank() }
                        ?: error.javaClass.simpleName
                    mainHandler.post {
                        if (generation == myGeneration) listener.onDisconnected(reason)
                    }
                }
            } finally {
                try {
                    currentSocket?.close()
                } catch (_: Exception) {
                }
                if (generation == myGeneration) {
                    socket = null
                    running = false
                }
            }
        }
    }

    fun send(line: String) {
        if (running) {
            queue.offer(line)
        }
    }

    fun disconnect() {
        resetCurrent()
    }

    private fun resetCurrent() {
        generation++
        running = false
        val current = socket
        socket = null
        try {
            current?.close()
        } catch (_: Exception) {
        }
        queue.clear()
    }
}
