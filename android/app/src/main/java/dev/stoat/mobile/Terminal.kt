package dev.stoat.mobile

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.key.*
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

/** Apply terminal attributes to the original UTF-16 ranges. Copying returns the original text. */
internal fun styledScreen(w: Workspace, p: Palette): AnnotatedString = buildAnnotatedString {
    append(w.screen)
    for (run in w.runs) {
        if (run.start !in w.screen.indices || run.end !in (run.start + 1)..w.screen.length) continue
        var fg = if (run.fg in 0..0xffffff) Color(run.fg or 0xff000000.toInt()) else p.ink
        var bg = if (run.bg in 0..0xffffff) Color(run.bg or 0xff000000.toInt()) else p.canvas
        if (run.inverse) {
            val old = fg
            fg = bg
            bg = old
        }
        // Bright ANSI text may be intended for a dark default background.
        if (run.fg != run.bg || run.fg < 0) {
            val contrast =
                (maxOf(fg.luminance(), bg.luminance()) + .05f) /
                    (minOf(fg.luminance(), bg.luminance()) + .05f)
            if (contrast < 2.5f) fg = if (bg.luminance() < .35f) Color.White else Color.Black
        }
        addStyle(
            SpanStyle(
                color = fg,
                background = bg,
                fontWeight = if (run.bold) FontWeight.Bold else FontWeight.Normal,
                fontStyle = if (run.italic) FontStyle.Italic else FontStyle.Normal,
                textDecoration = if (run.underline) TextDecoration.Underline else null,
            ),
            run.start,
            run.end,
        )
    }
    if (w.prefs.cursor == "block" && w.cursor in w.screen.indices && w.screen[w.cursor] != '\n') {
        val end = Character.offsetByCodePoints(w.screen, w.cursor, 1)
        addStyle(SpanStyle(color = p.canvas, background = p.accent), w.cursor, end)
    }
}

@Composable
internal fun Terminal(
    w: Workspace,
    controller: MobileController,
) {
    val p = colors
    val screen = remember(w.screen, w.runs, w.cursor, w.prefs.cursor, p) { styledScreen(w, p) }
    val size = w.prefs.terminalSize
    val style =
        TextStyle(
            fontFamily = mono,
            fontSize = size.sp,
            lineHeight = (size * w.prefs.lineHeight).sp,
            color = p.ink,
            fontFeatureSettings = if (w.prefs.ligatures) "liga, calt" else "liga 0, calt 0",
        )
    val measurer = rememberTextMeasurer()
    val cell = remember(measurer, style) { measurer.measure("MMMMMMMMMM", style = style).size }
    val lineHeight = with(LocalDensity.current) { (size * w.prefs.lineHeight).sp.toPx() }
    var body by remember { mutableStateOf(IntSize.Zero) }
    val scroll = rememberScrollState()
    val horizontal = rememberScrollState()
    val wrap = w.current?.kind == "terminal"
    var pinned by remember(w.active) { mutableStateOf(true) }
    LaunchedEffect(w.active, scroll.isScrollInProgress) {
        if (!scroll.isScrollInProgress && scroll.maxValue != Int.MAX_VALUE)
            pinned = scroll.maxValue - scroll.value <= lineHeight
    }
    LaunchedEffect(scroll.maxValue, w.active) { if (pinned) scroll.scrollTo(scroll.maxValue) }
    LaunchedEffect(body, w.active, size, lineHeight) {
        if (body.width > 0 && body.height > 0) {
            delay(100)
            controller.pane(
                w,
                "resize",
                "cols" to (body.width * 10 / cell.width.coerceAtLeast(1)).coerceIn(12, 240),
                "rows" to (body.height / lineHeight).toInt().coerceIn(4, 120),
            )
        }
    }
    Column(Modifier.fillMaxSize()) {
        Box(
            Modifier.fillMaxWidth()
                .weight(1f)
                .padding(horizontal = Spacing.blockGap, vertical = Spacing.itemGap)
                .onSizeChanged { body = it }
                .verticalScroll(scroll)
                .then(if (wrap) Modifier else Modifier.horizontalScroll(horizontal))
        ) {
            SelectionContainer {
                var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
                Text(
                    screen,
                    modifier =
                        Modifier.drawWithContent {
                            drawContent()
                            val result = layout
                            if (
                                result != null &&
                                    w.prefs.cursor != "block" &&
                                    w.cursor in result.layoutInput.text.indices
                            ) {
                                val box = result.getBoundingBox(w.cursor)
                                val thickness = 2.dp.toPx()
                                if (w.prefs.cursor == "bar")
                                    drawRect(p.accent, box.topLeft, Size(thickness, box.height))
                                else
                                    drawRect(
                                        p.accent,
                                        Offset(box.left, box.bottom - thickness),
                                        Size(box.width.coerceAtLeast(thickness), thickness),
                                    )
                            }
                        },
                    style = style,
                    softWrap = wrap,
                    onTextLayout = { layout = it },
                )
            }
        }
        HorizontalDivider(color = p.line)
        key(w.active) {
            TerminalEditor("", w.writable && w.terminalReady, style) { text ->
                controller.pane(w, "write", "text" to text)
            }
        }
    }
}

