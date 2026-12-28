package dev.stoat.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.text.DateFormat
import java.util.Date
import java.util.Locale

private val loginURL = Regex("https://api[.]stoatade[.]com/login[?]request=[a-f0-9]{64}")

internal fun validSignInURL(value: String) = loginURL.matches(value)

@Composable
internal fun AccountCard(w: Workspace, act: (String) -> Unit) {
    val info = w.account
    val browser = LocalUriHandler.current
    var openRequested by remember { mutableStateOf(false) }
    var failed by remember(w.syncLogin) { mutableStateOf(false) }
    var remove by remember(info.status) { mutableStateOf(false) }
    fun signIn() {
        failed = !validSignInURL(w.syncLogin) || runCatching { browser.openUri(w.syncLogin) }.isFailure
    }

    // Rotation or returning to settings must not launch a second browser.
    LaunchedEffect(w.syncLogin) {
        if (openRequested && w.syncLogin.isNotEmpty()) {
            openRequested = false
            signIn()
        }
    }

    Column(
        Modifier.fillMaxWidth().padding(Spacing.settingsInset),
        verticalArrangement = Arrangement.spacedBy(Spacing.controlGap),
    ) {
        if (w.syncSignedIn) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Glyph(R.drawable.ic_shield_check, 20, colors.positive)
                Spacer(Modifier.width(Spacing.controlGap))
                Text(info.emailHint, fontWeight = FontWeight.SemiBold, fontSize = 16.sp)
            }
            val methods = info.providers.map { if (it == "google") "Google" else "GitHub" } +
                if (info.emailEnabled) listOf(t("邮箱验证码", "Email code")) else emptyList()
            if (methods.isNotEmpty()) {
                Text(t("登录方式  ", "Sign-in methods  ") + methods.joinToString(" · "), fontSize = 14.sp)
            }
            val dateLocale = if (chinese) Locale.SIMPLIFIED_CHINESE else Locale.US
            val expiry = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, dateLocale)
                .format(Date(info.expiresAt * 1000))
            Text(t("登录有效期至  ", "Signed in until  ") + expiry, color = colors.muted, fontSize = 13.sp)
        }
        if (info.message.isNotEmpty()) {
            Text(info.message, color = if (info.canRetry) colors.error else colors.muted, fontSize = 14.sp)
        }
        if (w.syncSignedIn && info.linkProvider.isNotEmpty()) {
            val name = if (info.linkProvider == "github") "GitHub" else "Google"
            var linkFailed by remember(info.linkCode) { mutableStateOf(false) }
            Text(t("绑定 ", "Link ") + name, fontWeight = FontWeight.SemiBold)
            if (info.linkCode.isNotEmpty()) {
                Text(info.linkCode, fontWeight = FontWeight.SemiBold, fontFamily = mono, fontSize = 21.sp)
                Button(onClick = {
                    linkFailed = runCatching { browser.openUri("https://api.stoatade.com/link") }.isFailure
                }) { Text(t("打开绑定页", "Open link page")) }
                if (linkFailed) {
                    Text(t("无法打开浏览器，请重试。", "Could not open the browser. Retry."), color = colors.error)
                }
            }
            if (info.status != "link_cancelling") {
                TextButton(onClick = { act("cancel_link") }) { Text(t("取消绑定", "Cancel linking")) }
            }
        } else if (w.syncSignedIn && !info.busy && info.linkable.isNotEmpty()) {
            Text(t("可绑定不同邮箱的登录方式。原邮箱和云端设置保持不变。",
                "You can link a different email. Your original email and settings stay unchanged."),
                color = colors.muted, fontSize = 13.sp)
            Row(horizontalArrangement = Arrangement.spacedBy(Spacing.controlGap)) {
                if ("google" in info.linkable) {
                    TextButton(onClick = { act("link_google") }) { Text(t("绑定 Google", "Link Google")) }
                }
                if ("github" in info.linkable) {
                    TextButton(onClick = { act("link_github") }) { Text(t("绑定 GitHub", "Link GitHub")) }
                }
            }
        }
        if (w.syncLogin.isNotEmpty()) {
            Text(w.syncCheck, fontWeight = FontWeight.SemiBold, fontFamily = mono, fontSize = 22.sp)
            if (failed) Text(t("无法打开浏览器，请重试。", "Could not open the browser. Retry."), color = colors.error)
            Row {
                TextButton(onClick = { signIn() }) { Text(t("打开登录页", "Open sign-in")) }
                // If the grant arrives while this tap is queued, revoke it too.
                TextButton(onClick = { act("logout") }) { Text(t("取消登录", "Cancel sign-in")) }
            }
        } else if (info.canLogin && w.syncPreview.isEmpty()) {
            Primary(t("登录或注册", "Sign in or register"), R.drawable.ic_external_link) {
                openRequested = true
                act("login")
            }
        }
        if (info.canRetry || info.canLogout || info.status == "damaged") {
            Row {
                if (info.canRetry) {
                    TextButton(onClick = { act("retry_account") }) { Text(t("重试", "Retry")) }
                } else if (w.syncSignedIn && !info.busy) {
                    TextButton(onClick = { act("refresh") }) { Text(t("刷新账号", "Refresh account")) }
                }
                if (info.canLogout) {
                    TextButton(onClick = { act("logout") }) { Text(t("退出登录", "Sign out"), color = colors.error) }
                }
                if (info.status == "damaged" || info.status == "locked") {
                    TextButton(onClick = { remove = true }) { Text(t("移除本机记录", "Remove local sign-in"), color = colors.error) }
                }
            }
        }
    }

    if (remove) {
        AlertDialog(
            onDismissRequest = { remove = false },
            title = { Text(t("移除本机登录记录？", "Remove the local sign-in?")) },
            text = { Text(t("无法读取凭据，服务器上的登录可能继续有效。移除后需要重新登录，不影响手机配对。",
                "The credential could not be read. Its server session may remain active. You’ll need to sign in again. Pairing is unchanged.")) },
            confirmButton = {
                TextButton(onClick = { remove = false; act("remove_account") }) { Text(t("移除", "Remove"), color = colors.error) }
            },
            dismissButton = { TextButton(onClick = { remove = false }) { Text(t("取消", "Cancel")) } },
        )
    }
}
