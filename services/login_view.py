"""Login HTML. Only pass display fields here, never app secrets or OAuth responses."""
from html import escape
from pathlib import Path

TEMPLATE = Path(__file__).with_name("login.html").read_text(encoding="utf-8")
PROVIDERS = {"google": "Google", "github": "GitHub"}


def language(header):
    """Match supported browser languages by preference, then header order."""
    options = []
    for item in header.split(","):
        tag, _, params = item.strip().lower().partition(";")
        lang = tag.split("-")[0].strip()
        if lang not in {"zh", "en"}:
            continue
        try:
            weight = float(params.strip().removeprefix("q=")) if params else 1
        except ValueError:
            continue
        if 0 < weight <= 1:
            options.append((weight, lang))
    return max(options, key=lambda choice: choice[0], default=(0, "zh"))[1]


def form(csrf, route, label, fields="", style="primary"):
    return f'''<form method="post" action="/{route}">
        <input type="hidden" name="csrf" value="{escape(csrf)}">{fields}
        <button type="submit" class="{style}">{escape(label)}</button></form>'''


def address_line(caption, email):
    return f'<p>{escape(caption)}<bdi class="address">{escape(email)}</bdi></p>'


class View:
    def __init__(self, header):
        self.lang = language(header)

    def t(self, zh, en):
        return zh if self.lang == "zh" else en

    def render(self, title, body, status=""):
        icon = ""
        if status:
            path = "m8 12 3 3 5-6" if status == "success" else "M12 7v5m0 4v.1"
            icon = f'''<svg class="result {status}" width="44" height="44" viewBox="0 0 24 24"
                       aria-hidden="true" focusable="false">
                <circle cx="12" cy="12" r="12" fill="currentColor" opacity=".12"/>
                <path d="{path}" stroke="currentColor" stroke-width="1.6" fill="none"
                      stroke-linecap="round" stroke-linejoin="round"/></svg>'''
        scope = self.t("登录不会授予终端访问权限。", "Sign-in grants no terminal access.")
        page_title = title if "Stoat" in title else f"{title} · Stoat"
        return (TEMPLATE.replace("{{lang}}", self.t("zh-CN", "en"))
                .replace("{{page_title}}", escape(page_title))
                .replace("{{title}}", escape(title)).replace("{{scope}}", scope)
                .replace("{{status}}", icon).replace("{{body}}", body).encode())

    def email_form(self, csrf):
        label = self.t("邮箱地址", "Email address")
        fields = f'''<label for="email">{label}</label>
            <input id="email" type="email" name="email" autocomplete="email" maxlength="254"
                   placeholder="you@example.com" autocapitalize="none" spellcheck="false" required>'''
        return form(csrf, "email", self.t("发送验证码", "Send code"), fields)

    def choose(self, csrf, enabled):
        methods = [form(csrf, key, self.t(f"使用 {name} 继续", f"Continue with {name}"), style="provider")
                   for key, name in PROVIDERS.items() if key in enabled]
        body = ""
        if methods:
            body = '<div class="providers">' + "".join(methods) + '</div>'
        if "email" in enabled:
            if methods:
                body += f'<div class="or">{self.t("或", "or")}</div>'
            body += self.email_form(csrf)
        if not body:
            return self.error("unavailable")
        intro = self.t("同步偏好和快捷键。首次登录时自动创建账号。",
                       "Sync preferences and shortcuts. Your first sign-in creates an account.")
        if "google" in enabled:
            intro += self.t("Google 登录处于测试阶段。", " Google sign-in is in testing.")
        return self.render(self.t("登录 Stoat", "Sign in to Stoat"), f"<p>{intro}</p>" + body)

    def address(self, csrf, provider):
        name = PROVIDERS[provider]
        intro = self.t(f"{name} 未提供可用邮箱。请填写要与 {name} 绑定的邮箱，我们会发送验证码。",
                       f"{name} didn’t share a usable address. Enter the email you want to link and we’ll send a code.")
        return self.render(self.t("验证联系邮箱", "Verify your email"),
                           f"<p>{intro}</p>" + self.email_form(csrf))

    def verify_address(self, csrf, provider, email):
        name = PROVIDERS[provider]
        caption = self.t(f"请先验证邮箱，再确认是否绑定 {name}。",
                         f"Verify your email first. You can review the link to {name} before confirming.")
        return self.render(self.t("验证邮箱", "Verify your email"), address_line(caption, email)
                           + form(csrf, "email", self.t("发送验证码", "Send code")))

    def otp(self, csrf, email, status=""):
        title = self.t("查看邮箱", "Check your email")
        body = address_line(self.t("我们已将验证码发送至", "We sent a code to"), email)
        if status == "expired":
            message = self.t("验证码已失效，请重新发送。", "This code expired. Request a new one.")
            body += f'<p class="feedback" role="alert">{message}</p>'
        else:
            hint = self.t("验证码在 5 分钟内有效。", "The code expires in 5 minutes.")
            invalid = status == "incorrect"
            if invalid:
                hint = self.t("验证码不正确，请重新输入。", "That code didn’t match. Try again.")
            elif status == "limited":
                hint = self.t("暂时无法重发。请使用上次收到的验证码。", "Use the last code we sent. You can’t resend yet.")
            alert = 'role="alert"' if status else ""
            label = self.t("6 位验证码", "6-digit code")
            fields = f'''<label for="code">{label}</label>
                <input id="code" name="code" type="text" inputmode="numeric" pattern="[0-9]{{6}}"
                       minlength="6" maxlength="6" autocomplete="one-time-code" spellcheck="false"
                       aria-invalid="{str(invalid).lower()}" aria-describedby="feedback" required>
                <p class="feedback" id="feedback" {alert}>{hint}</p>'''
            body += form(csrf, "verify", self.t("验证邮箱", "Verify email"), fields)
        body += form(csrf, "email", self.t("重新发送验证码", "Resend code"),
                     '<input type="hidden" name="resend" value="1">',
                     "primary" if status == "expired" else "resend")
        return self.render(title, body)

    def confirm(self, csrf, email, challenge, provider="", *, linked=False, existing=False):
        code = escape(challenge[:8].upper())
        name = PROVIDERS.get(provider)
        if name and linked:
            caption = self.t(f"使用已绑定的 {name} 登录", f"Signing in with your linked {name} account")
        elif name and existing:
            caption = self.t(f"确认后会将 {name} 绑定到已有账号。以后可通过 {name} 登录并读取云端设置。",
                             f"Link {name} to your existing account? Anyone signing in with this {name} identity can access your synced settings.")
        elif name:
            caption = self.t(f"确认后会绑定 {name}，以后可用它登录并读取云端设置。",
                             f"Confirming links {name} to this email and lets you use it to access your synced settings.")
        else:
            caption = self.t("即将使用此邮箱登录或注册", "Signing in or registering with")
        compare = self.t("请核对 Stoat 显示的 8 位字符。若不一致或并非本人发起，请关闭此页。",
                         "Compare all 8 characters with Stoat. If they differ or you didn’t start this request, close this page.")
        body = address_line(caption, email) + f'<strong class="check" dir="ltr">{code}</strong><p>{compare}</p>'
        action = (self.t("一致，绑定并登录", "Codes match, link and sign in") if name and not linked
                  else self.t("一致，确认登录", "Codes match, sign in"))
        return self.render(self.t("核对登录设备", "Check your device"), body + form(csrf, "approve", action))

    def success(self, seconds):
        note = self.t(f"请在 {seconds} 秒内返回 Stoat 完成登录。",
                      f"Return to Stoat within {seconds} seconds to finish signing in.")
        return self.render(self.t("已确认登录", "Sign-in confirmed"), f"<p>{note}</p>", "success")

    def error(self, reason=""):
        # Whitelist public messages. Never show raw errors or provider responses.
        errors = {
            "stale": ("此页面已失效。请返回 Stoat 重新登录。", "This page expired. Start again from Stoat."),
            "busy": ("登录请求较多，请稍后重试。", "Too many sign-in requests. Try again later."),
            "unavailable": ("暂时无法登录。你仍可使用工作区和手机配对。",
                            "Sign-in is unavailable. You can still use your workspace and pair a phone."),
            "请从 Stoat 设置发起登录": ("请打开 Stoat 设置，重新发起登录。", "Start sign-in from Stoat settings."),
            "本次登录已过期，请返回 Stoat 重新登录": ("登录请求已过期。请返回 Stoat 重新登录。",
                                              "This request expired. Start again from Stoat."),
            "本次登录已结束，请返回 Stoat": ("本次登录已结束。请返回 Stoat。", "This request has ended. Return to Stoat."),
            "授权已失效，请重新登录": ("授权已失效。请返回 Stoat 重新登录。", "Authorization expired. Start again from Stoat."),
            "请输入有效的邮箱地址": ("邮箱地址无效。请返回 Stoat，核对地址后重试。",
                                "Invalid email address. Return to Stoat and check the address."),
            "邮箱服务尚未启用，暂时无法验证或绑定新身份": ("暂时无法验证邮箱或绑定新的登录方式。请稍后重试。",
                                                     "Email verification and account linking are unavailable. Try again later."),
            "发送次数已达限制，请稍后再试": ("发送次数已达上限。请稍后再试。", "Too many codes requested. Try again later."),
            "授权未完成。请返回 Stoat 重新选择登录方式": ("授权未完成。请返回 Stoat 重新选择登录方式。",
                                                    "Authorization cancelled. Choose another method in Stoat."),
            "验证码已失效，请重新登录": ("验证码已失效。请返回 Stoat 重新登录。", "This code expired. Start again from Stoat."),
            "账号的登录方式已变更，请重新登录": ("账号的登录方式已变更。请返回 Stoat 重新登录。",
                                           "The sign-in method changed. Start again from Stoat."),
            "此邮箱已有账号。请重新登录并验证邮箱后再绑定": ("此邮箱已有账号。请重新登录并验证邮箱后再绑定。",
                                                       "This email already has an account. Sign in again and verify the email before linking."),
            "此账号已绑定另一身份，请使用原登录方式。两个账号不会自动合并": (
                "此账号已绑定另一身份。请使用原登录方式，账号不会自动合并。",
                "This account is linked to another identity. Use the original sign-in method. Accounts won’t be merged."),
            "此登录方式已绑定其他账号。请使用原登录方式": ("此登录方式已绑定其他账号。请使用原登录方式。",
                                                    "This identity is linked to a different account. Use your original sign-in method."),
            "这次登录已经确认。请回到 Stoat，或重新发起登录": ("本次登录已经确认。请返回 Stoat 或重新发起登录。",
                                                        "You already confirmed this request. Return to Stoat or start again."),
        }
        message = self.t(*errors.get(reason.rstrip("。"), ("请返回 Stoat 重试，或选择其他登录方式。",
                                                           "Return to Stoat to try again or choose another sign-in method.")))
        return self.render(self.t("登录未完成", "Couldn’t sign in"), f'<p role="alert">{message}</p>', "error")
