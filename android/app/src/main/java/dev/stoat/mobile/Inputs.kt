package dev.stoat.mobile

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.input.key.*
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// The editor may have just been recreated with an in-flight draft. Reconcile
// by its last visible text rather than relying on a transient submit flag.
internal fun mergeChatDraft(
    current: TextFieldValue,
    lastSeen: String,
    submitted: String?,
    state: Workspace,
): TextFieldValue {
    if (current.composition != null) return current
    val refreshed = submitted == null && current.text == lastSeen && state.draft != lastSeen
    val settled = submitted == current.text && !state.busy && state.draft.isEmpty()
    return if (refreshed || settled) TextFieldValue(state.draft, TextRange(state.draft.length)) else current
}

@Composable
internal fun ChatInput(
    w: Workspace,
    controller: MobileController,
    add: () -> Unit,
    recipients: () -> Unit,
) {
    val session = w.current ?: return
    var draft by
        remember(w.active) { mutableStateOf(TextFieldValue(w.draft, TextRange(w.draft.length))) }
    var syncedText by remember(w.active) { mutableStateOf(w.draft) }
    var pending by remember(w.active) { mutableStateOf<String?>(null) }
    var focus by remember { mutableStateOf(false) }
    var composingRecipient by remember(w.active) { mutableStateOf<String?>(null) }
    LaunchedEffect(w.draft, w.busy, w.active, w.error, w.delivery?.ticket) {
        draft = mergeChatDraft(draft, syncedText, pending, w)
        syncedText = w.draft
        if (!w.busy) pending = null
    }
    val target = if (w.recipient.isEmpty()) session else w.target
    val stop = session.status == "running" && w.recipient.isEmpty()
    val canSend =
        w.writable &&
            session.status != "waiting" &&
            draft.text.isNotBlank() &&
            target?.online == true &&
            target.kind != "terminal" &&
            target.status !in setOf("running", "waiting")
    val send = {
        if (canSend && draft.composition == null && pending == null) {
            pending = draft.text
            controller.pane(w, "send", "text" to draft.text)
        }
    }
    val shape = RoundedCornerShape(Spacing.composerRadius)
    val compact = LocalWindowHeight.current < 320.dp
    Column(
        Modifier.fillMaxWidth()
            .padding(horizontal = Spacing.gutter)
            .padding(top = if (compact) Spacing.detailGap else Spacing.itemGap, bottom = if (compact) Spacing.detailGap else Spacing.blockGap)
            .background(colors.surface, shape)
            .border(1.dp, if (focus) colors.accent.copy(.6f) else colors.outline, shape)
            .padding(
                top = if (compact) Spacing.detailGap else if (w.recipient.isEmpty()) Spacing.itemGap else Spacing.composerInset,
                start = Spacing.composerInset,
                end = Spacing.composerInset,
                bottom = if (compact) 0.dp else Spacing.composerInset,
            )
    ) {
        if (w.recipient.isNotEmpty()) {
            Row(
                Modifier.fillMaxWidth()
                    .padding(bottom = Spacing.composerRowGap - Spacing.detailGap)
                    .background(colors.selected, RoundedCornerShape(Spacing.composerControlRadius)),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    Modifier.weight(1f)
                        .clickable(onClick = recipients)
                        .padding(start = Spacing.itemGap, top = Spacing.controlGap, bottom = Spacing.controlGap),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Glyph(R.drawable.ic_at_sign, 16, colors.accent)
                    Column(Modifier.weight(1f).padding(horizontal = Spacing.controlGap)) {
                        SessionLabel(
                            target?.label ?: t("收件人不可用", "Recipient unavailable"),
                            target?.let { w.suffix(it) }.orEmpty(),
                            colors.accent,
                        )
                        if (target != null && !compact)
                            Text(
                                program(target.kind) +
                                    " · " +
                                    hostName(w, target.host) +
                                    " · " +
                                    target.cwd,
                                fontSize = 12.sp,
                                color = colors.muted,
                                maxLines = 1,
                                overflow = TextOverflow.MiddleEllipsis,
                            )
                    }
                    Glyph(R.drawable.ic_chevron_down, 14, colors.accent)
                }
                Tool(R.drawable.ic_x, t("移除收件人", "Remove recipient")) {
                    controller.pane(w, "recipient", "id" to "")
                }
            }
        }
        val hint =
            if (w.recipient.isEmpty()) t("发消息给 ", "Message ") + program(session.kind)
            else t("输入要转发的消息", "Write a message")
        val style =
            TextStyle(fontSize = w.prefs.chatSize.sp, lineHeight = (w.prefs.chatSize * 1.5f).sp, color = colors.ink)
        val enter = w.prefs.sendOnEnter
        BasicTextField(
            draft,
            { text ->
                val edited = draft.text != text.text || draft.composition != null
                draft = text
                if (text.composition != null) {
                    if (composingRecipient == null) composingRecipient = w.recipient
                } else if (edited) {
                    pending = null
                    controller.draft(w.active, composingRecipient ?: w.recipient, text.text)
                    composingRecipient = null
                }
            },
            Modifier.fillMaxWidth()
                .padding(horizontal = Spacing.composerTextInset - Spacing.composerInset)
                .heightIn(
                    min = Spacing.composerLine + Spacing.detailGap * 2,
                    max = if (compact) Spacing.composerLine * 2 else Spacing.composerLine * 5 + Spacing.detailGap * 2,
                )
                .onFocusChanged { focus = it.isFocused }
                .semantics { contentDescription = hint }
                .onPreviewKeyEvent { event ->
                    val submit =
                        (event.key == Key.Enter || event.key == Key.NumPadEnter) &&
                            draft.composition == null &&
                            !event.isShiftPressed &&
                            (enter || event.isCtrlPressed || event.isMetaPressed)
                    if (
                        submit &&
                            event.type == KeyEventType.KeyDown &&
                            event.nativeKeyEvent.repeatCount == 0
                    )
                        send()
                    submit
                },
            textStyle = style,
            cursorBrush = SolidColor(colors.accent),
            maxLines = if (compact) 1 else 5,
            keyboardOptions =
                KeyboardOptions(imeAction = if (enter) ImeAction.Send else ImeAction.Default),
            keyboardActions = KeyboardActions(onSend = { send() }),
            decorationBox = { field ->
                Box(Modifier.padding(vertical = Spacing.detailGap)) {
                    if (draft.text.isEmpty()) Text(hint, style = style.copy(color = colors.muted))
                    field()
                }
            },
        )
        if (!compact) Spacer(Modifier.height(Spacing.composerRowGap - Spacing.detailGap))
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(Spacing.composerToolGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = add, modifier = Modifier.size(48.dp)) {
                Box(
                    Modifier.size(Spacing.sendFace).background(colors.muted.copy(alpha = .08f), RoundedCornerShape(Spacing.composerControlRadius)),
                    contentAlignment = Alignment.Center,
                ) {
                    Glyph(R.drawable.ic_plus, description = t("选择收件人", "Choose recipient"))
                }
            }
            Box(Modifier.weight(1f)) {
                if (w.recipient.isEmpty()) key(w.active) {
                    ModelMenus(
                        w.choices,
                        w.writable && session.status !in setOf("waiting", "running"),
                    ) { model, effort ->
                        controller.pane(w, "configure", "model" to model, "effort" to effort)
                    }
                }
            }
            SendButton(canSend || stop && w.writable, stop, RoundedCornerShape(Spacing.composerControlRadius)) {
                if (stop) controller.pane(w, "interrupt") else send()
            }
        }
    }
}

