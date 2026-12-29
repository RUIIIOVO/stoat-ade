package dev.stoat.mobile

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Only the peer route decides the label, even if the home relay is ready. */
@Composable
internal fun Workspace.connectionLabel(): String {
    if (!connected) {
        return when (connection) {
            "pairing" -> t("正在配对", "Pairing")
            "connecting" -> if (relayUpdating) t("正在更新中继", "Updating relay") else t("正在连接", "Connecting")
            "relay_expired" -> t("中继令牌已过期", "Relay token expired")
            "unavailable" -> t("配对信息不可用", "Pairing unavailable")
            else -> if (retrying) t("等待重连", "Waiting to reconnect") else t("已断开", "Disconnected")
        }
    }
    val path = when (link.path) {
        "direct" -> t("直连", "Direct")
        "relay" -> when (link.node) {
            "us" -> t("美国中继", "US relay")
            "beijing" -> t("北京中继", "Beijing relay")
            "private" -> t("自定义中继", "Private relay")
            else -> t("中继连接", "Relayed")
        }
        "offline", "reconnecting" -> return t("正在重连", "Reconnecting")
        else -> return t("已连接", "Connected")
    }
    return path + (link.rttMs?.let { " · $it ms" } ?: "")
}

@Composable
internal fun Workspace.relayNotice(): String? {
    if (!connected) return null
    return when (link.relay) {
        "degraded" -> if (link.path == "direct")
            t("中继暂时不可用，当前直连可继续使用。", "The relay is unavailable. Your direct connection still works.")
            else t("中继暂时不可用，正在重试。", "Relay unavailable. Retrying.")
        "connecting" -> t("正在连接中继…", "Connecting to relay…")
        else -> null
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun RetryStatus(w: Workspace, retry: () -> Unit, stop: () -> Unit) {
    val until = w.retryAtMs ?: 0L
    // This countdown updates only the label. Rust schedules a single retry.
    fun seconds() = ((until - System.currentTimeMillis() + 999) / 1000).coerceIn(0, 32)
    var remaining by remember(until) { mutableLongStateOf(seconds()) }
    LaunchedEffect(until) {
        while (remaining > 0) {
            delay(1000)
            remaining = seconds()
        }
    }
    Column(
        Modifier.fillMaxWidth().background(colors.soft, RoundedCornerShape(12.dp)).padding(Spacing.itemGap),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            if (remaining > 0) t("${remaining} 秒后重试", "Retrying in ${remaining}s")
            else t("正在重连…", "Reconnecting…"),
            fontWeight = FontWeight.Medium,
            fontSize = 15.sp,
        )
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center) {
            TextButton(onClick = retry, enabled = !w.busy) { Text(t("立即重连", "Retry now")) }
            TextButton(onClick = stop) { Text(t("停止重试", "Stop retrying"), color = colors.muted) }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun Pairing(
    w: Workspace,
    controller: MobileController,
    settings: () -> Unit,
    scan: () -> Unit,
) {
    var enter by remember { mutableStateOf(false) }
    var advanced by rememberSaveable { mutableStateOf(w.relayUrl.isNotBlank()) }
    var denied by remember { mutableStateOf(false) }
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val pickImage =
        rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { image ->
            if (image != null)
                scope.launch { controller.pair(decodeImage(context, image).orEmpty()) }
        }
    val permission =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            denied = !granted
            if (granted) scan()
        }
    Row(
        Modifier.fillMaxWidth().height(Spacing.bar).padding(horizontal = Spacing.controlGap),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Spacer(Modifier.width(Spacing.itemGap))
        Image(painterResource(R.drawable.ic_stoat), null, Modifier.size(28.dp))
        Spacer(Modifier.width(Spacing.controlGap))
        Text("Stoat", Modifier.weight(1f), fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
        Tool(R.drawable.ic_settings, t("设置", "Settings"), onClick = settings)
    }
    Box(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()),
        contentAlignment = Alignment.TopCenter,
    ) {
        Column(
            Modifier.widthIn(max = 444.dp).fillMaxWidth().padding(horizontal = Spacing.sectionGap),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Spacer(Modifier.height(64.dp))
            Box(
                Modifier.size(88.dp).clip(RoundedCornerShape(24.dp)).background(colors.selected),
                contentAlignment = Alignment.Center,
            ) {
                Glyph(R.drawable.ic_monitor_smartphone, 44, colors.accent)
            }
            Spacer(Modifier.height(Spacing.sectionGap))
            val waiting = w.connection == "pairing" || w.verification.isNotBlank()
            val loading = w.connection == "loading" || w.connection == "connecting"
            Text(
                when {
                    waiting -> t("正在请求配对", "Pairing request")
                    w.retrying -> t("电脑暂时离线", "Computer offline")
                    w.relayUpdating -> t("正在验证新令牌", "Checking new token")
                    loading -> t("正在连接电脑", "Connecting to your computer")
                    w.connection == "relay_expired" || w.connection == "unavailable" -> w.connectionLabel()
                    w.connection == "offline" -> t("电脑已断开", "Computer disconnected")
                    w.connection == "revoked" -> t("授权已撤销", "Access revoked")
                    else -> t("连接电脑", "Connect to a computer")
                },
                fontWeight = FontWeight.SemiBold,
                fontSize = 24.sp,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(Spacing.itemGap))
            if (w.retrying || w.connection == "offline") {
                Text(
                    t("请确认电脑保持唤醒，Stoat 的「允许手机连接」已开启。",
                        "Keep your computer awake with Allow mobile access on in Stoat."),
                    color = colors.muted, textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(Spacing.sectionGap))
                if (w.retrying) {
                    RetryStatus(w, { controller.dispatch("reconnect") }, { controller.dispatch("disconnect") })
                } else {
                    Primary(t("重新连接", "Reconnect"), R.drawable.ic_link) { controller.dispatch("reconnect") }
                    if (w.canRenew) {
                        Spacer(Modifier.height(Spacing.itemGap))
                        RelayImport(w, controller)
                    }
                }
            } else if (w.connection == "relay_expired" || w.connection == "unavailable") {
                Text(
                    if (w.connection == "relay_expired")
                        t("草稿和待核对消息仍在本机。请用同一中继为手机签发的新令牌恢复连接。",
                            "Drafts and pending messages are still on this device. Use a new token for this phone on the same relay.")
                    else t("请核对电脑上的设备授权。原配对和草稿仍在本机。",
                            "Check device access on your computer. Your pairing and drafts are still on this device."),
                    color = colors.muted, textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(Spacing.sectionGap))
                if (w.canRenew) RelayImport(w, controller)
                TextButton(onClick = settings) { Text(t("打开设置", "Open settings")) }
            } else if (loading || waiting) {
                if (w.relayUpdating) {
                    Text(t("验证成功后才会替换原配置。", "Your existing profile stays in place until verified."), color = colors.muted)
                }
                if (w.verification.isNotBlank()) {
                    Text(t("手机配对核对码", "Phone pairing code"), fontSize = 13.sp, color = colors.muted)
                    Text(
                        w.verification,
                        Modifier.padding(vertical = Spacing.controlGap),
                        fontFamily = mono,
                        color = colors.accent,
                        fontSize = 30.sp,
                        letterSpacing = 3.sp,
                    )
                    Text(
                        t(
                            "电脑出现配对请求后，请核对两端的 8 位字符。仅在完全一致时授权。",
                            "When the request appears on your computer, approve only if all 8 characters match.",
                        ),
                        color = colors.muted,
                        textAlign = TextAlign.Center,
                        lineHeight = 22.sp,
                        fontSize = 15.sp,
                    )
                    Spacer(Modifier.height(Spacing.itemGap))
                    Text(
                        t("授权后，手机可操作电脑和已连接 SSH 主机上的所有 Stoat 终端。",
                            "This grants control of every Stoat terminal on this computer and its connected SSH hosts."),
                        color = colors.muted, fontSize = 13.sp, textAlign = TextAlign.Center,
                    )
                }
                Spacer(Modifier.height(Spacing.sectionGap))
                CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                if (w.connection != "loading") {
                    TextButton(
                        onClick = { controller.dispatch(if (waiting) "forget" else "disconnect") }
                    ) {
                        Text(t("取消", "Cancel"))
                    }
                }
            } else {
                Text(
                    t(
                        "无需登录。在电脑打开「设置 → 手机连接」，点击「开启并配对手机」。",
                        "No sign-in needed. On your computer, go to Settings → Mobile access and choose Enable and pair.",
                    ),
                    color = colors.muted,
                    lineHeight = 23.sp,
                    fontSize = 15.sp,
                    textAlign = TextAlign.Center,
                )
                Spacer(Modifier.height(36.dp))
                Primary(t("扫描配对码", "Scan pairing code"), R.drawable.ic_scan_qr, !w.busy) {
                    if (
                        context.checkSelfPermission(Manifest.permission.CAMERA) ==
                            PackageManager.PERMISSION_GRANTED
                    )
                        scan()
                    else permission.launch(Manifest.permission.CAMERA)
                }
                if (denied) {
                    Text(
                        t(
                            "没有相机权限。可直接粘贴配对码。",
                            "Camera access denied. Paste the pairing code instead.",
                        ),
                        Modifier.padding(top = Spacing.itemGap),
                        color = colors.muted,
                        fontSize = 13.sp,
                    )
                }
                FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                    TextButton(onClick = { pickImage.launch("image/*") }, enabled = !w.busy) {
                        Text(t("从图片识别", "Open QR image"))
                    }
                    TextButton(onClick = { enter = true }, enabled = !w.busy) {
                        Text(t("粘贴配对码", "Paste pairing code"))
                    }
                }
                TextButton(onClick = { advanced = !advanced }) {
                    Text(t("自定义中继", "Private relay"), color = colors.muted)
                    Spacer(Modifier.width(Spacing.detailGap))
                    Glyph(if (advanced) R.drawable.ic_chevron_up else R.drawable.ic_chevron_down, 16)
                }
                if (advanced) RelayImport(w, controller)
            }
            Spacer(Modifier.height(36.dp))
        }
    }
    if (enter) {
        var code by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { enter = false },
            title = { Text(t("输入配对码", "Enter pairing code"), fontSize = 18.sp) },
            text = {
                Column {
                    Text(
                        t("粘贴电脑显示的完整配对链接。", "Paste the full pairing link from your computer."),
                        color = colors.muted,
                        fontSize = 14.sp,
                    )
                    Spacer(Modifier.height(Spacing.itemGap))
                    OutlinedTextField(
                        value = code,
                        onValueChange = { code = it.take(8192) },
                        placeholder = { Text("stoat://pair/v1/…") },
                        singleLine = true,
                        shape = RoundedCornerShape(10.dp),
                        keyboardOptions =
                            KeyboardOptions(
                                keyboardType = KeyboardType.Password,
                                autoCorrectEnabled = false,
                            ),
                        visualTransformation = PasswordVisualTransformation(),
                    )
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        controller.pair(code)
                        code = ""
                        enter = false
                    },
                    enabled = code.isNotBlank(),
                ) {
                    Text(t("连接", "Connect"))
                }
            },
            dismissButton = { TextButton(onClick = { enter = false }) { Text(t("取消", "Cancel")) } },
        )
    }
}
