package com.palmforge.mvp

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.view.HapticFeedbackConstants
import android.view.View
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.sin

/**
 * Round top-bar control with a hand-drawn vector icon instead of an emoji.
 * Drawing the glyphs directly keeps the three buttons visually consistent at
 * every density and lets the microphone button switch to a red active state.
 */
class CircleIconButton(context: Context) : View(context) {
    enum class Icon { MICROPHONE, KEYBOARD, SETTINGS }

    var icon: Icon = Icon.MICROPHONE
        set(value) {
            if (field != value) {
                field = value
                updateBackground()
                invalidate()
            }
        }

    var active: Boolean = false
        set(value) {
            if (field != value) {
                field = value
                updateBackground()
                invalidate()
            }
        }

    private val density = resources.displayMetrics.density
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
    }
    private val shape = GradientDrawable().apply {
        shape = GradientDrawable.OVAL
        orientation = GradientDrawable.Orientation.TOP_BOTTOM
    }
    private val bounds = RectF()
    private var unit = 1f

    init {
        background = shape
        isClickable = true
        isFocusable = true
        elevation = dp(2).toFloat()
        updateBackground()
    }

    override fun drawableStateChanged() {
        super.drawableStateChanged()
        updateBackground()
    }

    private fun updateBackground() {
        val colors = when {
            active && icon == Icon.MICROPHONE -> intArrayOf(
                if (isPressed) Color.rgb(255, 112, 112) else Color.rgb(255, 82, 82),
                if (isPressed) Color.rgb(211, 47, 47) else Color.rgb(183, 28, 28)
            )
            isPressed -> intArrayOf(
                Color.argb(92, 255, 255, 255),
                Color.argb(58, 255, 255, 255)
            )
            else -> intArrayOf(
                Color.argb(44, 255, 255, 255),
                Color.argb(18, 255, 255, 255)
            )
        }
        shape.setColors(colors)
        shape.setStroke(
            dp(1).coerceAtLeast(1),
            when {
                active && icon == Icon.MICROPHONE -> Color.argb(130, 255, 255, 255)
                isPressed -> Color.argb(86, 255, 255, 255)
                else -> Color.argb(40, 255, 255, 255)
            }
        )
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        unit = min(width, height) / 46f
        val cx = width / 2f
        val cy = height / 2f
        val foreground = if (active) Color.WHITE else Color.rgb(238, 238, 238)
        strokePaint.color = foreground
        fillPaint.color = foreground
        strokePaint.strokeWidth = 1.9f * unit
        when (icon) {
            Icon.MICROPHONE -> drawMicrophone(canvas, cx, cy)
            Icon.KEYBOARD -> drawKeyboard(canvas, cx, cy)
            Icon.SETTINGS -> drawSettings(canvas, cx, cy)
        }
    }

    private fun drawMicrophone(canvas: Canvas, cx: Float, cy: Float) {
        val u = unit
        canvas.drawRoundRect(
            cx - 3.6f * u,
            cy - 9.0f * u,
            cx + 3.6f * u,
            cy + 0.9f * u,
            3.6f * u,
            3.6f * u,
            fillPaint
        )
        bounds.set(cx - 6.4f * u, cy - 4.2f * u, cx + 6.4f * u, cy + 6.4f * u)
        canvas.drawArc(bounds, 0f, 180f, false, strokePaint)
        canvas.drawLine(cx, cy + 6.4f * u, cx, cy + 9.8f * u, strokePaint)
        canvas.drawLine(
            cx - 4.2f * u,
            cy + 9.8f * u,
            cx + 4.2f * u,
            cy + 9.8f * u,
            strokePaint
        )
    }

    private fun drawKeyboard(canvas: Canvas, cx: Float, cy: Float) {
        val u = unit
        bounds.set(cx - 9.6f * u, cy - 5.6f * u, cx + 9.6f * u, cy + 5.6f * u)
        canvas.drawRoundRect(bounds, 2.2f * u, 2.2f * u, strokePaint)

        val keyRadius = 0.95f * u
        val columns = floatArrayOf(-5.3f, -1.8f, 1.8f, 5.3f)
        for (row in floatArrayOf(-2.3f, 0.3f)) {
            for (column in columns) {
                canvas.drawCircle(cx + column * u, cy + row * u, keyRadius, fillPaint)
            }
        }
        for (column in floatArrayOf(-6.2f, 6.2f)) {
            canvas.drawCircle(cx + column * u, cy + 3.1f * u, 0.78f * u, fillPaint)
        }
        canvas.drawLine(
            cx - 4.0f * u,
            cy + 3.1f * u,
            cx + 4.0f * u,
            cy + 3.1f * u,
            strokePaint
        )
    }

    private fun drawSettings(canvas: Canvas, cx: Float, cy: Float) {
        val u = unit
        strokePaint.strokeWidth = 2.2f * u
        for (index in 0 until 8) {
            val angle = Math.toRadians(index * 45.0)
            val cosAngle = cos(angle).toFloat()
            val sinAngle = sin(angle).toFloat()
            canvas.drawLine(
                cx + cosAngle * 5.4f * u,
                cy + sinAngle * 5.4f * u,
                cx + cosAngle * 7.5f * u,
                cy + sinAngle * 7.5f * u,
                strokePaint
            )
        }
        strokePaint.strokeWidth = 2.1f * u
        canvas.drawCircle(cx, cy, 4.5f * u, strokePaint)
        canvas.drawCircle(cx, cy, 1.55f * u, fillPaint)
    }

    override fun performClick(): Boolean {
        val handled = super.performClick()
        if (handled) {
            performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        }
        return handled
    }

    private fun dp(value: Int): Int = (value * density + 0.5f).toInt()
}
