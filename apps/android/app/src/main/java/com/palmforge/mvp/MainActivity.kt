package com.palmforge.mvp

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.SharedPreferences
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.InputFilter
import android.text.InputType
import android.text.SpannableString
import android.text.Spanned
import android.text.style.StyleSpan
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.Switch
import android.widget.TextView
import java.util.Locale
import kotlin.math.roundToInt

class MainActivity : Activity() {
    private lateinit var prefs: SharedPreferences
    private lateinit var network: NetworkClient
    private val discovery = LanDiscovery()

    private lateinit var statusView: TextView
    private lateinit var connectOverlay: FrameLayout
    private lateinit var hostInput: EditText
    private lateinit var portInput: EditText
    private lateinit var connectButton: Button
    private lateinit var connectMessage: TextView
    private lateinit var discoveryStatus: TextView
    private lateinit var discoveryList: LinearLayout
    private lateinit var discoveryRefresh: Button
    private var discoveredHosts: List<LanDiscovery.FoundHost> = emptyList()
    private var autoConnectOnDiscovery = false

    private lateinit var settingsOverlay: FrameLayout
    private lateinit var speedValue: TextView
    private lateinit var naturalScrollSwitch: Switch
    private lateinit var landscapeSwitch: Switch

    private lateinit var keyboardOverlay: FrameLayout
    private lateinit var micButton: CircleIconButton
    private lateinit var textInput: EditText
    private lateinit var comboDisplay: TextView
    private lateinit var startComboButton: Button
    private lateinit var finishComboButton: Button
    private val modifierButtons = mutableMapOf<Button, KeyDef>()
    private val keyButtons = mutableMapOf<Button, KeyDef>()
    private val activeModifiers = linkedSetOf<KeyDef>()
    private val comboKeys = mutableListOf<KeyDef>()
    private var comboMode = false
    private var overlayTopInset = 0

    @Volatile
    private var connected = false
    private var connecting = false
    private var dragActive = false
    @Volatile
    private var micActive = false
    private var micLatched = false
    private var micHolding = false
    private var micPressMode = PRESS_NONE
    private var micPressStartAt = 0L
    private var micPermissionRequested = false
    private var micCapture: MicCapture? = null
    private val mainHandler = Handler(Looper.getMainLooper())
    private var cursorSpeed = 1.0f
    private var naturalScroll = false
    private var landscapeMode = false
    private var holdThresholdMs = MIC_HOLD_DEFAULT_MS

    private val touchpadListener = object : TouchpadView.Listener {
        override fun onMove(dx: Float, dy: Float) {
            if (!connected) return
            network.send(
                String.format(
                    Locale.US,
                    "M %.2f %.2f",
                    dx * cursorSpeed,
                    dy * cursorSpeed
                )
            )
        }

        override fun onLeftClick() {
            if (connected) mouseClick('L')
        }

        override fun onRightClick() {
            if (connected) mouseClick('R')
        }

        override fun onScroll(ticks: Int) {
            if (!connected || ticks == 0) return
            val adjusted = if (naturalScroll) -ticks else ticks
            network.send("W $adjusted")
        }

        override fun onLongPressStart() {
            if (!connected || dragActive) return
            dragActive = true
            network.send("C L down")
            refreshStatus()
        }

        override fun onLongPressEnd() {
            if (!dragActive) return
            dragActive = false
            if (connected) network.send("C L up")
            refreshStatus()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = getSharedPreferences("palmforge_mvp", Context.MODE_PRIVATE)
        cursorSpeed = prefs.getFloat("cursor_speed", 1.0f).coerceIn(0.1f, 5.0f)
        naturalScroll = prefs.getBoolean("natural_scroll", false)
        landscapeMode = prefs.getBoolean("landscape_mode", false)
        holdThresholdMs = prefs.getLong("mic_hold_ms", MIC_HOLD_DEFAULT_MS)
            .coerceIn(MIC_HOLD_MIN_MS, MIC_HOLD_MAX_MS)

        window.statusBarColor = COLOR_BG
        window.navigationBarColor = COLOR_BG
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)

        network = NetworkClient(object : NetworkClient.Listener {
            override fun onConnected() {
                connected = true
                connecting = false
                dragActive = false
                connectButton.isEnabled = true
                connectMessage.visibility = View.GONE
                connectOverlay.visibility = View.GONE
                refreshStatus()
                window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }

            override fun onDisconnected(reason: String) {
                connected = false
                connecting = false
                cancelTransientInput()
                stopMic(false)
                connectButton.isEnabled = true
                refreshStatus()
                window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                val message = if (reason.isBlank()) "连接已断开" else "连接失败：$reason"
                showConnectOverlay(message)
            }
        })

        setContentView(buildRoot())
        applyOrientationPreference()
        refreshStatus()

        val savedHost = prefs.getString("host", "").orEmpty().trim()
        val savedPort = prefs.getString("port", "47800").orEmpty().toIntOrNull() ?: 47800
        hostInput.setText(savedHost)
        portInput.setText(savedPort.toString())

        if (savedHost.isNotEmpty()) {
            connectOverlay.visibility = View.GONE
            beginConnect(savedHost, savedPort)
        } else {
            showConnectOverlay("", autoConnectWhenFound = true)
        }
    }

    override fun onPause() {
        if (dragActive) {
            if (connected) network.send("C L up")
            dragActive = false
            refreshStatus()
        }
        super.onPause()
    }

    override fun onStop() {
        if (micActive) {
            stopMic(true)
        }
        super.onStop()
    }

    override fun onDestroy() {
        stopMic(false)
        discovery.cancel()
        network.disconnect()
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        super.onDestroy()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        when {
            ::connectOverlay.isInitialized && connectOverlay.visibility == View.VISIBLE -> {
                closeConnectOverlay()
            }

            ::keyboardOverlay.isInitialized && keyboardOverlay.visibility == View.VISIBLE -> {
                closeKeyboardOverlay()
            }

            ::settingsOverlay.isInitialized && settingsOverlay.visibility == View.VISIBLE -> {
                settingsOverlay.visibility = View.GONE
            }

            else -> super.onBackPressed()
        }
    }

