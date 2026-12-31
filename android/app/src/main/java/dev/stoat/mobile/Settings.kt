package dev.stoat.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
internal fun Settings(
    page: Page,
    w: Workspace,
    controller: MobileController,
    go: (Page) -> Unit,
    back: () -> Unit,
    forget: () -> Unit,
) {
    val general = t("通用", "General")
    val appearance = t("外观", "Appearance")
    val terminal = t("终端", "Terminal")
    val agents = t("智能体", "Agents")
    val connection = t("连接电脑", "Computer")
    val sync = t("账号与同步", "Account & sync")
    val prefs = w.prefs
    val auto = t("跟随系统", "System")
    val title =
        when (page) {
            Page.General -> general
            Page.Appearance -> appearance
            Page.Terminal -> terminal
            Page.Agents -> agents
            Page.Sync -> sync
            Page.Connection -> connection
            else -> t("设置", "Settings")
        }
    Row(
        Modifier.fillMaxWidth().heightIn(min = Spacing.settingsRow).padding(horizontal = Spacing.controlGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Tool(R.drawable.ic_chevron_left, t("返回", "Back"), onClick = back)
        Text(title, fontSize = 18.sp, fontWeight = FontWeight.SemiBold)
    }
    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(Spacing.blockGap),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(Modifier.widthIn(max = Spacing.settingsWidth).fillMaxWidth()) {
            when (page) {
                Page.Sync -> SyncSettings(w, controller)
                Page.Settings -> {
                    NavigationGroup(t("偏好设置", "Preferences")) {
                        Destination(general, R.drawable.ic_sliders) { go(Page.General) }
                        Destination(appearance, R.drawable.ic_palette) { go(Page.Appearance) }
                        Destination(agents, R.drawable.ic_command) { go(Page.Agents) }
                        Destination(terminal, R.drawable.ic_terminal) { go(Page.Terminal) }
                    }
                    NavigationGroup(t("连接", "Connection")) {
                        Destination(sync, R.drawable.ic_rotate_ccw) { go(Page.Sync) }
                        Destination(connection, R.drawable.ic_monitor_smartphone) {
                            go(Page.Connection)
                        }
                    }
                }
                Page.General -> {
                    Group(t("界面", "Interface")) {
                        Choice(
                            t("语言", "Language"),
                            prefs.language,
                            listOf("auto" to auto, "zh" to "简体中文", "en" to "English"),
                        ) {
                            controller.prefs(prefs.copy(language = it))
                        }
                        Rule()
                        Toggle(t("启动时恢复上次打开的会话", "Reopen the last session on launch"), prefs.restore) {
                            controller.prefs(prefs.copy(restore = it))
                        }
                    }
                    Group(t("对话", "Chat")) {
                        Choice(
                            t("回车键", "Enter key"),
                            if (prefs.sendOnEnter) "send" else "newline",
                            listOf("send" to t("发送", "Send"), "newline" to t("换行", "New line")),
                        ) {
                            controller.prefs(prefs.copy(sendOnEnter = it == "send"))
                        }
                        Rule()
                        Toggle(
                            t("关闭运行中的任务前确认", "Confirm before closing active tasks"),
                            prefs.confirm,
                        ) {
                            controller.prefs(prefs.copy(confirm = it))
                        }
                    }
                }
                Page.Appearance -> {
                    Text(
                        t("主题", "Theme"),
                        color = colors.muted,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium,
                    )
                    Spacer(Modifier.height(Spacing.controlGap))
                    ThemePreview(prefs.theme) { controller.prefs(prefs.copy(theme = it)) }
                    Spacer(Modifier.height(Spacing.settingsGap))
                    Group(t("文字", "Text")) {
                        Stepper(t("对话字号", "Chat size"), prefs.chatSize, Preferences.chatSizes) {
                            controller.prefs(prefs.copy(chatSize = it))
                        }
                    }
                }
                Page.Agents -> {
                    Group(t("新对话", "New chats")) {
                        Choice(
                            t("默认视图", "Default view"),
                            if (prefs.startTerminal) "terminal" else "chat",
                            listOf("chat" to t("图形对话", "Chat"), "terminal" to terminal),
                            wide = true,
                        ) {
                            controller.prefs(prefs.copy(startTerminal = it == "terminal"))
                        }
                    }
                    Group(t("各主机的默认智能体", "Default agent by host")) {
                        if (w.hosts.isEmpty()) {
                            Text(
                                t(
                                    "连接电脑后可选择各主机的默认智能体。",
                                    "Connect a computer to choose an agent for each host.",
                                ),
                                Modifier.padding(Spacing.itemGap),
                                color = colors.muted,
                                fontSize = 14.sp,
                            )
                        }
                        w.hosts.forEachIndexed { i, host ->
                            if (i > 0) Rule()
                            val default =
                                prefs.defaultAgents[host.name]
                                    ?.takeIf { it in host.agents }
                                    .orEmpty()
                            val inherited =
                                host.defaultAgent
                                    ?.let { program(it) }
                                    ?.let { t("电脑 · ", "Auto · ") + it } ?: t("跟随电脑", "Automatic")
                            val kinds =
                                listOf("" to inherited) +
                                    host.agents.distinct().map { it to program(it) }
                            Choice(
                                hostName(w, host.name),
                                default,
                                kinds,
                                w.defaultAgent(host.name),
                            ) { kind ->
                                val map =
                                    if (kind.isBlank()) prefs.defaultAgents - host.name
                                    else prefs.defaultAgents + (host.name to kind)
                                controller.prefs(prefs.copy(defaultAgents = map))
                            }
                        }
                    }
                }
                Page.Terminal -> {
                    Group(t("字体", "Font")) {
                        Setting(t("终端字体", "Terminal font")) {
                            Text("JetBrains Mono", fontSize = 14.sp, fontFamily = mono)
                        }
                        Rule()
                        Stepper(t("字号", "Size"), prefs.terminalSize, Preferences.terminalSizes) {
                            controller.prefs(prefs.copy(terminalSize = it))
                        }
                        Rule()
                        Choice(
                            t("行高", "Line height"),
                            prefs.lineHeight.toString(),
                            listOf("1.25" to "1.25", "1.5" to "1.5", "1.75" to "1.75"),
                        ) {
                            controller.prefs(prefs.copy(lineHeight = it.toFloat()))
                        }
                        Rule()
                        Toggle(t("连字", "Ligatures"), prefs.ligatures) {
                            controller.prefs(prefs.copy(ligatures = it))
                        }
                    }
                    Group(t("光标", "Cursor")) {
                        Choice(
                            t("形状", "Shape"),
                            prefs.cursor,
                            listOf(
                                "block" to t("方块", "Block"),
                                "bar" to t("竖线", "Bar"),
                                "underline" to t("下划线", "Underline"),
                            ),
                        ) {
                            controller.prefs(prefs.copy(cursor = it))
                        }
                        val cursor =
                            when (prefs.cursor) {
                                "bar" -> "▏"
                                "underline" -> "_"
                                else -> "█"
                            }
                        Text(
                            "❯ git status --short\n00  l1I  =>  !=  <= " + cursor,
                            Modifier.fillMaxWidth()
                                .padding(start = Spacing.itemGap, end = Spacing.itemGap, bottom = Spacing.itemGap)
                                .background(colors.surface, RoundedCornerShape(8.dp))
                                .border(1.dp, colors.line, RoundedCornerShape(8.dp))
                                .padding(Spacing.itemGap),
                            style =
                                androidx.compose.ui.text.TextStyle(
                                    fontFamily = mono,
                                    fontSize = prefs.terminalSize.sp,
                                    lineHeight = (prefs.terminalSize * prefs.lineHeight).sp,
                                    fontFeatureSettings =
                                        if (prefs.ligatures) "liga, calt" else "liga 0, calt 0",
                                ),
                        )
                    }
                }
                Page.Connection -> {
                    Group(t("我的电脑", "My computer")) {
                        Column(Modifier.padding(horizontal = Spacing.settingsInset, vertical = Spacing.blockGap)) {
                            Text(
                                if (w.paired) w.computer.ifBlank { "Stoat" } else t("还未配对", "Not paired"),
                                fontSize = 16.sp, fontWeight = FontWeight.Medium,
                            )
                            if (w.paired) {
                                Text(w.connectionLabel(), fontSize = 13.sp, color = colors.muted)
                                w.relayNotice()?.let { Text(it, fontSize = 13.sp, color = colors.muted) }
                            }
                        }
                        Rule()
                        if (w.paired) {
                            if (w.retrying) {
                                RetryStatus(w, { controller.dispatch("reconnect") }, { controller.dispatch("disconnect") })
                            } else if (w.connected || w.connection == "offline") {
                                ActionRow(
                                    if (w.connected) t("断开连接", "Disconnect") else t("重新连接", "Reconnect"),
                                    if (w.connected) R.drawable.ic_unplug else R.drawable.ic_rotate_ccw,
                                ) { controller.dispatch(if (w.connected) "disconnect" else "reconnect") }
                                Rule()
                            }
                            ActionRow(
                                t("解除配对", "Remove pairing"), R.drawable.ic_trash, destructive = true,
                                onClick = forget,
                            )
                        } else {
                            ActionRow(t("返回配对", "Go to pairing"), R.drawable.ic_scan_qr) { go(Page.Home) }
                        }
                    }
                    if (w.relayUrl.isNotBlank() && w.paired) {
                        Group(t("自定义中继", "Private relay")) {
                            if (w.connected) {
                                Text(t("断开连接后可更新中继令牌，原配对会保留。",
                                    "Disconnect to update a relay token without removing the pairing."),
                                    Modifier.padding(Spacing.itemGap), fontSize = 13.sp, color = colors.muted)
                            }
                            RelayImport(w, controller)
                        }
                    }
                }
                else -> Unit
            }
        }
    }
}