internal fun erase(input: TextFieldValue): TextFieldValue {
    val end = input.selection.max
    if (end == 0) return input
    val start =
        if (input.selection.collapsed) Character.offsetByCodePoints(input.text, end, -1)
        else input.selection.min
    return TextFieldValue(input.text.removeRange(start, end), TextRange(start))
}

private fun ctrl(c: Char): String? {
    val code = c.uppercaseChar().code
    return when {
        code in 64..95 -> (code - 64).toChar().toString()
        c == '?' -> "\u007f"
        c == ' ' -> "\u0000"
        else -> null
    }
}

private val keys =
    listOf(
        "Esc" to "\u001b",
        "Tab" to "\t",
        "↑" to "\u001b[A",
        "↓" to "\u001b[B",
        "←" to "\u001b[D",
        "→" to "\u001b[C",
        "⌫" to "\u007f",
        "Ctrl+C" to "\u0003",
        "Ctrl+D" to "\u0004",
        "Home" to "\u001b[H",
        "End" to "\u001b[F",
        "PgUp" to "\u001b[5~",
        "PgDn" to "\u001b[6~",
    )

@Composable
internal fun TerminalEditor(
    initial: String,
    ready: Boolean,
    style: TextStyle,
    write: (String) -> Unit,
) {
    var input by remember { mutableStateOf(TextFieldValue(initial, TextRange(initial.length))) }
    var control by remember(ready) { mutableStateOf(false) }
    var confirm by remember(ready) { mutableStateOf<String?>(null) }
    var tooLong by remember { mutableStateOf(false) }
    fun send(s: String, clear: Boolean = false) {
        if (!ready || s.isEmpty()) return
        if (s.toByteArray().size > 96 * 1024) {
            tooLong = true
            return
        }
        control = false
        write(s)
        if (clear) input = TextFieldValue()
    }
    fun submit(suffix: String) {
        if (!ready || input.composition != null) return
        val raw = input.text
        val message = raw.replace("\r\n", "\n").replace('\n', '\r') + suffix
        if (raw.any(Char::isISOControl)) confirm = message else send(message, true)
    }
    fun special(label: String, bytes: String) {
        if (!ready) return
        when {
            label == "⌫" && input.text.isNotEmpty() -> input = erase(input)
            label == "Tab" && input.text.isNotEmpty() -> submit(bytes)
            else -> send(bytes)
        }
    }
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = Spacing.controlGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        @Composable
        fun cap(label: String, selected: Boolean = false, onPress: () -> Unit) {
            Box(
                Modifier.height(48.dp)
                    .widthIn(min = 48.dp)
                    .clip(RoundedCornerShape(8.dp))
                    .clickable(enabled = ready, role = Role.Button, onClick = onPress)
                    .padding(horizontal = Spacing.detailGap, vertical = Spacing.controlGap)
                    .background(
                        if (selected) colors.selected else Color.Transparent,
                        RoundedCornerShape(8.dp),
                    )
                    .padding(horizontal = Spacing.controlGap),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    fontFamily = mono,
                    color =
                        when {
                            !ready -> colors.subtle
                            selected -> colors.accent
                            else -> colors.muted
                        },
                    fontSize = 14.sp,
                )
            }
        }
        cap("Ctrl", control) { control = !control }
        keys.forEach { (label, bytes) -> cap(label) { special(label, bytes) } }
    }
    Row(
        Modifier.fillMaxWidth().padding(start = Spacing.blockGap, end = Spacing.controlGap, bottom = Spacing.controlGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val hint = if (ready) t("终端输入", "Terminal input") else t("正在连接终端…", "Attaching…")
        BasicTextField(
            input,
            { next ->
                val at = input.selection.min
                val inserted = next.text.length - (input.text.length - input.selection.length)
                val chord =
                    if (
                        control &&
                            inserted == 1 &&
                            at in next.text.indices &&
                            next.composition == null
                    )
                        ctrl(next.text[at])
                    else null
                if (chord != null) send(chord)
                else {
                    input = next
                    if (inserted > 0) control = false
                }
            },
            Modifier.weight(1f)
                .background(colors.soft, RoundedCornerShape(12.dp))
                .padding(horizontal = Spacing.itemGap, vertical = Spacing.itemGap)
                .semantics { contentDescription = hint }
                .onPreviewKeyEvent { event ->
                    if (event.type != KeyEventType.KeyDown || !ready || input.composition != null)
                        return@onPreviewKeyEvent false
                    if (event.isCtrlPressed) {
                        val keycode = event.nativeKeyEvent.keyCode
                        if (
                            keycode in
                                android.view.KeyEvent.KEYCODE_A..android.view.KeyEvent.KEYCODE_Z &&
                                !(event.key == Key.C && !input.selection.collapsed) &&
                                event.key != Key.V
                        ) {
                            send(
                                (keycode - android.view.KeyEvent.KEYCODE_A + 1).toChar().toString()
                            )
                            return@onPreviewKeyEvent true
                        }
                    }
                    when (event.key) {
                        Key.Enter,
                        Key.NumPadEnter -> {
                            if (event.nativeKeyEvent.repeatCount == 0) submit("\r")
                            true
                        }
                        Key.DirectionUp -> {
                            send("\u001b[A")
                            true
                        }
                        Key.DirectionDown -> {
                            send("\u001b[B")
                            true
                        }
                        Key.DirectionLeft ->
                            if (input.text.isEmpty()) {
                                send("\u001b[D")
                                true
                            } else false
                        Key.DirectionRight ->
                            if (input.text.isEmpty()) {
                                send("\u001b[C")
                                true
                            } else false
                        Key.Backspace ->
                            if (input.text.isEmpty()) {
                                send("\u007f")
                                true
                            } else false
                        Key.Escape -> {
                            send("\u001b")
                            true
                        }
                        Key.Tab -> {
                            special("Tab", "\t")
                            true
                        }
                        else -> false
                    }
                },
            enabled = ready,
            textStyle = style,
            cursorBrush = SolidColor(colors.accent),
            keyboardOptions =
                KeyboardOptions(
                    keyboardType = KeyboardType.Text,
                    autoCorrectEnabled = false,
                    imeAction = ImeAction.Send,
                ),
            keyboardActions = KeyboardActions(onSend = { submit("\r") }),
            singleLine = true,
            decorationBox = { field ->
                Box {
                    if (input.text.isEmpty()) Text(hint, style = style.copy(color = colors.subtle))
                    field()
                }
            },
        )
        Tool(
            R.drawable.ic_send_horizontal,
            t("仅输入文字，不按回车", "Send without Enter"),
            ready && input.text.isNotEmpty(),
        ) {
            submit("")
        }
        SendButton(ready, send = { submit("\r") })
    }
    val preview = confirm
    if (preview != null) {
        AlertDialog(
            onDismissRequest = { confirm = null },
            title = {
                Text(t("将多行或控制字符发送到终端？", "Send special input to terminal?"), fontSize = 18.sp)
            },
            text = {
                Column {
                    Text(
                        t(
                            "换行可能立即执行命令。请先检查内容。",
                            "Newlines may run commands immediately. Review the text first.",
                        )
                    )
                    Text(
                        buildString {
                            for (c in preview) when (c) {
                                '\r' -> append("↵\n")
                                '\t' -> append("⇥")
                                else ->
                                    if (c.isISOControl()) append("<0x" + c.code.toString(16) + ">")
                                    else append(c)
                            }
                        },
                        Modifier.padding(top = Spacing.itemGap)
                            .heightIn(max = 180.dp)
                            .verticalScroll(rememberScrollState()),
                        fontFamily = mono,
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirm = null
                        send(preview, true)
                    }
                ) {
                    Text(t("发送", "Send"))
                }
            },
            dismissButton = { TextButton(onClick = { confirm = null }) { Text(t("取消", "Cancel")) } },
        )
    }
    if (tooLong) {
        AlertDialog(
            onDismissRequest = { tooLong = false },
            text = { Text(t("输入内容超过 96 KiB。", "Input exceeds 96 KiB.")) },
            confirmButton = { TextButton(onClick = { tooLong = false }) { Text(t("关闭", "Close")) } },
        )
    }
}
