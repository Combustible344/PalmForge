package com.palmforge.mvp

import android.os.Handler
import android.os.Looper
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.SocketTimeoutException
import java.util.Collections

/**
 * Finds PalmForge hosts on the local network using a UDP broadcast.
 *
 * The host listens on UDP 47801 and answers with its TCP port and computer name.
 * Replies are ordinary unicast datagrams to our ephemeral socket, so no
 * multicast lock or extra Android permission is needed.
 */
class LanDiscovery {
    data class FoundHost(val address: String, val port: Int, val name: String)

    interface Listener {
        fun onStarted()
        fun onFound(hosts: List<FoundHost>)
        fun onFinished(hosts: List<FoundHost>, error: String?)
    }

    private val mainHandler = Handler(Looper.getMainLooper())

    @Volatile
    private var generation = 0

    @Volatile
    private var running = false

    @Volatile
    private var socket: DatagramSocket? = null

    fun start(
        listener: Listener,
        port: Int = DISCOVERY_PORT,
        timeoutMs: Long = DEFAULT_TIMEOUT_MS
    ) {
        cancel()
        val myGeneration = ++generation
        running = true
        mainHandler.post {
            if (generation == myGeneration) listener.onStarted()
        }
        val worker = Thread(
            { scan(myGeneration, listener, port, timeoutMs) },
            "palmforge-discovery"
        ).apply { isDaemon = true }
        worker.start()
    }

    fun cancel() {
        generation++
        running = false
        try {
            socket?.close()
        } catch (_: Exception) {
        }
        socket = null
    }

    private fun scan(
        myGeneration: Int,
        listener: Listener,
        port: Int,
        timeoutMs: Long
    ) {
        val found = LinkedHashMap<String, FoundHost>()
        var error: String? = null
        var scanSocket: DatagramSocket? = null
        try {
            if (generation != myGeneration || !running) return
            scanSocket = DatagramSocket()
            socket = scanSocket
            scanSocket.broadcast = true
            scanSocket.soTimeout = 150

            val request = REQUEST.toByteArray(Charsets.UTF_8)
            var sent = 0
            for (target in broadcastTargets()) {
                try {
                    scanSocket.send(DatagramPacket(request, request.size, target, port))
                    sent++
                } catch (_: Exception) {
                    // Try the other interface broadcasts; one may still work.
                }
            }
            if (sent == 0) {
                error = "无法发送局域网搜索请求，请检查 Wi-Fi 连接"
            } else {
                val deadline = System.nanoTime() + timeoutMs * 1_000_000L
                while (running && generation == myGeneration && System.nanoTime() < deadline) {
                    val buffer = ByteArray(512)
                    val packet = DatagramPacket(buffer, buffer.size)
                    try {
                        scanSocket.receive(packet)
                    } catch (_: SocketTimeoutException) {
                        continue
                    } catch (receiveError: Exception) {
                        if (!running || generation != myGeneration) break
                        throw receiveError
                    }

                    val host = parseReply(packet) ?: continue
                    val key = "${host.address}:${host.port}"
                    if (found.put(key, host) == null) {
                        val snapshot = found.values.toList()
                        mainHandler.post {
                            if (generation == myGeneration && running) listener.onFound(snapshot)
                        }
                    }
                }
            }
        } catch (scanError: Exception) {
            if (running && generation == myGeneration) {
                error = scanError.message?.takeIf { it.isNotBlank() } ?: "局域网搜索失败"
            }
        } finally {
            try {
                scanSocket?.close()
            } catch (_: Exception) {
            }
            if (generation == myGeneration) {
                socket = null
                running = false
                val snapshot = found.values.toList()
                mainHandler.post {
                    if (generation == myGeneration) listener.onFinished(snapshot, error)
                }
            }
        }
    }

    private fun broadcastTargets(): Set<InetAddress> {
        val targets = linkedSetOf<InetAddress>()
        try {
            targets.add(InetAddress.getByName("255.255.255.255"))
        } catch (_: Exception) {
        }
        try {
            val interfaces = NetworkInterface.getNetworkInterfaces() ?: return targets
            for (networkInterface in Collections.list(interfaces)) {
                if (!networkInterface.isUp || networkInterface.isLoopback) continue
                for (address in networkInterface.interfaceAddresses) {
                    val broadcast = address.broadcast ?: continue
                    targets.add(broadcast)
                }
            }
        } catch (_: Exception) {
            // Limited broadcast still remains in the target list.
        }
        return targets
    }

    private fun parseReply(packet: DatagramPacket): FoundHost? {
        val text = String(
            packet.data,
            packet.offset,
            packet.length,
            Charsets.UTF_8
        ).trim()
        val parts = text.split(' ', limit = 3)
        if (parts.size < 3 || parts[0] != RESPONSE_PREFIX) return null
        val port = parts[1].toIntOrNull() ?: return null
        if (port !in 1..65535) return null
        val address = packet.address?.hostAddress ?: return null
        if (address.contains(':')) return null
        val name = parts[2].trim().ifEmpty { "PalmForge 主机" }
        return FoundHost(address, port, name)
    }

    companion object {
        const val DISCOVERY_PORT = 47801
        private const val DEFAULT_TIMEOUT_MS = 2500L
        private const val REQUEST = "PALMFORGE_DISCOVER_V1"
        private const val RESPONSE_PREFIX = "PALMFORGE_HOST_V1"
    }
}