@Composable
private fun SyncSettings(w: Workspace, controller: MobileController) {
    fun act(action: String, value: String = "") =
        controller.dispatch("sync_settings", "action" to action, "value" to value)
    Group(t("Stoat 账号", "Stoat account")) {
        AccountCard(w) { act(it) }
    }
    Group(t("云同步", "Cloud sync")) {
        CloudSyncCard(w) { action, fields ->
            w.cloud?.let { controller.sync(it, action, fields) }
        }
    }
    Group(t("本地备份", "Local backup")) {
        if (w.syncStatus == "invalid") {
            Text(t("配置无效或版本不兼容。", "Invalid or incompatible settings."), Modifier.padding(Spacing.itemGap),
                fontSize = 14.sp, color = colors.error)
        } else if (w.syncStatus == "applied") {
            Text(t("本机设置已更新。", "Local settings updated."), Modifier.padding(Spacing.itemGap),
                fontSize = 14.sp, color = colors.positive)
        }
        SettingsFiles(w, controller.settingsFiles, ::act)
    }
}

@Composable
private fun NavigationGroup(title: String, content: @Composable ColumnScope.() -> Unit) {
    Text(
        title,
        Modifier.padding(start = Spacing.detailGap),
        fontSize = 12.sp,
        lineHeight = 18.sp,
        fontWeight = FontWeight.Medium,
        color = colors.muted,
    )
    Spacer(Modifier.height(Spacing.detailGap))
    Column(Modifier.fillMaxWidth(), content = content)
    Spacer(Modifier.height(Spacing.settingsGap))
}

