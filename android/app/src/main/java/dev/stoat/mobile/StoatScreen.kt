package dev.stoat.mobile

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.round
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

internal val LocalWindowHeight = compositionLocalOf { 800.dp }

internal enum class Page {
    Home,
    Scan,
    Sessions,
    Search,
    Recipients,
    Settings,
    General,
    Appearance,
    Agents,
    Terminal,
    Connection,
    Sync,
}

internal enum class Popup {
    None,
    Create,
    NewTab,
    Split,
    Menu,
    Rename,
    Close,
    Attach,
    Forget,
}

@Composable
internal fun StoatScreen(w: Workspace, controller: MobileController, issue: String) {
    var page by rememberSaveable { mutableStateOf(Page.Home) }
    var popup by remember(w.active) { mutableStateOf(Popup.None) }
    var source by rememberSaveable { mutableStateOf("") }
    var location by remember { mutableStateOf<Pair<String, String>?>(null) }
    val settings =
        page in
            setOf(
                Page.Settings,
                Page.General,
                Page.Appearance,
                Page.Terminal,
                Page.Connection,
                Page.Sync,
                Page.Agents,
            )
    val back: () -> Unit = {
        page =
            when (page) {
                Page.General,
                Page.Appearance,
                Page.Terminal,
                Page.Agents,
                Page.Sync,
                Page.Connection -> Page.Settings
                else -> Page.Home
            }
    }
    var initialNavigation by rememberSaveable { mutableStateOf(true) }
    LaunchedEffect(w.connected, w.active, w.sessions.isNotEmpty()) {
        if (w.connected && w.sessions.isNotEmpty() && initialNavigation) {
            initialNavigation = false
            if (!w.prefs.restore && w.active.isEmpty() && page == Page.Home) page = Page.Sessions
        }
    }
    val create: (Pair<String, String>?) -> Unit = { selected ->
        val active = w.current
        val default = active?.let { w.defaultAgent(it.host) }
        if (
            selected == null && active?.online == true && default != null && w.connected && !w.busy
        ) {
            controller.pane(
                w,
                "open",
                "kind" to default,
                "host" to active.host,
                "cwd" to active.cwd,
                "terminal" to w.prefs.startTerminal,
            )
            page = Page.Home
        } else {
            location = selected
            popup =
                if (selected != null && selected.second.isNotBlank()) Popup.NewTab else Popup.Create
        }
    }
    var closePrompt by remember(w.active) { mutableStateOf<ClosePrompt?>(null) }
    val closePane: () -> Unit = {
        if (w.writable) {
            controller.pane(w, "close", "confirmed" to false)
            popup = Popup.None
        }
    }
    BackHandler(page != Page.Home && popup == Popup.None, back)
    LaunchedEffect(w.active) { if (page == Page.Recipients && source != w.active) page = Page.Home }
    LaunchedEffect(w.connection) {
        if (w.connection == "revoked" || w.connection == "unpaired") {
            if (!settings) page = Page.Home
            popup = Popup.None
        }
    }
    LaunchedEffect(w.confirmClose, w.revision) {
        if (w.connected && w.confirmClose == w.active && w.closePrompt != null) {
            closePrompt = w.closePrompt
            popup = Popup.Close
        }
    }
    LaunchedEffect(w.connected) {
        if (!w.connected) {
            closePrompt = null
            if (popup != Popup.Forget) popup = Popup.None
            if (!settings && page != Page.Scan) page = Page.Home
        }
    }
    BoxWithConstraints(
        Modifier.fillMaxSize()
            .background(colors.canvas)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .imePadding()
    ) {
        CompositionLocalProvider(LocalWindowHeight provides maxHeight) {
            Column(Modifier.fillMaxSize()) {
                when {
                    settings ->
                        Settings(page, w, controller, { page = it }, back) { popup = Popup.Forget }
                    page == Page.Scan ->
                        Scanner(back) { code ->
                            page = Page.Home
                            controller.pair(code)
                        }
                    !w.connected ->
                        Pairing(w, controller, { page = Page.Settings }, { page = Page.Scan })
                    page == Page.Search || page == Page.Recipients ->
                        Picker(w, controller, page == Page.Recipients, back)
                    else -> AnimatedContent(
                        targetState = page == Page.Sessions,
                        modifier = Modifier.fillMaxSize(),
                        transitionSpec = {
                            if (targetState) {
                                slideInHorizontally(tween(220)) { -it } togetherWith fadeOut(tween(220))
                            } else {
                                (fadeIn(tween(220)) togetherWith slideOutHorizontally(tween(220)) { -it })
                                    .apply { targetContentZIndex = -1f }
                            }
                        },
                        label = "workspace sidebar",
                    ) { drawer ->
                        Column(Modifier.fillMaxSize().background(if (drawer) colors.panel else colors.canvas)) {
                            if (drawer) {
                                Sessions(w, controller, { page = it }, create)
                            } else {
                                PaneContext(w, controller, { popup = Popup.Rename }, closePane) {
                                    Home(w, controller, { page = it }, { popup = it }, { create(null) })
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    val close = { popup = Popup.None }
    when (popup) {
        Popup.None -> Unit
        Popup.Menu ->
            Sheet(close) {
                val session = w.current
                if (session != null) {
                    ActionRow(t("重命名", "Rename"), R.drawable.ic_pencil) { popup = Popup.Rename }
                    ActionRow(t("关闭窗格", "Close pane"), R.drawable.ic_x, destructive = true) {
                        closePane()
                    }
                }
            }
        Popup.Attach ->
            Sheet(close) {
                ActionRow(t("发送给智能体", "Send to agent"), R.drawable.ic_at_sign) {
                    close()
                    source = w.active
                    page = Page.Recipients
                }
            }
        Popup.Split ->
            ProgramSheet(w, w.current?.host.orEmpty(), true, close) { kind, axis ->
                controller.pane(w, "split", "kind" to kind, "axis" to axis)
                close()
            }
        Popup.NewTab ->
            location?.let { (host, path) ->
                ProgramSheet(w, host, false, close) { kind, _ ->
                    controller.dispatch(
                        "open",
                        "kind" to kind,
                        "host" to host,
                        "cwd" to path,
                        "terminal" to (w.prefs.startTerminal || kind == "terminal"),
                    )
                    page = Page.Home
                    close()
                }
            }
        Popup.Create ->
            NewSession(w, location, close) { kind, host, path, terminal ->
                controller.dispatch(
                    "open",
                    "kind" to kind,
                    "host" to host,
                    "cwd" to path,
                    "terminal" to terminal,
                )
                page = Page.Home
                close()
            }
        Popup.Rename ->
            RenameSession(w, close) { name ->
                controller.pane(w, "rename", "title" to name)
                close()
            }
        Popup.Forget,
        Popup.Close -> {
            val forget = popup == Popup.Forget
            val name = w.current?.let { it.label + w.suffix(it) }.orEmpty()
            val draft = closePrompt?.input == "draft"
            val unknown = closePrompt?.input == "unknown"
            val task = closePrompt?.task == true
            val title = if (forget) t("解除配对？", "Remove this pairing?") else t("关闭「$name」？", "Close “$name”?")
            val message = when {
                forget -> t(
                    "将删除本机配对凭据、草稿和待核对消息。电脑上的任务继续运行。若电脑未收到请求，请在电脑上另行撤销授权。",
                    "This deletes local pairing credentials, drafts and unconfirmed messages. Computer tasks keep running. If your computer misses the request, revoke access there too.",
                )
                draft && task -> t("关闭会停止当前任务，未发送的草稿也会丢失。", "Closing will stop the task and discard your unsent draft.")
                draft -> t("还有未发送的文字，关闭后将丢失。", "Closing will discard unsent text.")
                task && unknown -> t("无法确认终端输入框是否为空。关闭会停止当前任务并丢弃未发送的输入。", "Cannot verify the terminal input. Closing stops the task and discards any unsent text.")
                unknown -> t("无法确认终端输入框是否为空。关闭后，未发送的输入将丢失。", "Cannot verify the terminal input. Closing will discard any unsent text.")
                else -> t("关闭会停止电脑上的当前任务。未发送的输入将丢失。", "Closing stops the task on your computer and discards any unsent text.")
            }
            val action = when {
                forget -> t("解除配对", "Remove")
                task -> t("停止并关闭", "Stop and close")
                unknown -> t("仍要关闭", "Close anyway")
                else -> t("丢弃并关闭", "Discard and close")
            }
            AlertDialog(
                onDismissRequest = close,
                title = { Text(title, fontSize = 18.sp) },
                text = { Text(message) },
                confirmButton = {
                    TextButton(
                        onClick = {
                            if (forget) controller.dispatch("forget")
                            else if (w.writable && closePrompt != null) controller.pane(w, "close", "confirmed" to true)
                            if (forget) page = Page.Home
                            close()
                        }
                    ) {
                        Text(
                            action,
                            color = colors.error,
                        )
                    }
                },
                dismissButton = { TextButton(onClick = close) { Text(t("取消", "Cancel")) } },
            )
        }
    }
    val error =
        when (issue) {
            "save" -> t("无法安全保存配对信息，请重试。", "Couldn't store the pairing securely. Try again.")
            "read" ->
                t("无法读取配对信息。请先解锁手机再重试。", "Couldn't read the pairing. Unlock this phone and retry.")
            "erase" -> t("无法移除配对信息，请重试。", "Couldn't remove pairing data. Try again.")
            "core" -> t("无法读取工作区，请重启应用。", "The workspace could not load. Restart the app.")
            "relay" ->
                t(
                    "无法读取中继配置。请选择有效的 JSON 文件。",
                    "Could not read relay settings. Choose a valid JSON file.",
                )
            "code" ->
                t("无法识别配对码。请从电脑上获取新的配对码。", "Invalid pairing code. Get a new code on the computer.")
            else -> w.error
        }
    if (w.connection == "relay_confirmation" && error.isBlank()) {
        RelayConfirmation(w, controller)
    }
    var reset by remember(issue) { mutableStateOf(false) }
    if (reset) {
        AlertDialog(
            onDismissRequest = { reset = false },
            title = { Text(t("移除失效凭据？", "Remove unusable credential?"), fontSize = 18.sp) },
            text = {
                Text(
                    t(
                        "本机配对信息和草稿会被删除。需要再次扫描电脑上的配对码。",
                        "This removes the local pairing and drafts. Scan a new code on your computer to pair again.",
                    )
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        reset = false
                        controller.resetCredential()
                    }
                ) {
                    Text(t("移除", "Remove"), color = colors.error)
                }
            },
            dismissButton = { TextButton(onClick = { reset = false }) { Text(t("取消", "Cancel")) } },
        )
    } else if (error.isNotBlank()) {
        AlertDialog(
            onDismissRequest = controller::dismissIssue,
            text = { Text(error) },
            dismissButton = {
                if (issue == "read") {
                    TextButton(onClick = { reset = true }) {
                        Text(t("移除失效凭据", "Remove unusable credential"), color = colors.error)
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = controller::dismissIssue) {
                    Text(
                        if (issue in setOf("save", "read", "erase")) t("重试", "Retry")
                        else t("知道了", "OK")
                    )
                }
            },
        )
    }
}

// Only intercept the secondary mouse button. Touch still selects text and scrolls.
@Composable
private fun PaneContext(
    w: Workspace,
    controller: MobileController,
    rename: () -> Unit,
    closePane: () -> Unit,
    content: @Composable () -> Unit,
) {
    var anchor by remember(w.active, w.writable) { mutableStateOf<IntOffset?>(null) }
    val session = w.current
    Box(Modifier.fillMaxSize().pointerInput(w.active, w.writable) {
        if (!w.writable) return@pointerInput
        awaitPointerEventScope {
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                if (event.type == PointerEventType.Press && event.buttons.isSecondaryPressed) {
                    anchor = event.changes.first().position.round()
                    event.changes.forEach { it.consume() }
                }
            }
        }
    }) {
        Column(Modifier.fillMaxSize()) { content() }
        val point = anchor
        if (session != null && point != null) {
            Box(Modifier.offset { point }) {
                DropdownMenu(expanded = true, onDismissRequest = { anchor = null }) {
                    DropdownMenuItem(
                        text = { Text(t("重命名", "Rename")) },
                        leadingIcon = { Glyph(R.drawable.ic_pencil) },
                        onClick = { anchor = null; rename() },
                    )
                    if (session.kind != "terminal") {
                        DropdownMenuItem(
                            text = { Text(if (w.terminal) t("切换为对话", "Show chat") else t("切换为终端", "Show terminal")) },
                            leadingIcon = { Glyph(if (w.terminal) R.drawable.ic_message_square else R.drawable.ic_terminal) },
                            onClick = {
                                anchor = null
                                controller.pane(w, "toggle_view")
                            },
                        )
                    }
                    HorizontalDivider(color = colors.line)
                    for (axis in listOf("right", "down")) {
                        val right = axis == "right"
                        DropdownMenuItem(
                            text = { Text(if (right) t("向右分屏", "Split right") else t("向下分屏", "Split down")) },
                            leadingIcon = { Glyph(if (right) R.drawable.ic_columns_2 else R.drawable.ic_rows) },
                            onClick = {
                                anchor = null
                                controller.pane(w, "split", "kind" to session.kind, "axis" to axis)
                            },
                        )
                    }
                    HorizontalDivider(color = colors.line)
                    DropdownMenuItem(
                        text = { Text(t("关闭窗格", "Close pane"), color = colors.error) },
                        leadingIcon = { Glyph(R.drawable.ic_x, tint = colors.error) },
                        onClick = { anchor = null; closePane() },
                    )
                }
            }
        }
    }
}
