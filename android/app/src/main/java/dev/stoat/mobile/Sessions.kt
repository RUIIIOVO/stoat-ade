package dev.stoat.mobile

import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun hostName(w: Workspace, name: String) =
    w.hosts.firstOrNull { it.name == name }?.label?.takeIf { it.isNotBlank() }
        ?: name.ifEmpty { w.computer.ifBlank { t("本机", "Computer") } }

@Composable
private fun Mark(s: Session) {
    if (!s.online) {
        Box(Modifier.size(32.dp), contentAlignment = Alignment.Center) {
            Glyph(R.drawable.ic_cloud_off, 16)
        }
        return
    }
    val label =
        when (s.status) {
            "waiting" -> t("等待输入", "Input required")
            "running" -> t("执行中", "Running")
            "done" -> if (s.unread) t("已完成", "Done") else return
            "error" -> if (s.unread) t("报错", "Error") else return
            else -> return
        }
    Box(
        Modifier.size(32.dp).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        if (s.status == "running")
            CircularProgressIndicator(Modifier.size(12.dp), strokeWidth = 2.dp)
        else
            Box(
                Modifier.size(8.dp)
                    .background(
                        when (s.status) {
                            "waiting" -> colors.waiting
                            "error" -> colors.error
                            else -> colors.accent
                        },
                        CircleShape,
                    )
            )
    }
}

