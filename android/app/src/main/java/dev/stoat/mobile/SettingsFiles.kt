package dev.stoat.mobile

import android.content.ClipData
import android.content.ClipboardManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.stoat.mobile.SettingsFileTransfer.Status

@Composable
internal fun SettingsFiles(
    w: Workspace,
    transfer: SettingsFileTransfer,
    act: (String, String) -> Unit,
) {
    val context = LocalContext.current
    val status by transfer.status.collectAsStateWithLifecycle()
    val busy = status == Status.Busy || w.cloud?.blocksFile == true || w.syncStatus == "selecting"
    var expanded by remember { mutableStateOf(false) }
    var pasted by remember { mutableStateOf("") }
    // Only the core's allowlisted export may survive picker recreation.
    var output by rememberSaveable { mutableStateOf("") }
    val open = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) act("cancel_selection", "")
        else transfer.read(uri) { act("cancel_selection", "") }
    }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(SettingsDocument.mime)) { uri ->
        val data = output
        output = ""
        if (uri != null) transfer.save(uri, data)
    }
    val preview = w.syncPreview
    fun close() {
        transfer.report()
        act("cancel_file", preview)
    }

    Column(Modifier.padding(Spacing.settingsInset), verticalArrangement = Arrangement.spacedBy(Spacing.controlGap)) {
        if (w.syncStatus == "export") {
            Text(SettingsDocument.name, fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
        } else if (preview.isNotEmpty()) {
            Text(t("确认要替换的本机偏好", "Review changes to this device"), fontWeight = FontWeight.SemiBold)
            Text(preview, fontSize = 14.sp, lineHeight = 23.sp)
        }
        Text(
            t("仅包含语言、外观、终端显示和默认视图。主机、草稿、快捷键和凭据保留在原设备。",
                "Includes language, appearance, terminal display and default view. Hosts, drafts, shortcuts and credentials stay on their devices."),
            fontSize = 14.sp, color = colors.muted,
        )
        when {
            w.syncStatus == "export" && preview.isNotEmpty() -> {
                Primary(t("保存文件", "Save file"), enabled = !busy && output.isEmpty()) {
                    transfer.report()
                    output = preview
                    try {
                        save.launch(SettingsDocument.name)
                    } catch (_: Exception) {
                        output = ""
                        transfer.report(Status.WriteError)
                    }
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    TextButton(enabled = !busy, onClick = { transfer.share(preview) }) { Text(t("分享", "Share")) }
                    TextButton(enabled = !busy, onClick = {
                        context.getSystemService(ClipboardManager::class.java)
                            ?.setPrimaryClip(ClipData.newPlainText("Stoat", preview))
                        transfer.report(Status.Copied)
                    }) { Text(t("复制 JSON", "Copy JSON")) }
                    TextButton(enabled = !busy, onClick = ::close) { Text(t("完成", "Done")) }
                }
            }
            preview.isNotEmpty() -> {
                if (w.syncStatus == "save_failed") {
                    Text(t("未能保存。原有偏好已保留。", "Couldn’t save. Your settings are unchanged."), color = colors.error)
                }
                Primary(t("应用设置", "Apply settings")) { act("apply_file", preview) }
                TextButton(onClick = ::close) { Text(t("取消", "Cancel")) }
            }
            else -> {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Spacing.controlGap)) {
                    OutlinedButton(enabled = !busy, onClick = {
                        transfer.report()
                        act("select_file", "")
                        try {
                            open.launch(arrayOf(SettingsDocument.mime, "text/plain", "application/octet-stream"))
                        } catch (_: Exception) {
                            act("cancel_selection", "")
                            transfer.report(Status.ReadError)
                        }
                    }, modifier = Modifier.weight(1f)) { Text(t("导入文件", "Import file")) }
                    OutlinedButton(enabled = !busy, onClick = {
                        transfer.report()
                        pasted = ""
                        expanded = false
                        act("export", "")
                    }, modifier = Modifier.weight(1f)) { Text(t("导出 JSON", "Export JSON")) }
                }
                TextButton(enabled = !busy, onClick = {
                    pasted = ""
                    expanded = !expanded
                    transfer.report()
                }) {
                    Text(t("粘贴 JSON", "Paste JSON"))
                    Spacer(Modifier.width(Spacing.detailGap))
                    Glyph(if (expanded) R.drawable.ic_chevron_up else R.drawable.ic_chevron_down, 16)
                }
                if (expanded) {
                    val oversized = pasted.toByteArray().size > SettingsDocument.limit
                    OutlinedTextField(
                        value = pasted,
                        onValueChange = { pasted = it },
                        label = { Text(t("粘贴设置 JSON", "Paste settings JSON")) },
                        modifier = Modifier.fillMaxWidth(),
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                        isError = oversized, minLines = 2, maxLines = 4,
                    )
                    if (oversized) Text(t("配置不能超过 16 KiB。", "Settings must be 16 KiB or smaller."), color = colors.error)
                    TextButton(enabled = !busy && pasted.isNotBlank() && !oversized, onClick = {
                        act("import", pasted)
                        pasted = ""
                        expanded = false
                    }) { Text(t("预览导入", "Review import")) }
                }
            }
        }
        when (status) {
            Status.Idle -> Unit
            Status.Busy -> LinearProgressIndicator(Modifier.fillMaxWidth())
            Status.Saved -> Text(t("文件已保存。", "File saved."), color = colors.positive)
            Status.Copied -> Text(t("已复制设置。", "Settings copied."), color = colors.positive)
            Status.ReadError -> Text(t("无法读取。请选择不超过 16 KiB 的 UTF-8 JSON 文件。",
                "Choose a readable UTF-8 JSON file up to 16 KiB."), color = colors.error)
            Status.WriteError -> Text(t("无法保存，请换一个位置。", "Couldn’t save. Choose another location."), color = colors.error)
            Status.ShareError -> Text(t("无法分享，请尝试保存到文件。", "Couldn’t share. Try saving the file."), color = colors.error)
        }
    }
}
