package dev.stoat.mobile

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.material3.OutlinedTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import org.json.JSONObject
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun RelayImport(w: Workspace, controller: MobileController) {
    var renew by rememberSaveable { mutableStateOf(false) }
    val picker =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null) controller.importRelay(uri, renew)
        }
    val choose = {
        renew = w.canRenew
        picker.launch(arrayOf("application/json", "text/plain", "application/octet-stream"))
    }
    var edit by remember { mutableStateOf(false) }
    if (edit) {
        RelayEditor(w, renew, onCancel = { edit = false }) { config ->
            controller.dispatch(if (renew) "renew_relay" else "import_relay", "config" to config)
            edit = false
        }
    }
    if (w.relayUrl.isEmpty()) {
        TextButton(onClick = { renew = false; edit = true }, enabled = !w.busy) {
            Glyph(R.drawable.ic_server, 18)
            Spacer(Modifier.width(Spacing.controlGap))
            Text(t("填写中继设置", "Set up relay"))
        }
        TextButton(onClick = choose, enabled = !w.busy) {
            Text(t("导入 JSON", "Import JSON"), color = colors.muted)
        }
    } else {
        Row(
            Modifier.fillMaxWidth()
                .background(colors.soft, RoundedCornerShape(12.dp))
                .padding(start = Spacing.itemGap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f).padding(vertical = Spacing.controlGap)) {
                Text(t("自定义中继", "Custom relay"), fontSize = 12.sp, color = colors.muted)
                Text(w.relayUrl, fontSize = 14.sp)
            }
            if (!w.paired) {
                Tool(R.drawable.ic_x, t("清除中继配置", "Clear relay settings"), !w.busy) {
                    controller.dispatch("clear_relay")
                }
            }
        }
        if (w.canRenew) {
            FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center) {
                TextButton(onClick = { renew = true; edit = true }) { Text(t("更新令牌", "Update token")) }
                TextButton(onClick = choose) { Text(t("导入 JSON", "Import JSON")) }
            }
        }
    }
}

@Composable
internal fun RelayConfirmation(w: Workspace, controller: MobileController) {
    val cancel = { controller.dispatch("disconnect") }
    val own = w.relayTarget.isNotEmpty()
    val matches = own && w.relayTarget == w.relayUrl
    AlertDialog(
        onDismissRequest = cancel,
        title = {
            Text(
                if (own) t("确认自定义中继", "Confirm private relay")
                else t("使用 Stoat 跨网连接？", "Use Stoat Connect?"),
                fontSize = 18.sp,
            )
        },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (own) {
                    Text(
                        t("配对码中的中继地址", "Relay in pairing code"),
                        fontSize = 13.sp,
                        color = colors.muted,
                    )
                    Text(w.relayTarget, fontSize = 15.sp)
                    Text(t("自定义中继不会回退到其他节点。", "Private relays do not fall back to other nodes."),
                        fontSize = 13.sp, color = colors.muted)
                    Spacer(Modifier.height(Spacing.itemGap))
                    Text(
                        when {
                            matches ->
                                t(
                                    "请核对地址，与电脑上一致后继续。",
                                    "Check that the address matches your computer before continuing.",
                                )
                            w.relayUrl.isBlank() ->
                                t(
                                    "核对地址后，请填写这台手机的访问令牌。",
                                    "Verify the address and enter the token for this phone.",
                                )
                            else ->
                                t(
                                    "地址不一致。请清除当前设置，重新填写。",
                                    "The addresses differ. Clear the current settings and enter the correct address.",
                                )
                        }
                    )
                    Spacer(Modifier.height(Spacing.itemGap))
                    RelayImport(w, controller)
                } else {
                    Text(
                        t(
                            (if (w.officialRelay) "优先直连，必要时通过美国节点中转。" else "优先直连，必要时通过此版本配置的节点中转。") +
                                "数据已端到端加密。中继可见设备公开标识、IP 地址和流量大小。",
                            (if (w.officialRelay) "Direct when possible, otherwise via the US relay. " else "Direct when possible, otherwise via the configured relay. ") +
                                "Traffic is end-to-end encrypted. Relays see public device IDs, IP addresses and traffic volume.",
                        )
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = { controller.dispatch("confirm_relay") },
                enabled = !own || matches,
            ) {
                Text(t("继续", "Continue"))
            }
        },
        dismissButton = { TextButton(onClick = cancel) { Text(t("取消", "Cancel")) } },
    )
}

@Composable
private fun RelayEditor(w: Workspace, updating: Boolean, onCancel: () -> Unit, onApply: (String) -> Unit) {
    var url by remember { mutableStateOf(w.relayTarget.ifEmpty { w.relayUrl }) }
    var token by remember { mutableStateOf("") }
    var ca by remember { mutableStateOf("") }
    var expiry by remember { mutableStateOf("") }
    var advanced by remember { mutableStateOf(false) }
    val seconds = expiry.toLongOrNull()
    val validExpiry = expiry.isEmpty() || (seconds != null && seconds > 0)
    AlertDialog(
        onDismissRequest = onCancel,
        title = { Text(t("自定义中继", "Custom relay")) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Spacing.controlGap)) {
                OutlinedTextField(
                    value = url,
                    readOnly = updating,
                    onValueChange = { url = it.take(320) },
                    label = { Text(t("中继地址", "Relay URL")) },
                    placeholder = { Text("https://relay.example.com") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    singleLine = true,
                )
                OutlinedTextField(
                    value = token,
                    onValueChange = { token = it },
                    label = { Text(t("访问令牌", "Access token")) },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false),
                    visualTransformation = PasswordVisualTransformation(),
                    singleLine = true,
                )
                TextButton(onClick = { advanced = !advanced }) { Text(t("高级选项", "Advanced")) }
                if (advanced) {
                    OutlinedTextField(
                        value = ca,
                        onValueChange = { ca = it },
                        label = { Text(t("CA 证书（Base64 DER）", "CA certificate (Base64 DER)")) },
                        singleLine = true,
                    )
                    OutlinedTextField(
                        value = expiry,
                        onValueChange = { expiry = it },
                        label = { Text(t("到期时间（Unix 秒）", "Expiry (Unix seconds)")) },
                        isError = !validExpiry,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        singleLine = true,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = !w.busy && url.isNotBlank() && token.isNotBlank() && validExpiry,
                onClick = {
                    val profile = JSONObject().put("url", url.trim()).put("token", token.trim())
                    if (ca.isNotBlank()) profile.put("ca_der", ca.trim())
                    if (seconds != null) profile.put("expires_at", seconds)
                    token = ""
                    onApply(profile.toString())
                }
            ) { Text(if (updating) t("更新并连接", "Update and connect") else t("应用", "Apply")) }
        },
        dismissButton = { TextButton(onClick = onCancel) { Text(t("取消", "Cancel")) } },
    )
}
