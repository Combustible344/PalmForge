package com.palmforge.mvp

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max

class TouchpadView(context: Context, private val listener: Listener) : View(context) {
    interface Listener {
        fun onMove(dx: Float, dy: Float)
        fun onLeftClick()
        fun onRightClick()
        fun onScroll(ticks: Int)
        fun onLongPressStart()
        fun onLongPressEnd()
    }

    private val handler = Handler(Looper.getMainLooper())
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    private val longPressSlop = max(touchSlop, 16f * resources.displayMetrics.density)
    private val scrollStep = 28f * resources.displayMetrics.density
    private val doubleTapWindow = ViewConfiguration.getDoubleTapTimeout().toLong() + 60L

    private var downX = 0f
    private var downY = 0f
    private var lastX = 0f
    private var lastY = 0f
    private var downTime = 0L
    private var moved = false
    private var multiTouch = false
    private var twoFingerTap = false
    private var scrollMoved = false
    private var multiStartTime = 0L
    private var lastTwoFingerY = 0f
    private var scrollAccumulator = 0f
    private var dragActive = false
    private var dragFromDoubleTap = false
    private var lastTapUpAt = 0L

    private val longPressRunnable = Runnable {
        if (!multiTouch && !dragActive) {
            dragActive = true
            moved = true
            performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            listener.onLongPressStart()
        }
    }

    init {
        isClickable = true
        isFocusable = true
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                handler.removeCallbacks(longPressRunnable)
                val now = SystemClock.uptimeMillis()
                val isSecondTap = lastTapUpAt > 0L && now - lastTapUpAt in 1..doubleTapWindow
                lastTapUpAt = 0L

                downX = event.x
                downY = event.y
                lastX = event.x
                lastY = event.y
                downTime = now
                moved = false
                multiTouch = false
                twoFingerTap = false
                scrollMoved = false
                scrollAccumulator = 0f
                dragActive = false
                dragFromDoubleTap = false

                if (isSecondTap) {
                    // Hardware-style tap-drag: first tap positions, second touch-and-hold drags.
                    dragActive = true
                    dragFromDoubleTap = true
                    moved = true
                    listener.onLongPressStart()
                } else {
                    handler.postDelayed(longPressRunnable, LONG_PRESS_DELAY_MS)
                }
                return true
            }

            MotionEvent.ACTION_POINTER_DOWN -> {
                handler.removeCallbacks(longPressRunnable)
                lastTapUpAt = 0L
                if (dragActive) {
                    dragActive = false
                    dragFromDoubleTap = false
                    listener.onLongPressEnd()
                }
                if (event.pointerCount >= 2) {
                    multiTouch = true
                    moved = true
                    twoFingerTap = true
                    scrollMoved = false
                    multiStartTime = SystemClock.uptimeMillis()
                    lastTwoFingerY = (event.getY(0) + event.getY(1)) / 2f
                    scrollAccumulator = 0f
                }
                return true
            }

            MotionEvent.ACTION_MOVE -> {
                if (!multiTouch && event.pointerCount == 1) {
                    val dx = event.x - lastX
                    val dy = event.y - lastY
                    lastX = event.x
                    lastY = event.y

                    val distance = hypot(
                        (event.x - downX).toDouble(),
                        (event.y - downY).toDouble()
                    )
                    if (!moved && distance > touchSlop) {
                        moved = true
                    }
                    if (!dragActive && distance > longPressSlop) {
                        handler.removeCallbacks(longPressRunnable)
                    }
                    if (dx != 0f || dy != 0f) {
                        listener.onMove(dx, dy)
                    }
                } else if (event.pointerCount >= 2) {
                    multiTouch = true
                    val averageY = (event.getY(0) + event.getY(1)) / 2f
                    val dy = averageY - lastTwoFingerY
                    lastTwoFingerY = averageY
                    if (abs(dy) > 0.5f) {
                        scrollMoved = true
                        scrollAccumulator += dy
                        while (scrollAccumulator >= scrollStep) {
                            listener.onScroll(1)
                            scrollAccumulator -= scrollStep
                        }
                        while (scrollAccumulator <= -scrollStep) {
                            listener.onScroll(-1)
                            scrollAccumulator += scrollStep
                        }
                    }
                }
                return true
            }

            MotionEvent.ACTION_POINTER_UP -> {
                return true
            }

            MotionEvent.ACTION_UP -> {
                handler.removeCallbacks(longPressRunnable)
                val now = SystemClock.uptimeMillis()
                if (dragActive) {
                    dragActive = false
                    dragFromDoubleTap = false
                    moved = true
                    lastTapUpAt = 0L
                    listener.onLongPressEnd()
                } else if (multiTouch) {
                    if (twoFingerTap && !scrollMoved && now - multiStartTime < 420L) {
                        listener.onRightClick()
                    }
                    lastTapUpAt = 0L
                } else if (!moved && now - downTime < TAP_TIMEOUT_MS) {
                    listener.onLeftClick()
                    lastTapUpAt = now
                } else {
                    lastTapUpAt = 0L
                }
                return true
            }

            MotionEvent.ACTION_CANCEL -> {
                handler.removeCallbacks(longPressRunnable)
                lastTapUpAt = 0L
                if (dragActive) {
                    dragActive = false
                    dragFromDoubleTap = false
                    listener.onLongPressEnd()
                }
                moved = true
                multiTouch = true
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun onDetachedFromWindow() {
        handler.removeCallbacks(longPressRunnable)
        if (dragActive) {
            dragActive = false
            dragFromDoubleTap = false
            listener.onLongPressEnd()
        }
        super.onDetachedFromWindow()
    }

    companion object {
        private const val LONG_PRESS_DELAY_MS = 320L
        private const val TAP_TIMEOUT_MS = 360L
    }
}