    private fun buildRoot(): View {
        val root = FrameLayout(this).apply {
            setBackgroundColor(COLOR_BG)
            fitsSystemWindows = true
        }

        root.addView(
            TouchpadView(this, touchpadListener),
            FrameLayout.LayoutParams(MATCH, MATCH)
        )

        val instructions = buildInstructionsCard()
        root.addView(
            instructions,
            FrameLayout.LayoutParams(WRAP, WRAP, Gravity.CENTER).apply {
                setMargins(dp(18), 0, dp(18), 0)
            }
        )

        statusView = TextView(this).apply {
            text = "Disconnected"
            textSize = 14f
            setTextColor(COLOR_RED)
            alpha = 0.8f
            gravity = Gravity.CENTER
            setPadding(dp(8), dp(6), dp(8), dp(6))
            isClickable = true
            contentDescription = "连接状态"
            setOnClickListener {
                if (!connected && !connecting) {
                    if (connectOverlay.visibility != View.VISIBLE) {
                        showConnectOverlay("")
                    } else {
                        connectOverlay.bringToFront()
                    }
                }
            }
        }
        val widthDp = resources.displayMetrics.widthPixels / resources.displayMetrics.density
        val statusTopMargin = if (widthDp < 400f) {
            dp(STATUS_TOP_MARGIN_NARROW_DP)
        } else {
            dp(STATUS_TOP_MARGIN_DP)
        }
        // Everything below the top controls fills only the space underneath
        // them. This keeps the three buttons and status visible and stops the
        // quick keyboard (and the system IME beneath it) from covering them.
        overlayTopInset = maxOf(
            dp(TOP_BUTTON_MARGIN_DP + TOP_BUTTON_SIZE_DP + TOP_CONTROLS_GAP_DP),
            statusTopMargin + dp(STATUS_TEXT_CLEARANCE_DP + TOP_CONTROLS_GAP_DP)
        )
        root.addView(
            statusView,
            FrameLayout.LayoutParams(WRAP, WRAP, Gravity.TOP or Gravity.CENTER_HORIZONTAL).apply {
                topMargin = statusTopMargin
            }
        )

        micButton = makeIconButton(CircleIconButton.Icon.MICROPHONE, "麦克风") { }
        micButton.setOnClickListener(null)
        micButton.isClickable = true
        micButton.isFocusable = true
        micButton.setOnTouchListener { _, event -> handleMicTouch(event) }
        root.addView(
            micButton,
            FrameLayout.LayoutParams(
                dp(TOP_BUTTON_SIZE_DP),
                dp(TOP_BUTTON_SIZE_DP),
                Gravity.TOP or Gravity.END
            ).apply {
                topMargin = dp(TOP_BUTTON_MARGIN_DP)
                rightMargin = dp(118)
            }
        )

        val settingsButton = makeIconButton(CircleIconButton.Icon.SETTINGS, "设置") {
            showSettingsOverlay()
        }
        root.addView(
            settingsButton,
            FrameLayout.LayoutParams(
                dp(TOP_BUTTON_SIZE_DP),
                dp(TOP_BUTTON_SIZE_DP),
                Gravity.TOP or Gravity.END
            ).apply {
                topMargin = dp(TOP_BUTTON_MARGIN_DP)
                rightMargin = dp(14)
            }
        )

        val keyboardButton = makeIconButton(CircleIconButton.Icon.KEYBOARD, "键盘") {
            showKeyboardOverlay()
        }
        root.addView(
            keyboardButton,
            FrameLayout.LayoutParams(
                dp(TOP_BUTTON_SIZE_DP),
                dp(TOP_BUTTON_SIZE_DP),
                Gravity.TOP or Gravity.END
            ).apply {
                topMargin = dp(TOP_BUTTON_MARGIN_DP)
                rightMargin = dp(66)
            }
        )

        settingsOverlay = buildSettingsOverlay()
        root.addView(settingsOverlay, overlayLayoutParams())
        keyboardOverlay = buildKeyboardOverlay()
        root.addView(keyboardOverlay, overlayLayoutParams())
        connectOverlay = buildConnectOverlay()
        root.addView(connectOverlay, overlayLayoutParams())

        return root
    }

    private fun overlayLayoutParams(): FrameLayout.LayoutParams {
        return FrameLayout.LayoutParams(MATCH, MATCH).apply {
            topMargin = overlayTopInset
        }
    }

    private fun buildInstructionsCard(): TextView {
        val lines = listOf(
            "单指滑动: 移动鼠标" to false,
            "单指点击: 左击" to false,
            "双指点击: 右击" to false,
            "双指滑动: 滚轮滚动" to false,
            "拖拽选中: 双击后按住滑动，或长按滑动" to true,
            "麦克风: 轻点持续录音，按住说话松手停止" to false
        )
        val builder = StringBuilder()
        val boldRanges = mutableListOf<Pair<Int, Int>>()
        lines.forEachIndexed { index, (lineText, bold) ->
            if (index > 0) builder.append('\n')
            val start = builder.length
            builder.append(lineText)
            if (bold) boldRanges.add(start to builder.length)
        }
        val content = SpannableString(builder.toString())
        for ((start, end) in boldRanges) {
            content.setSpan(
                StyleSpan(Typeface.BOLD),
                start,
                end,
                Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
            )
        }
        return TextView(this).apply {
            text = content
            textSize = 16f
            setTextColor(COLOR_INSTRUCTION)
            gravity = Gravity.START
            letterSpacing = 0.03f
            setLineSpacing(dp(8).toFloat(), 1f)
            setPadding(dp(30), dp(20), dp(30), dp(20))
            background = rounded(Color.argb(13, 255, 255, 255), 12f)
            isClickable = false
            isFocusable = false
        }
    }

    private fun makeIconButton(
        icon: CircleIconButton.Icon,
        description: String,
        action: () -> Unit
    ): CircleIconButton {
        return CircleIconButton(this).apply {
            this.icon = icon
            contentDescription = description
            setOnClickListener { action() }
        }
    }