@Composable
private fun Toggle(title: String, checked: Boolean, set: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth()
            .heightIn(min = Spacing.settingsRow)
            .toggleable(value = checked, role = Role.Switch, onValueChange = set)
            .padding(horizontal = Spacing.settingsInset),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, Modifier.weight(1f).padding(end = Spacing.controlGap), fontSize = 14.sp)
        Box(
            Modifier.size(40.dp, 24.dp)
                .background(if (checked) colors.primary else colors.subtle.copy(.45f), CircleShape)
                .padding(Spacing.detailGap),
            contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart,
        ) {
            Box(Modifier.size(16.dp).background(colors.onPrimary, CircleShape))
        }
    }
}

@Composable
private fun Group(title: String, content: @Composable ColumnScope.() -> Unit) {
    Text(title, color = colors.muted, fontSize = 13.sp, fontWeight = FontWeight.Medium)
    Spacer(Modifier.height(Spacing.controlGap))
    Column(
        Modifier.fillMaxWidth().background(colors.soft, RoundedCornerShape(12.dp)),
        content = content,
    )
    Spacer(Modifier.height(Spacing.settingsGap))
}

@Composable
private fun Rule() {
    HorizontalDivider(Modifier.padding(horizontal = Spacing.settingsInset), color = colors.line)
}

@Composable
private fun Destination(label: String, icon: Int, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onClick)
            .heightIn(min = 48.dp)
            .padding(horizontal = Spacing.detailGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Glyph(icon)
        Spacer(Modifier.width(Spacing.itemGap))
        Text(label, Modifier.weight(1f), fontSize = 14.sp)
        Glyph(R.drawable.ic_chevron_right, 16)
    }
}

@Composable
private fun Setting(title: String, trailing: @Composable () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = Spacing.settingsRow).padding(horizontal = Spacing.settingsInset),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            title,
            Modifier.weight(1f),
            fontSize = 14.sp,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
        Spacer(Modifier.width(Spacing.itemGap))
        trailing()
    }
}

@Composable
private fun Choice(
    title: String,
    value: String,
    options: List<Pair<String, String>>,
    agent: String? = null,
    wide: Boolean = false,
    set: (String) -> Unit,
) {
    val agents = agent != null || options.any { it.first in listOf("codex", "claude", "pi") }
    Setting(title) {
        ChoiceField(
            value, options,
            Modifier.width(if (agents || wide) Spacing.agentField else Spacing.settingsField),
            agents = agents,
            set = set,
        )
    }

}

@Composable
private fun Stepper(label: String, value: Int, range: IntRange, set: (Int) -> Unit) {
    Setting(label) {
        Row(
            Modifier.width(Spacing.settingsField)
                .height(Spacing.menuRow)
                .background(colors.surface, RoundedCornerShape(8.dp))
                .border(1.dp, colors.line, RoundedCornerShape(8.dp)),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Tool(R.drawable.ic_minus, t("减小", "Decrease"), value > range.first) { set(value - 1) }
            Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                Text(value.toString(), fontSize = 15.sp)
            }
            Tool(R.drawable.ic_plus, t("增大", "Increase"), value < range.last) { set(value + 1) }
        }
    }
}