@Composable
internal fun SendButton(enabled: Boolean, stop: Boolean = false, shape: androidx.compose.ui.graphics.Shape = CircleShape, send: () -> Unit) {
    val bg =
        when {
            !enabled -> colors.muted.copy(alpha = .14f).compositeOver(colors.surface)
            stop -> colors.ink
            else -> colors.accent
        }
    val desc = if (stop) t("停止", "Stop") else t("发送", "Send")
    Box(
        Modifier.size(48.dp)
            .clip(shape)
            .clickable(enabled = enabled, role = Role.Button, onClick = send)
            .semantics { contentDescription = desc },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size(Spacing.sendFace).background(bg, shape), contentAlignment = Alignment.Center) {
            Glyph(
                if (stop) R.drawable.ic_stop else R.drawable.ic_arrow_up,
                if (stop) 16 else 20,
                if (enabled) colors.canvas else colors.muted,
            )
        }
    }
}

@Composable
internal fun ModelMenus(
    choices: ModelChoices,
    enabled: Boolean,
    configure: (String, String) -> Unit,
) {
    if (choices.models.isEmpty()) return
    val selected = choices.models.firstOrNull { it.id == choices.model }
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(Spacing.detailGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ChoiceMenu(
            Modifier.weight(1.5f, false),
            t("模型", "Model"),
            choices.models.map { it.id to it.label },
            choices.model,
            enabled,
            primary = true,
        ) { id ->
            val next = choices.models.first { it.id == id }
            configure(id, next.effortFor(choices.effort))
        }
        if (selected != null && selected.efforts.isNotEmpty()) {
            ChoiceMenu(
                Modifier.weight(1f, false),
                t("推理强度", "Reasoning effort"),
                selected.efforts.map { it to effortLabel(it) },
                choices.effort,
                enabled,
            ) { effort ->
                configure(selected.id, effort)
            }
        }
    }
}