@Composable
private fun SessionRow(s: Session, selected: Boolean, suffix: String, choose: () -> Unit) {
    Row(
        Modifier.fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(
                if (selected) colors.surface else androidx.compose.ui.graphics.Color.Transparent
            )
            .clickable(onClick = choose)
            .padding(start = Spacing.rowInset + Spacing.treeIndent, end = Spacing.controlGap)
            .heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        AgentIcon(s.kind, selected)
        Spacer(Modifier.width(Spacing.controlGap))
        Text(
            s.label,
            Modifier.weight(1f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            color = if (selected) colors.ink else colors.muted,
            fontSize = 15.sp,
        )
        if (suffix.isNotEmpty())
            Text(suffix, Modifier.padding(start = Spacing.detailGap), color = colors.subtle, fontSize = 12.sp)
        Mark(s)
    }
}

private fun LazyItemScope.treeMotion() =
    Modifier.animateItem(
        fadeInSpec = tween(160),
        placementSpec = tween(190),
        fadeOutSpec = tween(120),
    )

@Composable
internal fun Sessions(
    w: Workspace,
    controller: MobileController,
    go: (Page) -> Unit,
    create: (Pair<String, String>?) -> Unit,
) {
    w.preview?.let { (id, text) ->
        val context = androidx.compose.ui.platform.LocalContext.current
        val close = { controller.dispatch("review_draft", "id" to "") }
        AlertDialog(
            onDismissRequest = close,
            title = { Text(t("原会话已不可用，请核对后复制草稿。", "Session unavailable. Review the draft before copying.")) },
            text = { Text(text, Modifier.verticalScroll(rememberScrollState())) },
            confirmButton = {
                TextButton(onClick = {
                    val clip = android.content.ClipData.newPlainText("Stoat", text)
                    clip.description.extras = android.os.PersistableBundle().apply {
                        putBoolean("android.content.extra.IS_SENSITIVE", true)
                    }
                    context.getSystemService(android.content.ClipboardManager::class.java)?.setPrimaryClip(clip)
                }) { Text(t("复制草稿", "Copy draft")) }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = { controller.dispatch("review_draft", "id" to id, "discard" to true) }) {
                        Text(t("丢弃草稿", "Discard draft"), color = colors.error)
                    }
                    TextButton(onClick = close) { Text(t("关闭", "Close")) }
                }
            },
        )
    }
    val expanded = remember { mutableStateMapOf<Pair<String, String>, Boolean>() }
    val folded = remember { mutableStateMapOf<Pair<String, String>, Boolean>() }
    val hostsFolded = remember { mutableStateMapOf<String, Boolean>() }
    val groups = w.sessions.groupBy { it.host }
    val hosts = (w.hosts.map { it.name } + groups.keys).distinct()
    Row(
        Modifier.heightIn(min = Spacing.bar).fillMaxWidth().padding(start = Spacing.controlGap, end = Spacing.itemGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Spacer(Modifier.width(Spacing.itemGap))
        Image(painterResource(R.drawable.ic_stoat), null, Modifier.size(28.dp))
        Spacer(Modifier.width(Spacing.controlGap))
        Column(Modifier.weight(1f)) {
            Text("Stoat", fontSize = 18.sp, fontWeight = FontWeight.SemiBold)
            Text(w.connectionLabel(), color = colors.muted, fontSize = 12.sp, lineHeight = 15.sp,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Tool(R.drawable.ic_x, t("关闭", "Close")) { go(Page.Home) }
    }
    Column(Modifier.padding(horizontal = Spacing.railInset)) {
        ActionRow(t("新对话", "New chat"), R.drawable.ic_square_pen) { create(null) }
        ActionRow(t("搜索", "Search"), R.drawable.ic_search) { go(Page.Search) }
        HorizontalDivider(Modifier.padding(horizontal = Spacing.railInset).padding(top = Spacing.controlGap), color = colors.line)
        Row(
            Modifier.fillMaxWidth().padding(start = Spacing.rowInset),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                t("工作空间", "Workspaces"),
                Modifier.weight(1f),
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
                color = colors.muted,
            )
            val title = t("新建工作空间", "New workspace")
            TextButton(
                modifier = Modifier.semantics { contentDescription = title },
                enabled = w.connected && !w.busy,
                onClick = { create((w.current?.takeIf { it.online }?.host ?: "") to "") },
                colors = ButtonDefaults.textButtonColors(contentColor = colors.muted),
            ) {
                Glyph(R.drawable.ic_folder_plus, 16)
                Spacer(Modifier.width(Spacing.detailGap))
                Text(t("新建", "New"), fontSize = 14.sp)
            }
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = Spacing.blockGap)) {
            items(w.recoverable, key = { "saved:$it" }) { id ->
                ActionRow(t("未发送的草稿", "Saved draft") + " · " + id.substringBefore(':'), R.drawable.ic_file_code) {
                    controller.dispatch("review_draft", "id" to id)
                }
            }
            hosts.forEach { host ->
                if (hosts.size > 1 || host.isNotBlank()) {
                    item(key = "host:$host") {
                        val online = w.hosts.firstOrNull { it.name == host }?.online != false
                        Row(treeMotion(), verticalAlignment = Alignment.CenterVertically) {
                            Row(
                                Modifier.weight(1f)
                                    .heightIn(min = 48.dp)
                                    .clickable { hostsFolded[host] = hostsFolded[host] != true }
                                    .padding(start = Spacing.rowInset),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Glyph(
                                    if (online) R.drawable.ic_monitor else R.drawable.ic_cloud_off,
                                    18,
                                )
                                Spacer(Modifier.width(Spacing.itemGap))
                                Text(
                                    hostName(w, host),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    fontSize = 13.sp,
                                    color = colors.muted,
                                )
                            }
                            Tool(
                                R.drawable.ic_folder_plus,
                                t("打开目录", "Open directory"),
                                online && w.connected,
                            ) {
                                create(host to "")
                            }
                        }
                    }
                }
                if (hostsFolded[host] != true) {
                    groups[host]
                        .orEmpty()
                        .groupBy { it.cwd }
                        .forEach { (path, rows) ->
                            val group = host to path
                            val directoryKey = "${host.length}:$host:$path"
                            item(key = "directory:$directoryKey") {
                                Row(treeMotion(), verticalAlignment = Alignment.CenterVertically) {
                                    Row(
                                        Modifier.weight(1f)
                                            .heightIn(min = 48.dp)
                                            .clickable { folded[group] = folded[group] != true }
                                            .padding(start = Spacing.rowInset),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Glyph(
                                            if (folded[group] == true) R.drawable.ic_folder
                                            else R.drawable.ic_folder_open
                                        )
                                        Spacer(Modifier.width(Spacing.itemGap))
                                        Text(
                                            rows.first().folder.ifBlank { "~" },
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                            fontSize = 15.sp,
                                            fontWeight = FontWeight.Medium,
                                        )
                                    }
                                    Tool(
                                        R.drawable.ic_plus,
                                        t("新建会话", "New session"),
                                        w.connected && rows.first().online,
                                    ) {
                                        create(group)
                                    }
                                }
                            }
                            if (folded[group] != true) {
                                val all = expanded[group] == true
                                val active = rows.firstOrNull { it.id == w.active }
                                val visible =
                                    if (all || rows.size <= 6) rows
                                    else if (active != null && active !in rows.take(5))
                                        rows.take(4) + active
                                    else rows.take(5)
                                items(visible, key = { "session:${it.id}" }) { s ->
                                    Box(treeMotion()) {
                                        SessionRow(s, s.id == w.active, w.suffix(s)) {
                                            controller.choose(s.id)
                                            go(Page.Home)
                                        }
                                    }
                                }
                                if (rows.size > 6)
                                    item(key = "more:$directoryKey") {
                                        Row(
                                            treeMotion().fillMaxWidth()
                                                .clickable { expanded[group] = !all }
                                                .heightIn(min = 48.dp)
                                                .padding(start = Spacing.rowInset + Spacing.treeIndent),
                                            verticalAlignment = Alignment.CenterVertically,
                                        ) {
                                            Glyph(
                                                if (all) R.drawable.ic_chevron_up
                                                else R.drawable.ic_chevron_down,
                                                16,
                                            )
                                            Spacer(Modifier.width(Spacing.itemGap))
                                            val remaining = rows.size - 5
                                            Text(
                                                if (all) t("收起列表", "Show less")
                                                else
                                                    t(
                                                        "另有 " + remaining + " 个会话",
                                                        "Show " + remaining + " more",
                                                    ),
                                                color = colors.muted,
                                                fontSize = 13.sp,
                                            )
                                        }
                                    }
                            }
                        }
                }
                item { Spacer(Modifier.height(Spacing.itemGap)) }
            }
        }
        ActionRow(t("设置", "Settings"), R.drawable.ic_settings) { go(Page.Settings) }
        Spacer(Modifier.height(Spacing.controlGap))
    }
}

