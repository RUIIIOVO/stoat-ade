package dev.stoat.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.DateFormat
import java.util.Date
import java.util.Locale

internal typealias CloudAction = (String, Map<String, Any>) -> Unit

@Composable
private fun syncDate(timestamp: Long): String {
    val locale = if (chinese) Locale.SIMPLIFIED_CHINESE else Locale.US
    return remember(locale, timestamp) {
        DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, locale)
            .format(Date(timestamp * 1000L))
    }
}

@Composable
private fun problem(status: String): String? = when (status) {
    "offline" -> t("连接失败，请检查网络。", "Check your network and try again.")
    "limited" -> t("请求过于频繁，请稍后重试。", "Too many requests. Try again later.")
    "invalid" -> t("配置格式不兼容，请先更新应用。", "These settings require a different app version.")
    "expired" -> t("登录已过期，请重新登录。", "Sign in again to continue.")
    "apply_failed" -> t("未能保存设置，请检查可用空间。", "Couldn’t save settings. Check available storage.")
    "recheck", "outdated" -> t("版本已变化，请重新核对。", "The version changed. Check again.")
    else -> null
}

@Composable
internal fun CloudSyncCard(w: Workspace, send: CloudAction) {
    val cloud = w.cloud
    if (cloud == null) {
        Text(
            t("登录后可同步语言、外观、终端显示和默认视图。",
                "Sign in to sync language, appearance, terminal display and default view."),
            Modifier.padding(Spacing.settingsInset), color = colors.muted, fontSize = 14.sp,
        )
        return
    }
    val file = w.syncPreview.isNotEmpty() || w.syncStatus == "selecting"
    val ready = !file && !cloud.blocksFile && !w.account.busy
    val problem = problem(cloud.status)
    val synced = !file && cloud.status == "synced" && !cloud.pendingLocal
    val status = when {
        problem != null -> problem
        file -> t("正在查看本地文件，同步已暂停。", "Sync paused during file review.")
        cloud.status == "checking" -> t("正在比较设置…", "Comparing settings…")
        cloud.status == "uploading" -> t("正在保存…", "Saving changes…")
        cloud.status == "review" -> t("有更改待确认", "Review pending changes")
        synced -> t("已同步", "Up to date")
        cloud.pendingLocal -> t("本机有待同步的更改", "Local changes pending")
        else -> t("尚未同步", "Not synced yet")
    }
    Column(Modifier.fillMaxWidth().padding(Spacing.settingsInset), verticalArrangement = Arrangement.spacedBy(Spacing.controlGap)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = Spacing.menuRow).semantics(mergeDescendants = true) {},
            horizontalArrangement = Arrangement.spacedBy(Spacing.controlGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            when {
                cloud.busy -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                problem != null -> Glyph(R.drawable.ic_circle_alert, 20, colors.error)
                synced -> Glyph(R.drawable.ic_circle_check, 20, colors.positive)
                else -> Glyph(R.drawable.ic_clock, 20)
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Spacing.detailGap)) {
                Text(status, fontWeight = FontWeight.SemiBold, fontSize = 15.sp,
                    color = if (problem == null) colors.ink else colors.error)
                val last = if (cloud.syncedAt > 0L) {
                    t("上次同步 ", "Last sync ") + syncDate(cloud.syncedAt) + " · v" + cloud.revision
                } else t("首次同步前会核对差异。", "Review differences before the first sync.")
                Text(last, fontSize = 12.sp, lineHeight = 16.sp, color = colors.muted)
            }
        }
        Primary(if (problem == null) t("立即同步", "Sync now") else t("重试同步", "Retry sync"), enabled = ready) {
            send("sync", emptyMap())
        }
        Row(
            Modifier.fillMaxWidth().heightIn(min = Spacing.menuRow).toggleable(
                value = cloud.automatic, enabled = ready, role = Role.Switch,
                onValueChange = { send("automatic", mapOf("enabled" to it)) },
            ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(t("自动同步", "Automatic sync"), Modifier.weight(1f), fontSize = 14.sp)
            Switch(checked = cloud.automatic, enabled = ready, onCheckedChange = null)
        }
        Text(
            t("仅在前台同步。快捷键留在原设备，冲突时由你选择。",
                "Runs only in the foreground. Desktop shortcuts stay unchanged. You resolve conflicts."),
            color = colors.muted, fontSize = 13.sp, lineHeight = 19.sp,
        )
        HorizontalDivider(color = colors.line)
        Row(
            Modifier.fillMaxWidth().heightIn(min = Spacing.menuRow)
                .clickable(enabled = ready, role = Role.Button) { send("history", emptyMap()) },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Spacing.controlGap),
        ) {
            Glyph(R.drawable.ic_history, 18)
            Text(t("历史版本", "Version history"), Modifier.weight(1f), fontSize = 14.sp)
            Glyph(R.drawable.ic_chevron_right, 16)
        }
    }
    if (cloud.review != null || cloud.history != null) {
        SyncSheet(cloud, send)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SyncSheet(cloud: SyncState, send: CloudAction) {
    val history = cloud.history
    val review = cloud.review
    val changing = history?.status == "updating"
    val updating by rememberUpdatedState(changing)
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true,
        confirmValueChange = { it != SheetValue.Hidden || !updating })
    fun close() {
        if (review != null) send("cancel", mapOf("id" to review.id))
        else if (!changing) send("close_history", emptyMap())
    }
    ModalBottomSheet(
        onDismissRequest = ::close, sheetState = sheet,
        containerColor = colors.surface, contentColor = colors.ink,
    ) {
        Column(
            Modifier.fillMaxWidth().navigationBarsPadding().imePadding()
                .padding(horizontal = Spacing.blockGap),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(if (review == null) t("历史版本", "Version history") else t("核对设置", "Review settings"),
                    Modifier.weight(1f), fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
                TextButton(onClick = ::close, enabled = !changing) {
                    Text(if (review == null) t("关闭", "Close") else t("取消", "Cancel"))
                }
            }
            HorizontalDivider(color = colors.line)
            Column(
                Modifier.fillMaxWidth().weight(1f, fill = false).verticalScroll(rememberScrollState())
                    .padding(vertical = Spacing.blockGap),
                verticalArrangement = Arrangement.spacedBy(Spacing.blockGap),
            ) {
                if (review != null) ReviewContent(review, send)
                else if (history != null) HistoryContent(history, send)
            }
            if (review != null) {
                HorizontalDivider(color = colors.line)
                Spacer(Modifier.height(Spacing.itemGap))
                Primary(
                    if (review.reason == "restore") t("恢复为新版本", "Restore as new version") else t("确认同步", "Confirm sync"),
                    enabled = review.canConfirm,
                ) { send("confirm", mapOf("id" to review.id)) }
                Spacer(Modifier.height(Spacing.itemGap))
            }
        }
    }
}

