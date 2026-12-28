package dev.stoat.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun Home(
    w: Workspace,
    controller: MobileController,
    go: (Page) -> Unit,
    popup: (Popup) -> Unit,
    create: () -> Unit,
) {
    val session = w.current
    val short = LocalWindowHeight.current < 216.dp
    if (!short || session == null || session.status == "waiting") {
        Row(
            Modifier.fillMaxWidth().height(Spacing.bar).padding(horizontal = Spacing.controlGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Tool(R.drawable.ic_menu, t("工作区", "Workspace")) { go(Page.Sessions) }
            if (session != null) {
                Row(
                    Modifier.weight(1f)
                        .heightIn(min = 48.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .clickable { popup(Popup.Menu) }
                        .padding(start = Spacing.controlGap),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    AgentIcon(session.kind, true)
                    Spacer(Modifier.width(Spacing.controlGap))
                    Column(Modifier.weight(1f, fill = false)) {
                        SessionLabel(session.label, w.suffix(session), colors.ink)
                        val details =
                            listOfNotNull(
                                    hostName(w, session.host).takeIf { session.host.isNotBlank() },
                                    program(session.kind).takeIf { session.kind != "terminal" },
                                    session.folder,
                                )
                                .joinToString(" · ")
                        Text(
                            details,
                            color = colors.muted,
                            fontSize = 12.sp,
                            lineHeight = 16.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Spacer(Modifier.width(Spacing.controlGap))
                    Glyph(R.drawable.ic_chevron_down, 14)
                }
            } else {
                Text(
                    w.computer.ifBlank { "Stoat" },
                    Modifier.weight(1f).padding(start = Spacing.controlGap),
                    fontSize = 17.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (session != null && session.kind != "terminal")
                Tool(
                    if (w.terminal) R.drawable.ic_message_square else R.drawable.ic_terminal,
                    if (w.terminal) t("切换为对话", "Show chat") else t("切换为终端", "Show terminal"),
                    w.writable,
                ) { controller.pane(w, "toggle_view") }
            if (w.sessions.size > 1)
                Tool(R.drawable.ic_list_tree, t("切换窗格", "Switch pane")) { go(Page.Search) }
            if (session != null)
                Tool(R.drawable.ic_columns_2, t("分屏", "Split pane"), w.writable) {
                    popup(Popup.Split)
                }
        }
        HorizontalDivider(color = colors.line)
    }
    w.delivery?.let { DeliveryBanner(w, it, controller) }
    when {
        !w.connected || session?.online == false -> {
            Column(
                Modifier.fillMaxSize().padding(horizontal = Spacing.sectionGap),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Glyph(R.drawable.ic_cloud_off, 36)
                Spacer(Modifier.height(Spacing.blockGap))
                Text(
                    if (!w.connected) t("电脑已断开", "Computer disconnected")
                    else t("远程主机离线", "Remote host offline"),
                    fontSize = 18.sp,
                )
                Spacer(Modifier.height(Spacing.itemGap))
                if (!w.connected) {
                    Button(onClick = { controller.dispatch("reconnect") }) {
                        Text(t("重新连接", "Reconnect"))
                    }
                } else {
                    TextButton(onClick = { go(Page.Sessions) }) {
                        Text(t("选择在线会话", "Choose online session"))
                    }
                }
            }
        }
        session == null -> {
            Column(
                Modifier.fillMaxSize().padding(Spacing.sectionGap),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                if (w.busy) {
                    CircularProgressIndicator()
                } else {
                    Glyph(R.drawable.ic_folder_plus, 36, colors.accent)
                    Spacer(Modifier.height(Spacing.blockGap))
                    Text(
                        t("打开工作目录", "Open a directory"),
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 18.sp,
                    )
                    Spacer(Modifier.height(Spacing.controlGap))
                    Text(
                        t("选择电脑上的目录和打开方式", "Choose a folder and an agent on your computer"),
                        color = colors.muted,
                        fontSize = 14.sp,
                        textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                    )
                    Spacer(Modifier.height(Spacing.groupGap))
                    Box(Modifier.widthIn(max = 260.dp)) {
                        Primary(t("选择目录", "Choose directory"), R.drawable.ic_folder_open, onClick = create)
                    }
                }
            }
        }
        w.terminal || session.kind == "terminal" -> {
            key(w.active) { Terminal(w, controller) }
        }
        else -> {
            Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
                key(w.active) { Thread(w, Modifier.weight(1f).widthIn(max = 792.dp)) }
                if (session.status == "waiting") {
                    Text(
                        t("等待确认，请从顶部切换到终端处理", "Awaiting input. Use the terminal button at the top."),
                        Modifier.widthIn(max = 792.dp).fillMaxWidth().padding(horizontal = Spacing.gutter)
                            .background(colors.soft, RoundedCornerShape(12.dp))
                            .padding(Spacing.itemGap),
                        color = colors.muted,
                        fontSize = 14.sp,
                    )
                }
                if (!short || session.status != "waiting")
                    Box(Modifier.widthIn(max = 792.dp)) {
                        ChatInput(w, controller, { popup(Popup.Attach) }, { go(Page.Recipients) })
                    }
            }
        }
    }
}

@Composable
internal fun Thread(w: Workspace, modifier: Modifier) {
    val session = w.current ?: return
    val running = session.status == "running"
    if (w.entries.isEmpty() && !running) {
        Column(
            modifier.fillMaxWidth().padding(Spacing.blockGap),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            AgentIcon(session.kind, true, 36)
            Spacer(Modifier.height(Spacing.blockGap))
            Text(
                t("与 " + program(session.kind) + " 开始对话", "Chat with " + program(session.kind)),
                fontSize = 18.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Spacer(Modifier.height(Spacing.controlGap))
            Text(
                hostName(w, session.host) + " · " + session.cwd,
                color = colors.muted,
                fontSize = 14.sp,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        return
    }
    val tail = w.entries.size + (if (running) 1 else 0)
    val list = rememberLazyListState(initialFirstVisibleItemIndex = tail)
    var followsTail by remember(w.active) { mutableStateOf(true) }
    LaunchedEffect(list.isScrollInProgress) {
        if (!list.isScrollInProgress) followsTail = !list.canScrollForward
    }
    LaunchedEffect(w.active, tail, w.entries) {
        if (followsTail && !list.isScrollInProgress) list.scrollToItem(tail)
    }
    LazyColumn(
        modifier.fillMaxWidth().padding(horizontal = Spacing.gutter),
        state = list,
        contentPadding = PaddingValues(top = Spacing.groupGap, bottom = Spacing.itemGap),
    ) {
        itemsIndexed(
            w.entries,
            key = { index, entry -> w.active + "-" + index + "-" + entry.role },
        ) { index, entry ->
            when (entry.role) {
                "user" ->
                    Row(
                        Modifier.fillMaxWidth().padding(bottom = Spacing.replyGap),
                        horizontalArrangement = Arrangement.End,
                    ) {
                        Box(
                            Modifier.fillMaxWidth(.85f)
                                .wrapContentWidth(Alignment.End)
                                .background(
                                    if (colors.dark) colors.surface else colors.panel,
                                    RoundedCornerShape(16.dp),
                                )
                                .padding(horizontal = Spacing.bubbleInset, vertical = Spacing.bubbleVertical)
                        ) {
                            SelectionContainer {
                                Text(
                                    entry.text,
                                    fontSize = w.prefs.chatSize.sp,
                                    lineHeight = (w.prefs.chatSize * 1.45f).sp,
                                )
                            }
                        }
                    }
                "reply" ->
                    Column(Modifier.fillMaxWidth().padding(bottom = if (w.entries.getOrNull(index + 1)?.role == "user") Spacing.turnGap else Spacing.itemGap)) {
                        Markdown(entry.text, w.prefs.chatSize)
                        CopyText(entry.text, t("复制回复", "Copy response"))
                    }
                "file" -> {
                    if (index == 0 || w.entries[index - 1].role != "file") {
                        var end = index + 1
                        while (end < w.entries.size && w.entries[end].role == "file") end++
                        FileChips(w.entries.subList(index, end))
                    }
                }
                "tool", "thinking" -> ActivityDetail(entry, w.prefs.chatSize)
            }
        }
        if (running)
            item {
                Row(
                    Modifier.padding(vertical = Spacing.itemGap),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
                    Text(
                        t("执行中", "Working"),
                        Modifier.padding(start = Spacing.controlGap),
                        fontSize = 14.sp,
                        color = colors.muted,
                    )
                }
            }
        item { Spacer(Modifier.height(1.dp)) }
    }
}

@Composable
private fun ActivityDetail(entry: Entry, size: Int) {
    val thinking = entry.role == "thinking"
    var expanded by remember(entry.role, entry.text) { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp))
            .clickable { expanded = !expanded }.heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Glyph(if (thinking) R.drawable.ic_sparkles else R.drawable.ic_terminal, 16)
        Text(
            if (thinking) t("思考摘要", "Reasoning summary") else entry.text,
            Modifier.weight(1f, false).padding(horizontal = Spacing.controlGap),
            fontFamily = if (thinking) null else mono,
            color = colors.muted,
            fontSize = 13.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Glyph(if (expanded) R.drawable.ic_chevron_down else R.drawable.ic_chevron_right, 14)
    }
    if (expanded) {
        if (thinking) {
            Box(Modifier.fillMaxWidth().padding(start = Spacing.sectionGap, bottom = Spacing.itemGap)) {
                CompositionLocalProvider(LocalContentColor provides colors.muted) {
                    Markdown(entry.text, size - 1)
                }
            }
        } else {
            val body = listOf(entry.text, entry.detail).filter(String::isNotBlank).joinToString("\n\n")
            CodePanel(body, t("调用详情", "Tool call"), size)
        }
    }
}

@Composable
internal fun SessionLabel(label: String, suffix: String, tint: androidx.compose.ui.graphics.Color) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            label,
            Modifier.weight(1f, fill = false),
            fontSize = 14.sp,
            lineHeight = 18.sp,
            color = tint,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (suffix.isNotEmpty())
            Text(" " + suffix, fontSize = 12.sp, lineHeight = 18.sp, color = tint)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun FileChips(files: List<Entry>) {
    var show by remember(files) { mutableStateOf<Entry?>(null) }
    FlowRow(
        Modifier.fillMaxWidth().padding(vertical = Spacing.detailGap),
        horizontalArrangement = Arrangement.spacedBy(Spacing.controlGap),
    ) {
        files.forEach { entry ->
            Row(
                Modifier.heightIn(min = 44.dp)
                    .widthIn(max = 300.dp)
                    .clickable { show = entry }
                    .padding(vertical = Spacing.controlGap)
                    .background(colors.panel, RoundedCornerShape(8.dp))
                    .padding(horizontal = Spacing.controlGap, vertical = Spacing.detailGap),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Glyph(R.drawable.ic_file_code, 14)
                Text(
                    entry.text,
                    Modifier.weight(1f, fill = false).padding(start = Spacing.controlGap),
                    color = colors.muted,
                    fontSize = 12.sp,
                    lineHeight = 18.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                entry.added
                    ?.takeIf { it > 0 }
                    ?.let {
                        Text(
                            " +" + it,
                            color = colors.positive,
                            fontSize = 12.sp,
                            lineHeight = 18.sp,
                        )
                    }
                entry.removed
                    ?.takeIf { it > 0 }
                    ?.let {
                        Text(" −" + it, color = colors.error, fontSize = 12.sp, lineHeight = 18.sp)
                    }
            }
        }
    }
    show?.let { entry ->
        Sheet({ show = null }) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(entry.text, Modifier.weight(1f), fontFamily = mono, fontSize = 13.sp)
                Tool(R.drawable.ic_x, t("关闭", "Close")) { show = null }
            }
            CodePanel(entry.detail.ifBlank { entry.text }, "diff", 14)
        }
    }
}

@Composable
private fun DeliveryBanner(w: Workspace, item: DeliveryReview, controller: MobileController) {
    var reviewing by remember(item.ticket) { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().background(colors.soft)
            .clickable { reviewing = true }
            .heightIn(min = Spacing.hit).padding(horizontal = Spacing.gutter),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.controlGap),
    ) {
        Glyph(R.drawable.ic_circle_alert, 16, colors.waiting)
        Text(t("发送结果未知，点此核对", "Delivery unknown. Review message"),
            modifier = Modifier.weight(1f), fontSize = 14.sp, maxLines = 1,
            overflow = TextOverflow.Ellipsis)
        Glyph(R.drawable.ic_chevron_right, 14)
    }
    if (!reviewing) return
    AlertDialog(
        onDismissRequest = { reviewing = false },
        title = {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(t("核对发送结果", "Check delivery"), Modifier.weight(1f), fontSize = 18.sp)
                CopyText(item.text, t("复制消息", "Copy message"))
            }
        },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(Spacing.itemGap)) {
                Text(item.caption, color = colors.muted, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(t("请先查看原会话。Stoat 不会自动重发，确认后将移除这条记录。",
                    "Check the original conversation first. Stoat won't resend. Marking reviewed removes this record."))
                SelectionContainer { Text(item.text) }
            }
        },
        dismissButton = {
            if (w.sessions.any { it.id == item.target && it.online }) {
                TextButton(onClick = {
                    controller.dispatch("open_delivery", "ticket" to item.ticket)
                    reviewing = false
                }) { Text(t("查看原会话", "Open conversation")) }
            }
            TextButton(onClick = { reviewing = false }) { Text(t("稍后", "Later")) }
        },
        confirmButton = {
            TextButton(onClick = {
                controller.dispatch("dismiss_delivery", "ticket" to item.ticket)
                reviewing = false
            }) { Text(t("已核对", "Mark reviewed")) }
        },
    )
}
