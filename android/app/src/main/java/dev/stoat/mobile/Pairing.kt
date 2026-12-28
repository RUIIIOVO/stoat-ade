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
import kotlinx.coroutines.launch

@Composable
internal fun Pairing(
    w: Workspace,
    controller: MobileController,
    settings: () -> Unit,
    scan: () -> Unit,
) {
    var enter by remember { mutableStateOf(false) }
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
                    waiting -> t("在电脑上确认", "Confirm on your computer")
                    loading -> t("正在连接", "Connecting")
                    w.connection == "revoked" -> t("授权已撤销", "Access revoked")
                    else -> t("连接电脑", "Connect to a computer")
                },
                fontWeight = FontWeight.SemiBold,
                fontSize = 24.sp,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(Spacing.itemGap))
            if (loading || waiting) {
                if (w.verification.isNotBlank()) {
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
                            "确认两端核对码一致，再在电脑上允许连接。",
                            "Check that both codes match before allowing this phone on the computer.",
                        ),
                        color = colors.muted,
                        textAlign = TextAlign.Center,
                        lineHeight = 22.sp,
                        fontSize = 15.sp,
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
                        "在电脑上打开 Stoat 的「设置 → 手机连接」，允许手机连接后扫描配对码。",
                        "On your computer, open Stoat Settings → Mobile access. Turn on mobile access and scan the pairing code here.",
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
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                    TextButton(onClick = { pickImage.launch("image/*") }, enabled = !w.busy) {
                        Text(t("从图片识别", "Open QR image"))
                    }
                    TextButton(onClick = { enter = true }, enabled = !w.busy) {
                        Text(t("输入配对码", "Enter code"))
                    }
                }
                Spacer(Modifier.height(Spacing.groupGap))
                RelayImport(w, controller)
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