@Composable
private fun ReviewContent(review: SyncReview, send: CloudAction) {
    val other = if (review.historyRevision == null) t("云端", "Cloud") else t("历史", "Saved")
    val upload = review.reason == "first_upload"
    val note = when (review.reason) {
        "first_upload" -> t("云端还没有设置。确认后将上传以下偏好。", "No cloud copy yet. Confirm to upload these settings.")
        "restore" -> t("选择要从历史版本恢复的值。确认后会写入新版本，保留当前历史。",
            "Choose saved values to restore. Confirmation creates a new version.")
        "changed" -> t("设置刚刚发生变化，请重新核对。", "Settings just changed. Review again.")
        "conflict" -> t("同一项设置在两端都有更改。请选择要保留的值。", "Some settings changed on both devices. Choose which values to keep.")
        else -> t("选择每项偏好要保留的值。确认后将同时更新本机和云端。",
            "Choose values to keep. Confirmation updates this device and the cloud.")
    }
    Text(note, fontSize = 14.sp, color = colors.muted)
    if (review.historyRevision != null) {
        Text(t("历史版本 ", "Saved version ") + "v" + review.historyRevision + "  ·  " +
            t("当前云端 ", "Cloud ") + "v" + review.revision, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
    }
    if (!upload && review.changes.isNotEmpty()) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Spacing.controlGap)) {
            OutlinedButton(
                onClick = { send("choose", mapOf("id" to review.id, "side" to "local")) },
                modifier = Modifier.weight(1f), contentPadding = PaddingValues(Spacing.controlGap),
            ) { Text(t("全选本机", "Use all local")) }
            OutlinedButton(
                onClick = { send("choose", mapOf("id" to review.id, "side" to "cloud")) },
                modifier = Modifier.weight(1f), contentPadding = PaddingValues(Spacing.controlGap),
            ) { Text(if (review.historyRevision == null) t("全选云端", "Use all cloud") else t("全选历史", "Use all saved")) }
        }
    }
    for (item in review.changes) {
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Spacing.controlGap)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(item.title, Modifier.weight(1f), fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
                if (item.conflict) Text(t("冲突", "Conflict"), color = colors.error, fontSize = 13.sp)
                if (upload) Text(item.local, fontSize = 14.sp)
            }
            if (!upload) {
                Row(Modifier.fillMaxWidth().selectableGroup(), horizontalArrangement = Arrangement.spacedBy(Spacing.controlGap)) {
                    for (local in listOf(true, false)) {
                        val side = if (local) "local" else "cloud"
                        val chosen = item.choice == side
                        val shape = RoundedCornerShape(10.dp)
                        Column(
                            Modifier.weight(1f).clip(shape)
                                .background(if (chosen) colors.selected else colors.soft)
                                .border(1.dp, if (chosen) colors.accent else colors.line, shape)
                                .selectable(selected = chosen, role = Role.RadioButton) {
                                    send("choose", mapOf("id" to review.id, "field" to item.field, "side" to side))
                                }
                                .padding(Spacing.itemGap),
                            verticalArrangement = Arrangement.spacedBy(Spacing.detailGap),
                        ) {
                            Row(Modifier.fillMaxWidth().heightIn(min = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                                Text(if (local) t("本机", "Local") else other, Modifier.weight(1f),
                                    fontSize = 12.sp, lineHeight = 16.sp, color = colors.muted)
                                if (chosen) Glyph(R.drawable.ic_check, 16, colors.accent)
                            }
                            Text(if (local) item.local else item.cloud, fontSize = 15.sp, fontWeight = FontWeight.Medium)
                        }
                    }
                }
            }
        }
    }
    if (review.historyRevision != null) {
        HorizontalDivider(color = colors.line)
        Text(t("云端将更改", "Cloud changes"), fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
        if (review.cloudChanges.isEmpty()) {
            Text(t("内容相同，仍会保存为新版本。", "Values match. A new version will still be saved."),
                color = colors.muted, fontSize = 14.sp)
        }
        for (change in review.cloudChanges) {
            Text(change.title + "    " + change.local + " → " + change.cloud, fontSize = 14.sp)
        }
    }
}