@Composable
internal fun Picker(
    w: Workspace,
    controller: MobileController,
    recipients: Boolean,
    back: () -> Unit,
) {
    var search by remember { mutableStateOf("") }
    var host by remember { mutableStateOf<String?>(null) }
    val focus = remember { FocusRequester() }
    fun matches(): List<Session> {
        val terms = search.trim().lowercase().split(Regex("\\s+"))
        return w.sessions.filter { session ->
            val label =
                listOf(
                        session.label,
                        session.cwd,
                        session.kind,
                        program(session.kind),
                        session.host,
                        w.hosts.firstOrNull { it.name == session.host }?.label.orEmpty(),
                        w.computer,
                    )
                    .joinToString(" ")
                    .lowercase()
            (!recipients ||
                (session.online && session.id != w.active && session.kind != "terminal")) &&
                (host == null || session.host == host) &&
                terms.all { label.contains(it) }
        }
    }
    val rows = matches()
    val choose: (Session) -> Unit = {
        if (recipients) controller.pane(w, "recipient", "id" to it.id) else controller.choose(it.id)
        back()
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Row(
        Modifier.height(Spacing.bar).fillMaxWidth().padding(horizontal = Spacing.controlGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Tool(R.drawable.ic_arrow_left, t("返回", "Back"), onClick = back)
        val hint =
            if (recipients) t("选择收件人", "Select recipient")
            else t("搜索会话或目录", "Search sessions or folders")
        BasicTextField(
            search,
            onValueChange = { search = it.take(256) },
            modifier =
                Modifier.weight(1f).focusRequester(focus).semantics { contentDescription = hint },
            textStyle = TextStyle(color = colors.ink, fontSize = 16.sp),
            singleLine = true,
            cursorBrush = SolidColor(colors.accent),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { matches().singleOrNull()?.let(choose) }),
            decorationBox = { inner ->
                Box(contentAlignment = Alignment.CenterStart) {
                    if (search.isEmpty()) Text(hint, color = colors.muted, fontSize = 16.sp)
                    inner()
                }
            },
        )
        if (search.isNotEmpty()) Tool(R.drawable.ic_x, t("清空", "Clear")) { search = "" }
    }
    HorizontalDivider(color = colors.line)
    if (w.hosts.size > 1) {
        Row(
            Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Spacing.gutter),
            horizontalArrangement = Arrangement.spacedBy(Spacing.controlGap),
        ) {
            FilterChip(
                selected = host == null,
                onClick = { host = null },
                label = { Text(t("全部主机", "All hosts")) },
            )
            w.hosts.forEach { h ->
                FilterChip(
                    selected = host == h.name,
                    onClick = { host = h.name },
                    label = { Text(hostName(w, h.name)) },
                )
            }
        }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(Spacing.itemGap)) {
        if (rows.isEmpty())
            item {
                Text(
                    t("没有匹配的会话", "No matching sessions"),
                    Modifier.padding(Spacing.blockGap),
                    color = colors.muted,
                )
            }
        rows
            .groupBy { it.host to it.cwd }
            .forEach { (dir, group) ->
                item {
                    Row(
                        Modifier.heightIn(min = 40.dp).padding(horizontal = Spacing.railInset),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Glyph(R.drawable.ic_folder_open, 16)
                        Spacer(Modifier.width(Spacing.controlGap))
                        Text(
                            dir.second + " · " + hostName(w, dir.first),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            color = colors.muted,
                            fontSize = 13.sp,
                        )
                    }
                }
                items(group, key = { it.id }) { s ->
                    SessionRow(s, s.id == if (recipients) w.recipient else w.active, w.suffix(s)) {
                        choose(s)
                    }
                }
            }
    }
}