    private fun buildSettingsOverlay(): FrameLayout {
        val overlay = createOverlay()
        val card = makeCard()
        card.addView(buildModalHeader("设置", "关闭设置") {
            overlay.visibility = View.GONE
            hideIme()
        })

        val speedRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        speedRow.addView(settingLabel("光标速度"), LinearLayout.LayoutParams(WRAP, WRAP))

        val rangeBox = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val initialProgress = ((cursorSpeed - 0.1f) / 0.1f).roundToInt().coerceIn(0, 49)
        val seekBar = SeekBar(this).apply {
            max = 49
            progress = initialProgress
            progressTintList = ColorStateList.valueOf(COLOR_GREEN)
            thumbTintList = ColorStateList.valueOf(COLOR_GREEN)
            progressBackgroundTintList = ColorStateList.valueOf(Color.rgb(85, 85, 85))
            splitTrack = false
            minimumHeight = 0
            minHeight = 0
            setPadding(0, 0, 0, 0)
        }
        speedValue = TextView(this).apply {
            text = String.format(Locale.US, "%.1f", cursorSpeed)
            textSize = 14f
            setTextColor(COLOR_GREEN)
            typeface = Typeface.DEFAULT_BOLD
            gravity = Gravity.END
        }
        rangeBox.addView(seekBar, LinearLayout.LayoutParams(0, WRAP, 1f))
        rangeBox.addView(
            speedValue,
            LinearLayout.LayoutParams(dp(36), WRAP).apply { leftMargin = dp(10) }
        )
        speedRow.addView(
            rangeBox,
            LinearLayout.LayoutParams(0, WRAP, 1f).apply { leftMargin = dp(10) }
        )
        seekBar.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(seekBar: SeekBar?, progress: Int, fromUser: Boolean) {
                cursorSpeed = 0.1f + progress * 0.1f
                speedValue.text = String.format(Locale.US, "%.1f", cursorSpeed)
                prefs.edit().putFloat("cursor_speed", cursorSpeed).apply()
            }

            override fun onStartTrackingTouch(seekBar: SeekBar?) {
            }

            override fun onStopTrackingTouch(seekBar: SeekBar?) {
            }
        })
        card.addView(
            speedRow,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(20) }
        )

        naturalScrollSwitch = makeSwitch(naturalScroll)
        val naturalRow = makeSwitchRow("自然滚动(反向)", naturalScrollSwitch)
        naturalScrollSwitch.setOnCheckedChangeListener { _, isChecked ->
            naturalScroll = isChecked
            prefs.edit().putBoolean("natural_scroll", isChecked).apply()
        }
        card.addView(
            naturalRow,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(20) }
        )

        landscapeSwitch = makeSwitch(landscapeMode)
        val landscapeRow = makeSwitchRow("横屏模式", landscapeSwitch)
        landscapeSwitch.setOnCheckedChangeListener { _, isChecked ->
            landscapeMode = isChecked
            prefs.edit().putBoolean("landscape_mode", isChecked).apply()
            applyOrientationPreference()
        }
        card.addView(
            landscapeRow,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(20) }
        )

        val holdMaxProgress =
            ((MIC_HOLD_MAX_MS - MIC_HOLD_MIN_MS) / MIC_HOLD_STEP_MS).toInt()
        val holdRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        holdRow.addView(settingLabel("麦克风按住阈值"), LinearLayout.LayoutParams(WRAP, WRAP))
        val holdRangeBox = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val holdSeek = SeekBar(this).apply {
            max = holdMaxProgress
            progress = ((holdThresholdMs - MIC_HOLD_MIN_MS) / MIC_HOLD_STEP_MS)
                .toInt()
                .coerceIn(0, holdMaxProgress)
            progressTintList = ColorStateList.valueOf(COLOR_GREEN)
            thumbTintList = ColorStateList.valueOf(COLOR_GREEN)
            progressBackgroundTintList = ColorStateList.valueOf(Color.rgb(85, 85, 85))
            splitTrack = false
            minimumHeight = 0
            minHeight = 0
            setPadding(0, 0, 0, 0)
        }
        val holdValue = TextView(this).apply {
            text = "${holdThresholdMs} ms"
            textSize = 14f
            setTextColor(COLOR_GREEN)
            typeface = Typeface.DEFAULT_BOLD
            gravity = Gravity.END
        }
        holdRangeBox.addView(holdSeek, LinearLayout.LayoutParams(0, WRAP, 1f))
        holdRangeBox.addView(
            holdValue,
            LinearLayout.LayoutParams(dp(62), WRAP).apply { leftMargin = dp(8) }
        )
        holdRow.addView(
            holdRangeBox,
            LinearLayout.LayoutParams(0, WRAP, 1f).apply { leftMargin = dp(10) }
        )
        holdSeek.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(seekBar: SeekBar?, progress: Int, fromUser: Boolean) {
                holdThresholdMs = MIC_HOLD_MIN_MS + progress * MIC_HOLD_STEP_MS
                holdValue.text = "${holdThresholdMs} ms"
                prefs.edit().putLong("mic_hold_ms", holdThresholdMs).apply()
            }

            override fun onStartTrackingTouch(seekBar: SeekBar?) {
            }

            override fun onStopTrackingTouch(seekBar: SeekBar?) {
            }
        })
        card.addView(
            holdRow,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(16) }
        )
        val holdHint = TextView(this).apply {
            text = "轻点松手后持续录音；按住达到该时长后松手即停。"
            textSize = 12f
            setTextColor(COLOR_HINT)
            setLineSpacing(dp(2).toFloat(), 1f)
        }
        card.addView(
            holdHint,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(4) }
        )

        val connectionRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        connectionRow.addView(
            settingLabel("切换电脑"),
            LinearLayout.LayoutParams(0, WRAP, 1f)
        )
        val switchHostButton = makeActionButton("搜索 / 切换主机", COLOR_GREEN_DARK, 13f)
        switchHostButton.setOnClickListener {
            settingsOverlay.visibility = View.GONE
            hideIme()
            showConnectOverlay("")
        }
        connectionRow.addView(
            switchHostButton,
            LinearLayout.LayoutParams(WRAP, dp(38)).apply { leftMargin = dp(8) }
        )
        card.addView(
            connectionRow,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(20) }
        )

        // Keep the settings card scrollable when extra rows are added or the
        // phone is in landscape, where the available height is much smaller.
        val cardScroll = ScrollView(this).apply {
            isFillViewport = false
            clipToPadding = false
        }
        cardScroll.addView(card, FrameLayout.LayoutParams(MATCH, WRAP))
        overlay.addView(cardScroll, modalCardParams(WRAP))
        return overlay
    }

    private fun buildKeyboardOverlay(): FrameLayout {
        val overlay = createOverlay()
        val card = makeCard()
        card.addView(buildModalHeader("快捷键盘", "关闭快捷键盘") {
            closeKeyboardOverlay()
        })

        val scroll = ScrollView(this).apply {
            isFillViewport = true
            clipToPadding = false
        }
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(20), 0, dp(4))
        }

        val typingRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        textInput = makeTextField(
            "输入文字发送至电脑...",
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_SHORT_MESSAGE,
            "",
            0
        ).apply {
            imeOptions = EditorInfo.IME_ACTION_SEND
            setOnEditorActionListener { _, actionId, _ ->
                if (actionId == EditorInfo.IME_ACTION_SEND) {
                    sendText()
                    true
                } else {
                    false
                }
            }
        }
        typingRow.addView(textInput, LinearLayout.LayoutParams(0, dp(44), 1f))
        val sendButton = makeActionButton("发送", COLOR_GREEN, 14f)
        sendButton.setOnClickListener { sendText() }
        typingRow.addView(
            sendButton,
            LinearLayout.LayoutParams(WRAP, dp(44)).apply { leftMargin = dp(10) }
        )
        content.addView(typingRow, LinearLayout.LayoutParams(MATCH, WRAP))

        val comboBox = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(Color.argb(51, 0, 0, 0), 8f)
            setPadding(dp(12), dp(12), dp(12), dp(12))
        }
        comboDisplay = TextView(this).apply {
            text = "普通模式: 点击即发送"
            textSize = 14f
            setTextColor(COLOR_GREEN)
            typeface = Typeface.MONOSPACE
            gravity = Gravity.CENTER
            setPadding(dp(8), dp(8), dp(8), dp(8))
            background = rounded(Color.BLACK, 4f)
            minHeight = dp(34)
        }
        comboBox.addView(comboDisplay, LinearLayout.LayoutParams(MATCH, WRAP))

        val comboButtons = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        startComboButton = makeActionButton("开始组合", COLOR_GREEN_DARK, 14f)
        startComboButton.setOnClickListener { startComboMode() }
        finishComboButton = makeActionButton("完成组合", COLOR_BLUE, 14f)
        finishComboButton.setOnClickListener { finishComboMode() }
        finishComboButton.isEnabled = false
        finishComboButton.alpha = 0.3f
        comboButtons.addView(
            startComboButton,
            LinearLayout.LayoutParams(0, dp(40), 1f)
        )
        comboButtons.addView(
            finishComboButton,
            LinearLayout.LayoutParams(0, dp(40), 1f).apply { leftMargin = dp(10) }
        )
        comboBox.addView(
            comboButtons,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(12) }
        )
        content.addView(
            comboBox,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(20) }
        )

        modifierButtons.clear()
        keyButtons.clear()

        val modifierDefs = listOf(
            KeyDef("Ctrl", 0x11, modifier = true),
            KeyDef("Shift", 0x10, modifier = true),
            KeyDef("Alt", 0x12, modifier = true),
            KeyDef("Win", 0x5B, modifier = true)
        )
        val basicDefs = listOf(
            KeyDef("Esc", 0x1B),
            KeyDef("Tab", 0x09),
            KeyDef("Enter", 0x0D),
            KeyDef("Bksp", 0x08),
            KeyDef("Space", 0x20),
            KeyDef("↑", 0x26),
            KeyDef("↓", 0x28),
            KeyDef("←", 0x25),
            KeyDef("→", 0x27)
        )
        val letterDefs = mutableListOf<KeyDef>()
        for (ch in 'A'..'Z') {
            letterDefs.add(KeyDef(ch.toString(), ch.code, dense = true))
        }
        for (digit in 1..9) {
            letterDefs.add(KeyDef(digit.toString(), 0x30 + digit, dense = true))
        }
        letterDefs.add(KeyDef("0", 0x30, dense = true))
        val functionDefs = (1..12).map { number ->
            KeyDef("F$number", 0x70 + number - 1, dense = true)
        }

        addKeyboardSection(
            content,
            "修饰键 (点击锁定)",
            buildKeyGrid(modifierDefs, 4, modifier = true, dense = false),
            last = false
        )
        addKeyboardSection(
            content,
            "常用与功能键",
            buildKeyGrid(basicDefs, 4, modifier = false, dense = false),
            last = false
        )
        addKeyboardSection(
            content,
            "字母与数字",
            buildKeyGrid(letterDefs, 6, modifier = false, dense = true),
            last = false
        )
        addKeyboardSection(
            content,
            "F区按键",
            buildKeyGrid(functionDefs, 6, modifier = false, dense = true),
            last = true
        )

        scroll.addView(content, FrameLayout.LayoutParams(MATCH, WRAP))
        card.addView(scroll, LinearLayout.LayoutParams(MATCH, 0, 1f))
        overlay.addView(card, modalCardParams(MATCH))
        return overlay
    }

    private fun buildConnectOverlay(): FrameLayout {
        val overlay = createOverlay()
        val card = makeCard()
        card.addView(buildModalHeader("连接电脑", "关闭连接窗口") {
            closeConnectOverlay()
        })

        val discoveryHeader = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        discoveryStatus = TextView(this).apply {
            text = "正在搜索局域网中的电脑…"
            textSize = 13f
            setTextColor(COLOR_INSTRUCTION)
            setLineSpacing(dp(3).toFloat(), 1f)
        }
        discoveryHeader.addView(discoveryStatus, LinearLayout.LayoutParams(0, WRAP, 1f))
        discoveryRefresh = makeActionButton("重新搜索", COLOR_GREEN_DARK, 12f)
        discoveryRefresh.setOnClickListener {
            startDiscovery()
        }
        discoveryHeader.addView(
            discoveryRefresh,
            LinearLayout.LayoutParams(WRAP, dp(34)).apply { leftMargin = dp(8) }
        )
        card.addView(
            discoveryHeader,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(18) }
        )

        discoveryList = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        card.addView(discoveryList, LinearLayout.LayoutParams(MATCH, WRAP))

        card.addView(TextView(this).apply {
            text = "或手动指定电脑"
            textSize = 13f
            setTextColor(COLOR_HINT)
        }, LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(18) })

        hostInput = makeTextField(
            "电脑 IP，例如 192.168.1.10",
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
            "",
            0
        )
        portInput = makeTextField(
            "端口",
            InputType.TYPE_CLASS_NUMBER,
            "47800",
            5
        )
        card.addView(
            hostInput,
            LinearLayout.LayoutParams(MATCH, dp(46)).apply { topMargin = dp(8) }
        )
        card.addView(
            portInput,
            LinearLayout.LayoutParams(MATCH, dp(46)).apply { topMargin = dp(12) }
        )

        connectMessage = TextView(this).apply {
            textSize = 13f
            setTextColor(COLOR_RED)
            setLineSpacing(dp(3).toFloat(), 1f)
            visibility = View.GONE
        }
        card.addView(
            connectMessage,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(10) }
        )

        connectButton = makeActionButton("连接", COLOR_GREEN, 16f)
        connectButton.setOnClickListener { connectToHost() }
        card.addView(
            connectButton,
            LinearLayout.LayoutParams(MATCH, dp(46)).apply { topMargin = dp(14) }
        )

        card.addView(TextView(this).apply {
            text = "同一 Wi-Fi 会自动搜索主机；没搜到时可手动填写主机窗口里的 IP。" +
                "USB 调试请先执行 adb reverse tcp:47800 tcp:47800，再填 127.0.0.1。"
            textSize = 12f
            setTextColor(COLOR_INSTRUCTION)
            setLineSpacing(dp(3).toFloat(), 1f)
        }, LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(14) })

        val cardScroll = ScrollView(this).apply {
            isFillViewport = false
            clipToPadding = false
        }
        cardScroll.addView(card, FrameLayout.LayoutParams(MATCH, WRAP))
        overlay.addView(cardScroll, modalCardParams(WRAP))
        return overlay
    }

    private fun addKeyboardSection(
        container: LinearLayout,
        title: String,
        grid: View,
        last: Boolean
    ) {
        val section = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        section.addView(
            TextView(this).apply {
                text = title
                textSize = 14f
                setTextColor(COLOR_SECTION)
            },
            LinearLayout.LayoutParams(MATCH, WRAP).apply { bottomMargin = dp(10) }
        )
        section.addView(grid, LinearLayout.LayoutParams(MATCH, WRAP))
        if (!last) {
            section.addView(
                View(this).apply { setBackgroundColor(COLOR_DIVIDER) },
                LinearLayout.LayoutParams(MATCH, dp(1)).apply { topMargin = dp(12) }
            )
        }
        container.addView(
            section,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(20) }
        )
    }

    private fun buildKeyGrid(
        defs: List<KeyDef>,
        columns: Int,
        modifier: Boolean,
        dense: Boolean
    ): LinearLayout {
        val grid = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        var index = 0
        var rowIndex = 0
        while (index < defs.size) {
            val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            for (column in 0 until columns) {
                val cellParams = LinearLayout.LayoutParams(
                    0,
                    dp(if (dense) 36 else 42),
                    1f
                ).apply {
                    leftMargin = if (column == 0) 0 else dp(8)
                }
                if (index < defs.size) {
                    val def = defs[index++]
                    row.addView(createKeyButton(def, modifier, dense), cellParams)
                } else {
                    row.addView(View(this), cellParams)
                }
            }
            grid.addView(
                row,
                LinearLayout.LayoutParams(MATCH, WRAP).apply {
                    topMargin = if (rowIndex == 0) 0 else dp(8)
                }
            )
            rowIndex++
        }
        return grid
    }

    private fun createKeyButton(def: KeyDef, modifier: Boolean, dense: Boolean): Button {
        val button = Button(this).apply {
            text = def.label
            isAllCaps = false
            textSize = if (dense) 12f else 14f
            minimumWidth = 0
            minimumHeight = 0
            minWidth = 0
            minHeight = 0
            setPadding(dp(4), dp(6), dp(4), dp(6))
            stateListAnimator = null
            isFocusable = true
            setOnClickListener { onKeyButtonClicked(def) }
        }
        if (modifier) {
            modifierButtons[button] = def
        } else {
            keyButtons[button] = def
        }
        styleKeyButton(button, highlighted = false, dense = dense)
        return button
    }

    private fun styleKeyButton(button: Button, highlighted: Boolean, dense: Boolean) {
        button.background = rounded(
            if (highlighted) COLOR_ACTIVE else COLOR_KEY,
            6f,
            if (highlighted) COLOR_ACTIVE_BORDER else COLOR_KEY_BORDER,
            1f
        )
        button.setTextColor(if (highlighted) Color.BLACK else COLOR_KEY_TEXT)
        button.setTypeface(Typeface.DEFAULT, if (highlighted) Typeface.BOLD else Typeface.NORMAL)
        button.textSize = if (dense) 12f else 14f
    }

    private fun refreshKeyHighlights() {
        for ((button, def) in modifierButtons) {
            val highlighted = if (comboMode) {
                comboKeys.any { it.vk == def.vk }
            } else {
                activeModifiers.any { it.vk == def.vk }
            }
            styleKeyButton(button, highlighted, dense = false)
        }
        for ((button, def) in keyButtons) {
            val highlighted = comboMode && comboKeys.any { it.vk == def.vk }
            styleKeyButton(button, highlighted, dense = def.dense)
        }
    }

    private fun onKeyButtonClicked(def: KeyDef) {
        if (comboMode) {
            if (comboKeys.none { it.vk == def.vk }) {
                comboKeys.add(def)
                refreshKeyHighlights()
                updateComboDisplay()
            }
            return
        }

        if (def.modifier) {
            val existing = activeModifiers.firstOrNull { it.vk == def.vk }
            if (existing == null) {
                activeModifiers.add(def)
            } else {
                activeModifiers.remove(existing)
            }
            refreshKeyHighlights()
            return
        }

        val keys = mutableListOf<KeyDef>()
        keys.addAll(activeModifiers)
        keys.add(def)
        sendComboKeys(keys)
        activeModifiers.clear()
        refreshKeyHighlights()
    }

    private fun sendComboKeys(keys: List<KeyDef>) {
        if (!connected || keys.isEmpty()) return
        for (key in keys) {
            network.send("K ${key.vk.toString(16)} down")
        }
        for (key in keys.asReversed()) {
            network.send("K ${key.vk.toString(16)} up")
        }
    }

    private fun startComboMode() {
        comboMode = true
        comboKeys.clear()
        activeModifiers.clear()
        startComboButton.isEnabled = false
        startComboButton.alpha = 0.3f
        finishComboButton.isEnabled = true
        finishComboButton.alpha = 1f
        refreshKeyHighlights()
        updateComboDisplay()
    }

    private fun finishComboMode() {
        if (comboKeys.isNotEmpty()) {
            sendComboKeys(comboKeys.toList())
        }
        resetComboState()
    }

    private fun resetComboState() {
        comboMode = false
        comboKeys.clear()
        activeModifiers.clear()
        if (::startComboButton.isInitialized) {
            startComboButton.isEnabled = true
            startComboButton.alpha = 1f
            finishComboButton.isEnabled = false
            finishComboButton.alpha = 0.3f
            refreshKeyHighlights()
            updateComboDisplay()
        }
    }

    private fun updateComboDisplay() {
        if (!::comboDisplay.isInitialized) return
        if (comboMode) {
            comboDisplay.text = if (comboKeys.isEmpty()) {
                "录制中: 请依次选择按键..."
            } else {
                "当前组合: " + comboKeys.joinToString(" + ") { it.label }
            }
            comboDisplay.setTextColor(COLOR_ACTIVE)
        } else {
            comboDisplay.text = "普通模式: 点击即发送"
            comboDisplay.setTextColor(COLOR_GREEN)
        }
    }

    private fun showSettingsOverlay() {
        hideIme()
        settingsOverlay.visibility = View.VISIBLE
        settingsOverlay.bringToFront()
    }

    private fun showKeyboardOverlay() {
        keyboardOverlay.visibility = View.VISIBLE
        keyboardOverlay.bringToFront()
    }

    private fun closeKeyboardOverlay() {
        keyboardOverlay.visibility = View.GONE
        resetComboState()
        hideIme()
    }

    private fun showConnectOverlay(
        message: String,
        autoConnectWhenFound: Boolean = false
    ) {
        if (message.isNotBlank()) {
            connectMessage.text = message
            connectMessage.visibility = View.VISIBLE
        } else {
            connectMessage.visibility = View.GONE
        }
        connectButton.isEnabled = true
        connectOverlay.visibility = View.VISIBLE
        connectOverlay.bringToFront()
        autoConnectOnDiscovery = autoConnectWhenFound
        startDiscovery()
    }

    private fun closeConnectOverlay() {
        discovery.cancel()
        connectOverlay.visibility = View.GONE
        hideIme()
    }

    private fun startDiscovery() {
        if (!::discoveryStatus.isInitialized) return
        discoveredHosts = emptyList()
        discoveryList.removeAllViews()
        discoveryStatus.text = "正在搜索局域网中的电脑…"
        discoveryStatus.setTextColor(COLOR_INSTRUCTION)
        discoveryRefresh.isEnabled = false
        discovery.start(object : LanDiscovery.Listener {
            override fun onStarted() {
                if (connectOverlay.visibility == View.VISIBLE) {
                    discoveryStatus.text = "正在搜索局域网中的电脑…"
                }
            }

            override fun onFound(hosts: List<LanDiscovery.FoundHost>) {
                discoveredHosts = hosts
                renderDiscoveredHosts()
                discoveryStatus.text = "发现 ${hosts.size} 台电脑，点击即可连接"
                discoveryStatus.setTextColor(COLOR_GREEN)
            }

            override fun onFinished(hosts: List<LanDiscovery.FoundHost>, error: String?) {
                discoveredHosts = hosts
                renderDiscoveredHosts()
                discoveryRefresh.isEnabled = true
                when {
                    hosts.isNotEmpty() -> {
                        discoveryStatus.text = "发现 ${hosts.size} 台电脑，点击即可连接"
                        discoveryStatus.setTextColor(COLOR_GREEN)
                    }

                    error != null -> {
                        discoveryStatus.text = "$error\n可手动填写电脑地址"
                        discoveryStatus.setTextColor(COLOR_ACTIVE)
                    }

                    else -> {
                        discoveryStatus.text =
                            "未发现局域网电脑；请确认手机与电脑在同一 Wi-Fi，或手动填写地址"
                        discoveryStatus.setTextColor(COLOR_INSTRUCTION)
                    }
                }
                val shouldAutoConnect = hosts.size == 1 &&
                    autoConnectOnDiscovery &&
                    connectOverlay.visibility == View.VISIBLE &&
                    !connecting
                autoConnectOnDiscovery = false
                if (shouldAutoConnect) {
                    selectDiscoveredHost(hosts.first())
                }
            }
        })
    }

    private fun renderDiscoveredHosts() {
        if (!::discoveryList.isInitialized) return
        discoveryList.removeAllViews()
        for (host in discoveredHosts) {
            val button = Button(this).apply {
                isAllCaps = false
                text = "${host.name} · ${host.address}:${host.port}"
                textSize = 14f
                setTextColor(Color.WHITE)
                gravity = Gravity.START or Gravity.CENTER_VERTICAL
                background = rounded(COLOR_FIELD, 8f, COLOR_FIELD_BORDER, 1f)
                stateListAnimator = null
                minimumHeight = 0
                minHeight = 0
                setPadding(dp(12), dp(9), dp(12), dp(9))
                contentDescription = "连接 ${host.name}，${host.address}，端口 ${host.port}"
                setOnClickListener { selectDiscoveredHost(host) }
            }
            discoveryList.addView(
                button,
                LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(8) }
            )
        }
    }

    private fun selectDiscoveredHost(host: LanDiscovery.FoundHost) {
        hostInput.setText(host.address)
        portInput.setText(host.port.toString())
        connectMessage.visibility = View.GONE
        hideIme()
        discovery.cancel()
        connectToHost()
    }

    private fun beginConnect(host: String, port: Int) {
        discovery.cancel()
        connected = false
        connecting = true
        dragActive = false
        connectButton.isEnabled = false
        connectOverlay.visibility = View.GONE
        refreshStatus()
        val deviceName = Build.MODEL.replace(Regex("\\s+"), "_").take(24).ifEmpty { "phone" }
        network.connect(host, port, deviceName)
    }

    private fun connectToHost() {
        val host = hostInput.text.toString().trim()
        val port = portInput.text.toString().trim().toIntOrNull()
        if (host.isEmpty()) {
            connectMessage.text = "请填写电脑 IP"
            connectMessage.visibility = View.VISIBLE
            return
        }
        if (port == null || port !in 1..65535) {
            connectMessage.text = "端口不正确"
            connectMessage.visibility = View.VISIBLE
            return
        }
        prefs.edit()
            .putString("host", host)
            .putString("port", port.toString())
            .apply()
        hideIme()
        beginConnect(host, port)
    }

    private fun cancelTransientInput() {
        dragActive = false
        if (::keyboardOverlay.isInitialized) keyboardOverlay.visibility = View.GONE
        if (::settingsOverlay.isInitialized) settingsOverlay.visibility = View.GONE
        resetComboState()
        hideIme()
    }

    private fun mouseClick(button: Char) {
        if (!connected) return
        network.send("C $button down")
        network.send("C $button up")
    }

    private fun sendText() {
        if (!connected) return
        val value = textInput.text.toString()
        if (value.isEmpty()) return
        network.send("T " + toHex(value.toByteArray(Charsets.UTF_8)))
        textInput.setText("")
    }

    private fun toHex(bytes: ByteArray): String {
        val builder = StringBuilder(bytes.size * 2)
        for (byte in bytes) {
            builder.append(String.format(Locale.US, "%02x", byte.toInt() and 0xFF))
        }
        return builder.toString()
    }

    private fun applyOrientationPreference() {
        requestedOrientation = if (landscapeMode) {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        } else {
            ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }
    }

    private fun setStatus(text: String, color: Int, alpha: Float = 0.8f) {
        if (!::statusView.isInitialized) return
        statusView.text = text
        statusView.setTextColor(color)
        statusView.alpha = alpha
    }

    private fun refreshStatus() {
        when {
            connecting -> setStatus("Connecting...", COLOR_GREEN, 0.8f)
            !connected -> setStatus("Disconnected", COLOR_RED, 0.8f)
            dragActive -> setStatus("Dragging...", COLOR_ACTIVE, 1.0f)
            micActive -> {
                if (micLatched) {
                    setStatus("Mic Live", COLOR_RED, 0.95f)
                } else if (micHolding) {
                    setStatus("Mic Hold", COLOR_RED, 0.95f)
                } else {
                    setStatus("Mic Live", COLOR_RED, 0.95f)
                }
            }
            else -> setStatus("Connected", COLOR_GREEN, 0.8f)
        }
    }

    private fun flashStatus(message: String, color: Int) {
        setStatus(message, color, 0.95f)
        mainHandler.postDelayed({ refreshStatus() }, 1800L)
    }

    private fun handleMicTouch(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                micButton.isPressed = true
                if (!connected) {
                    micPressMode = PRESS_NEED_CONNECT
                    return true
                }
                if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) !=
                    PackageManager.PERMISSION_GRANTED
                ) {
                    micPressMode = PRESS_NEED_PERMISSION
                    return true
                }
                if (micLatched) {
                    // Tapping a latched mic stops it immediately; release is ignored.
                    stopMic(sendStop = true)
                    micButton.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
                    return true
                }

                // Start on touch-down so both hold-to-talk and latch mode have no
                // extra start delay. The threshold only decides what release does.
                startMic()
                if (micActive) {
                    micPressMode = PRESS_RECORDING
                    micPressStartAt = event.eventTime
                    micHolding = true
                    micButton.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
                    refreshStatus()
                    updateMicUi()
                } else {
                    micPressMode = PRESS_NONE
                }
                return true
            }

            MotionEvent.ACTION_UP -> {
                micButton.isPressed = false
                when (micPressMode) {
                    PRESS_NEED_CONNECT -> {
                        if (connectOverlay.visibility != View.VISIBLE) {
                            showConnectOverlay("")
                        } else {
                            connectOverlay.bringToFront()
                        }
                    }

                    PRESS_NEED_PERMISSION -> {
                        if (!micPermissionRequested) {
                            micPermissionRequested = true
                            requestPermissions(
                                arrayOf(Manifest.permission.RECORD_AUDIO),
                                REQUEST_RECORD_AUDIO
                            )
                        }
                    }

                    PRESS_RECORDING -> {
                        if (micHolding && micActive) {
                            // Gesture timestamps stay accurate even if the main thread
                            // is temporarily busy when the finger lifts.
                            val heldMs = (event.eventTime - micPressStartAt).coerceAtLeast(0L)
                            if (heldMs < holdThresholdMs) {
                                // Quick tap: keep recording until the next tap.
                                micLatched = true
                                micButton.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
                            } else {
                                // Press and hold: stop on release.
                                stopMic(sendStop = true)
                                micButton.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
                            }
                        }
                        micHolding = false
                        micPressStartAt = 0L
                        refreshStatus()
                        updateMicUi()
                    }
                }
                micPressMode = PRESS_NONE
                return true
            }

            MotionEvent.ACTION_CANCEL -> {
                micButton.isPressed = false
                if (micPressMode == PRESS_RECORDING && micActive) {
                    stopMic(sendStop = true)
                }
                micHolding = false
                micPressStartAt = 0L
                micPressMode = PRESS_NONE
                refreshStatus()
                updateMicUi()
                return true
            }
        }
        return true
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQUEST_RECORD_AUDIO) return
        micPermissionRequested = false
        val granted = grantResults.isNotEmpty() &&
            grantResults[0] == PackageManager.PERMISSION_GRANTED
        if (granted) {
            if (connected && !micActive) {
                startMic()
                if (micActive) {
                    micLatched = true
                    micHolding = false
                    micPressMode = PRESS_NONE
                    micButton.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
                    updateMicUi()
                    refreshStatus()
                }
            }
        } else {
            flashStatus("Mic denied", COLOR_RED)
        }
    }

    private fun startMic() {
        if (!connected || micActive) return
        micLatched = false
        micHolding = false
        network.send("MIC 1")
        micActive = true
        updateMicUi()
        refreshStatus()

        val capture = MicCapture(
            onFrame = { pcm ->
                if (micActive && connected) {
                    network.send("A " + toHex(pcm))
                }
            },
            onUnexpectedStop = {
                if (micActive) {
                    micActive = false
                    micLatched = false
                    micHolding = false
                    micPressMode = PRESS_NONE
                    micCapture?.stop()
                    micCapture = null
                    if (connected) network.send("MIC 0")
                    updateMicUi()
                    flashStatus("Mic error", COLOR_RED)
                }
            }
        )
        micCapture = capture
        if (!capture.start()) {
            micActive = false
            micCapture = null
            network.send("MIC 0")
            updateMicUi()
            refreshStatus()
            flashStatus("Mic error", COLOR_RED)
        }
    }

    private fun stopMic(sendStop: Boolean) {
        val hadMic = micActive || micCapture != null || micLatched || micHolding
        micActive = false
        micLatched = false
        micHolding = false
        micPressMode = PRESS_NONE
        if (sendStop && connected) network.send("MIC 0")
        micCapture?.stop()
        micCapture = null
        if (hadMic) {
            updateMicUi()
            refreshStatus()
        }
    }

    private fun updateMicUi() {
        if (!::micButton.isInitialized) return
        micButton.active = micActive
        micButton.contentDescription = when {
            micLatched -> "麦克风正在持续录音，轻点停止"
            micHolding -> "麦克风按住说话中"
            else -> "麦克风：轻点持续录音，按住说话"
        }
    }

    private fun hideIme() {
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        val focus = currentFocus
        if (focus != null) {
            imm.hideSoftInputFromWindow(focus.windowToken, 0)
            focus.clearFocus()
        } else {
            imm.hideSoftInputFromWindow(window.decorView.windowToken, 0)
        }
    }

    private fun createOverlay(): FrameLayout {
        return FrameLayout(this).apply {
            setBackgroundColor(Color.argb(204, 0, 0, 0))
            isClickable = true
            isFocusable = true
            visibility = View.GONE
        }
    }

    private fun makeCard(): LinearLayout {
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(COLOR_CARD, 12f)
            setPadding(dp(24), dp(24), dp(24), dp(24))
        }
    }

    private fun modalCardParams(height: Int): FrameLayout.LayoutParams {
        return FrameLayout.LayoutParams(MATCH, height, Gravity.CENTER).apply {
            setMargins(dp(18), dp(24), dp(18), dp(24))
        }
    }

    private fun buildModalHeader(title: String, closeDescription: String, onClose: () -> Unit): LinearLayout {
        val wrapper = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val titleView = TextView(this).apply {
            text = title
            textSize = 18f
            setTextColor(Color.WHITE)
            typeface = Typeface.DEFAULT_BOLD
            layoutParams = LinearLayout.LayoutParams(0, WRAP, 1f)
        }
        val closeButton = TextView(this).apply {
            text = "×"
            textSize = 28f
            setTextColor(COLOR_CLOSE)
            gravity = Gravity.CENTER
            setPadding(dp(10), 0, dp(2), 0)
            isClickable = true
            isFocusable = true
            contentDescription = closeDescription
            setOnClickListener { onClose() }
        }
        row.addView(titleView)
        row.addView(closeButton)
        wrapper.addView(
            row,
            LinearLayout.LayoutParams(MATCH, WRAP).apply { bottomMargin = dp(12) }
        )
        wrapper.addView(
            View(this).apply { setBackgroundColor(COLOR_DIVIDER) },
            LinearLayout.LayoutParams(MATCH, dp(1))
        )
        return wrapper
    }

    private fun makeTextField(
        hintText: String,
        inputType: Int,
        initialText: String,
        maxLength: Int
    ): EditText {
        return EditText(this).apply {
            hint = hintText
            this.inputType = inputType
            setText(initialText)
            setTextColor(Color.WHITE)
            setHintTextColor(COLOR_HINT)
            textSize = 16f
            setSingleLine(true)
            gravity = Gravity.CENTER_VERTICAL or Gravity.START
            setPadding(dp(12), 0, dp(12), 0)
            background = rounded(COLOR_FIELD, 6f, COLOR_FIELD_BORDER, 1f)
            if (maxLength > 0) {
                filters = arrayOf<InputFilter>(InputFilter.LengthFilter(maxLength))
            }
        }
    }

    private fun makeActionButton(label: String, color: Int, textSizeSp: Float): Button {
        return Button(this).apply {
            text = label
            isAllCaps = false
            textSize = textSizeSp
            setTextColor(Color.WHITE)
            typeface = Typeface.DEFAULT_BOLD
            backgroundTintList = ColorStateList.valueOf(color)
            minimumHeight = 0
            minHeight = 0
            setPadding(dp(10), dp(6), dp(10), dp(6))
            stateListAnimator = null
        }
    }

    private fun settingLabel(labelText: String): TextView {
        return TextView(this).apply {
            text = labelText
            textSize = 14f
            setTextColor(COLOR_SETTING_LABEL)
        }
    }

    private fun makeSwitch(initial: Boolean): Switch {
        return Switch(this).apply {
            showText = false
            isChecked = initial
            thumbTintList = ColorStateList.valueOf(Color.WHITE)
            trackTintList = ColorStateList(
                arrayOf(
                    intArrayOf(android.R.attr.state_checked),
                    intArrayOf()
                ),
                intArrayOf(
                    Color.argb(190, 76, 175, 80),
                    Color.rgb(85, 85, 85)
                )
            )
            setPadding(0, 0, 0, 0)
        }
    }

    private fun makeSwitchRow(labelText: String, switchView: Switch): LinearLayout {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        row.addView(settingLabel(labelText), LinearLayout.LayoutParams(0, WRAP, 1f))
        row.addView(switchView, LinearLayout.LayoutParams(WRAP, WRAP))
        return row
    }

    private fun rounded(
        fill: Int,
        radiusDp: Float,
        strokeColor: Int = Color.TRANSPARENT,
        strokeDp: Float = 1f
    ): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            setColor(fill)
            cornerRadius = dpf(radiusDp)
            if (strokeColor != Color.TRANSPARENT) {
                setStroke(dpf(strokeDp).toInt().coerceAtLeast(1), strokeColor)
            }
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density + 0.5f).toInt()
    private fun dpf(value: Float): Float = value * resources.displayMetrics.density

    private data class KeyDef(
        val label: String,
        val vk: Int,
        val modifier: Boolean = false,
        val dense: Boolean = false
    )

    companion object {
        private const val REQUEST_RECORD_AUDIO = 1001
        private const val PRESS_NONE = 0
        private const val PRESS_NEED_CONNECT = 1
        private const val PRESS_NEED_PERMISSION = 2
        private const val PRESS_RECORDING = 3
        private const val MIC_HOLD_DEFAULT_MS = 320L
        private const val MIC_HOLD_MIN_MS = 150L
        private const val MIC_HOLD_MAX_MS = 800L
        private const val MIC_HOLD_STEP_MS = 10L
        private const val TOP_BUTTON_MARGIN_DP = 14
        private const val TOP_BUTTON_SIZE_DP = 46
        private const val TOP_CONTROLS_GAP_DP = 8
        private const val STATUS_TOP_MARGIN_DP = 20
        private const val STATUS_TOP_MARGIN_NARROW_DP = 64
        private const val STATUS_TEXT_CLEARANCE_DP = 30
        private val MATCH = ViewGroup.LayoutParams.MATCH_PARENT
        private val WRAP = ViewGroup.LayoutParams.WRAP_CONTENT

        private val COLOR_BG = Color.rgb(18, 18, 18)
        private val COLOR_CARD = Color.rgb(30, 30, 30)
        private val COLOR_FIELD = Color.rgb(42, 42, 42)
        private val COLOR_FIELD_BORDER = Color.rgb(68, 68, 68)
        private val COLOR_DIVIDER = Color.rgb(51, 51, 51)
        private val COLOR_CLOSE = Color.rgb(170, 170, 170)
        private val COLOR_HINT = Color.rgb(136, 136, 136)
        private val COLOR_INSTRUCTION = Color.rgb(158, 158, 158)
        private val COLOR_SETTING_LABEL = Color.rgb(204, 204, 204)
        private val COLOR_SECTION = Color.rgb(170, 170, 170)
        private val COLOR_KEY = Color.rgb(51, 51, 51)
        private val COLOR_KEY_BORDER = Color.rgb(68, 68, 68)
        private val COLOR_KEY_TEXT = Color.rgb(238, 238, 238)
        private val COLOR_ACTIVE = Color.rgb(255, 193, 7)
        private val COLOR_ACTIVE_BORDER = Color.rgb(255, 202, 40)
        private val COLOR_GREEN = Color.rgb(76, 175, 80)
        private val COLOR_GREEN_DARK = Color.rgb(46, 125, 50)
        private val COLOR_BLUE = Color.rgb(21, 101, 192)
        private val COLOR_RED = Color.rgb(244, 67, 54)
    }
}