@Composable
private fun HistoryContent(history: SyncHistory, send: CloudAction) {
    var erase by remember(history.id) { mutableStateOf(false) }
    when (history.status) {
        "ready" -> {
            Text(
                t("开启后，美国节点只保存后续被替换的加密偏好，最多 20 个历史版本，每个最长保留 30 天。",
                    "When enabled, the US server retains up to 20 encrypted copies of replaced settings for up to 30 days. Only future changes are archived."),
                color = colors.muted, fontSize = 14.sp,
            )
            if (!history.enabled) {
                Button(onClick = { send("enable_history", mapOf("id" to history.id)) }) {
                    Text(t("开启历史版本", "Enable history"))
                }
            } else {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(t("已开启", "Enabled"), Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                    TextButton(onClick = { erase = true }) { Text(t("关闭并清除…", "Disable and erase…"), color = colors.error) }
                }
                if (erase) {
                    AlertDialog(
                        onDismissRequest = { erase = false },
                        title = { Text(t("关闭并清除历史版本？", "Disable and erase history?")) },
                        text = { Text(t("所有历史版本将永久删除，当前云端和本机设置不变。",
                            "All past versions will be erased permanently. Your current cloud and local settings won’t change.")) },
                        confirmButton = {
                            TextButton(onClick = {
                                erase = false
                                send("erase_history", mapOf("id" to history.id))
                            }) { Text(t("确认清除", "Erase history"), color = colors.error) }
                        },
                        dismissButton = { TextButton(onClick = { erase = false }) { Text(t("取消", "Cancel")) } },
                    )
                }
            }
            HorizontalDivider(color = colors.line)
            if (history.currentRevision > 0) {
                Text(t("当前云端 ", "Current cloud copy ") + "v" + history.currentRevision, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
            }
            if (history.enabled && history.versions.isEmpty()) {
                Text(t("还没有历史版本。下次更新时会保留旧版。", "No history yet. The next update will archive the previous version."),
                    color = colors.muted, fontSize = 14.sp)
            }
            for (version in history.versions) {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = Spacing.settingsRow)
                        .clickable(role = Role.Button) {
                            send("preview", mapOf("id" to history.id, "revision" to version.revision))
                        },
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Spacing.detailGap)) {
                        Text("v" + version.revision + "  ·  " + syncDate(version.archivedAt), fontSize = 15.sp, fontWeight = FontWeight.Medium)
                        Text(t("到期 ", "Expires ") + syncDate(version.expiresAt), fontSize = 12.sp, lineHeight = 16.sp, color = colors.muted)
                    }
                    Glyph(R.drawable.ic_chevron_right, 16)
                }
            }
        }
        "failed" -> {
            Text(problem(history.error) ?: t("加载失败", "Could not load history."), color = colors.error)
            TextButton(onClick = { send("history", emptyMap()) }) { Text(t("重试", "Retry")) }
        }
        else -> {
            Row(Modifier.fillMaxWidth().heightIn(min = 120.dp), horizontalArrangement = Arrangement.spacedBy(Spacing.itemGap),
                verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                Text(t("正在读取历史版本…", "Loading history…"))
            }
        }
    }
}