@Composable
private fun RowScope.ProgramLabel(kind: String) {
    AgentIcon(kind, active = true)
    Spacer(Modifier.width(Spacing.itemGap))
    Text(
        if (kind == "terminal") t("终端", "Terminal") else program(kind),
        Modifier.weight(1f),
        fontSize = 14.sp,
        color = colors.ink,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

@Composable
internal fun ProgramSelector(kinds: List<String>, current: String, choose: (String) -> Unit) {
    Text(t("打开方式", "Open with"), color = colors.muted, fontSize = 13.sp)
    Spacer(Modifier.height(Spacing.controlGap))
    val options = kinds.map { it to if (it == "terminal") t("终端", "Terminal") else program(it) }
    ChoiceField(current, options, Modifier.fillMaxWidth(), agents = true, set = choose)

}

@Composable
internal fun NewSession(
    w: Workspace,
    initial: Pair<String, String>?,
    close: () -> Unit,
    create: (String, String, String, Boolean) -> Unit,
) {
    val hosts = w.hosts.ifEmpty { listOf(Host("", true, w.agents)) }.filter { it.online }
    var host by remember(initial) { mutableStateOf(w.newSessionHost(initial?.first)) }
    var path by
        remember(host) {
            mutableStateOf(
                when {
                    initial != null && initial.first == host -> initial.second
                    w.current?.host == host -> w.current?.cwd.orEmpty()
                    else -> ""
                }
            )
        }
    val kinds = (hosts.firstOrNull { it.name == host }?.agents.orEmpty() + "terminal").distinct()
    var kind by remember(host, kinds) {
        mutableStateOf(w.initialProgram(host, kinds))
    }
    var terminal by remember { mutableStateOf(w.prefs.startTerminal) }
    AlertDialog(
        onDismissRequest = close,
        title = {
            Text(
                if (initial != null) t("新建工作空间", "New workspace") else t("新建会话", "New session"),
                fontSize = 18.sp,
            )
        },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                var hostMenu by remember { mutableStateOf(false) }
                Box {
                    TextButton(onClick = { hostMenu = true }) {
                        Text(hostName(w, host) + if (hosts.none { it.name == host }) t("（离线）", " (offline)") else "")
                        Glyph(R.drawable.ic_chevron_down, 14)
                    }
                    DropdownMenu(expanded = hostMenu, onDismissRequest = { hostMenu = false }) {
                        hosts.forEach { h ->
                            DropdownMenuItem(
                                text = { Text(hostName(w, h.name)) },
                                onClick = {
                                    host = h.name
                                    hostMenu = false
                                },
                            )
                        }
                    }
                }
                OutlinedTextField(
                    path,
                    onValueChange = { path = it },
                    label = { Text(t("工作目录", "Directory")) },
                    placeholder = { Text("~") },
                    singleLine = true,
                    shape = RoundedCornerShape(10.dp),
                )
                Spacer(Modifier.height(Spacing.fieldGap))
                ProgramSelector(kinds, kind) { kind = it }
                if (kind != "terminal")
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text(t("以终端视图打开", "Terminal view"), Modifier.weight(1f), fontSize = 14.sp)
                        Switch(terminal, { terminal = it })
                    }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    create(kind, host, path.trim().ifEmpty { "~" }, terminal || kind == "terminal")
                },
                enabled = w.connected && !w.busy && hosts.any { it.name == host },
            ) {
                Text(t("打开", "Open"))
            }
        },
        dismissButton = { TextButton(onClick = close) { Text(t("取消", "Cancel")) } },
    )
}