@Composable
private fun effortLabel(value: String) =
    when (value) {
        "none", "off" -> t("关闭", "Off")
        "minimal" -> t("最低", "Minimal")
        "low" -> t("低", "Low")
        "medium" -> t("中等", "Medium")
        "high" -> t("高", "High")
        "xhigh" -> t("很高", "Extra high")
        "ultra" -> t("超高", "Ultra")
        "persistent" -> t("持续", "Persistent")
        "max" -> t("最高", "Max")
        "auto" -> t("自动", "Auto")
        else -> value
    }

@Composable
private fun ChoiceMenu(
    modifier: Modifier,
    title: String,
    options: List<Pair<String, String>>,
    selected: String,
    enabled: Boolean,
    primary: Boolean = false,
    choose: (String) -> Unit,
) {
    var expanded by remember(options, enabled, selected) { mutableStateOf(false) }
    val label = options.firstOrNull { it.first == selected }?.second ?: selected.ifBlank { title }
    val tint = if (expanded) colors.accent else if (enabled) colors.muted else colors.subtle
    val rotation by animateFloatAsState(if (expanded) 180f else 0f, tween(120), label = "picker")
    Box(modifier) {
        Row(
            Modifier.heightIn(min = 48.dp)
                .clip(RoundedCornerShape(Spacing.composerControlRadius))
                .then(if (expanded) Modifier.background(colors.selected) else Modifier)
                .semantics { contentDescription = title }
                .clickable(enabled, role = Role.DropdownList) { expanded = true }
                .padding(horizontal = Spacing.detailGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                label,
                Modifier.weight(1f, fill = false),
                maxLines = 1,
                overflow = if (primary) TextOverflow.MiddleEllipsis else TextOverflow.Ellipsis,
                fontSize = 13.sp,
                color = if (enabled && !expanded) colors.ink else tint,
            )
            Spacer(Modifier.width(Spacing.detailGap))
            Box(Modifier.rotate(rotation)) { Glyph(R.drawable.ic_chevron_down, 14, tint) }
        }
        DropdownMenu(expanded, { expanded = false }, shape = RoundedCornerShape(Spacing.composerRadius)) {
            Text(
                title,
                Modifier.padding(horizontal = Spacing.blockGap, vertical = Spacing.detailGap),
                color = colors.muted,
                fontSize = 12.sp,
            )
            options.forEach { (id, name) ->
                DropdownMenuItem(
                    text = { Text(name) },
                    trailingIcon = {
                        if (id == selected) Glyph(R.drawable.ic_check, 18, colors.accent)
                    },
                    onClick = {
                        expanded = false
                        if (id != selected) choose(id)
                    },
                )
            }
        }
    }
}
