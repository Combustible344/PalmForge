package com.palmforge.mvp

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.os.Process
import kotlin.math.max
import kotlin.math.min

class MicCapture(
    private val onFrame: (ByteArray) -> Unit,
    private val onUnexpectedStop: (String) -> Unit
) {
    @Volatile
    private var running = false

    private var thread: Thread? = null
    private var record: AudioRecord? = null

    @SuppressLint("MissingPermission")
    fun start(): Boolean {
        if (running) return true

        val minBuffer = AudioRecord.getMinBufferSize(
            SAMPLE_RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT
        )
        if (minBuffer <= 0) return false

        val audioRecord = AudioRecord(
            MediaRecorder.AudioSource.MIC,
            SAMPLE_RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
            // Extra slack absorbs scheduling jitter; reads still deliver one
            // 20 ms frame at a time, so this does not quantize the audio path.
            max(minBuffer, FRAME_BYTES * 6)
        )
        if (audioRecord.state != AudioRecord.STATE_INITIALIZED) {
            audioRecord.release()
            return false
        }

        try {
            audioRecord.startRecording()
        } catch (_: Exception) {
            audioRecord.release()
            return false
        }
        if (audioRecord.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
            audioRecord.release()
            return false
        }

        record = audioRecord
        running = true
        val worker = Thread({ captureLoop(audioRecord) }, "palmforge-mic")
        worker.isDaemon = true
        thread = worker
        worker.start()
        return true
    }

    private fun captureLoop(audioRecord: AudioRecord) {
        try {
            Process.setThreadPriority(Process.THREAD_PRIORITY_AUDIO)
        } catch (_: Exception) {
        }

        val frame = ByteArray(FRAME_BYTES)
        var offset = 0
        var firstFrame = true
        var unexpected: String? = null
        try {
            while (running) {
                val read = audioRecord.read(frame, offset, frame.size - offset)
                if (read > 0) {
                    offset += read
                    if (offset >= frame.size) {
                        if (firstFrame) {
                            applyFadeIn(frame, FADE_IN_SAMPLES)
                            firstFrame = false
                        }
                        onFrame(frame.copyOf())
                        offset = 0
                    }
                } else if (read < 0) {
                    if (running) unexpected = "AudioRecord read error $read"
                    break
                }
            }
        } catch (error: Exception) {
            if (running) unexpected = error.message ?: "Audio capture error"
        } finally {
            running = false
            try {
                audioRecord.stop()
            } catch (_: Exception) {
            }
            try {
                audioRecord.release()
            } catch (_: Exception) {
            }
            record = null
            if (unexpected != null) {
                val message = unexpected
                Handler(Looper.getMainLooper()).post { onUnexpectedStop(message) }
            }
        }
    }

    fun stop() {
        if (!running && thread == null) return
        running = false
        try {
            record?.stop()
        } catch (_: Exception) {
        }
        val worker = thread
        thread = null
        try {
            worker?.join(500)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        }
        record = null
    }

    /** A 5 ms ramp avoids an audible click when AudioRecord starts capturing. */
    private fun applyFadeIn(pcm: ByteArray, fadeSamples: Int) {
        val count = min(fadeSamples, pcm.size / 2)
        for (index in 0 until count) {
            val low = pcm[index * 2].toInt() and 0xFF
            val high = pcm[index * 2 + 1].toInt()
            val sample = ((high shl 8) or low).toShort().toInt()
            val scaled = sample * index / count
            pcm[index * 2] = (scaled and 0xFF).toByte()
            pcm[index * 2 + 1] = ((scaled shr 8) and 0xFF).toByte()
        }
    }

    companion object {
        const val SAMPLE_RATE = 16_000
        const val FRAME_SAMPLES = 320
        const val FRAME_BYTES = FRAME_SAMPLES * 2
        private const val FADE_IN_SAMPLES = 80
    }
}