@Composable
internal fun RenameSession(w: Workspace, close: () -> Unit, rename: (String) -> Unit) {
    var value by remember(w.active) { mutableStateOf(w.current?.title.orEmpty()) }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(t("重命名", "Rename"), fontSize = 18.sp) },
        text = {
            OutlinedTextField(
                value,
                { value = it.take(80) },
                singleLine = true,
                shape = RoundedCornerShape(10.dp),
            )
        },
        confirmButton = {
            TextButton(onClick = { rename(value.trim()) }, enabled = value.isNotBlank()) {
                Text(t("保存", "Save"))
            }
        },
        dismissButton = { TextButton(onClick = close) { Text(t("取消", "Cancel")) } },
    )
}

/** Adding a tab and splitting use the same host inventory; only split needs an axis. */
@Composable
internal fun ProgramSheet(
    w: Workspace,
    host: String,
    split: Boolean,
    dismiss: () -> Unit,
    choose: (kind: String, axis: String) -> Unit,
) {
    val kinds = (w.agentsFor(host) + "terminal").distinct()
    Sheet(dismiss) {
        if (split) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 32.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    t("分屏", "Split"),
                    Modifier.weight(1f).padding(start = Spacing.rowInset),
                    fontSize = 12.sp,
                    color = colors.muted,
                )
                for (title in listOf(t("向右", "Right"), t("向下", "Down"))) {
                    Box(Modifier.width(48.dp), contentAlignment = Alignment.Center) {
                        Text(title, fontSize = 12.sp, color = colors.muted, maxLines = 1)
                    }
                }
            }
        }
        kinds.forEach { kind ->
            if (kind == "terminal" && kinds.size > 1)
                HorizontalDivider(Modifier.padding(vertical = Spacing.detailGap), color = colors.line)
            val name = if (kind == "terminal") t("终端", "Terminal") else program(kind)
            val enable =
                w.connected && !w.busy && w.hosts.firstOrNull { it.name == host }?.online != false
            val row = Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(8.dp))
            Row(
                (if (split) row else row.clickable(enabled = enable) { choose(kind, "") }).padding(
                    start = Spacing.rowInset
                ),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ProgramLabel(kind)
                if (split) {
                    Tool(R.drawable.ic_columns_2, t("向右分屏", "Split right") + " · " + name, enable) {
                        choose(kind, "right")
                    }
                    Tool(R.drawable.ic_rows, t("向下分屏", "Split down") + " · " + name, enable) {
                        choose(kind, "down")
                    }
                }
            }
        }
    }
}
